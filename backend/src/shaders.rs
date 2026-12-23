// SPDX-License-Identifier: GPL-3.0-or-later
// Additional terms under GPL section 7: see ADDITIONAL-TERMS.md
// Copyright (c) 2026 Rayek

//! Whether a Lossless Scaling lsfg-vk.dll has the shaders of LSFG 4.0: a game whose profile asks for that model without
//! them freezes. lsfg-vk 2.1.0 takes them from the DLL's RT_RCDATA resources 101 to 163, as SPIR-V.
//!
//! The DLL is somebody else's file: every offset in it is checked by reading there, and any layout but the known one
//! means no LSFG 4.0. A resource tree is followed for its three levels only, so one that loops ends too.

use std::cell::RefCell;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::time::SystemTime;

const RT_RCDATA: u32 = 10;
const LSFG4: std::ops::RangeInclusive<u32> = 101..=163;
const SPIRV: [u8; 4] = [0x03, 0x02, 0x23, 0x07];
/// The bit of a resource entry that marks a name instead of a number, or a folder instead of data.
const HIGH: u32 = 1 << 31;

/// `len` bytes from `at`; the callers' lengths come from 16-bit counts, so at most a few MB.
fn read(file: &mut (impl Read + Seek), at: u64, len: usize) -> Option<Vec<u8>> {
    let mut data = vec![0; len];
    file.seek(SeekFrom::Start(at)).ok()?;
    file.read_exact(&mut data).ok()?;
    Some(data)
}

/// The little-endian number of `len` bytes at `at`.
fn number(data: &[u8], at: usize, len: usize) -> Option<u32> {
    let bytes = data.get(at..at + len)?;
    Some(bytes.iter().rev().fold(0, |n, b| n << 8 | u32::from(*b)))
}

/// The (number or name, offset) pairs of the resource folder at `at`.
fn entries(file: &mut (impl Read + Seek), at: u64) -> Option<Vec<(u32, u32)>> {
    let head = read(file, at, 16)?;
    let count = number(&head, 12, 2)? + number(&head, 14, 2)?;
    let pairs = read(file, at + 16, count as usize * 8)?;
    let pair = |p: &[u8; 8]| Some((number(p, 0, 4)?, number(p, 4, 4)?));
    pairs.as_chunks().0.iter().map(pair).collect()
}

/// `Some` when the DLL has LSFG 4.0.
fn find(file: &mut (impl Read + Seek)) -> Option<()> {
    let dos = read(file, 0, 64)?;
    let pe = u64::from(number(&dos, 60, 4)?);
    let head = read(file, pe, 24)?;
    if !dos.starts_with(b"MZ") || !head.starts_with(b"PE\0\0") {
        return None;
    }
    let optional = read(file, pe + 24, number(&head, 20, 2)? as usize)?;
    let folders = match number(&optional, 0, 2)? {
        0x10b => 96,  // 32-bit
        0x20b => 112, // 64-bit
        _ => return None,
    };
    if number(&optional, folders - 4, 4)? < 3 {
        return None; // the third one is the resources
    }
    let sections = number(&head, 6, 2)? as usize * 40;
    let sections = read(file, pe + 24 + optional.len() as u64, sections)?;
    // where in the file the `len` bytes at a memory address are
    let place = |address: u32, len: u32| {
        sections.as_chunks::<40>().0.iter().find_map(|s| {
            let offset = address.checked_sub(number(s, 12, 4)?)?;
            let inside = u64::from(offset) + u64::from(len) <= u64::from(number(s, 16, 4)?);
            inside.then_some(u64::from(number(s, 20, 4)?) + u64::from(offset))
        })
    };
    let root = place(number(&optional, folders + 16, 4)?, 16)?;
    // a name has the high bit, so it is never taken for a number
    let folder = |entries: &[(u32, u32)], wanted: u32| {
        let (_, offset) = entries.iter().find(|(id, _)| *id == wanted)?;
        (offset & HIGH != 0).then_some(root + u64::from(offset & !HIGH))
    };
    let types = entries(file, root)?;
    let shaders = entries(file, folder(&types, RT_RCDATA)?)?;
    for id in LSFG4 {
        let (_, leaf) = *entries(file, folder(&shaders, id)?)?.first()?;
        let leaf = (leaf & HIGH == 0).then_some(root + u64::from(leaf))?;
        let leaf = read(file, leaf, 16)?;
        let len = number(&leaf, 4, 4)?;
        let at = place(number(&leaf, 0, 4)?, len)?;
        read(file, at + u64::from(len.checked_sub(1)?), 1)?; // the file is not cut short before its end
        if id == *LSFG4.start() && read(file, at, 4)? != SPIRV {
            return None;
        }
    }
    Some(())
}

