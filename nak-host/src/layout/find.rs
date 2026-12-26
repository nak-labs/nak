//! Find in page, the matches of a query in the texts of a frame, the active one, its box and the paint of them all.

use std::collections::HashMap;
use std::iter;
use std::mem;
use std::ops::Range;

use super::anchor::{find_subtree_end, skip_visible_subtree};
use super::unseen_text::{PartName, UnseenPart, UnseenRow, UnseenText, is_closed_header, is_open_header};
use super::{
    CapturedFrame, ClipRect, FontMetrics, HOST_HIDDEN, LayoutSolver, NodeRect, SizeMetrics, TextPos, clamp_to_i32,
    is_focusable, is_hover_layer, is_text_input, is_top_layer, write_flat_primitive,
};
use crate::gpu_primitive::{GpuPrimitive, PRIM_KIND_BOX};
use crate::scale::to_device_size;
use crate::scroll::{SCROLL_BITS, VERTICAL};
use crate::text_match::Matcher;
use nak_abi::element::{
    A11Y_PASSWORD, BORDER_BOTTOM, BORDER_LEFT, BORDER_RIGHT, BORDER_TOP, DISABLED_ID, PLACEMENT_MASK,
};
use nak_ui::with_alpha;

use marks::MarkedBar;

mod marks;

pub const MAX_MATCHES: usize = 100_000;
// At least 3:1 against white and against the dark pages, since the Host does not know the background of an app
pub const MATCH_COLOR: u32 = 0xD07A_00FF;
const MAX_READ_LISTS: usize = 64;
const MATCH_FILL_ALPHA: u8 = 0x55;
const ACTIVE_FRAME_PX: u32 = 2;
const AROUND_BYTES: usize = 32;
const MAX_NEAR_ELEMENTS: usize = 64;
const EVERYWHERE: ClipRect = ClipRect {
    min_x: i32::MIN,
    min_y: i32::MIN,
    max_x: i32::MAX,
    max_y: i32::MAX,
};

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct TextMatch {
    pub start: TextPos,
    pub end: TextPos,
}

impl TextMatch {
    fn to_bytes(self, index: usize, text_len: usize) -> Range<usize> {
        let find_byte = |pos: TextPos, outside| {
            if pos.element_index == index {
                pos.byte_offset
            } else {
                outside
            }
        };
        find_byte(self.start, 0)..find_byte(self.end, text_len)
    }
}

#[rustfmt::skip]
#[derive(Default)]
pub struct PageFind {
    pub query        : String,
    pub matches_case : bool,
    matcher          : Option<Matcher>,
    matches          : Vec<TextMatch>,
    /// The element index of a match in `unseen_matches` is the number of its part.
    unseen           : UnseenText,
    unseen_matches   : Vec<TextMatch>,
    is_cut           : bool,
    /// The lists in the search that left rows out of the frame.
    cut_lists        : Vec<u64>,
    /// The headers of closed sections in the search, by their ids.
    closed_headers   : HashMap<u64, ClosedHeader>,
    read_serial      : u64,
    order            : Vec<OrderedMatch>,
    /// The elements the last search left out, since a narrow View or a closed layer hid them.
    hidden           : Vec<u32>,
    active           : usize,
    active_place     : Option<PlaceInPart>,
    /// Where the person was reading, which the first match of a new query comes after. `None` until the next solve
    /// finds it.
    start            : Option<TextPos>,
    is_stale         : bool,
    pending_steps    : isize,
    /// Whether the page did not scroll to the active match yet, so the first step goes to it when it is out of sight.
    awaits_reveal    : bool,
    shown_rect       : Option<ClipRect>,
    /// The scrollbars with marks, in the order of their containers.
    bars             : Vec<MarkedBar>,
    /// The scale of the scrollbars when the marks were placed, 0 after a new search.
    marks_scale      : u16,
    /// The id and text around the active match, which find it again in a new frame when it lies outside every part.
    near_id          : u64,
    around           : [String; 2],
}

impl PageFind {
    pub fn count(&self) -> usize {
        self.order.len()
    }

