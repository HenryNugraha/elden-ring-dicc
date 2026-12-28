//! The "Both ends" design. All sizes are in pixels of a 1080p screen and scaled at the end.

use crate::catalog::Catalog;
use crate::config::{Config, Place};
use crate::coop::Mate;
use crate::hotkey::Hotkey;
use crate::fight::{Battle, Entry, Fight, Line, Source, Tally, View};
use crate::pictures;
use hudhook::imgui::{sys, Context, FontConfig, FontGlyphRanges, FontSource, TextureId};
use std::cell::RefCell;
use std::collections::HashMap;

const CREAM: u32 = 0xf4eddc;
const SOFT: u32 = 0xc9d0d8;
const RED: u32 = 0xf0836a;
const GREEN: u32 = 0xa9cf84;
/// Name and bar of each player, me first.
const PLAYERS: [(u32, u32); 6] =
    [(0xf0c184, 0xd08a35), (0xa9c8ec, 0x7f9fc2), (0xdcd0ad, 0xcbbf9f), (0xe6b39b, 0xb5684a), (0xa8c4c6, 0x64898d), (0xe3e6ea, 0x99a3ae)];

const SLOTS: usize = 5;
const TILE: [f32; 2] = [80.0, 95.0];
const TILE_GAP: f32 = 8.0;
/// The header and the feed are exactly as wide as the five slots.
const INNER: f32 = SLOTS as f32 * (TILE[0] + TILE_GAP) - TILE_GAP;
const HEAD_LINE: f32 = 42.0;
const HEAD_HEIGHT: f32 = 48.0;
const NAME_ROOM: f32 = 70.0;
const FEED_LINES: usize = 5;
const FEED_LINES_TOGETHER: usize = 6;
/// As tall as a line: the backdrops' soft edges already leave a thin gap between them.
const FEED_STEP: f32 = 34.0;
/// The same behind players and feed lines, so they look like one widget.
const PLATE_STRENGTH: f32 = 0.72;
/// The whole widget, fully faded in and with the opacity setting at 100%.
const OPACITY: f32 = 0.91;
const SLOTS_HEIGHT: f32 = HEAD_HEIGHT + 15.0 + TILE[1] + 23.0;
const PLAYER_GAP: f32 = 32.0;
const FEED_GAP: f32 = 14.0;
const NOTE_LINE: f32 = 26.0;
/// Names of players sharing one total, and the brace that joins them.
const SHARED_LINE: f32 = 32.0;
const BRACE: [f32; 2] = [13.0, 60.0];

/// Font sizes baked for this screen and size setting. Other sizes are scaled down from the next one up.
const BAKED: [f32; 7] = [17.0, 18.0, 19.0, 20.0, 23.0, 30.0, 40.0];
/// Latin letters with accents, general punctuation (dashes, quotes) and the minus sign.
static GLYPHS: [u32; 7] = [0x20, 0x17f, 0x2010, 0x2044, 0x2212, 0x2212, 0];

struct Face {
    fonts: Vec<(f32, *mut sys::ImFont)>,
    /// Line height and height above the baseline, both for a font size of 1.
    line: f32,
    ascent: f32,
}

pub struct Art {
    upright: Face,
    italic: Face,
    pub scale: f32,
    /// Scale the fonts were made for. The size setting can change after that.
    baked: f32,
    pub textures: HashMap<u32, Option<TextureId>>,
    /// Pictures asked for but not loaded yet.
    pub wanted: RefCell<Vec<u32>>,
}

// The font pointers belong to the imgui context, which lives as long as the overlay.
unsafe impl Send for Art {}
unsafe impl Sync for Art {}

/// Reads line metrics from a TrueType file, because imgui sizes fonts by line height
/// while the design sizes them by em.
fn metrics(ttf: &[u8]) -> Option<(f32, f32)> {
    let i16_at = |at: usize| Some(f32::from(i16::from_be_bytes(ttf.get(at..at + 2)?.try_into().ok()?)));
    let table = |tag: &[u8; 4]| {
        (0..usize::from(u16::from_be_bytes([ttf[4], ttf[5]]))).find_map(|i| {
            let entry = ttf.get(12 + i * 16..28 + i * 16)?;
            (&entry[..4] == tag).then(|| u32::from_be_bytes(entry[8..12].try_into().unwrap()) as usize)
        })
    };
    let em = i16_at(table(b"head")? + 18)?;
    let hhea = table(b"hhea")?;
    let (up, down) = (i16_at(hhea + 4)?, i16_at(hhea + 6)?);
    Some(((up - down) / em, up / em))
}

