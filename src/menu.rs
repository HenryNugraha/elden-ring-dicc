//! DICC's page in the game's own options menu, if ERNativeUI is installed. Without it the same
//! settings are in dicc.ini.

use crate::config::{Config, Position};
use crate::erui::{self, AddRow, Api, Button, Choice, GetApi, Moved, Provider, SetValue, Slider, Submenu, Text, View};
use crate::{hooks, hotkey, log, settings};
use std::ffi::c_void;
use std::sync::OnceLock;
use std::time::{Duration, Instant};
use windows_sys::Win32::Foundation::HMODULE;
use windows_sys::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress};

const NAME: &str = "Damage Indicator & Combat Counter";
/// The game draws this inside a button too, and the full name sticks out of it.
const SHORT_NAME: &str = "Damage Indicator";
/// How long ERNativeUI gets to be loaded and ready.
const PATIENCE: Duration = Duration::from_secs(30);
/// Rows with two values: is it the second one?
const SECOND: [bool; 2] = [false, true];

/// What picking the nth value of a row does.
type Pick = Box<dyn Fn(&mut Config, usize) + Send + Sync>;

unsafe extern "C" fn chosen(row: *mut c_void, index: u8) {
    pick(&*row.cast::<Pick>(), index.into());
}

unsafe extern "C" fn slid(row: *mut c_void, moved: *const Moved) {
    pick(&*row.cast::<Pick>(), (*moved).index as usize);
}

/// The overlay asks for the key and saves it.
unsafe extern "C" fn choose_hotkey(_: *mut c_void) {
    hotkey::start_catching();
}

/// The Position row, once it's there: how to change it, our provider and the row.
static POSITION: OnceLock<(SetValue, u64, u64)> = OnceLock::new();

fn pick(row: &Pick, index: usize) {
    settings::change(|config| row(config, index));
    // Outside a fight nothing is on screen, and nobody can place what they can't see.
    hooks::COUNTER.lock().unwrap().preview(hooks::now());
}

/// Makes a row that moves the widget switch Position to Custom, or it would seem to do nothing.
fn moving(pick: Pick) -> Pick {
    Box::new(move |config, index| {
        let before = *config;
        pick(config, index);
        if *config == before || before.position == Position::Custom {
            return;
        }
        config.position = Position::Custom;
        let custom = Position::ALL.iter().position(|(p, _)| *p == Position::Custom).unwrap_or(0) as u8;
        if let Some((set_value, provider, row)) = POSITION.get() {
            let answer = unsafe { set_value(*provider, *row, custom) };
            if answer != erui::OK {
                log::line(&format!("menu: Position row not updated, ERNativeUI answered {answer}"));
            }
        }
    })
}

fn utf16(text: &str) -> Vec<u16> {
    text.encode_utf16().collect()
}

/// Even steps, plus the value from the file if that's in between.
fn steps(from: usize, to: usize, step: usize, now: f32) -> Vec<f32> {
    let mut all: Vec<f32> = (from..=to).step_by(step).map(|n| n as f32).collect();
    if !all.contains(&now) {
        all.push(now);
        all.sort_by(f32::total_cmp);
    }
    all
}

struct Page {
    api: Api,
    provider: u64,
    page: u64,
}

impl Page {
    /// ERNativeUI copies the texts, but keeps calling `pick` until the game closes.
    unsafe fn row(&self, label: &str, help: &str, values: &[String], pick: Pick, add: impl FnOnce(&Api, [Text; 2], &[Text], *mut c_void, *mut u64) -> u32) -> Result<u64, u32> {
        let (label, help) = (utf16(label), utf16(help));
        let values: Vec<Vec<u16>> = values.iter().map(|v| utf16(v)).collect();
        let values: Vec<Text> = values.iter().map(|v| View::new(v)).collect();
        let row = Box::into_raw(Box::new(pick)).cast();
        let mut handle = 0;
        ok(add(&self.api, [View::new(&label), View::new(&help)], &values, row, &mut handle)).map(|()| handle)
    }

