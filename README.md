# MultiWindowShare

<img src=".github/images/logo.png" alt="" width="128" align="right">

Share several application windows through Discord as one screenshare, and send their audio to viewers without hearing it yourself.

Discord only lets you share one window at a time, and "share with sound" only carries the audio of that one window's process. MultiWindowShare works around both limits. It captures each window you pick with Windows.Graphics.Capture, tiles them onto a single window placed just off the edge of your desktop, and you share that one window in Discord. For audio it captures each source app's output with per-process WASAPI loopback, mixes it, and plays the mix from its own process into the audio sink you pick. Discord's "share with sound" captures the output window's process, so it picks up the whole mix.

```mermaid
flowchart LR
    APP["Source app<br/>(one of several you pick)"]

    APP -->|Windows.Graphics.Capture| CAP["WindowCapture<br/>one per window"]
    CAP -->|D3D11 texture| GRID["GridCompositor<br/>tiles onto one swap chain"]
    GRID --> FORM["OutputWindow<br/>off-screen, sized to the tiles"]

    APP -->|per-process WASAPI loopback| RING["AudioMix<br/>a jitter buffer per app"]
    RING --> MIX["Mixer<br/>gain-scaled sum, clamped"]
    MIX --> REPLAY["Replayed from this process"]

    REPLAY --> SINK["Virtual cable<br/>nothing behind it, so you hear nothing"]
    APP -.->|optional: its output set to| SINK

    FORM --> DISCORD["Discord"]
    REPLAY --> DISCORD
```

## The window Discord shares

The output is an ordinary top-level window placed just past the right edge of your desktop. You can't see it, but window capture still can. It has no taskbar button and won't minimize, because Discord can't capture a minimized window. Discord's share picker lists it as "MultiWindowShare Output".

Discord's injected capture copies each frame from the swap chain as it's presented. Windows Graphics Capture, Discord's other method, ignores position and only fails on minimized or cloaked windows. Discord builds its window list with Chromium's rules: visible, not minimized, not cloaked, not a tool window, and titled. Position isn't checked.

The window's size follows what you share. The tiles are laid out for the stream resolution you pick and the window is cropped to them, with no black bars of its own. At 1080p, two 16:9 windows side by side make a 1920x540 output and one 4:3 window makes 1440x1080. Discord fits whatever it gets into its own 16:9 frame and shows the tiles at the size they were drawn. When a source window changes size, the output waits for the new size to hold for 300 ms before it resizes. Dragging a window edge resizes the output once, not on every frame.

## How the audio stays silent for you

The obvious approach, muting each source app so you don't hear it, does not work. Windows taps a process's audio after the session mute, so muting a source also zeroes what the capture sees. The spike in `crates/multiwindowshare/examples/endpoint_spike.rs` measures this directly: playing a tone and toggling its own mute, captured level drops from about 0.177 RMS to 0.00001.

What does work is volume, not muting. A source keeps rendering at full volume, but to a playback device with no speakers behind it, so there is nothing to hear locally while the capture still gets a full-strength signal. Windows ships no such device, so this needs a virtual cable: VB-CABLE, Voicemeeter, or any equivalent. The app lists your playback devices and marks the ones that look like cables, and you choose which to use.

MultiWindowShare always plays its mix into that sink. Per-process capture doesn't care which device a process plays to: an outside capture of MultiWindowShare reads the mix at the source's full level (0.177 RMS for a 0.25 test tone) while the mix goes into a cable nobody listens to. Pick a real speaker as the sink and you hear every shared app twice.

The source apps are left alone. They keep playing wherever they played before, so by default you hear them once, as usual, and your viewers hear the mix. To keep a source quiet on your side too, set its output to the same cable: Settings, System, Sound, Volume mixer, expand the app, Output device. Windows remembers that per app, so set it back when you're done.

Sound follows processes, not windows. Two windows of one app send its sound once, and a browser window sends the sound of every tab in that browser. An app's sound includes every process it started: share Steam's window and viewers also hear any game Steam launched. Two kinds of window send no sound, and the app says so when you pick them:

- Discord's own windows. Their sound is the call, and sending it back into the call would echo.
- An app that started MultiWindowShare, such as File Explorer when you launch it with a double-click. Windows counts MultiWindowShare as part of that app's process tree, so capturing the app would feed the mix back into itself.

## Setting up the sink

A virtual cable has two halves: a playback endpoint that apps render into, and a recording endpoint that plays it back out. You only want the first one.

1. Pick a cable you are not already using for anything else. If you route audio through Voicemeeter or a mixer, check that the cable is not wired in as an input strip.
2. Enable only its playback endpoint. Leave the matching recording endpoint disabled. A disabled recording endpoint cannot be opened by anything, which is what stops the audio finding its way back to your speakers.
3. Make sure "Listen to this device" is off on the recording endpoint, in case you enable it later.
4. Rename the playback endpoint to something that says what it is, so you do not wire it into a mixer six months from now and wonder why you can hear your own screenshare.