impl Face {
    fn load(ctx: &mut Context, scale: f32, files: [&str; 2], baked: &[f32]) -> Self {
        let ttf = files.iter().find_map(|f| std::fs::read(format!("C:/Windows/Fonts/{f}")).ok());
        let (line, ascent) = ttf.as_deref().and_then(metrics).unwrap_or((1.0, 0.8));
        let fonts = baked
            .iter()
            .map(|size| {
                let size_pixels = (size * line * scale).round();
                // Big letters are smooth without it, and would take up most of the memory.
                let finer = if size_pixels > 72.0 { 1 } else { 2 };
                let config = FontConfig { glyph_ranges: FontGlyphRanges::from_slice(&GLYPHS), oversample_h: finer, oversample_v: finer, ..FontConfig::default() };
                let source = match &ttf {
                    Some(data) => FontSource::TtfData { data, size_pixels, config: Some(config) },
                    None => FontSource::DefaultFontData { config: None },
                };
                let id = ctx.fonts().add_font(&[source]);
                let font = ctx.fonts().get_font(id).map_or(std::ptr::null(), |f| std::ptr::from_ref(f).cast::<sys::ImFont>());
                (*size, font.cast_mut())
            })
            .collect();
        Self { fonts, line, ascent }
    }

    fn font(&self, size: f32) -> *mut sys::ImFont {
        self.fonts.iter().find(|(baked, _)| *baked >= size - 0.4).or(self.fonts.last()).unwrap().1
    }

}

impl Art {
    pub fn new(ctx: &mut Context, screen_height: f32, size: f32) -> Self {
        let scale = screen_height / 1080.0;
        let baked = scale * size;
        // Garamond comes with Office, Georgia with every Windows.
        let upright = Face::load(ctx, baked, ["GARA.TTF", "georgia.ttf"], &BAKED);
        let italic = Face::load(ctx, baked, ["GARAIT.TTF", "georgiai.ttf"], &[17.0, 19.0]);
        Self { upright, italic, scale, baked, textures: HashMap::new(), wanted: RefCell::default() }
    }

    fn texture(&self, key: u32) -> Option<TextureId> {
        let found = self.textures.get(&key).copied();
        if found.is_none() {
            self.wanted.borrow_mut().push(key);
        }
        found.flatten()
    }
}

/// Draws with everything moved, scaled and faded the same way.
struct Pen<'a> {
    art: &'a Art,
    face: &'a Face,
    scale: f32,
    list: *mut sys::ImDrawList,
    alpha: f32,
}

fn at(x: f32, y: f32) -> sys::ImVec2 {
    sys::ImVec2 { x, y }
}

