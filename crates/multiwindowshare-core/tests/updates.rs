use multiwindowshare_core::process_tree::ProcessId;
use multiwindowshare_core::updates::{
    assets::{IntegrityError, integrity_name, parse_integrity, setup_name, zip_name},
    releases::{GithubRelease, select},
    setup_script::{SetupPaths, run_setup},
    version::{ReleaseChannel, ReleaseVersion},
};

const HASH: &str = "fddbb4de15dd180e37c2c8c36880d9f6a666f5744195bd612937fb1af0107052";

fn parse(text: &str) -> ReleaseVersion {
    ReleaseVersion::parse(Some(text)).expect("fixture contains a valid release version")
}

fn release(tag: &str) -> GithubRelease {
    GithubRelease {
        tag_name: tag.to_owned(),
        ..GithubRelease::default()
    }
}

#[test]
fn parses_the_channel_from_the_suffix() {
    for (text, channel) in [
        ("v2026.10.8.0", ReleaseChannel::Stable),
        ("2026.10.8.0", ReleaseChannel::Stable),
        ("2026.10.8.0+5b7e9d9", ReleaseChannel::Stable),
        ("v2026.10.8.1-beta", ReleaseChannel::Beta),
        ("2026.10.8.3-AB12", ReleaseChannel::Dev),
    ] {
        let version = parse(text);
        assert_eq!(version.channel(), channel);
        let [year, month, day, _] = version.numbers();
        assert_eq!((year, month, day), (2026, 10, 8));
    }
}

#[test]
fn rejects_versions_without_four_numbers() {
    for text in [
        None,
        Some(""),
        Some("0.0.0"),
        Some("v2026.10.8"),
        Some("2026.10.8.x"),
        Some("2026.10.-8.0"),
    ] {
        assert_eq!(ReleaseVersion::parse(text), None);
    }
}

#[test]
fn compares_numbers_first_and_ranks_stable_above_beta_of_the_same_numbers() {
    assert!(parse("2026.10.9.0") > parse("2026.10.8.5"));
    assert!(parse("2026.11.1.0") > parse("2026.10.31.9"));
    assert!(parse("2026.10.8.0") > parse("2026.10.8.0-beta"));
    assert_eq!(parse("v2026.10.8.0"), parse("2026.10.8.0"));
}

#[test]
fn stable_builds_skip_prereleases_and_drafts() {
    let releases = [
        GithubRelease {
            is_prerelease: true,
            ..release("v2026.10.9.0-beta")
        },
        GithubRelease {
            is_draft: true,
            ..release("v2026.10.10.0")
        },
        release("v2026.10.8.1"),
        release("v2026.10.8.0"),
    ];
    assert_eq!(
        select(&releases, parse("2026.10.8.0")).map(|release| release.tag_name.as_str()),
        Some("v2026.10.8.1")
    );
}

#[test]
fn beta_builds_take_the_newest_release_of_either_kind() {
    let mut releases = vec![
        release("v2026.10.8.1"),
        GithubRelease {
            is_prerelease: true,
            ..release("v2026.10.9.0-beta")
        },
    ];
    assert_eq!(
        select(&releases, parse("2026.10.8.0-beta")).map(|release| release.tag_name.as_str()),
        Some("v2026.10.9.0-beta")
    );
    releases.push(release("v2026.10.9.0"));
    assert_eq!(
        select(&releases, parse("2026.10.9.0-beta")).map(|release| release.tag_name.as_str()),
        Some("v2026.10.9.0")
    );
}

#[test]
fn nothing_is_offered_when_no_release_is_newer() {
    let releases = [
        release("v2026.10.8.0"),
        release("v2026.8.19.0"),
        release("not-a-version"),
    ];
    assert_eq!(select(&releases, parse("2026.10.8.0")), None);
}

#[test]
fn dev_builds_never_update() {
    assert_eq!(
        select(&[release("v2099.1.1.0")], parse("2026.10.8.3-AB12")),
        None
    );
}

