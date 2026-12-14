mod e2e;
use crate::update_support::{Fixture, archive};
use multiwindowshare::{
    settings::{Settings, SettingsStore},
    updater::{Application, Updater},
};
use multiwindowshare_core::{
    process_tree::ProcessId,
    updates::{
        assets,
        setup_script::{self, SetupPaths},
    },
};
use std::{ffi::OsString, fs};

#[test]
fn portable_apply_extracts_only_the_executable_swaps_it_and_plans_relaunch() {
    let fixture = Fixture::new();
    let updater = Updater::new(fixture.config.clone());
    fs::create_dir_all(updater.staging()).unwrap();
    let zip = updater.staging().join("portable.zip");
    fs::write(&zip, archive(b"new version").unwrap()).unwrap();
    let Application::Portable(launch) = updater.apply(&zip).unwrap() else {
        panic!("portable copy must plan a relaunch");
    };
    assert_eq!(fs::read(&fixture.config.exe).unwrap(), b"new version");
    assert_eq!(fs::read(updater.old_exe()).unwrap(), b"old version");
    assert_eq!(launch.program, fixture.config.exe);
    assert_eq!(launch.directory, fixture.config.install);
    assert_eq!(launch.arguments, Vec::<OsString>::new());
    assert_eq!(launch.flags, 0);
}

#[test]
fn failed_portable_move_restores_the_old_executable() {
    let fixture = Fixture::new();
    let updater = Updater::new(fixture.config.clone());
    let missing = updater.staging().join(assets::EXE_NAME);
    assert!(updater.swap(&missing).is_err());
    assert_eq!(fs::read(&fixture.config.exe).unwrap(), b"old version");
    assert!(!updater.old_exe().exists());
}

#[test]
fn installed_copy_writes_the_core_apply_script_without_launching_setup() {
    let fixture = Fixture::new();
    fs::write(
        fixture.config.install.join(assets::UNINSTALLER_NAME),
        b"uninstaller",
    )
    .unwrap();
    let updater = Updater::new(fixture.config.clone());
    assert_eq!(
        updater.asset_name("v2026.11.1.0"),
        assets::setup_name("v2026.11.1.0")
    );
    let setup = updater.staging().join(updater.asset_name("v2026.11.1.0"));
    let Application::Setup(launch) = updater.apply(&setup).unwrap() else {
        panic!("installed copy must plan setup");
    };
    let expected = setup_script::run_setup(
        ProcessId(std::process::id()),
        &SetupPaths {
            setup: &setup.to_string_lossy(),
            staging: &updater.staging().to_string_lossy(),
            install: &fixture.config.install.to_string_lossy(),
            exe: &fixture.config.exe.to_string_lossy(),
            log: &fixture.config.data.join("update.log").to_string_lossy(),
        },
    );
    assert_eq!(
        fs::read_to_string(updater.staging().join("apply.ps1")).unwrap(),
        format!("\u{feff}{expected}")
    );
    let root = std::env::var_os("SystemRoot").unwrap();
    assert!(
        launch.program.is_file() && launch.program.starts_with(root),
        "{}",
        launch.program.display()
    );
    let arguments: Vec<_> = [
        "-NoProfile",
        "-ExecutionPolicy",
        "Bypass",
        "-WindowStyle",
        "Hidden",
        "-File",
    ]
    .map(OsString::from)
    .into_iter()
    .chain([updater.staging().join("apply.ps1").into_os_string()])
    .collect();
    assert_eq!(launch.arguments, arguments);
    assert_eq!(launch.directory, std::env::temp_dir());
    assert_eq!(
        launch.flags,
        windows::Win32::System::Threading::CREATE_NO_WINDOW.0
    );
    assert!(!fixture.config.data.join("update.log").exists());
    assert_eq!(fs::read(&fixture.config.exe).unwrap(), b"old version");
}

#[test]
fn startup_cleanup_removes_old_executable_and_staging_without_changing_settings() {
    let fixture = Fixture::new();
    let updater = Updater::new(fixture.config.clone());
    let store = SettingsStore::new(fixture.config.data.join("settings.json"));
    store.save(&Settings::default()).unwrap();
    let before = fs::read(store.path()).unwrap();
    fs::write(updater.old_exe(), b"previous").unwrap();
    fs::create_dir_all(updater.staging()).unwrap();
    fs::write(updater.staging().join("leftover.zip"), b"archive").unwrap();
    updater.cleanup();
    assert!(!updater.old_exe().exists());
    assert!(!updater.staging().exists());
    assert_eq!(fs::read(store.path()).unwrap(), before);
    updater.cleanup();
}
