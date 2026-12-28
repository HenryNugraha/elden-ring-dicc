//! Moves the game's own debuff bars, pickups, compass and allies' bars out of DICC's way. Only the settings decide
//! where they go, never whether DICC is on screen, so nothing jumps when a fight starts.

use crate::config::{Config, Move};
use crate::{draw, game, hooks, log, settings};
use hudhook::mh::MH_EnableHook;
use std::ffi::CStr;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering::Relaxed};
use std::sync::Mutex;

/// Left, top, right and bottom, in pixels of the game's 1920x1080 layout.
type Area = [f32; 4];

/// A part of the HUD as another mod, or the game, laid it out.
struct Piece {
    name: &'static CStr,
    /// The part it is inside of, if any. Its own position counts from there.
    parent: Option<&'static CStr>,
    /// Where its rows are is read from the HUD, because mods turn, stack and move them. Without
    /// any, `row` counts from the piece itself.
    rows: &'static [&'static CStr],
    /// What one row covers and where its middle is, seen from its own position.
    row: Area,
    middle: f32,
    /// How low it may go in the middle of the screen.
    floor: f32,
}

// Sizes are from menu/01_000_fe.gfx. Nobody has more than five debuff bars at once. These two
// go to the lower middle, just above the boss's name.
const BARS: Piece = Piece {
    name: c"ConditionGaugeList",
    parent: None,
    rows: &[c"ConditionGaugeList/Item_0_0", c"ConditionGaugeList/Item_1_0", c"ConditionGaugeList/Item_2_0", c"ConditionGaugeList/Item_3_0", c"ConditionGaugeList/Item_4_0"],
    row: [-35.0, -24.0, 490.0, 24.0],
    middle: 177.0,
    floor: 852.0,
};
/// Three pickups. The game moves these rows itself, always upwards from the piece.
const LOOT: Piece = Piece { name: c"GetItemLog", parent: None, rows: &[], row: [0.0, -132.0, 468.0, 56.0], middle: 234.0, floor: 808.0 };
/// Goes to the top middle, where the game has it by itself.
const COMPASS: Piece = Piece {
    name: c"PlayerHUD/PersonalCompass",
    parent: Some(c"PlayerHUD"),
    rows: &[c"PlayerHUD/PersonalCompass/_"],
    row: [-198.0, -25.0, 212.0, 72.0],
    middle: 7.0,
    floor: 177.0,
};

/// These two are on the left, where only DICC's spots on that side get in their way.
const fn on_the_left(name: &'static CStr, row: Area) -> Piece {
    Piece { name, parent: None, rows: &[], row, middle: 0.0, floor: 0.0 }
}
/// One friend: health bar, damage and a name of usual length.
const FRIENDS: Piece = on_the_left(c"RemotePCTag0", [-107.0, -65.0, 140.0, 40.0]);
/// More friends than this don't fit in a session.
const MOST_FRIENDS: usize = 5;
/// Its picture and name, then a health bar for each of up to five ashes.
const ASHES: Piece = on_the_left(c"Buddy", [11.0, -39.0, 270.0, 90.0]);
const BESIDE_GAP: f32 = 20.0;
/// Left and top of the free room right of the gear, level with the right hand's weapon. The names
/// of the chosen spell and item are above and below it.
const BESIDE_GEAR: [f32; 2] = [328.0, 867.0];

/// Where something is inside its parent, how far it is turned (in degrees) and its scale.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Pose {
    at: [f32; 2],
    turn: f32,
    scale: [f32; 2],
}

impl Pose {
    /// A point inside it, as its parent sees it.
    fn out(&self, [x, y]: [f32; 2]) -> [f32; 2] {
        let (sin, cos) = self.turn.to_radians().sin_cos();
        let (x, y) = (x * self.scale[0], y * self.scale[1]);
        [self.at[0] + x * cos - y * sin, self.at[1] + x * sin + y * cos]
    }
}

/// A piece where it belongs by itself.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Home {
    at: [f32; 2],
    covers: Area,
    middle: f32,
    /// How much its parent scales it: the step on screen for one step of `at`.
    step: [f32; 2],
}

