//! The texts of the rows of a long list, the rows outside the frame on screen included, read from frames of the app that
//! do not reach the screen.

use std::collections::HashMap;
use std::collections::hash_map::Entry;
use std::ops::Range;

use super::CapturedFrame;
use super::anchor::find_subtree_end;
use crate::scale::{to_device_px, to_logical_size};
use nak_abi::element::DISABLED_ID;
use nak_abi::frame::WatchEntry;

const MAX_TEXT_BYTES: usize = 16 * 1024 * 1024;
const MAX_ROWS: usize = 500_000;

#[derive(Default)]
pub struct UnseenText {
    rows: Vec<UnseenRow>,
    text: String,
    numbers: HashMap<(u64, u64), u32>,
    pub is_cut: bool,
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct UnseenRow {
    pub list: u64,
    pub id: u64,
    /// The estimated place of the row below the top of its list, in logical pixels.
    pub top: u32,
    text_end: usize,
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct RowsRead {
    pub last_id: u64,
    pub below_height: u32,
}

impl UnseenText {
    pub fn rows(&self) -> &[UnseenRow] {
        &self.rows
    }

    pub fn is_full(&self) -> bool {
        self.text.len() > MAX_TEXT_BYTES || self.rows.len() > MAX_ROWS
    }

    /// `None` when `frame` lacks a row that was read before, or lacks a new row while the list goes on.
    pub fn read_rows(&mut self, frame: &CapturedFrame, list: u64, content_height: u32) -> Option<RowsRead> {
        let elements = frame.elements();
        let record = (frame.virtual_lists.iter()).find(|record| elements[record.index as usize].id == list)?;
        let (rows, has_loose_text) = frame.collect_rows(record.index as usize);
        let last_id = elements[rows.last()?.start].id;
        let is_first = self.rows.last().is_none_or(|row| row.list != list);
        let is_known = |row: &Range<usize>| self.numbers.contains_key(&(list, elements[row.start].id));
        if !is_first && !rows.iter().any(is_known) {
            return None;
        }
        // An app can write its last rows whatever the call asks for, as a chat that stays at its end does
        self.is_cut |= has_loose_text || (is_first && record.above_h > 0);
        let old_count = self.rows.len();
        let rows_height = u64::from(content_height.saturating_sub(record.above_h + record.below_h));
        let has_same_parent =
            |a: &Range<usize>, b: &Range<usize>| elements[a.start].parent_index == elements[b.start].parent_index;
        for siblings in rows.chunk_by(has_same_parent) {
            for (at, row) in siblings.iter().enumerate() {
                let id = elements[row.start].id;
                let number = match self.numbers.entry((list, id)) {
                    Entry::Vacant(number) => number,
                    Entry::Occupied(number) => {
                        self.is_cut |= *number.get() as usize >= old_count;
                        continue;
                    }
                };
                number.insert(self.rows.len() as u32);
                self.push_text(frame, row.clone());
                self.rows.push(UnseenRow {
                    list,
                    id,
                    top: record.above_h + (rows_height * at as u64 / siblings.len() as u64) as u32,
                    text_end: self.text.len(),
                });
            }
        }
        (record.below_h == 0 || self.rows.len() > old_count).then_some(RowsRead {
            last_id,
            below_height: record.below_h,
        })
    }

    pub(super) fn has_same_texts(&self, other: &Self) -> bool {
        let has_same_ends = (self.rows.iter().map(|row| row.text_end)).eq(other.rows.iter().map(|row| row.text_end));
        has_same_ends && self.text == other.text
    }

    pub(super) fn find_number(&self, list: u64, row: u64) -> Option<u32> {
        self.numbers.get(&(list, row)).copied()
    }

    pub(super) fn row_text(&self, number: usize) -> &str {
        let start = number.checked_sub(1).map_or(0, |before| self.rows[before].text_end);
        &self.text[start..self.rows[number].text_end]
    }

    fn push_text(&mut self, frame: &CapturedFrame, row: Range<usize>) {
        let mut previous = None;
        for index in frame.searched_elements(row, |_| true) {
            let text = frame.element_text(index);
            if text.is_empty() {
                continue;
            }
            if previous.is_some_and(|previous| !frame.shares_paragraph_flow(previous, index)) {
                // A query cannot have a line break, so a match does not go over it
                self.text.push('\n');
            }
            previous = Some(index);
            self.text.push_str(text);
        }
    }
}

impl CapturedFrame {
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
            let row_end = find_subtree_end(elements, index);
            rows.push(index..row_end);
            index = row_end;
        }
        (rows, has_loose_text)
    }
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