    pub fn is_cut(&self) -> bool {
        self.is_cut
    }

    pub fn active_rank(&self) -> usize {
        (self.active + 1).min(self.count())
    }

    pub fn cut_lists(&self) -> &[u64] {
        &self.cut_lists
    }

    pub fn has_closed_headers(&self) -> bool {
        !self.closed_headers.is_empty()
    }

    pub fn read_serial(&self) -> u64 {
        self.read_serial
    }

    pub fn shown_rect(&self) -> Option<ClipRect> {
        self.shown_rect
    }

    pub fn awaits_solve(&self) -> bool {
        self.is_stale || self.pending_steps != 0
    }

    pub(super) fn mark_stale(&mut self) {
        self.is_stale = true;
    }

    pub(super) fn clear_shown(&mut self) {
        self.shown_rect = None;
    }

    pub(super) fn clear_matches(&mut self) {
        self.clear_order();
        self.is_stale = false;
        self.pending_steps = 0;
        self.awaits_reveal = true;
    }

    fn clear_order(&mut self) {
        self.matches.clear();
        self.order.clear();
        self.active_place = None;
        self.shown_rect = None;
    }

    fn active_frame_index(&self) -> Option<usize> {
        match self.order.get(self.active)?.found {
            FoundIn::Frame(at) => Some(at as usize),
            FoundIn::Part(_) => None,
        }
    }

    fn search_unseen(&mut self) {
        self.unseen_matches.clear();
        let Some(matcher) = &mut self.matcher else {
            return;
        };
        for (part, text) in self.unseen.texts() {
            matcher.restart();
            matcher.push_text(part as usize, text, &mut self.unseen_matches);
            if self.unseen_matches.len() == MAX_MATCHES {
                return;
            }
        }
    }

    fn find_place_in_part(&self, rank: usize) -> Option<PlaceInPart> {
        let number = self.order.get(rank)?.part_number()?;
        let name = self.unseen.part(number)?.name();
        let nth = (self.order[..rank].iter())
            .filter(|before| before.part_number() == Some(number))
            .count();
        Some(PlaceInPart { name, nth })
    }

    /// What the app has to write first for a text of the part `number`, looked for from the part outward.
    fn find_awaited_around(&self, number: u32) -> Option<Awaited> {
        let mut awaited = Awaited {
            row: None,
            header: None,
            part: number,
            distance: 0,
        };
        let mut around = Some(number);
        while let Some(part) = around.and_then(|number| self.unseen.part(number)) {
            match *part {
                UnseenPart::Row(row) => {
                    awaited.row = Some(row);
                    break;
                }
                UnseenPart::Section { header, around: next } => {
                    if awaited.header.is_none() && self.closed_headers.contains_key(&header) {
                        awaited.header = Some(header);
                    }
                    awaited.distance += u32::from(awaited.header.is_none());
                    around = next;
                }
            }
        }
        (awaited.row.is_some() || awaited.header.is_some()).then_some(awaited)
    }

    fn is_in_section(&self, entry: &OrderedMatch) -> bool {
        matches!(entry.found, FoundIn::Part(number)
            if matches!(self.unseen.part(number), Some(UnseenPart::Section { .. })))
    }
}

/// What the app has to write before the active match is in the frame, the press of `header` or else `row`. With both, the
/// header lies in the row.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct Awaited {
    pub row: Option<UnseenRow>,
    pub header: Option<u64>,
    part: u32,
    distance: u32,
}

impl Awaited {
    pub fn asks_for_same(&self, last: &Self) -> bool {
        (self.row, self.header) == (last.row, last.header)
    }

    /// Whether it lies further from the same match than `last`. A step that went back there would go on in every frame, in
    /// an app that closes a section when the one inside it opens.
    pub fn is_outside(&self, last: &Self) -> bool {
        self.part == last.part && self.distance > last.distance
    }
}

/// `place` is the one of the end of the header, since the texts of its section come after its own.
#[derive(Copy, Clone)]
struct ClosedHeader {
    element: u32,
    place: MatchPlace,
}

