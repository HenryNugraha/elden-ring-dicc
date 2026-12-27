//! Reads the mod's own data files: packed containers, parameter tables and texts.
//! Anything malformed panics or returns an error; the catalog catches both.

use aes::cipher::{generic_array::GenericArray, BlockDecrypt, KeyInit};
use flate2::read::ZlibDecoder;
use ruzstd::decoding::StreamingDecoder;
use std::collections::{BTreeMap, HashMap};
use std::io::{Cursor, Read};
use std::path::Path;
use windows_sys::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};

pub type Outcome<T> = Result<T, String>;

fn number<const N: usize>(data: &[u8], at: usize) -> [u8; N] {
    data[at..at + N].try_into().unwrap()
}
pub fn u16_at(data: &[u8], at: usize) -> u16 {
    u16::from_le_bytes(number(data, at))
}
pub fn u32_at(data: &[u8], at: usize) -> u32 {
    u32::from_le_bytes(number(data, at))
}
pub fn i32_at(data: &[u8], at: usize) -> i32 {
    i32::from_le_bytes(number(data, at))
}
pub fn u64_at(data: &[u8], at: usize) -> u64 {
    u64::from_le_bytes(number(data, at))
}

fn wide_text(data: &[u8], at: usize) -> String {
    let letters: Vec<u16> = data[at..].chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).take_while(|c| *c != 0).collect();
    String::from_utf16_lossy(&letters)
}

fn plain_text(data: &[u8], at: usize) -> String {
    let end = data[at..].iter().position(|b| *b == 0).unwrap_or(0);
    String::from_utf8_lossy(&data[at..at + end]).into_owned()
}

fn read(source: &mut impl Read, size: u64) -> Outcome<Vec<u8>> {
    let mut data = Vec::with_capacity(size as usize);
    let got = source.take(size).read_to_end(&mut data).map_err(|e| e.to_string())?;
    if got as u64 == size { Ok(data) } else { Err(format!("ends after {got} of {size} bytes")) }
}

/// Unpacks a DCX container as a stream, because the biggest is 425 MB unpacked.
fn unpack(mut source: impl Read + 'static) -> Outcome<Box<dyn Read>> {
    let head = read(&mut source, 0x4c)?;
    if &head[..4] != b"DCX\0" {
        return Err("not a DCX container".into());
    }
    let size = |at| u32::from_be_bytes(number(&head, at));
    let mut packed = source.take(size(0x20).into());
    match &head[0x28..0x2c] {
        b"DFLT" => Ok(Box::new(ZlibDecoder::new(packed))),
        b"ZSTD" => Ok(Box::new(StreamingDecoder::new(packed).map_err(|e| e.to_string())?)),
        b"KRAK" => {
            let packed = read(&mut packed, size(0x20).into())?;
            Ok(Box::new(Cursor::new(unpack_oodle(&packed, size(0x1c) as usize)?)))
        }
        other => Err(format!("packed in an unknown way ({})", String::from_utf8_lossy(other))),
    }
}

/// The game ships this library next to its exe and uses it for the same files.
fn unpack_oodle(packed: &[u8], size: usize) -> Outcome<Vec<u8>> {
    type Unpack = unsafe extern "system" fn(*const u8, i64, *mut u8, i64, i32, i32, i32, usize, i64, usize, usize, usize, i64, i32) -> i64;
    let name: Vec<u16> = "oo2core_6_win64.dll\0".encode_utf16().collect();
    let mut out = vec![0; size];
    let done = unsafe {
        let library = LoadLibraryW(name.as_ptr());
        let unpack = GetProcAddress(library, c"OodleLZ_Decompress".as_ptr().cast()).ok_or("the game's oo2core_6_win64.dll is missing")?;
        let unpack: Unpack = std::mem::transmute(unpack);
        unpack(packed.as_ptr(), packed.len() as i64, out.as_mut_ptr(), size as i64, 1, 0, 0, 0, 0, 0, 0, 0, 0, 3)
    };
    if done == size as i64 { Ok(out) } else { Err(format!("Oodle unpacked {done} of {size} bytes")) }
}

