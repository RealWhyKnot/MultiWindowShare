#[must_use]
pub fn is_likely_virtual_sink(name: &str) -> bool {
    let normalized = name.to_lowercase();
    [
        "vb-audio",
        "cable input",
        "voicemeeter",
        "virtual audio cable",
        "virtual cable",
        "vaio",
        "virtual audio device",
    ]
    .iter()
    .any(|marker| normalized.contains(marker))
}
