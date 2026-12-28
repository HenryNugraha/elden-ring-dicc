//! Runs the hooks against the installed exe, loaded but never started, with made-up characters.
//! The effect and HP functions are the game's own code. Only the hit function's body is swapped
//! for a stub, because the real one needs a whole running game around it.

use dicc::credit::{Blow, Wound};
use dicc::fight::{Hud, Line};
use dicc::share::Message;
use dicc::{coop, game, hooks, log};
use std::ffi::c_void;
use std::time::Duration;
use windows_sys::Win32::System::Diagnostics::Debug::{AddVectoredExceptionHandler, EXCEPTION_POINTERS};
use windows_sys::Win32::System::LibraryLoader::{LoadLibraryExW, DONT_RESOLVE_DLL_REFERENCES};

const EXE: &str = "C:/Games/Elden Ring/eldenring.exe";

extern "system" {
    fn VirtualProtect(at: *mut c_void, size: usize, new: u32, old: *mut u32) -> i32;
}

/// Names the exact game instruction if a test call faults, instead of dying silently.
unsafe extern "system" fn on_fault(info: *mut EXCEPTION_POINTERS) -> i32 {
    let (record, context) = (&*(*info).ExceptionRecord, &*(*info).ContextRecord);
    if record.ExceptionCode as u32 == 0xc000_0005 {
        let base = FAULT_BASE.load(std::sync::atomic::Ordering::Relaxed);
        eprintln!("FAULT at rva {:x}, touching {:x}, rcx={:x} rax={:x}", (context.Rip as usize).wrapping_sub(base), record.ExceptionInformation[1], context.Rcx, context.Rax);
        let stack = context.Rsp as *const usize;
        let near: Vec<String> = (0..64).map(|i| (*stack.add(i)).wrapping_sub(base)).filter(|r| *r < 0x5e0_0000).map(|r| format!("{r:x}")).collect();
        eprintln!("stack: {}", near.join(" "));
    }
    0
}
static FAULT_BASE: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

/// Zeroed memory that stays put for the whole test.
fn blank(size: usize) -> usize {
    Box::leak(vec![0u64; size / 8 + 1].into_boxed_slice()).as_mut_ptr() as usize
}
unsafe fn put<T>(at: usize, offset: usize, value: T) {
    ((at + offset) as *mut T).write_unaligned(value)
}
unsafe extern "system" fn zero() -> u64 {
    0
}
unsafe extern "system" fn bullet_kind() -> u64 {
    3
}
unsafe extern "system" fn chr_kind() -> u64 {
    1
}
fn table(kind: unsafe extern "system" fn() -> u64) -> usize {
    let t = blank(0x1000);
    for slot in 0..0x200 {
        unsafe { put(t, slot * 8, zero as *const () as usize) };
    }
    unsafe { put(t, 0x10, kind as *const () as usize) };
    t
}

struct Someone {
    chr: usize,
    data: usize,
    damage: usize,
}
unsafe fn someone(handle: u64, npc: i32, team: u8, hp: i32) -> Someone {
    let (chr, modules, data, damage) = (blank(0x800), blank(0x200), blank(0x400), blank(0x100));
    put(chr, 0, table(chr_kind));
    put(chr, 0x8, handle);
    put(chr, 0x60, npc);
    put(chr, 0x6c, team);
    put(chr, 0x178, blank(0x100)); // no active effects
    put(chr, 0x190, modules);
    put(modules, 0, data);
    put(modules, 0x98, damage);
    put(data, 0x8, chr);
    put(data, 0x138, hp);
    put(data, 0x13c, hp);
    put(damage, 0x8, chr);
    Someone { chr, data, damage }
}

