//! Where things live in Elden Ring 2.7.2.0 (game version 1.17.2), and how to read them.
//! Every offset was checked against the installed exe's own instructions.

use crate::fight::Hud;
use std::ffi::c_void;
use windows_sys::Win32::System::Diagnostics::Debug::ReadProcessMemory;
use windows_sys::Win32::System::Threading::GetCurrentProcess;

/// A game function we hook. `head` guards against running on a different game version.
pub struct Site {
    pub name: &'static str,
    pub rva: usize,
    pub head: [u8; 12],
}

/// Applies one landed hit to a character.
pub const HIT: Site = Site { name: "hit", rva: 0x4489f0, head: [0x4c, 0x8b, 0xdc, 0x55, 0x53, 0x56, 0x57, 0x41, 0x56, 0x41, 0x57, 0x49] };
/// Adds up what a character's active effects (bleed, poison, regen...) do this tick.
pub const EFFECT_TICK: Site = Site { name: "effect tick", rva: 0x4f8bb0, head: [0x4c, 0x8b, 0xdc, 0x49, 0x89, 0x5b, 0x08, 0x49, 0x89, 0x73, 0x18, 0x49] };
/// The one place HP is written, whatever the cause.
pub const SET_HP: Site = Site { name: "set HP", rva: 0x4374e0, head: [0x48, 0x89, 0x5c, 0x24, 0x18, 0x48, 0x89, 0x6c, 0x24, 0x20, 0x89, 0x54] };

/// Updates the whole HUD once a frame. Takes the HUD's root, under the game's menu lock.
pub const HUD_UPDATE: Site = Site { name: "HUD update", rva: 0x8c8c60, head: [0x40, 0x53, 0x48, 0x83, 0xec, 0x30, 0x0f, 0x29, 0x74, 0x24, 0x20, 0x48] };
/// These three are called, not hooked: find a named part, put it somewhere, let go of it.
pub const HUD_FIND: Site = Site { name: "find HUD part", rva: 0x74b5f0, head: [0x4c, 0x89, 0x44, 0x24, 0x18, 0x4c, 0x89, 0x4c, 0x24, 0x20, 0x55, 0x53] };
pub const HUD_PLACE: Site = Site { name: "place HUD part", rva: 0xd872c0, head: [0x48, 0x8b, 0xc4, 0x48, 0x89, 0x58, 0x10, 0x55, 0x48, 0x8d, 0x68, 0xc8] };
pub const HUD_RELEASE: Site = Site { name: "release HUD part", rva: 0xd82cf0, head: [0x48, 0x89, 0x4c, 0x24, 0x08, 0x53, 0x48, 0x83, 0xec, 0x30, 0x48, 0xc7] };

/// Friends' health bars are put back every frame, at spots kept in the HUD's root: x and y for
/// each of seven, filled from the top. Here the game works out which spot is next.
pub const FRIEND_SPOT: Site = Site { name: "friends' health bars", rva: 0x8ca3c0, head: [0x49, 0x63, 0xc6, 0x48, 0x05, 0x91, 0x3c, 0x00, 0x00, 0x48, 0x8d, 0x14] };
pub const FRIEND_SPOTS: usize = 0x3c91 * 8;
pub type FriendSpots = [[f32; 2]; 7];

const WORLD_CHR_MAN: usize = 0x3d6d018;
const MAIN_PLAYER: usize = 0x1e508;

const GAME_DATA_MAN: usize = 0x3d64fb8;

const HUD_MAN: usize = 0x3d72910;
/// The part of the HUD's manager that hides it when the game's HUD setting is Auto. Checked by its
/// type, because loading screens throw the HUD away and make a new one.
const AUTO_HIDE: usize = 0x4e70;
const AUTO_HIDE_TYPE: usize = 0x2aa1dc0;

