use super::documents::{open_document, wait_until};
use super::*;
use crate::shell::ui::FIND_COUNT_ID_NAME;

const FIELD: u64 = id("find_test_field");
const APP_SEARCH: u64 = id("search");
const APP_NOTE: u64 = id("note");
const APP_TOGGLE: u64 = id("toggle");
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

// Catches a frame with new text above the active match that moves to an equal paragraph under another heading, a step
// that goes on from the old place, and a first step that skips the match of a text that arrived after its word was typed
#[test]
fn a_frame_with_text_above_the_active_match_keeps_it() {
    let filler = format!("{FILLER}\n\n").repeat(8);
    let long = filler.repeat(9);
    let text = format!(
        "<details><summary>More</summary>\n\nword word\n\n</details>\n\n<details><summary>Rest</summary>\n\n{long}late late\n\n</details>\n\n{filler}# One\n\nword\n\n# Two\n\nword\n\n{filler}"
    );
    let (mut shell, mut buffers) = open_text("shell-find-frame", &text);
    search(&mut shell, &mut buffers, "word");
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
    let shift = |counter: &str| {
        let (active, count) = counter.split_once('/').unwrap();
        [active, count].map(|number| number.parse::<usize>().unwrap() + 2)
    };
    let [active, count] = shift(&before);
    assert_eq!(read_counter(&shell), format!("{active}/{count}"));
    step(&mut shell, &mut buffers, 1);
    assert_eq!(read_active_text(&shell), FILLER);

    search(&mut shell, &mut buffers, "late");
    assert_eq!(read_counter(&shell), "No results");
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
