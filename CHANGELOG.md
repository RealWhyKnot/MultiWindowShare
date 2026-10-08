# Changelog

## Unreleased

---

## v2026.10.8.0 - 2026-10-08

### Added
- **ui:** Show the version and a Check for updates link under Start (1f0b41b)
- **updates:** Check for a newer release at startup and update in place (00c26be)
- **installer:** Ship a per-user setup with each release (7ea3097)
- **audio:** Send the shared windows' sound with the share (9b766cd)
- **ui:** Share a hidden output window sized to its tiles (eacd0a7)
- **layout:** Fit the canvas to its tiles (3f0cfae)

### Fixed
- **audio:** Recover sound mid-share and report why a window is silent (acebb40)
- **capture:** Stop presenting from starving source window capture (c2c2354)

---

## v2026.8.19.0 - 2026-08-19

### Added
- **ui:** Window previews and mid-share toggling in the picker (9005a75)
- **capture:** Aspect-aware layout with live add, remove, and resize (b0c61cb)
- **ui:** Add the rope-grid app icon (1b18879)

### Changed
- **app:** Group source files by folder and namespace (960b8bf)
- Bump xunit.runner.visualstudio from 3.0.2 to 4.0.0 (8c98f66)

### Fixed
- **capture:** Drop helper and shell windows from the picker list (09364f5)
- **changelog:** Merge appended entries into their existing sections (af874ab)

---
