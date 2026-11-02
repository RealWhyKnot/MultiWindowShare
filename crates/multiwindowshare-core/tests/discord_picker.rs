use multiwindowshare_core::discord_picker::lists_window;

#[test]
fn lists_plain_and_app_windows() {
    for style in [0, 0x0004_0000, 0x0005_0100] {
        assert!(lists_window(style));
    }
}

#[test]
fn skips_no_activate_tool_and_transparent_windows() {
    for style in [0x0800_0000, 0x0804_0000, 0x80, 0x20] {
        assert!(!lists_window(style));
    }
}