    /// `add` says how to choose: with left and right, or from a dropdown.
    unsafe fn choice(&self, add: Option<AddRow<Choice>>, label: &str, help: &str, values: &[String], initial: usize, pick: Pick) -> Result<u64, u32> {
        self.row(label, help, values, pick, |_, [label, help], options, row, handle| {
            let choice = Choice {
                size: size_of::<Choice>() as u32, flags: 0, label, help, changed: chosen, row,
                options: options.as_ptr(), count: options.len() as u32, initial: initial as u8, reserved: [0; 3],
            };
            add.unwrap()(self.provider, self.page, &choice, handle)
        })
    }

    unsafe fn slider(&self, label: &str, help: &str, unit: &str, values: Vec<f32>, now: f32, wrap: fn(Pick) -> Pick, set: fn(&mut Config, f32)) -> Result<u64, u32> {
        let texts: Vec<String> = values.iter().map(|v| format!("{v}{unit}")).collect();
        let initial = values.iter().position(|v| *v == now).unwrap_or(0) as u32;
        let pick: Pick = Box::new(move |config, index| {
            if let Some(value) = values.get(index) {
                set(config, *value);
            }
        });
        self.row(label, help, &texts, wrap(pick), |api, [label, help], values, row, handle| {
            let slider = Slider {
                size: size_of::<Slider>() as u32, flags: 0, label, help, changed: slid, row,
                values: values.as_ptr(), count: values.len() as u32, initial, enabled: 1, reserved: 0,
            };
            api.add_custom_slider.unwrap()(self.provider, self.page, &slider, handle)
        })
    }

    unsafe fn hotkey_button(&self) -> Result<(), u32> {
        // The game shows a button's label twice: as the row's name, and in the box that is clicked.
        let (label, help) = (utf16("Click to Change Hotkey"), utf16("Switches between slots with feed, slots only, and off."));
        let button = Button {
            size: size_of::<Button>() as u32, flags: 0, label: View::new(&label), help: View::new(&help),
            pressed: choose_hotkey, row: std::ptr::null_mut(), enabled: 1, reserved: 0,
        };
        ok(self.api.add_button.unwrap()(self.provider, self.page, &button, &mut 0))
    }

    /// A button here that opens a page of its own.
    unsafe fn submenu(&self, label: &str, title: &str, help: &str) -> Result<Self, u32> {
        let (label, title, help) = (utf16(label), utf16(title), utf16(help));
        let submenu = Submenu {
            size: size_of::<Submenu>() as u32, flags: 0, label: View::new(&label), help: View::new(&help),
            title: View::new(&title), page_help: View::new(&help), enabled: 1, reserved: 0,
        };
        let mut page = 0;
        ok(self.api.add_submenu.unwrap()(self.provider, self.page, &submenu, &mut page, &mut 0))?;
        Ok(Self { page, ..*self })
    }

    unsafe fn fill(&self, now: Config) -> Result<(), u32> {
        self.hotkey_button()?;
        let places = Position::ALL.map(|(_, name)| name.to_owned());
        let at = Position::ALL.iter().position(|(p, _)| *p == now.position).unwrap_or(0);
        let (inline, dropdown) = (self.api.add_inline_choice, self.api.add_popup_choice);
        let row = self.choice(dropdown, "Position", "Custom uses what is set in Custom Position.", &places, at, Box::new(|c, i| c.position = Position::ALL.get(i).map_or(c.position, |(p, _)| *p)))?;
        let _ = POSITION.set((self.api.set_value.unwrap(), self.provider, row));
        let custom = self.submenu("Custom Position", "Custom Position", "Changing anything here sets Position to Custom.")?;
        let sides = ["Right".into(), "Left".into()];
        custom.choice(inline, "Horizontal Align", "Which side Horizontal Position is measured from.", &sides, now.left.into(), moving(Box::new(|c, i| c.left = SECOND.get(i).copied().unwrap_or(c.left))))?;
        let edges = ["Top".into(), "Bottom".into()];
        custom.choice(inline, "Vertical Align", "From the bottom it stacks upwards.", &edges, now.bottom.into(), moving(Box::new(|c, i| c.bottom = SECOND.get(i).copied().unwrap_or(c.bottom))))?;
        custom.slider("Horizontal Position", "Distance from the side chosen in Horizontal Align.", "", steps(0, 1480, 10, now.x), now.x, moving, |c, v| c.x = v)?;
        custom.slider("Vertical Position", "Distance from the edge chosen in Vertical Align.", "", steps(0, 1000, 10, now.y), now.y, moving, |c, v| c.y = v)?;
        let when = ["Auto".into(), "Never".into()];
        self.choice(inline, "Move Overlapping UI", "Auto moves loot, compass, and bars of debuffs, friends or spirit ashes if this widget would cover them.", &when, (!now.move_ui).into(), Box::new(|c, i| c.move_ui = SECOND.get(i).map_or(c.move_ui, |never| !never)))?;
        self.slider("Opacity", "100% is as solid as it gets.", "%", steps(10, 100, 5, now.opacity), now.opacity, |pick| pick, |c, v| c.opacity = v)?;
        self.slider("Size", "After a change, text is at its sharpest from the next launch.", "%", steps(50, 150, 5, now.size), now.size, |pick| pick, |c, v| c.size = v)?;
        Ok(())
    }
}

