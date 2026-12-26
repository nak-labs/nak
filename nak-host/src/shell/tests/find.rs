use super::documents::{open_document, wait_until};
use super::*;
use crate::layout::MATCH_COLOR;
use crate::shell::ui::FIND_COUNT_ID_NAME;

const FIELD: u64 = id("find_test_field");
const APP_SEARCH: u64 = id("search");
const APP_NOTE: u64 = id("note");
const APP_TOGGLE: u64 = id("toggle");
const LIST_ADD: u64 = id("add");
const LIST_BREAK: u64 = id("break");
const LIST_SHORTEN: u64 = id("shorten");
const BOARD_VIRTUAL: u64 = id("virtual");
const SECTIONS_LOCK: u64 = id("lock");
const BOARD_MASONRY: u64 = id("masonry");
const SECTIONS_BOX: u64 = id("box");
const SECTIONS_WRAPPED: u64 = id("wrapped");
const FILLER: &str = "some words of a paragraph";

// Catches a match over a bold run and a link that is missed, two blocks read as one word, a link that Enter does not
// follow after the close, a match at the end of a wide code block that stays out of sight, a first match that ignores
// where the person reads, and a first step that skips the match of a bar opened again far from it
#[test]
fn matches_over_runs_and_in_a_wide_code_block_come_into_sight_and_stay_selected_after_the_close() {
    let filler = format!("{FILLER}\n\n").repeat(60);
    let code = "wide ".repeat(400);
    let text = format!("{filler}one **two** [three](b.md) four\n\n{filler}```\n{code}needle\n```\n\n{filler}");
    let (mut shell, mut buffers) = open_text("shell-find-sight", &text);

    search(&mut shell, &mut buffers, "ONE two");
    assert_eq!(read_counter(&shell), "1/1");
    assert_in_sight(&shell);
    // A selection of an old frame shows no text, so the match still gets selected
    shell.view_mut(0).input.selection = Some(TextSelection {
        anchor: TextPos::default(),
        focus: TextPos::default(),
        element_count: 0,
    });
    shell.apply_escape();
    let selected = shell.collect_page_selection(0);
    assert_eq!(selected.as_deref(), Some("one two"));

    search(&mut shell, &mut buffers, "three");
    shell.apply_escape();
    let view = shell.view(0);
    assert!(view.input.link_focus != 0 && view.input.link_focus == view.focused_id());
    shell.blur_view(0);

    search(&mut shell, &mut buffers, "needle");
    assert_in_sight(&shell);
    search(&mut shell, &mut buffers, "paragraphsome");
    assert_eq!(read_counter(&shell), "No results");
    shell.apply_escape();

    // The top of the page cuts a line, which is not the first match
    let bar = shell.view(0).find_root_bar(VERTICAL).unwrap();
    let solver = shell.view(0).solver();
    let below = |&index: &usize| solver.element_text(index) == FILLER && solver.node_rect(index).y > 400;
    let line = solver.node_rect((0..solver.elements().len()).find(below).unwrap());
    let place = shell.view(0).read_root_scroll() + line.y + 4 - shell.calculate_view_rects()[0].min_y;
    shell.view_mut(0).input.scrolls.scroll_to(bar, place);
    buffers.draw(&mut shell);
    search(&mut shell, &mut buffers, "paragraph");
    assert_in_sight(&shell);
    assert_eq!(shell.view(0).read_root_scroll(), place);
    let counter = read_counter(&shell);
    shell.apply_escape();
    shell.view_mut(0).input.scrolls.scroll_to(bar, 0);
    shell.open_find(0);
    buffers.draw(&mut shell);
    step(&mut shell, &mut buffers, 1);
    assert_in_sight(&shell);
    assert_eq!(read_counter(&shell), counter);
}

