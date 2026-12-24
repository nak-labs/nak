//! Writes the `file` and `line` records of the `.sym` symbol table from the DWARF of a guest ELF. A path starts at the
//! folder of its crate, so the table does not name a folder of the computer that built the app.

use std::fmt::Write as _;
use std::iter;

use addr2line::Context;
use addr2line::gimli::{Dwarf, EndianSlice, Error, LittleEndian};

use nak_abi::nak_file::{
    INSTRUCTION_BYTES, SYM_FILE_PREFIX, SYM_LINE_PREFIX, SYM_NAME_BYTE_RANGE, SourcePlace, is_symbol_name,
};

use crate::Section;

const JAL_RA: u32 = 0x0EF;
const JALR_RA: u32 = 0x0E7;

pub(crate) struct SourceLines<'a> {
    context: Context<EndianSlice<'a, LittleEndian>>,
    code: Section<'a>,
}

#[derive(Copy, Clone, PartialEq, Eq)]
struct Place {
    file_at: usize,
    line: u32,
}

impl<'a> SourceLines<'a> {
    pub(crate) fn read(code: Section<'a>, find_section: impl Fn(&[u8]) -> Option<Section<'a>>) -> Option<Self> {
        find_section(b".debug_line")?;
        let dwarf = Dwarf::load::<_, Error>(|id| {
            let section = find_section(id.name().as_bytes());
            Ok(EndianSlice::new(
                section.map_or(&[], |section| section.bytes),
                LittleEndian,
            ))
        });
        let context = Context::from_dwarf(dwarf.ok()?).ok()?;
        Some(Self { context, code })
    }

    pub(crate) fn write_line_record(&self, files: &mut String, functions: &mut String, addr: u32, size: u32) {
        let unit = self.context.find_dwarf_and_unit(addr.into()).skip_all_loads();
        let build_folder = unit
            .and_then(|unit| unit.comp_dir)
            .map(|folder| folder.to_string_lossy());
        let build_folder = build_folder.as_deref().unwrap_or_default();
        let pcs = (addr..addr + size).step_by(INSTRUCTION_BYTES as usize);
        let found: Vec<Option<Place>> = pcs.clone().map(|pc| self.find_place(files, build_folder, pc)).collect();
        let Some(&first) = found.iter().flatten().next() else {
            return;
        };
        // LLVM merges the panics of a function into one call without a line, and the line before it belongs to other code
        let places: Vec<Place> = pcs
            .zip(found)
            .scan(first, |last, (pc, found)| {
                let is_merged = found.is_none() && self.is_call_at(pc);
                *last = found.unwrap_or(*last);
                let line = if is_merged { 0 } else { last.line };
                Some(Place { line, ..*last })
            })
            .collect();
        functions.push_str(SYM_LINE_PREFIX);
        let mut last = Place { file_at: 0, line: 0 };
        for (i, run) in places.chunk_by(Place::eq).enumerate() {
            let Some(&place) = run.first() else {
                break;
            };
            if i > 0 {
                functions.push(' ');
            }
            if run.len() > 1 {
                let _ = write!(functions, "{}", run.len());
            }
            if place.file_at != last.file_at {
                let _ = write!(functions, "@{}", place.file_at);
            }
            let _ = write!(functions, "{:+}", i64::from(place.line) - i64::from(last.line));
            last = place;
        }
        functions.push('\n');
    }

    fn is_call_at(&self, pc: u32) -> bool {
        let at = pc.wrapping_sub(self.code.addr) as usize;
        let insn = self.code.bytes.get(at..).and_then(|code| code.first_chunk());
        insn.is_some_and(|&insn| matches!(u32::from_le_bytes(insn) & 0xFFF, JAL_RA | JALR_RA))
    }

    fn find_place(&self, files: &mut String, build_folder: &str, pc: u32) -> Option<Place> {
        let mut frames = self.context.find_frames(pc.into()).skip_all_loads().ok()?;
        let mut places = iter::from_fn(|| frames.next().ok()?).filter_map(|frame| {
            let at = frame.location?;
            let path = at.file.filter(|path| !is_standard_library(path))?;
            Some((shorten_path(path, build_folder)?, at.line.unwrap_or(0)))
        });
        let is_in_nak = |(file, line): &(String, u32)| SourcePlace { file, line: *line }.is_in_nak();
        let innermost = places.next()?;
        let (path, line) = if is_in_nak(&innermost) {
            places.find(|place| !is_in_nak(place)).unwrap_or(innermost)
        } else {
            innermost
        };
        if line == 0 {
            return None;
        }
        let record = format!("{SYM_FILE_PREFIX}{path}\n");
        let file_at = files.find(&record).unwrap_or_else(|| {
            files.push_str(&record);
            files.len() - record.len()
        });
        Some(Place { file_at, line })
    }
}

fn is_standard_library(path: &str) -> bool {
    let path = path.replace('\\', "/");
    path.contains("/rustlib/src/rust/library/") || path.starts_with("/rustc/")
}

fn shorten_path(path: &str, build_folder: &str) -> Option<String> {
    let (mut parts, folder) = (split_path(path), split_path(build_folder));
    let shared = parts
        .iter()
        .zip(&folder)
        .take_while(|(part, of_folder)| part == of_folder)
        .count();
    let start = match parts.iter().rposition(|&part| part == "src") {
        Some(src_at) if src_at >= shared => src_at.saturating_sub(1),
        _ if shared > 0 && shared == folder.len() => shared,
        _ => parts.len().checked_sub(1)?,
    };
    let is_shown = |c: char| u8::try_from(c).is_ok_and(|byte| SYM_NAME_BYTE_RANGE.contains(&byte));
    let path = parts.split_off(start).join("/").replace(|c| !is_shown(c), "?");
    is_symbol_name(path.as_bytes()).then_some(path)
}

fn split_path(path: &str) -> Vec<&str> {
    let mut parts = Vec::new();
    for part in path.split(['/', '\\']) {
        match part {
            "" | "." => {}
            ".." => {
                parts.pop();
            }
            _ => parts.push(part),
        }
    }
    parts
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_path_starts_at_the_folder_of_its_crate_on_every_system() {
        let rows = [
            (
                r"C:\Users\ann\apps\my-app\src\pages\home.rs",
                r"C:\Users\ann\apps\my-app",
                "my-app/src/pages/home.rs",
            ),
            (
                "/home/ann/.cargo/registry/src/index.crates.io-1949cf8c6b5b557f/nak-ui-0.2.0/src/lib.rs",
                "/home/ann/my-app",
                "nak-ui-0.2.0/src/lib.rs",
            ),
            (
                r"D:\src\studio\guest\src\..\..\shared\proto.rs",
                r"D:\src\studio\guest",
                "proto.rs",
            ),
            ("/home/ann/src/hello-c/hello.c", "/home/ann/src/hello-c", "hello.c"),
            (
                "/home/ann/src/my-app/examples/clock.rs",
                "/home/ann/src/my-app",
                "examples/clock.rs",
            ),
            ("/home/ann/μετρητής/src/main.rs", "", "????????/src/main.rs"),
        ];
        for (path, build_folder, shown) in rows {
            assert_eq!(shorten_path(path, build_folder).as_deref(), Some(shown));
        }
    }
}