impl Pen<'_> {
    fn faded(&self, by: f32) -> Pen<'_> {
        Pen { alpha: self.alpha * by, ..*self }
    }

    fn italic(&self) -> Pen<'_> {
        Pen { face: &self.art.italic, ..*self }
    }

    fn colour(&self, rgb: u32, alpha: f32) -> u32 {
        let alpha = (self.alpha * alpha * 255.0).round() as u32;
        alpha << 24 | (rgb & 0xff) << 16 | rgb & 0xff00 | rgb >> 16
    }

    fn point(&self, x: f32, y: f32) -> sys::ImVec2 {
        at((x * self.scale).round(), (y * self.scale).round())
    }

    fn image(&self, key: u32, area: [f32; 4]) {
        self.image_part(key, area, [0.0, 1.0]);
    }

    /// Only the part of the picture between two points across its width (0 to 1).
    fn image_part(&self, key: u32, area: [f32; 4], across: [f32; 2]) {
        self.image_piece(key, area, across, [0.0, 1.0]);
    }

    fn image_piece(&self, key: u32, [x, y, w, h]: [f32; 4], [from, to]: [f32; 2], [top, bottom]: [f32; 2]) {
        let Some(id) = self.art.texture(key) else { return };
        unsafe {
            sys::ImDrawList_AddImage(self.list, id.id() as _, self.point(x, y), self.point(x + w, y + h), at(from, top), at(to, bottom), self.colour(0xffffff, 1.0));
        }
    }

    /// Dark plate behind a whole player, solid over `area` with a soft edge outside it.
    fn plate(&self, [x, y, w, h]: [f32; 4], strength: f32) {
        const EDGE: f32 = 18.0;
        const THIRD: f32 = 1.0 / 3.0;
        let pen = self.faded(strength);
        let cuts = |from: f32, size: f32| [(from - EDGE, EDGE, [0.0, THIRD]), (from, size, [0.5, 0.5]), (from + size, EDGE, [1.0 - THIRD, 1.0])];
        for (top, height, down) in cuts(y, h) {
            for (left, width, across) in cuts(x, w) {
                pen.image_piece(pictures::PLATE, [left, top, width, height], across, down);
            }
        }
    }

    /// The game's dark band, solid over the whole area and fading just outside it. Its own left
    /// end fades out much earlier, so the right end is used on both sides.
    fn band(&self, [x, y, w, h]: [f32; 4]) {
        let end = 18.0;
        let (x, w) = (x - 12.0, w + 24.0);
        self.image_part(pictures::BAND, [x, y, end, h], [1.0, 0.9]);
        self.image_part(pictures::BAND, [x + end, y, w - end * 2.0, h], [0.7, 0.7]);
        self.image_part(pictures::BAND, [x + w - end, y, end, h], [0.9, 1.0]);
    }

    /// Darkens the ground behind text. The ends keep their shape however wide it is.
    fn shade(&self, [x, y, w, h]: [f32; 4], strength: f32) {
        let end = (h * 0.6).min(w / 2.0);
        let pen = self.faded(strength);
        pen.image_part(pictures::SHADE, [x, y, end, h], [0.0, 0.5]);
        pen.image_part(pictures::SHADE, [x + end, y, w - end * 2.0, h], [0.5, 0.5]);
        pen.image_part(pictures::SHADE, [x + w - end, y, end, h], [0.5, 1.0]);
    }

    /// Dark at one side, clear at the other.
    fn fade_out(&self, [x, y, w, h]: [f32; 4], [left, right]: [f32; 2]) {
        let (left, right) = (self.colour(0x07090c, left), self.colour(0x07090c, right));
        unsafe { sys::ImDrawList_AddRectFilledMultiColor(self.list, self.point(x, y), self.point(x + w, y + h), left, right, right, left) }
    }

    fn fill(&self, [x, y, w, h]: [f32; 4], rgb: u32, alpha: f32) {
        unsafe { sys::ImDrawList_AddRectFilled(self.list, self.point(x, y), self.point(x + w, y + h), self.colour(rgb, alpha), 0.0, 0) }
    }

    fn font(&self, size: f32) -> *mut sys::ImFont {
        self.face.font(size * self.scale / self.art.baked)
    }

    fn width(&self, size: f32, text: &str) -> f32 {
        let mut out = at(0.0, 0.0);
        let ends = text.as_bytes().as_ptr_range();
        unsafe {
            sys::ImFont_CalcTextSizeA(&mut out, self.font(size), size * self.face.line * self.scale, f32::MAX, 0.0, ends.start.cast(), ends.end.cast(), std::ptr::null_mut());
        }
        out.x / self.scale
    }

    /// Text standing on `baseline`, with a dark edge so it reads over any background.
    fn text(&self, x: f32, baseline: f32, size: f32, rgb: u32, text: &str) {
        let pixels = size * self.face.line * self.scale;
        let top = self.point(x, baseline - self.face.ascent * size);
        let ends = text.as_bytes().as_ptr_range();
        let put = |dx: f32, dy: f32, colour: u32| unsafe {
            let s = self.scale;
            sys::ImDrawList_AddText_FontPtr(self.list, self.font(size), pixels, at(top.x + dx * s, top.y + dy * s), colour, ends.start.cast(), ends.end.cast(), 0.0, std::ptr::null());
        };
        for (reach, strength) in [(2.0, 0.13), (1.0, 0.34)] {
            for (dx, dy) in [(-1.0, 0.0), (1.0, 0.0), (0.0, -1.0), (0.0, 1.0), (-0.7, -0.7), (0.7, -0.7), (-0.7, 0.7), (0.7, 0.7)] {
                put(dx * reach, dy * reach + 0.5, self.colour(0, strength));
            }
        }
        // Twice, because the thin strokes of a serif font come out pale otherwise.
        put(0.0, 0.0, self.colour(rgb, 1.0));
        put(0.0, 0.0, self.colour(rgb, 1.0));
    }

    /// Right-pointing brace whose tip is in the middle.
    fn brace(&self, x: f32, y: f32) {
        let [w, h] = BRACE;
        for (thick, colour) in [(4.0, self.colour(0, 0.45)), (1.6, self.colour(CREAM, 1.0))] {
            for side in [-1.0, 1.0] {
                let p = |dx: f32, dy: f32| self.point(x + w * dx, y + h / 2.0 + side * h / 2.0 * dy);
                unsafe { sys::ImDrawList_AddBezierCubic(self.list, p(0.0, 1.0), p(0.7, 1.0), p(0.4, 0.06), p(1.0, 0.0), colour, thick * self.scale, 0) }
            }
        }
    }

    /// Baseline of text sitting in the middle of a line.
    fn baseline(&self, top: f32, line_height: f32, size: f32) -> f32 {
        top + (line_height - self.face.line * size) / 2.0 + self.face.ascent * size
    }

    fn clipped(&self, [x, y, w, h]: [f32; 4], draw: impl FnOnce()) {
        unsafe {
            sys::ImDrawList_PushClipRect(self.list, self.point(x, y), self.point(x + w, y + h), true);
            draw();
            sys::ImDrawList_PopClipRect(self.list);
        }
    }
}

