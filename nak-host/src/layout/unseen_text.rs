//! The texts that a frame on screen leaves out, rows of long lists and closed sections, read from frames of the app that
//! do not reach the screen.

use std::collections::HashMap;
use std::collections::hash_map::Entry;
use std::ops::Range;

use super::anchor::find_subtree_end;
use super::{CapturedFrame, is_focusable};
use crate::scale::{to_device_px, to_logical_size};
use nak_abi::element::{A11Y_EXPANDABLE, A11Y_EXPANDED, DISABLED_ID, LAYOUT_HOST_VIRTUAL, UiElement};
use nak_abi::frame::WatchEntry;

const MAX_TEXT_BYTES: usize = 16 * 1024 * 1024;
const MAX_PARTS: usize = 500_000;
// @SECURITY A walk from a text outward and the search for the end of a section go once over each section around it, so
// the ones nested deeper are left out
const MAX_NESTED_SECTIONS: usize = 32;

#[rustfmt::skip]
#[derive(Default)]
pub struct UnseenText {
    parts      : Vec<UnseenPart>,
    /// The number of each row, by its list and its id.
    // @PERF One map with `PartName` as its key took 1.4 ms more for 100,000 rows
    rows       : HashMap<(u64, u64), u32>,
    /// The number of each section, by the id of its header.
    sections   : HashMap<u64, u32>,
    text       : String,
    blocks     : Vec<TextBlock>,
    pub is_cut : bool,
}

impl UnseenText {
    pub fn is_full(&self) -> bool {
        self.text.len() > MAX_TEXT_BYTES || self.parts.len() > MAX_PARTS
    }

    /// `None` when `frame` lacks a row that was read before, or lacks a new row while the list goes on.
    pub fn read_rows(
        &mut self,
        frame: &CapturedFrame,
        list: u64,
        content_height: u32,
        is_first: bool,
    ) -> Option<RowsRead> {
        let elements = frame.elements();
        let record = (frame.virtual_lists.iter()).find(|record| elements[record.index as usize].id == list)?;
        let (rows, has_loose_text) = frame.collect_rows(record.index as usize);
        let last_id = elements[rows.last()?.start].id;
        let is_known = |row: &Range<usize>| self.rows.contains_key(&(list, elements[row.start].id));
        if !is_first && !rows.iter().any(is_known) {
            return None;
        }
        // An app can write its last rows whatever the call asks for, as a chat that stays at its end does
        self.is_cut |= has_loose_text || (is_first && record.above_h > 0);
        let old_count = self.parts.len();
        let rows_height = u64::from(content_height.saturating_sub(record.above_h + record.below_h));
        for lane in rows.chunk_by(|a, b| frame.find_lane(a.start) == frame.find_lane(b.start)) {
            for (at, row) in lane.iter().enumerate() {
                let id = elements[row.start].id;
                let number = self.parts.len() as u32;
                match self.rows.entry((list, id)) {
                    Entry::Vacant(entry) => entry.insert(number),
                    Entry::Occupied(known) => {
                        self.is_cut |= *known.get() as usize >= old_count;
                        continue;
                    }
                };
                self.parts.push(UnseenPart::Row(UnseenRow {
                    list,
                    id,
                    top: record.above_h + (rows_height * at as u64 / lane.len() as u64) as u32,
                }));
                self.read_texts(frame, row.clone(), Some(number));
            }
        }
        (record.below_h == 0 || self.parts.len() > old_count).then_some(RowsRead {
            last_id,
            below_height: record.below_h,
        })
    }

    /// Reads the closed sections of the page that no row had.
    pub fn read_sections(&mut self, frame: &CapturedFrame) {
        self.read_texts(frame, 0..frame.elements().len(), None);
    }

    pub(super) fn part(&self, number: u32) -> Option<&UnseenPart> {
        self.parts.get(number as usize)
    }

    pub(super) fn find_number(&self, name: PartName) -> Option<u32> {
        match name {
            PartName::Row { list, id } => self.rows.get(&(list, id)).copied(),
            PartName::Section { header } => self.sections.get(&header).copied(),
        }
    }