const SESSION_MANAGER: usize = 0x3d81560;
/// The session's list of players: where it starts and ends, and the size of one.
const SESSION_PLAYERS: usize = 0x78;
const SESSION_PLAYER: usize = 0x100;
/// The set of loaded player characters inside the character manager.
const PLAYER_CHRS: usize = 0x10ee0;
/// Seamless Co-op allows 6. More than this means we read something else.
const MOST_PLAYERS: usize = 16;

/// Someone in the session, me included.
#[derive(Clone, Debug, PartialEq)]
pub struct Player {
    /// Steam id.
    pub id: u64,
    /// Known once their character is loaded.
    pub name: Option<String>,
    /// Their character, or 0 while it isn't loaded.
    pub chr: usize,
    /// That character's handle, which is how hits and effects say who caused them.
    pub handle: u64,
    /// Where that character stands.
    pub at: Option<Place>,
    pub me: bool,
}

/// Where a character is, as the game keeps it on my PC.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Place {
    /// The part of the map, like m60_42_36_00 with a byte for each number.
    pub block: u32,
    /// Metres. Everyone on my PC is measured from the same point, but that point moves around.
    pub spot: [f32; 3],
}

impl Place {
    /// Metres between two characters. Spots only compare on the same map: someone still in a
    /// catacomb kept their spot in there while I was outside, and seemed to be 7 metres away. In the
    /// open world, squares that don't touch are far apart too.
    pub fn distance(&self, other: &Place) -> f32 {
        let ([area, x, ..], [other_area, other_x, ..]) = (self.block.to_be_bytes(), other.block.to_be_bytes());
        let known = area != NO_AREA && other_area != NO_AREA;
        if known && (area != other_area || SMALL_DUNGEONS.contains(&area) && x != other_x) {
            return f32::INFINITY;
        }
        if area == other_area && OPEN_WORLD.contains(&area) {
            let between = squares_between(self.block, other.block);
            if between > 0 {
                return f32::from(between) * SQUARE;
            }
        }
        self.spot.iter().zip(other.spot).map(|(a, b)| (a - b) * (a - b)).sum::<f32>().sqrt()
    }
}

/// The Lands Between and the Realm of Shadow.
const OPEN_WORLD: [u8; 2] = [60, 61];
/// Metres along one side of the open world's smallest squares.
const SQUARE: f32 = 256.0;

/// How many of the smallest squares lie between two parts of the open world. The big rocks and
/// bridges sit in squares two or four times as wide, which count in their own steps: m60_10_08_02 is
/// around m60_42_34_00. Whoever stands on one is in the big square, right next to someone in a small one.
fn squares_between(one: u32, other: u32) -> u16 {
    let sides = |block: u32| {
        let [_, x, z, kind] = block.to_be_bytes();
        // The last digit is the size. The one before it is the state of the map, like after Radahn.
        let size = match kind % 10 { 1 => 2, 2 => 4, _ => 1 };
        [x, z].map(|n| (u16::from(n) * size, u16::from(n) * size + size - 1))
    };
    let between = |(a, b): ((u16, u16), (u16, u16))| a.0.saturating_sub(b.1 + 1).max(b.0.saturating_sub(a.1 + 1));
    let ([x, z], [other_x, other_z]) = (sides(one), sides(other));
    between((x, other_x)).max(between((z, other_z)))
}
/// Catacombs, caves, tunnels and the like. The second number says which one.
const SMALL_DUNGEONS: std::ops::RangeInclusive<u8> = 30..=43;
/// Right after a loading screen, before the game knows.
const NO_AREA: u8 = 0xff;

/// Where a character is, or nothing if it is gone by the time we look.
pub fn place(chr: usize) -> Option<Place> {
    let physics: usize = peek(peek(chr, 0x190)?, 0x68)?;
    let spot: [f32; 3] = peek(physics, 0x70)?;
    Some(Place { block: peek(chr, 0x30)?, spot }).filter(|p| p.spot.iter().all(|n| n.is_finite()))
}

