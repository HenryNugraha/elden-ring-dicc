//! Steam's own messages between two players, through the Steam library the game already uses.
//! They travel on a channel of our own, so neither the game nor Seamless Co-op sees them.

use std::ffi::{c_char, c_void};
use windows_sys::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress};

/// "DICC" as a number.
const CHANNEL: i32 = 0x4449_4343;
/// Arrives, in order, and reconnects by itself after a drop.
const RELIABLE: i32 = 8 | 32;
const STEAM_ID: i32 = 16;

/// `SteamNetworkingIdentity`: a kind, the size of what follows, and room for 128 bytes.
#[repr(C)]
struct Identity {
    kind: i32,
    size: i32,
    id: u64,
    rest: [u64; 15],
}

impl Identity {
    fn of(id: u64) -> Self {
        Self { kind: STEAM_ID, size: 8, id, rest: [0; 15] }
    }
}

/// The start of `SteamNetworkingMessage_t`.
#[repr(C)]
struct Incoming {
    data: *const u8,
    size: i32,
    connection: u32,
    from: Identity,
}

type Get = unsafe extern "C" fn() -> *mut c_void;
type Send = unsafe extern "C" fn(*mut c_void, *const Identity, *const u8, u32, i32, i32) -> i32;
type Receive = unsafe extern "C" fn(*mut c_void, i32, *mut *mut Incoming, i32) -> i32;
type Accept = unsafe extern "C" fn(*mut c_void, *const Identity) -> bool;
type Release = unsafe extern "C" fn(*mut Incoming);

pub struct Steam {
    messages: *mut c_void,
    send: Send,
    receive: Receive,
    accept: Accept,
    release: Release,
}

impl Steam {
    /// None until the game has started Steam.
    pub fn find() -> Option<Self> {
        let name: Vec<u16> = "steam_api64.dll\0".encode_utf16().collect();
        unsafe {
            let library = GetModuleHandleW(name.as_ptr());
            if library.is_null() {
                return None;
            }
            let get = |name: &std::ffi::CStr| GetProcAddress(library, name.as_ptr().cast::<c_char>().cast());
            let messages = std::mem::transmute::<_, Get>(get(c"SteamAPI_SteamNetworkingMessages_SteamAPI_v002")?)();
            (!messages.is_null()).then_some(())?;
            Some(Self {
                messages,
                send: std::mem::transmute::<_, Send>(get(c"SteamAPI_ISteamNetworkingMessages_SendMessageToUser")?),
                receive: std::mem::transmute::<_, Receive>(get(c"SteamAPI_ISteamNetworkingMessages_ReceiveMessagesOnChannel")?),
                accept: std::mem::transmute::<_, Accept>(get(c"SteamAPI_ISteamNetworkingMessages_AcceptSessionWithUser")?),
                release: std::mem::transmute::<_, Release>(get(c"SteamAPI_SteamNetworkingMessage_t_Release")?),
            })
        }
    }

    /// Steam's result code, 1 when it's on its way.
    pub fn send(&self, to: u64, bytes: &[u8]) -> i32 {
        unsafe { (self.send)(self.messages, &Identity::of(to), bytes.as_ptr(), bytes.len() as u32, RELIABLE, CHANNEL) }
    }

    /// Steam holds back someone's messages until we accept them or write to them first.
    pub fn accept(&self, from: u64) {
        unsafe { (self.accept)(self.messages, &Identity::of(from)) };
    }

    pub fn receive(&self, mut each: impl FnMut(u64, &[u8])) {
        let mut batch = [std::ptr::null_mut::<Incoming>(); 32];
        loop {
            let count = unsafe { (self.receive)(self.messages, CHANNEL, batch.as_mut_ptr(), batch.len() as i32) }.max(0) as usize;
            for message in &batch[..count.min(batch.len())] {
                unsafe {
                    let m = &**message;
                    if m.from.kind == STEAM_ID && !m.data.is_null() && m.size > 0 {
                        each(m.from.id, std::slice::from_raw_parts(m.data, m.size as usize));
                    }
                    (self.release)(*message);
                }
            }
            if count < batch.len() {
                return;
            }
        }
    }
}
