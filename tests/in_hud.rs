//! Moves made-up HUD parts with the installed exe's own code, loaded but never started.
//! Finding a part by name and the rest of the HUD update need a running game, so those are stubs.

use dicc::config::{Config, Move, Position};
use dicc::fight::View;
use dicc::{game, hud, settings};
use std::ffi::{c_char, c_void, CStr};
use std::sync::Mutex;
use windows_sys::Win32::System::LibraryLoader::{LoadLibraryExW, DONT_RESOLVE_DLL_REFERENCES};

const EXE: &str = "C:/Games/Elden Ring/eldenring.exe";
/// Debuff bars and pickups in the Convergence mod, and its first bar: x, y and turn. The other bars are below.
const HOMES: [[f64; 2]; 2] = [[557.5, 222.45], [1409.0, 820.0]];
const FIRST_BAR: [f64; 3] = [1260.15, -96.05, 180.0];
const BAR_STEP: f64 = 34.5;
const BARS_MOVED: [f64; 2] = [-123.0, 786.0];
const LOOT_MOVED: [f64; 2] = [726.0, 752.0];
const LOOT_ABOVE: [f64; 2] = [726.0, 610.0];
/// The same without mods, where the bars are in the lower middle already.
const VANILLA: [[f64; 2]; 2] = [[960.0, 520.0], [1409.0, 820.0]];
const VANILLA_FIRST_BAR: [f64; 3] = [-150.0, 197.25, 0.0];
const VANILLA_BAR_STEP: f64 = -48.85;
/// The compass where the game has it, in Minimal HUD, and the two parts around it.
const COMPASS: [f64; 2] = [-0.15, 49.6];
const COMPASS_RIGHT: [f64; 2] = [797.85, -46.4];
/// The ashes' bar, and the spots of friends' bars.
const ASHES: [f64; 2] = [23.0, 561.0];
const ASHES_MOVED: [f64; 2] = [317.0, 906.0];
const FRIENDS: game::FriendSpots = [[196.7, 286.0], [196.95, 380.0], [196.95, 474.0], [196.95, 568.0], [196.95, 662.0], [196.95, 756.0], [196.95, 850.0]];
const ASHES_ID: usize = 103;
const FRIEND: usize = 104;
const PLAYER: usize = 100;
const COMPASS_ID: usize = 101;
const COMPASS_INNER: usize = 102;

extern "system" {
    fn VirtualProtect(at: *mut c_void, size: usize, new: u32, old: *mut u32) -> i32;
}

struct Hud {
    at: [[f64; 2]; 2],
    /// Inside the player's part of the HUD.
    compass: [f64; 2],
    ashes: [f64; 2],
    first_bar: [f64; 3],
    bar_step: f64,
    found: usize,
    released: usize,
    placed: usize,
}
static HUD: Mutex<Hud> = Mutex::new(Hud { at: HOMES, compass: COMPASS, ashes: ASHES, first_bar: FIRST_BAR, bar_step: BAR_STEP, found: 0, released: 0, placed: 0 });

fn blank(size: usize) -> usize {
    Box::leak(vec![0u64; size / 8 + 1].into_boxed_slice()).as_mut_ptr() as usize
}
unsafe fn put<T>(at: usize, offset: usize, value: T) {
    ((at + offset) as *mut T).write_unaligned(value)
}
unsafe fn overwrite(at: usize, code: &[u8]) {
    let mut old = 0;
    assert_ne!(VirtualProtect(at as *mut c_void, code.len(), 0x40, &mut old), 0);
    std::ptr::copy_nonoverlapping(code.as_ptr(), at as *mut u8, code.len());
}

