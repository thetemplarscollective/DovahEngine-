//! Havok binary tagfile (packfile) container parsing.
//!
//! Format facts below were measured on the VM's own Skyrim SE files
//! (`hk_2010.2.0-r1`) and cross-checked against public format
//! documentation; layouts are NOT taken from any SDK material.
//!
//! File layout:
//! - 64-byte header: signature `57 E0 E0 57 10 C0 C0 10`, user tag,
//!   file version, 4 layout-rule bytes, section count, the contents
//!   section index/offset, the class-name section index/offset, a
//!   16-byte contents-version string, flags.
//! - One 48-byte section header per section: a 20-byte tag field
//!   (`__classnames__`, `__types__`, `__data__`) followed by seven
//!   u32s: absolute data start, then the local-fixup, global-fixup,
//!   virtual-fixup, exports, imports and end offsets — all six
//!   relative to the section's data start.
//! - `__classnames__` content: repeated entries of
//!   {u32 signature, u8 marker (0x09 in these files), NUL-terminated
//!   class name}, padded with 0xFF to the section end.
//! - `__types__` is present but EMPTY (length 0) in Skyrim's shipped
//!   files: class identity is carried by `__classnames__` plus the
//!   virtual fixups; member layouts for the classes this crate reads
//!   come from public format knowledge, verified against the data.
//! - `__data__` content: the serialized object graph, then the
//!   fixup tables. Local fixups are {u32 from, u32 to} pairs within
//!   the section; global and virtual fixups are
//!   {u32 from, i32 section, u32 to} triples. A virtual fixup's
//!   target is the class-name string inside `__classnames__` (its
//!   offset points at the name, past the signature/marker prefix),
//!   which is how each object's class is known. Pointer slots in the
//!   object data are zero in the file; the fixup tables are the only
//!   record of where they point.

use std::collections::HashMap;
use std::fmt;

pub const SIGNATURE: [u8; 8] = [0x57, 0xE0, 0xE0, 0x57, 0x10, 0xC0, 0xC0, 0x10];
const HEADER_LEN: usize = 64;
const SECTION_HEADER_LEN: usize = 48;

/// A resolved pointer target: (section index, offset within section).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Ptr {
    pub section: u32,
    pub offset: u32,
}

#[derive(Debug)]
pub enum HkxError {
    BadSignature,
    Truncated(&'static str),
    BadUtf8,
    UnknownSection(String),
    MissingDataSection,
}

impl fmt::Display for HkxError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            HkxError::BadSignature => write!(f, "not a Havok packfile (bad signature)"),
            HkxError::Truncated(what) => write!(f, "truncated packfile: {what}"),
            HkxError::BadUtf8 => write!(f, "invalid UTF-8 in packfile string"),
            HkxError::UnknownSection(tag) => write!(f, "unknown packfile section {tag:?}"),
            HkxError::MissingDataSection => write!(f, "packfile has no __data__ section"),
        }
    }
}

impl std::error::Error for HkxError {}

pub type Result<T> = std::result::Result<T, HkxError>;

#[derive(Debug, Clone)]
pub struct Section {
    pub tag: String,
    /// Absolute file offset of the section's data.
    pub data_start: usize,
    /// Absolute file offset one past the section's data + tables.
    pub end: usize,
    /// Section-relative offset where the local fixup table starts.
    pub local_fixups: usize,
    /// Section-relative offset where the global fixup table starts.
    pub global_fixups: usize,
    /// Section-relative offset where the virtual fixup table starts.
    pub virtual_fixups: usize,
    /// Section-relative offset where the exports table starts
    /// (== end of the virtual fixup table).
    pub exports: usize,
}

impl Section {
    /// Length of the section's object-data region (before the
    /// fixup tables).
    pub fn data_len(&self) -> usize {
        self.local_fixups
    }
}

#[derive(Debug, Clone)]
pub struct ClassName {
    pub signature: u32,
    /// Offset of the name string within the `__classnames__`
    /// section (this is what virtual fixups point at).
    pub name_offset: u32,
    pub name: String,
}

/// A parsed packfile. All offsets exposed by this API are relative
/// to the start of the relevant section's data unless stated.
#[derive(Debug)]
pub struct Packfile {
    bytes: Vec<u8>,
    contents_version: String,
    sections: Vec<Section>,
    data_section: usize,
    classnames: Vec<ClassName>,
    /// Data-section local fixups: field offset -> target offset.
    local: HashMap<u32, u32>,
    /// Data-section global fixups: field offset -> pointer target.
    global: HashMap<u32, Ptr>,
    /// Data-section virtual fixups: object offset -> class name.
    virtuals: HashMap<u32, String>,
    /// Offset of the root object within the data section.
    root_offset: u32,
}