// Catches a bar that covers the active match, a bar that stays at the left once the match is elsewhere, an arrow, enabled
// or disabled, that moves away as the pointer comes to it from the tab strip, and an address bar that stays open over the
// page beside the find bar
#[test]
fn the_bar_leaves_the_active_match_and_comes_back() {
    let text = format!("row{} row", " wide".repeat(26));
    let elements = [build_root(), build_line(0, 1280, &text)];
    let (mut shell, mut buffers) = open_elements("find_side", &elements, &text);
    search(&mut shell, &mut buffers, "row");
    for is_left in [false, true, false] {
        let bar = find_shell_rect(&shell, item_id(FIND_ID_NAME, 0)).unwrap();
        assert_eq!(bar.x < 640, is_left, "{}", read_counter(&shell));
        step(&mut shell, &mut buffers, 1);
    }

    for query in ["row", "none"] {
        search(&mut shell, &mut buffers, query);
        let mut move_to = |shell: &mut Shell, x: i32, y: i32| {
            shell.apply_pointer_move(PhysicalPosition::new(f64::from(x), f64::from(y)));
            buffers.draw(shell);
        };
        let [x, _] = find_arrow(&shell);
        move_to(&mut shell, x, 10);
        let [x, y] = find_arrow(&shell);
        move_to(&mut shell, x, y);
        assert_eq!((shell.revealed_view, find_arrow(&shell)), (Some(0), [x, y]), "{query}");
        move_to(&mut shell, 100, y);
        assert_eq!(shell.revealed_view, None, "{query}");
    }
}

// Catches a frame with new text above the active match that moves to an equal paragraph under another heading or changes
// its number, a step that goes on from the old place, and a first step that skips a section the person opened after typing
#[test]
fn a_frame_with_text_above_the_active_match_keeps_it() {
    let filler = format!("{FILLER}\n\n").repeat(8);
    let long = filler.repeat(9);
    let text = format!(
        "<details><summary>More</summary>\n\nword word\n\n</details>\n\n<details><summary>Rest</summary>\n\n{long}late late\n\n</details>\n\n{filler}# One\n\nword\n\n# Two\n\nword\n\n{filler}"
    );
    let (mut shell, mut buffers) = open_text("shell-find-frame", &text);
    search(&mut shell, &mut buffers, "word");
    read_unseen(&mut shell, &mut buffers);
    for _ in 0..9 {
        step(&mut shell, &mut buffers, 1);
    }
    assert_eq!(read_active_text(&shell), "word");
    let before = read_counter(&shell);
    let open = |shell: &mut Shell, buffers: &mut FrameBuffers, name: &str, content: &str| {
        let bar = shell.view(0).find_root_bar(VERTICAL).unwrap();
        shell.view_mut(0).input.scrolls.scroll_to(bar, 0);
        buffers.draw(shell);
        let solver = shell.view(0).solver();
        let summary = (0..solver.elements().len()).find(|&index| solver.element_text(index) == name);
        let rect = solver.node_rect(summary.unwrap());
        click_at(shell, buffers, rect.x + 2, rect.y + rect.h / 2);
        wait_until(shell, buffers, 0, content, |text| text == content);
    };
    open(&mut shell, &mut buffers, "More", "word word");
    assert_eq!(read_active_text(&shell), "word");
    assert_eq!(read_counter(&shell), before);
    step(&mut shell, &mut buffers, 1);
    assert_eq!(read_active_text(&shell), FILLER);

    search(&mut shell, &mut buffers, "late");
    open(&mut shell, &mut buffers, "Rest", "late late");
    step(&mut shell, &mut buffers, 1);
    assert_eq!(read_counter(&shell), "1/2");
    assert_in_sight(&shell);
}

