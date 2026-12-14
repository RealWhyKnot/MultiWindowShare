# Release workflow

Releases are cut from a local checkout. There are no GitHub Actions workflows in this repository.

## Checks on every commit

The central `pre-commit` hook runs `scripts/precommit.ps1`: script syntax and tests, `cargo fmt --check`, clippy with warnings as errors, the Rust tests and style checks, and a release build. It blocks the commit and names the failing step. Commits that stage only `*.md`, `LICENSE`, `.gitignore` or `.gitattributes` skip the build checks.

`build.ps1` activates the central hooks through `core.hooksPath`. The `commit-msg` and `prepare-commit-msg` hooks stamp and validate commit subjects.

## Stable release

    ./scripts/release.ps1

Run it from a clean `main` that is not behind `origin/main`. It picks the tag `vYYYY.M.D.N` (Central time date, next same-day revision), validates it with the shared `resolve-tag` and `version-sequence` scripts, appends and promotes the changelog, builds the compressed single-file win-x64 zip and the per-user NSIS setup without rerunning the lint and tests the hooks already ran on that commit, runs the installer test, writes the integrity TSV and the notes, tags and pushes the tag, publishes the GitHub release through a draft, then commits the promoted `CHANGELOG.md` and pushes `main`.

`-Tag vYYYY.M.D.N` overrides the computed tag. Re-running with a tag that already points at `HEAD` replaces its release.

`.github/scripts/Test-Installer.ps1` installs the setup silently into a folder under `%TEMP%`, moves it to a second folder and reinstalls over that. It checks that the setup and the uninstaller both refuse while a `MultiWindowShare.exe` is running. Then it uninstalls and checks that the uninstall entry, Start menu shortcut and files are gone and `%LocalAppData%\MultiWindowShare` is kept. It won't run while MultiWindowShare is installed or running on the machine, because it would remove that copy or block on it. Uninstall it first, or pass `-SkipInstallerTest` to publish a setup nobody tested.

## Prerelease

    ./scripts/release.ps1 -Prerelease

Same flow with a `-beta` suffix tag. The release is marked prerelease and not latest, and `CHANGELOG.md` is not committed. Betas are no longer cut nightly.

## Dry run

    ./scripts/release.ps1 -DryRun
    ./scripts/release.ps1 -DryRun -Prerelease

Runs everything up to the commit, tag, push and publish, then prints the tag, assets, notes, changelog diff and the commands it would run. Assets and notes stay under `release/`. `CHANGELOG.md` is put back afterwards.

## Changelog

`.github/scripts/Update-Changelog.ps1` reads conventional commit subjects and files them under `## Unreleased`. `feat` becomes Added, `fix` becomes Fixed, `perf`/`refactor`/`revert`/`chore(deps)` become Changed, and a `!` marks Breaking. `docs`, `ci`, `test`, and `build` are dropped. Commits carrying `[skip changelog]` are ignored. The release script appends the commits since the last stable tag, then promotes `Unreleased` to the tag section.

Release notes come from the promoted `CHANGELOG.md` section through `.github/scripts/Generate-ReleaseNotes.ps1`; there is no separate notes file to maintain.

## Requirements

PowerShell 7, the Rust toolchain pinned in `rust-toolchain.toml`, NSIS 3 (`makensis`), `gh` signed in, and a clone of `RealWhyKnot/workflows` beside this repository (`../workflows`, or pass `-WorkflowsRoot`).