impl Home {
    fn new(piece: &Piece, own: Pose, rows: &[Pose]) -> Self {
        let [left, top, right, bottom] = piece.row;
        let itself = Pose { at: [0.0; 2], turn: 0.0, scale: [1.0; 2] };
        let rows = if rows.is_empty() { &[itself] } else { rows };
        let mut covers = [f32::MAX, f32::MAX, f32::MIN, f32::MIN];
        for row in rows {
            for corner in [[left, top], [right, top], [left, bottom], [right, bottom]] {
                let [x, y] = own.out(row.out(corner));
                covers = [covers[0].min(x), covers[1].min(y), covers[2].max(x), covers[3].max(y)];
            }
        }
        Self { at: own.at, covers, middle: own.out(rows[0].out([piece.middle, 0.0]))[0], step: [1.0; 2] }
    }

    /// The same, seen from outside the part it is in. Nobody turns the whole HUD.
    fn inside(self, parent: Pose) -> Self {
        let [left, top, right, bottom] = self.covers;
        let ([left, top], [right, bottom]) = (parent.out([left, top]), parent.out([right, bottom]));
        Self { covers: [left, top, right, bottom], middle: parent.out([self.middle, 0.0])[0], step: parent.scale, ..self }
    }

    /// The same piece somewhere else.
    fn moved(&self, to: [f32; 2]) -> Self {
        let [x, y] = [0, 1].map(|i| (to[i] - self.at[i]) * self.step[i]);
        let [left, top, right, bottom] = self.covers;
        Self { at: to, covers: [left + x, top + y, right + x, bottom + y], middle: self.middle + x, step: self.step }
    }

    /// In the middle of the screen, on top of whatever is there already.
    fn centered(&self, piece: &Piece, there: Option<Area>) -> Self {
        let onto = |floor: f32| self.moved([self.at[0] + (960.0 - self.middle) / self.step[0], self.at[1] + (floor - self.covers[3]) / self.step[1]]);
        let low = onto(piece.floor);
        match there.filter(|there| overlap(low.covers, *there)) {
            Some(there) => onto(there[1]),
            None => low,
        }
    }

    /// With its left top corner there.
    fn cornered(&self, [left, top]: [f32; 2]) -> Self {
        self.moved([self.at[0] + (left - self.covers[0]) / self.step[0], self.at[1] + (top - self.covers[1]) / self.step[1]])
    }

    /// At the same height, next to DICC on the side with more room.
    fn beside(&self, dicc: Area) -> Self {
        let left = dicc[0] + dicc[2] < 1920.0;
        let x = if left { dicc[2] + BESIDE_GAP - self.covers[0] } else { dicc[0] - BESIDE_GAP - self.covers[2] };
        self.moved([self.at[0] + x / self.step[0], self.at[1]])
    }
}

fn overlap(a: Area, b: Area) -> bool {
    a[0] < b[2] && b[0] < a[2] && a[1] < b[3] && b[1] < a[3]
}

/// Where a piece was before we touched it, and where we put it.
#[derive(Clone, Copy, Debug, Default)]
struct Spot {
    home: Option<Home>,
    put: Option<[f32; 2]>,
}

fn near(a: [f32; 2], b: [f32; 2]) -> bool {
    (a[0] - b[0]).abs() < 0.1 && (a[1] - b[1]).abs() < 0.1
}

impl Spot {
    /// Anywhere we didn't put it is its home: a fresh HUD after loading, or another mod's place.
    fn seen(&mut self, at: [f32; 2], measure: impl FnOnce() -> Option<Home>) -> Option<Home> {
        match self.home {
            Some(home) if near(home.at, at) || self.put.is_some_and(|put| near(put, at)) => Some(home),
            _ => {
                *self = Self { home: measure(), put: None };
                self.home
            }
        }
    }
}

fn leaves(config: &Config, how: Move, piece: &Piece, home: Home) -> bool {
    if !config.move_ui {
        return false;
    }
    let dicc = draw::usual_area(config);
    match how {
        Move::Always => true,
        Move::Never => false,
        // Out of one part of DICC and into another helps nobody.
        Move::Auto => overlap(home.covers, dicc) && !overlap(home.centered(piece, None).covers, dicc),
    }
}

/// Where the compass belongs with these settings.
fn compass_target(config: &Config, home: Home) -> [f32; 2] {
    if leaves(config, config.compass, &COMPASS, home) { home.centered(&COMPASS, None).at } else { home.at }
}

/// Where friends' bars belong with these settings: at their own height, next to DICC.
fn friends_target(config: &Config, home: Home) -> [f32; 2] {
    let dicc = draw::area_with_friend(config);
    if config.move_ui && config.friends && overlap(home.covers, dicc) { home.beside(dicc).at } else { home.at }
}