/// `element` is the element of a match, or the list around its row. `row` is `None` outside every row, the number of the
/// row in `unseen`, or `Some(u32::MAX)` for a shown row that the reading missed. `inside` is the element of a match in a
/// shown row, and 0 everywhere else.
#[derive(Copy, Clone, PartialEq, Eq, PartialOrd, Ord)]
struct MatchPlace {
    element: u32,
    row: Option<u32>,
    inside: u32,
}

#[derive(Copy, Clone)]
struct OrderedMatch {
    place: MatchPlace,
    found: FoundIn,
}

impl OrderedMatch {
    /// The number of its row or section, `None` for a text of the page itself.
    fn part_number(&self) -> Option<u32> {
        match self.found {
            FoundIn::Frame(_) => self.place.row,
            FoundIn::Part(number) => Some(number),
        }
    }
}

/// The index of a match in `PageFind::matches`, or the number of its part in `PageFind::unseen`.
#[derive(Copy, Clone, PartialEq, Eq)]
enum FoundIn {
    Frame(u32),
    Part(u32),
}

/// The match `nth` of the row or the section `name`.
#[derive(Copy, Clone)]
struct PlaceInPart {
    name: PartName,
    nth: usize,
}

struct ShownRow {
    elements: Range<usize>,
    list: usize,
    number: u32,
}

/// The elements that left texts out of the frame, those of `PageFind::cut_lists` and of `PageFind::closed_headers`.
#[derive(Default)]
struct CutElements {
    lists: Vec<usize>,
    headers: Vec<Range<usize>>,
}

impl LayoutSolver {
    pub fn page_find(&self) -> Option<&PageFind> {
        self.page_find.as_deref()
    }

    /// Starts a search that takes its first match from `start`, or else from the first text on screen. It does not
    /// scroll the page.
    pub fn open_find(&mut self, query: String, matches_case: bool, start: Option<TextPos>) {
        self.page_find = Some(Box::new(PageFind {
            matcher: Matcher::new(&query, matches_case),
            query,
            matches_case,
            start,
            is_stale: true,
            awaits_reveal: true,
            ..PageFind::default()
        }));
    }

    pub fn restart_find(&mut self) {
        if let Some(find) = self.page_find.take() {
            self.open_find(find.query, find.matches_case, None);
        }
    }

    pub fn set_find_query(&mut self, query: &str, matches_case: bool) {
        if let Some(find) = &mut self.page_find {
            find.query.replace_range(.., query);
            find.matches_case = matches_case;
            find.matcher = Matcher::new(query, matches_case);
            find.clear_order();
            find.search_unseen();
            find.is_stale = true;
            find.awaits_reveal = false;
        }
    }

    pub fn step_find(&mut self, steps: isize) {
        if let Some(find) = &mut self.page_find {
            find.pending_steps += steps;
        }
    }

    pub fn close_find(&mut self) {
        self.page_find = None;
    }

    pub fn keep_unseen_text(&mut self, unseen: UnseenText, read_serial: u64) {
        if let Some(find) = &mut self.page_find {
            let has_new_texts = !unseen.has_same_texts(&find.unseen);
            find.unseen = unseen;
            find.read_serial = read_serial;
            find.is_stale = true;
            if has_new_texts {
                find.search_unseen();
            }
        }
    }

    /// The active match in the frame of the last solve, or `None` when the last solve did not search or when the active
    /// match lies outside the frame.
    pub fn active_match(&self) -> Option<TextMatch> {
        let find = self.page_find.as_ref().filter(|find| !find.awaits_solve())?;
        (find.active_frame_index())
            .map(|at| find.matches[at])
            .filter(|_| self.solved_node_count != 0)
    }

    pub fn find_awaited(&self) -> Option<Awaited> {
        let find = (self.page_find.as_ref()).filter(|find| !find.awaits_solve() && !find.awaits_reveal)?;
        match find.order.get(find.active)?.found {
            FoundIn::Frame(_) => None,
            FoundIn::Part(number) => find.find_awaited_around(number),
        }
    }

