//! Find in page, the matches of a query in the texts of a frame, the active one, its box and the paint of them all.

use std::iter;
use std::mem;
use std::ops::Range;

use super::anchor::{find_subtree_end, skip_visible_subtree};
use super::unseen_text::{UnseenRow, UnseenText};
use super::{
    CapturedFrame, ClipRect, FontMetrics, HOST_HIDDEN, LayoutSolver, NodeRect, SizeMetrics, TextPos, clamp_to_i32,
    is_focusable, is_hover_layer, is_text_input, is_top_layer, write_flat_primitive,
};
use crate::gpu_primitive::{GpuPrimitive, PRIM_KIND_BOX};
use crate::scale::to_device_size;
use crate::scroll::{SCROLL_BITS, VERTICAL};
use crate::text_match::Matcher;
use nak_abi::element::{
    A11Y_PASSWORD, BORDER_BOTTOM, BORDER_LEFT, BORDER_RIGHT, BORDER_TOP, DISABLED_ID, LAYOUT_HOST_VIRTUAL,
    PLACEMENT_MASK,
};
use nak_ui::with_alpha;

pub const MAX_MATCHES: usize = 100_000;
const MAX_READ_LISTS: usize = 64;
// At least 3:1 against white and against the dark pages, since the Host does not know the background of an app
const MATCH_COLOR: u32 = 0xD07A_00FF;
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
    /// The element index of a match in `unseen_matches` is the number of its row.
    unseen           : UnseenText,
    unseen_matches   : Vec<TextMatch>,
    is_cut           : bool,
    /// The lists in the search that left rows out of the frame.
    cut_lists        : Vec<u64>,
    read_serial      : u64,
    order            : Vec<OrderedMatch>,
    /// The parts the last search left out, since a narrow View or a closed layer hid them.
    hidden           : Vec<u32>,
    active           : usize,
    active_row       : Option<RowPlace>,
    /// Where the person was reading, which the first match of a new query comes after. `None` until the next solve
    /// finds it.
    start            : Option<TextPos>,
    is_stale         : bool,
    pending_steps    : isize,
    /// Whether the page did not scroll to the active match yet, so the first step goes to it when it is out of sight.
    awaits_reveal    : bool,
    shown_rect       : Option<ClipRect>,
    /// The id and the text around the active match, which find it again in a new frame when it lies outside every row.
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
        self.clear_shown();
        self.is_stale = false;
        self.pending_steps = 0;
        self.awaits_reveal = true;
    }

    fn clear_order(&mut self) {
        self.matches.clear();
        self.order.clear();
        self.active_row = None;
    }

    fn active_frame_index(&self) -> Option<usize> {
        self.order.get(self.active)?.frame_match.map(|at| at as usize)
    }

    fn search_unseen(&mut self) {
        self.unseen_matches.clear();
        let Some(matcher) = &mut self.matcher else {
            return;
        };
        for number in 0..self.unseen.rows().len() {
            matcher.restart();
            matcher.push_text(number, self.unseen.row_text(number), &mut self.unseen_matches);
            if self.unseen_matches.len() == MAX_MATCHES {
                return;
            }
        }
    }

    fn find_row_place(&self, rank: usize) -> Option<RowPlace> {
        let place = self.order.get(rank)?.place;
        let row = self.unseen.rows().get(place.row? as usize)?;
        Some(RowPlace {
            list: row.list,
            id: row.id,
            nth: rank - self.order.partition_point(|entry| entry.place < place),
        })
    }
}

/// `element` is the element of a match, or the list around its row. `row` is `None` outside every row, the number of the
/// row in `unseen`, or `Some(u32::MAX)` for a shown row that the reading missed.
#[derive(Copy, Clone, PartialEq, Eq, PartialOrd, Ord)]
struct MatchPlace {
    element: u32,
    row: Option<u32>,
}

impl MatchPlace {
    fn outside_rows(index: usize) -> Self {
        Self {
            element: index as u32,
            row: None,
        }
    }
}

#[derive(Copy, Clone)]
struct OrderedMatch {
    place: MatchPlace,
    frame_match: Option<u32>,
}