fn u32le(b: &[u8], off: usize) -> Result<u32> {
    b.get(off..off + 4)
        .map(|s| u32::from_le_bytes(s.try_into().unwrap()))
        .ok_or(HkxError::Truncated("u32 read"))
}

fn i32le(b: &[u8], off: usize) -> Result<i32> {
    Ok(u32le(b, off)? as i32)
}

impl Packfile {
    pub fn from_bytes(bytes: Vec<u8>) -> Result<Self> {
        if bytes.len() < HEADER_LEN || bytes[0..8] != SIGNATURE {
            return Err(HkxError::BadSignature);
        }
        let num_sections = u32le(&bytes, 0x14)? as usize;
        let contents_section = u32le(&bytes, 0x18)? as usize;
        let contents_offset = u32le(&bytes, 0x1c)?;
        let version_raw = &bytes[0x28..0x28 + 16];
        let version_end = version_raw.iter().position(|&c| c == 0).unwrap_or(16);
        let contents_version = String::from_utf8_lossy(&version_raw[..version_end]).into_owned();

        let mut sections = Vec::with_capacity(num_sections);
        for i in 0..num_sections {
            let base = HEADER_LEN + i * SECTION_HEADER_LEN;
            let tag_bytes = bytes
                .get(base..base + 20)
                .ok_or(HkxError::Truncated("section header"))?;
            let tag_end = tag_bytes.iter().position(|&c| c == 0).unwrap_or(20);
            let tag = String::from_utf8_lossy(&tag_bytes[..tag_end]).into_owned();
            let f = |n: usize| u32le(&bytes, base + 20 + n * 4).map(|v| v as usize);
            let data_start = f(0)?;
            let local = f(1)?;
            let global = f(2)?;
            let virtual_ = f(3)?;
            let exports = f(4)?;
            let end_rel = f(6)?;
            sections.push(Section {
                tag,
                data_start,
                end: data_start + end_rel,
                local_fixups: local,
                global_fixups: global,
                virtual_fixups: virtual_,
                exports,
            });
        }
        let data_section = sections
            .iter()
            .position(|s| s.tag == "__data__")
            .ok_or(HkxError::MissingDataSection)?;
        let _ = contents_section; // Skyrim files: always the __data__ index (2).

        // Class names.
        let cn_section = sections
            .iter()
            .find(|s| s.tag == "__classnames__")
            .ok_or(HkxError::UnknownSection("__classnames__".into()))?;
        let mut classnames = Vec::new();
        {
            let start = cn_section.data_start;
            let limit = start + cn_section.data_len();
            let mut off = start;
            while off + 5 <= limit && bytes[off + 4] == 0x09 {
                let signature = u32le(&bytes, off)?;
                let name_start = off + 5;
                let name_end = bytes[name_start..limit]
                    .iter()
                    .position(|&c| c == 0)
                    .map(|p| name_start + p)
                    .ok_or(HkxError::Truncated("class name"))?;
                let name = std::str::from_utf8(&bytes[name_start..name_end])
                    .map_err(|_| HkxError::BadUtf8)?
                    .to_owned();
                classnames.push(ClassName {
                    signature,
                    name_offset: (name_start - start) as u32,
                    name,
                });
                off = name_end + 1;
            }
        }
        let name_by_offset: HashMap<u32, String> = classnames
            .iter()
            .map(|c| (c.name_offset, c.name.clone()))
            .collect();

        // Fixup tables of the data section.
        let ds = &sections[data_section];
        let base = ds.data_start;
        let mut local = HashMap::new();
        let mut off = base + ds.local_fixups;
        let local_end = base + ds.global_fixups;
        while off + 8 <= local_end {
            let from = u32le(&bytes, off)?;
            let to = u32le(&bytes, off + 4)?;
            local.insert(from, to);
            off += 8;
        }
        let mut global = HashMap::new();
        let mut off = base + ds.global_fixups;
        let global_end = base + ds.virtual_fixups;
        while off + 12 <= global_end {
            let from = u32le(&bytes, off)?;
            let section = i32le(&bytes, off + 4)?;
            let to = u32le(&bytes, off + 8)?;
            global.insert(
                from,
                Ptr {
                    section: section as u32,
                    offset: to,
                },
            );
            off += 12;
        }
        let mut virtuals = HashMap::new();
        let mut off = base + ds.virtual_fixups;
        let virtual_end = base + ds.exports;
        while off + 12 <= virtual_end {
            let from = u32le(&bytes, off)?;
            let _section = i32le(&bytes, off + 4)?;
            let to = u32le(&bytes, off + 8)?;
            if let Some(name) = name_by_offset.get(&to) {
                virtuals.insert(from, name.clone());
            }
            off += 12;
        }

        Ok(Packfile {
            bytes,
            contents_version,
            sections,
            data_section,
            classnames,
            local,
            global,
            virtuals,
            root_offset: contents_offset,
        })
    }