/// One file inside a container.
struct Part {
    name: String,
    start: u64,
    size: u64,
}

/// A container whose list of files has been read, but not the files themselves.
pub struct Container {
    stream: Box<dyn Read>,
    at: u64,
    parts: Vec<Part>,
}

impl Container {
    pub fn open(path: &Path) -> Outcome<Self> {
        Self::from(unpack(std::io::BufReader::with_capacity(1 << 20, open(path)?))?)
    }

    /// regulation.bin, which holds every parameter table, is encrypted on top.
    pub fn open_regulation(path: &Path) -> Outcome<Self> {
        const KEY: [u8; 32] = [
            0x99, 0xbf, 0xfc, 0x36, 0x6a, 0x6b, 0xc8, 0xc6, 0xf5, 0x82, 0x7d, 0x09, 0x36, 0x02, 0xd6, 0x76, //
            0xc4, 0x28, 0x92, 0xa0, 0x1c, 0x20, 0x7f, 0xb0, 0x24, 0xd3, 0xaf, 0x4e, 0x49, 0x3f, 0xef, 0x99,
        ];
        let mut data = Vec::new();
        open(path)?.read_to_end(&mut data).map_err(|e| e.to_string())?;
        let cipher = aes::Aes256::new(&KEY.into());
        let mut plain = data[16..].to_vec();
        // Each block is mixed with the encrypted block before it.
        for (block, before) in plain.chunks_exact_mut(16).zip(data.chunks_exact(16)) {
            cipher.decrypt_block(GenericArray::from_mut_slice(block));
            block.iter_mut().zip(before).for_each(|(b, p)| *b ^= p);
        }
        Self::from(unpack(Cursor::new(plain))?)
    }

    fn from(mut stream: Box<dyn Read>) -> Outcome<Self> {
        let mut head = read(&mut stream, 0x10)?;
        let mut more = |head: &mut Vec<u8>, until: u64| -> Outcome<()> {
            let missing = until.saturating_sub(head.len() as u64);
            head.extend(read(&mut stream, missing)?);
            Ok(())
        };
        let parts = match &head[..4] {
            b"BND4" => {
                more(&mut head, 0x40)?;
                let list_end = u64_at(&head, 0x28);
                more(&mut head, list_end)?;
                binder_parts(&head)?
            }
            b"TPF\0" => {
                let count = u32_at(&head, 8) as usize;
                more(&mut head, 0x10 + count as u64 * 0x14)?;
                let entry = |i: usize| 0x10 + i * 0x14;
                let list_end = (0..count).map(|i| u32_at(&head, entry(i))).min().unwrap_or(0);
                more(&mut head, list_end.into())?;
                let part = |at| Part { name: wide_text(&head, u32_at(&head, at + 0xc) as usize), start: u32_at(&head, at).into(), size: u32_at(&head, at + 4).into() };
                (0..count).map(|i| part(entry(i))).collect()
            }
            other => return Err(format!("unknown container ({})", String::from_utf8_lossy(other))),
        };
        Ok(Self { stream, at: head.len() as u64, parts })
    }

    /// Hands over the wanted files. Names come without folder.
    pub fn each(mut self, wanted: impl Fn(&str) -> bool, mut take: impl FnMut(&str, Vec<u8>)) -> Outcome<()> {
        self.parts.sort_by_key(|p| p.start);
        for part in self.parts {
            let name = part.name.rsplit(['\\', '/']).next().unwrap_or_default();
            if part.size == 0 || part.start < self.at || !wanted(name) {
                continue;
            }
            std::io::copy(&mut (&mut self.stream).take(part.start - self.at), &mut std::io::sink()).map_err(|e| e.to_string())?;
            let data = read(&mut self.stream, part.size)?;
            self.at = part.start + part.size;
            take(name, data);
        }
        Ok(())
    }
}

