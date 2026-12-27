pub const MINIMUM_CLIENT_EDGE: i32 = 32;
const WS_EX_TOOLWINDOW: u32 = 0x80;
const WS_EX_APPWINDOW: u32 = 0x0004_0000;

#[derive(Clone, Copy, Debug)]
pub struct WindowProperties {
    pub extended_style: u32,
    pub is_shell: bool,
    pub is_minimized: bool,
    pub client_width: i32,
    pub client_height: i32,
}

#[must_use]
pub fn includes(window: &WindowProperties) -> bool {
    !window.is_shell
        && (window.extended_style & WS_EX_TOOLWINDOW == 0
            || window.extended_style & WS_EX_APPWINDOW != 0)
        && (window.is_minimized
            || (window.client_width >= MINIMUM_CLIENT_EDGE
                && window.client_height >= MINIMUM_CLIENT_EDGE))
}