pub fn number(n: i64) -> String {
    let digits = n.to_string();
    let mut out = String::new();
    for (i, digit) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i) % 3 == 0 {
            out.push(',');
        }
        out.push(digit);
    }
    out
}

fn big(n: i64) -> String {
    if n >= 1_000_000 { format!("{:.2}M", n as f64 / 1e6) } else { number(n) }
}

pub struct Scene<'a> {
    pub battle: &'a Battle,
    pub view: View,
    pub name: &'a str,
    pub mates: &'a [Mate],
    pub now: f64,
    pub alpha: f32,
}

/// One player on the screen.
struct Side<'a> {
    name: &'a str,
    /// Name and bar.
    colours: (u32, u32),
    fight: &'a Fight,
    total: (i64, f64),
    /// Their DICC isn't up, so only the total is known.
    missing: bool,
}

pub fn draw(art: &Art, names: &Catalog, config: &Config, screen: [f32; 2], scene: &Scene) {
    let idle = Fight::default();
    let here = |m: &Mate| scene.battle.with.contains(&m.id);
    let gone: Vec<u64> = scene.mates.iter().filter(|m| m.up == Some(false) && here(m)).map(|m| m.id).collect();
    let leftover = scene.battle.leftover(&gone);
    let mut sides = vec![Side { name: scene.name, colours: PLAYERS[0], fight: &scene.battle.me, total: known(&scene.battle.me), missing: false }];
    // Numbered before anyone is left out, so nobody's colour changes when a friend comes or goes.
    for (i, mate) in scene.mates.iter().enumerate().filter(|(_, m)| here(m)) {
        let fight = scene.battle.others.get(&mate.id).unwrap_or(&idle);
        let missing = gone.contains(&mate.id);
        sides.push(Side { name: &mate.name, colours: PLAYERS[(i + 1) % PLAYERS.len()], fight, total: if missing { leftover } else { known(fight) }, missing });
    }
    // With two or more missing, nothing says who did which part, so they share one total.
    let (shared, own): (Vec<&Side>, Vec<&Side>) = sides.iter().partition(|s| s.missing && gone.len() > 1);
    let lines = if sides.len() > 1 { FEED_LINES_TOGETHER } else { FEED_LINES };
    let shared_height = (shared.len() as f32 * SHARED_LINE).max(BRACE[1]);

    let mut height: f32 = own.iter().map(|s| height_of(s) + PLAYER_GAP).sum::<f32>() - PLAYER_GAP;
    if !shared.is_empty() {
        height += PLAYER_GAP + shared_height;
    }
    if scene.view == View::Feed {
        height += FEED_GAP + lines as f32 * FEED_STEP;
    }
    let [wide, tall] = screen.map(|s| s / art.scale);
    // A full session is taller than the screen, so everything shrinks until it fits.
    let place = config.place();
    let far = place.far;
    let fit = (config.size / 100.0).min((tall - far - place.y.min(place.near)) / height).max(0.3);
    // Wherever it was put, all of it stays on the screen.
    let (aside, off) = (place.x.min(wide - INNER * fit), place.y.min(tall - far - height * fit).max(0.0));
    let pen = Pen { art, face: &art.upright, scale: art.scale * fit, list: unsafe { sys::igGetBackgroundDrawList() }, alpha: scene.alpha * OPACITY * config.opacity / 100.0 };
    let x = if place.right { (wide - aside) / fit - INNER } else { aside / fit };
    // Cards go on one after another, away from the edge it is aligned to. Gives the card's top.
    let mut edge = if place.bottom { tall - off } else { off } / fit;
    let mut put = |gap: f32, height: f32| {
        let top = if place.bottom { edge - gap - height } else { edge + gap };
        edge = if place.bottom { top } else { top + height };
        top
    };
    for (i, side) in own.into_iter().enumerate() {
        let y = put(if i == 0 { 0.0 } else { PLAYER_GAP }, height_of(side));
        pen.plate([x - 6.0, y + 2.0, INNER + 12.0, height_of(side) - 4.0], PLATE_STRENGTH);
        header(&pen, x, y, side);
        if side.missing {
            note(&pen, x, y + HEAD_HEIGHT + 9.0, 19.0, NOTE_LINE, "\u{2014} This player's DICC is not up \u{2014}");
        } else {
            slots(&pen, names, x, y + HEAD_HEIGHT + 15.0, scene.now, side);
        }
    }
    if !shared.is_empty() {
        let y = put(PLAYER_GAP, shared_height);
        pen.plate([x - 6.0, y + 2.0, INNER + 12.0, shared_height - 4.0], PLATE_STRENGTH);
        together(&pen, x, y, shared_height, &shared, leftover);
    }
    if scene.view == View::Feed {
        let y = put(FEED_GAP, lines as f32 * FEED_STEP);
        feed(&pen, names, [x, y], &place, scene.now, &sides, lines);
    }
}