// Catches a search that reads the page behind an open modal, a `Match case` that keeps the old matches, a press on a
// disabled button that takes the keys from the bar, and a match in a text field that leaves the field without the focus
// and the match unselected after the close
#[test]
fn a_search_stays_inside_an_open_modal_and_a_match_in_a_field_selects_there() {
    let text = |parent_index| build_line(parent_index, 200, LIST_TEXT);
    let modal = |a11y_flags| UiElement {
        parent_index: 0,
        layout_flags: CONTAINER_COL,
        role: ROLE_DIALOG,
        a11y_flags,
        ..UiElement::default()
    };
    let field = UiElement {
        id: FIELD,
        layout_flags: TEXT_INPUT_LEAF,
        text_len: 0,
        ..text(2)
    };
    for (a11y_flags, counter) in [(0, "1/3"), (A11Y_MODAL, "1/2")] {
        let elements = [build_root(), text(0), modal(a11y_flags), text(2), field];
        let (mut shell, mut buffers) = open_elements("find_modal", &elements, LIST_TEXT);
        search(&mut shell, &mut buffers, "ROW");
        for expected in ["No results", counter] {
            let case = shell.find_action_id(ShellAction::MatchCase).unwrap();
            shell.apply_shell_action(case, 1280, 800);
            buffers.draw(&mut shell);
            assert_eq!(read_counter(&shell), expected);
            if expected == "No results" {
                let [x, y] = find_arrow(&shell);
                click_at(&mut shell, &mut buffers, x, y);
            }
        }
        step(&mut shell, &mut buffers, -1);
        shell.apply_escape();
        let field = shell.view(0).input.field_edit.as_ref().unwrap();
        assert_eq!((field.id, field.edit.selected_text()), (FIELD, Some("row")));
    }
}

// Catches a press in the page that closes the bar, a tab that comes back without the keys in the field, a Reload or a
// link inside the app that drops the search, a bar that stays over another app with the keys, and an Esc that leaves it
// open
#[test]
fn the_bar_stays_over_its_app_and_closes_on_esc_and_with_another_app() {
    let dir = TempDir::create("shell-find-stay");
    let path = dir.path.join("a.md");
    fs::write(&path, format!("{FILLER}\n\nword")).unwrap();
    fs::write(dir.path.join("b.md"), "one word more").unwrap();
    let mut shell = open_document(&path);
    let mut buffers = FrameBuffers::new();
    wait_until(&mut shell, &mut buffers, 0, FILLER, |text| text == FILLER);
    search(&mut shell, &mut buffers, "word");
    assert_eq!(read_counter(&shell), "1/2");

    shell.apply_shell_action(NEW_TAB, 1280, 800);
    shell.select_tab(0);
    assert!(shell.focused_bar() == Some(BarField::Find));
    click_at(&mut shell, &mut buffers, 640, 600);
    assert!(shell.focused_bar().is_none() && read_counter(&shell) == "1/2");

    shell.apply_shell_action(item_id(BAR_RELOAD_ID_NAME, 0), 1280, 800);
    wait_until(&mut shell, &mut buffers, 0, FILLER, |text| text == FILLER);
    assert_eq!(read_counter(&shell), "1/2");
    shell.follow_link_target(0, Ok("/b.md".to_owned()), LinkOpening::Here, 1280, 800);
    wait_until(&mut shell, &mut buffers, 0, "page b", |text| text == "one word more");
    assert_eq!(read_counter(&shell), "1/1");
    assert!(shell.apply_escape() && shell.view(0).solver().page_find().is_none());

    search(&mut shell, &mut buffers, "word");
    open_through_bar(&mut shell, "about:home");
    buffers.draw(&mut shell);
    assert!(shell.focused_bar().is_none() && shell.view(0).solver().page_find().is_none());
}