    pub(super) fn has_same_texts(&self, other: &Self) -> bool {
        self.blocks == other.blocks && self.text == other.text
    }

    /// Each text with the number of its part, in the order of the reading.
    pub(super) fn texts(&self) -> impl Iterator<Item = (u32, &str)> {
        let mut start = 0;
        self.blocks.iter().map(move |block| {
            let text = &self.text[start..block.end];
            start = block.end;
            (block.part, text)
        })
    }

    // The texts of `elements` go to the part `row`, or are left out on the page itself, and those of each closed section
    // go to a separate part
    fn read_texts(&mut self, frame: &CapturedFrame, mut elements: Range<usize>, row: Option<u32>) {
        let old_count = self.parts.len();
        let mut part = row;
        let mut around: Vec<TextSpan> = Vec::new();
        loop {
            let Some(header) = self.push_texts(frame, elements.clone(), part, true) else {
                let Some(outer) = around.pop() else {
                    break;
                };
                elements = elements.end..outer.end;
                part = outer.part;
                continue;
            };
            let section = frame.find_section(header);
            self.push_texts(frame, header..section.start, part, false);
            elements.start = section.end;
            if section.is_empty() {
                continue;
            }
            if around.len() == MAX_NESTED_SECTIONS {
                self.is_cut = true;
                continue;
            }
            let id = frame.elements()[header].id;
            let number = self.parts.len() as u32;
            let known = *self.sections.entry(id).or_insert(number);
            if known != number {
                // Two headers can have one id. The page has the sections of the rows read before it too
                self.is_cut |= row.is_some() || known as usize >= old_count;
                continue;
            }
            self.parts.push(UnseenPart::Section {
                header: id,
                around: part,
            });
            around.push(TextSpan {
                end: elements.end,
                part,
            });
            elements = section;
            part = Some(number);
        }
    }