    pub fn contents_version(&self) -> &str {
        &self.contents_version
    }

    pub fn sections(&self) -> &[Section] {
        &self.sections
    }

    pub fn classnames(&self) -> &[ClassName] {
        &self.classnames
    }

    /// Index of the `__data__` section (2 in Skyrim's files).
    pub fn data_section_index(&self) -> u32 {
        self.data_section as u32
    }

    /// The raw bytes of the `__data__` section's object-data region.
    pub fn data(&self) -> &[u8] {
        let ds = &self.sections[self.data_section];
        &self.bytes[ds.data_start..ds.data_start + ds.data_len()]
    }

    /// Raw bytes of any section's object-data region.
    pub fn section_data(&self, section: u32) -> &[u8] {
        let s = &self.sections[section as usize];
        &self.bytes[s.data_start..s.data_start + s.data_len()]
    }

    /// Offset of the root object within the data section.
    pub fn root_offset(&self) -> u32 {
        self.root_offset
    }

    /// The class of the object starting at `offset` in the data
    /// section, from the virtual fixup table.
    pub fn class_of(&self, offset: u32) -> Option<&str> {
        self.virtuals.get(&offset).map(|s| s.as_str())
    }

    /// All (offset, class) pairs from the virtual fixup table,
    /// sorted by offset — the file's object directory.
    pub fn objects(&self) -> Vec<(u32, &str)> {
        let mut v: Vec<(u32, &str)> = self
            .virtuals
            .iter()
            .map(|(k, s)| (*k, s.as_str()))
            .collect();
        v.sort_by_key(|(o, _)| *o);
        v
    }

    /// Resolve the pointer stored in the field at `field_offset`
    /// (data-section relative). Returns `None` for a null pointer
    /// (a slot with no fixup).
    pub fn ptr_at(&self, field_offset: u32) -> Option<Ptr> {
        if let Some(to) = self.local.get(&field_offset) {
            return Some(Ptr {
                section: self.data_section_index(),
                offset: *to,
            });
        }
        self.global.get(&field_offset).copied()
    }

    /// Read a NUL-terminated string at a resolved pointer target.
    pub fn string_at(&self, ptr: Ptr) -> Result<&str> {
        let data = self.section_data(ptr.section);
        let start = ptr.offset as usize;
        let slice = data.get(start..).ok_or(HkxError::Truncated("string"))?;
        let end = slice.iter().position(|&c| c == 0).unwrap_or(slice.len());
        std::str::from_utf8(&slice[..end]).map_err(|_| HkxError::BadUtf8)
    }

    /// Read a string pointer field: the string the field at
    /// `field_offset` points to, if any.
    pub fn string_field(&self, field_offset: u32) -> Result<Option<&str>> {
        match self.ptr_at(field_offset) {
            Some(p) => Ok(Some(self.string_at(p)?)),
            None => Ok(None),
        }
    }

    // -- primitive readers over the data section -------------------

    pub fn u8_at(&self, off: u32) -> Result<u8> {
        self.data()
            .get(off as usize)
            .copied()
            .ok_or(HkxError::Truncated("u8 read"))
    }

    pub fn i8_at(&self, off: u32) -> Result<i8> {
        Ok(self.u8_at(off)? as i8)
    }

    pub fn u16_at(&self, off: u32) -> Result<u16> {
        let d = self.data();
        d.get(off as usize..off as usize + 2)
            .map(|s| u16::from_le_bytes(s.try_into().unwrap()))
            .ok_or(HkxError::Truncated("u16 read"))
    }

    pub fn i16_at(&self, off: u32) -> Result<i16> {
        Ok(self.u16_at(off)? as i16)
    }

    pub fn u32_at(&self, off: u32) -> Result<u32> {
        let d = self.data();
        d.get(off as usize..off as usize + 4)
            .map(|s| u32::from_le_bytes(s.try_into().unwrap()))
            .ok_or(HkxError::Truncated("u32 read"))
    }

    pub fn i32_at(&self, off: u32) -> Result<i32> {
        Ok(self.u32_at(off)? as i32)
    }

    pub fn f32_at(&self, off: u32) -> Result<f32> {
        Ok(f32::from_bits(self.u32_at(off)?))
    }

    /// Read an `hkArray<T>` header at `off`: the array's data
    /// pointer (resolved through the fixup tables) and its element
    /// count. The capacity/flags word is not exposed; the high bit
    /// (0x8000_0000) is an ownership flag, not part of the count.
    pub fn array_at(&self, off: u32) -> Result<(Option<Ptr>, u32)> {
        let size = self.u32_at(off + 8)?;
        Ok((self.ptr_at(off), size))
    }
}