unsafe extern "system" fn nothing() -> u64 {
    0
}
unsafe extern "system" fn get_info(_: usize, data: usize, info: *mut f64) -> u8 {
    let hud = HUD.lock().unwrap();
    let [x, y, turn] = match game::read::<usize>(data, 0) {
        which @ (0 | 1) => [hud.at[which][0], hud.at[which][1], 0.0],
        PLAYER => [960.0, 540.0, 0.0],
        COMPASS_ID => [hud.compass[0], hud.compass[1], 0.0],
        COMPASS_INNER => [-6.85, -484.6, 0.0],
        ASHES_ID => [hud.ashes[0], hud.ashes[1], 0.0],
        FRIEND => [196.7, 286.0, 0.0],
        bar => [hud.first_bar[0], hud.first_bar[1] + (bar - 2) as f64 * hud.bar_step, hud.first_bar[2]],
    };
    [x, y, turn, 100.0, 100.0].into_iter().enumerate().for_each(|(i, n)| info.add(i).write(n));
    1
}
unsafe extern "system" fn set_info(_: usize, data: usize, info: *const f64) -> u8 {
    assert_eq!(game::read::<u16>(info as usize, 0xd4), 3, "only x and y are marked as changed");
    let mut hud = HUD.lock().unwrap();
    let to = [info.read(), info.add(1).read()];
    match game::read::<usize>(data, 0) {
        COMPASS_ID => hud.compass = to,
        ASHES_ID => hud.ashes = to,
        which => hud.at[which] = to,
    }
    hud.placed += 1;
    1
}
unsafe extern "system" fn release(_: usize, _: usize, _: usize) {
    HUD.lock().unwrap().released += 1;
}
unsafe extern "system" fn find(_: usize, out: usize, name: *const c_char) -> usize {
    let which = match CStr::from_ptr(name).to_str().unwrap() {
        "ConditionGaugeList" => 0usize,
        "GetItemLog" => 1,
        "PlayerHUD" => PLAYER,
        "PlayerHUD/PersonalCompass" => COMPASS_ID,
        "PlayerHUD/PersonalCompass/_" => COMPASS_INNER,
        "Buddy" => ASHES_ID,
        "RemotePCTag0" => FRIEND,
        // The game asks for its bars by these names too.
        bar => bar.strip_prefix("ConditionGaugeList/Item_").and_then(|n| n.strip_suffix("_0")).and_then(|n| n.parse().ok()).map_or_else(|| panic!("asked for {bar}"), |n: usize| n + 2),
    };
    let (owner, table, data, drawn, drawn_table) = (blank(8), blank(0x200), blank(0x90), blank(8), blank(0x200));
    for slot in 0..0x40 {
        put(table, slot * 8, nothing as *const () as usize);
        put(drawn_table, slot * 8, nothing as *const () as usize);
    }
    put(table, 0x10, release as *const () as usize);
    put(table, 0xd8, get_info as *const () as usize);
    put(table, 0xe0, set_info as *const () as usize);
    put(owner, 0, table);
    put(drawn, 0, drawn_table);
    put(data, 0, which);
    put(data, 0x88, drawn);
    put(out + 0x28, 0x18, owner);
    put(out + 0x28, 0x20, 0x4au32); // something drawn, that has to be released
    put(out + 0x28, 0x28, data);
    let mut hud = HUD.lock().unwrap();
    hud.found += 1;
    out
}