// Catches an app with search missing `Ctrl+F`, getting it while a bar has focus or after stopping, `Ctrl+Shift+F` going
// to the app, and a menu row showing the wrong shortcut or another pane's shortcut
#[test]
fn ctrl_f_goes_to_an_app_that_asks_for_it_and_shift_opens_the_bar_of_nak() {
    let files = GuestFiles::write("find_app_search", 1);
    let mut shell = open_workspace_guest(&files, "search");
    let mut buffers = FrameBuffers::new();
    buffers.draw(&mut shell);
    let find_id = |shell: &mut Shell, modifiers: ModifiersState| {
        shell.record_modifiers(modifiers);
        shell.find_action_id(ShellAction::Find)
    };
    let read_menu_keys = |shell: &Shell, index: usize| {
        let items = shell.collect_page_items(index, 0, None);
        items.iter().find(|item| item.id == ITEM_FIND).unwrap().shortcut
    };
    let click_on = |shell: &mut Shell, buffers: &mut FrameBuffers, id: u64| {
        let view = shell.view(0);
        let rect = view.solver().node_rect(find_view_element(view, id));
        click_at(shell, buffers, rect.x + rect.w / 2, rect.y + rect.h / 2);
        buffers.draw(shell);
    };

    click_on(&mut shell, &mut buffers, APP_NOTE);
    assert_eq!(shell.view(0).input.field_edit.as_ref().unwrap().id, APP_NOTE);
    assert_eq!(find_id(&mut shell, ModifiersState::CONTROL), None);
    let letter = Key::Character("φ".into());
    shell.send_key_press(0, PhysicalKey::Code(KeyCode::KeyF), &letter, None, false);
    buffers.draw(&mut shell);
    buffers.draw(&mut shell);
    assert!(has_text(&shell, "Searches 1"));
    assert_eq!(shell.view(0).input.field_edit.as_ref().unwrap().id, APP_SEARCH);

    let with_shift = ModifiersState::CONTROL | ModifiersState::SHIFT;
    assert_eq!(find_id(&mut shell, with_shift), Some(OPEN_FIND));
    shell.apply_shell_action(OPEN_FIND, 1280, 800);
    assert_eq!(find_id(&mut shell, ModifiersState::CONTROL), Some(OPEN_FIND));
    shell.apply_escape();
    shell.focus_address();
    assert_eq!(find_id(&mut shell, ModifiersState::CONTROL), Some(OPEN_FIND));
    shell.close_bar_edit();

    shell.apply_shell_action(NEW_VIEW, 1280, 800);
    shell.close_bar_edit();
    buffers.draw(&mut shell);
    assert_eq!(find_id(&mut shell, ModifiersState::CONTROL), Some(OPEN_FIND));
    assert_eq!(
        [0, 1].map(|index| read_menu_keys(&shell, index)),
        ["Ctrl+Shift+F", "Ctrl+F"]
    );

    shell.record_modifiers(ModifiersState::empty());
    click_on(&mut shell, &mut buffers, APP_TOGGLE);
    assert_eq!(find_id(&mut shell, ModifiersState::CONTROL), Some(OPEN_FIND));
    assert_eq!(read_menu_keys(&shell, 0), "Ctrl+F");
}

// Catches a row outside the frame that is missing from the count, a word on screen that loses the first match to such a
// row, a step that leaves the row out of sight or is lost while a reading is out, and a match that changes its number after
// the list moved
#[test]
fn a_match_in_a_row_outside_the_frame_is_counted_and_comes_into_sight() {
    let files = GuestFiles::write("find_long_list", 1);
    let mut shell = open_workspace_guest(&files, "list");
    let mut buffers = FrameBuffers::new();
    draw_until_quiet(&mut shell, &mut buffers);

    search(&mut shell, &mut buffers, "row 4990");
    read_unseen(&mut shell, &mut buffers);
    assert_eq!(read_counter(&shell), "1/1");
    assert!(shell.view(0).solver().active_match().is_none());
    search(&mut shell, &mut buffers, "row 500");
    assert_eq!(read_counter(&shell), "3/3");
    search(&mut shell, &mut buffers, "row 4990");
    draw_until_quiet(&mut shell, &mut buffers);
    assert_in_sight(&shell);
    assert_eq!(read_active_text(&shell), "Row 4990 after 0");

    search(&mut shell, &mut buffers, "row 499");
    draw_until_quiet(&mut shell, &mut buffers);
    assert_eq!(read_counter(&shell), "2/11");
    step(&mut shell, &mut buffers, -1);
    draw_until_quiet(&mut shell, &mut buffers);
    assert_in_sight(&shell);
    assert_eq!(
        (read_active_text(&shell), read_counter(&shell)),
        ("Row 499 after 0", "1/11".to_owned())
    );

    advance_shell_clock(&mut shell, Duration::from_secs(3600));
    buffers.draw(&mut shell);
    assert!(shell.workers.has_jobs_in_flight());
    step(&mut shell, &mut buffers, -1);
    buffers.draw(&mut shell);
    draw_until_quiet(&mut shell, &mut buffers);
    assert_in_sight(&shell);
    assert_eq!(read_active_text(&shell), "Row 4999 after 0");
}

