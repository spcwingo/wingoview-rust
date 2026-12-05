//! Headless smoke test for the GUI viewer.
//!
//! Launches the binary on a virtual display, requires the process to stay alive,
//! and waits for a `FreeView` window to appear. Uses `xvfb-run` when available;
//! otherwise it runs against `FREEVIEW_GUI_SMOKE_DISPLAY` if that is set. When
//! neither is available the test skips, so an ordinary desktop session never has
//! a window opened on it.

#![cfg(unix)]

use std::env;
use std::process::{Command, Stdio};

fn tool_available(name: &str) -> bool {
    Command::new("sh")
        .args(["-c", &format!("command -v {name}")])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|status| status.success())
}

/// Runs the viewer from `$1` with the image in `$2` and watches for its window.
const SCRIPT: &str = r#"
"$1" "$2" >/dev/null 2>&1 &
pid=$!
trap 'kill "$pid" 2>/dev/null' EXIT
if ! command -v xdotool >/dev/null 2>&1; then
    sleep 3
    kill -0 "$pid" 2>/dev/null
    exit $?
fi
i=0
while [ "$i" -lt 40 ]; do
    sleep 0.25
    if xdotool search --pid "$pid" --name '^FreeView$' >/dev/null 2>&1; then
        exit 0
    fi
    if ! kill -0 "$pid" 2>/dev/null; then
        echo "viewer exited before a window appeared" >&2
        exit 4
    fi
    i=$((i + 1))
done
echo "no FreeView window appeared within 10s" >&2
exit 3
"#;

#[test]
fn gui_opens_a_window_for_an_image() {
    let executable = env!("CARGO_BIN_EXE_freeview");
    let fixture = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/plain.png");
    assert!(
        std::path::Path::new(fixture).is_file(),
        "missing fixture {fixture}"
    );

    let mut command = if tool_available("xvfb-run") {
        let mut command = Command::new("xvfb-run");
        command.args(["-a", "sh", "-c", SCRIPT, "sh", executable, fixture]);
        command
    } else if let Some(display) = env::var_os("FREEVIEW_GUI_SMOKE_DISPLAY") {
        let mut command = Command::new("sh");
        command
            .args(["-c", SCRIPT, "sh", executable, fixture])
            .env("DISPLAY", display);
        command
    } else {
        eprintln!("skipping GUI smoke test: install xvfb-run or set FREEVIEW_GUI_SMOKE_DISPLAY");
        return;
    };

    let output = command.output().expect("run the GUI smoke test");
    assert!(
        output.status.success(),
        "GUI smoke test failed with {:?}\nstdout: {}\nstderr: {}",
        output.status.code(),
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr),
    );
}
