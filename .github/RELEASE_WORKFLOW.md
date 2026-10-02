# Release workflow

Releases are cut from a local checkout. There are no GitHub Actions workflows in this repository.

## Checks on every commit

`.githooks/pre-commit` runs `scripts/precommit.ps1`: script syntax and tests, `dotnet format --verify-no-changes` on changed C# files, a Release build with warnings as errors, the unit tests, and a single-file win-x64 publish smoke. It blocks the commit and names the failing step. Commits that stage only `*.md`, `LICENSE`, `.gitignore` or `.gitattributes` skip the build checks.

`build.ps1` activates `.githooks/` through `core.hooksPath`. The `commit-msg` and `prepare-commit-msg` hooks stamp and validate commit subjects.

## Stable release

    ./scripts/release.ps1

Run it from a clean `main` that is not behind `origin/main`. It picks the tag `vYYYY.M.D.N` (Central time date, next same-day revision), validates it with the shared `resolve-tag` and `version-sequence` scripts, appends and promotes the changelog, builds the compressed single-file win-x64 zip and the integrity TSV, writes the notes, tags and pushes the tag, publishes the GitHub release through a draft, then commits the promoted `CHANGELOG.md` and pushes `main`.

`-Tag vYYYY.M.D.N` overrides the computed tag. Re-running with a tag that already points at `HEAD` replaces its release.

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

PowerShell 7, the .NET SDK pinned in `global.json`, `gh` signed in, and a clone of `RealWhyKnot/workflows` beside this repository (`../workflows`, or pass `-WorkflowsRoot`).
