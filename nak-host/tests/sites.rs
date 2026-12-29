//! End-to-end tests packing pages with `nak-pack` and opening them in `nak` from disk and through `nakd`, with a loopback
//! backend and with a certificate of a newer publisher.
#![allow(
    clippy::unwrap_used,
    reason = "a panic of a helper of the test fails the test with its message"
)]

use std::fs;
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};

use ed25519_dalek::{Signer, SigningKey};

use nak_abi::delegation::{
    DelegationParams, DelegationSan, MAX_DELEGATION_CERT_BYTES, MAX_DELEGATION_TBS_BYTES, NO_EXPIRATION_SECS,
    encode_delegation_cert, encode_delegation_tbs,
};
use nakd::{BackendOptions, Reply, Request, Router, Server};

use screenshot::{PUBLISHER_SEED, TestFolder};

#[allow(dead_code, reason = "each test file reads some of the fields of a page")]
mod screenshot;

const PICTURE: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../guests/showcase/assets/photo-6.webp");
const TARGET: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../target/site-e2e");
const SERVER_SEED: [u8; 32] = [9; 32];
/// An extension of the OID 1.2.3.4 with the value `later`.
const UNKNOWN_EXTENSION: [u8; 14] = *b"\x30\x0C\x06\x03\x2A\x03\x04\x04\x05later";

struct Nakd {
    child: Child,
    /// The address it prints, up to the route.
    origin: String,
    key: String,
}

impl Nakd {
    fn start(folder: &Path, args: &[&str]) -> Self {
        let mut child = Command::new(find_binary("nakd"))
            .current_dir(folder)
            .args(["site.nak", "--port", "0"])
            .args(args)
            .stdout(Stdio::piped())
            .stderr(Stdio::inherit())
            .spawn()
            .unwrap();
        let lines = BufReader::new(child.stdout.take().unwrap()).lines();
        let line = lines
            .map_while(Result::ok)
            .find(|line| line.contains("nak://"))
            .unwrap();
        let (origin, key) = line[line.find("nak://").unwrap()..].split_once("/?").unwrap();
        Self {
            child,
            origin: origin.to_owned(),
            key: key.to_owned(),
        }
    }
}

