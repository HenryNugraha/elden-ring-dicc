//! dicc.ini, next to the DLL. Only the values that changed are ever rewritten, so notes and
//! edits made by hand stay.

use crate::fight::View;
use crate::hotkey::Hotkey;
use std::io::ErrorKind;
use std::path::Path;

const HEADER: &str = "; Damage Indicator & Combat Counter";
/// Every setting's name in the file, and the note above it.
const SETTINGS: [(&str, &str); 16] = [
    ("key", "key: one key, with Ctrl, Shift or Alt in front if you like. Examples: F6, Ctrl+K, Shift+Num 1, Page Up, Mouse 4"),
    ("view", "view: feed (slots and feed), slots or off. The key changes this too."),
    ("position", "position: top-right, middle-right, bottom-right, top-left, middle-left, bottom-left or custom. On the left, top starts below your own HP bars and bottom ends above your gear."),
    ("horizontal align", "horizontal align: right or left. This and the next three are only used by position = custom."),
    ("vertical align", "vertical align: top or bottom. From the bottom it stacks upwards."),
    ("x", "x: distance from the side chosen in horizontal align, in pixels of a 1080p screen (scaled up on bigger screens)"),
    ("y", "y: distance from the top or bottom, same pixels"),
    ("opacity", "opacity: 10 to 100, in percent"),
    ("size", "size: 50 to 150, in percent"),
    ("move overlapping ui", "move overlapping ui: auto or never, the same as in the menu. Never leaves all of the game's UI alone, whatever the next five say."),
    ("move debuff bars", "move debuff bars: auto moves them to the lower middle if DICC would cover them. always moves them anyway, never leaves them alone. These five are only in this file, which is read when the game starts."),
    ("move loot", "move loot: the same for item pickups"),
    ("move compass", "move compass: the same, but to the top middle. Some HUD mods put it on the right."),
    ("move friend bars", "move friend bars: auto moves friends' health bars next to DICC if it would cover them, never leaves them alone"),
    ("move spirit ash bar", "move spirit ash bar: auto moves the health bar of your spirit ashes to the right of your gear if DICC would cover it, never leaves it alone"),
    ("log", "log: on or off (true or false and 1 or 0 work too, blank is off). On writes every hit to dicc.log, for finding out what went wrong. Read when the game starts."),
];

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Position {
    TopRight,
    MiddleRight,
    BottomRight,
    TopLeft,
    MiddleLeft,
    BottomLeft,
    /// Wherever `left`, `bottom`, `x` and `y` say.
    Custom,
}

impl Position {
    /// In the menu's order. The file has the same names in small letters.
    pub const ALL: [(Self, &str); 7] = [
        (Self::TopRight, "Top-Right"), (Self::MiddleRight, "Middle-Right"), (Self::BottomRight, "Bottom-Right"),
        (Self::TopLeft, "Top-Left"), (Self::MiddleLeft, "Middle-Left"), (Self::BottomLeft, "Bottom-Left"),
        (Self::Custom, "Custom"),
    ];

    fn name(self) -> &'static str {
        Self::ALL.iter().find(|(p, _)| *p == self).map_or("", |(_, name)| name)
    }

    /// Files from before there was a left side only say top, middle or bottom.
    fn parse(value: &str) -> Option<Self> {
        let value = value.to_lowercase().replace([' ', '_'], "-");
        Self::ALL.into_iter().find(|(_, name)| {
            let name = name.to_lowercase();
            name == value || name.strip_suffix("-right") == Some(&value)
        }).map(|(p, _)| p)
    }
}

/// When to move a part of the game's own HUD out of the way.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Move {
    /// Only if this widget is set to a spot that covers it.
    Auto,
    Always,
    Never,
}

impl Move {
    pub const ALL: [(Self, &str); 3] = [(Self::Auto, "Auto"), (Self::Always, "Always"), (Self::Never, "Never")];

    fn name(self) -> String {
        Self::ALL.iter().find(|(m, _)| *m == self).map_or("", |(_, name)| name).to_lowercase()
    }

    fn parse(value: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|(_, name)| name.eq_ignore_ascii_case(value)).map(|(m, _)| m)
    }
}