    pub fn find_focusable_around(&self, index: usize) -> u64 {
        self.climb_layer(index)
            .map(|at| &self.frame.elements()[at])
            .find(|element| is_focusable(element))
            .map_or(0, |element| element.id)
    }

    #[cold]
    #[inline(never)]
    pub(super) fn search_page(&mut self, metrics: &mut impl FontMetrics) {
        let Some(mut find) = self.page_find.take() else {
            return;
        };
        let steps = mem::take(&mut find.pending_steps);
        let hidden = self.collect_hidden_elements();
        if find.is_stale || find.hidden != hidden {
            find.is_stale = false;
            find.marks_scale = 0;
            find.hidden = hidden;
            let start = find.start.unwrap_or_else(|| self.find_reading_start(metrics));
            let old = find.active_frame_index().map(|at| (at, find.matches[at]));
            let cut = self.collect_matches(&mut find);
            let shown = self.order_matches(&mut find, &cut);
            let kept = match (find.active_place, old) {
                (Some(place), _) => self.find_part_match(&find, place, old.is_some()),
                (None, Some((near, _))) => self.find_active_again(&find, near),
                (None, None) => None,
            };
            let from = old.map_or(start, |(_, old)| old.start);
            find.active = kept.unwrap_or_else(|| find_next_rank(&find, &shown, from));
            let is_in_section = (find.order.get(find.active)).is_some_and(|entry| find.is_in_section(entry));
            // Only a step opens a section. A row or section that came without its match does not bring the next one,
            // which could go on in every frame
            find.awaits_reveal |=
                find.order.is_empty() || (kept.is_none() && (find.active_place.is_some() || is_in_section));
            let kept = kept
                .and_then(|_| find.active_frame_index())
                .map(|at| find.matches[at].start);
            find.start = Some(match (old, kept) {
                (Some((_, old)), Some(kept)) => TextPos {
                    element_index: (start.element_index + kept.element_index).saturating_sub(old.start.element_index),
                    ..start
                },
                (None, Some(kept)) => kept,
                (_, None) => start,
            });
        } else if steps == 0 {
            self.page_find = Some(find);
            return;
        }
        if steps != 0 && find.count() > 0 {
            let is_first_reveal = mem::take(&mut find.awaits_reveal) && steps > 0 && find.shown_rect.is_none();
            let steps = steps - isize::from(is_first_reveal);
            find.active = (find.active as isize + steps).rem_euclid(find.count() as isize) as usize;
            find.start = (find.active_frame_index().map(|at| find.matches[at].start)).or(find.start);
        }
        find.active_place = find.find_place_in_part(find.active);
        if let Some(at) = find.active_frame_index() {
            let start = find.matches[at].start;
            find.near_id = self.find_near_id(start.element_index);
            find.around = self.read_around(start).map(str::to_owned);
        }
        self.page_find = Some(find);
    }

    // The element of the active match and the box of the first line that shows a part of it, or the box of the whole
    // element when that line lies outside it, as in a text field that scrolls its lines
    pub(super) fn find_match_box(&self, metrics: &mut impl FontMetrics) -> Option<(usize, NodeRect)> {
        let active = self.active_match()?;
        let index = active.start.element_index;
        let bytes = active.to_bytes(index, self.element_text(index).len());
        let mut line_box = None;
        self.for_each_element_line(index, EVERYWHERE, metrics, |size, line| {
            if line_box.is_none() {
                line_box = (line.measure_span(&bytes, |byte| line.measure_to(size, byte)))
                    .map(|(x, w)| [x, line.top_y, w, line.line_h]);
            }
        });
        let own = self.node_rect(index);
        let scrolls = (self.frame.elements()[index].layout_flags & SCROLL_BITS) != 0;
        let shown = line_box
            .map(|line| line.map(clamp_to_i32))
            .map(|[x, y, w, h]| NodeRect { x, y, w, h })
            .filter(|line| scrolls || (line.y < own.y + own.h && line.x < own.x + own.w));
        Some((index, shown.unwrap_or(own)))
    }