Both steps are in the Sound control panel: `mmsys.cpl`, Playback tab, right-click and turn on Show Disabled Devices.

## Status

The video half works. Picking several windows tiles them into one shared surface, verified against live windows at their real resolutions. A source window animating at 60 fps shows up in the output at 60 fps. Earlier builds managed 5 to 8 fps: the render loop kept the GPU device locked through each vsync wait, and capture can't deliver a frame while it's locked. The picker shows a refreshing snapshot of each window, and the selection can change mid-share: toggling a window adds or drops its tile without restarting, closing a shared window frees its tile, and the layout re-packs around every size change.

Audio follows the same selection. Each shared app's sound is captured, mixed and played into the chosen sink, and ticking or unticking a window adds or drops its app's sound mid-share. The buffers add about 80 ms of delay: 40 ms per app to absorb capture jitter and 40 ms on output. If the sink drops out, for example when another app takes it over in exclusive mode, sound comes back by itself within a few seconds of the sink being free again. An app whose capture fails is retried every 10 seconds, and a minimized Store app keeps sending sound. The status line under the controls shows how many apps are sending sound and why any window isn't.

## Layout

- `crates/multiwindowshare` - the app. `native/` enumerates windows, `video/` drives Windows.Graphics.Capture and the D3D11 grid compositor and owns the hidden output window, `ui/` holds the picker and the main window, `audio/` lists playback devices and runs the per-process capture and replay, and `settings.rs`, `updater/` and `cli.rs` cover settings, updates and the `--smoke` check.
- `crates/multiwindowshare-core` - logic with no OS dependencies: the mixer, jitter buffer, ring buffer, process-tree echo check, aspect-aware grid layout, cable detection. Unit-tested.
- `crates/multiwindowshare/examples/endpoint_spike.rs` - the audio measurement described above.
- `crates/*/tests` - integration and UI tests.

## Install

Download `MultiWindowShare-Setup-<version>.exe` from the [releases page](https://github.com/RealWhyKnot/MultiWindowShare/releases) and run it. It installs for your Windows user only (no admin prompt) into `%LocalAppData%\Programs\MultiWindowShare`, adds a Start menu entry, and can start the app when it finishes. Run a newer setup the same way to update.

To uninstall, use Windows Settings, Apps. The uninstaller offers to delete your settings in `%LocalAppData%\MultiWindowShare` too, and keeps them if you say no.

The zip on the same page is the portable build: extract it anywhere and run `MultiWindowShare.exe`.

Each time it starts, MultiWindowShare checks the releases page for a newer version and asks before updating. It won't ask while you're sharing. An installed copy updates by running the new setup, and a zip copy swaps in the new exe. Both reopen once the update is in. To stop the check, set `"UpdateCheck": false` in `%LocalAppData%\MultiWindowShare\settings.json`. "Check for updates", under the Start button next to the version number, checks on demand and also offers versions you skipped.

## Build and test

    ./build.ps1
    ./.github/lint/lint.ps1 -Check
    ./test.ps1

Needs the Rust toolchain pinned in `rust-toolchain.toml` on Windows. `build.ps1` also activates `.githooks/`, whose `pre-commit` hook runs the lint, build, test and release build checks before each commit. `pre-push` runs the lint, tests and release build again, plus the PowerShell and shell linters.

Three flags help when something looks wrong:

    MultiWindowShare.exe --list      # windows the picker will offer, with the process whose sound each one sends
    MultiWindowShare.exe --devices   # playback devices, cables marked
    MultiWindowShare.exe --smoke     # capture a few windows, then check frame rate, the hidden output window, an outside capture of it, and a test tone through the saved audio sink

## Release build

    ./build.ps1 -Release

Produces a win-x64 zip containing one static exe and LICENSE, plus a per-user setup under `release/`. The setup is built from `installer/installer.nsi` and needs NSIS 3 (`makensis` in `C:\Program Files (x86)\NSIS` or on `PATH`). `./scripts/release.ps1` builds both, runs `.github/scripts/Test-Installer.ps1` against the setup, tags the commit and publishes it as a GitHub release (`-DryRun` stops before any commit, tag, push or publish); see [.github/RELEASE_WORKFLOW.md](.github/RELEASE_WORKFLOW.md).

## Requirements

- Windows 11, or Windows 10 2004 and later without the borderless-capture option.
- A virtual audio cable to play the mix into, so you don't hear the shared apps twice.
- In Discord, turn on "Use an experimental method to capture audio from applications" under Voice & Video -> Screen Share, then share the window named "MultiWindowShare Output" (not a whole monitor) with sound enabled.
- Keep source windows restored. Minimized windows have no surface to capture.

Audio that only your viewers can hear is easy to misuse. Tell people when you are sending it.

## License

GNU General Public License v3.0; see [LICENSE](LICENSE).