// Catches a card that a reading of lanes counts twice or misses, and a step that asks an app that ignores the anchor
// for the wrong place
#[test]
fn every_card_of_a_virtual_masonry_is_counted_once_and_a_far_one_comes_into_sight() {
    let files = GuestFiles::write("find_masonry", 1);
    let mut shell = open_workspace_guest(&files, "dashboard");
    let mut buffers = FrameBuffers::new();
    draw_until_quiet(&mut shell, &mut buffers);
    let count_open = |shell: &mut Shell, buffers: &mut FrameBuffers| {
        search(shell, buffers, "open");
        read_unseen(shell, buffers);
        shell.view(0).solver().page_find().unwrap().count()
    };
    let in_every_card = count_open(&mut shell, &mut buffers);
    shell.apply_escape();
    for toggle in [BOARD_VIRTUAL, BOARD_MASONRY] {
        click_view_element(&mut shell, &mut buffers, toggle);
        draw_until_quiet(&mut shell, &mut buffers);
    }
    assert_eq!(count_open(&mut shell, &mut buffers), in_every_card);
    assert!(!shell.view(0).solver().page_find().unwrap().is_cut());
    let start = shell.view(0).read_root_scroll();
    shell.view_mut(0).step_find(in_every_card as isize / 2);
    draw_until_quiet(&mut shell, &mut buffers);
    assert_in_sight(&shell);
    assert!(shell.view(0).read_root_scroll() > start + 10_000);
}

// Catches a reading that the app observes in its state, a second reading that restores the state of the first, and a crash
// in a reading that stops the app, breaks a button or drops the rows read before it
#[test]
fn an_app_keeps_its_state_through_a_reading_and_survives_a_crash_in_one() {
    let files = GuestFiles::write("find_list_state", 1);
    let mut shell = open_workspace_guest(&files, "list");
    let mut buffers = FrameBuffers::new();
    draw_until_quiet(&mut shell, &mut buffers);
    let last_row = read_line(&shell, "Last row ");
    search(&mut shell, &mut buffers, "after 0");
    read_unseen(&mut shell, &mut buffers);
    assert_eq!(read_counter(&shell), "1/5000");
    click_and_draw(&mut shell, &mut buffers, LIST_ADD);
    assert_eq!(read_line(&shell, "Last row "), last_row);
    read_unseen(&mut shell, &mut buffers);
    assert_eq!(read_counter(&shell), "No results");
    search(&mut shell, &mut buffers, "after 1");
    assert_eq!(read_counter(&shell), "1/5000");

    click_and_draw(&mut shell, &mut buffers, LIST_BREAK);
    read_unseen(&mut shell, &mut buffers);
    let find = shell.view(0).solver().page_find().unwrap();
    assert!(find.is_cut() && (300..=400).contains(&find.count()), "{}", find.count());
    click_and_draw(&mut shell, &mut buffers, LIST_ADD);
    assert!(has_text(&shell, "Clicks 2"));
}

// Catches a step to a row that lost its match or left the list, which keeps the app rendering or stops every later
// reading, a match lost when the frame of a step has the whole list, old rows in the count of a shortened list, and a
// first step that skips the first match when the reading came after the word
#[test]
fn a_step_ends_when_the_list_changed_after_its_reading() {
    let files = GuestFiles::write("find_list_change", 1);
    let mut shell = open_workspace_guest(&files, "list");
    let mut buffers = FrameBuffers::new();
    draw_until_quiet(&mut shell, &mut buffers);

    search(&mut shell, &mut buffers, "row 499");
    read_unseen(&mut shell, &mut buffers);
    step(&mut shell, &mut buffers, 1);
    assert_eq!(read_counter(&shell), "1/11");
    draw_until_quiet(&mut shell, &mut buffers);

    search(&mut shell, &mut buffers, "after 0");
    read_unseen(&mut shell, &mut buffers);
    click_view_element(&mut shell, &mut buffers, LIST_ADD);
    step(&mut shell, &mut buffers, 1);
    draw_until_quiet(&mut shell, &mut buffers);
    let frames = read_line(&shell, "Frames ");
    draw_until_quiet(&mut shell, &mut buffers);
    assert_eq!(read_line(&shell, "Frames "), frames);

    search(&mut shell, &mut buffers, "row 4990");
    read_unseen(&mut shell, &mut buffers);
    click_view_element(&mut shell, &mut buffers, LIST_SHORTEN);
    for _ in 0..2 {
        step(&mut shell, &mut buffers, 1);
        draw_until_quiet(&mut shell, &mut buffers);
    }
    read_unseen(&mut shell, &mut buffers);
    assert_eq!(read_counter(&shell), "No results");

    search(&mut shell, &mut buffers, "row 60");
    assert_eq!(read_counter(&shell), "1/1");
    step(&mut shell, &mut buffers, 1);
    draw_until_quiet(&mut shell, &mut buffers);
    assert_in_sight(&shell);
    assert_eq!(read_active_text(&shell), "Row 60 after 1");

    search(&mut shell, &mut buffers, "after 1");
    assert_eq!(read_counter(&shell).split_once('/').unwrap().1, "60");
    click_and_draw(&mut shell, &mut buffers, LIST_SHORTEN);
    assert_eq!(read_counter(&shell).split_once('/').unwrap().1, "3");
}