/// Like `read`, but a bad address gives nothing instead of a crash. For lists the game may be
/// changing while we look.
fn peek<T: Copy>(at: usize, offset: usize) -> Option<T> {
    let mut out = std::mem::MaybeUninit::<T>::uninit();
    let (size, mut done) = (std::mem::size_of::<T>(), 0);
    let ok = unsafe { ReadProcessMemory(GetCurrentProcess(), at.checked_add(offset)? as *const c_void, out.as_mut_ptr().cast(), size, &mut done) };
    (ok != 0 && done == size).then(|| unsafe { out.assume_init() })
}

fn letters<const N: usize>(at: usize, offset: usize) -> Option<String> {
    let letters: [u16; N] = peek(at, offset)?;
    let name = String::from_utf16_lossy(letters.split(|c| *c == 0).next()?);
    (!name.is_empty()).then_some(name)
}

/// Everyone in the session. Empty when playing alone.
pub fn players(base: usize) -> Vec<Player> {
    list_players(base).unwrap_or_default()
}

fn list_players(base: usize) -> Option<Vec<Player>> {
    let manager: usize = peek(base, SESSION_MANAGER)?;
    let [start, end]: [usize; 2] = peek(manager, SESSION_PLAYERS)?;
    let count = end.checked_sub(start)? / SESSION_PLAYER;
    if start == 0 || count > MOST_PLAYERS {
        return None;
    }
    let loaded = loaded_players(base).unwrap_or_default();
    let player = |i: usize| {
        let entry = start + i * SESSION_PLAYER;
        let id: u64 = peek(entry, 0x10)?;
        // Every Steam account's id starts with these bits.
        (id >> 32 == 0x0110_0001).then_some(())?;
        let chr = loaded.iter().find(|(owner, _)| *owner == id).map_or(0, |(_, chr)| *chr);
        let name = peek(chr, 0x580).and_then(|data| letters::<17>(data, 0x9c));
        let me = peek::<u8>(entry, 0xe9)? != 0 || (chr != 0 && chr == unsafe { main_player(base) });
        Some(Player { id, name, chr, handle: peek(chr, 0x8).unwrap_or(NOBODY), at: place(chr), me })
    };
    Some((0..count).filter_map(player).collect())
}

/// Steam id and character of every player character that is loaded.
fn loaded_players(base: usize) -> Option<Vec<(u64, usize)>> {
    let set = peek::<usize>(base, WORLD_CHR_MAN)?.checked_add(PLAYER_CHRS)?;
    let (capacity, entries): (u32, usize) = (peek(set, 0x10)?, peek(set, 0x18)?);
    let one = |i: usize| {
        let chr: usize = peek(entries, i * 0x10).filter(|chr| *chr != 0)?;
        Some((peek(peek(chr, 0x6b8)?, 0x10)?, chr))
    };
    Some((0..(capacity as usize).min(MOST_PLAYERS)).filter_map(one).collect())
}

unsafe fn my_data(base: usize) -> Option<usize> {
    let data = Some(read::<usize>(base, GAME_DATA_MAN)).filter(|p| *p != 0)?;
    Some(read::<usize>(data, 0x8)).filter(|p| *p != 0)
}

/// Weapon in my hand: the right one, unless I two-hand the left or the right is bare.
pub unsafe fn held_weapon(base: usize) -> Option<i32> {
    const LEFT_IN_BOTH_HANDS: u32 = 2;
    const BARE: i32 = 110_000;
    let gear = my_data(base)? + 0x31c;
    let [grip, left, right]: [u32; 3] = read(gear, 0x8);
    // Three slots per hand, stored left, right, left, right...
    let in_slot = |slot: u32, hand: u32| (slot < 3).then(|| read::<i32>(gear, 0x7c + (slot * 2 + hand) as usize * 4)).filter(|id| *id > 0);
    let (left, right) = (in_slot(left, 0), in_slot(right, 1));
    let armed = |id: &i32| *id != BARE;
    if grip == LEFT_IN_BOTH_HANDS { left } else { right.filter(armed).or(left.filter(armed)).or(right) }
}

