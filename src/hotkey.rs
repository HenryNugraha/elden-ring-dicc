//! The key that switches views: its name in dicc.ini, whether it's pressed, and catching a new one.

use std::fmt;
use std::sync::Mutex;
use std::time::{Duration, Instant};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, MapVirtualKeyW, MAPVK_VK_TO_CHAR};

/// What can be held with the key: names and Windows key codes.
const HELD: [(&str, i32); 3] = [("Ctrl", 0x11), ("Shift", 0x10), ("Alt", 0x12)];

const NAMED: [(i32, &str); 28] = [
    (0x04, "Mouse 3"), (0x05, "Mouse 4"), (0x06, "Mouse 5"), (0x08, "Backspace"), (0x09, "Tab"), (0x0d, "Enter"), (0x13, "Pause"),
    (0x14, "Caps Lock"), (0x1b, "Esc"), (0x20, "Space"), (0x21, "Page Up"), (0x22, "Page Down"), (0x23, "End"), (0x24, "Home"),
    (0x25, "Left"), (0x26, "Up"), (0x27, "Right"), (0x28, "Down"), (0x2d, "Insert"), (0x2e, "Delete"),
    (0x6a, "Num Star"), (0x6b, "Num Plus"), (0x6d, "Num Minus"), (0x6e, "Num Dot"), (0x6f, "Num Slash"), (0x90, "Num Lock"), (0x91, "Scroll Lock"),
    // Types the same as another key on some keyboards, so it needs a name of its own.
    (0xe2, "Left Backslash"),
];

/// Punctuation keys, by what they type on a US keyboard.
const MARKS: [(i32, char); 11] = [
    (0xba, ';'), (0xbb, '='), (0xbc, ','), (0xbd, '-'), (0xbe, '.'), (0xbf, '/'), (0xc0, '`'), (0xdb, '['), (0xdc, '\\'), (0xdd, ']'), (0xde, '\''),
];

/// The menu goes on working while it waits for a key, so what works the menu can't be caught alone.
/// dicc.ini takes these too. Enter and E press the button that asks for the key.
const PRESSING: [i32; 2] = [0x0d, 0x45];
/// Esc, Q, WASD and the arrows leave that button, and the hotkey stays what it was.
const LEAVING: [i32; 10] = [0x1b, 0x51, 0x57, 0x41, 0x53, 0x44, 0x25, 0x26, 0x27, 0x28];

/// How long it waits for a key, and how long the new one is shown.
const PATIENCE: Duration = Duration::from_secs(10);
const SHOWN: Duration = Duration::from_secs(2);

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Hotkey {
    /// Windows virtual key code.
    pub code: i32,
    /// In the order of `HELD`.
    pub with: [bool; 3],
}

fn name_of(code: i32) -> Option<String> {
    Some(match code {
        0x30..=0x39 | 0x41..=0x5a => char::from(code as u8).into(),
        0x60..=0x69 => format!("Num {}", code - 0x60),
        0x70..=0x87 => format!("F{}", code - 0x6f),
        _ => match MARKS.iter().find(|(c, _)| *c == code) {
            // Other keyboards have other marks on these keys. The top bit means it's an accent.
            Some((_, us)) => char::from_u32(unsafe { MapVirtualKeyW(code as u32, MAPVK_VK_TO_CHAR) } & 0x7fff_ffff).filter(|c| ('!'..='\u{17f}').contains(c)).unwrap_or(*us).into(),
            None => NAMED.iter().find(|(c, _)| *c == code)?.1.into(),
        },
    })
}

fn is_down(code: i32) -> bool {
    unsafe { GetAsyncKeyState(code) < 0 }
}

impl Hotkey {
    pub const fn alone(code: i32) -> Self {
        Self { code, with: [false; 3] }
    }

    /// "F6", "ctrl + pageup" or "Ctrl+Shift+K".
    pub fn parse(text: &str) -> Option<Self> {
        let mut rest = text.replace(' ', "").to_lowercase();
        let mut with = [false; 3];
        while let Some((i, after)) = HELD.iter().enumerate().find_map(|(i, (name, _))| Some((i, rest.strip_prefix(&name.to_lowercase())?.strip_prefix('+')?.to_owned()))) {
            with[i] = true;
            rest = after;
        }
        let code = (1..0xff).find(|code| name_of(*code).is_some_and(|name| name.replace(' ', "").to_lowercase() == rest))?;
        Some(Self { code, with })
    }

    /// Anything else held doesn't matter: nobody lets go of sprint to press F6.
    pub fn is_down(self) -> bool {
        is_down(self.code) && HELD.iter().zip(self.with).all(|((_, held), needed)| !needed || is_down(*held))
    }
}

