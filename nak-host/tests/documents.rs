//! Markdown files opened with the real binary of nak, judged by the texts of the page that `--screenshot` draws, and the
//! refusal of an app that the public key of the viewer signed.
#![allow(
    clippy::unwrap_used,
    clippy::panic,
    reason = "a panic of a helper of the test fails the test with its message"
)]

use std::fs::{self, File};
use std::net::TcpListener;
use std::path::Path;

use screenshot::{PUBLISHER_SEED, TestFolder, pack_guest};

#[allow(dead_code, reason = "each test file reads some of the fields of a page")]
mod screenshot;

const VIEWER_SEED: &[u8; 32] = include_bytes!("../../nak-pack/viewer/viewer.seed");
const MAX_FILE_BYTES: u64 = 16 * 1024 * 1024;
const PICTURE_SIDE: usize = 40;
const RED: [u8; 3] = [255, 0, 0];
const GREEN: [u8; 3] = [0, 255, 0];
const BLUE: [u8; 3] = [0, 0, 255];
const HTML_PAGE: &str = "\
<p align=\"center\"><img src=\"red.png\" width=\"80\"></p>

<p align=\"center\">
  <a href=\"https://example.org/\"><img src=\"https://example.org/badge.svg?a=1&b=2\" width=\"60\" alt=\"a badge\" /></a>
  &nbsp;&nbsp;
  <img src=\"https://example.org/logo.svg\" alt=\"a logo\" />&emsp;
</p>

<h1 align=\"center\">Title</h1>

<p align=\"center\">
  A <strong>bold</strong> word and <code>code</code>
</p>

<br />