/// The spell I cast last, as it's called in the list. Picking another one doesn't change it.
pub unsafe fn last_cast(base: usize) -> Option<i32> {
    const MODULES: usize = 0x190;
    const MAGIC: usize = 0x60;
    let me = Some(main_player(base)).filter(|p| *p != 0)?;
    let modules = Some(read::<usize>(me, MODULES)).filter(|p| *p != 0)?;
    let magic = Some(read::<usize>(modules, MAGIC)).filter(|p| *p != 0)?;
    Some(read::<i32>(magic, 0x18)).filter(|id| *id > 0)
}

/// The animations my character just played, the latest first. Skills have their own, numbered from
/// 600 million up. The game keeps the last ten in a ring and queues each one again every frame.
pub fn my_animations(base: usize) -> Vec<i32> {
    const TIME_ACT: usize = 0x18;
    const RING: usize = 10;
    let ring = || -> Option<([[u32; 4]; RING], u32)> {
        let time_act = peek(peek(unsafe { main_player(base) }, 0x190)?, TIME_ACT)?;
        Some((peek(time_act, 0x20)?, peek(time_act, 0xc0)?))
    };
    let Some((played, next)) = ring() else { return vec![] };
    let mut latest: Vec<i32> = Vec::new();
    for back in 1..=RING {
        let id = played[(next as usize % RING + RING - back) % RING][0] as i32;
        if id > 0 && !latest.contains(&id) {
            latest.push(id);
        }
    }
    latest
}

/// The file with the animations of the skill my character is using, if any. An animation's number
/// starts with its file's.
pub fn my_skill(base: usize) -> Option<i32> {
    my_animations(base).into_iter().map(|id| id / 1_000_000).find(|file| (600..1000).contains(file))
}

/// My character's name.
pub unsafe fn my_name(base: usize) -> Option<String> {
    let player = my_data(base)?;
    let letters: [u16; 17] = read(player, 0x9c);
    let name = String::from_utf16_lossy(letters.split(|c| *c == 0).next()?);
    (!name.is_empty()).then_some(name)
}

/// The bosses whose health bar is up, by the number of their name, which is the same on every PC. The
/// game also has a "boss fight is on" flag (game data 0xc0), but in co-op that one stayed on for
/// minutes after the boss was dead.
pub fn bosses(base: usize) -> Vec<i32> {
    boss_bars(base).into_iter().flatten().filter(|bar| bar.whose as u32 != u32::MAX).map(|bar| bar.name).collect()
}

/// One of the three places for a boss's health bar.
#[repr(C)]
#[derive(Clone, Copy)]
struct BossBar {
    name: i32,
    /// The boss, or -1 while the place is free.
    whose: u64,
    rest: [u32; 4],
}

fn boss_bars(base: usize) -> Option<[BossBar; 3]> {
    peek(hud(base)?, 0x5bf0)
}

/// The HUD's manager, or nothing while there is none.
fn hud(base: usize) -> Option<usize> {
    let hud: usize = peek(base, HUD_MAN)?;
    (peek::<usize>(hud, AUTO_HIDE)? == base + AUTO_HIDE_TYPE).then_some(hud)
}

