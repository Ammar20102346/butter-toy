use std::fs;
use std::path::PathBuf;
use std::process::Command;

fn bin() -> &'static str {
    env!("CARGO_BIN_EXE_butter-toy")
}

fn tmp_path(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "butter-toy-cli-{name}-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    fs::create_dir_all(&dir).unwrap();
    dir
}

#[test]
fn help_and_version() {
    let out = Command::new(bin()).arg("--help").output().unwrap();
    assert!(out.status.success());
    let text = String::from_utf8_lossy(&out.stdout);
    assert!(text.contains("butter-toy toggle"));
    assert!(text.contains("--mode"));
    assert!(text.contains("--skin"));

    let out = Command::new(bin()).arg("--version").output().unwrap();
    assert!(out.status.success());
    assert!(String::from_utf8_lossy(&out.stdout).contains(env!("CARGO_PKG_VERSION")));
}

#[test]
fn unknown_command_fails_cleanly() {
    let out = Command::new(bin()).arg("definitely-not-a-command").output().unwrap();
    assert!(!out.status.success());
    assert!(String::from_utf8_lossy(&out.stderr).contains("unknown command"));
}

#[test]
fn status_without_instance_reports_not_running() {
    let dir = tmp_path("status");
    let out = Command::new(bin())
        .arg("status")
        .env("BUTTER_TOY_SOCKET", dir.join("missing.sock"))
        .output()
        .unwrap();
    assert!(!out.status.success());
    assert!(String::from_utf8_lossy(&out.stderr).contains("not running"));
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn preview_renders_png_for_every_skin_and_some_states() {
    let dir = tmp_path("preview");
    for skin in ["classic", "minimal", "melty"] {
        for state in ["idle", "press", "drag", "fly", "rest", "happy", "menu"] {
            let out_path = dir.join(format!("{skin}-{state}.png"));
            let output = Command::new(bin())
                .args(["preview", "--skin", skin, "--state", state, "--out"])
                .arg(&out_path)
                .output()
                .unwrap();
            assert!(
                output.status.success(),
                "preview {skin}/{state} failed: {}",
                String::from_utf8_lossy(&output.stderr)
            );
            let bytes = fs::read(&out_path).unwrap();
            assert!(bytes.len() > 4000, "{skin}/{state} PNG suspiciously small");
            assert_eq!(&bytes[..8], b"\x89PNG\r\n\x1a\n");
            // IHDR width/height are big-endian u32 at offsets 16 and 20.
            let w = u32::from_be_bytes(bytes[16..20].try_into().unwrap());
            let h = u32::from_be_bytes(bytes[20..24].try_into().unwrap());
            assert_eq!((w, h), (720, 720), "{skin}/{state} unexpected dimensions");
        }
    }
    fs::remove_dir_all(dir).unwrap();
}