// Catches a word of a closed section missing from the count, typing that opens a section or leaves a shown word for a
// closed one, a step that opens only the outer one of two sections, and an Esc that leaves one open
#[test]
fn a_step_opens_the_closed_details_around_a_word_and_typing_does_not() {
    let filler = format!("{FILLER}\n\n").repeat(60);
    let inner = "<details>\n<summary>Inner</summary>\n\nneedle deep\n\n</details>";
    let text =
        format!("<details>\n<summary>Outer</summary>\n\nalpha\n\n{inner}\n\n</details>\n\n{filler}alpha shown\n");
    let (mut shell, mut buffers) = open_text("shell-find-details", &text);
    let count_elements = |shell: &Shell| shell.view(0).solver().elements().len();
    let closed = count_elements(&shell);

    search(&mut shell, &mut buffers, "needle");
    read_unseen(&mut shell, &mut buffers);
    assert_eq!(read_counter(&shell), "1/1");
    search(&mut shell, &mut buffers, "alpha");
    draw_until_quiet(&mut shell, &mut buffers);
    assert_eq!(
        (read_counter(&shell), read_active_text(&shell)),
        ("2/2".to_owned(), "alpha shown")
    );
    search(&mut shell, &mut buffers, "needle");
    draw_until_quiet(&mut shell, &mut buffers);
    shell.apply_escape();
    draw_until_quiet(&mut shell, &mut buffers);
    assert_eq!(count_elements(&shell), closed);

    search(&mut shell, &mut buffers, "needle");
    read_unseen(&mut shell, &mut buffers);
    step(&mut shell, &mut buffers, 1);
    draw_until_quiet(&mut shell, &mut buffers);
    assert_in_sight(&shell);
    assert_eq!(
        (read_counter(&shell), read_active_text(&shell)),
        ("1/1".to_owned(), "needle deep")
    );
}

