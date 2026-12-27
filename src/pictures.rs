//! Pictures for the graphics card: the fixed HUD art, and icons cut out of the mod's sheets.

use crate::files::{u32_at, Container, Outcome};
use std::collections::HashMap;
use std::path::Path;

/// Keys of the fixed art. Icons use their own number, which is always below these.
pub const PANEL: u32 = 0x10000;
pub const CURSOR: u32 = 0x10001;
pub const BAND: u32 = 0x10002;
pub const GOLD_LINE: u32 = 0x10003;
pub const FLASK: u32 = 0x10010;
pub const BLEED: u32 = 0x10011;
pub const FROST: u32 = 0x10012;
pub const POISON: u32 = 0x10013;
pub const ROT: u32 = 0x10014;
pub const SLEEP: u32 = 0x10015;
pub const MADNESS: u32 = 0x10016;
pub const DEATH_BLIGHT: u32 = 0x10017;
/// Soft dark patch behind text, made in code.
pub const SHADE: u32 = 0x10020;
/// Faint warm light behind an icon, or dark weapons vanish on a dark backdrop. Made in code.
pub const GLOW: u32 = 0x10022;
/// Even dark plate with a soft edge, made in code. The edge is a third of it on every side.
pub const PLATE: u32 = 0x10021;

/// Shown at 62px on a 1080p screen, 83px on 1440p.
const ICON_SIZE: usize = 96;
/// The game draws its icons brighter than they are stored.
const ICON_GAIN: f32 = 1.35;

/// Pixels ready for the graphics card, 4 bytes each.
pub struct Picture {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

impl Picture {
    fn brighter(mut self, gain: f32) -> Self {
        for pixel in self.rgba.chunks_exact_mut(4) {
            pixel[..3].iter_mut().for_each(|c| *c = (f32::from(*c) * gain).min(255.0) as u8);
        }
        self
    }
}

pub fn fixed(key: u32) -> Option<Picture> {
    let (file, gain): (&[u8], f32) = match key {
        SHADE => return Some(soft([0, 0, 0])),
        GLOW => return Some(soft([214, 200, 164])),
        PLATE => return Some(plate()),
        PANEL => (include_bytes!("../assets/hud/panel.png"), 1.0),
        CURSOR => (include_bytes!("../assets/hud/cursor.png"), 1.0),
        BAND => (include_bytes!("../assets/hud/band.png"), 1.0),
        GOLD_LINE => (include_bytes!("../assets/hud/gold-line.png"), 1.7),
        FLASK => (include_bytes!("../assets/hud/flask.png"), ICON_GAIN),
        BLEED => (include_bytes!("../assets/hud/bleed.png"), ICON_GAIN),
        FROST => (include_bytes!("../assets/hud/frost.png"), ICON_GAIN),
        POISON => (include_bytes!("../assets/hud/poison.png"), ICON_GAIN),
        ROT => (include_bytes!("../assets/hud/rot.png"), ICON_GAIN),
        SLEEP => (include_bytes!("../assets/hud/sleep.png"), ICON_GAIN),
        MADNESS => (include_bytes!("../assets/hud/madness.png"), ICON_GAIN),
        DEATH_BLIGHT => (include_bytes!("../assets/hud/death-blight.png"), ICON_GAIN),
        _ => return None,
    };
    let mut decoder = png::Decoder::new(std::io::Cursor::new(file));
    decoder.set_transformations(png::Transformations::EXPAND | png::Transformations::ALPHA);
    let mut reader = decoder.read_info().ok()?;
    let mut rgba = vec![0; reader.output_buffer_size()?];
    let info = reader.next_frame(&mut rgba).ok()?;
    rgba.truncate(info.buffer_size());
    Some(Picture { width: info.width, height: info.height, rgba }.brighter(gain))
}

/// One colour, solid in the middle and fading to nothing at the edges.
fn soft([r, g, b]: [u8; 3]) -> Picture {
    const SIZE: u32 = 48;
    let bell = |i: u32| {
        let t = 1.0 - ((i as f32 + 0.5) / SIZE as f32 * 2.0 - 1.0).abs();
        t * t * (3.0 - 2.0 * t)
    };
    let rgba = (0..SIZE * SIZE).flat_map(|i| [r, g, b, (255.0 * bell(i % SIZE) * bell(i / SIZE)) as u8]).collect();
    Picture { width: SIZE, height: SIZE, rgba }
}

fn plate() -> Picture {
    const SIZE: u32 = 48;
    let away = |i: u32| (1.0 - (i as f32 + 0.5).min(SIZE as f32 - i as f32 - 0.5) / (SIZE as f32 / 3.0)).max(0.0);
    let solid = |x: u32, y: u32| {
        let t = 1.0 - away(x).hypot(away(y)).min(1.0);
        t * t * (3.0 - 2.0 * t)
    };
    let rgba = (0..SIZE * SIZE).flat_map(|i| [7, 9, 12, (255.0 * solid(i % SIZE, i / SIZE)) as u8]).collect();
    Picture { width: SIZE, height: SIZE, rgba }
}

/// Where an icon sits on its sheet.
#[derive(Clone, Copy)]
struct Place {
    x: usize,
    y: usize,
    width: usize,
    height: usize,
}

/// An icon still compressed, the way it is stored: squares of 4x4 pixels in 16 bytes.
struct Icon {
    /// Where the icon starts inside its first square.
    place: Place,
    columns: usize,
    squares: Vec<u8>,
}

/// Every icon the catalog can show. They stay compressed until one is needed.
#[derive(Default)]
pub struct Icons(HashMap<u32, Icon>);

impl Icons {
    pub fn load(folder: &Path, wanted: impl Fn(u32) -> bool) -> Outcome<Self> {
        let mut sheets: HashMap<String, Vec<(u32, Place)>> = HashMap::new();
        Container::open(&folder.join("menu/hi/01_common.sblytbnd.dcx"))?.each(|_| true, |_, data| {
            let text = String::from_utf8_lossy(&data);
            let sheet = value(&text, "imagePath").and_then(|p| p.rsplit(['\\', '/']).next()).and_then(|f| f.split('.').next());
            let places = text.split("<SubTexture ").skip(1).filter_map(|tag| {
                let id = value(tag, "name")?.strip_prefix("MENU_ItemIcon_")?.split('.').next()?.parse().ok()?;
                let size = |name| value(tag, name)?.parse().ok();
                Some((id, Place { x: size("x")?, y: size("y")?, width: size("width")?, height: size("height")? }))
            });
            sheets.entry(sheet.unwrap_or_default().to_owned()).or_default().extend(places.filter(|(id, _)| wanted(*id)));
        })?;
        sheets.retain(|_, icons| !icons.is_empty());
        let mut found = HashMap::new();
        Container::open(&folder.join("menu/hi/01_common.tpf.dcx"))?.each(|name| sheets.contains_key(name), |name, data| {
            // BC7, the one format the game's icon sheets come in.
            if &data[84..88] == b"DX10" && matches!(u32_at(&data, 128), 97..=99) {
                let width = u32_at(&data, 16) as usize;
                found.extend(sheets[name].iter().map(|(id, place)| (*id, cut(&data[148..], width, *place))));
            }
        })?;
        Ok(Self(found))
    }