/// A session too tall for the screen slides towards the edge it is aligned to, then shrinks.
/// These are how close to that edge it may slide, and how close to the other one it may grow.
const FROM_TOP: [f32; 2] = [48.0, 20.0];
const FROM_BOTTOM: [f32; 2] = [100.0, 48.0];
/// On the left it stays between my own HP bars with a row of buffs, and my gear with the name of
/// a skill above it.
const BELOW_MY_BARS: f32 = 155.0;
const ABOVE_MY_GEAR: f32 = 420.0;

/// Where to draw, in pixels of a 1080p screen.
pub struct Place {
    pub right: bool,
    /// Starts at the bottom and stacks upwards.
    pub bottom: bool,
    /// Both from the edges it is aligned to.
    pub x: f32,
    pub y: f32,
    /// How close to that edge it may slide, and how close to the other one it may grow.
    pub near: f32,
    pub far: f32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Config {
    pub key: Hotkey,
    pub view: View,
    pub position: Position,
    /// These four are the custom position.
    pub left: bool,
    pub bottom: bool,
    pub x: f32,
    pub y: f32,
    /// Both in percent.
    pub opacity: f32,
    pub size: f32,
    /// Whether the next five count at all.
    pub move_ui: bool,
    /// These are only in the file, not in the menu.
    pub bars: Move,
    pub loot: Move,
    pub compass: Move,
    /// Friends' health bars and the one of my spirit ashes. True is auto.
    pub friends: bool,
    pub ashes: bool,
    pub log: bool,
}

impl Config {
    pub const DEFAULT: Self = Self { key: Hotkey::alone(0x75), view: View::Feed, position: Position::TopRight, left: false, bottom: false, x: 50.0, y: 300.0, opacity: 70.0, size: 70.0, move_ui: true, bars: Move::Auto, loot: Move::Auto, compass: Move::Auto, friends: true, ashes: true, log: false };

    /// The presets go by the game's own layout, in menu/01_000_fe.gfx: status bars from 102 down,
    /// 35 each, pickups from 876 up, runes at about 990. On the left: my bars down to 104, a row
    /// of buffs to 143, the name of a skill just chosen from 674, my gear from 777.
    pub fn place(&self) -> Place {
        let preset = |right, bottom, y| {
            let [near, far] = match (right, bottom) {
                (true, false) => FROM_TOP,
                (true, true) => FROM_BOTTOM,
                (false, false) => [BELOW_MY_BARS, ABOVE_MY_GEAR],
                (false, true) => [ABOVE_MY_GEAR, BELOW_MY_BARS],
            };
            Place { right, bottom, x: 10.0, y, near, far }
        };
        match self.position {
            // Tight in the corner, which the debuff bars leave.
            Position::TopRight => preset(true, false, 10.0),
            // Clear of five status bars. More than that at once is rare.
            Position::MiddleRight => preset(true, false, 300.0),
            // Just above the runes.
            Position::BottomRight => preset(true, true, 80.0),
            Position::TopLeft => preset(false, false, BELOW_MY_BARS),
            Position::MiddleLeft => preset(false, false, 300.0),
            Position::BottomLeft => preset(false, true, ABOVE_MY_GEAR),
            // The player chose this spot, so on the left it may cover what the presets there don't.
            Position::Custom => Place { right: !self.left, x: self.x, ..preset(true, self.bottom, self.y) },
        }
    }
}

impl Default for Config {
    fn default() -> Self {
        Self::DEFAULT
    }
}

/// Settings that are auto or never.
fn auto(value: &str) -> Option<bool> {
    match value.to_lowercase().as_str() {
        "auto" | "on" | "true" | "1" => Some(true),
        "never" | "off" | "false" | "0" => Some(false),
        _ => None,
    }
}

fn auto_name(auto: bool) -> String {
    if auto { "auto" } else { "never" }.into()
}

/// Which setting a line of the file is about, and its value.
fn setting(line: &str) -> Option<(&'static str, &str)> {
    // Some editors put an invisible mark at the start of a file.
    let (name, value) = line.trim_start_matches('\u{feff}').split_once('=')?;
    let (known, _) = SETTINGS.iter().find(|(known, _)| name.trim().eq_ignore_ascii_case(known))?;
    Some((known, value.trim()))
}

impl Config {
    /// Anything missing or misspelled keeps its default.
    pub fn parse(text: &str) -> Self {
        let mut config = Self::default();
        for (name, value) in text.lines().filter_map(setting) {
            let number = value.trim_end_matches('%').trim().parse::<f32>().ok().filter(|n| n.is_finite());
            match name {
                "key" => config.key = Hotkey::parse(value).unwrap_or(config.key),
                "view" => config.view = [View::Slots, View::Feed, View::Off].into_iter().find(|v| view_name(*v).eq_ignore_ascii_case(value)).unwrap_or(config.view),
                "position" => config.position = Position::parse(value).unwrap_or(config.position),
                "horizontal align" => config.left = value.eq_ignore_ascii_case("left"),
                "vertical align" => config.bottom = value.eq_ignore_ascii_case("bottom"),
                "x" => config.x = number.unwrap_or(config.x),
                "y" => config.y = number.unwrap_or(config.y),
                "opacity" => config.opacity = number.map_or(config.opacity, |n| n.clamp(10.0, 100.0)),
                "move overlapping ui" => config.move_ui = auto(value).unwrap_or(config.move_ui),
                "move debuff bars" => config.bars = Move::parse(value).unwrap_or(config.bars),
                "move loot" => config.loot = Move::parse(value).unwrap_or(config.loot),
                "move compass" => config.compass = Move::parse(value).unwrap_or(config.compass),
                "move friend bars" => config.friends = auto(value).unwrap_or(config.friends),
                "move spirit ash bar" => config.ashes = auto(value).unwrap_or(config.ashes),
                "log" => config.log = ["on", "true", "1"].iter().any(|yes| value.eq_ignore_ascii_case(yes)),
                _ => config.size = number.map_or(config.size, |n| n.clamp(50.0, 150.0)),
            }
        }
        config
    }

