//! Moves two made-up HUD parts with the installed exe's own code, loaded but never started.
//! Finding a part by name and the rest of the HUD update need a running game, so those are stubs.

use dicc::config::{Config, Move, Position};
use dicc::fight::View;
use dicc::{game, hud, settings};
use std::ffi::{c_char, c_void, CStr};
use std::sync::Mutex;
use windows_sys::Win32::System::LibraryLoader::{LoadLibraryExW, DONT_RESOLVE_DLL_REFERENCES};

const EXE: &str = "C:/Games/Elden Ring/eldenring.exe";
const HOMES: [[f64; 2]; 2] = [[557.5, 222.45], [1409.0, 820.0]];
const BARS_MOVED: [f64; 2] = [-123.5, 786.45];
const LOOT_MOVED: [f64; 2] = [726.0, 752.0];
const LOOT_ABOVE: [f64; 2] = [726.0, 609.0];

extern "system" {
    fn VirtualProtect(at: *mut c_void, size: usize, new: u32, old: *mut u32) -> i32;
}

struct Hud {
    at: [[f64; 2]; 2],
    found: usize,
    released: usize,
    placed: usize,
}
static HUD: Mutex<Hud> = Mutex::new(Hud { at: HOMES, found: 0, released: 0, placed: 0 });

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
    let at = HUD.lock().unwrap().at[game::read::<usize>(data, 0)];
    info.write(at[0]);
    info.add(1).write(at[1]);
    1
}
unsafe extern "system" fn set_info(_: usize, data: usize, info: *const f64) -> u8 {
    assert_eq!(game::read::<u16>(info as usize, 0xd4), 3, "only x and y are marked as changed");
    let mut hud = HUD.lock().unwrap();
    hud.at[game::read::<usize>(data, 0)] = [info.read(), info.add(1).read()];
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
        other => panic!("asked for {other}"),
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
    HUD.lock().unwrap().found += 1;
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
        let (root, other_root) = (blank(8), blank(8));
        // The game takes the position in single precision, so round its leftovers away.
        let at = || HUD.lock().unwrap().at.map(|p| p.map(|n| (n * 100.0).round() / 100.0));
        let with = |config: Config| {
            settings::change(|c| *c = config);
            update(root, 0.016);
            at()
        };
        let top = Config { position: Position::Top, ..Config::DEFAULT };
        assert_eq!(with(top), [BARS_MOVED, HOMES[1]]);
        let placed = HUD.lock().unwrap().placed;
        for view in [View::Off, View::Feed, View::Slots] {
            assert_eq!(with(Config { view, ..top }), [BARS_MOVED, HOMES[1]]);
        }
        (0..500).for_each(|_| update(root, 0.016));
        assert_eq!(HUD.lock().unwrap().placed, placed, "showing, hiding and waiting move nothing");

        assert_eq!(with(Config { position: Position::Bottom, ..top }), [HOMES[0], LOOT_MOVED]);
        assert_eq!(with(Config { position: Position::Middle, ..top }), HOMES);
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

        let hud = HUD.lock().unwrap();
        assert_eq!(hud.found, hud.released, "every part is let go of");
    }
}
