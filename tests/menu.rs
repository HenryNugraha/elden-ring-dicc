//! Registers DICC's page with the real, installed ERNativeUI. Outside the game it accepts and
//! checks pages as usual, and only gives up when it looks for the game's own menu.

use dicc::{log, menu, settings};
use std::path::Path;
use windows_sys::Win32::System::LibraryLoader::{GetModuleHandleW, LoadLibraryW};

const HOST: &str = "C:/Games/Elden Ring/ConvergenceER/mod/dll/ERNativeUI.dll";

#[test]
fn ernativeui_takes_the_page() {
    if !Path::new(HOST).exists() {
        eprintln!("skipped: ERNativeUI not installed here");
        return;
    }
    let folder = std::env::temp_dir().join("dicc-menu-test");
    let _ = std::fs::remove_dir_all(&folder);
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(folder.join("ERNativeUI.ini"), "[Logging]\r\nEnableLog = 1\r\n[Localization]\r\nLanguage = english\r\n[Runtime]\r\nRegistrationQuietMs = 300\r\n").unwrap();
    std::fs::write(folder.join("dicc.ini"), "key = K\r\nx = 53\r\nopacity = 73\r\n").unwrap();
    let host = folder.join("ERNativeUI.dll");
    std::fs::copy(HOST, &host).unwrap();

    log::open(&folder.join("dicc.log"));
    settings::open(folder.join("dicc.ini"));
    unsafe {
        let path: Vec<u16> = host.to_str().unwrap().replace('/', "\\").encode_utf16().chain([0]).collect();
        assert!(!LoadLibraryW(path.as_ptr()).is_null(), "ERNativeUI did not load");
        // The functions it calls back are in this test program.
        menu::add(GetModuleHandleW(std::ptr::null()));
    }
    std::thread::sleep(std::time::Duration::from_millis(600));
    let theirs = std::fs::read_to_string(folder.join("ERNativeUI.log")).unwrap();
    println!("{theirs}\n{}", std::fs::read_to_string(folder.join("dicc.log")).unwrap());
    let committed = theirs.lines().find(|l| l.contains("Provider committed: id=dicc ")).expect("page not taken");
    assert!(committed.contains("pages=3 rows=11"), "{committed}");
    let compiled = theirs.lines().find(|l| l.contains("Compiled menu:")).expect("menu not built");
    assert!(compiled.contains("popupChoices=1") && compiled.contains("customSliders=4"), "{compiled}");
}
