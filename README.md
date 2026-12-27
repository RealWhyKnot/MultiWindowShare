<p align="center">
  <img src=".github/assets/banner.png" alt="MultiWindowShare" width="100%">
</p>

<p align="center">
  <a href="https://github.com/RealWhyKnot/MultiWindowShare/releases"><img src=".github/assets/download.svg" alt="Download"></a>
  <a href="CHANGELOG.md"><img src=".github/assets/changelog.svg" alt="Changelog"></a>
  <a href="https://github.com/RealWhyKnot/MultiWindowShare/issues/new"><img src=".github/assets/issues.svg" alt="Issues"></a>
</p>

<p align="center">
  <a href="https://github.com/RealWhyKnot/Pageframe">Pageframe</a> ·
  <a href="LICENSE">License</a> ·
  <a href=".github/SECURITY.md">Security</a>
</p>

MultiWindowShare lets you share several windows on Discord with the sound from each one. You pick the windows and it makes one more window for Discord to capture.

## Install

Run `MultiWindowShare-Setup-<version>.exe` from [Releases](https://github.com/RealWhyKnot/MultiWindowShare/releases) on Windows. It installs for your user account. If you don't want to install it, grab the zip instead, unpack it somewhere and run `MultiWindowShare.exe`. Both builds are for 64-bit Windows 10 (2004 or later) and Windows 11.

## How it works

Click the windows you want in the stream, then **Start Sharing**. Go back to Discord and share the window called **MultiWindowShare Output** with sound on. If you're wondering where that window went, it's just off the right edge of your desktop. Discord can still see it there.

You can go back and click another window to add it, or click one you've already picked to take it out. Don't minimize the ones you're sharing. Try 1080p with two 16:9 windows and you'll notice the output is only 1920×540. That's how much room the two pictures take up side by side.

**Share app sound** is on by default. You don't need a virtual cable anymore. The odd bit is that to keep you from hearing a second copy of everything, MultiWindowShare plays a third one. Discord picks up the mix from the process that owns the output window. The other process plays the same mix with the sign of each sample flipped. The two cancel out on your playback device, leaving you with the original sound.

<details>
<summary>Can people hear my other tabs?</summary>

Yes. Windows gives me the sound from a process and its children. It doesn't tell me which browser tab the sound came from. That's also why a game you started from Steam can be heard if you share Steam. Picking two windows from the same process only adds the audio once.

I leave Discord itself out of the mix or everyone would hear themselves. I also have to leave out the app you started MultiWindowShare from. One of its children is now playing the mix.

</details>

<details>
<summary>What if I already use a virtual cable?</summary>

Pick the playback end under **Audio output**. The mix goes straight to it. Make sure you aren't listening to the recording end as well. You can also pick a particular pair of headphones here if you don't want the output to follow the Windows default.

</details>

<details>
<summary>Command line</summary>

```powershell
MultiWindowShare.exe --list
MultiWindowShare.exe --devices
MultiWindowShare.exe --smoke
```

If you're getting sound from a window you didn't pick, try `--list` and see if it belongs to the same process. `--devices` lists your playback devices. `--smoke` tries capturing a few windows and then captures the output itself. It skips the audio tests if there's no saved device to play the test tone on.

</details>

## Updates

It checks GitHub when you open it. If you're sharing by the time it finds a newer version it'll wait until you stop before asking about it. You can get back to a version you skipped with **Check for updates**.

## Build from source

With Git, rustup and the Visual Studio C++ build tools installed, run this from the repo folder.

```powershell
cargo build --release --locked
```

Cargo fetches Pageframe v0.5.0. The exe ends up in `target\x86_64-pc-windows-msvc\release`.

## License

[GPL-3.0-or-later](LICENSE).
