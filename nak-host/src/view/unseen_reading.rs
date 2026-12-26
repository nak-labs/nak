//! The reading of what an app left out of its frame, rows of long lists and closed sections, in test renders whose
//! effects are undone.

use std::mem;

use nak_abi::frame::{FRAME_INPUT_READS_CLOSED_SECTIONS, FRAME_OUTPUT_ARENA_OVERFLOW, FrameContext, WatchEntry};

use crate::encoded_images::EncodedImages;
use crate::input_region::{InputQueue, write_input_region};
use crate::layout::{CapturedFrame, SqeList, UnseenText, build_row_request};
use crate::sandbox::{KeptPages, MAX_FRAME_INSTRUCTIONS, NakInstance};
use crate::theme::Theme;

/// One reading runs at most twice the instructions of a frame, the call for the closed sections of the page half of them
/// and each call for rows an eighth. A call that faults counts its whole limit.
const READING_INSTRUCTIONS: u32 = 2 * MAX_FRAME_INSTRUCTIONS;
const CALL_INSTRUCTIONS: u32 = READING_INSTRUCTIONS / 8;
// The Host work of a call counts as instructions too, so calls that run almost none still end
const HOST_INSTRUCTIONS: u32 = 100_000;
const COPIED_BYTES_PER_INSTRUCTION: usize = 16;
const ELEMENT_INSTRUCTIONS: u32 = 32;
const FIRST_HEIGHT: u32 = 4000;
const MAX_HEIGHT_GROWTH: u32 = 4;

#[rustfmt::skip]
pub(super) struct UnseenReading {
    pub lists              : Vec<u64>,
    pub has_closed_headers : bool,
    pub watches            : Vec<WatchEntry>,
    pub route              : String,
    pub text               : UnseenText,
}

impl UnseenReading {
    pub fn run(&mut self, instance: &mut NakInstance, context: &FrameContext, app_theme: Option<&'static Theme>) {
        let Ok(kept) = instance.keep_pages() else {
            self.text.is_cut = true;
            return;
        };
        let mut queue = InputQueue::default();
        queue.app_theme = app_theme;
        let copied_bytes = kept.byte_len() + instance.view().frame_arena_size() as usize;
        let mut calls = TestCalls {
            instance,
            kept,
            context: FrameContext {
                input_flags: context.input_flags | FRAME_INPUT_READS_CLOSED_SECTIONS,
                ..*context
            },
            route: &self.route,
            queue,
            input: Vec::new(),
            frame: CapturedFrame::default(),
            images: EncodedImages::for_text(),
            host_instructions: HOST_INSTRUCTIONS + (copied_bytes / COPIED_BYTES_PER_INSTRUCTION) as u32,
            instructions_left: READING_INSTRUCTIONS,
        };
        if self.has_closed_headers {
            let call = calls.run(&self.watches, MAX_FRAME_INSTRUCTIONS);
            if !(calls.undo() && call == TestCall::Whole) {
                self.text.is_cut = true;
                calls.leave_sections_out();
            }
        }
        let page = mem::take(&mut calls.frame);
        for &list in &self.lists {
            if let Some(at) = self.watches.iter().position(|entry| entry.id == list) {
                let real = self.watches[at];
                let is_whole = read_list(&mut calls, &mut self.watches, at, &mut self.text);
                self.watches[at] = real;
                self.text.is_cut |= !is_whole;
            }
        }
        self.text.read_sections(&page);
    }
}

#[rustfmt::skip]
struct TestCalls<'a> {
    instance          : &'a mut NakInstance,
    kept              : KeptPages,
    context           : FrameContext,
    route             : &'a str,
    queue             : InputQueue,
    input             : Vec<u8>,
    frame             : CapturedFrame,
    images            : EncodedImages,
    host_instructions : u32,
    instructions_left : u32,
}

/// `Cut` is a frame that ends where the Frame Arena filled.
#[derive(Copy, Clone, PartialEq, Eq)]
enum TestCall {
    Whole,
    Cut,
    Failed,
}