    // @PERF Stays cold and out of line, so a text of a View without an open bar pays one test
    #[cold]
    #[inline(never)]
    pub(super) fn emit_matches(
        &mut self,
        index: usize,
        clip: ClipRect,
        metrics: &mut impl FontMetrics,
        out_primitives: &mut [GpuPrimitive],
        written: &mut usize,
        dropped: &mut usize,
        remaining_pixels: &mut u64,
    ) {
        let Some(mut find) = self.page_find.take() else {
            return;
        };
        let first = (find.matches).partition_point(|found| found.end.element_index < index);
        let count = find.matches[first..].partition_point(|found| found.start.element_index <= index);
        let active = find.active_frame_index().unwrap_or(usize::MAX).wrapping_sub(first);
        let matches = &find.matches[first..first + count];
        let text_len = self.element_text(index).len();
        let fill = with_alpha(MATCH_COLOR, MATCH_FILL_ALPHA);
        let frame_w = to_device_size(ACTIVE_FRAME_PX, self.scale_permille()).min(u8::MAX.into()) as u8;
        let kind = GpuPrimitive::pack_kind_and_offset(PRIM_KIND_BOX, 0);
        let mut shown_rect = find.shown_rect;
        if count > 0 {
            self.for_each_element_line(index, clip, metrics, |size, line| {
                let line_end = line.byte_offset + line.text.len();
                let from = matches.partition_point(|found| found.to_bytes(index, text_len).end <= line.byte_offset);
                // @SECURITY One pen goes over the line once, so a 1 MB line with a match at every letter stays linear
                let mut pen_26_6 = i64::from(line.phase);
                let mut pen_byte = line.byte_offset;
                let mut measure_x = |byte: usize| {
                    let passed = &line.text[pen_byte - line.byte_offset..byte - line.byte_offset];
                    pen_26_6 += (passed.chars())
                        .map(|ch| i64::from(size.measure_advance_26_6(ch)))
                        .sum::<i64>();
                    pen_byte = byte;
                    pen_26_6 >> 6
                };
                for (at, found) in matches.iter().enumerate().skip(from) {
                    let bytes = found.to_bytes(index, text_len);
                    let Some((left, width)) = line.measure_span(&bytes, &mut measure_x) else {
                        break;
                    };
                    if left >= i64::from(clip.max_x) {
                        break;
                    }
                    if *remaining_pixels == 0 {
                        *dropped += 1;
                        break;
                    }
                    let rect = ClipRect::from_rect_i64(left, line.top_y, width, line.line_h);
                    let drawn = write_flat_primitive(out_primitives, written, dropped, clip, rect, fill, kind);
                    *remaining_pixels = remaining_pixels.saturating_sub(drawn);
                    // The matches past the cut of the line share the box of the first one, which ends with the ellipsis
                    let is_shared = line.ellipsis.is_some() && bytes.end > line_end;
                    let is_active = at == active
                        || (is_shared && at < active)
                            && (matches.get(active))
                                .is_some_and(|found| found.to_bytes(index, text_len).start < line.end_byte());
                    if is_active && drawn > 0 {
                        let starts_here = found.start.element_index == index && bytes.start >= line.byte_offset;
                        let ends_here = found.end.element_index == index && bytes.end <= line.end_byte();
                        let sides = BORDER_TOP
                            | BORDER_BOTTOM
                            | if starts_here { BORDER_LEFT } else { 0 }
                            | if ends_here { BORDER_RIGHT } else { 0 };
                        let frame = &mut out_primitives[*written - 1];
                        frame.border_color = MATCH_COLOR;
                        frame.border_width_and_sides = GpuPrimitive::pack_border_width_and_sides(frame_w, sides);
                        let shown = clip.intersect(rect);
                        shown_rect = Some(shown_rect.map_or(shown, |before: ClipRect| before.union(shown)));
                    }
                    if is_shared {
                        break;
                    }
                }
            });
        }
        find.shown_rect = shown_rect;
        self.page_find = Some(find);
    }

