//! The marks of the matches of find in page along the vertical scrollbars.

use super::{EVERYWHERE, FoundIn, PageFind};
use crate::layout::{FontMetrics, LayoutSolver, is_overlay, is_text_input, is_top_layer};
use crate::scale::{to_device_px, to_device_size};
use crate::scroll::VERTICAL;
use nak_abi::element::LAYOUT_SCROLL_Y;

const MARK_HEIGHT_PX: u32 = 2;

/// `rows` has the top of each mark in pixels from the start of the band.
#[rustfmt::skip]
pub(super) struct MarkedBar {
    container : u32,
    rows      : Vec<i32>,
    mark_h    : i32,
    band_h    : i32,
    content_y : i32,
    content_h : i32,
    around    : MarkPlace,
}

impl MarkedBar {
    fn push_mark(&mut self, y: i64) {
        let along = (y - i64::from(self.content_y)) * i64::from(self.band_h) / i64::from(self.content_h);
        let last = i64::from(self.band_h - self.mark_h).max(0);
        self.rows
            .push((along - i64::from(self.mark_h / 2)).clamp(0, last) as i32);
    }

    fn fits_in_one_row(&self, h: i32) -> bool {
        i64::from(h) * i64::from(self.band_h) <= i64::from(self.content_h)
    }
}

/// Every mark inside the element goes to `fixed_y` when its scrollbar does not follow what is inside it. `stuck_y` is how
/// far the scroll moved it from its place in the content, as it does a sticky element.
#[derive(Copy, Clone, Default)]
struct MarkPlace {
    bar: Option<usize>,
    fixed_y: Option<i64>,
    stuck_y: i64,
}

impl MarkPlace {
    fn push_mark(self, bars: &mut [MarkedBar], y: i64) {
        if let Some(at) = self.bar {
            bars[at].push_mark(self.fixed_y.unwrap_or(y - self.stuck_y));
        }
    }
}

impl PageFind {
    /// The top and the height of each box of marks that touch, in pixels from the start of the band of `container`.
    pub(in crate::layout) fn mark_boxes(&self, container: u32) -> impl Iterator<Item = [i32; 2]> {
        let at = self.bars.binary_search_by_key(&container, |bar| bar.container);
        at.ok().into_iter().flat_map(|at| {
            let mark_h = self.bars[at].mark_h;
            (self.bars[at].rows)
                .chunk_by(move |a, b| b - a <= mark_h)
                .map(move |rows| [rows[0], rows[rows.len() - 1] - rows[0] + mark_h])
        })
    }
}

impl LayoutSolver {
    #[cold]
    #[inline(never)]
    pub(in crate::layout) fn place_marks(
        &mut self,
        has_measured: bool,
        chrome_scale_permille: u16,
        metrics: &mut impl FontMetrics,
    ) {
        let is_due = |find: &mut Box<PageFind>| has_measured || find.marks_scale != chrome_scale_permille;
        if let Some(mut find) = self.page_find.take_if(is_due) {
            find.marks_scale = chrome_scale_permille;
            find.bars = if find.order.is_empty() {
                Vec::new()
            } else {
                self.build_marked_bars(&find, chrome_scale_permille, metrics)
            };
            self.page_find = Some(find);
        }
    }

