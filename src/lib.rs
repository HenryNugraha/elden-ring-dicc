//! DICC: Damage Indicator & Combat Counter. Watches HP changes, credits them, and draws the result.
//! It never writes to game memory apart from the hook jumps themselves, and asks the game to move
//! a few parts of its HUD.

pub mod catalog;
pub mod config;
pub mod coop;
pub mod credit;
pub mod draw;
pub mod erui;
pub mod fight;
pub mod files;
pub mod game;
pub mod hooks;
pub mod hotkey;
pub mod hud;
pub mod links;
pub mod log;
pub mod menu;
pub mod overlay;
pub mod pictures;
pub mod settings;
pub mod share;
pub mod steam;
pub mod traces;

use hudhook::hooks::dx12::ImguiDx12Hooks;
use hudhook::windows::Win32::Foundation::HINSTANCE;
use hudhook::Hudhook;
use overlay::Overlay;
use std::ffi::c_void;
use std::path::PathBuf;
use std::time::Duration;
use windows_sys::Win32::Foundation::HMODULE;
use windows_sys::Win32::System::LibraryLoader::{
    DisableThreadLibraryCalls, GetModuleFileNameW, GetModuleHandleW,
};

/// Folder this DLL was loaded from. The settings and the log are next to it.
fn folder_of(module: HMODULE) -> Option<PathBuf> {
    let mut name = [0u16; 1024];
    let len = unsafe { GetModuleFileNameW(module, name.as_mut_ptr(), name.len() as u32) } as usize;
    let path = PathBuf::from(String::from_utf16_lossy(name.get(..len)?));
    Some(path.parent()?.to_path_buf())
}

fn start(module: usize) {
    let Some(folder) = folder_of(module as HMODULE) else { return };
    let base = unsafe { GetModuleHandleW(std::ptr::null()) } as usize;
    if !unsafe { game::is_the_game(base) } {
        return;
    }
    settings::open(folder.join("dicc.ini"));
    if settings::now().log {
        log::open(&folder.join("dicc.log"));
    }
    hooks::COUNTER.lock().unwrap().view = settings::now().view;
    std::thread::spawn(move || unsafe { menu::add(module as HMODULE) });
    // The mod folder is the one above dll/ with the game's parameters in it.
    match folder.ancestors().find(|f| f.join("regulation.bin").exists()).map(PathBuf::from) {
        Some(mod_folder) => drop(std::thread::spawn(move || catalog::load(&mod_folder))),
        None => log::line("no mod files above this DLL, so sources go without names"),
    }
    // The character manager appears once the game has finished unpacking its own code.
    while !unsafe { game::ready(base) } {
        std::thread::sleep(Duration::from_millis(500));
    }
    match unsafe { hooks::install(base) } {
        Ok(()) => {
            log::line("ready: watching HP changes");
            std::thread::spawn(move || coop::run(base));
            if let Err(why) = unsafe { hud::install(base) } {
                log::line(&format!("the game's HUD stays where it is: {why}"));
            }
        }
        Err(why) => return log::line(&format!("not watching: {why}")),
    }
    let overlay = Overlay::new(Some(base));
    let module = HINSTANCE(module as *mut c_void);
    match Hudhook::builder().with::<ImguiDx12Hooks>(overlay).with_hmodule(module).build().apply() {
        Ok(()) => log::line("overlay ready"),
        Err(why) => log::line(&format!("no overlay: {why:?}")),
    }
}

#[no_mangle]
extern "system" fn DllMain(module: HMODULE, reason: u32, _reserved: *mut c_void) -> i32 {
    if reason == 1 {
        unsafe { DisableThreadLibraryCalls(module) };
        let module = module as usize;
        std::thread::spawn(move || start(module));
    }
    1
}