    fn collect_hidden_elements(&self) -> Vec<u32> {
        let layers = (self.frame.top_layers.iter())
            .filter(|layer| !layer.is_hover && self.is_layer_hidden(layer.index as usize))
            .map(|layer| layer.index);
        (self.compact.hidden.iter().copied()).chain(layers).collect()
    }

    // The rows of a list and the sections of a header inside a closed layer or a hidden part stay out of the count
    fn collect_matches(&self, find: &mut PageFind) -> CutElements {
        find.matches.clear();
        find.cut_lists.clear();
        find.closed_headers.clear();
        find.is_cut = false;
        let mut cut = CutElements::default();
        let Some(matcher) = &mut find.matcher else {
            return cut;
        };
        let scope = self.calculate_focus_scope_outside(&self.collect_hidden_spans());
        let mut previous = None;
        for index in (self.frame).searched_elements(scope, |index| self.is_layer_hidden(index)) {
            let element = &self.frame.elements()[index];
            if self.frame.leaves_rows_out(index) {
                if cut.lists.len() < MAX_READ_LISTS && self.frame.watched.binary_search(&(index as u32)).is_ok() {
                    find.cut_lists.push(element.id);
                    cut.lists.push(index);
                } else {
                    find.is_cut = true;
                }
            }
            // @SECURITY A header inside another one stays out, so a frame of headers nested in each other stays linear
            let is_inside = (cut.headers.last()).is_some_and(|header| header.contains(&index));
            if is_closed_header(element) && !is_inside {
                cut.headers.push(index..find_subtree_end(self.frame.elements(), index));
            }
            let text = self.element_text(index);
            if text.is_empty() {
                continue;
            }
            if previous.is_none_or(|previous| !self.frame.shares_paragraph_flow(previous, index)) {
                matcher.restart();
            }
            previous = Some(index);
            matcher.push_text(index, text, &mut find.matches);
            if find.matches.len() == MAX_MATCHES {
                break;
            }
        }
        cut
    }

    // The rows of a list keep the order of the reading whether the frame has them or not, so the number of a match
    // stays the same while the list scrolls
    fn order_matches(&self, find: &mut PageFind, cut: &CutElements) -> Vec<ShownRow> {
        find.order.clear();
        let elements = self.frame.elements();
        let mut shown = Vec::new();
        for &list in &cut.lists {
            let (rows, _) = self.frame.collect_rows(list);
            shown.extend(rows.into_iter().map(|row| {
                let name = PartName::Row {
                    list: elements[list].id,
                    id: elements[row.start].id,
                };
                ShownRow {
                    elements: row,
                    list,
                    number: find.unseen.find_number(name).unwrap_or(u32::MAX),
                }
            }));
        }
        shown.sort_by_key(|row| row.elements.start);
        let starts = find.matches.iter().map(|found| found.start.element_index);
        find.order.extend(
            iter::zip(0.., find_places(&shown, starts)).map(|(at, place)| OrderedMatch {
                place,
                found: FoundIn::Frame(at),
            }),
        );
        let ends = cut.headers.iter().map(|header| header.end - 1);
        for (header, place) in iter::zip(&cut.headers, find_places(&shown, ends)) {
            // An app can give two headers one id
            (find.closed_headers.entry(elements[header.start].id)).or_insert(ClosedHeader {
                element: header.start as u32,
                place,
            });
        }
        let mut shown_numbers: Vec<Option<u32>> = shown.iter().map(|row| Some(row.number)).collect();
        shown_numbers.sort_unstable();
        for matches in (find.unseen_matches).chunk_by(|a, b| a.start.element_index == b.start.element_index) {
            let number = matches[0].start.element_index as u32;
            let place = find.find_awaited_around(number).and_then(|awaited| {
                if let Some(header) = awaited.header {
                    return Some(find.closed_headers[&header].place);
                }
                let UnseenRow { list, id, .. } = awaited.row?;
                let row = find.unseen.find_number(PartName::Row { list, id });
                let at = find.cut_lists.iter().position(|&cut| cut == list)?;
                (shown_numbers.binary_search(&row).is_err()).then_some(MatchPlace {
                    element: cut.lists[at] as u32,
                    row,
                    inside: 0,
                })
            });
            let found = FoundIn::Part(number);
            let entry = place.map(|place| OrderedMatch { place, found });
            (find.order).extend(entry.into_iter().flat_map(|entry| iter::repeat_n(entry, matches.len())));
        }
        find.is_cut |= (find.unseen.is_cut && !(cut.lists.is_empty() && cut.headers.is_empty()))
            || [&find.matches, &find.unseen_matches]
                .iter()
                .any(|matches| matches.len() == MAX_MATCHES);
        // @PERF The frame entries and each list run are sorted, and page sections can interleave with earlier lists
        find.order.sort_by_key(|entry| entry.place);
        shown
    }