fn open(path: &Path) -> Outcome<std::fs::File> {
    std::fs::File::open(path).map_err(|e| e.to_string())
}

fn binder_parts(head: &[u8]) -> Outcome<Vec<Part>> {
    let count = u32_at(head, 0xc) as usize;
    let entry_size = u64_at(head, 0x20) as usize;
    let (wide, raw_format) = (head[0x30] != 0, head[0x31]);
    let as_is = head[0xa] == 0 || raw_format & 0x81 == 1;
    let format = if as_is { raw_format } else { raw_format.reverse_bits() };
    let (ids, names, long, sized) = (format & 2 != 0, format & 0xc != 0, format & 0x10 != 0, format & 0x20 != 0);
    if !names {
        return Err("container without file names".into());
    }
    let part = |i: usize| {
        let at = 0x40 + i * entry_size;
        // Some also store each file's unpacked size, before its place.
        let place = if sized { at + 0x18 } else { at + 0x10 };
        let (start, after) = if long { (u64_at(head, place), place + 8) } else { (u32_at(head, place).into(), place + 4) };
        let name = u32_at(head, if ids { after + 4 } else { after }) as usize;
        Part { name: if wide { wide_text(head, name) } else { plain_text(head, name) }, start, size: u64_at(head, at + 8) }
    };
    Ok((0..count).map(part).collect())
}

/// A parameter table: rows of raw bytes by id. Modders often leave a note on a row.
#[derive(Default)]
pub struct Table {
    data: Vec<u8>,
    rows: BTreeMap<i32, (usize, usize)>,
}

#[derive(Clone, Copy)]
pub struct Row<'a>(&'a [u8]);

impl Row<'_> {
    pub fn u8(&self, at: usize) -> u8 {
        self.0[at]
    }
    pub fn u16(&self, at: usize) -> u16 {
        u16_at(self.0, at)
    }
    pub fn i32(&self, at: usize) -> i32 {
        i32_at(self.0, at)
    }
    pub fn f32(&self, at: usize) -> f32 {
        f32::from_bits(u32_at(self.0, at))
    }
}

impl Table {
    pub fn new(data: Vec<u8>) -> Self {
        let entry = |i: usize| 0x40 + i * 0x18;
        let row = |at| (i32_at(&data, at), (u64_at(&data, at + 8) as usize, u64_at(&data, at + 0x10) as usize));
        let rows = (0..u16_at(&data, 0xa) as usize).map(|i| row(entry(i))).collect();
        Self { data, rows }
    }
    pub fn has(&self, id: i32) -> bool {
        self.rows.contains_key(&id)
    }
    pub fn row(&self, id: i32) -> Option<Row<'_>> {
        self.rows.get(&id).map(|(start, _)| Row(&self.data[*start..]))
    }
    pub fn all(&self) -> impl Iterator<Item = (i32, Row<'_>)> {
        self.rows.iter().map(|(id, (start, _))| (*id, Row(&self.data[*start..])))
    }
    pub fn note(&self, id: i32) -> String {
        match self.rows.get(&id) {
            Some((_, at)) if *at != 0 && self.data[0x2e] & 1 != 0 => wide_text(&self.data, *at),
            Some((_, at)) if *at != 0 => plain_text(&self.data, *at),
            _ => String::new(),
        }
    }
}

/// Texts of one kind, like every weapon's name, by id.
pub fn texts(data: &[u8]) -> HashMap<i32, String> {
    let strings = u64_at(data, 0x18) as usize;
    let groups = (0..u32_at(data, 0xc) as usize).map(|g| 0x28 + g * 0x10);
    groups
        .flat_map(|at| {
            let (index, first, last) = (i32_at(data, at), i32_at(data, at + 4), i32_at(data, at + 8));
            (first..=last).map(move |id| (id, (index + id - first) as usize))
        })
        .filter_map(|(id, index)| match u64_at(data, strings + index * 8) as usize {
            0 => None,
            at => Some((id, wide_text(data, at))),
        })
        .collect()
}