| Path&nbsp;&nbsp; | Meaning |
| :--- | :--- |
| [`one`](https://example.org/one) | first |
";

// Catches an explicit Markdown path that opens the app of its folder, a name with a space, a `%`, a `#` or Greek letters
// that does not reach its file, a path typed in another case that does not open on Windows, and a byte order mark that
// draws
#[test]
fn a_markdown_file_beside_an_app_draws_its_text_whatever_characters_its_name_holds() {
    let folder = TestFolder::create("documents-names");
    fs::write(folder.path.join("index.nak"), pack_guest("hello", &PUBLISHER_SEED)).unwrap();
    for name in ["my notes.md", "100%25 #1?.md", "Σημειώσεις.markdown"] {
        let name = if cfg!(windows) {
            name.replace('?', "")
        } else {
            name.to_owned()
        };
        let text = format!("The text of {name}");
        fs::write(folder.path.join(&name), format!("\u{FEFF}# Notes\n\n{text}\n")).unwrap();
        let Some(page) = folder.draw(&name) else {
            return;
        };
        assert_eq!(page.unwrap().text, format!("Notes\n{text}"));
    }
    if cfg!(windows) {
        let page = folder.draw("MY NOTES.MD").unwrap();
        assert_eq!(page.unwrap().text, "Notes\nThe text of my notes.md");
    }
}

// Catches local images beside the page (including spaces or subfolders) failing to render, and images outside the open
// folder or on a remote server being loaded instead of showing their alt text.
#[test]
fn the_pictures_of_the_folder_draw_and_the_others_show_their_text() {
    let folder = TestFolder::create("documents-pictures");
    let guide = folder.path.join("guide");
    fs::create_dir_all(guide.join("img")).unwrap();
    write_picture(&guide.join("red one.png"), RED);
    write_picture(&guide.join("img").join("blue.png"), BLUE);
    write_picture(&folder.path.join("outside.png"), GREEN);
    let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
    listener.set_nonblocking(true).unwrap();
    let port = listener.local_addr().unwrap().port();
    let source = format!(
        "![a](<red one.png>)![b](./img/blue.png)![outside](../outside.png)![remote](http://127.0.0.1:{port}/c.png)"
    );
    fs::write(guide.join("a.md"), source).unwrap();
    let Some(page) = folder.draw("guide/a.md") else {
        return;
    };
    let page = page.unwrap();
    for color in [RED, BLUE] {
        let count = page.pixels.iter().filter(|&&pixel| pixel == color).count();
        assert!(count >= PICTURE_SIDE * PICTURE_SIDE / 2, "{color:?} on {count} pixels");
    }
    assert!(!page.pixels.contains(&GREEN));
    assert_eq!(page.text, "outside\nremote");
    assert!(listener.accept().is_err());
}

// Catches HTML tags, attributes or entities of a page that reach its text, a text between tags that does not draw, and a
// sized `<img>` that draws at another size
#[test]
fn a_page_with_html_draws_its_text_without_the_tags() {
    let folder = TestFolder::create("documents-html");
    write_picture(&folder.path.join("red.png"), RED);
    fs::write(folder.path.join("page.md"), HTML_PAGE).unwrap();
    let Some(page) = folder.draw_with("page.md", &["--size", "640x800"]) else {
        return;
    };
    let page = page.unwrap();
    for word in ["Title", "bold", "code", "Meaning"] {
        assert!(page.text.contains(word), "{word} in {}", page.text);
    }
    for mark in [
        "</", "<p", "<h1", "<a ", "<img", "<br", "align=", "src=", "&nbsp;", "&emsp;",
    ] {
        assert!(!page.text.contains(mark), "{mark} in {}", page.text);
    }
    let count = page.pixels.iter().filter(|&&pixel| pixel == RED).count();
    assert!((75 * 75..=80 * 80).contains(&count), "{count}");
}

// Catches a folder of pages opening as an app catalog, opening the wrong first page or missing its menu, and pages
// overriding apps when no `SUMMARY.md` or `index.md` is present.
#[test]
fn a_folder_opens_its_book_its_pages_or_its_apps() {
    let folder = TestFolder::create("documents-folder");
    let book = folder.path.join("book").join("src");
    let notes = folder.path.join("notes");
    let apps = folder.path.join("apps");
    for path in [&book, &notes.join("guide"), &apps] {
        fs::create_dir_all(path).unwrap();
    }
    let summary = "# Summary\n\n[Title](title-page.md)\n\n- [One](ch01-00.md)\n  - [Inner](ch01-01.md)\n";
    fs::write(book.join("SUMMARY.md"), summary).unwrap();
    fs::write(book.join("title-page.md"), "the title page").unwrap();
    fs::write(notes.join("README.md"), "# Notes\n\nthe notes").unwrap();
    fs::write(notes.join("guide").join("my steps.md"), "# Steps").unwrap();
    fs::write(apps.join("hello.nak"), pack_guest("hello", &PUBLISHER_SEED)).unwrap();
    fs::write(apps.join("notes.md"), "# Notes").unwrap();
    for (name, texts) in [
        ("book/src", ["Title", "the title page"]),
        ("notes", ["Steps", "the notes"]),
    ] {
        let Some(page) = folder.draw(name) else {
            return;
        };
        let page = page.unwrap().text;
        assert!(texts.iter().all(|text| page.contains(text)), "{page}");
    }
    let list = folder.draw("apps").unwrap().unwrap().text;
    assert!(list.contains("Hello") && list.contains("Notes"), "{list}");
}

// Catches a book folder failing to open its pages or leaving includes unexpanded from the book root, src, or a single
// chapter.
#[test]
fn book_expands_includes_from_root_src_and_chapter() {
    let folder = TestFolder::create("documents-book");
    let listing = "/* ANCHOR: start */\nlet a = 1;\n/* ANCHOR_END: start */\nlet b = 2;\n";
    for (name, toml, src) in [
        ("book", "", "src"),
        ("other", "[book]\nsrc = \"chapters\"\n", "chapters"),
    ] {
        let book = folder.path.join(name);
        fs::create_dir_all(book.join(src)).unwrap();
        fs::write(book.join("book.toml"), toml).unwrap();
        fs::write(book.join("main.rs"), listing).unwrap();
        fs::write(book.join("README.md"), "the root").unwrap();
        fs::write(book.join(src).join("SUMMARY.md"), "- [One](one.md)\n").unwrap();
        let page = "the page\n\n```rust\n{{#include ../main.rs:start}}\n```\n";
        fs::write(book.join(src).join("one.md"), page).unwrap();
    }
    for address in ["book", "book/src", "book/src/one.md", "other"] {
        let Some(page) = folder.draw(address) else {
            return;
        };
        let text = page.unwrap().text;
        assert!(
            text.contains("the page") && text.contains("let a = 1;"),
            "{address} {text}"
        );
        assert!(!text.contains("let b") && !text.contains("{{#"), "{address} {text}");
    }
}

// Catches a file that does not show and gives no reason or another one, and one that does not show after it is put right
#[test]
fn a_file_that_does_not_show_names_its_reason_and_shows_once_it_is_put_right() {
    let folder = TestFolder::create("documents-errors");
    let path = folder.path.join("notes.md");
    let Some(missing) = folder.draw("notes.md") else {
        return;
    };
    let error = missing.err().unwrap();
    assert!(
        error.contains("notes.md") && error.contains("failed to read file"),
        "{error}"
    );
    fs::write(&path, b"caf\xE9").unwrap();
    let Some(invalid) = folder.draw("notes.md") else {
        return;
    };
    let text = invalid.unwrap().text;
    assert!(text.contains("UTF-8"), "{text}");
    let draw_text = || folder.draw("notes.md").unwrap().unwrap().text;
    // A file at the limit that is all line ends is the most lines a page holds
    fs::write(&path, "\n".repeat(MAX_FILE_BYTES as usize - 3) + "end").unwrap();
    assert!(draw_text().ends_with("\nend"));
    File::create(&path).unwrap().set_len(MAX_FILE_BYTES + 1).unwrap();
    let text = draw_text();
    assert!(text.contains("16 MB"), "{text}");
    fs::write(&path, "put right").unwrap();
    assert_eq!(draw_text(), "put right");
}

// Catches an app of the disk that passes as the viewer, since anyone signs with the seed of the repository, and a folder
// that runs or lists it
#[test]
fn an_app_signed_with_the_public_key_of_the_viewer_does_not_open() {
    let folder = TestFolder::create("documents-key");
    let image = pack_guest("hello", VIEWER_SEED);
    fs::write(folder.path.join("index.nak"), &image).unwrap();
    fs::write(folder.path.join("viewer-signed.nak"), &image).unwrap();
    let Some(file) = folder.draw("viewer-signed.nak") else {
        return;
    };
    let error = file.err().unwrap();
    assert!(
        error.contains("its key is the public key of the viewer inside nak"),
        "{error}"
    );
    let Some(page) = folder.draw(".") else {
        return;
    };
    let text = page.unwrap().text;
    assert!(
        !text.contains("hello from nak") && !text.contains("viewer-signed"),
        "{text}"
    );
}

fn write_picture(path: &Path, color: [u8; 3]) {
    let side = PICTURE_SIDE as u32;
    let mut encoder = png::Encoder::new(File::create(path).unwrap(), side, side);
    encoder.set_color(png::ColorType::Rgb);
    let mut writer = encoder.write_header().unwrap();
    writer
        .write_image_data(&color.repeat(PICTURE_SIDE * PICTURE_SIDE))
        .unwrap();
}