    // The last match of the part when it has fewer now. A row or section in the frame is found by its id, since a list
    // that has all its rows there and a row that the reading missed do not have a number. A match that was in the frame is
    // known by its text too, since a section that opened above it has matches before it
    fn find_part_match(
        &self,
        find: &PageFind,
        PlaceInPart { name, nth }: PlaceInPart,
        was_shown: bool,
    ) -> Option<usize> {
        let number = find.unseen.find_number(name);
        let shown = match name {
            PartName::Row { id, .. } => {
                (self.find_element_by_ids(id, None)).map(|row| self.frame.find_row_elements(row))
            }
            PartName::Section { header } => (self.frame.elements().iter())
                .position(|element| element.id == header && is_open_header(element))
                .map(|header| self.frame.find_section(header)),
        };
        let is_in_part = |&rank: &usize| match find.order[rank].found {
            FoundIn::Frame(at) => {
                (shown.as_ref()).is_some_and(|shown| shown.contains(&find.matches[at as usize].start.element_index))
            }
            FoundIn::Part(at) => number == Some(at),
        };
        let nth = (0..find.order.len()).filter(is_in_part).take(nth + 1).last();
        if !was_shown {
            return nth;
        }
        let is_same = |&rank: &usize| {
            matches!(find.order[rank].found, FoundIn::Frame(at)
                if self.has_active_text(find, &find.matches[at as usize]))
        };
        nth.filter(is_same)
            .or_else(|| (0..find.order.len()).filter(is_in_part).find(is_same))
            .or(nth)
    }

    fn has_active_text(&self, find: &PageFind, found: &TextMatch) -> bool {
        self.read_around(found.start) == find.around && self.find_near_id(found.start.element_index) == find.near_id
    }

    fn find_active_again(&self, find: &PageFind, near: usize) -> Option<usize> {
        let is_same = |found: &TextMatch| self.has_active_text(find, found);
        let at = (0..=near.max(find.matches.len()))
            .flat_map(|distance| [near.checked_sub(distance), near.checked_add(distance)])
            .flatten()
            .find(|&at| find.matches.get(at).is_some_and(is_same))?;
        (find.order.iter()).position(|entry| entry.found == FoundIn::Frame(at as u32))
    }

    fn read_around(&self, pos: TextPos) -> [&str; 2] {
        let text = self.element_text(pos.element_index);
        let at = pos.byte_offset;
        [
            &text[text.ceil_char_boundary(at.saturating_sub(AROUND_BYTES))..at],
            &text[at..text.floor_char_boundary(at + AROUND_BYTES)],
        ]
    }

    // @SECURITY The walk stops after `MAX_NEAR_ELEMENTS`, so a frame without ids and with many matches stays linear
    fn find_near_id(&self, index: usize) -> u64 {
        let near = &self.frame.elements()[index.saturating_sub(MAX_NEAR_ELEMENTS)..=index];
        let named = near
            .iter()
            .rfind(|element| element.id != 0 && element.id != DISABLED_ID);
        named.map_or(0, |element| element.id)
    }

