//! dicc.ini, next to the DLL. Only the values that changed are ever rewritten, so notes and
//! edits made by hand stay.

use crate::fight::View;
use std::io::ErrorKind;
use std::path::Path;

const HEADER: &str = "; Damage Indicator & Combat Counter";
/// Every setting's name in the file, and the note above it.
const SETTINGS: [(&str, &str); 10] = [
    ("key", "key: F1 to F12, or one letter or digit"),
    ("view", "view: feed (slots and feed), slots or off. The key changes this too."),
    ("position", "position: top, middle (below the debuff bars), bottom or custom"),
    ("vertical align", "vertical align: top or bottom. This, x and y are only used by position = custom."),
    ("x", "x: distance from the right side, in pixels of a 1080p screen (scaled up on bigger screens)"),
    ("y", "y: distance from the top or bottom, same pixels"),
    ("opacity", "opacity: 10 to 100, in percent"),
    ("size", "size: 50 to 150, in percent"),
    ("move debuff bars", "move debuff bars: moves the game's own to the lower middle. auto (only if DICC is set to that spot), always or never"),
    ("move loot", "move loot: the same for item pickups"),
];

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Position {
    Top,
    Middle,
    Bottom,
    /// Wherever `bottom`, `x` and `y` say.
    Custom,
}

impl Position {
    /// In the menu's order. The file has the same names in small letters.
    pub const ALL: [(Self, &str); 4] = [(Self::Top, "Top"), (Self::Middle, "Middle"), (Self::Bottom, "Bottom"), (Self::Custom, "Custom")];

    fn name(self) -> &'static str {
        Self::ALL.iter().find(|(p, _)| *p == self).map_or("", |(_, name)| name)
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

/// Where to draw, in pixels of a 1080p screen.
pub struct Place {
    pub right: bool,
    /// Starts at the bottom and stacks upwards.
    pub bottom: bool,
    /// Both from the edges it is aligned to.
    pub x: f32,
    pub y: f32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Config {
    /// Windows virtual key code.
    pub key: i32,
    pub view: View,
    pub position: Position,
    /// These three are the custom position.
    pub bottom: bool,
    pub x: f32,
    pub y: f32,
    /// Both in percent.
    pub opacity: f32,
    pub size: f32,
    pub bars: Move,
    pub loot: Move,
}

impl Config {
    pub const DEFAULT: Self = Self { key: 0x75, view: View::Feed, position: Position::Top, bottom: false, x: 50.0, y: 300.0, opacity: 65.0, size: 65.0, bars: Move::Auto, loot: Move::Auto };

    /// The presets go by the game's own layout, in menu/01_000_fe.gfx: status bars from 102 down,
    /// 35 each, pickups from 876 up, runes at about 990.
    pub fn place(&self) -> Place {
        let preset = Place { right: true, bottom: false, x: 10.0, y: 10.0 };
        match self.position {
            // Tight in the corner, which the debuff bars leave.
            Position::Top => preset,
            // Clear of five status bars. More than that at once is rare.
            Position::Middle => Place { y: 300.0, ..preset },
            // Just above the runes.
            Position::Bottom => Place { bottom: true, y: 80.0, ..preset },
            Position::Custom => Place { bottom: self.bottom, x: self.x, y: self.y, ..preset },
        }
    }
}

impl Default for Config {
    fn default() -> Self {
        Self::DEFAULT
    }
}

fn key_code(name: &str) -> Option<i32> {
    let name = name.to_ascii_uppercase();
    if let Some(number) = name.strip_prefix('F').and_then(|n| n.parse::<i32>().ok()) {
        return (1..=12).contains(&number).then_some(0x6f + number);
    }
    match name.as_bytes() {
        [c] if c.is_ascii_alphanumeric() => Some((*c).into()),
        _ => None,
    }
}

pub fn key_name(code: i32) -> String {
    match code {
        0x70..=0x7b => format!("F{}", code - 0x6f),
        _ => u8::try_from(code).map_or('?', char::from).to_string(),
    }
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
                "key" => config.key = key_code(value).unwrap_or(config.key),
                "view" => config.view = [View::Slots, View::Feed, View::Off].into_iter().find(|v| view_name(*v).eq_ignore_ascii_case(value)).unwrap_or(config.view),
                "position" => config.position = Position::ALL.into_iter().find(|(_, name)| name.eq_ignore_ascii_case(value)).map_or(config.position, |(p, _)| p),
                "vertical align" => config.bottom = value.eq_ignore_ascii_case("bottom"),
                "x" => config.x = number.unwrap_or(config.x),
                "y" => config.y = number.unwrap_or(config.y),
                "opacity" => config.opacity = number.map_or(config.opacity, |n| n.clamp(10.0, 100.0)),
                "move debuff bars" => config.bars = Move::parse(value).unwrap_or(config.bars),
                "move loot" => config.loot = Move::parse(value).unwrap_or(config.loot),
                _ => config.size = number.map_or(config.size, |n| n.clamp(50.0, 150.0)),
            }
        }
        config
    }

    fn value(&self, name: &str) -> String {
        match name {
            "key" => key_name(self.key),
            "view" => view_name(self.view).into(),
            "position" => self.position.name().to_lowercase(),
            "vertical align" => if self.bottom { "bottom" } else { "top" }.into(),
            "x" => self.x.to_string(),
            "y" => self.y.to_string(),
            "opacity" => self.opacity.to_string(),
            "move debuff bars" => self.bars.name(),
            "move loot" => self.loot.name(),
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
        let c = Config::parse("key = f10\r\nVertical Align = Bottom\r\nx = 12\r\ny = lots\r\nnonsense\r\nposition = Bottom\r\nview = Feed\r\nopacity = 80%\r\nsize = 900\r\nMove Loot = NEVER\r\nmove debuff bars = maybe");
        assert_eq!(c, Config { key: 0x79, view: View::Feed, position: Position::Bottom, bottom: true, x: 12.0, y: 300.0, opacity: 80.0, size: 150.0, bars: Move::Auto, loot: Move::Never });
        assert_eq!(Config::parse("\u{feff}key = K").key, 0x4b);
        assert_eq!(Config::parse("position = somewhere").position, Position::Top);
        for (position, name) in Position::ALL {
            assert_eq!(Config::parse(&format!("position = {name}")).position, position);
        }
        assert_eq!(Config::parse("key = F13").key, 0x75);
        assert_eq!(Config::parse("; key = F9").key, 0x75);
        for key in ["F1", "F12", "K", "7"] {
            assert_eq!(key_name(key_code(key).unwrap()), key);
        }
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
        assert_eq!(text.lines().count(), 6 + 7 * 2);
    }
}