#[derive(Copy, Clone)]
struct RowPlace {
    list: u64,
    id: u64,
    nth: usize,
}

struct ShownRow {
    elements: Range<usize>,
    place: MatchPlace,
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
    /// match lies in a row outside the frame.
    pub fn active_match(&self) -> Option<TextMatch> {
        let find = self.page_find.as_ref().filter(|find| !find.awaits_solve())?;
        (find.active_frame_index())
            .map(|at| find.matches[at])
            .filter(|_| self.solved_node_count != 0)
    }

    pub fn find_awaited_row(&self) -> Option<UnseenRow> {
        let find = (self.page_find.as_ref()).filter(|find| !find.awaits_solve() && !find.awaits_reveal)?;
        let entry = find
            .order
            .get(find.active)
            .filter(|entry| entry.frame_match.is_none())?;
        find.unseen.rows().get(entry.place.row? as usize).copied()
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
        let hidden = self.collect_hidden_parts();
        if find.is_stale || find.hidden != hidden {
            find.is_stale = false;
            find.hidden = hidden;
            let start = find.start.unwrap_or_else(|| self.find_reading_start(metrics));
            let old = find.active_frame_index().map(|at| (at, find.matches[at]));
            let lists = self.collect_matches(&mut find);
            let shown = self.order_matches(&mut find, &lists);
            let kept = match (find.active_row, old) {
                (Some(place), _) => self.find_row_match(&find, place),
                (None, Some((near, _))) => self.find_active_again(&find, near),
                (None, None) => None,
            };
            // A row that came without its match does not bring the row of the next one, which could go on in every frame
            find.awaits_reveal |= find.order.is_empty() || (kept.is_none() && find.active_row.is_some());
            let from = old.map_or(start, |(_, old)| old.start);
            find.active = kept.unwrap_or_else(|| find_next_rank(&find, &shown, from));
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
        find.active_row = find.find_row_place(find.active);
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

    fn collect_hidden_parts(&self) -> Vec<u32> {
        let layers = (self.frame.top_layers.iter())
            .filter(|layer| !layer.is_hover && self.is_layer_hidden(layer.index as usize))
            .map(|layer| layer.index);
        (self.compact.hidden.iter().copied()).chain(layers).collect()
    }

    // Returns the lists of `cut_lists`, so the rows of a list inside a closed layer or a hidden part stay out of the count
    fn collect_matches(&self, find: &mut PageFind) -> Vec<usize> {
        find.matches.clear();
        find.cut_lists.clear();
        find.is_cut = false;
        let mut lists = Vec::new();
        let Some(matcher) = &mut find.matcher else {
            return lists;
        };
        let scope = self.calculate_focus_scope_outside(&self.collect_hidden_spans());
        let mut previous = None;
        for index in (self.frame).searched_elements(scope, |index| self.is_layer_hidden(index)) {
            if (self.frame.elements()[index].layout_flags & LAYOUT_HOST_VIRTUAL) != 0 && self.leaves_rows_out(index) {
                if lists.len() < MAX_READ_LISTS && self.frame.watched.binary_search(&(index as u32)).is_ok() {
                    find.cut_lists.push(self.frame.elements()[index].id);
                    lists.push(index);
                } else {
                    find.is_cut = true;
                }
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
        lists
    }

    // The rows of a list keep the order of the reading whether the frame has them or not, so the number of a match
    // stays the same while the list scrolls
    fn order_matches(&self, find: &mut PageFind, lists: &[usize]) -> Vec<ShownRow> {
        find.order.clear();
        let elements = self.frame.elements();
        let mut shown = Vec::new();
        for &list in lists.iter().filter(|_| !find.unseen.rows().is_empty()) {
            let (rows, _) = self.frame.collect_rows(list);
            shown.extend(rows.into_iter().map(|row| ShownRow {
                place: MatchPlace {
                    element: list as u32,
                    row: Some((find.unseen.find_number(elements[list].id, elements[row.start].id)).unwrap_or(u32::MAX)),
                },
                elements: row,
            }));
        }
        shown.sort_by_key(|row| row.elements.start);
        let mut open: Vec<&ShownRow> = Vec::new();
        let mut rows = shown.iter().peekable();
        for (at, found) in find.matches.iter().enumerate() {
            let index = found.start.element_index;
            while let Some(row) = rows.next_if(|row| row.elements.start <= index) {
                open.push(row);
            }
            while open.pop_if(|row| row.elements.end <= index).is_some() {}
            find.order.push(OrderedMatch {
                place: open.last().map_or(MatchPlace::outside_rows(index), |row| row.place),
                frame_match: Some(at as u32),
            });
        }
        let mut shown_numbers: Vec<Option<u32>> = shown.iter().map(|row| row.place.row).collect();
        shown_numbers.sort_unstable();
        for found in &find.unseen_matches {
            let number = found.start.element_index;
            let row = Some(number as u32);
            let id = find.unseen.rows()[number].list;
            if let Some(at) = find.cut_lists.iter().position(|&list| list == id)
                && shown_numbers.binary_search(&row).is_err()
            {
                find.order.push(OrderedMatch {
                    place: MatchPlace {
                        element: lists[at] as u32,
                        row,
                    },
                    frame_match: None,
                });
            }
        }
        find.is_cut |= (find.unseen.is_cut && !lists.is_empty())
            || [&find.matches, &find.unseen_matches]
                .iter()
                .any(|matches| matches.len() == MAX_MATCHES);
        // @PERF The order holds two sorted runs, one from the frame and one from the reading, merged in one pass by a
        // stable sort
        find.order.sort_by_key(|entry| entry.place);
        shown
    }

    fn leaves_rows_out(&self, list: usize) -> bool {
        let list = self
            .frame
            .find_virtual_list(list)
            .map(|at| self.frame.virtual_lists[at]);
        list.is_some_and(|list| list.above_h > 0 || list.below_h > 0)
    }

    // The last match of the row when it has fewer now. A row in the frame is found by its id, since a list that has all its
    // rows there and a row that the reading missed do not have a number
    fn find_row_match(&self, find: &PageFind, RowPlace { list, id, nth }: RowPlace) -> Option<usize> {
        let elements = self.frame.elements();
        let shown = self
            .find_element_by_ids(id, None)
            .map_or(0..0, |row| row..find_subtree_end(elements, row));
        let number = find.unseen.find_number(list, id);
        let is_in_row = |entry: &OrderedMatch| match entry.frame_match {
            Some(at) => shown.contains(&find.matches[at as usize].start.element_index),
            None => entry.place.row == number,
        };
        (0..find.order.len())
            .filter(|&rank| is_in_row(&find.order[rank]))
            .take(nth + 1)
            .last()
    }

    fn find_active_again(&self, find: &PageFind, near: usize) -> Option<usize> {
        let is_same = |found: &TextMatch| {
            self.read_around(found.start) == find.around && self.find_near_id(found.start.element_index) == find.near_id
        };
        let at = (0..=near.max(find.matches.len()))
            .flat_map(|distance| [near.checked_sub(distance), near.checked_add(distance)])
            .flatten()
            .find(|&at| find.matches.get(at).is_some_and(is_same))?;
        (find.order.iter()).position(|entry| entry.frame_match == Some(at as u32))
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

fn find_next_rank(find: &PageFind, shown: &[ShownRow], from: TextPos) -> usize {
    let index = from.element_index;
    let row = shown.iter().rfind(|row| row.elements.contains(&index));
    let place = row.map_or(MatchPlace::outside_rows(index), |row| row.place);
    let order = &find.order;
    let next = order.partition_point(|entry| {
        let is_before = |at: u32| find.matches[at as usize].start < from;
        entry.place < place || (entry.place == place && entry.frame_match.is_some_and(is_before))
    });
    // A match in the frame comes before a row outside it, except in the list the person reads
    let is_near =
        |&at: &usize| order[at].frame_match.is_some() || (row.is_some() && order[at].place.element == place.element);
    (next..order.len())
        .chain(0..next)
        .find(is_near)
        .unwrap_or(if next < order.len() { next } else { 0 })
}
