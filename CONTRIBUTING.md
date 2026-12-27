# Contributing to MultiWindowShare

I maintain MultiWindowShare by myself. If you're planning on sending me a pull request, would you mind [opening an issue](https://github.com/RealWhyKnot/MultiWindowShare/issues/new) first? I'd much rather talk it over with you before you put a lot of work into it. Everything contributed here is under GPL-3.0-or-later.

## Bugs

What version are you using and how do I reproduce it? If sound is missing in Discord, for example, did you leave Audio output on Automatic or pick a specific playback device?

If you know which windows you picked, include your Windows build and GPU along with what `MultiWindowShare.exe --list` or `--devices` prints.

[Report security problems privately](.github/SECURITY.md).

## Building MultiWindowShare

You will need 64-bit Windows, Git, rustup and the C++ tools for Visual Studio.

```powershell
git clone https://github.com/RealWhyKnot/MultiWindowShare.git
cd MultiWindowShare
cargo build --release --locked
```

When you first build it, rustup will install the version of Rust specified in `rust-toolchain.toml` and Cargo will download Pageframe v0.5.0. You can then run `target\x86_64-pc-windows-msvc\release\MultiWindowShare.exe` to try it out.

## Pull requests

```powershell
cargo fmt --all --check
cargo clippy --workspace --all-targets --locked -- -D warnings
```

Please link the issue and tell me how you checked the change. If it's a change to capture or audio, I'd like to know which apps and Windows build you used. Changes that hide what is being shared won't be merged.

Put unrelated cleanups in a separate PR. Something like `fix: keep selected tiles after refresh` is fine for the commit message. Don't put a build number on it.
