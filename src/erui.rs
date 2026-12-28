//! The part of ERNativeUI's interface that DICC uses, after its erui.h (API 1.2).
//! ERNativeUI is MIT licensed, copyright (c) 2026 Flammrock.

use std::ffi::c_void;

pub const VERSION: u32 = 1 << 16 | 2;
pub const OK: u32 = 0;
pub const NOT_READY: u32 = 2;
/// Buttons, submenus, inline choices, dropdowns and custom sliders.
pub const NEEDED: u64 = 1 << 2 | 1 << 3 | 1 << 8 | 1 << 9 | 1 << 17;

/// Text for the player is UTF-16, ids are plain bytes. Both are copied during the call.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct View<T> {
    data: *const T,
    length: u32,
    reserved: u32,
}

impl<T> View<T> {
    pub fn new(text: &[T]) -> Self {
        Self { data: text.as_ptr(), length: text.len() as u32, reserved: 0 }
    }
}

pub type Text = View<u16>;

#[repr(C)]
pub struct Provider {
    pub size: u32,
    pub version: u32,
    pub flags: u32,
    pub priority: i32,
    pub owner: *mut c_void,
    pub id: View<u8>,
    pub name: Text,
}

#[repr(C)]
pub struct Submenu {
    pub size: u32,
    pub flags: u32,
    pub label: Text,
    pub help: Text,
    pub title: Text,
    pub page_help: Text,
    pub enabled: u32,
    pub reserved: u32,
}

#[repr(C)]
pub struct Button {
    pub size: u32,
    pub flags: u32,
    pub label: Text,
    pub help: Text,
    pub pressed: unsafe extern "C" fn(row: *mut c_void),
    pub row: *mut c_void,
    pub enabled: u32,
    pub reserved: u32,
}

pub type Chosen = unsafe extern "C" fn(row: *mut c_void, index: u8);

#[repr(C)]
pub struct Choice {
    pub size: u32,
    pub flags: u32,
    pub label: Text,
    pub help: Text,
    pub changed: Chosen,
    pub row: *mut c_void,
    pub options: *const Text,
    pub count: u32,
    pub initial: u8,
    pub reserved: [u8; 3],
}

#[repr(C)]
pub struct Moved {
    pub size: u32,
    pub flags: u32,
    pub provider: u64,
    pub handle: u64,
    pub index: u32,
    pub count: u32,
    pub reserved: [u32; 2],
}

pub type Slid = unsafe extern "C" fn(row: *mut c_void, moved: *const Moved);

#[repr(C)]
pub struct Slider {
    pub size: u32,
    pub flags: u32,
    pub label: Text,
    pub help: Text,
    pub changed: Slid,
    pub row: *mut c_void,
    pub values: *const Text,
    pub count: u32,
    pub initial: u32,
    pub enabled: u32,
    pub reserved: u32,
}

pub type AddRow<T> = unsafe extern "C" fn(provider: u64, page: u64, row: *const T, handle: *mut u64) -> u32;

pub type SetValue = unsafe extern "C" fn(provider: u64, row: u64, index: u8) -> u32;

/// ERNativeUI fills this in. All its functions are there once it says OK to `VERSION`.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Api {
    pub size: u32,
    pub version: u32,
    pub capabilities: u64,
    pub register: Option<unsafe extern "C" fn(*const Provider, provider: *mut u64, page: *mut u64) -> u32>,
    pub add_button: Option<AddRow<Button>>,
    toggle_slider: [usize; 2],
    pub add_inline_choice: Option<AddRow<Choice>>,
    /// A dropdown: opens a list of all its options.
    pub add_popup_choice: Option<AddRow<Choice>>,
    pub add_submenu: Option<unsafe extern "C" fn(provider: u64, page: u64, *const Submenu, child: *mut u64, handle: *mut u64) -> u32>,
    presentation: usize,
    pub commit: Option<unsafe extern "C" fn(provider: u64) -> u32>,
    pub abort: Option<unsafe extern "C" fn(provider: u64) -> u32>,
    /// Changes what a row shows, without calling back.
    pub set_value: Option<SetValue>,
    /// Its message boxes among them. Another mod that hooks the same game functions, such as
    /// Character Preset Manager, switches those off, so nothing here relies on them.
    get_value_to_numeric_slider: [usize; 30],
    pub add_custom_slider: Option<AddRow<Slider>>,
    custom_slider_values: [usize; 2],
}

pub type GetApi = unsafe extern "C" fn(version: u32, api: *mut Api) -> u32;

impl Api {
    pub fn empty() -> Self {
        // Every field may be zero: numbers, and functions that aren't there yet.
        Self { size: size_of::<Self>() as u32, ..unsafe { std::mem::zeroed() } }
    }
}

// Counted from erui.h: 16 bytes, then 44 functions up to the end of API 1.2.
const _: () = assert!(size_of::<Api>() == 16 + 44 * 8 && std::mem::offset_of!(Api, set_value) == 16 + 10 * 8 && std::mem::offset_of!(Api, add_custom_slider) == 16 + 41 * 8);