/// The last DLL found to have LSFG 4.0, not read again until it changes: the panel asks every 5 s. Any other answer may
/// come from a read that failed, and is quick to work out again.
#[derive(Default)]
pub struct Shaders(RefCell<Option<(PathBuf, SystemTime, u64)>>);

impl Shaders {
    pub fn lsfg4(&self, dll: &Path) -> bool {
        let Ok(meta) = std::fs::metadata(dll) else {
            return false;
        };
        // Lossless Scaling's own DLL has resources of these numbers too, for Windows
        let own = |name: &std::ffi::OsStr| name.eq_ignore_ascii_case("Lossless.dll");
        if !meta.is_file() || dll.file_name().is_none_or(own) {
            return false;
        }
        let when = meta.modified().unwrap_or(SystemTime::UNIX_EPOCH);
        let this = Some((dll.to_owned(), when, meta.len()));
        if *self.0.borrow() == this {
            return true;
        }
        let has = std::fs::File::open(dll).is_ok_and(|mut file| find(&mut file).is_some());
        if has {
            *self.0.borrow_mut() = this;
        }
        has
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use std::io::Cursor;

    use proptest::prelude::*;
    use proptest::sample::Index;

    use super::*;
    use crate::service::tests::TempDir;

    const ROOT: usize = 0x200;

    fn put(data: &mut [u8], at: usize, bytes: &[u8]) {
        data[at..at + bytes.len()].copy_from_slice(bytes);
    }

    /// A 64-bit DLL with one section, whose RT_RCDATA has these entries (a number, or a name with [`HIGH`]), each with
    /// one language and four bytes of data.
    pub(crate) fn dll(ids: impl IntoIterator<Item = u32>) -> Vec<u8> {
        let ids: Vec<u32> = ids.into_iter().collect();
        let folder = |named: usize, entries: &[(u32, usize)]| {
            let mut out = vec![0; 12];
            out.extend((named as u16).to_le_bytes());
            out.extend(((entries.len() - named) as u16).to_le_bytes());
            for (id, offset) in entries {
                out.extend(id.to_le_bytes());
                out.extend((*offset as u32).to_le_bytes());
            }
            out
        };
        let high = HIGH as usize;
        let languages = 24 + 16 + ids.len() * 8; // after the types and the numbers; 24 + 16 + 4 bytes each
        let at = |n: usize| languages + n * 44;
        let mut section = folder(0, &[(RT_RCDATA, high | 24)]);
        let named = ids.iter().filter(|id| **id & HIGH != 0).count();
        let number = |(n, id): (usize, &u32)| (*id, high | at(n));
        let numbers: Vec<_> = ids.iter().enumerate().map(number).collect();
        section.extend(folder(named, &numbers));
        for n in 0..ids.len() {
            section.extend(folder(0, &[(1033, at(n) + 24)]));
            section.extend((0x1000 + at(n) as u32 + 40).to_le_bytes());
            section.extend([4, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
            section.extend(SPIRV);
        }
        let mut data = vec![0; ROOT];
        put(&mut data, 0, b"MZ");
        put(&mut data, 60, &[64]);
        put(&mut data, 64, b"PE\0\0");
        put(&mut data, 64 + 6, &[1]); // sections
        put(&mut data, 64 + 20, &[240]); // the optional header
        put(&mut data, 88, &[0x0b, 0x02]);
        put(&mut data, 88 + 108, &[16]);
        put(&mut data, 88 + 112 + 16, &0x1000u32.to_le_bytes());
        put(&mut data, 88 + 240 + 12, &0x1000u32.to_le_bytes());
        let size = section.len() as u32;
        put(&mut data, 88 + 240 + 16, &size.to_le_bytes());
        put(&mut data, 88 + 240 + 20, &(ROOT as u32).to_le_bytes());
        data.extend(section);
        data
    }

    fn has(data: &[u8]) -> bool {
        find(&mut Cursor::new(data)).is_some()
    }

    #[test]
    fn lsfg_4_needs_every_number_and_spir_v() {
        let good = dll(LSFG4);
        assert!(has(&good));
        assert!(has(&dll(1..=400)));
        assert!(!has(&dll(102..=163)));
        assert!(!has(&dll(101..=162)));
        assert!(!has(&dll((101..=163).filter(|id| *id != 130))));
        assert!(!has(&dll([])));
        // a name is skipped, whatever its low bits say
        assert!(has(&dll([HIGH | 101, HIGH | 7].into_iter().chain(LSFG4))));
        assert!(!has(&dll(std::iter::once(HIGH | 101).chain(102..=163))));
        let mut windows = good.clone();
        let at = windows.windows(4).position(|w| w == SPIRV).unwrap();
        put(&mut windows, at, b"DXBC");
        assert!(!has(&windows));
    }

    #[test]
    fn both_headers_and_the_resource_folder_are_needed() {
        let good = dll(LSFG4);
        for (at, bytes, wanted) in [
            (0, b"ZM", false),
            (64, b"NE", false),
            (88 + 108, &[2, 0], false), // the resources are the third data folder
            (88 + 108, &[3, 0], true),
        ] {
            let mut data = good.clone();
            put(&mut data, at, bytes);
            assert_eq!(has(&data), wanted, "{at} {bytes:?}");
        }
    }

    #[test]
    fn a_32_bit_dll_has_its_data_folders_16_bytes_earlier() {
        let mut data = dll(LSFG4);
        put(&mut data, 88, &[0x0b, 0x01]);
        put(&mut data, 88 + 92, &[16]);
        put(&mut data, 88 + 96 + 16, &0x1000u32.to_le_bytes());
        put(&mut data, 88 + 112 + 16, &[0; 4]); // where a 64-bit one has them
        assert!(has(&data));
    }

    #[test]
    fn the_resources_may_be_in_a_later_section() {
        let mut data = dll(LSFG4);
        let first = 88 + 240;
        data.copy_within(first..first + 40, first + 40);
        put(&mut data, first, &[0; 40]);
        put(&mut data, 64 + 6, &[2]);
        assert!(has(&data));
    }

    #[test]
    fn a_dll_cut_anywhere_has_no_lsfg_4() {
        let good = dll(LSFG4);
        for len in 0..good.len() {
            // the last shader has only its last byte checked, which is the last of the file
            assert!(!has(&good[..len]), "{len}");
        }
    }

    #[test]
    fn a_resource_tree_that_loops_or_points_outside_ends() {
        let good = dll(LSFG4);
        let numbers = ROOT + 24 + 16;
        for (at, offset) in [
            (ROOT + 20, HIGH),        // RT_RCDATA is the root again
            (ROOT + 20, 24),          // the right place, but said to be data
            (numbers + 4, HIGH),      // 101 is the root again
            (numbers + 4, HIGH | 24), // 101 is the folder it is in
            (numbers + 4, 24),        // 101 is data at once
            (ROOT + 20, u32::MAX),    // far outside
            (numbers + 4, u32::MAX),
        ] {
            let mut data = good.clone();
            put(&mut data, at, &offset.to_le_bytes());
            assert!(!has(&data), "{at} {offset:x}");
        }
        let mut data = good;
        put(&mut data, ROOT + 12, &[0xff; 4]); // 131070 entries
        assert!(!has(&data));
    }

    #[test]
    fn a_good_dll_is_not_read_again_until_it_changes() {
        let dir = TempDir::new();
        let path = dir.join("lsfg-vk.dll");
        let shaders = Shaders::default();
        assert!(!shaders.lsfg4(&path) && !shaders.lsfg4(Path::new("")));
        assert!(!shaders.lsfg4(&dir.0), "a folder");
        std::fs::write(&path, dll(LSFG4)).unwrap();
        assert!(shaders.lsfg4(&path) && shaders.lsfg4(&path));
        std::fs::write(&path, dll(1..=100)).unwrap();
        assert!(!shaders.lsfg4(&path));
        let own = dir.join("lossless.DLL");
        std::fs::write(&own, dll(LSFG4)).unwrap();
        assert!(!shaders.lsfg4(&own));
    }

    /// Neither the time nor the size of the file changes when it can be read again.
    #[test]
    fn a_dll_that_could_not_be_read_is_looked_at_again() {
        let dir = TempDir::new();
        let path = dir.join("lsfg-vk.dll");
        let good = dll(LSFG4);
        std::fs::write(&path, vec![0; good.len()]).unwrap(); // stands in for the failed read
        let when = std::fs::metadata(&path).unwrap().modified().unwrap();
        let shaders = Shaders::default();
        assert!(!shaders.lsfg4(&path));
        std::fs::write(&path, good).unwrap();
        let file = std::fs::File::options().write(true).open(&path).unwrap();
        file.set_modified(when).unwrap();
        assert!(shaders.lsfg4(&path));
    }

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(256))]

        #[test]
        fn any_bytes_are_no_dll(data in prop::collection::vec(any::<u8>(), 0..600)) {
            prop_assert!(!has(&data));
        }

        #[test]
        fn a_damaged_dll_never_panics(
            damage in prop::collection::vec((any::<Index>(), any::<u32>()), 1..6),
            header in any::<bool>(),
        ) {
            let mut data = dll(LSFG4);
            // half of the runs damage the headers and folders only, which is where the offsets are
            let end = if header { ROOT + 24 + 16 + 63 * 8 } else { data.len() - 4 };
            for (at, value) in damage {
                put(&mut data, at.index(end), &value.to_le_bytes());
            }
            has(&data);
        }
    }
}
