//! The texts that a frame on screen leaves out, rows of long lists and closed sections, read from frames of the app that
//! do not reach the screen.

use std::collections::hash_map::Entry;
use std::collections::{HashMap, HashSet};
use std::iter;
use std::ops::Range;

use super::anchor::find_subtree_end;
use super::{CapturedFrame, VirtualList, is_focusable};
use crate::scale::{to_device_px, to_logical_size};
use nak_abi::element::{A11Y_EXPANDABLE, A11Y_EXPANDED, DISABLED_ID, UiElement};
use nak_abi::frame::WatchEntry;

const MAX_TEXT_BYTES: usize = 16 * 1024 * 1024;
const MAX_ROWS: usize = 500_000;
pub(super) const MAX_READ_HEADERS: usize = 1000;
// A header can lie in a row with other buttons, and the section after that row
const MAX_HEADER_CLIMB: usize = 4;
// Pass 0 refuses a watched list without an id
pub(super) const NO_LIST: u64 = 0;

/// The rows, then the sections, are the blocks of `text`, numbered from 0.
#[rustfmt::skip]
#[derive(Default)]
pub struct UnseenText {
    rows      : Vec<UnseenRow>,
    sections  : Vec<UnseenSection>,
    text      : String,
    text_ends : Vec<usize>,
    /// The number of the row of a list, or of the section of a header under `NO_LIST`.
    numbers   : HashMap<(u64, u64), u32>,
    /// The headers whose press did not bring text in this reading or an earlier one, such as a menu trigger.
    pub quiet_headers : HashSet<u64>,
    pub is_cut        : bool,
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct UnseenRow {
    pub list: u64,
    pub id: u64,
    /// The estimated place of the row below the top of its list, in logical pixels.
    pub top: u32,
}

/// The `siblings` of the elements after the element `climb` levels above `header`. `parent` is the section around it in
/// `UnseenText::sections`.
pub(super) struct UnseenSection {
    pub header: u64,
    pub parent: Option<u32>,
    climb: usize,
    siblings: Range<usize>,
}

/// The first id of an element and of the elements inside it, or else their first text.
#[derive(Copy, Clone, PartialEq, Eq)]
struct SiblingName<'a> {
    id: u64,
    text: &'a str,
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct RowsRead {
    pub last_id: u64,
    pub below_height: u32,
}

impl UnseenText {
    pub fn new(mut quiet_headers: HashSet<u64>) -> Self {
        if quiet_headers.len() > MAX_READ_HEADERS {
            quiet_headers.clear();
        }
        Self {
            quiet_headers,
            ..Self::default()
        }
    }

    pub(super) fn rows(&self) -> &[UnseenRow] {
        &self.rows
    }

    pub(super) fn sections(&self) -> &[UnseenSection] {
        &self.sections
    }

    /// The place of the block `number` in `sections`, `None` for a row.
    pub(super) fn find_section_index(&self, number: usize) -> Option<usize> {
        number.checked_sub(self.rows.len())
    }

    /// Whether a press of `header` was read, by this reading or, for a quiet one, by an earlier one.
    pub fn has_header(&self, header: u64) -> bool {
        self.quiet_headers.contains(&header) || self.numbers.contains_key(&(NO_LIST, header))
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
                self.is_cut |= !self.push_text(frame, row.clone()).is_empty();
                self.rows.push(UnseenRow {
                    list,
                    id,
                    top: record.above_h + (rows_height * at as u64 / siblings.len() as u64) as u32,
                });
            }
        }
        (record.below_h == 0 || self.rows.len() > old_count).then_some(RowsRead {
            last_id,
            below_height: record.below_h,
        })
    }

    /// Reads the section that a press of `header` added to `frame`, after every row, and returns the closed headers in
    /// it, each with the place of this section. `before` is the frame that the press was made on.
    pub fn read_section(
        &mut self,
        before: &CapturedFrame,
        frame: &CapturedFrame,
        header: u64,
        parent: Option<u32>,
    ) -> Vec<(u64, Option<u32>)> {
        let find_header = |frame: &CapturedFrame, is_header: fn(&UiElement) -> bool| {
            (frame.elements().iter()).position(|element| element.id == header && is_header(element))
        };
        let Some(closed) = find_header(before, is_closed_header) else {
            self.is_cut = true;
            return Vec::new();
        };
        let open = find_header(frame, is_open_header);
        let find_siblings = |climb| {
            let new = frame.name_siblings_after(open?, climb)?;
            Some((
                climb,
                find_new_siblings(&before.name_siblings_after(closed, climb)?, &new),
            ))
        };
        let (climb, siblings) = (0..MAX_HEADER_CLIMB)
            .map_while(find_siblings)
            .find(|(_, siblings)| !siblings.is_empty())
            .unwrap_or_default();
        let section = UnseenSection {
            header,
            parent,
            climb,
            siblings,
        };
        let elements = open.map_or(0..0, |open| frame.find_section(open, &section));
        let text_start = self.text.len();
        let mut inside = self.push_text(frame, elements.clone());
        if self.text.len() == text_start {
            self.text_ends.pop();
            self.quiet_headers.insert(header);
            return Vec::new();
        }
        self.is_cut |= inside.len() > MAX_READ_HEADERS
            || (frame.virtual_lists.iter())
                .any(|list| elements.contains(&(list.index as usize)) && list.leaves_rows_out());
        self.numbers
            .insert((NO_LIST, header), (self.text_ends.len() - 1) as u32);
        self.sections.push(section);
        inside.truncate(MAX_READ_HEADERS);
        let place = Some(self.sections.len() as u32 - 1);
        inside.into_iter().map(|id| (id, place)).collect()
    }

    pub(super) fn has_same_texts(&self, other: &Self) -> bool {
        self.text_ends == other.text_ends && self.text == other.text
    }

    pub(super) fn find_number(&self, list: u64, id: u64) -> Option<u32> {
        self.numbers.get(&(list, id)).copied()
    }

    pub(super) fn count_blocks(&self) -> usize {
        self.text_ends.len()
    }

    pub(super) fn block_text(&self, number: usize) -> &str {
        let start = number.checked_sub(1).map_or(0, |before| self.text_ends[before]);
        &self.text[start..self.text_ends[number]]
    }

    fn push_text(&mut self, frame: &CapturedFrame, block: Range<usize>) -> Vec<u64> {
        let mut headers = Vec::new();
        let mut previous = None;
        for index in frame.searched_elements(block, |_| true) {
            let element = &frame.elements()[index];
            if is_closed_header(element) {
                headers.push(element.id);
            }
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
        self.text_ends.push(self.text.len());
        headers
    }
}