/// Asks for a new hotkey, then shows the one that was pressed.
pub fn hotkey(art: &Art, screen: [f32; 2], now: Hotkey, caught: Option<Hotkey>) {
    const WIDTH: f32 = 520.0;
    let pen = Pen { art, face: &art.upright, scale: art.scale, list: unsafe { sys::igGetForegroundDrawList() }, alpha: 1.0 };
    let middle = screen[0] / art.scale / 2.0;
    let line = |y: f32, size: f32, color: u32, text: &str| {
        let size = (size * (WIDTH - 40.0) / pen.width(size, text)).min(size);
        pen.text(middle - pen.width(size, text) / 2.0, y, size, color, text);
    };
    pen.plate([middle - WIDTH / 2.0, 480.0, WIDTH, 120.0], 0.95);
    match caught {
        Some(key) => {
            line(518.0, 18.0, SOFT, "New hotkey");
            line(562.0, 34.0, PLAYERS[0].0, &key.to_string());
        }
        None => {
            line(520.0, 26.0, CREAM, "Press the new hotkey");
            line(552.0, 18.0, SOFT, "Alone, or while holding Ctrl, Shift or Alt");
            line(580.0, 18.0, SOFT, &format!("Now it's {now}. Esc keeps it."));
        }
    }
}

/// Left, top, right and bottom of what the settings alone claim on a 1080p screen: my own card
/// with the feed. Friends, the view and fights don't count, so it only changes with the settings.
pub fn usual_area(config: &Config) -> [f32; 4] {
    area(config, SLOTS_HEIGHT + FEED_GAP + FEED_LINES as f32 * FEED_STEP)
}

/// The same if a friend's card may be there too.
pub fn area_with_friend(config: &Config) -> [f32; 4] {
    let alone = usual_area(config);
    let both = area(config, SLOTS_HEIGHT * 2.0 + PLAYER_GAP + FEED_GAP + FEED_LINES_TOGETHER as f32 * FEED_STEP);
    // Two cards can end up smaller than one, so narrower too.
    [alone[0].min(both[0]), alone[1].min(both[1]), alone[2].max(both[2]), alone[3].max(both[3])]
}