    // Adds the texts of `elements` to `part`. The first closed header ends it and is returned when it `stops_at_header`
    // @PERF The sections are followed outside this loop. A check of the section around it at each element made the reading
    // of 100,000 rows 2 ms slower
    fn push_texts(
        &mut self,
        frame: &CapturedFrame,
        elements: Range<usize>,
        part: Option<u32>,
        stops_at_header: bool,
    ) -> Option<usize> {
        let mut header = None;
        let mut previous = None;
        for index in frame.searched_elements(elements, |_| part.is_some()) {
            if stops_at_header && is_closed_header(&frame.elements()[index]) {
                header = Some(index);
                break;
            }
            let Some(part) = part else {
                continue;
            };
            self.is_cut |= frame.leaves_rows_out(index);
            let text = frame.element_text(index);
            if text.is_empty() {
                continue;
            }
            match previous {
                None if self.blocks.last().is_none_or(|block| block.part != part) => {
                    self.blocks.push(TextBlock { part, end: 0 });
                }
                Some(previous) if frame.shares_paragraph_flow(previous, index) => {}
                // A query cannot have a line break, so a match does not go over it
                _ => self.text.push('\n'),
            }
            previous = Some(index);
            self.text.push_str(text);
        }
        if previous.is_some()
            && let Some(block) = self.blocks.last_mut()
        {
            block.end = self.text.len();
        }
        header
    }
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct UnseenRow {
    pub list: u64,
    pub id: u64,
    /// The estimated place of the row below the top of its list, in logical pixels.
    pub top: u32,
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct RowsRead {
    pub last_id: u64,
    pub below_height: u32,
}

/// An app picks its rows around `anchor_id`, or around `scroll_y` when it does not read the anchor.
pub fn build_row_request(
    real: &WatchEntry,
    anchor_id: u64,
    scroll_y: u32,
    height: u32,
    scale_permille: u16,
) -> WatchEntry {
    let height = height.min(to_logical_size(u16::MAX.into(), scale_permille) as u32);
    WatchEntry {
        anchor_id,
        anchor_offset: 0,
        scroll_y: i32::try_from(scroll_y).unwrap_or(i32::MAX),
        height,
        dev_inner_height: to_device_px(height, scale_permille) as u16,
        ..*real
    }
}

/// `around` is the number of the row or the section it lies in, `None` for a section on the page itself.
#[derive(Copy, Clone)]
pub(super) enum UnseenPart {
    Row(UnseenRow),
    Section { header: u64, around: Option<u32> },
}

impl UnseenPart {
    pub fn name(&self) -> PartName {
        match *self {
            Self::Row(UnseenRow { list, id, .. }) => PartName::Row { list, id },
            Self::Section { header, .. } => PartName::Section { header },
        }
    }
}

#[derive(Copy, Clone)]
pub(super) enum PartName {
    Row { list: u64, id: u64 },
    Section { header: u64 },
}

/// A run of `UnseenText::text` that ends at `end`. A part has one block before a section inside it and one after it.
#[derive(Copy, Clone, PartialEq, Eq)]
struct TextBlock {
    part: u32,
    end: usize,
}

/// The elements up to `end` that are left around a section, whose texts go to `part`.
struct TextSpan {
    end: usize,
    part: Option<u32>,
}

impl CapturedFrame {
    /// Whether `index` is a long list that wrote a part of its rows.
    pub(super) fn leaves_rows_out(&self, index: usize) -> bool {
        (self.elements()[index].layout_flags & LAYOUT_HOST_VIRTUAL) != 0
            && self.find_virtual_list(index).is_some_and(|at| {
                let list = &self.virtual_lists[at];
                list.above_h > 0 || list.below_h > 0
            })
    }

    /// The elements of each row of the list at `list`, a row being the outermost element with an id inside it, and whether
    /// the list has a text outside its rows.
    pub(super) fn collect_rows(&self, list: usize) -> (Vec<Range<usize>>, bool) {
        let elements = self.elements();
        let end = find_subtree_end(elements, list);
        let mut rows = Vec::new();
        let mut has_loose_text = false;
        let mut index = list + 1;
        while index < end {
            if matches!(elements[index].id, 0 | DISABLED_ID) {
                has_loose_text |= !self.element_text(index).is_empty();
                index += 1;
                continue;
            }
            let row = self.find_row_elements(index);
            index = row.end;
            rows.push(row);
        }
        (rows, has_loose_text)
    }

    /// The elements of the row that starts at `start`, with the section after it when the row is a header.
    pub(super) fn find_row_elements(&self, start: usize) -> Range<usize> {
        start..self.find_section(start).end
    }

    /// The elements of the section right after `header`, or an empty range.
    pub(super) fn find_section(&self, header: usize) -> Range<usize> {
        let elements = self.elements();
        let start = find_subtree_end(elements, header);
        if start < elements.len() && self.is_section_of(header, start) {
            start..find_subtree_end(elements, start)
        } else {
            start..start
        }
    }

    // The element whose height the row shares with the others in it. A header and its section have one more element around
    // them, as `Ui::disclosure` writes them
    fn find_lane(&self, row: usize) -> u32 {
        let elements = self.elements();
        let parent = elements[row].parent_index;
        let around = &elements[parent as usize];
        let is_header = elements[row].a11y_flags & A11Y_EXPANDABLE != 0;
        if is_header && around.id == 0 && parent as usize + 1 == row {
            around.parent_index
        } else {
            parent
        }
    }

    // The section of a closed header has the id of the header, which only a test render writes. The one of an open header
    // has no id, and the next row of a list has one
    fn is_section_of(&self, header: usize, index: usize) -> bool {
        let [header, section] = [header, index].map(|at| &self.elements()[at]);
        let id = if is_open_header(header) { 0 } else { header.id };
        let [is_header, is_next_header] = [header, section].map(|element| element.a11y_flags & A11Y_EXPANDABLE != 0);
        is_header && !is_next_header && section.parent_index == header.parent_index && section.id == id
    }
}

pub(super) fn is_open_header(element: &UiElement) -> bool {
    element.a11y_flags & A11Y_EXPANDED != 0
}

pub(super) fn is_closed_header(element: &UiElement) -> bool {
    element.a11y_flags & A11Y_EXPANDABLE != 0 && !is_open_header(element) && is_focusable(element)
}