impl VirtualList {
    pub(super) fn leaves_rows_out(&self) -> bool {
        self.above_h > 0 || self.below_h > 0
    }
}

impl CapturedFrame {
    /// The elements of a section, or of what is left of it when the app wrote its header or the section elsewhere now.
    pub(super) fn find_section(&self, header: usize, section: &UnseenSection) -> Range<usize> {
        let elements = self.elements();
        let Some(first) = self.find_ancestor(header, section.climb) else {
            return 0..0;
        };
        let mut siblings = (self.siblings_after(first).skip(section.siblings.start)).take(section.siblings.len());
        siblings.next().map_or(0..0, |start| {
            start..find_subtree_end(elements, siblings.last().unwrap_or(start))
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
            let row_end = find_subtree_end(elements, index);
            rows.push(index..row_end);
            index = row_end;
        }
        (rows, has_loose_text)
    }

    fn name_siblings_after(&self, index: usize, climb: usize) -> Option<Vec<SiblingName<'_>>> {
        let elements = self.elements();
        let find_name = |sibling| {
            let inside = sibling..find_subtree_end(elements, sibling);
            let mut ids = inside.clone().map(|at| elements[at].id);
            let mut texts = inside.map(|at| self.element_text(at));
            match ids.find(|&id| !matches!(id, 0 | DISABLED_ID)) {
                Some(id) => SiblingName { id, text: "" },
                None => SiblingName {
                    id: 0,
                    text: texts.find(|text| !text.is_empty()).unwrap_or(""),
                },
            }
        };
        let first = self.find_ancestor(index, climb)?;
        Some(self.siblings_after(first).map(find_name).collect())
    }

    // `None` for the root, which does not have siblings
    fn find_ancestor(&self, index: usize, climb: usize) -> Option<usize> {
        let elements = self.elements();
        iter::successors(Some(index), |&at| Some(elements[at].parent_index as usize))
            .take_while(|&at| at != 0)
            .nth(climb)
    }

    fn siblings_after(&self, index: usize) -> impl Iterator<Item = usize> {
        let elements = self.elements();
        let end = find_subtree_end(elements, elements[index].parent_index as usize);
        let next = move |at: usize| Some(find_subtree_end(elements, at)).filter(|&at| at < end);
        iter::successors(next(index), move |&at| next(at))
    }
}

pub(super) fn is_open_header(element: &UiElement) -> bool {
    element.a11y_flags & A11Y_EXPANDED != 0
}

pub(super) fn is_closed_header(element: &UiElement) -> bool {
    element.a11y_flags & A11Y_EXPANDABLE != 0 && !is_open_header(element) && is_focusable(element)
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

// The names between the start both frames share and the first id both have, when the press added some there. That id
// ends a section whose opening closes the section of another header
fn find_new_siblings(before: &[SiblingName], now: &[SiblingName]) -> Range<usize> {
    let start = iter::zip(before, now).take_while(|(a, b)| a == b).count();
    let [before, now] = [&before[start..], &now[start..]];
    let next = before.iter().position(|name| name.id != 0);
    let [old_end, end] = next
        .and_then(|at| Some([at, now.iter().position(|name| *name == before[at])?]))
        .unwrap_or([before.len(), now.len()]);
    if end <= old_end {
        return 0..0;
    }
    let ends = iter::zip(before[..old_end].iter().rev(), now[..end].iter().rev());
    start..start + end - ends.take_while(|(a, b)| a == b).count()
}