/// Where the ashes' bar belongs with these settings: next to the gear, unless DICC is there too.
fn ashes_target(config: &Config, home: Home) -> [f32; 2] {
    let dicc = draw::area_with_friend(config);
    if !config.move_ui || !config.ashes || !overlap(home.covers, dicc) {
        return home.at;
    }
    let by_the_gear = home.cornered(BESIDE_GEAR);
    if overlap(by_the_gear.covers, dicc) { home.beside(dicc).at } else { by_the_gear.at }
}

/// Friends' bars all move together, so the first one stands for all of them.
fn friends_home(scale: [f32; 2], spots: &game::FriendSpots) -> Home {
    let first = spots[0];
    let rows: Vec<Pose> = spots[..MOST_FRIENDS].iter().map(|[x, y]| Pose { at: [x - first[0], y - first[1]], turn: 0.0, scale }).collect();
    Home::new(&FRIENDS, Pose { at: first, turn: 0.0, scale: [1.0; 2] }, &rows)
}

/// Where the debuff bars and the pickups belong with these settings.
fn targets(config: &Config, [bars, loot]: [Home; 2]) -> [[f32; 2]; 2] {
    let (move_bars, move_loot) = (leaves(config, config.bars, &BARS, bars), leaves(config, config.loot, &LOOT, loot));
    let bars = if move_bars { bars.centered(&BARS, (!move_loot).then_some(loot.covers)) } else { bars };
    let loot = if move_loot { loot.centered(&LOOT, Some(bars.covers)) } else { loot };
    [bars.at, loot.at]
}

type UpdateFn = unsafe extern "system" fn(usize, f32);
type FindFn = unsafe extern "system" fn(usize, *mut Child, *const i8) -> usize;
type PlaceFn = unsafe extern "system" fn(usize, f32, f32) -> usize;
type DropFn = unsafe extern "system" fn(usize);
type InfoFn = unsafe extern "system" fn(usize, usize, *mut Info) -> u8;

static BASE: AtomicUsize = AtomicUsize::new(0);
static UPDATE: AtomicUsize = AtomicUsize::new(0);
/// Whether friends' bars are kept where we expect them.
static KNOWS_FRIENDS: AtomicBool = AtomicBool::new(false);

/// The game's handle to one named part of the HUD.
#[repr(C, align(16))]
struct Child([u8; 0x80]);
const VALUE: usize = 0x28;

/// Scaleform's DisplayInfo. It starts with x, y, the turn and both scales in percent, and two
/// matrices in it must begin as identity.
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

/// Finds a part of the HUD and moves it if told where to. Nothing happens if it's missing.
unsafe fn part(base: usize, hud: usize, name: &CStr, to: Option<[f32; 2]>) -> Option<Pose> {
    let find: FindFn = std::mem::transmute(base + game::HUD_FIND.rva);
    let place: PlaceFn = std::mem::transmute(base + game::HUD_PLACE.rva);
    let release: DropFn = std::mem::transmute(base + game::HUD_RELEASE.rva);
    let mut child = Child([0; 0x80]);
    let mut pose = None;
    find(hud, &mut child, name.as_ptr().cast());
    let value = std::ptr::from_ref(&child) as usize + VALUE;
    let (owner, kind, data): (usize, u32, usize) = (game::read(value, 0x18), game::read(value, 0x20), game::read(value, 0x28));
    // 10 is something that can be drawn. A HUD without this part gives an empty value.
    if kind & 0x8f == 10 && owner != 0 && data != 0 {
        let table: usize = game::read(owner, 0);
        let get_info: InfoFn = std::mem::transmute(game::read::<usize>(table, 0xd8));
        let mut info = Info::new();
        get_info(owner, data, &mut info);
        let at = |i: usize| f64::from_le_bytes(info.0[i..i + 8].try_into().unwrap()) as f32;
        pose = Some(Pose { at: [at(0), at(0x8)], turn: at(0x10), scale: [at(0x18) / 100.0, at(0x20) / 100.0] });
        if let Some([x, y]) = to {
            place(value, x, y);
        }
    }
    release(value);
    pose
}