// Catches a section missed when its header lies in a row with other buttons, when shown text lies before it, when it
// closes another one or lies in a row of a long list, a header without a section pressed again by every reading, a press
// that takes the place of a click of the person, and a header that stays closed and keeps the app rendering
#[test]
fn a_step_presses_a_header_once_whatever_the_app_does_with_it() {
    let files = GuestFiles::write("find_sections", 1);
    let mut shell = open_workspace_guest(&files, "sections");
    let mut buffers = FrameBuffers::new();
    draw_until_quiet(&mut shell, &mut buffers);

    search(&mut shell, &mut buffers, "alpha");
    read_unseen(&mut shell, &mut buffers);
    assert_eq!(
        (read_counter(&shell), read_line(&shell, "Presses ")),
        ("1/1+".to_owned(), "Presses 0".to_owned())
    );
    let find = shell.view(0).solver().page_find().unwrap();
    assert!(!find.closed_headers().is_empty() && !find.closed_headers().contains(&SECTIONS_LOCK));
    step(&mut shell, &mut buffers, 1);
    draw_until_quiet(&mut shell, &mut buffers);
    assert_in_sight(&shell);
    assert_eq!(read_active_text(&shell), "alpha under the row");
    assert_eq!(read_line(&shell, "Presses "), "Presses 1");

    search(&mut shell, &mut buffers, "beta");
    for (counter, active) in [("1/2+", "beta one"), ("2/2+", "beta two")] {
        read_unseen(&mut shell, &mut buffers);
        step(&mut shell, &mut buffers, 1);
        draw_until_quiet(&mut shell, &mut buffers);
        assert_in_sight(&shell);
        assert_eq!(read_active_text(&shell), active);
        read_unseen(&mut shell, &mut buffers);
        assert_eq!(read_counter(&shell), counter);
    }
    search(&mut shell, &mut buffers, "delta 2");
    read_unseen(&mut shell, &mut buffers);
    step(&mut shell, &mut buffers, 1);
    draw_until_quiet(&mut shell, &mut buffers);
    assert_in_sight(&shell);
    assert_eq!(read_active_text(&shell), "delta 2");
    assert_eq!(read_line(&shell, "Presses "), "Presses 4");

    search(&mut shell, &mut buffers, "beta one");
    read_unseen(&mut shell, &mut buffers);
    step(&mut shell, &mut buffers, 1);
    shell.view_mut(0).input.pending_click = Some(SECTIONS_LOCK);
    for _ in 0..2 {
        draw_until_quiet(&mut shell, &mut buffers);
        assert_eq!(read_line(&shell, "Presses "), "Presses 5");
        assert_eq!(shell.view(0).solver().active_match(), None);
    }
}

// Catches a match without a mark or with one at another place, whether its text is on screen, in a closed section, or in
// a row outside the frame, a list that fills the bar of the page around it, and marks that stay at their old places
// after the window gets smaller
#[test]
fn the_marks_on_the_scrollbars_lie_at_the_matches() {
    let files = GuestFiles::write("find_marks", 1);
    let mut shell = open_workspace_guest(&files, "sections");
    let mut buffers = FrameBuffers::new();
    draw_until_quiet(&mut shell, &mut buffers);
    search(&mut shell, &mut buffers, "row");
    read_unseen(&mut shell, &mut buffers);

    let list_box = find_view_element(shell.view(0), SECTIONS_BOX);
    let frame = buffers.draw(&mut shell);
    let marks = read_marks(&shell, &buffers.primitives[..frame.primitive_count], list_box);
    let end = shell.view(0).solver().scroll_containers()[1].content[VERTICAL];
    let [first, last] = [marks[0][0], marks[marks.len() - 1][1]];
    assert!(first < 60 && last > end - 60, "{marks:?} of {end}");

    let frame = buffers.draw_at(&mut shell, 1280, 300);
    let solver = shell.view(0).solver();
    let header = find_view_element(shell.view(0), SECTIONS_WRAPPED);
    let marks = read_marks(&shell, &buffers.primitives[..frame.primitive_count], 0);
    assert_eq!(marks.len(), 2, "{marks:?}");
    for (index, [top, bottom]) in iter::zip([header, list_box], marks) {
        let rect = solver.node_rect(index);
        let y = rect.y - solver.node_rect(0).y + shell.view(0).read_root_scroll();
        assert!(y <= top && bottom <= y + rect.h, "{index}");
    }
}

fn click_and_draw(shell: &mut Shell, buffers: &mut FrameBuffers, id: u64) {
    click_view_element(shell, buffers, id);
    draw_until_quiet(shell, buffers);
}

fn read_line(shell: &Shell, name: &str) -> String {
    let solver = shell.view(0).solver();
    let mut texts = (0..solver.elements().len()).map(|index| solver.element_text(index));
    texts.find(|text| text.starts_with(name)).unwrap().to_owned()
}

fn draw_until_quiet(shell: &mut Shell, buffers: &mut FrameBuffers) {
    for _ in 0..4 {
        buffers.draw(shell);
        while wait_for_arrivals(shell) {
            buffers.draw(shell);
        }
    }
}

// The clock goes past the rest between two readings, so the one of the frame on screen starts at once
fn read_unseen(shell: &mut Shell, buffers: &mut FrameBuffers) {
    advance_shell_clock(shell, Duration::from_secs(3600));
    draw_until_quiet(shell, buffers);
}

