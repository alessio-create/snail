//! Snail's window: every dictation and the settings, and the bar that shows while you speak. It lives in the tray,
//! and the dictating itself is the library's loop on a thread of its own.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use serde::Serialize;
use snail::hotkey::Hotkey;
use snail::run::{self, Ask, Signal};
use snail::store::{self, Dictation, Settings};
use std::os::windows::process::CommandExt;
use std::path::PathBuf;
use std::process::{Command, Output};
use std::sync::Mutex;
use std::sync::mpsc::{self, Sender};
use tauri::menu::{Menu, MenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::path::BaseDirectory;
use tauri::{AppHandle, Emitter, Manager, PhysicalPosition, State, WindowEvent};
use windows::Win32::UI::WindowsAndMessaging::{GWL_EXSTYLE, GetWindowLongPtrW, SW_HIDE, SW_SHOWNOACTIVATE, SetWindowLongPtrW, ShowWindowAsync, WS_EX_APPWINDOW, WS_EX_TOOLWINDOW};

struct Snail {
    home: PathBuf,
    ask: Sender<Ask>,
    /// The last step that says where things stand, for a page that opens after it was told.
    last: Mutex<Option<Signal>>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Init {
    settings: Settings,
    history: Vec<Dictation>,
    microphones: Vec<String>,
    start_at_login: bool,
}

#[tauri::command]
fn init(snail: State<Snail>) -> Result<Init, String> {
    Ok(Init {
        settings: store::settings(&snail.home)?,
        history: store::history(&snail.home),
        microphones: snail::mic::devices().unwrap_or_default(),
        start_at_login: reg(&["query", RUN, "/v", "Snail"]).is_ok(),
    })
}

#[tauri::command]
fn state(snail: State<Snail>) -> Option<Signal> {
    snail.last.lock().unwrap().clone()
}

#[tauri::command]
fn save_settings(snail: State<Snail>, settings: Settings) -> Result<(), String> {
    settings.hotkey.parse::<Hotkey>()?;
    // The window knows these five. What was written in the file by hand since it opened (your own words, the model) stays.
    let kept = store::settings(&snail.home)?;
    let settings = Settings { hotkey: settings.hotkey, mode: settings.mode, microphone: settings.microphone, language: settings.language, keep_on_clipboard: settings.keep_on_clipboard, ..kept };
    store::save_settings(&snail.home, &settings)?;
    // Nobody hears this if Snail could not start: the settings count from the next start.
    let _ = snail.ask.send(Ask::Reload);
    Ok(())
}

#[tauri::command]
fn forget(snail: State<Snail>, at: u64) -> Result<(), String> {
    store::forget(&snail.home, at)
}

#[tauri::command]
fn cancel(snail: State<Snail>) {
    let _ = snail.ask.send(Ask::Cancel);
}

/// Shows the bar at the bottom centre of the main screen, or hides it. Never through the window's own `show`: that
/// one makes it the active window, and the words would then be pasted into the bar instead of the program you are typing in.
/// (Its window is `focusable: false` as well, so a click on Cancel does not take the keyboard either.)
fn bar(app: &AppHandle, show: bool) {
    let Some(bar) = app.get_webview_window("bar") else { return };
    if show && let (Ok(Some(screen)), Ok(size)) = (bar.primary_monitor(), bar.outer_size()) {
        let area = screen.work_area();
        let x = area.position.x + (area.size.width as i32 - size.width as i32) / 2;
        let above_the_taskbar = (16.0 * screen.scale_factor()) as i32;
        let _ = bar.set_position(PhysicalPosition::new(x, area.position.y + area.size.height as i32 - size.height as i32 - above_the_taskbar));
    }
    let Ok(window) = bar.hwnd() else { return };
    unsafe {
        if show {
            // Every window here is born an «app window», which Windows puts on the taskbar each time it is shown,
            // whatever skipTaskbar took off at the start. A tool window is never there, nor in Alt+Tab.
            let style = GetWindowLongPtrW(window, GWL_EXSTYLE);
            SetWindowLongPtrW(window, GWL_EXSTYLE, (style | WS_EX_TOOLWINDOW.0 as isize) & !(WS_EX_APPWINDOW.0 as isize));
        }
        let _ = ShowWindowAsync(window, if show { SW_SHOWNOACTIVATE } else { SW_HIDE });
    }
}

#[tauri::command]
fn hide_bar(app: AppHandle, snail: State<Snail>) {
    // The page asks this when its timer ends, and a new dictation can have started in between: that one keeps its bar.
    if !matches!(*snail.last.lock().unwrap(), Some(Signal::Listening | Signal::Writing { .. })) {
        bar(&app, false);
    }
}

/// Downloads the speech engine with the script that comes with Snail, in a window of its own so the download is seen,
/// then starts Snail again: the engine is looked for only when Snail starts. If the script fails its window stays open
/// with the reason.
#[tauri::command]
fn get_engine(app: AppHandle) -> Result<(), String> {
    let script = app.path().resolve("get-engine.ps1", BaseDirectory::Resource).map_err(|e| e.to_string())?;
    if !script.is_file() {
        return Err(format!("{} is missing: get it from Snail's page and run it", script.display()));
    }
    std::thread::spawn(move || {
        const CREATE_NEW_CONSOLE: u32 = 0x10;
        // Through cmd, written out whole: it keeps the window open after a failure, and the path may hold spaces.
        let run = format!("/c powershell -NoProfile -ExecutionPolicy Bypass -File \"{}\" || (pause & exit /b 1)", script.display());
        if Command::new("cmd").raw_arg(run).creation_flags(CREATE_NEW_CONSOLE).status().is_ok_and(|done| done.success()) {
            app.restart();
        }
    });
    Ok(())
}

const RUN: &str = r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run";

fn reg(args: &[&str]) -> Result<Output, String> {
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    let done = Command::new("reg").args(args).creation_flags(CREATE_NO_WINDOW).output().map_err(|e| e.to_string())?;
    if done.status.success() { Ok(done) } else { Err(String::from_utf8_lossy(&done.stderr).trim().into()) }
}

/// Windows starts what its Run key names. Hidden: at login Snail goes to the tray, not in front of your work.
#[tauri::command]
fn start_at_login(on: bool) -> Result<(), String> {
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let start = format!("\"{}\" --hidden", exe.display());
    let done = if on { reg(&["add", RUN, "/v", "Snail", "/d", &start, "/f"]) } else { reg(&["delete", RUN, "/v", "Snail", "/f"]) };
    done.map(drop)
}

fn open(app: &AppHandle) {
    if let Some(window) = app.get_webview_window("main") {
        let _ = window.unminimize();
        let _ = window.show();
        let _ = window.set_focus();
    }
}

fn main() {
    let home = store::home().expect("Snail's folder");
    let (ask, asks) = mpsc::channel();
    tauri::Builder::default()
        // Before the windows are there: their pages ask for this as soon as they load.
        .manage(Snail { home: home.clone(), ask, last: Mutex::new(None) })
        // First, as its guide asks: a second Snail only brings the first one to the front.
        .plugin(tauri_plugin_single_instance::init(|app, _, _| open(app)))
        .invoke_handler(tauri::generate_handler![init, state, save_settings, forget, start_at_login, cancel, hide_bar, get_engine])
        .on_window_event(|window, event| {
            // Closing the window leaves Snail in the tray, where Quit is.
            if let WindowEvent::CloseRequested { api, .. } = event {
                api.prevent_close();
                let _ = window.hide();
            }
        })
        .setup(move |app| {
            let menu = Menu::with_items(app, &[&MenuItem::with_id(app, "open", "Open", true, None::<&str>)?, &MenuItem::with_id(app, "quit", "Quit", true, None::<&str>)?])?;
            let tray = TrayIconBuilder::new()
                .icon(app.default_window_icon().expect("icons/icon.ico").clone())
                .tooltip("Snail")
                .menu(&menu)
                .show_menu_on_left_click(false)
                .on_menu_event(|app, event| if event.id.as_ref() == "quit" { app.exit(0) } else { open(app) })
                .on_tray_icon_event(|tray, event| {
                    if let TrayIconEvent::Click { button: MouseButton::Left, button_state: MouseButtonState::Up, .. } = event {
                        open(tray.app_handle());
                    }
                })
                .build(app);
            // Not fatal: at login Windows may not have its tray yet, and a second start still opens the window.
            if let Err(e) = tray {
                eprintln!("no tray icon: {e}");
            }
            if !std::env::args().any(|arg| arg == "--hidden") {
                open(app.handle());
            }

            let app = app.handle().clone();
            std::thread::spawn(move || {
                let tell = move |signal: Signal| {
                    if !matches!(signal, Signal::Level { .. } | Signal::Busy) {
                        // After these the loop is ready again without saying so.
                        let stands = if matches!(signal, Signal::Pasted { .. } | Signal::Nothing) { Signal::Ready } else { signal.clone() };
                        *app.state::<Snail>().last.lock().unwrap() = Some(stands);
                    }
                    // The page draws what the bar says and hides it when it has been read.
                    if matches!(signal, Signal::Listening | Signal::Problem { .. }) {
                        bar(&app, true);
                    }
                    let _ = app.emit("signal", signal);
                };
                let told = tell.clone();
                if let Err(message) = run::dictate(&home, asks, told) {
                    tell(Signal::Problem { message });
                }
            });
            Ok(())
        })
        .run(tauri::generate_context!())
        .expect("Snail could not start");
}