    fn value(&self, name: &str) -> String {
        match name {
            "key" => self.key.to_string(),
            "view" => view_name(self.view).into(),
            "position" => self.position.name().to_lowercase(),
            "horizontal align" => if self.left { "left" } else { "right" }.into(),
            "vertical align" => if self.bottom { "bottom" } else { "top" }.into(),
            "x" => self.x.to_string(),
            "y" => self.y.to_string(),
            "opacity" => self.opacity.to_string(),
            "move overlapping ui" => auto_name(self.move_ui),
            "move debuff bars" => self.bars.name(),
            "move loot" => self.loot.name(),
            "move compass" => self.compass.name(),
            "move friend bars" => auto_name(self.friends),
            "move spirit ash bar" => auto_name(self.ashes),
            "log" => if self.log { "on" } else { "off" }.into(),
            _ => self.size.to_string(),
        }
    }

    /// The file's text with everything that changed since `before`, and any setting it lacks.
    fn written_into(&self, text: &str, before: &Self) -> String {
        let mut lines: Vec<String> = text.lines().map(str::to_owned).collect();
        for (name, note) in SETTINGS {
            let line = format!("{name} = {}", self.value(name));
            let mut found = false;
            for old in lines.iter_mut().filter(|l| setting(l).is_some_and(|(n, _)| n == name)) {
                found = true;
                if self.value(name) != before.value(name) {
                    old.clone_from(&line);
                }
            }
            if !found {
                lines.extend([format!("; {note}"), line]);
            }
        }
        lines.join("\r\n") + "\r\n"
    }

    /// Reads the file, or writes it if there is none. An older file gets the settings it lacks.
    pub fn load(path: &Path) -> Self {
        let config = std::fs::read(path).map_or(Self::DEFAULT, |bytes| Self::parse(&String::from_utf8_lossy(&bytes)));
        // Playing with a file that can't be written still works, it just isn't kept.
        let _ = config.save(path, &config);
        config
    }

