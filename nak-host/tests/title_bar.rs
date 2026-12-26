//! The title bar of the real window of nak on Windows, read from the DWM.
#![cfg(windows)]
#![allow(
    clippy::expect_used,
    reason = "a panic of a helper of the test fails the test with its message"
)]

use std::env;
use std::fs;
use std::path::Path;
use std::process::{self, Command, Stdio};
use std::ptr;
use std::thread;
use std::time::{Duration, Instant};

use windows_sys::Win32::Foundation::HWND;
use windows_sys::Win32::Graphics::Dwm::{DWMWA_USE_IMMERSIVE_DARK_MODE, DwmGetWindowAttribute};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    PostMessageW, SendMessageW, WM_CLOSE, WM_MOUSEMOVE, WM_SETTINGCHANGE,
};
use windows_sys::core::BOOL;

use win_input::find_window;

#[allow(dead_code, reason = "each test file sends some of the inputs")]
mod win_input;

const NAK: &str = env!("CARGO_BIN_EXE_nak");
const WAIT: Duration = Duration::from_secs(10);
const POLL_WAIT: Duration = Duration::from_millis(20);

// Catches a title bar in the colors of Windows over a window in another theme, at the start, after another window of nak
// picked a theme, and after a change of a Windows setting, where winit gives the title bar back to the system
#[test]
#[ignore = "opens a window of nak for a second"]
fn the_title_bar_has_the_theme_of_nak_whatever_the_one_of_windows_is() {
    let data_dir = env::temp_dir().join(format!("nak-title-bar-{}", process::id()));
    fs::create_dir_all(&data_dir).expect("the data folder");
    write_theme(&data_dir, "light");
    // A nak with the e2e-test feature and a status log ends at the end of its stdin, which closes when this process ends
    let mut child = Command::new(NAK)
        .env("NAK_DATA_DIR", &data_dir)
        .env("NAK_E2E_STATUS_LOG", data_dir.join("status.log"))
        .stdin(Stdio::piped())
        .spawn()
        .expect("nak runs");
    let window = wait_for(|| find_window(child.id()));

    for (theme, is_dark) in [("light", false), ("slate", true), ("light", false)] {
        write_theme(&data_dir, theme);
        // The pointer enters the window, which reads the settings that another window of nak wrote
        send(window, WM_MOUSEMOVE);
        wait_for(|| (is_title_bar_dark(window) == is_dark).then_some(()));
        send(window, WM_SETTINGCHANGE);
        assert_eq!(is_title_bar_dark(window), is_dark, "{theme}");
    }
    // @SAFETY The window handle comes from EnumWindows, and WM_CLOSE has no pointer in its parameters
    unsafe { PostMessageW(window, WM_CLOSE, 0, 0) };
    let status = child.wait().expect("nak exits");
    let _ = fs::remove_dir_all(&data_dir);
    assert!(status.success());
}

fn write_theme(data_dir: &Path, theme: &str) {
    fs::write(data_dir.join("settings.cfg"), format!("theme={theme}\n")).expect("the settings");
}

fn send(window: HWND, message: u32) {
    // @SAFETY The window handle comes from EnumWindows, and the messages sent here take 0 for each pointer they can have
    unsafe { SendMessageW(window, message, 0, 0) };
}

fn is_title_bar_dark(window: HWND) -> bool {
    let mut is_dark = BOOL::from(false);
    // @SAFETY The window handle comes from EnumWindows and the call writes one BOOL into a local
    let status = unsafe {
        DwmGetWindowAttribute(
            window,
            DWMWA_USE_IMMERSIVE_DARK_MODE as u32,
            ptr::from_mut(&mut is_dark).cast(),
            size_of::<BOOL>() as u32,
        )
    };
    assert_eq!(status, 0, "the DWM does not give the theme of the title bar");
    is_dark != 0
}

fn wait_for<T>(mut find: impl FnMut() -> Option<T>) -> T {
    let started = Instant::now();
    loop {
        if let Some(found) = find() {
            return found;
        }
        assert!(started.elapsed() < WAIT, "nak did not get there");
        thread::sleep(POLL_WAIT);
    }
}