#[test]
fn moves_the_games_hud_by_the_settings_alone() {
    if !std::path::Path::new(EXE).exists() {
        eprintln!("skipped: game not installed here");
        return;
    }
    unsafe {
        let name: Vec<u16> = EXE.replace('/', "\\").encode_utf16().chain([0]).collect();
        let base = LoadLibraryExW(name.as_ptr(), std::ptr::null_mut(), DONT_RESOLVE_DLL_REFERENCES) as usize;
        assert_ne!(base, 0, "exe did not load");
        let _ = hudhook::mh::MH_Initialize();
        hud::install(base).expect("the hook goes in");
        // The rest of the update: add rsp, 0x30; pop rbx; ret.
        overwrite(base + game::HUD_UPDATE.rva + 11, &[0x48, 0x83, 0xc4, 0x30, 0x5b, 0xc3]);
        let mut jump = vec![0x48, 0xb8];
        jump.extend((find as *const () as usize).to_le_bytes());
        jump.extend([0xff, 0xe0]);
        overwrite(base + game::HUD_FIND.rva, &jump);

        let update: unsafe extern "system" fn(usize, f32) = std::mem::transmute(base + game::HUD_UPDATE.rva);
        let hud_with_friends = || {
            let root = blank(game::FRIEND_SPOTS + 0x100);
            put(root, game::FRIEND_SPOTS, FRIENDS);
            root
        };
        let (root, other_root) = (hud_with_friends(), hud_with_friends());
        // Homes have to be exact, but where things are moved to is worked out, so within a pixel.
        let at = || HUD.lock().unwrap().at.map(|p| if [HOMES[0], HOMES[1], VANILLA[0]].iter().any(|h| (h[0] - p[0]).abs() + (h[1] - p[1]).abs() < 0.01) { p.map(|n| (n * 100.0).round() / 100.0) } else { p.map(f64::round) });
        let with = |config: Config| {
            settings::change(|c| *c = config);
            update(root, 0.016);
            at()
        };
        let top = Config { position: Position::TopRight, ..Config::DEFAULT };
        assert_eq!(with(top), [BARS_MOVED, HOMES[1]]);
        let placed = HUD.lock().unwrap().placed;
        for view in [View::Off, View::Feed, View::Slots] {
            assert_eq!(with(Config { view, ..top }), [BARS_MOVED, HOMES[1]]);
        }
        (0..500).for_each(|_| update(root, 0.016));
        assert_eq!(HUD.lock().unwrap().placed, placed, "showing, hiding and waiting move nothing");

        assert_eq!(with(Config { position: Position::BottomRight, ..top }), [HOMES[0], LOOT_MOVED]);
        assert_eq!(with(Config { position: Position::MiddleRight, ..top }), HOMES);
        assert_eq!(with(Config { loot: Move::Always, ..top }), [BARS_MOVED, LOOT_ABOVE]);
        assert_eq!(with(Config { bars: Move::Never, ..top }), HOMES);

        // A new HUD after a loading screen starts at home, at the same address or another one.
        with(top);
        HUD.lock().unwrap().at = HOMES;
        (0..30).for_each(|_| update(root, 0.016));
        assert_eq!(at(), [BARS_MOVED, HOMES[1]]);
        HUD.lock().unwrap().at = HOMES;
        update(other_root, 0.016);
        assert_eq!(at(), [BARS_MOVED, HOMES[1]]);

        // The same settings with the game's own layout: Top is free, and loot goes above the bars.
        {
            let mut hud = HUD.lock().unwrap();
            (hud.at, hud.first_bar, hud.bar_step) = (VANILLA, VANILLA_FIRST_BAR, VANILLA_BAR_STEP);
        }
        assert_eq!(with(Config { position: Position::MiddleRight, ..top }), VANILLA);
        assert_eq!(with(top), VANILLA);
        assert_eq!(with(Config { position: Position::BottomRight, ..top }), [VANILLA[0], [726.0, 442.0]]);
        assert_eq!(with(top), VANILLA);

        // The compass stays where the game has it, and only comes back there from the right.
        let compass = |config: Config| {
            with(config);
            HUD.lock().unwrap().compass
        };
        let same = |a: [f64; 2], b: [f64; 2]| (a[0] - b[0]).abs() < 0.2 && (a[1] - b[1]).abs() < 0.2;
        assert_eq!(compass(top), COMPASS, "fine where it is");
        HUD.lock().unwrap().compass = COMPASS_RIGHT;
        let [middle, bottom] = [Position::MiddleRight, Position::BottomRight].map(|position| Config { position, ..top });
        assert!(same(compass(middle), COMPASS_RIGHT));
        assert!(same(compass(top), COMPASS), "DICC is in its corner");
        assert!(same(compass(bottom), COMPASS_RIGHT), "and back");
        assert!(same(compass(Config { compass: Move::Always, ..bottom }), COMPASS));

        // Switching it all off in the menu sends everything home.
        HUD.lock().unwrap().at = HOMES;
        HUD.lock().unwrap().first_bar = FIRST_BAR;
        HUD.lock().unwrap().bar_step = BAR_STEP;
        let all = Config { bars: Move::Always, loot: Move::Always, compass: Move::Always, ..top };
        assert_eq!(with(all), [BARS_MOVED, LOOT_ABOVE]);
        assert_eq!(with(Config { move_ui: false, ..all }), HOMES);
        assert!(same(HUD.lock().unwrap().compass, COMPASS_RIGHT));

        // On the left it's the allies' bars that make room, and nothing on the right has to.
        let allies = |config: Config| {
            assert_eq!(with(config), HOMES);
            (game::read::<game::FriendSpots>(root, game::FRIEND_SPOTS), HUD.lock().unwrap().ashes)
        };
        let home = |(friends, ashes): (game::FriendSpots, [f64; 2])| friends.iter().flatten().zip(FRIENDS.iter().flatten()).all(|(a, b)| (a - b).abs() < 0.01) && same(ashes, ASHES);
        assert!(home(allies(Config { position: Position::MiddleRight, ..top })), "never touched so far");
        let left = Config { position: Position::TopLeft, ..top };
        for position in [Position::TopLeft, Position::MiddleLeft, Position::BottomLeft] {
            let (friends, ashes) = allies(Config { position, ..left });
            let moved = friends[0][0] - FRIENDS[0][0];
            assert!((200.0..300.0).contains(&moved) && same(ashes, ASHES_MOVED), "{position:?}: {friends:?} {ashes:?}");
            assert!(friends.iter().zip(FRIENDS).all(|(a, b)| (a[0] - b[0] - moved).abs() < 0.01 && a[1] == b[1]), "all by the same, none up or down: {friends:?}");
        }
        let (friends, ashes) = allies(Config { friends: false, ..left });
        assert!((friends[0][0] - FRIENDS[0][0]).abs() < 0.01 && same(ashes, ASHES_MOVED), "each has its own setting");
        assert!(home(allies(Config { move_ui: false, ..left })));
        allies(left);
        // A new HUD after a loading screen.
        put(root, game::FRIEND_SPOTS, FRIENDS);
        HUD.lock().unwrap().ashes = ASHES;
        (0..30).for_each(|_| update(root, 0.016));
        assert!(game::read::<game::FriendSpots>(root, game::FRIEND_SPOTS)[6][0] > 390.0 && same(HUD.lock().unwrap().ashes, ASHES_MOVED));
        assert!(home(allies(Config { position: Position::MiddleRight, ..top })), "back home when DICC goes back to the right");

        let hud = HUD.lock().unwrap();
        assert_eq!(hud.found, hud.released, "every part is let go of");
    }
}
