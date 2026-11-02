use multiwindowshare_core::window_filter::{WindowProperties, includes};

fn window(extended_style: u32, client_width: i32, client_height: i32) -> WindowProperties {
    WindowProperties {
        extended_style,
        is_shell: false,
        is_minimized: false,
        client_width,
        client_height,
    }
}

#[test]
fn keeps_ordinary_app_windows() {
    for (style, width, height) in [
        (0x0005_0100, 560, 460),
        (0x0000_0100, 1278, 538),
        (0x0028_0100, 1280, 680),
        (0x0020_0100, 1280, 680),
    ] {
        assert!(includes(&window(style, width, height)));
    }
}

#[test]
fn drops_pixel_sized_helper_windows() {
    assert!(!includes(&window(0x0808_0028, 1, 1)));
}

#[test]
fn drops_the_shell_window() {
    assert!(!includes(&WindowProperties {
        is_shell: true,
        ..window(0x0020_0080, 1280, 720)
    }));
}

#[test]
fn drops_tool_windows() {
    assert!(!includes(&window(0x80, 800, 600)));
}

#[test]
fn keeps_tool_windows_that_claim_a_taskbar_button() {
    assert!(includes(&window(0x0004_00c0, 800, 600)));
}

#[test]
fn keeps_minimized_windows_despite_their_collapsed_client_rect() {
    for (width, height) in [(0, 0), (144, 20)] {
        assert!(includes(&WindowProperties {
            is_minimized: true,
            ..window(0x0005_0100, width, height)
        }));
    }
}

#[test]
fn drops_a_minimized_shell_or_tool_window_anyway() {
    assert!(!includes(&WindowProperties {
        is_minimized: true,
        ..window(0x80, 0, 0)
    }));
    assert!(!includes(&WindowProperties {
        is_minimized: true,
        is_shell: true,
        ..window(0x100, 0, 0)
    }));
}

#[test]
fn applies_the_size_floor_on_both_edges() {
    for (width, height, expected) in [(32, 32, true), (31, 32, false), (32, 31, false)] {
        assert_eq!(includes(&window(0x100, width, height)), expected);
    }
}