struct State {
    /// Debuff bars, pickups, compass, friends' bars and the ashes' bar.
    spots: [Spot; 5],
    hud: usize,
    config: Option<Config>,
    frames: u32,
}
static STATE: Mutex<State> = Mutex::new(State { spots: [Spot { home: None, put: None }; 5], hud: 0, config: None, frames: 0 });

/// Where a piece is by itself. Nothing if its rows are missing, because then we'd be guessing.
unsafe fn home(base: usize, hud: usize, piece: &Piece, now: Pose, spot: &mut Spot) -> Option<Home> {
    spot.seen(now.at, || {
        let rows: Vec<Pose> = piece.rows.iter().filter_map(|row| part(base, hud, row, None)).collect();
        if rows.is_empty() && !piece.rows.is_empty() {
            return None;
        }
        let mut home = Home::new(piece, now, &rows);
        if let Some(parent) = piece.parent {
            home = home.inside(part(base, hud, parent, None)?);
        }
        log::line(&format!("HUD: {} is at {:?} and covers {:?}", piece.name.to_string_lossy(), home.at, home.covers));
        Some(home)
    })
}

unsafe fn send(base: usize, hud: usize, piece: &Piece, now: Pose, to: [f32; 2], spot: &mut Spot) {
    if !near(now.at, to) {
        spot.put = Some(to);
        log::line(&format!("HUD: {} to {to:?}", piece.name.to_string_lossy()));
        part(base, hud, piece.name, Some(to));
    }
}