    // The first whole line on screen inside the largest container scrolled on y, since a sidebar or a sticky header
    // comes before the text the person scrolled past. A page that is not scrolled starts at its first text
    fn find_reading_start(&self, metrics: &mut impl FontMetrics) -> TextPos {
        let elements = self.frame.elements();
        let scrolled = (self.frame.scroll_containers.iter())
            .filter(|record| record.offset[VERTICAL] > 0)
            .map(|record| record.index as usize)
            .max_by_key(|&index| {
                let clip = self.scratch[index].clip_rect;
                u64::from(clip.width()) * u64::from(clip.height())
            });
        let Some(container) = scrolled else {
            return TextPos::default();
        };
        let end = find_subtree_end(elements, container);
        let visible = &self.visible_indices;
        let mut position = visible.partition_point(|&index| (index as usize) < container);
        let top = self.scratch[container].clip_rect.min_y;
        let mut start = TextPos::default();
        let mut is_found = false;
        while !is_found
            && let Some(index) = visible.get(position).map(|&index| index as usize)
            && index < end
        {
            position += 1;
            if index > container && (elements[index].layout_flags & PLACEMENT_MASK) != 0 {
                position = skip_visible_subtree(elements, visible, position, index);
                continue;
            }
            if !self.element_text(index).is_empty() {
                self.for_each_visible_element_line(index, metrics, |_, line| {
                    if !is_found {
                        start = TextPos {
                            element_index: index,
                            byte_offset: line.byte_offset,
                        };
                        is_found = line.top_y >= top.into();
                    }
                });
            }
        }
        start
    }
}

impl CapturedFrame {
    pub(super) fn searched_elements(
        &self,
        scope: Range<usize>,
        is_closed: impl Fn(usize) -> bool,
    ) -> impl Iterator<Item = usize> {
        let elements = self.elements();
        let mut next = scope.start;
        iter::from_fn(move || {
            while next < scope.end {
                let index = next;
                let element = &elements[index];
                let flags = element.layout_flags;
                let is_left_out =
                    (flags & HOST_HIDDEN) != 0 || (is_top_layer(flags) && (is_hover_layer(flags) || is_closed(index)));
                // The children of a text field are its placeholder
                next = if is_left_out || is_text_input(flags) {
                    find_subtree_end(elements, index)
                } else {
                    index + 1
                };
                if !is_left_out && (element.a11y_flags & A11Y_PASSWORD) == 0 {
                    return Some(index);
                }
            }
            None
        })
    }
}

// The place of each of the ascending `indices`, the innermost row around it or else its element
fn find_places(shown: &[ShownRow], indices: impl Iterator<Item = usize>) -> impl Iterator<Item = MatchPlace> {
    let mut open: Vec<&ShownRow> = Vec::new();
    let mut rows = shown.iter().peekable();
    indices.map(move |index| {
        while let Some(row) = rows.next_if(|row| row.elements.start <= index) {
            open.push(row);
        }
        while open.pop_if(|row| row.elements.end <= index).is_some() {}
        find_place(open.last().copied(), index)
    })
}

fn find_place(row: Option<&ShownRow>, index: usize) -> MatchPlace {
    let index = index as u32;
    match row {
        Some(row) => MatchPlace {
            element: row.list as u32,
            row: Some(row.number),
            inside: index,
        },
        None => MatchPlace {
            element: index,
            row: None,
            inside: 0,
        },
    }
}

fn find_next_rank(find: &PageFind, shown: &[ShownRow], from: TextPos) -> usize {
    let index = from.element_index;
    let row = shown.iter().rfind(|row| row.elements.contains(&index));
    let place = find_place(row, index);
    let order = &find.order;
    let next = order.partition_point(|entry| {
        let is_before = |at: u32| find.matches[at as usize].start < from;
        entry.place < place || (entry.place == place && matches!(entry.found, FoundIn::Frame(at) if is_before(at)))
    });
    // A match in the frame comes before one outside it, except for the rows of the list the person reads
    let is_near = |&at: &usize| match order[at].found {
        FoundIn::Frame(_) => true,
        FoundIn::Part(_) => {
            row.is_some() && order[at].place.element == place.element && !find.is_in_section(&order[at])
        }
    };
    (next..order.len())
        .chain(0..next)
        .find(is_near)
        .unwrap_or(if next < order.len() { next } else { 0 })
}