fn read_marks(shell: &Shell, drawn: &[GpuPrimitive], container: usize) -> Vec<[i32; 2]> {
    let solver = shell.view(0).solver();
    let band = solver.calculate_scroll_band(container, VERTICAL, shell.scale_permille());
    let records = solver.scroll_containers();
    let record = records
        .iter()
        .find(|record| record.index as usize == container)
        .unwrap();
    let to_content = |y: f32| (y as i32 - band.min_y) * record.content[VERTICAL] / (band.max_y - band.min_y);
    let clip = solver.node_clip(container).pack_min();
    (drawn.iter())
        .filter(|primitive| primitive.bg_color == MATCH_COLOR && primitive.clip_min_xy == clip)
        .map(|primitive| [primitive.pos[1], primitive.pos[1] + primitive.size[1]].map(to_content))
        .collect()
}

fn build_line(parent_index: u32, width: u16, text: &str) -> UiElement {
    UiElement {
        parent_index,
        width,
        height: 20,
        text_len: text.len() as u32,
        text_color: 0xFFFF_FFFF,
        font_size: 16,
        ..UiElement::default()
    }
}

fn open_elements(name: &str, elements: &[UiElement], text: &str) -> (Shell, FrameBuffers) {
    let files = GuestFiles::write(name, 1);
    fs::write(&files.paths[0], build_filled_field_image(elements, text, "my row")).unwrap();
    let mut shell = Shell::new(View::open_file(&files.paths[0], ROOT_ROUTE, &build_idle_client()).unwrap());
    shell.render_opening_frame(1280, 800);
    let mut buffers = FrameBuffers::new();
    buffers.draw(&mut shell);
    (shell, buffers)
}

fn open_text(name: &str, text: &str) -> (Shell, FrameBuffers) {
    let dir = TempDir::create(name);
    let path = dir.path.join("page.md");
    fs::write(&path, text).unwrap();
    let mut shell = open_document(&path);
    let mut buffers = FrameBuffers::new();
    wait_until(&mut shell, &mut buffers, 0, "the page", |text| {
        text.contains("some words")
    });
    (shell, buffers)
}

fn search(shell: &mut Shell, buffers: &mut FrameBuffers, query: &str) {
    let open = shell.find_action_id(ShellAction::Find).unwrap();
    shell.apply_shell_action(open, 1280, 800);
    replace_focused_text(shell, query);
    buffers.draw(shell);
}

fn step(shell: &mut Shell, buffers: &mut FrameBuffers, steps: isize) {
    let is_backward = steps < 0;
    let id = shell.find_action_id(ShellAction::StepFind { is_backward }).unwrap();
    shell.apply_shell_action(id, 1280, 800);
    buffers.draw(shell);
}

// The middle of the arrow after the counter, which has the id of a disabled button while there is no match
fn find_arrow(shell: &Shell) -> [i32; 2] {
    let solver = &shell.shell_solver;
    let counter = find_shell_index(shell, item_id(FIND_COUNT_ID_NAME, 0)).unwrap();
    let ids = [item_id(FIND_PREVIOUS_ID_NAME, 0), DISABLED_ID];
    let arrow = (counter..solver.elements().len()).find(|&index| ids.contains(&solver.elements()[index].id));
    let rect = solver.node_rect(arrow.unwrap());
    [rect.x + rect.w / 2, rect.y + rect.h / 2]
}

fn read_counter(shell: &Shell) -> String {
    let counter = find_shell_index(shell, item_id(FIND_COUNT_ID_NAME, 0)).unwrap();
    shell.shell_solver.element_text(counter).to_owned()
}

fn read_active_text(shell: &Shell) -> &str {
    let solver = shell.view(0).solver();
    solver.element_text(solver.active_match().unwrap().start.element_index)
}

fn assert_in_sight(shell: &Shell) {
    let find = shell.view(0).solver().page_find().unwrap();
    let shown = find.shown_rect().expect("the active match is drawn");
    assert!(shown.width() > 20 && shown.height() > 10);
}