#[test]
fn credits_every_hp_change() {
    if !std::path::Path::new(EXE).exists() {
        eprintln!("skipped: game not installed here");
        return;
    }
    let path = std::env::temp_dir().join("dicc-test.log");
    let _ = std::fs::remove_file(&path);
    log::open(&path);
    dicc::catalog::load(std::path::Path::new("C:/Games/Elden Ring/ConvergenceER/mod"));
    unsafe {
        let name: Vec<u16> = EXE.replace('/', "\\").encode_utf16().chain([0]).collect();
        let base = LoadLibraryExW(name.as_ptr(), std::ptr::null_mut(), DONT_RESOLVE_DLL_REFERENCES) as usize;
        assert_ne!(base, 0, "exe did not load");
        FAULT_BASE.store(base, std::sync::atomic::Ordering::Relaxed);
        AddVectoredExceptionHandler(1, Some(on_fault));
        assert!(game::is_the_game(base));
        assert!(!game::ready(base), "no character manager before the game runs");

        let me = someone(0x1111, -1, 1, 2000);
        let enemy = someone(0x2222, 43_110_010, 6, 9000);
        let ash = someone(0x3333, 57_000_000, 47, 1500);
        let world = blank(0x20000);
        put(world, 0x1e508, me.chr);
        put(base, 0x3d6d018, world);
        put(base, 0x3d709a8, blank(0x1000)); // options the HP setter peeks at
        assert!(game::ready(base));
        hooks::install(base).expect("hooks go in");

        // The game's own HUD, built and switched on by its own code.
        let (before, data, options, hud) = (game::read::<usize>(base, 0x3d64fb8), blank(0x400), blank(0x100), blank(0x8800));
        put(base, 0x3d64fb8, data);
        put(data, 0x58, options);
        let get_options: unsafe extern "system" fn() -> usize = std::mem::transmute(base + 0x256560);
        assert_eq!(get_options(), options);
        put(options, 0x9, 2u8); // Auto
        assert_eq!(game::hud_state(base), None, "no HUD yet");
        put(base, 0x3d72910, hud);
        assert_eq!(game::hud_state(base), None, "still being made");
        let new_auto_hide: unsafe extern "system" fn(usize) -> usize = std::mem::transmute(base + 0x769190);
        new_auto_hide(hud + 0x4e70);
        put(hud, 0x78, 3u8);
        put(hud, 0x82c1, -1i8);
        let parts = hud + 0x4e70 + 0x48;
        put(parts, 0, [0u8; 14]);
        assert_eq!(game::hud_state(base), Some(Hud::Away));
        put(parts, 11, [1u8, 1]);
        assert_eq!(game::hud_state(base), Some(Hud::Away), "picked up runes, that's not the HUD");
        for part in 0..14 {
            put(parts, 0, [0u8; 14]);
            put(parts, part, 1u8);
            let gear = (7..=10).contains(&part);
            assert_eq!(game::hud_state(base), Some(if gear { Hud::Up } else { Hud::Away }), "part {part}");
        }
        put(parts, 0, [0u8; 14]);
        let show_all: unsafe extern "system" fn(usize) = std::mem::transmute(base + 0x769570);
        show_all(hud + 0x4e70);
        assert_eq!(game::hud_state(base), Some(Hud::Up));
        put(hud, 0x82c1, 0i8);
        assert_eq!(game::hud_state(base), Some(Hud::Covered), "a cutscene");
        put(hud, 0x82c1, -1i8);
        put(hud, 0x78, 0u8);
        assert_eq!(game::hud_state(base), Some(Hud::Covered), "a menu");
        put(hud, 0x78, 3u8);
        put(parts, 0, [0u8; 14]);
        put(options, 0x9, 1u8); // On
        assert_eq!(game::hud_state(base), None, "never goes away by itself, so it's nothing to follow");
        put(hud, 0x78, 0u8);
        assert_eq!(game::hud_state(base), Some(Hud::Covered), "a menu");
        put(hud, 0x78, 3u8);
        put(options, 0x9, 0u8); // Off
        assert_eq!(game::hud_state(base), None, "nothing to go by");
        // Boss health bars, asked and cleared by the game's own code.
        let any_bar: unsafe extern "system" fn() -> bool = std::mem::transmute(base + 0x5f0fe0);
        let bar: unsafe extern "system" fn(usize, i32) -> usize = std::mem::transmute(base + 0x76eff0);
        let clear_bars: unsafe extern "system" fn(usize) = std::mem::transmute(base + 0x76eae0);
        clear_bars(hud);
        assert!(!any_bar() && game::bosses(base).is_empty());
        for i in 0..3 {
            put(bar(hud, i), 0x0, 904_730_000 + i);
            put(bar(hud, i), 0x8, 0x1e0b_0000_12d0_0002u64);
            assert!(any_bar() && game::bosses(base) == [904_730_000 + i], "bar {i}");
            clear_bars(hud);
            assert!(!any_bar() && game::bosses(base).is_empty());
        }
        put(data, 0xc0, 1u8);
        assert!(game::bosses(base).is_empty(), "the flag alone, left on after a co-op boss");
        put(base, 0x3d72910, 0usize);
        assert!(game::bosses(base).is_empty(), "a loading screen");
        put(base, 0x3d64fb8, before);

        // Where I stand, compared with the game's own "where is this body" and "which part of the map".
        let physics = blank(0x400);
        put(game::read::<usize>(me.chr, 0x190), 0x68, physics);
        put(physics, 0x70, [12.5f32, -3.25, 870.0, 1.0]);
        put(me.chr, 0x30, [0x3c2a_2400u32, u32::MAX, u32::MAX, 0x3c2a_2400]);
        #[repr(align(16))]
        struct Spot([f32; 4]);
        let mut spot = Spot([0.0; 4]);
        let where_is: unsafe extern "system" fn(usize, *mut Spot) = std::mem::transmute(base + 0x45e9d0);
        where_is(physics, &mut spot);
        let mut block = 0u32;
        let which: unsafe extern "system" fn(usize, *mut u32) = std::mem::transmute(base + 0x3f0470);
        which(me.chr, &mut block);
        let place = game::place(me.chr).expect("I'm somewhere");
        assert_eq!((place.spot[..].to_vec(), place.block), (spot.0[..3].to_vec(), block));
        assert_eq!((place.spot[0], block), (12.5, 0x3c2a_2400));
        assert_eq!((game::place(0), game::place(enemy.chr)), (None, None), "nobody, and somebody without a body");

        // My hands, compared with the game's own "weapon in this hand" (-2 is left, -1 is right).
        let (data, player) = (blank(0x200), blank(0x1000));
        put(base, 0x3d64fb8, data);
        put(data, 0x8, player);
        let gear = player + 0x31c;
        let in_hand: unsafe extern "system" fn(usize, i32) -> i32 = std::mem::transmute(base + 0x3bea40);
        (0..6).for_each(|slot| put(gear, 0x7c + slot * 4, 1000 + slot as i32));
        for (grip, left, right, hand) in [(1, 0, 0, -1), (1, 2, 1, -1), (3, 1, 2, -1), (2, 1, 2, -2), (2, 2, 0, -2)] {
            put(gear, 0x8, [grip, left, right]);
            assert_eq!(game::held_weapon(base), Some(in_hand(gear, hand)), "grip {grip}, slots {left} and {right}");
        }
        put(gear, 0x8, [1, 1, 1]);
        put(gear, 0x7c + 3 * 4, 110_000);
        assert_eq!(game::held_weapon(base), Some(1002), "right hand bare, so the left one");
        put(gear, 0x8, [1, 0, 0]);
        put(gear, 0x7c + 4, 9_270_005);

        // My last cast, written by the game's own "this spell is being cast now". It asks my
        // character for my spell list next, which isn't there.
        let magic = blank(0x40);
        assert_eq!(game::last_cast(base), None, "no spells on this character yet");
        put(game::read::<usize>(me.chr, 0x190), 0x60, magic);
        put(magic, 0x8, me.chr);
        assert_eq!(game::last_cast(base), None, "nothing cast yet");
        let casts: unsafe extern "system" fn(usize, i32) = std::mem::transmute(base + 0x4545f0);
        casts(magic, 6201);
        assert_eq!(game::last_cast(base), Some(6201));

        // My animations, queued by the game's own "play this one".
        let time_act = blank(0x100);
        assert!(game::my_animations(base).is_empty(), "no body to move yet");
        put(game::read::<usize>(me.chr, 0x190), 0x18, time_act);
        assert!(game::my_animations(base).is_empty(), "nothing played yet");
        let play: unsafe extern "system" fn(usize, i32, f32, f32, f32) = std::mem::transmute(base + 0x430f40);
        (0..11).for_each(|n| play(time_act, 600_040_000 + n, 0.0, 0.0, 1.0));
        play(time_act, 600_040_010, 0.1, 0.0, 1.0);
        let latest = game::my_animations(base);
        assert_eq!((latest.len(), latest[0], latest[1]), (9, 600_040_010, 600_040_009), "around the ring, each one once");

        // Stub body: HP -= damage, through the game's real HP setter.
        let body = base + game::HIT.rva + 11;
        let mut old = 0;
        assert_ne!(VirtualProtect(body as *mut c_void, 128, 0x40, &mut old), 0);
        let mut code: Vec<u8> = vec![
            0x48, 0x8b, 0x41, 0x08, 0x48, 0x8b, 0x80, 0x90, 0x01, 0, 0, 0x48, 0x8b, 0x08, 0x8b, 0x91, 0x38, 0x01, 0, 0,
            0x41, 0x2b, 0x90, 0x28, 0x02, 0, 0, 0x45, 0x31, 0xc0, 0x48, 0x83, 0xec, 0x38, 0xe8,
        ];
        let next = body + code.len() + 4;
        code.extend(((base + game::SET_HP.rva) as i64 - next as i64).to_le_bytes()[..4].iter());
        code.extend([0x48, 0x83, 0xc4, 0x38, 0x41, 0x5f, 0x41, 0x5e, 0x5f, 0x5e, 0x5b, 0x5d, 0xc3]);
        std::ptr::copy_nonoverlapping(code.as_ptr(), body as *mut u8, code.len());

        let hit: unsafe extern "system" fn(usize, usize, usize, u8, u8) = std::mem::transmute(base + game::HIT.rva);
        let info = |damage: i32, weapon: i32, source: usize| {
            let i = blank(0x270);
            put(i, 0x228, damage);
            put(i, 0x144, weapon);
            put(i, 0x1d8, source);
            i
        };
        // 0. my sword during Lion's Claw, which the animations above are from
        hit(enemy.damage, me.chr, info(600, 9_000_025, me.chr), 0, 0);
        (0..10).for_each(|n| play(time_act, 30_000 + n, 0.0, 0.0, 1.0));
        // 1. my sword
        hit(enemy.damage, me.chr, info(500, 9_000_025, me.chr), 0, 0);
        // 2. my spell: the weapon says staff, the projectile says which spell
        let bolt = blank(0x1000);
        put(bolt, 0, table(bullet_kind));
        put(bolt, 0x4c0, 0x1111u64);
        put(bolt, 0x4cc, 4000i32);
        put(bolt, 0x4d4, -1i32);
        hit(enemy.damage, me.chr, info(700, 33_000_000, bolt), 0, 0);
        // 3. my spirit ash
        hit(enemy.damage, ash.chr, info(40, -1, ash.chr), 0, 0);
        // 3b. an aura of mine that names nothing, while I hold Hinokami
        let glow = blank(0x1000);
        put(glow, 0, table(bullet_kind));
        put(glow, 0x4b0, 105_000_300i32); // one that normal attacks use too, so not from the skill
        put(glow, 0x4cc, [-1i32; 3]);
        hit(enemy.damage, me.chr, info(20, -1, glow), 0, 0);
        // 4. the enemy hits me
        hit(me.damage, enemy.chr, info(300, -1, enemy.chr), 0, 0);

        // 5. bleed I caused, worked out by the game's own effect code: 15% + 100 of 9000
        let (effects, entry, row) = (blank(0x100), blank(0x100), blank(0x400));
        for o in (0x100..0x400).step_by(4) {
            put(row, o, 0u32);
        }
        for o in [0x118, 0x120, 0x304] {
            put(row, o, 1f32);
        }
        // Vulnerability to each status, in percent. Left at 0 the game's formula gives no damage.
        for o in [0x147, 0x15e, 0x15f, 0x258] {
            put(row, o, 100u8);
        }
        put(row, 0x9c, 15f32);
        put(row, 0xa0, 100i32);
        put(row, 0x156, 6u16);
        put(entry, 0, row);
        put(entry, 0x8, 6400i32);
        for o in [0x50, 0x54, 0x58, 0x5c] {
            put(entry, o, 1f32);
        }
        put(entry, 0x60, 4u32);
        put(entry, 0x68, 0x1111u64);
        put(effects, 0x8, entry);
        put(effects, 0x10, enemy.chr);
        let tick: unsafe extern "system" fn(usize, i32, *mut u64, *mut u8, *mut [i32; 3], u8) = std::mem::transmute(base + game::EFFECT_TICK.rva);
        let change: unsafe extern "system" fn(usize, i32, u8, u8, f32, f32, u8) = std::mem::transmute(base + 0x436ad0);
        let (mut from, mut tag, mut out) = (u64::MAX, 0xfeu8, [0i32; 3]);
        tick(effects, 9000, &mut from, &mut tag, &mut out, 0);
        println!("game worked out: {out:?} from {from:x}");
        for part in out.into_iter().filter(|p| *p != 0) {
            change(enemy.data, part, 0, 0, 1.0, 1.0, 0);
        }
        // 5b. the burn my sword left behind: 4 HP, no status kind, and a spell hit in between
        let burning = info(500, 9_000_025, me.chr);
        put(burning, 0x74 + 5 * 4, 108_500i32);
        hit(enemy.damage, me.chr, burning, 0, 0);
        hit(enemy.damage, me.chr, info(700, 33_000_000, bolt), 0, 0);
        put(row, 0x9c, 0f32);
        put(row, 0xa0, 4i32);
        put(row, 0x156, 0u16);
        put(entry, 0x8, 108_500i32);
        let mut burn = [0i32; 3];
        tick(effects, 9000, &mut from, &mut tag, &mut burn, 0);
        println!("game worked out the burn: {burn:?}");
        for part in burn.into_iter().filter(|p| *p != 0) {
            change(enemy.data, part, 0, 0, 1.0, 1.0, 0);
        }
        assert_eq!(from, 0x1111, "bleed is credited to me");

        // Effects on me, worked out by the game's own code. It gives three changes, applied one by one.
        let usual_row = |id: i32, flat: i32, flask: i32, state: u16, apart: u8| {
            let (entry, row) = (blank(0x100), blank(0x400));
            [0x118, 0x120, 0x304].iter().for_each(|o| put(row, *o, 1f32));
            [0x147, 0x15e, 0x15f, 0x258].iter().for_each(|o| put(row, *o, 100u8));
            put(row, 0xa0, flat);
            put(row, 0x2f8, flask);
            put(row, 0x156, state);
            put(row, 0x160, apart);
            put(entry, 0, row);
            put(entry, 0x8, id);
            [0x50, 0x54, 0x58, 0x5c].iter().for_each(|o| put(entry, *o, 1f32));
            put(entry, 0x60, 4u32);
            put(entry, 0x68, 0x2222u64);
            entry
        };
        let on_me = |entries: &[usize]| {
            let effects = blank(0x100);
            put(effects, 0x10, me.chr);
            put(effects, 0x8, entries[0]);
            entries.windows(2).for_each(|pair| put(pair[0], 0x30, pair[1]));
            let (mut from, mut tag, mut out) = (u64::MAX, 0xfeu8, [0i32; 3]);
            tick(effects, 2000, &mut from, &mut tag, &mut out, 0);
            println!("game worked out on me: {out:?}");
            out.into_iter().filter(|p| *p != 0).for_each(|part| change(me.data, part, 0, 0, 1.0, 1.0, 0));
            out
        };
        // 6. rot from the enemy, and a swamp whose damage is kept apart
        assert_eq!(on_me(&[usual_row(21_004, 90, 0, 5, 0)]), [-90, 0, 0]);
        assert_eq!(on_me(&[usual_row(21_004, 30, 0, 5, 8)]), [0, 0, -30]);
        // 7. a flask, while Blessed Dew Talisman ticks
        assert_eq!(on_me(&[usual_row(350_200, -4, 0, 0, 0), usual_row(501_000, 0, -300, 0, 0)]), [4, 300, 0]);
        // 8. a heal nothing explains, past full: counts what was really restored
        change(me.data, 9999, 0, 0, 1.0, 1.0, 0);
        assert_eq!(game::hp(me.data), 2000);

        // 9. a duel. My hit on another player does nothing here, and their DICC says what it did.
        let friend = someone(0x4444, 0, 1, 1500);
        *coop::MATES.lock().unwrap() = vec![coop::Mate { id: 7, name: "Aldric".into(), chr: friend.chr, handle: 0x4444, up: Some(true) }];
        let swing = |damage: i32, attack: i32, by: usize| {
            let i = info(damage, 9_000_025, by);
            put(i, 0x40, attack);
            i
        };
        hit(friend.damage, me.chr, swing(0, 300, me.chr), 0, 1);
        assert_eq!(game::hp(friend.data), 1500);
        hooks::landed(0x4444, &[Wound { by: 1, blow: Blow::Hit { attack: 300, weapon: -1 }, lost: 43 }]);
        // 10. their hit and their bleed on me, for their DICC to count
        coop::OUTBOX.lock().unwrap().take(hooks::now(), &[]);
        hit(me.damage, friend.chr, swing(108, 301, friend.chr), 0, 0);
        let bleed = usual_row(6410, 290, 0, 6, 0);
        put(bleed, 0x68, 0x4444u64);
        let bled = -on_me(&[bleed])[0];
        assert!(bled > 0 && game::hp(me.data) == 2000 - 108 - bled);
        let told: Vec<Wound> = coop::OUTBOX.lock().unwrap().take(hooks::now(), &[(0x4444, 7)]).into_iter().filter_map(|m| if let Message::Wounds(w) = m { Some(w) } else { None }).flatten().collect();
        assert_eq!(told, [Wound { by: 7, blow: Blow::Hit { attack: 301, weapon: 9_000_025 }, lost: 108 }, Wound { by: 7, blow: Blow::Effect { id: 6410, state: 6 }, lost: bled }]);
        assert_eq!(bled, 290);
    }
    std::thread::sleep(Duration::from_millis(700));
    let text = std::fs::read_to_string(&path).unwrap();
    println!("{text}");
    let has = |parts: &[&str]| assert!(text.lines().any(|l| parts.iter().all(|p| l.contains(p))), "missing {parts:?}");
    {
        use dicc::fight::Source::*;
        let counter = hooks::COUNTER.lock().unwrap();
        let fight = counter.shown(hooks::now()).expect("a fight is on");
        let got: Vec<_> = fight.slots(7).0.iter().map(|t| (t.source, t.damage)).collect();
        assert_eq!(got, [(Status(6), 1450), (Spell(4000), 1400), (Weapon(9_000_000), 1043), (Skill(100), 600), (SpiritAsh(57_000_000), 40), (Weapon(9_270_000), 20), (Burn(9020), 4)]);
        assert_eq!((fight.taken, fight.healed), (420 + 108 + 290, 420));
        let mine: Vec<_> = fight.feed(32).filter(|e| !matches!(e.line, Line::Dealt(_))).map(|e| (e.line, e.amount)).collect();
        let flask = dicc::catalog::names().effect(501_000).unwrap();
        assert_eq!(mine, [(Line::Taken(Status(6)), 290), (Line::Taken(Enemy(0, 0x4444)), 108), (Line::Healed(flask), 300), (Line::Taken(Status(5)), 120), (Line::Taken(Enemy(43_110_010, 0x2222)), 300)], "regen isn't in the feed");
    }
    has(&["HP -600 ", "HIT by ME", "animations=[600040010, ", "why [Animation]"]);
    has(&["HP -500 ", "HIT by ME", "weapon=9000025"]);
    has(&["HP -700 ", "HIT by ME", "magic=4000", "cast=6201", "animations=[30009, ", "why [Named]"]);
    has(&["HP -40 ", "HIT by chr(handle=3333", "team=47"]);
    has(&["Burned(Burn(9020), 4)"]);
    has(&["HP -300 ", "on ME", "HIT by chr(handle=2222"]);
    has(&["EFFECT from=1111", "id=6400 state=6"]);
    has(&["HP +300 ", "on ME", "EFFECT", "id=501000"]);
    has(&["HP +4 ", "on ME", "Regen(4)"]);
    has(&["HP +116 ", "on ME", "OTHER"]);
}