    fn build_marked_bars(
        &self,
        find: &PageFind,
        chrome_scale_permille: u16,
        metrics: &mut impl FontMetrics,
    ) -> Vec<MarkedBar> {
        let (mut bars, places) = self.collect_bars(chrome_scale_permille);
        for matches in (find.matches).chunk_by(|a, b| a.start.element_index == b.start.element_index) {
            let index = matches[0].start.element_index;
            let place = places[index];
            // @PERF An element inside one row of pixels skips its lines, so a page of paragraphs is not measured again
            let is_tall = (place.bar.filter(|_| place.fixed_y.is_none()).map(|at| &bars[at]))
                .is_some_and(|bar| bar.container as usize == index || !bar.fits_in_one_row(self.node_rect(index).h));
            // The lines of a text field scroll inside its box
            if !is_tall || is_text_input(self.frame.elements()[index].layout_flags) {
                place.push_mark(&mut bars, self.find_middle_y(index));
                continue;
            }
            let mut left = matches.iter().peekable();
            self.for_each_element_line(index, EVERYWHERE, metrics, |_, line| {
                while (left.next_if(|found| found.start.byte_offset < line.end_byte())).is_some() {
                    place.push_mark(&mut bars, line.top_y + line.line_h / 2);
                }
            });
        }
        for matches in find.order.chunk_by(|a, b| a.found == b.found) {
            let FoundIn::Part(number) = matches[0].found else {
                continue;
            };
            let Some(awaited) = find.find_awaited_around(number) else {
                continue;
            };
            if let Some(header) = awaited.header {
                let header = find.closed_headers[&header].element as usize;
                places[header].push_mark(&mut bars, self.find_middle_y(header));
            } else if let Some(row) = awaited.row {
                let list = matches[0].place.element as usize;
                let rect = self.node_rect(list);
                let top = i64::from(self.frame.elements()[list].padding[0])
                    + i64::from(to_device_px(row.top, self.frame.calculate_block_scale(list)));
                places[list].push_mark(&mut bars, i64::from(rect.y) + top.min(rect.h.into()));
            }
        }
        // From the inside out, since a mark can give one to the scrollbar around it
        for at in (0..bars.len()).rev() {
            if !bars[at].rows.is_empty() {
                let around = bars[at].around;
                around.push_mark(&mut bars, 0);
            }
        }
        for bar in &mut bars {
            bar.rows.sort_unstable();
            bar.rows.dedup();
        }
        bars
    }

    fn collect_bars(&self, chrome_scale_permille: u16) -> (Vec<MarkedBar>, Vec<MarkPlace>) {
        let mut bars: Vec<MarkedBar> = Vec::new();
        let mut places: Vec<MarkPlace> = Vec::with_capacity(self.solved_node_count);
        let mut stickies = self.frame.stickies.iter().peekable();
        for (index, element) in self.frame.elements().iter().enumerate() {
            let flags = element.layout_flags;
            let mut place = if index == 0 || is_top_layer(flags) {
                MarkPlace::default()
            } else {
                places[element.parent_index as usize]
            };
            if let Some(sticky) = stickies.next_if(|sticky| sticky.index as usize == index) {
                place.stuck_y += i64::from(sticky.stuck_y);
            }
            // An overlay directly in a container stays in its box while the content scrolls
            if is_overlay(flags)
                && let Some(at) = place.bar
                && bars[at].container == element.parent_index
            {
                place.stuck_y += i64::from(self.node_rect(element.parent_index as usize).y - bars[at].content_y);
            }
            if (flags & LAYOUT_SCROLL_Y) != 0
                && let Some(at) = self.frame.find_scroll_record(index)
            {
                let record = &self.frame.scroll_containers[at];
                let offset = record.offset[VERTICAL];
                let around = MarkPlace {
                    fixed_y: place.fixed_y.or(Some(self.find_middle_y(index) - place.stuck_y)),
                    ..place
                };
                if (self.calculate_record_thumb(record, VERTICAL, offset, chrome_scale_permille)).is_some() {
                    let band = self.calculate_scroll_band(index, VERTICAL, chrome_scale_permille);
                    let [band_start, band_end] = band.span(VERTICAL);
                    place = MarkPlace {
                        bar: Some(bars.len()),
                        ..MarkPlace::default()
                    };
                    bars.push(MarkedBar {
                        container: index as u32,
                        rows: Vec::new(),
                        mark_h: to_device_size(MARK_HEIGHT_PX, chrome_scale_permille) as i32,
                        band_h: band_end - band_start,
                        content_y: self.node_rect(index).y - offset,
                        content_h: self.calculate_scroll_content(record)[VERTICAL],
                        around,
                    });
                } else if self.calculate_max_scroll(record)[VERTICAL] > 0 {
                    place = around;
                }
            }
            places.push(place);
        }
        (bars, places)
    }

    fn find_middle_y(&self, index: usize) -> i64 {
        let rect = self.node_rect(index);
        i64::from(rect.y) + i64::from(rect.h / 2)
    }
}
