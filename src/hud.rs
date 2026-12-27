//! Moves the game's own debuff bars and pickups out of DICC's way. Only the settings decide
//! where they go, never whether DICC is on screen, so nothing jumps when a fight starts.

use crate::config::{Config, Move};
use crate::{draw, game, hooks, log, settings};
use hudhook::mh::MH_EnableHook;
use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};
use std::sync::Mutex;

/// Left, top, right and bottom, in pixels of the game's 1920x1080 layout.
type Area = [f32; 4];

struct Piece {
    name: &'static std::ffi::CStr,
    /// What it usually covers, seen from its own position: five debuff bars, three pickups.
    covers: Area,
    /// Lower middle, just above the boss's name.
    lower_middle: [f32; 2],
    /// The same, one floor up, for when the other piece is there too.
    above: [f32; 2],
}

// Positions are from menu/01_000_fe.gfx.
const BARS: Piece = Piece { name: c"ConditionGaugeList", covers: [770.0, -120.0, 1295.0, 57.0], lower_middle: [-123.5, 786.45], above: [-123.5, 786.45] };
const LOOT: Piece = Piece { name: c"GetItemLog", covers: [0.0, -132.0, 468.0, 56.0], lower_middle: [726.0, 752.0], above: [726.0, 609.0] };

/// Where a piece was before we touched it, and where we put it.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Spot {
    home: Option<[f32; 2]>,
    put: Option<[f32; 2]>,
}

fn near(a: [f32; 2], b: [f32; 2]) -> bool {
    (a[0] - b[0]).abs() < 0.1 && (a[1] - b[1]).abs() < 0.1
}

impl Spot {
    /// Anywhere we didn't put it is its home: a fresh HUD after loading, or another mod's place.
    fn seen(&mut self, at: [f32; 2]) -> [f32; 2] {
        if self.home.is_none() || !self.put.is_some_and(|put| near(put, at)) {
            *self = Self { home: Some(at), put: None };
        }
        self.home.unwrap_or(at)
    }
}

fn leaves(how: Move, piece: &Piece, home: [f32; 2], dicc: Area) -> bool {
    let [left, top, right, bottom] = piece.covers;
    let area = [home[0] + left, home[1] + top, home[0] + right, home[1] + bottom];
    match how {
        Move::Always => true,
        Move::Never => false,
        Move::Auto => area[0] < dicc[2] && dicc[0] < area[2] && area[1] < dicc[3] && dicc[1] < area[3],
    }
}

/// Where the debuff bars and the pickups belong with these settings.
fn targets(config: &Config, [bars, loot]: [[f32; 2]; 2]) -> [[f32; 2]; 2] {
    let dicc = draw::usual_area(config);
    let (move_bars, move_loot) = (leaves(config.bars, &BARS, bars, dicc), leaves(config.loot, &LOOT, loot, dicc));
    [
        if move_bars { BARS.lower_middle } else { bars },
        match (move_loot, move_bars) {
            (true, true) => LOOT.above,
            (true, false) => LOOT.lower_middle,
            _ => loot,
        },
    ]
}

type UpdateFn = unsafe extern "system" fn(usize, f32);
type FindFn = unsafe extern "system" fn(usize, *mut Child, *const i8) -> usize;
type PlaceFn = unsafe extern "system" fn(usize, f32, f32) -> usize;
type DropFn = unsafe extern "system" fn(usize);
type InfoFn = unsafe extern "system" fn(usize, usize, *mut Info) -> u8;

static BASE: AtomicUsize = AtomicUsize::new(0);
static UPDATE: AtomicUsize = AtomicUsize::new(0);

/// The game's handle to one named part of the HUD.
#[repr(C, align(16))]
struct Child([u8; 0x80]);
const VALUE: usize = 0x28;

/// Scaleform's DisplayInfo. It starts with x and y; two matrices must begin as identity.
#[repr(C, align(16))]
struct Info([u8; 0x100]);

impl Info {
    fn new() -> Self {
        let mut bytes = [0; 0x100];
        for one in [0x60, 0x74, 0x88, 0x90, 0xa4, 0xb8, 0xcc] {
            bytes[one..one + 4].copy_from_slice(&1f32.to_le_bytes());
        }
        Self(bytes)
    }
}

/// Runs `work` with a piece's position and a way to change it. Nothing happens if it's missing.
unsafe fn with_piece(base: usize, hud: usize, piece: &Piece, work: impl FnOnce([f32; 2]) -> Option<[f32; 2]>) {
    let find: FindFn = std::mem::transmute(base + game::HUD_FIND.rva);
    let place: PlaceFn = std::mem::transmute(base + game::HUD_PLACE.rva);
    let release: DropFn = std::mem::transmute(base + game::HUD_RELEASE.rva);
    let mut child = Child([0; 0x80]);
    find(hud, &mut child, piece.name.as_ptr().cast());
    let value = std::ptr::from_ref(&child) as usize + VALUE;
    let (owner, kind, data): (usize, u32, usize) = (game::read(value, 0x18), game::read(value, 0x20), game::read(value, 0x28));
    // 10 is something that can be drawn. A HUD without this part gives an empty value.
    if kind & 0x8f == 10 && owner != 0 && data != 0 {
        let table: usize = game::read(owner, 0);
        let get_info: InfoFn = std::mem::transmute(game::read::<usize>(table, 0xd8));
        let mut info = Info::new();
        get_info(owner, data, &mut info);
        let at = |i: usize| f64::from_le_bytes(info.0[i..i + 8].try_into().unwrap()) as f32;
        if let Some([x, y]) = work([at(0), at(8)]) {
            place(value, x, y);
        }
    }
    release(value);
}