fn area(config: &Config, height: f32) -> [f32; 4] {
    let place = config.place();
    let far = place.far;
    let fit = (config.size / 100.0).min((1080.0 - far - place.y.min(place.near)) / height);
    let (width, height) = (INNER * fit, height * fit);
    let (aside, off) = (place.x.min(1920.0 - width), place.y.min(1080.0 - far - height).max(0.0));
    let left = if place.right { 1920.0 - aside - width } else { aside };
    let top = if place.bottom { 1080.0 - off - height } else { off };
    [left, top, left + width, top + height]
}

fn known(fight: &Fight) -> (i64, f64) {
    (fight.total(), fight.per_second())
}

fn height_of(side: &Side) -> f32 {
    if side.missing { HEAD_HEIGHT + 9.0 + NOTE_LINE } else { SLOTS_HEIGHT }
}

fn per_second(rate: f64) -> String {
    format!("{}/s", number(rate.round() as i64))
}

fn life(fight: &Fight) -> [(u32, String); 2] {
    [(RED, format!("\u{2212}{}", number(fight.taken))), (GREEN, format!("+{}", number(fight.healed)))]
}

/// Name on one end, total on the other, both the same size unless the name is long.
fn header(pen: &Pen, x: f32, y: f32, side: &Side) {
    let total = big(side.total.0);
    let [taken, healed] = life(side.fight);
    let small = [(SOFT, per_second(side.total.1)), taken, healed];
    let little = 20.0;
    let small_width: f32 = small.iter().map(|(_, t)| pen.width(little, t) + 12.0).sum();
    let total_width = pen.width(40.0, &total);
    let room = INNER - small_width - total_width - 12.0;
    let size = (40.0 * room / pen.width(40.0, side.name).max(1.0)).clamp(20.0, 40.0);
    let baseline = pen.baseline(y, HEAD_LINE, 40.0);
    pen.shade([x - 26.0, y - 10.0, INNER + 52.0, HEAD_HEIGHT + 20.0], 0.55);

    pen.clipped([x - 4.0, y - 8.0, room + 6.0, 70.0], || pen.text(x, baseline, size, side.colours.0, side.name));
    let mut next = x + pen.width(size, side.name).min(room) + 12.0;
    for (colour, text) in &small {
        pen.text(next, baseline, little, *colour, text);
        next += pen.width(little, text) + 12.0;
    }
    pen.text(x + INNER - total_width, baseline, 40.0, CREAM, &total);
    pen.image(pictures::GOLD_LINE, [x - 6.0, y + HEAD_HEIGHT, INNER + 12.0, 8.0]);
}

fn note(pen: &Pen, x: f32, y: f32, size: f32, line: f32, text: &str) {
    let pen = pen.italic();
    pen.shade([x - 18.0, y - 4.0, pen.width(size, text) + 36.0, line + 8.0], 0.55);
    pen.text(x, pen.baseline(y, line, size), size, SOFT, text);
}

/// Players whose damage can't be told apart: their names, a brace, and one total for all.
fn together(pen: &Pen, x: f32, y: f32, height: f32, sides: &[&Side], (total, rate): (i64, f64)) {
    const NOTE: &str = "\u{2014} Their DICC is not up \u{2014}";
    const GAP: f32 = 9.0;
    let (total, rate) = (big(total), per_second(rate));
    let total_width = pen.width(36.0, &total);
    let sum_width = (total_width + 10.0 + pen.width(18.0, &rate)).max(pen.italic().width(17.0, NOTE));
    let lives: Vec<_> = sides.iter().map(|s| life(s.fight)).collect();
    let column = |i: usize| lives.iter().map(|l| pen.width(18.0, &l[i].1)).fold(0.0, f32::max);
    let (taken, healed) = (column(0), column(1));
    let brace_room = BRACE[0] + 24.0;
    let room = INNER - sum_width - brace_room - taken - healed - GAP * 2.0;
    let widest = sides.iter().map(|s| pen.width(28.0, s.name)).fold(1.0, f32::max);
    let names = widest.min(room);
    pen.shade([x - 26.0, y - 8.0, INNER + 52.0, height + 16.0], 0.55);

    let top = y + (height - sides.len() as f32 * SHARED_LINE) / 2.0;
    for (i, (side, life)) in sides.iter().zip(&lives).enumerate() {
        let line = top + i as f32 * SHARED_LINE;
        let baseline = pen.baseline(line, SHARED_LINE, 28.0);
        let size = (28.0 * room / pen.width(28.0, side.name).max(1.0)).clamp(14.0, 28.0);
        pen.clipped([x - 4.0, line - 4.0, names + 6.0, SHARED_LINE + 8.0], || pen.text(x, baseline, size, side.colours.0, side.name));
        pen.text(x + names + GAP, baseline, 18.0, life[0].0, &life[0].1);
        pen.text(x + names + GAP * 2.0 + taken, baseline, 18.0, life[1].0, &life[1].1);
    }
    let brace = x + names + GAP * 2.0 + taken + healed + 12.0;
    pen.brace(brace, y + (height - BRACE[1]) / 2.0);
    let (left, line) = (brace + BRACE[0] + 12.0, y + (height - 58.0) / 2.0);
    let baseline = pen.baseline(line, 36.0, 36.0);
    pen.text(left, baseline, 36.0, CREAM, &total);
    pen.text(left + total_width + 10.0, baseline, 18.0, SOFT, &rate);
    let italic = pen.italic();
    italic.text(left, italic.baseline(line + 36.0, 22.0, 17.0), 17.0, SOFT, NOTE);
}