fn ok(result: u32) -> Result<(), u32> {
    if result == erui::OK { Ok(()) } else { Err(result) }
}

/// Waits for ERNativeUI. None if it isn't installed, or too old or broken to use.
unsafe fn connect() -> Option<Api> {
    let start = Instant::now();
    let library: Vec<u16> = utf16("ERNativeUI.dll\0");
    loop {
        let host = GetModuleHandleW(library.as_ptr());
        if let Some(get_api) = (!host.is_null()).then(|| GetProcAddress(host, c"ERUI_GetApi".as_ptr().cast())).flatten() {
            let mut api = Api::empty();
            match std::mem::transmute::<_, GetApi>(get_api)(erui::VERSION, &mut api) {
                erui::OK if api.version == erui::VERSION && api.capabilities & erui::NEEDED == erui::NEEDED => return Some(api),
                erui::NOT_READY => {}
                other => {
                    log::line(&format!("menu: this ERNativeUI can't show it (answer {other}, abilities {:#x})", api.capabilities));
                    return None;
                }
            }
        }
        if start.elapsed() > PATIENCE {
            log::line("menu: no ERNativeUI, so settings are in dicc.ini only");
            return None;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// Adds the page. ERNativeUI only takes new pages shortly after the game starts, and answers
/// once its menu is in, so this needs a thread of its own.
pub unsafe fn add(module: HMODULE) {
    let Some(api) = connect() else { return };
    match register(api, module) {
        Ok(()) => log::line("menu: added"),
        Err(why) => log::line(&format!("menu: not added, ERNativeUI answered {why}")),
    }
}

unsafe fn register(api: Api, module: HMODULE) -> Result<(), u32> {
    let name = utf16(NAME);
    let (mut provider, mut root) = (0, 0);
    let about = Provider {
        size: size_of::<Provider>() as u32, version: erui::VERSION, flags: 0, priority: 100,
        owner: module, id: View::new(b"dicc"), name: View::new(&name),
    };
    ok(api.register.unwrap()(&about, &mut provider, &mut root))?;
    let (abort, commit) = (api.abort.unwrap(), api.commit.unwrap());
    let page = Page { api, provider, page: root }.submenu(SHORT_NAME, NAME, "Hotkey, position, opacity, size and moving the game's own UI.");
    let filled = page.and_then(|page| page.fill(settings::now()));
    if filled.is_err() {
        abort(provider);
        return filled;
    }
    ok(commit(provider))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    /// What a row was given: how many values, which one it starts on, and what to call.
    enum Row {
        Choice(erui::Chosen, usize, u32, u8),
        Slider(erui::Slid, usize, u32, u32),
    }
    static ROWS: Mutex<Vec<Row>> = Mutex::new(Vec::new());

    /// The page each row landed on: 1 is DICC's own, 2 the one inside it.
    static PAGES: Mutex<Vec<u64>> = Mutex::new(Vec::new());

    unsafe extern "C" fn add_submenu(_: u64, page: u64, _: *const Submenu, child: *mut u64, _: *mut u64) -> u32 {
        *child = page + 1;
        erui::OK
    }

    /// Every time the Position row was changed for the player: which row, to what.
    static SHOWN: Mutex<Vec<(u64, u8)>> = Mutex::new(Vec::new());

    unsafe extern "C" fn set_value(_: u64, row: u64, index: u8) -> u32 {
        SHOWN.lock().unwrap().push((row, index));
        erui::OK
    }
    unsafe extern "C" fn add_choice(_: u64, page: u64, c: *const Choice, handle: *mut u64) -> u32 {
        PAGES.lock().unwrap().push(page);
        *handle = ROWS.lock().unwrap().len() as u64;
        ROWS.lock().unwrap().push(Row::Choice((*c).changed, (*c).row as usize, (*c).count, (*c).initial));
        erui::OK
    }
    unsafe extern "C" fn add_slider(_: u64, page: u64, s: *const Slider, _: *mut u64) -> u32 {
        PAGES.lock().unwrap().push(page);
        ROWS.lock().unwrap().push(Row::Slider((*s).changed, (*s).row as usize, (*s).count, (*s).initial));
        erui::OK
    }

    /// What the hotkey's button calls.
    static BUTTON: Mutex<Option<unsafe extern "C" fn(*mut c_void)>> = Mutex::new(None);

    unsafe extern "C" fn add_button(_: u64, _: u64, b: *const Button, _: *mut u64) -> u32 {
        *BUTTON.lock().unwrap() = Some((*b).pressed);
        erui::OK
    }

    #[test]
    fn every_row_changes_its_own_setting() {
        let start = Config { position: Position::MiddleRight, left: true, bottom: true, x: 53.0, move_ui: false, ..Config::DEFAULT };
        settings::change(|c| *c = start);
        let mut api = Api::empty();
        api.add_inline_choice = Some(add_choice);
        api.add_popup_choice = Some(add_choice);
        api.add_button = Some(add_button);
        api.add_custom_slider = Some(add_slider);
        api.set_value = Some(set_value);
        api.add_submenu = Some(add_submenu);
        unsafe { Page { api, provider: 1, page: 1 }.fill(start).unwrap() };
        let changed = |row: &Row, index: u32| unsafe {
            settings::change(|c| *c = start);
            match *row {
                Row::Choice(call, data, ..) => call(data as *mut c_void, index as u8),
                Row::Slider(call, data, count, _) => call(data as *mut c_void, &Moved { size: 48, flags: 0, provider: 1, handle: 1, index, count, reserved: [0; 2] }),
            }
            settings::now()
        };
        let rows = ROWS.lock().unwrap();
        for (row, first) in rows.iter().zip([
            Config { position: Position::TopRight, ..start }, Config { left: false, position: Position::Custom, ..start },
            Config { bottom: false, position: Position::Custom, ..start }, Config { x: 0.0, position: Position::Custom, ..start },
            Config { y: 0.0, position: Position::Custom, ..start }, Config { move_ui: true, ..start },
            Config { opacity: 10.0, ..start }, Config { size: 50.0, ..start },
        ]) {
            let (Row::Choice(.., count, _) | Row::Slider(.., count, _)) = *row;
            let initial = match *row { Row::Choice(.., i) => i.into(), Row::Slider(.., i) => i };
            assert!((2..=256).contains(&count) && matches!(row, Row::Slider(..)) || count <= 32, "{count} values");
            assert_eq!(changed(row, 0), first);
            assert_eq!(changed(row, initial), start, "starts on what is set now, even in between steps");
            assert_eq!(changed(row, 999), start, "nonsense changes nothing");
        }
        assert_eq!(*PAGES.lock().unwrap(), [1, 2, 2, 2, 2, 1, 1, 1], "the four custom ones are on a page of their own");
        assert_eq!(*SHOWN.lock().unwrap(), [(0, 6); 4], "only the four rows that move it switch Position to Custom");

        // The keys themselves are tried out in hotkey.rs. Nobody presses any here.
        assert!(hotkey::catching(false).is_none());
        unsafe { BUTTON.lock().unwrap().unwrap()(std::ptr::null_mut()) };
        assert_eq!(hotkey::catching(false), Some(None), "waits for a key");
        settings::change(|c| *c = Config::DEFAULT);
    }
}
