use multiwindowshare_core::virtual_sink::is_likely_virtual_sink;

#[test]
fn recognises_virtual_sinks() {
    for name in [
        "CABLE Input (VB-Audio Virtual Cable)",
        "VoiceMeeter Input (VB-Audio VoiceMeeter VAIO)",
        "Line 1 (Virtual Audio Cable)",
        "MWS SILENT SINK - DO NOT ROUTE (VB-Audio Virtual Cable B)",
    ] {
        assert!(is_likely_virtual_sink(name));
    }
}

#[test]
fn rejects_real_playback_devices() {
    for name in [
        "Speakers (Realtek(R) Audio)",
        "Headphones (2- HyperX Cloud II)",
        "LG HDR 4K (NVIDIA High Definition Audio)",
        "",
        "   ",
    ] {
        assert!(!is_likely_virtual_sink(name));
    }
}
