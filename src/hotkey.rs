//! The key that starts a dictation, anywhere in Windows.
//!
//! What this does, for whoever reads it after a security alert: it installs a low-level keyboard hook that compares
//! each key with ONE shortcut. It never keeps, logs or sends what you type. A hook and not RegisterHotKey, because only
//! a hook sees the key come up again (hold to talk) and can take Ctrl+Win, which has no key of its own.

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Mods {
    pub ctrl: bool,
    pub alt: bool,
    pub shift: bool,
    pub win: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Hotkey {
    /// Two modifiers and nothing else. It fires when they are let go: Ctrl+Win+Left must stay a Windows shortcut.
    CtrlWin,
    Key { vk: u32, mods: Mods },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Press {
    Down,
    Up,
    /// Down and up at once: a shortcut that cannot be held.
    Tap,
}

impl std::str::FromStr for Hotkey {
    type Err = String;

    /// "Ctrl+Win", "Ctrl+Alt+Space", "F13".
    fn from_str(text: &str) -> Result<Self, String> {
        let bad = || format!("shortcut not understood: «{text}» (try Ctrl+Win, Ctrl+Alt+Space or F9)");
        let (mut mods, mut key) = (Mods::default(), None);
        for part in text.split('+').map(|p| p.trim().to_ascii_lowercase()) {
            match part.as_str() {
                "ctrl" => mods.ctrl = true,
                "alt" => mods.alt = true,
                "shift" => mods.shift = true,
                "win" => mods.win = true,
                name if key.is_none() => key = Some(key_code(name).ok_or_else(bad)?),
                _ => return Err(bad()),
            }
        }
        match key {
            None if mods == (Mods { ctrl: true, win: true, ..Mods::default() }) => Ok(Hotkey::CtrlWin),
            None => Err(bad()),
            // A bare letter as a shortcut would take that letter away from every program.
            Some(vk) if vk < 0x70 && !(mods.ctrl || mods.alt || mods.win) => Err(bad()),
            Some(vk) => Ok(Hotkey::Key { vk, mods }),
        }
    }
}

fn key_code(name: &str) -> Option<u32> {
    match name.as_bytes() {
        b"space" => Some(0x20),
        [c] if c.is_ascii_alphanumeric() => Some(c.to_ascii_uppercase() as u32),
        [b'f', number @ ..] => std::str::from_utf8(number).ok()?.parse().ok().filter(|n| (1..=24).contains(n)).map(|n: u32| 0x6F + n),
        _ => None,
    }
}

/// Tells the shortcut from every other key. Pure: it is given each key and which modifiers are held AFTER it.
pub struct Detector {
    hotkey: Hotkey,
    state: Held,
}

#[derive(Clone, Copy, PartialEq)]
enum Held {
    No,
    Yes,
    /// Ctrl+Win with a third key: somebody else's shortcut, until all is let go.
    Spoiled,
}

impl Detector {
    pub fn new(hotkey: Hotkey) -> Self {
        Detector { hotkey, state: Held::No }
    }

    /// The press this key makes, and whether to keep the key from other programs.
    pub fn step(&mut self, vk: u32, pressed: bool, held: Mods) -> (Option<Press>, bool) {
        match self.hotkey {
            Hotkey::CtrlWin => (self.ctrl_win(vk, pressed, held), false),
            Hotkey::Key { vk: own, .. } if vk != own => (None, false),
            Hotkey::Key { mods, .. } => {
                let hide = mods != Mods::default();
                match (pressed, self.state) {
                    (true, Held::No) if held == mods => {
                        self.state = Held::Yes;
                        (Some(Press::Down), hide)
                    }
                    // Windows repeats a held key.
                    (true, Held::Yes) => (None, hide),
                    // The modifiers may be let go first.
                    (false, Held::Yes) => {
                        self.state = Held::No;
                        (Some(Press::Up), hide)
                    }
                    _ => (None, false),
                }
            }
        }
    }

    fn ctrl_win(&mut self, vk: u32, pressed: bool, held: Mods) -> Option<Press> {
        let member = matches!(vk, 0x11 | 0xA2 | 0xA3 | 0x5B | 0x5C);
        if !(held.ctrl && held.win) {
            let fire = self.state == Held::Yes && !pressed;
            self.state = Held::No;
            return fire.then_some(Press::Tap);
        }
        if held.alt || held.shift || (pressed && !member) {
            self.state = Held::Spoiled;
        } else if pressed && self.state == Held::No {
            self.state = Held::Yes;
        }
        None
    }

    /// The key came up where the hook could not see it (a UAC prompt, the lock screen): without this it stays down.
    pub fn lost(&mut self) -> Option<Press> {
        let was = std::mem::replace(&mut self.state, Held::No);
        (was == Held::Yes && self.hotkey != Hotkey::CtrlWin).then_some(Press::Up)
    }
}

#[cfg(windows)]
mod windows_hook {
    use super::*;
    use std::cell::RefCell;
    use std::sync::mpsc;
    use windows::Win32::Foundation::{LPARAM, LRESULT, WPARAM};
    use windows::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows::Win32::UI::Input::KeyboardAndMouse::GetAsyncKeyState;
    use windows::Win32::UI::WindowsAndMessaging::*;

    type OnPress = Box<dyn Fn(Press)>;
    thread_local!(static HOOK: RefCell<Option<(Option<Detector>, OnPress)>> = const { RefCell::new(None) });

    pub(crate) fn is_down(vk: u32) -> bool {
        (unsafe { GetAsyncKeyState(vk as i32) }) < 0
    }

    /// Watches for the shortcut on a thread of its own, until the program ends. What comes back changes the shortcut
    /// within 50 ms; `None` watches for nothing.
    pub fn watch(hotkey: Hotkey, on_press: impl Fn(Press) + Send + 'static) -> Result<mpsc::Sender<Option<Hotkey>>, String> {
        let (started, wait) = mpsc::channel();
        let (change, changes) = mpsc::channel();
        std::thread::spawn(move || unsafe {
            let mut hotkey = Some(hotkey);
            HOOK.set(Some((hotkey.map(Detector::new), Box::new(on_press))));
            let hook = GetModuleHandleW(None).and_then(|module| SetWindowsHookExW(WH_KEYBOARD_LL, Some(on_key), Some(module.into()), 0));
            let ok = hook.is_ok();
            let _ = started.send(hook.map(|_| ()).map_err(|e| format!("the shortcut cannot be watched: {e}")));
            if !ok {
                return;
            }
            SetTimer(None, 0, 50, None);
            let mut message = MSG::default();
            while GetMessageW(&mut message, None, 0, 0).as_bool() {
                if message.message == WM_TIMER {
                    HOOK.with_borrow_mut(|hook| {
                        let Some((detector, on_press)) = hook else { return };
                        if let Some(new) = changes.try_iter().last() {
                            hotkey = new;
                            *detector = new.map(Detector::new);
                        }
                        let (Some(hotkey), Some(detector)) = (hotkey, detector) else { return };
                        let still = match hotkey {
                            Hotkey::CtrlWin => is_down(0x11) && (is_down(0x5B) || is_down(0x5C)),
                            Hotkey::Key { vk, .. } => is_down(vk),
                        };
                        // ponytail: a key hidden from other programs is hidden from GetAsyncKeyState too, so a
                        // release lost to the lock screen is noticed at the next press. Raw input would see it.
                        if !still && !hides(hotkey) {
                            detector.lost().inspect(|p| on_press(*p));
                        }
                    });
                }
                DispatchMessageW(&message);
            }
        });
        wait.recv().map_err(|e| e.to_string())??;
        Ok(change)
    }

    fn hides(hotkey: Hotkey) -> bool {
        matches!(hotkey, Hotkey::Key { mods, .. } if mods != Mods::default())
    }

    /// Windows drops a hook that is slow: compare, send, leave.
    unsafe extern "system" fn on_key(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
        if code >= 0 {
            let vk = unsafe { (*(lparam.0 as *const KBDLLHOOKSTRUCT)).vkCode };
            let pressed = matches!(wparam.0 as u32, WM_KEYDOWN | WM_SYSKEYDOWN);
            // GetAsyncKeyState does not know this key yet, so its own state comes from the message.
            let after = |keys: [u32; 2]| keys.iter().any(|&k| if k == vk { pressed } else { is_down(k) });
            let held = Mods { ctrl: after([0xA2, 0xA3]), alt: after([0xA4, 0xA5]), shift: after([0xA0, 0xA1]), win: after([0x5B, 0x5C]) };
            let hide = HOOK.with_borrow_mut(|hook| {
                let Some((Some(detector), on_press)) = hook else { return false };
                let (press, hide) = detector.step(vk, pressed, held);
                press.inspect(|p| on_press(*p));
                hide
            });
            if hide {
                return LRESULT(1);
            }
        }
        unsafe { CallNextHookEx(None, code, wparam, lparam) }
    }
}
#[cfg(windows)]
pub use windows_hook::watch;
#[cfg(windows)]
pub(crate) use windows_hook::is_down;

#[cfg(test)]
mod tests {
    use super::*;

    const CTRL: Mods = Mods { ctrl: true, alt: false, shift: false, win: false };
    const WIN: Mods = Mods { ctrl: false, alt: false, shift: false, win: true };
    const BOTH: Mods = Mods { win: true, ..CTRL };
    const NONE: Mods = Mods { ctrl: false, ..CTRL };

    #[test]
    fn reads_a_shortcut() {
        assert_eq!("Ctrl+Win".parse(), Ok(Hotkey::CtrlWin));
        assert_eq!("ctrl + alt + space".parse(), Ok(Hotkey::Key { vk: 0x20, mods: Mods { alt: true, ..CTRL } }));
        assert_eq!("F13".parse(), Ok(Hotkey::Key { vk: 0x7C, mods: NONE }));
        for bad in ["", "Ctrl", "A", "Shift+A", "F25", "Ctrl+A+B", "Ctrl+Ù"] {
            assert!(bad.parse::<Hotkey>().is_err(), "{bad}");
        }
    }

    #[test]
    fn ctrl_win_fires_once_when_let_go_whichever_side_and_order() {
        for (ctrl, win) in [(0xA2, 0x5B), (0xA3, 0x5B), (0xA2, 0x5C), (0xA3, 0x5C)] {
            let mut d = Detector::new(Hotkey::CtrlWin);
            let steps = [(ctrl, true, CTRL), (win, true, BOTH), (win, true, BOTH), (ctrl, false, WIN), (win, false, NONE)];
            assert_eq!(steps.map(|(k, p, m)| d.step(k, p, m)), [(None, false), (None, false), (None, false), (Some(Press::Tap), false), (None, false)]);
            let steps = [(win, true, WIN), (ctrl, true, BOTH), (win, false, CTRL)];
            assert_eq!(steps.map(|(k, p, m)| d.step(k, p, m).0), [None, None, Some(Press::Tap)]);
        }
    }

    #[test]
    fn ctrl_win_leaves_longer_shortcuts_to_windows() {
        let mut d = Detector::new(Hotkey::CtrlWin);
        let left = 0x25;
        let steps = [(0xA2, true, CTRL), (0x5B, true, BOTH), (left, true, BOTH), (left, false, BOTH), (0x5B, true, BOTH), (0xA2, false, WIN)];
        assert!(steps.iter().all(|&(k, p, m)| d.step(k, p, m) == (None, false)));
    }

    #[test]
    fn a_held_key_is_one_press_and_stays_hidden() {
        let mut d = Detector::new("Ctrl+Space".parse().unwrap());
        assert_eq!(d.step(0x20, true, NONE), (None, false), "a plain space is not ours");
        assert_eq!(d.step(0x20, true, CTRL), (Some(Press::Down), true));
        assert_eq!(d.step(0x20, true, CTRL), (None, true));
        assert_eq!(d.step(0x20, false, NONE), (Some(Press::Up), true), "Ctrl let go first");
        assert_eq!(d.step(0x20, false, NONE), (None, false));
    }
}