#[test]
fn asset_names_match_what_the_release_script_uploads() {
    assert_eq!(
        setup_name("v2026.10.8.0"),
        "MultiWindowShare-Setup-2026.10.8.0.exe"
    );
    assert_eq!(
        zip_name("v2026.10.8.0"),
        "MultiWindowShare-v2026.10.8.0-win-x64.zip"
    );
    assert_eq!(
        integrity_name("v2026.10.8.0"),
        "MultiWindowShare-v2026.10.8.0.integrity.tsv"
    );
    assert_eq!(
        setup_name("v2026.10.9.0-beta"),
        "MultiWindowShare-Setup-2026.10.9.0-beta.exe"
    );
}

#[test]
fn reads_the_row_for_the_asset_from_the_checksum_file() {
    let tsv = concat!(
        "name\tsha256\tbytes\r\n",
        "MultiWindowShare-Setup-2026.10.8.0.exe\tEF565542E12460EBCA9D11294688EFCA4D091E007640CBBA61128AD41CAE17C5\t52480148\r\n",
        "MultiWindowShare-v2026.10.8.0-win-x64.zip\tfddbb4de15dd180e37c2c8c36880d9f6a666f5744195bd612937fb1af0107052\t53877591\r\n"
    );
    let integrity = parse_integrity(tsv, "MultiWindowShare-Setup-2026.10.8.0.exe").unwrap();
    assert_eq!(
        integrity.sha256(),
        "ef565542e12460ebca9d11294688efca4d091e007640cbba61128ad41cae17c5"
    );
    assert_eq!(integrity.bytes(), 52_480_148);
    assert_eq!(
        parse_integrity(tsv, "MultiWindowShare-v2026.10.8.0-win-x64.zip")
            .unwrap()
            .bytes(),
        53_877_591
    );
}

#[test]
fn rejects_a_missing_or_malformed_row() {
    let cases = [
        (
            format!("name\tsha256\tbytes\nother.exe\t{HASH}\t10\n"),
            IntegrityError::MissingAsset {
                asset_name: "a.exe".to_owned(),
            },
        ),
        (
            "a.exe\tabc\t10\n".to_owned(),
            IntegrityError::InvalidHash {
                asset_name: "a.exe".to_owned(),
            },
        ),
        (
            format!("a.exe\t{HASH}\t0\n"),
            IntegrityError::InvalidSize {
                asset_name: "a.exe".to_owned(),
            },
        ),
        (
            format!("a.exe\t{HASH}\tlots\n"),
            IntegrityError::InvalidSize {
                asset_name: "a.exe".to_owned(),
            },
        ),
    ];
    for (tsv, expected) in cases {
        assert_eq!(parse_integrity(&tsv, "a.exe"), Err(expected));
    }
}

#[test]
fn the_setup_script_quotes_paths_and_passes_the_install_folder_last() {
    let script = run_setup(
        ProcessId(4242),
        &SetupPaths {
            setup: r"C:\Users\O'Neil\update\Setup.exe",
            staging: r"C:\Users\O'Neil\update",
            install: r"C:\Users\O'Neil\AppData\Local\Programs\MultiWindowShare",
            exe: r"C:\Users\O'Neil\AppData\Local\Programs\MultiWindowShare\MultiWindowShare.exe",
            log: r"C:\Users\O'Neil\update.log",
        },
    );
    assert!(script.contains("Wait-Process -Id 4242 "));
    assert!(script.contains(r"-FilePath 'C:\Users\O''Neil\update\Setup.exe' -ArgumentList '/S /D=C:\Users\O''Neil\AppData\Local\Programs\MultiWindowShare' -Wait"));
    assert!(script.contains(r"Start-Process -FilePath 'C:\Users\O''Neil\AppData\Local\Programs\MultiWindowShare\MultiWindowShare.exe'"));
    assert!(script.contains(r"Remove-Item -LiteralPath 'C:\Users\O''Neil\update' -Recurse"));
    assert!(!script.contains("O'N"));
}