/// What the game's own HUD does. Nothing if it can't be followed: set to Off it's never there, and
/// set to On it never goes away by itself.
pub fn hud_state(base: usize) -> Option<Hud> {
    const OFF: u8 = 0;
    const AUTO: u8 = 2;
    let settings: usize = peek(peek(base, GAME_DATA_MAN)?, 0x58)?;
    let setting: u8 = peek(settings, 0x9).filter(|s| *s != OFF)?;
    let hud = hud(base)?;
    // 0 is no HUD at all, for menus and cutscenes. The second one wins unless it's negative.
    let (usual, forced): (u8, i8) = (peek(hud, 0x78)?, peek(hud, 0x82c1)?);
    if u8::try_from(forced).unwrap_or(usual) == 0 {
        return Some(Hud::Covered);
    }
    // One for each part. 7 to 10 are the equipment slots. Not the bars, because those stay up by
    // themselves for as long as they aren't full.
    let parts: [u8; 14] = peek(hud, AUTO_HIDE + 0x48)?;
    let gear = parts[7..=10].iter().any(|p| *p != 0);
    (setting == AUTO).then_some(if gear { Hud::Up } else { Hud::Away })
}

/// What the game code that changed someone's HP was doing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Doer {
    Fall,
    /// Puts HP back to a value, like after a loading screen, or raises it along with max HP.
    /// Nobody was hurt or healed.
    Reset,
    Else,
}

/// Goes by where the game's own code returns to, the closest first, as offsets in the exe.
pub fn doer(callers: &[usize]) -> Doer {
    /// Inside the two functions that add to HP and take from it.
    const CHANGE: [usize; 2] = [0x436b56, 0x436bf9];
    /// Landing hurts by a share of max HP. Falling out of the world takes everything.
    const LANDED: usize = 0x44e8d5;
    const VOID: usize = 0x44e1ac;
    const NEW_MAX: usize = 0x43809a;
    /// Everyone else who calls "set HP to this".
    const SET: [usize; 23] = [
        0x3d6a5b, 0x3d6e78, 0x3ee76a, 0x3f2a0f, 0x3f2a85, 0x3f588b, 0x3f5b7f, 0x3f873f, 0x3f9274, 0x3fcd67, 0x400408, 0x50dd7d,
        0x50f66e, 0x50f869, 0x65936c, 0x65a815, 0x9f9d04, 0x9fb3fa, 0xafdfa8, 0xafe0f8, 0xafe4d9, 0xb03023, 0xb035b9,
    ];
    match callers {
        [change, LANDED, ..] if CHANGE.contains(change) => Doer::Fall,
        [change, NEW_MAX, ..] if CHANGE.contains(change) => Doer::Reset,
        [VOID, ..] => Doer::Fall,
        [first, ..] if SET.contains(first) => Doer::Reset,
        _ => Doer::Else,
    }
}

/// No character or no id.
pub const NOBODY: u64 = u64::MAX;

pub unsafe fn read<T: Copy>(at: usize, offset: usize) -> T {
    ((at + offset) as *const T).read_unaligned()
}

/// False in any program too small to be the game, where our addresses would point at nothing.
pub unsafe fn is_the_game(base: usize) -> bool {
    let pe = base + read::<u32>(base, 0x3c) as usize;
    let image_size: u32 = read(pe, 0x50);
    image_size as usize > WORLD_CHR_MAN + 8
}

pub unsafe fn ready(base: usize) -> bool {
    read::<usize>(base, WORLD_CHR_MAN) != 0
}

pub unsafe fn main_player(base: usize) -> usize {
    match read::<usize>(base, WORLD_CHR_MAN) {
        0 => 0,
        world => read(world, MAIN_PLAYER),
    }
}

/// Identity of a character, copied out so nothing keeps a game pointer.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Chr {
    pub handle: u64,
    pub npc_param: i32,
    pub model: i32,
    pub kind: i32,
    pub team: u8,
    pub me: bool,
}

pub unsafe fn chr(base: usize, at: usize) -> Option<Chr> {
    (at != 0).then(|| Chr {
        handle: read(at, 0x8),
        npc_param: read(at, 0x60),
        model: read(at, 0x64),
        kind: read(at, 0x68),
        team: read(at, 0x6c),
        me: at == main_player(base),
    })
}

/// Character that owns one of its modules (HP data, damage...).
pub unsafe fn owner(module: usize) -> usize {
    read(module, 0x8)
}

