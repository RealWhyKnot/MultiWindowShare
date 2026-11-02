use multiwindowshare::settings::{Settings, SettingsError, SettingsStore};
mod scratch;
use scratch::Scratch;
use std::fs;

struct Fixture {
    store: SettingsStore,
    _scratch: Scratch,
}

impl Fixture {
    fn new() -> Self {
        let scratch = Scratch::new("settings");
        Self {
            store: SettingsStore::new(scratch.path().join("settings.json")),
            _scratch: scratch,
        }
    }
}

#[test]
fn temporary_folders_are_removed_after_success_and_unwinding() {
    let scratch = Scratch::new("cleanup");
    let path = scratch.path().to_owned();
    fs::write(path.join("settings.json"), b"{}").unwrap();
    drop(scratch);
    assert!(!path.exists());
    let scratch = Scratch::new("unwinding");
    let path = scratch.path().to_owned();
    let result = std::panic::catch_unwind(move || {
        let _scratch = scratch;
        panic!("synthetic test failure");
    });
    assert!(result.is_err());
    assert!(!path.exists());
}

#[test]
fn loads_and_round_trips_settings_written_by_the_csharp_app() {
    let fixture = Fixture::new();
    let original = include_bytes!("fixtures/settings-csharp.json");
    fs::write(fixture.store.path(), original).unwrap();
    let expected = Settings {
        sink_device_id: Some("fixture-sink-東京".to_owned()),
        canvas_width: 2560,
        canvas_height: 1440,
        main_window_x: -240,
        main_window_y: 80,
        main_window_width: 900,
        main_window_height: 700,
        is_update_check_enabled: false,
        skipped_update: Some("v2026.10.31.1".to_owned()),
    };
    assert_eq!(fixture.store.read().unwrap(), expected);
    fixture.store.save(&expected).unwrap();
    let saved = fs::read(fixture.store.path()).unwrap();
    assert_eq!(
        serde_json::from_slice::<serde_json::Value>(&saved).unwrap(),
        serde_json::from_slice::<serde_json::Value>(original).unwrap()
    );
    assert_eq!(fixture.store.load(), expected);
    assert!(saved.starts_with(b"{\n  \"SinkDeviceId\":"));
    assert!(saved.ends_with(b"\n}"));
}

#[test]
fn missing_null_invalid_and_partial_settings_keep_csharp_defaults() {
    let fixture = Fixture::new();
    assert_eq!(fixture.store.load(), Settings::default());
    for input in [
        "null",
        "{}",
        "broken",
        "{\"CanvasWidth\":999999999999999999999}",
        "{\"CanvasWidth\":null}",
    ] {
        fs::write(fixture.store.path(), input).unwrap();
        assert_eq!(fixture.store.load(), Settings::default());
    }
    fs::write(
        fixture.store.path(),
        "{\"CanvasWidth\":1280,\"FutureKey\":true}",
    )
    .unwrap();
    assert_eq!(
        fixture.store.read().unwrap(),
        Settings {
            canvas_width: 1280,
            ..Settings::default()
        }
    );
    fs::write(fixture.store.path(), b"\xef\xbb\xbf{\"UpdateCheck\":false}").unwrap();
    assert_eq!(
        fixture.store.read().unwrap(),
        Settings {
            is_update_check_enabled: false,
            ..Settings::default()
        }
    );
}

#[test]
fn preserves_unicode_long_device_ids_and_integer_boundaries() {
    let fixture = Fixture::new();
    let expected = Settings {
        sink_device_id: Some("音声\\\"".repeat(1000)),
        canvas_width: i32::MAX,
        canvas_height: i32::MIN,
        main_window_x: i32::MIN,
        main_window_y: i32::MAX,
        skipped_update: Some("v2026.11.2.1".to_owned()),
        ..Settings::default()
    };
    fixture.store.save(&expected).unwrap();
    assert_eq!(fixture.store.read().unwrap(), expected);
}

#[test]
fn reports_write_errors_with_the_settings_path() {
    let fixture = Fixture::new();
    fs::write(fixture.store.path(), "occupied").unwrap();
    let store = SettingsStore::new(fixture.store.path().join("settings.json"));
    assert!(matches!(
        store.save(&Settings::default()),
        Err(SettingsError::Io { .. })
    ));
}