unsafe fn move_friends(base: usize, hud: usize, config: &Config, spot: &mut Spot) {
    let kept = (hud + game::FRIEND_SPOTS) as *mut game::FriendSpots;
    let spots = kept.read_unaligned();
    let now = spots[0];
    let home = spot.seen(now, || {
        let home = friends_home(part(base, hud, FRIENDS.name, None)?.scale, &spots);
        log::line(&format!("HUD: friends' bars are at {:?} and cover {:?}", home.at, home.covers));
        Some(home)
    });
    let Some(to) = home.map(|home| friends_target(config, home)) else { return };
    if !near(now, to) {
        spot.put = Some(to);
        log::line(&format!("HUD: friends' bars to {to:?}"));
        kept.write_unaligned(spots.map(|[x, y]| [x + to[0] - now[0], y + to[1] - now[1]]));
    }
}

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
    let [bars_spot, loot_spot, compass_spot, friends_spot, ashes_spot] = &mut state.spots;
    if let [Some(bars), Some(loot)] = [&BARS, &LOOT].map(|piece| part(base, hud, piece.name, None)) {
        if let (Some(bars_home), Some(loot_home)) = (home(base, hud, &BARS, bars, bars_spot), home(base, hud, &LOOT, loot, loot_spot)) {
            let [bars_to, loot_to] = targets(&config, [bars_home, loot_home]);
            send(base, hud, &BARS, bars, bars_to, bars_spot);
            send(base, hud, &LOOT, loot, loot_to, loot_spot);
        }
    }
    // Some mods have no compass, so it can't hold up the other two.
    if let Some(now) = part(base, hud, COMPASS.name, None) {
        if let Some(home) = home(base, hud, &COMPASS, now, compass_spot) {
            send(base, hud, &COMPASS, now, compass_target(&config, home), compass_spot);
        }
    }
    if let Some(now) = part(base, hud, ASHES.name, None) {
        if let Some(home) = home(base, hud, &ASHES, now, ashes_spot) {
            send(base, hud, &ASHES, now, ashes_target(&config, home), ashes_spot);
        }
    }
    if KNOWS_FRIENDS.load(Relaxed) {
        move_friends(base, hud, &config, friends_spot);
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
    let knows_friends = game::read::<[u8; 12]>(base + game::FRIEND_SPOT.rva, 0) == game::FRIEND_SPOT.head;
    if !knows_friends {
        log::line("HUD: friends' bars work differently in this game version, so they stay where they are");
    }
    KNOWS_FRIENDS.store(knows_friends, Relaxed);
    BASE.store(base, Relaxed);
    let target = hooks::hook(base, &game::HUD_UPDATE, on_update as *mut _, &UPDATE)?;
    MH_EnableHook(target).ok().map_err(|e| format!("could not switch it on: {e:?}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::Position;
    use crate::fight::View;

    const LOOT_AT: [f32; 2] = [1409.0, 820.0];

    fn plain(at: [f32; 2]) -> Pose {
        Pose { at, turn: 0.0, scale: [1.0; 2] }
    }
    fn loot() -> Home {
        Home::new(&LOOT, plain(LOOT_AT), &[])
    }
    /// The Convergence mod: on the right, upside down, downwards from the top.
    fn convergence() -> [Home; 2] {
        let rows = [-96.05, -61.55, -27.05, 7.4, 41.9].map(|y| Pose { at: [1260.15, y], turn: 180.0, scale: [1.0; 2] });
        [Home::new(&BARS, plain([557.5, 222.45]), &rows), loot()]
    }
    /// The game without mods: already in the lower middle, upwards from the bottom.
    fn vanilla() -> [Home; 2] {
        let rows = [197.25, 148.4, 99.55, 50.7, 1.85].map(|y| plain([-150.0, y]));
        [Home::new(&BARS, plain([960.0, 520.0]), &rows), loot()]
    }

    fn after(config: Config, homes: [Home; 2]) -> [Home; 2] {
        let to = targets(&config, homes);
        [homes[0].moved(to[0]), homes[1].moved(to[1])]
    }
    fn moved(config: Config, homes: [Home; 2]) -> [bool; 2] {
        let to = targets(&config, homes);
        [to[0] != homes[0].at, to[1] != homes[1].at]
    }
    fn close(a: &[f32], b: &[f32]) -> bool {
        a.iter().zip(b).all(|(a, b)| (a - b).abs() < 1.0)
    }
    fn at(position: Position) -> Config {
        Config { position, ..Config::DEFAULT }
    }

    #[test]
    fn auto_moves_only_what_the_preset_covers() {
        for (position, expected) in [(Position::TopRight, [true, false]), (Position::MiddleRight, [false, false]), (Position::BottomRight, [false, true])] {
            for view in [View::Slots, View::Feed, View::Off] {
                assert_eq!(moved(Config { view, ..at(position) }, convergence()), expected, "{position:?} {view:?}");
            }
        }
    }

    #[test]
    fn auto_follows_a_custom_place_and_the_size() {
        let custom = Config { position: Position::Custom, x: 1000.0, y: 48.0, ..Config::DEFAULT };
        assert_eq!(moved(custom, convergence()), [false, false], "beside them");
        assert_eq!(moved(Config { x: 50.0, ..custom }, convergence()), [true, false]);
        assert_eq!(moved(Config { x: 50.0, y: 600.0, ..custom }, convergence()), [false, true]);
        assert_eq!(moved(Config { size: 150.0, ..at(Position::MiddleRight) }, convergence()), [false, true], "bigger reaches further");
    }

    #[test]
    fn always_and_never_win_and_loot_makes_room() {
        let [bars, loot] = after(at(Position::TopRight), convergence());
        assert!(close(&bars.at, &[-123.5, 786.45]) && loot.at == LOOT_AT, "where they were approved: {bars:?}");
        assert_eq!(moved(Config { bars: Move::Never, ..at(Position::TopRight) }, convergence()), [false, false]);
        let [_, loot] = after(Config { loot: Move::Always, ..at(Position::TopRight) }, convergence());
        assert!(close(&loot.at, &[726.0, 610.0]), "above the bars: {loot:?}");
        let [_, loot] = after(Config { bars: Move::Never, loot: Move::Always, ..at(Position::TopRight) }, convergence());
        assert!(close(&loot.at, &[726.0, 752.0]), "{loot:?}");
    }

    #[test]
    fn the_switch_in_the_menu_beats_all_three() {
        let right = compass(798.0, -96.0, 1.0);
        for how in [Move::Auto, Move::Always] {
            for (position, _) in Position::ALL {
                let off = Config { move_ui: false, bars: how, loot: how, compass: how, ..at(position) };
                assert_eq!(moved(off, convergence()), [false, false], "{position:?} {how:?}");
                assert_eq!(compass_target(&off, right), right.at, "{position:?} {how:?}");
            }
        }
    }

    #[test]
    fn the_games_own_layout_keeps_its_bars() {
        let [bars, _] = vanilla();
        assert!(close(&bars.covers, &[775.0, 497.85, 1300.0, 741.25]), "{bars:?}");
        for (position, expected) in [(Position::TopRight, [false, false]), (Position::MiddleRight, [false, false]), (Position::BottomRight, [false, true])] {
            assert_eq!(moved(at(position), vanilla()), expected, "{position:?}");
        }
        let [bars, loot] = after(at(Position::BottomRight), vanilla());
        assert!(!overlap(bars.covers, loot.covers) && loot.covers[3] <= bars.covers[1], "loot goes above them: {loot:?}");
    }

    #[test]
    fn any_other_layout_ends_up_in_the_same_place() {
        // Everything at 80%, bars on the left, pickups already in the lower middle.
        let small = |at| Pose { scale: [0.8; 2], ..plain(at) };
        let rows = [0.0, 40.0, 80.0, 120.0, 160.0].map(|y| plain([0.0, y]));
        let homes = [Home::new(&BARS, small([1450.0, 100.0]), &rows), Home::new(&LOOT, small([770.0, 760.0]), &[])];
        assert!(close(&homes[0].covers, &[1422.0, 80.8, 1842.0, 247.2]), "{homes:?}");
        let [bars, loot] = after(at(Position::TopRight), homes);
        assert!(loot == homes[1] && bars.covers[3] <= loot.covers[1], "the bars make room this time: {bars:?} {loot:?}");
        assert!((bars.middle - 960.0).abs() < 0.1);
        assert_eq!(moved(at(Position::MiddleRight), homes), [false, false]);
    }

    #[test]
    fn bars_on_the_left_are_left_alone() {
        // Elden Ring Reforged, measured from a screenshot. Its pickups are taken to be the game's own.
        let rows = [0.0, 37.0, 74.0, 111.0, 148.0].map(|y| plain([0.0, y]));
        let homes = [Home::new(&BARS, Pose { scale: [0.6; 2], ..plain([112.0, 588.0]) }, &rows), loot()];
        for (position, expected) in [(Position::TopRight, [false, false]), (Position::MiddleRight, [false, false]), (Position::BottomRight, [false, true])] {
            for size in [70.0, 150.0] {
                let loot_too = size == 150.0 && position == Position::MiddleRight;
                assert_eq!(moved(Config { size, ..at(position) }, homes), [expected[0], expected[1] || loot_too], "{position:?} {size}");
            }
        }
    }

    #[test]
    fn auto_stays_if_dicc_is_in_the_lower_middle_too() {
        let there = Config { position: Position::Custom, bottom: true, x: 700.0, y: 250.0, ..Config::DEFAULT };
        assert!(overlap(vanilla()[0].covers, draw::usual_area(&there)));
        assert_eq!(moved(there, vanilla()), [false, false]);
        assert_eq!(moved(Config { bars: Move::Always, ..there }, vanilla()), [true, false]);
    }

    /// The compass `right` and `down` from where the game has it, in a HUD of any size.
    fn compass(right: f32, down: f32, scale: f32) -> Home {
        let hud = Pose { scale: [scale; 2], ..plain([960.0, 540.0]) };
        Home::new(&COMPASS, plain([right - 0.15, down + 49.6]), &[plain([-6.85, -484.6])]).inside(hud)
    }

    #[test]
    fn the_compass_goes_to_the_top_middle() {
        let to = |how, position, home| compass_target(&Config { compass: how, ..at(position) }, home);
        let usual = compass(0.0, 0.0, 1.0);
        assert!(close(&usual.covers, &[755.0, 80.0, 1165.0, 177.0]), "{usual:?}");
        // Minimal HUD, measured from its screenshot.
        let minimal = compass(798.0, -96.0, 1.0);
        assert_eq!(to(Move::Never, Position::TopRight, minimal), minimal.at);
        assert!(close(&to(Move::Auto, Position::TopRight, minimal), &usual.at));
        for position in [Position::MiddleRight, Position::BottomRight] {
            assert_eq!(to(Move::Auto, position, minimal), minimal.at, "{position:?}");
            assert!(close(&to(Move::Always, position, minimal), &usual.at), "{position:?}");
        }
        for (position, _) in Position::ALL {
            assert!(close(&to(Move::Always, position, usual), &usual.at) && to(Move::Auto, position, usual) == usual.at, "{position:?}");
        }
        let small = compass(1000.0, 0.0, 0.8);
        let there = small.moved(to(Move::Always, Position::TopRight, small));
        assert!((there.middle - 960.0).abs() < 0.1 && (there.covers[3] - 177.0).abs() < 0.1, "{there:?}");
    }

    /// Friends' bars and the ashes' bar where the game, and Convergence, have them.
    fn allies() -> [Home; 2] {
        let spots = [0.0, 1.0, 2.0, 3.0, 4.0, 5.0, 6.0].map(|i| [196.7, 286.0 + i * 94.0]);
        [friends_home([1.0; 2], &spots), Home::new(&ASHES, plain([23.0, 561.0]), &[])]
    }

    #[test]
    fn allies_make_room_on_the_left_only() {
        let homes = allies();
        assert!(close(&homes[0].covers, &[89.7, 221.0, 336.7, 702.0]) && close(&homes[1].covers, &[34.0, 522.0, 293.0, 651.0]), "{homes:?}");
        let to = |config: Config| [friends_target(&config, homes[0]), ashes_target(&config, homes[1])];
        let stay = homes.map(|h| h.at);
        let sides = [(Position::TopRight, Position::TopLeft), (Position::MiddleRight, Position::MiddleLeft), (Position::BottomRight, Position::BottomLeft), (Position::Custom, Position::Custom)];
        for (other, position) in sides {
            for size in [50.0, 70.0, 100.0, 150.0] {
                let right = Config { size, x: 10.0, ..at(other) };
                assert_eq!(to(right), stay, "{position:?} {size}");
                let left = Config { position, left: true, ..right };
                let dicc = draw::area_with_friend(&left);
                let there = to(left);
                let [friends, ashes] = [homes[0].moved(there[0]), homes[1].moved(there[1])];
                assert!(!overlap(friends.covers, dicc) && !overlap(ashes.covers, dicc), "{position:?} {size}: {friends:?} {ashes:?} {dicc:?}");
                let next_to_dicc = |now: Home, home: Home| now.at[1] == home.at[1] && close(&[now.covers[0]], &[dicc[2] + 20.0]);
                assert!(there[0] == stay[0] || next_to_dicc(friends, homes[0]), "{position:?} {size}: {friends:?}");
                let by_the_gear = close(&ashes.covers, &[328.0, 867.0, 587.0, 996.0]) && !overlap(ashes.covers, friends.covers);
                // Only a custom place can reach down to the gear.
                assert!(there[1] == stay[1] || by_the_gear || position == Position::Custom && next_to_dicc(ashes, homes[1]), "{position:?} {size}: {ashes:?}");
                if position != Position::Custom {
                    assert_ne!(to(left)[0], stay[0], "friends are in every preset's way");
                }
                assert_eq!(to(Config { friends: false, ..left })[0], stay[0]);
                assert_eq!(to(Config { ashes: false, ..left })[1], stay[1]);
                assert_eq!(to(Config { move_ui: false, ..left }), stay);
            }
        }
        // Far enough from the left side, everything fits.
        assert_eq!(to(Config { left: true, x: 340.0, ..at(Position::Custom) }), stay);
    }

    #[test]
    fn left_presets_leave_my_own_bars_and_gear_alone() {
        // My bars with a row of buffs, and my gear with the name of a skill above it.
        let (bars, gear) = ([44.0, 20.0, 700.0, 143.0], [28.0, 674.0, 606.0, 1059.0]);
        for position in [Position::TopLeft, Position::MiddleLeft, Position::BottomLeft] {
            for size in [50.0, 70.0, 100.0, 150.0] {
                let config = Config { size, ..at(position) };
                for dicc in [draw::usual_area(&config), draw::area_with_friend(&config)] {
                    assert!(!overlap(dicc, bars) && !overlap(dicc, gear), "{position:?} {size}: {dicc:?}");
                }
            }
        }
        // And everything on the right goes back to where it was.
        for position in [Position::TopLeft, Position::MiddleLeft, Position::BottomLeft, Position::Custom] {
            let left = Config { left: true, ..at(position) };
            assert_eq!(moved(left, convergence()), [false, false], "{position:?}");
            assert_eq!(moved(left, vanilla()), [false, false], "{position:?}");
        }
    }

    #[test]
    fn goes_back_home_and_notices_a_fresh_hud() {
        let [home, other] = [convergence()[0], vanilla()[0]];
        let mut spot = Spot::default();
        assert_eq!(spot.seen(home.at, || Some(home)), Some(home));
        spot.put = Some([-123.5, 786.45]);
        assert_eq!(spot.seen([-123.5, 786.45], || panic!("known")), Some(home), "still knows where it came from");
        assert_eq!(spot.seen(home.at, || panic!("known")), Some(home));
        assert_eq!(spot.seen(other.at, || Some(other)), Some(other), "something else moved it");
    }
}
