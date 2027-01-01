//! Run the actual application on the main thread required by AppKit.
#[test]
#[ignore = "requires a desktop session and a local shell"]
fn close_background_terminal_keeps_new_tab() {
    run_scene("close-background-tab");
}

#[test]
#[ignore = "requires a desktop session and a local shell"]
fn native_workbench_renders_pages_menus_and_modals() {
    run_scene("ux-smoke");
    run_scene("ux-compact");
}

fn run_scene(scene: &str) {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join(".gpui-validation"), b"").unwrap();
    let status = std::process::Command::new(env!("CARGO_BIN_EXE_TermViAI"))
        .arg("--data-dir")
        .arg(dir.path())
        .args(["--validation-page", scene])
        .status()
        .unwrap();
    assert!(status.success(), "application exited with {status}");
    assert!(dir.path().join(format!("{scene}.ok")).is_file());
}