struct State {
    spots: [Spot; 2],
    hud: usize,
    config: Option<Config>,
    frames: u32,
}
static STATE: Mutex<State> = Mutex::new(State { spots: [Spot { home: None, put: None }; 2], hud: 0, config: None, frames: 0 });

/// The game's own HUD update, under its own lock: the one moment its parts are safe to touch.
unsafe extern "system" fn on_update(hud: usize, delta: f32) {
    let original: UpdateFn = std::mem::transmute(UPDATE.load(Relaxed));
    original(hud, delta);
    let config = settings::now();
    let mut state = STATE.lock().unwrap();
    state.frames += 1;
    // Looking twice a second is enough, except right after a change or a new HUD.
    if state.hud == hud && state.config == Some(config) && state.frames < 30 {
        return;
    }
    if state.hud != hud {
        state.spots = Default::default();
    }
    (state.hud, state.config, state.frames) = (hud, Some(config), 0);
    let base = BASE.load(Relaxed);
    let mut homes = [None; 2];
    for (i, piece) in [&BARS, &LOOT].into_iter().enumerate() {
        with_piece(base, hud, piece, |at| {
            homes[i] = Some(state.spots[i].seen(at));
            None
        });
    }
    let [Some(bars), Some(loot)] = homes else { return };
    let wanted = targets(&config, [bars, loot]);
    for (i, piece) in [&BARS, &LOOT].into_iter().enumerate() {
        with_piece(base, hud, piece, |at| {
            let go = (!near(at, wanted[i])).then_some(wanted[i])?;
            state.spots[i].put = Some(go);
            log::line(&format!("HUD: {} from {at:?} to {go:?}", piece.name.to_string_lossy()));
            Some(go)
        });
    }
}

/// Without this DICC still works, the game's HUD just stays where it is.
pub unsafe fn install(base: usize) -> Result<(), String> {
    for site in [&game::HUD_FIND, &game::HUD_PLACE, &game::HUD_RELEASE] {
        let head: [u8; 12] = game::read(base + site.rva, 0);
        // A jump at the start is another mod's hook, which is fine to call through.
        if head != site.head && head[0] != 0xe9 && head[..2] != [0xff, 0x25] {
            return Err(format!("'{}' looks different in this game version", site.name));
        }
    }
    BASE.store(base, Relaxed);
    let target = hooks::hook(base, &game::HUD_UPDATE, on_update as *mut _, &UPDATE)?;
    MH_EnableHook(target).ok().map_err(|e| format!("could not switch it on: {e:?}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::Position;
    use crate::fight::View;

    const HOMES: [[f32; 2]; 2] = [[557.5, 222.45], [1409.0, 820.0]];

    fn moved(config: Config) -> [bool; 2] {
        let to = targets(&config, HOMES);
        [to[0] != HOMES[0], to[1] != HOMES[1]]
    }

    #[test]
    fn auto_moves_only_what_the_preset_covers() {
        for (position, expected) in [(Position::Top, [true, false]), (Position::Middle, [false, false]), (Position::Bottom, [false, true])] {
            for view in [View::Slots, View::Feed, View::Off] {
                assert_eq!(moved(Config { position, view, ..Config::DEFAULT }), expected, "{position:?} {view:?}");
            }
        }
    }

    #[test]
    fn auto_follows_a_custom_place_and_the_size() {
        let custom = Config { position: Position::Custom, x: 1000.0, y: 48.0, ..Config::DEFAULT };
        assert_eq!(moved(custom), [false, false], "beside them");
        assert_eq!(moved(Config { x: 50.0, ..custom }), [true, false]);
        assert_eq!(moved(Config { x: 50.0, y: 600.0, ..custom }), [false, true]);
        assert_eq!(moved(Config { position: Position::Middle, size: 150.0, ..Config::DEFAULT }), [false, true], "bigger reaches further");
    }

    #[test]
    fn always_and_never_win_and_loot_makes_room() {
        let top = Config { position: Position::Top, ..Config::DEFAULT };
        assert_eq!(moved(Config { bars: Move::Never, ..top }), [false, false]);
        assert_eq!(targets(&Config { loot: Move::Always, ..top }, HOMES), [BARS.lower_middle, LOOT.above]);
        assert_eq!(targets(&Config { bars: Move::Never, loot: Move::Always, ..top }, HOMES), [HOMES[0], LOOT.lower_middle]);
    }

    #[test]
    fn auto_leaves_what_another_mod_already_moved() {
        let elsewhere = [[-600.0, 500.0], HOMES[1]];
        assert_eq!(targets(&Config { position: Position::Top, ..Config::DEFAULT }, elsewhere), elsewhere);
    }

    #[test]
    fn goes_back_home_and_notices_a_fresh_hud() {
        let mut spot = Spot::default();
        assert_eq!(spot.seen(HOMES[0]), HOMES[0]);
        spot.put = Some(BARS.lower_middle);
        assert_eq!(spot.seen(BARS.lower_middle), HOMES[0], "still knows where it came from");
        assert_eq!(spot.seen([10.0, 20.0]), [10.0, 20.0], "something else moved it");
    }
}