fn slots(pen: &Pen, names: &Catalog, x: f32, y: f32, now: f64, side: &Side) {
    let (top, rest) = side.fight.slots(SLOTS);
    let best = top.first().map_or(1, |t| t.damage).max(1) as f32;
    for i in 0..SLOTS {
        let left = x + i as f32 * (TILE[0] + TILE_GAP);
        match (top.get(i), rest) {
            (Some(tally), _) => {
                tile(pen, left, y, now, tally);
                source(pen, names, left, y, now, tally);
                pen.fill([left + 5.0, y + TILE[1] - 7.0, tally.damage as f32 / best * 70.0, 3.0], side.colours.1, 1.0);
            }
            (None, Some((count, sum))) if i == top.len() => {
                tile(pen, left, y, now, &sum);
                let text = format!("+{count}");
                pen.text(left + (TILE[0] - pen.width(26.0, &text)) / 2.0, pen.baseline(y, TILE[1], 26.0), 26.0, SOFT, &text);
            }
            _ => pen.faded(0.3).image(pictures::PANEL, [left, y, TILE[0], TILE[1]]),
        }
    }
}

/// The slot, its damage below, and the game's orange frame lighting up on a hit.
fn tile(pen: &Pen, x: f32, y: f32, now: f64, tally: &Tally) {
    pen.image(pictures::PANEL, [x, y, TILE[0], TILE[1]]);
    let glow = 1.0 - ((now - tally.last - 0.35) / 0.5).clamp(0.0, 1.0) as f32;
    if glow > 0.0 {
        pen.faded(glow).image(pictures::CURSOR, [x - 6.0, y - 5.0, TILE[0] + 12.0, TILE[1] + 10.0]);
    }
    let damage = number(tally.damage);
    let width = pen.width(19.0, &damage);
    pen.shade([x + (TILE[0] - width) / 2.0 - 14.0, y + TILE[1] - 4.0, width + 28.0, 31.0], 0.55);
    pen.text(x + (TILE[0] - width) / 2.0, pen.baseline(y + TILE[1], 23.0, 19.0), 19.0, CREAM, &damage);
}

/// Icon, and the name inside the slot. A name that doesn't fit waits, then scrolls round.
fn source(pen: &Pen, names: &Catalog, x: f32, y: f32, now: f64, tally: &Tally) {
    const GAP: f32 = 30.0;
    const SPEED: f32 = 24.0;
    let (name, icon) = names.describe(tally.source);
    if let Some(icon) = icon {
        pen.faded(0.34).image(pictures::GLOW, [x + 3.0, y, 74.0, 70.0]);
        pen.image(icon, [x + 9.0, y + 4.0, 62.0, 62.0]);
    }
    let label = [x + 4.0, y + TILE[1] - 30.0, TILE[0] - 8.0, 21.0];
    pen.fill(label, 0x07090c, 0.62);
    let baseline = pen.baseline(label[1], label[3], 17.0);
    let width = pen.width(17.0, name);
    if width <= NAME_ROOM {
        return pen.text(x + (TILE[0] - width) / 2.0, baseline, 17.0, CREAM, name);
    }
    let round = width + GAP;
    let half = f64::from(round / SPEED);
    let moved = ((now % (half * 2.0) - half).max(0.0) / half) as f32 * round;
    pen.clipped(label, || {
        pen.text(x + 7.0 - moved, baseline, 17.0, CREAM, name);
        pen.text(x + 7.0 - moved + round, baseline, 17.0, CREAM, name);
        let [x, y, w, h] = label;
        pen.fade_out([x + w - 14.0, y, 14.0, h], [0.0, 1.0]);
        if moved > 0.0 {
            pen.fade_out([x, y, 10.0, h], [1.0, 0.0]);
        }
    });
}