    pub fn len(&self) -> usize {
        self.0.len()
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub fn has(&self, id: u32) -> bool {
        self.0.contains_key(&id)
    }

    pub fn picture(&self, id: u32) -> Option<Picture> {
        let Icon { place, columns, squares } = self.0.get(&id)?;
        let stride = columns * 16;
        let mut pixels = vec![0; stride * (squares.len() / stride) * 4];
        for (i, square) in squares.chunks_exact(16).enumerate() {
            let corner = i / columns * 4 * stride + i % columns * 16;
            bcdec_rs::bc7(square, &mut pixels[corner..], stride);
        }
        // Colour counts by how solid a pixel is, or dark see-through edges would bleed into the icon.
        let icon: Vec<[f32; 4]> = (0..place.width * place.height)
            .map(|i| {
                let at = (place.y + i / place.width) * stride + (place.x + i % place.width) * 4;
                let [r, g, b, a] = [0, 1, 2, 3].map(|c| f32::from(pixels[at + c]));
                [r * a / 255.0, g * a / 255.0, b * a / 255.0, a]
            })
            .collect();
        // Each pass resizes one direction and turns the picture on its side.
        let turned = resize(&icon, place.width, ICON_SIZE);
        let small = resize(&turned, place.height, ICON_SIZE);
        let rgba = small.iter().flat_map(|[r, g, b, a]| [r, g, b, &(a * a / 255.0)].map(|c| if *a > 0.0 { (c * 255.0 / a).round().clamp(0.0, 255.0) as u8 } else { 0 })).collect();
        Some(Picture { width: ICON_SIZE as u32, height: ICON_SIZE as u32, rgba }.brighter(ICON_GAIN))
    }
}

/// `name="value"` out of a tag.
fn value<'a>(tag: &'a str, name: &str) -> Option<&'a str> {
    let from = tag.find(&format!("{name}=\""))? + name.len() + 2;
    tag[from..].split('"').next()
}

fn cut(sheet: &[u8], sheet_width: usize, place: Place) -> Icon {
    let (left, right) = (place.x / 4, (place.x + place.width).div_ceil(4));
    let rows = place.y / 4..(place.y + place.height).div_ceil(4);
    let line = sheet_width.div_ceil(4) * 16;
    let squares = rows.flat_map(|row| &sheet[row * line + left * 16..row * line + right * 16]).copied().collect();
    Icon { place: Place { x: place.x % 4, y: place.y % 4, ..place }, columns: right - left, squares }
}

/// Lanczos, which keeps small icons sharp. Rows of `from` pixels come out as columns of `to`.
fn resize(pixels: &[[f32; 4]], from: usize, to: usize) -> Vec<[f32; 4]> {
    const REACH: f32 = 3.0;
    let rows = pixels.len() / from;
    let scale = from as f32 / to as f32;
    let blur = scale.max(1.0);
    let wave = |x: f32| if x == 0.0 { 1.0 } else { (std::f32::consts::PI * x).sin() / (std::f32::consts::PI * x) };
    let mut out = Vec::with_capacity(to * rows);
    for i in 0..to {
        let middle = (i as f32 + 0.5) * scale;
        let first = (middle - REACH * blur).max(0.0) as usize;
        let last = ((middle + REACH * blur).ceil() as usize).min(from);
        let weights: Vec<f32> = (first..last)
            .map(|x| (x as f32 + 0.5 - middle) / blur)
            .map(|x| if x.abs() < REACH { wave(x) * wave(x / REACH) } else { 0.0 })
            .collect();
        let total: f32 = weights.iter().sum();
        for row in pixels.chunks_exact(from) {
            let mut sum = [0.0; 4];
            for (pixel, weight) in row[first..last].iter().zip(&weights) {
                (0..4).for_each(|c| sum[c] += pixel[c] * weight / total);
            }
            out.push(sum);
        }
    }
    out
}