impl TestCalls<'_> {
    fn run(&mut self, watches: &[WatchEntry], instruction_limit: u32) -> TestCall {
        let mut context = self.context;
        write_input_region(
            None,
            watches,
            self.route,
            None,
            &mut Vec::new(),
            &mut self.queue,
            self.instance.calculate_input_budget(),
            self.instance.calculate_arena_end(),
            &mut context,
            &mut self.input,
        );
        let result = (self.instance).run_test_render(context, &self.input, instruction_limit);
        let ran = result.unwrap_or(instruction_limit) + self.host_instructions;
        self.instructions_left = self.instructions_left.saturating_sub(ran);
        let viewport = [context.viewport_width, context.viewport_height];
        let is_captured = result.is_ok()
            && (self.frame)
                .capture_and_validate_pass0(
                    &self.instance.view(),
                    viewport,
                    &mut self.images,
                    &mut SqeList::default(),
                )
                .is_ok();
        if !is_captured {
            return TestCall::Failed;
        }
        let walked = self.frame.elements().len() as u32 * ELEMENT_INSTRUCTIONS;
        self.instructions_left = self.instructions_left.saturating_sub(walked);
        if self.frame.output_flags() & FRAME_OUTPUT_ARENA_OVERFLOW == 0 {
            TestCall::Whole
        } else {
            TestCall::Cut
        }
    }

    fn asks_for_sections(&self) -> bool {
        self.context.input_flags & FRAME_INPUT_READS_CLOSED_SECTIONS != 0
    }

    fn leave_sections_out(&mut self) {
        self.context.input_flags &= !FRAME_INPUT_READS_CLOSED_SECTIONS;
    }

    fn undo(&mut self) -> bool {
        let result = self.instance.return_pages(&self.kept);
        if result.is_err() {
            self.instructions_left = 0;
        }
        result.is_ok()
    }

    fn may_run(&self, text: &UnseenText) -> bool {
        self.instructions_left >= CALL_INSTRUCTIONS && !text.is_full()
    }

    fn calculate_next_height(&self, height: u32) -> u32 {
        let half = u64::from(self.instance.view().frame_arena_size() / 2);
        let used = u64::from(self.frame.bytes_used()) + size_of_val(self.frame.elements()) as u64;
        let filled = u64::from(height) * half / used.max(1);
        filled.min(u64::from(height) * u64::from(MAX_HEIGHT_GROWTH)) as u32
    }
}

fn read_list(calls: &mut TestCalls, watches: &mut [WatchEntry], at: usize, text: &mut UnseenText) -> bool {
    let real = watches[at];
    let scale_permille = calls.context.scale_permille;
    let mut height = FIRST_HEIGHT.max(real.height);
    let mut max_height = u32::MAX;
    let mut anchor_id = 0;
    let mut scroll_y = 0;
    while calls.may_run(text) {
        watches[at] = build_row_request(&real, anchor_id, scroll_y, height, scale_permille);
        height = watches[at].height;
        let call = calls.run(watches, CALL_INSTRUCTIONS);
        if !calls.undo() || call != TestCall::Whole {
            let is_shortest = height <= real.height;
            if calls.asks_for_sections() && (is_shortest || call == TestCall::Failed) {
                // The body of a closed section can be the reason
                calls.leave_sections_out();
                text.is_cut = true;
                max_height = u32::MAX;
            } else if is_shortest {
                return false;
            } else {
                height = (height / 2).max(real.height);
                max_height = height;
            }
            continue;
        }
        let Some(read) = text.read_rows(&calls.frame, real.id, real.content_height, anchor_id == 0) else {
            return false;
        };
        if read.below_height == 0 {
            return true;
        }
        anchor_id = read.last_id;
        // One view above the end of the rows, so an app that does not read the anchor writes the last ones again
        scroll_y = (real.content_height).saturating_sub(read.below_height.saturating_add(real.height));
        height = calls
            .calculate_next_height(height)
            .clamp(real.height.min(max_height), max_height);
    }
    false
}
