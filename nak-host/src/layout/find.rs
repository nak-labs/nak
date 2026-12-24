//! Find in page, the matches of a query in the texts of a frame, the active one, its box and the paint of them all.

use std::mem;
use std::ops::Range;

use super::anchor::{find_subtree_end, skip_visible_subtree};
use super::{
    ClipRect, FontMetrics, HOST_HIDDEN, LayoutSolver, NodeRect, SizeMetrics, TextPos, clamp_to_i32, is_focusable,
    is_hover_layer, is_text_input, is_top_layer, write_flat_primitive,
};
use crate::gpu_primitive::{GpuPrimitive, PRIM_KIND_BOX};
use crate::scale::to_device_size;
use crate::scroll::{SCROLL_BITS, VERTICAL};
use crate::text_match::Matcher;
use nak_abi::element::{
    A11Y_PASSWORD, BORDER_BOTTOM, BORDER_LEFT, BORDER_RIGHT, BORDER_TOP, DISABLED_ID, PLACEMENT_MASK,
};
use nak_ui::with_alpha;

pub const MAX_MATCHES: usize = 100_000;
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
    /// The parts the last search left out, since a narrow View or a closed layer hid them.
    hidden           : Vec<u32>,
    active           : usize,
    /// Where the person was reading, which the first match of a new query comes after. `None` until the next solve
    /// finds it.
    start            : Option<TextPos>,
    is_stale         : bool,
    pending_steps    : isize,
    /// Whether the page did not scroll to the active match yet, so the first step goes to it when it is out of sight.
    awaits_reveal    : bool,
    shown_rect       : Option<ClipRect>,
    /// The id and the text around the active match, which find it again in a new frame.
    near_id          : u64,
    around           : [String; 2],
}

impl PageFind {
    pub fn count(&self) -> usize {
        self.matches.len()
    }

    pub fn active_rank(&self) -> usize {
        (self.active + 1).min(self.matches.len())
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
        self.matches.clear();
        self.clear_shown();
        self.is_stale = false;
        self.pending_steps = 0;
        self.awaits_reveal = true;
    }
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
            find.matches.clear();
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

    /// The active match in the frame of the last solve, `None` for a search the last solve did not run.
    pub fn active_match(&self) -> Option<TextMatch> {
        let find = self.page_find.as_ref().filter(|find| !find.awaits_solve())?;
        find.matches
            .get(find.active)
            .copied()
            .filter(|_| self.solved_node_count != 0)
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
            let old = find.matches.get(find.active).copied();
            self.collect_matches(&mut find);
            find.awaits_reveal |= find.matches.is_empty();
            let kept = old.and_then(|_| self.find_active_again(&find));
            let from = old.map_or(start, |old| old.start);
            let next = find.matches.partition_point(|found| found.start < from);
            find.active = kept.unwrap_or(if next < find.count() { next } else { 0 });
            let moved = old.zip(kept).map_or(start.element_index, |(old, kept)| {
                let shifted = start.element_index + find.matches[kept].start.element_index;
                shifted.saturating_sub(old.start.element_index)
            });
            find.start = Some(TextPos {
                element_index: moved,
                ..start
            });
        } else if steps == 0 {
            self.page_find = Some(find);
            return;
        }
        if steps != 0 && find.count() > 0 {
            let is_first_reveal = mem::take(&mut find.awaits_reveal) && steps > 0 && find.shown_rect.is_none();
            let steps = steps - isize::from(is_first_reveal);
            find.active = (find.active as isize + steps).rem_euclid(find.count() as isize) as usize;
            find.start = Some(find.matches[find.active].start);
        }
        if let Some(active) = find.matches.get(find.active) {
            find.near_id = self.find_near_id(active.start.element_index);
            find.around = self.read_around(active.start).map(str::to_owned);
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
        let active = find.active.wrapping_sub(first);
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

    fn collect_matches(&self, find: &mut PageFind) {
        find.matches.clear();
        let Some(matcher) = &mut find.matcher else {
            return;
        };
        let elements = self.frame.elements();
        let scope = self.calculate_focus_scope_outside(&self.collect_hidden_spans());
        let mut previous = None;
        let mut index = scope.start;
        while index < scope.end {
            let element = &elements[index];
            let flags = element.layout_flags;
            let is_closed_layer = is_top_layer(flags) && (is_hover_layer(flags) || self.is_layer_hidden(index));
            if (flags & HOST_HIDDEN) != 0 || is_closed_layer {
                index = find_subtree_end(elements, index);
                continue;
            }
            let text = self.element_text(index);
            if !text.is_empty() && (element.a11y_flags & A11Y_PASSWORD) == 0 {
                if previous.is_none_or(|previous| !self.shares_paragraph_flow(previous, index)) {
                    matcher.restart();
                }
                previous = Some(index);
                matcher.push_text(index, text, &mut find.matches);
                if find.matches.len() == MAX_MATCHES {
                    return;
                }
            }
            // The children of a text field are its placeholder
            index = if is_text_input(flags) {
                find_subtree_end(elements, index)
            } else {
                index + 1
            };
        }
    }

    fn find_active_again(&self, find: &PageFind) -> Option<usize> {
        let is_same = |found: &TextMatch| {
            self.read_around(found.start) == find.around && self.find_near_id(found.start.element_index) == find.near_id
        };
        (0..=find.active.max(find.count()))
            .flat_map(|distance| [find.active.checked_sub(distance), find.active.checked_add(distance)])
            .flatten()
            .find(|&rank| find.matches.get(rank).is_some_and(is_same))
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