pub unsafe fn hp(data: usize) -> i32 {
    read(data, 0x138)
}

pub unsafe fn max_hp(data: usize) -> i32 {
    read(data, 0x13c)
}

/// The projectile behind a hit. Spells are projectiles that remember their spell id.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Bullet {
    pub id: i32,
    pub behavior: i32,
    pub magic: i32,
    pub goods: i32,
    pub owner: u64,
}

/// What a landed hit says about itself.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Hit {
    pub damage: i32,
    pub weapon: i32,
    pub slot: i32,
    pub context: u8,
    pub flags: u8,
    pub attack: [i32; 2],
    pub bullet_id: i32,
    pub source_kind: i32,
    /// Effects the attack and the weapon put on whoever is hit. Unused places are -1.
    pub effects: [i32; 13],
    pub bullet: Option<Bullet>,
}

const KIND_BULLET: i32 = 3;

pub unsafe fn hit(info: usize) -> Hit {
    let source: usize = read(info, 0x1d8);
    let source_kind = if source == 0 {
        -1
    } else {
        // The same "what are you" call the game makes on this object while applying the hit.
        let table: usize = read(source, 0);
        let kind: unsafe extern "system" fn(*const c_void) -> i32 = std::mem::transmute(read::<usize>(table, 0x10));
        kind(source as *const c_void)
    };
    Hit {
        damage: read(info, 0x228),
        weapon: read(info, 0x144),
        slot: read(info, 0x48),
        context: read(info, 0xda),
        flags: read(info, 0x115),
        attack: [read(info, 0x40), read(info, 0x44)],
        bullet_id: read(info, 0x10c),
        source_kind,
        effects: read(info, 0x74),
        bullet: (source_kind == KIND_BULLET).then(|| Bullet {
            behavior: read(source, 0x4b0),
            id: read(source, 0x4b4),
            owner: read(source, 0x4c0),
            magic: read(source, 0x4cc),
            goods: read(source, 0x4d4),
        }),
    }
}

/// One active effect that changes HP this tick.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Effect {
    pub id: i32,
    /// Status kind: 6 bleed, 260 frost, 2 poison, 5 rot, 436 sleep, 437 madness.
    pub state: u16,
    pub from: u64,
    /// HP change this effect asks for: negative hurts, positive heals.
    pub amount: f32,
    /// Which of the tick's three HP changes it goes into: the usual one, flasks, or damage that is
    /// kept apart.
    pub part: usize,
}

/// Walks a character's effect list with the game's own "does this tick now" test.
pub unsafe fn ticking_effects(effects: usize, max_hp: i32) -> Vec<Effect> {
    let mut found = Vec::new();
    let mut entry: usize = read(effects, 0x8);
    // The cap only matters if the list were ever broken; real lists are far shorter.
    for _ in 0..4096 {
        if entry == 0 {
            break;
        }
        let flags: u32 = read(entry, 0x60);
        let row: usize = read(entry, 0);
        if flags & 0x800c_0003 == 0 && flags & 4 != 0 && row != 0 {
            let scale: f32 = [0x50, 0x54, 0x58, 0x5c].iter().map(|&o| read::<f32>(entry, o)).product();
            let asks = |percent: f32, flat: i32| -(percent * max_hp as f32 * 0.01 + flat as f32) * scale;
            let usual = asks(read(row, 0x9c), read(row, 0xa0));
            let flask = asks(read::<i32>(row, 0x2f4) as f32, read(row, 0x2f8));
            let apart = usual < 0.0 && read::<u8>(row, 0x160) & 8 != 0;
            for (amount, part) in [(usual, if apart { 2 } else { 0 }), (flask, 1)] {
                if amount != 0.0 {
                    found.push(Effect { id: read(entry, 0x8), state: read(row, 0x156), from: read(entry, 0x68), amount, part });
                }
            }
        }
        entry = read(entry, 0x30);
    }
    found
}