    pub fn save(&self, path: &Path, before: &Self) -> std::io::Result<()> {
        let old = match std::fs::read(path) {
            Ok(bytes) => String::from_utf8_lossy(&bytes).into_owned(),
            Err(why) if why.kind() == ErrorKind::NotFound => HEADER.into(),
            Err(why) => return Err(why),
        };
        let new = self.written_into(&old, before);
        if new == old {
            return Ok(());
        }
        // Swapped in whole, so a crash halfway can't leave half a file.
        let part = path.with_extension("ini.new");
        std::fs::write(&part, new)?;
        std::fs::rename(&part, path)
    }
}

fn view_name(view: View) -> &'static str {
    match view {
        View::Slots => "slots",
        View::Feed => "feed",
        View::Off => "off",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_written_file_means_the_defaults() {
        let text = Config::DEFAULT.written_into(HEADER, &Config::DEFAULT);
        assert_eq!(Config::parse(&text), Config::DEFAULT);
        assert_eq!(text.lines().count(), 1 + SETTINGS.len() * 2);
        assert_eq!(Config::DEFAULT.written_into(&text, &Config::DEFAULT), text, "nothing changed, nothing rewritten");
    }

    #[test]
    fn reads_changes_and_survives_typos() {
        let c = Config::parse("key = f10\r\nVertical Align = Bottom\r\nx = 12\r\ny = lots\r\nnonsense\r\nposition = Bottom\r\nview = Feed\r\nopacity = 80%\r\nsize = 900\r\nMove Loot = NEVER\r\nmove debuff bars = maybe\r\nMove Compass = Always\r\nMove Overlapping UI = Never\r\nHorizontal Align = LEFT\r\nMove Friend Bars = Always\r\nMove Spirit Ash Bar = never\r\nLog = On");
        assert_eq!(c, Config { key: Hotkey::alone(0x79), view: View::Feed, position: Position::BottomRight, left: true, bottom: true, x: 12.0, y: 300.0, opacity: 80.0, size: 150.0, move_ui: false, bars: Move::Auto, loot: Move::Never, compass: Move::Always, friends: true, ashes: false, log: true });
        assert_eq!(Config::parse("\u{feff}key = ctrl + k").key.to_string(), "Ctrl+K");
        assert_eq!(Config::parse("position = somewhere").position, Position::TopRight);
        for (position, name) in Position::ALL {
            for name in [name.to_owned(), name.to_uppercase(), name.replace('-', " "), name.replace("-Right", "")] {
                assert_eq!(Config::parse(&format!("position = {name}")).position, position, "{name}");
            }
        }
        assert_eq!(Config::parse("key = F33").key, Config::DEFAULT.key);
        for (value, on) in [("on", true), ("True", true), ("1", true), ("off", false), ("FALSE", false), ("0", false), ("", false), ("maybe", false)] {
            let text = format!("log = {value}");
            assert_eq!(Config::parse(&text).log, on, "{text}");
            let kept = Config::parse(&text).written_into(&text, &Config::parse(&text));
            assert!(kept.starts_with(&format!("{text}\r\n")) && kept.matches("\r\nlog = ").count() == 0, "stays as it was written: {kept}");
        }
        let blank: String = SETTINGS.iter().map(|(name, _)| format!("{name} =\r\n")).collect();
        assert_eq!(Config::parse(&blank), Config::DEFAULT, "blank means the default");
        assert_eq!(Config::parse("; key = F9").key, Config::DEFAULT.key);
    }

    #[test]
    fn saving_keeps_what_was_written_by_hand() {
        let old = "; mine\r\nkey = F6\r\n; note\r\nhorizontal align = right\r\nx = 50\r\ny = 48\r\n";
        let before = Config::parse(old);
        // x was edited in the file while playing, then F6 chose another view.
        let edited = old.replace("x = 50", "x = 77");
        let text = Config { view: View::Off, ..before }.written_into(&edited, &before);
        assert!(text.starts_with(&edited), "{text}");
        assert_eq!(Config::parse(&text), Config { view: View::Off, x: 77.0, ..before });
        let text = Config { y: 200.0, ..before }.written_into(&text, &before);
        assert_eq!((Config::parse(&text).y, Config::parse(&text).x), (200.0, 77.0));
        assert_eq!(text.lines().count(), 6 + 12 * 2);
    }
}