impl Drop for Nakd {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

// Verifies disk/network parity, Unicode/spaced asset paths, backend query rendering, version upgrades, mdBook
// include slicing, and warning line numbers.
#[test]
fn packed_pages_open_from_the_disk_and_from_a_server_beside_a_backend() {
    let folder = TestFolder::create("site");
    let book = folder.path.join("book");
    let pages = book.join("src");
    fs::create_dir_all(pages.join("guide")).unwrap();
    let summary = "- [Home](guide/home.md)\n- [Greek](<Ελληνική σελίδα.md>)\n";
    let home = "\
# Home

the home ![a picture](<../my picture.webp>)

```
{{#include ../../main.rs:shown}}
```

{{#include ../../note.md}}

{{#include ../../gone.rs}}

[nested](nested.md) [gone](gone.md)
";
    let listing = "/* ANCHOR: shown */\nlet one = 1;\nlet two = 2;\n/* ANCHOR_END: shown */\nlet hidden = 3;\n";
    for (name, text) in [
        ("book.toml", ""),
        ("SUMMARY.md", "- [Other](other.md)\n"),
        ("main.rs", listing),
        ("note.md", "a note\n[lost](lost.md)\n"),
    ] {
        fs::write(book.join(name), text).unwrap();
    }
    for (name, text) in [
        ("SUMMARY.md", summary),
        ("guide/home.md", home),
        ("guide/nested.md", "the nested page"),
        ("Ελληνική σελίδα.md", "το κείμενο"),
    ] {
        fs::write(pages.join(name), text).unwrap();
    }
    fs::copy(PICTURE, pages.join("my picture.webp")).unwrap();
    fs::write(folder.path.join("publisher.key"), PUBLISHER_SEED).unwrap();

    build_binaries();
    let pack = |flags: &[&str]| {
        let output = Command::new(find_binary("nak-pack"))
            .current_dir(&folder.path)
            .args(["pack", "book", "--key", "publisher.key", "--out", "site.nak"])
            .args(flags)
            .output()
            .unwrap();
        assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
        String::from_utf8(output.stdout).unwrap()
    };
    let report = pack(&["--app-version", "1", "--name", "site"]);
    let warnings: Vec<&str> = (report.lines().filter(|line| line.starts_with("warning: ")))
        .filter_map(|line| Some(line.split_once("guide/home.md")?.1))
        .collect();
    let places = [":11: `../../gone.rs` ", ":9: lost.md ", ":13: gone.md "];
    assert_eq!(warnings.len(), places.len(), "{report}");
    for (warning, place) in warnings.iter().zip(places) {
        assert!(warning.starts_with(place), "{warning}");
    }
    let packed = fs::read(folder.path.join("site.nak")).unwrap();
    let holds = |text: &str| packed.windows(text.len()).any(|bytes| bytes == text.as_bytes());
    assert!(holds("let two = 2;") && !holds("let hidden"));

    let router = Router::new().query("/posts", |request: &Request| {
        let page = request.query_param("page").unwrap_or_default();
        Ok(Reply::text(format!("# Posts\n\npage **{page}**")))
    });
    let backend = Server::start_backend(&BackendOptions::new("127.0.0.1:0"), router).unwrap();
    let upstream = format!("127.0.0.1:{}", backend.port());
    let args = ["--key", "publisher.key", "--upstream", &upstream];
    let nakd = Nakd::start(&folder.path, &args);
    let draw = |route: &str| folder.draw(&format!("{}{route}", nakd.origin));

    let Some(disk) = folder.draw("site.nak") else {
        return;
    };
    let disk = disk.unwrap();
    let served = draw(&format!("/?{}", nakd.key)).unwrap().unwrap();
    assert!(
        ["the home", "let one = 1;", "a note"]
            .iter()
            .all(|text| disk.text.contains(text))
            && !disk.text.contains("a picture"),
        "{}",
        disk.text
    );
    assert!(
        disk.text == served.text && disk.pixels == served.pixels,
        "{}",
        served.text
    );
    for (route, texts) in [
        ("/guide/nested.md", &["the nested page"][..]),
        ("/Ελληνική%20σελίδα.md", &["το κείμενο"]),
        ("/posts?page=2", &["Posts", "page ", "2"]),
    ] {
        let page = draw(route).unwrap().unwrap().text;
        let has_marks = page.contains("# Posts") || page.contains("**2**");
        assert!(
            texts.iter().all(|text| page.contains(text)) && !has_marks,
            "{route}: {page}"
        );
    }

    fs::write(pages.join("guide/home.md"), "the second home").unwrap();
    pack(&["--app-version", "2"]);
    drop(nakd);
    let nakd = Nakd::start(&folder.path, &args);
    let page = folder
        .draw(&format!("{}/?{}", nakd.origin, nakd.key))
        .unwrap()
        .unwrap()
        .text;
    assert!(page.contains("the second home"), "{page}");
}

// Catches a nak that refuses the certificate of a newer publisher for an extension it does not know, and a nakd that
// does not start with it
#[test]
fn an_app_opens_from_a_server_whose_certificate_has_an_unknown_extension() {
    let folder = TestFolder::create("unknown-extension");
    build_binaries();
    fs::create_dir(folder.path.join("pages")).unwrap();
    fs::write(folder.path.join("pages/index.md"), "the page of the server").unwrap();
    fs::write(folder.path.join("publisher.key"), PUBLISHER_SEED).unwrap();
    fs::write(folder.path.join("server.key"), SERVER_SEED).unwrap();
    fs::write(folder.path.join("server.der"), build_extended_delegation()).unwrap();
    let packed = Command::new(find_binary("nak-pack"))
        .current_dir(&folder.path)
        .args(["pack", "pages", "--key", "publisher.key", "--out", "site.nak"])
        .output()
        .unwrap();
    assert!(packed.status.success(), "{}", String::from_utf8_lossy(&packed.stderr));

    let nakd = Nakd::start(
        &folder.path,
        &["--delegation", "server.der", "--server-key", "server.key"],
    );
    let Some(page) = folder.draw(&format!("{}/?{}", nakd.origin, nakd.key)) else {
        return;
    };
    let page = page.unwrap().text;
    assert!(page.contains("the page of the server"), "{page}");
}

fn build_extended_delegation() -> Vec<u8> {
    let publisher = SigningKey::from_bytes(&PUBLISHER_SEED);
    let params = DelegationParams {
        serial: 1,
        not_before: 0,
        not_after: NO_EXPIRATION_SECS,
        publisher_pubkey: publisher.verifying_key().to_bytes(),
        server_pubkey: SigningKey::from_bytes(&SERVER_SEED).verifying_key().to_bytes(),
        sans: &[DelegationSan::Ipv4([127, 0, 0, 1])],
        key_chain: None,
        extra_extensions: &UNKNOWN_EXTENSION,
    };
    let mut tbs = [0; MAX_DELEGATION_TBS_BYTES];
    let len = encode_delegation_tbs(&params, &mut tbs).unwrap();
    let signature = publisher.sign(&tbs[..len]).to_bytes();
    let mut cert = [0; MAX_DELEGATION_CERT_BYTES];
    let len = encode_delegation_cert(&tbs[..len], &signature, &mut cert).unwrap();
    cert[..len].to_vec()
}

// One build for each, since a build of both picks other features of their crates and `nak-pack` builds again
fn build_binaries() {
    for package in ["nak-pack", "nakd"] {
        let build = Command::new(env!("CARGO"))
            .current_dir(env!("CARGO_MANIFEST_DIR"))
            .args(["build", "--offline", "-p", package, "--target-dir", TARGET])
            .env("CARGO_PROFILE_DEV_DEBUG", "0")
            .status();
        assert!(build.unwrap().success(), "the build of {package} failed");
    }
}

fn find_binary(name: &str) -> PathBuf {
    Path::new(TARGET)
        .join("debug")
        .join(name)
        .with_extension(std::env::consts::EXE_EXTENSION)
}