impl fmt::Display for Hotkey {
    fn fmt(&self, out: &mut fmt::Formatter) -> fmt::Result {
        for ((name, _), _) in HELD.iter().zip(self.with).filter(|(_, needed)| *needed) {
            write!(out, "{name}+")?;
        }
        out.write_str(&name_of(self.code).unwrap_or_default())
    }
}

/// Waits for a new hotkey after its button in the menu was pressed.
struct Catcher {
    /// Keys that were already down, such as the one that pressed the button.
    down: [bool; 0xff],
    caught: Option<Hotkey>,
    until: Instant,
}

impl Catcher {
    /// The first key counts. False once there is nothing more to wait for or to show.
    fn look(&mut self, now: Instant, is_down: impl Fn(i32) -> bool) -> bool {
        if now > self.until || self.caught.is_some() {
            return now <= self.until;
        }
        let with = HELD.map(|(_, held)| is_down(held));
        let alone = with == [false; 3];
        for code in 1..0xff {
            let down = is_down(code);
            let was_down = std::mem::replace(&mut self.down[code as usize], down);
            if !down || was_down || name_of(code).is_none() || alone && PRESSING.contains(&code) {
                continue;
            }
            if alone && LEAVING.contains(&code) {
                return false;
            }
            self.caught = Some(Hotkey { code, with });
            self.until = now + SHOWN;
            return true;
        }
        true
    }
}

static CATCHER: Mutex<Option<Catcher>> = Mutex::new(None);

pub fn start_catching() {
    *CATCHER.lock().unwrap() = Some(Catcher { down: std::array::from_fn(|code| is_down(code as i32)), caught: None, until: Instant::now() + PATIENCE });
}

/// Nothing if no hotkey is being chosen, else what was caught. Looks at the keys, so once a frame.
pub fn catching(in_front: bool) -> Option<Option<Hotkey>> {
    let mut catcher = CATCHER.lock().unwrap();
    // Keys pressed in another window aren't meant for us, but time goes on.
    if !catcher.as_mut()?.look(Instant::now(), |code| in_front && is_down(code)) {
        *catcher = None;
    }
    catcher.as_ref().map(|c| c.caught)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_name_reads_back() {
        for code in (1..0xff).filter(|c| name_of(*c).is_some()) {
            for bits in 0..8 {
                let key = Hotkey { code, with: [bits & 1 > 0, bits & 2 > 0, bits & 4 > 0] };
                assert_eq!(Hotkey::parse(&key.to_string()), Some(key), "{key}");
            }
        }
        assert_eq!(Hotkey { code: 0x75, with: [true, false, true] }.to_string(), "Ctrl+Alt+F6");
        for text in ["shift + CTRL + pageup", "Ctrl+Shift+Page Up"] {
            assert_eq!(Hotkey::parse(text), Some(Hotkey { code: 0x21, with: [true, true, false] }));
        }
        for text in ["", "Ctrl", "Ctrl+", "F25", "Banana", "Ctrl+Banana", "K+Ctrl"] {
            assert_eq!(Hotkey::parse(text), None, "{text}");
        }
    }

    #[test]
    fn catches_the_first_new_key_with_what_is_held() {
        const CTRL: i32 = 0x11;
        const E: i32 = 0x45;
        const ESC: i32 = 0x1b;
        const F6: i32 = 0x75;
        let start = Instant::now();
        let waiting = |down: &[i32]| Catcher { down: std::array::from_fn(|code| down.contains(&(code as i32))), caught: None, until: start + PATIENCE };
        let after = |seconds| start + Duration::from_secs(seconds);

        let mut catcher = waiting(&[E]);
        assert!(catcher.look(start, |code| code == E), "it was down before, from pressing the button");
        assert!(catcher.look(start, |_| false));
        assert!(catcher.look(start, |code| code == E), "pressing the button again changes nothing");
        assert!(catcher.look(start, |code| code == CTRL) && catcher.caught.is_none(), "a held key alone is only half of it");
        assert!(catcher.look(after(9), |code| [CTRL, F6].contains(&code)));
        let wanted = Some(Hotkey { code: F6, with: [true, false, false] });
        assert_eq!(catcher.caught, wanted);
        assert!(catcher.look(after(10), |code| code == ESC) && catcher.caught == wanted, "shown for a moment, whatever comes next");
        assert!(!catcher.look(after(12), |_| false));

        assert!(!waiting(&[]).look(start, |code| code == ESC), "going back keeps the old one");
        let mut catcher = waiting(&[F6]);
        assert!(catcher.look(start, |code| code == F6) && catcher.caught.is_none(), "it was down before");
        assert!(!catcher.look(after(11), |code| code == F6), "nobody pressed anything");
        let mut catcher = waiting(&[]);
        catcher.look(start, |code| [CTRL, ESC].contains(&code));
        assert_eq!(catcher.caught.map(|k| k.to_string()).as_deref(), Some("Ctrl+Esc"));
    }
}