/// Everyone's latest, newest next to the cards. With more than one player each line says whose it is.
fn feed(pen: &Pen, names: &Catalog, [x, y]: [f32; 2], place: &Place, now: f64, sides: &[Side], lines: usize) {
    let mut latest: Vec<(&Side, &Entry)> = sides.iter().filter(|s| !s.missing).flat_map(|s| s.fight.feed(lines).map(move |e| (s, e))).collect();
    latest.sort_by(|(_, a), (_, b)| b.first.total_cmp(&a.first));
    for (i, (side, entry)) in latest.into_iter().take(lines).enumerate() {
        let left = 1.0 - ((now - entry.first) / 0.22).clamp(0.0, 1.0) as f32;
        let slide = left * left * if place.right { 26.0 } else { -26.0 };
        let old = ((now - entry.last - 2.5).clamp(0.0, 1.0)) as f32;
        let row = if place.bottom { lines - 1 - i } else { i };
        feed_line(pen, 1.0 - 0.38 * old, names, x + slide, y + row as f32 * FEED_STEP, entry, Some(side).filter(|_| sides.len() > 1));
    }
}

/// Older lines get dimmer, but the band behind them stays, or they'd be lost in a busy scene.
#[allow(clippy::too_many_arguments)]
fn feed_line(pen: &Pen, fresh: f32, names: &Catalog, x: f32, y: f32, entry: &Entry, whose: Option<&Side>) {
    const HEIGHT: f32 = 34.0;
    const ICON: f32 = 32.0;
    pen.faded(PLATE_STRENGTH).band([x, y, INNER, HEIGHT]);
    let bright = pen;
    let pen = &pen.faded(fresh);
    let (name, icon, colour, sign) = match entry.line {
        Line::Dealt(source) => {
            let (name, icon) = names.describe(source);
            (name, icon, CREAM, "")
        }
        Line::Taken(source) => {
            let (name, icon) = names.describe(source);
            (if source == Source::Other { "Lost HP" } else { name }, icon, RED, "\u{2212}")
        }
        Line::Healed(source) => {
            let (name, icon) = names.describe(source);
            (name, icon.or(Some(pictures::FLASK)), GREEN, "+")
        }
    };
    if let Some(icon) = icon {
        bright.faded(0.42).image(pictures::GLOW, [x + 3.0, y - 1.0, 52.0, HEIGHT + 2.0]);
        bright.image(icon, [x + 29.0 - ICON / 2.0, y + (HEIGHT - ICON) / 2.0, ICON, ICON]);
    }
    let amount = format!("{sign}{}", number(entry.amount));
    let amount_left = x + INNER - 14.0 - pen.width(23.0, &amount);
    let mut parts = vec![(colour, name.to_string())];
    if let Some(side) = whose {
        parts.insert(0, (side.colours.0, side.name.to_string()));
    }
    if entry.count > 1 {
        parts.push((SOFT, format!("x{}", entry.count)));
    }
    let width = |size: f32| parts.iter().map(|(_, t)| pen.width(size, t) + 5.0).sum::<f32>();
    let (left, room) = (x + 58.0, amount_left - x - 58.0 - 8.0);
    let size = (20.0 * room / width(20.0)).clamp(15.0, 20.0);
    let baseline = pen.baseline(y, HEIGHT, 20.0);
    pen.clipped([left - 4.0, y, room + 6.0, HEIGHT], || {
        let mut next = left;
        for (colour, text) in &parts {
            pen.text(next, baseline, size, *colour, text);
            next += pen.width(size, text) + 5.0;
        }
    });
    pen.text(amount_left, pen.baseline(y, HEIGHT, 23.0), 23.0, colour, &amount);
}

/// Every picture the overlay can need before the first hit.
pub fn always_needed() -> [u32; 8] {
    [pictures::SHADE, pictures::PLATE, pictures::GLOW, pictures::PANEL, pictures::CURSOR, pictures::BAND, pictures::GOLD_LINE, pictures::FLASK]
}
