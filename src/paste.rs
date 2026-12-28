//! Puts the words where you are typing: on the clipboard, then Ctrl+V. They stay on the clipboard, or what was
//! there before is put back.

use crate::hotkey::is_down;
use arboard::Clipboard;
use std::time::{Duration, Instant};
use windows::Win32::UI::Input::KeyboardAndMouse::*;

#[derive(Debug, PartialEq)]
pub enum Pasted {
    Typed,
    /// Windows refused the keys (a program running as administrator): the words wait on the clipboard.
    OnClipboard,
}

/// `keep`: the words stay on the clipboard. Without it the old clipboard comes back, after a wait for the program to
/// read the words, and a program too busy to read them in that time pastes the old clipboard instead.
pub fn paste(text: &str, keep: bool) -> Result<Pasted, String> {
    let mut clipboard = Clipboard::new().map_err(|e| e.to_string())?;
    // ponytail: only copied TEXT is put back. An image copied before dictating is lost; save every format if it matters.
    let before = if keep { None } else { clipboard.get_text().ok() };
    clipboard.set_text(text).map_err(|e| e.to_string())?;

    // With Alt still down from the shortcut the program would get Ctrl+Alt+V, which is somebody else's.
    let start = Instant::now();
    while [VK_CONTROL, VK_MENU, VK_SHIFT, VK_LWIN, VK_RWIN].iter().any(|k| is_down(k.0 as u32)) && start.elapsed() < Duration::from_millis(600) {
        std::thread::sleep(Duration::from_millis(15));
    }
    let key = |vk, up| INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 { ki: KEYBDINPUT { wVk: vk, dwFlags: if up { KEYEVENTF_KEYUP } else { KEYBD_EVENT_FLAGS(0) }, ..Default::default() } },
    };
    let keys = [key(VK_CONTROL, false), key(VK_V, false), key(VK_V, true), key(VK_CONTROL, true)];
    if unsafe { SendInput(&keys, size_of::<INPUT>() as i32) } < keys.len() as u32 {
        return Ok(Pasted::OnClipboard);
    }
    if let Some(before) = before {
        // The program reads the clipboard in its own time.
        std::thread::sleep(Duration::from_millis(400));
        let _ = clipboard.set_text(before);
    }
    Ok(Pasted::Typed)
}
