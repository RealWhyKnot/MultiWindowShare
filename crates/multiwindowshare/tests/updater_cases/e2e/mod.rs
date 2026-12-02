mod native;
mod watch;

use crate::update_support::{Fixture, archive, checksum, routes, server::Server};
use multiwindowshare::{native::desktop::Desktop, updater::Updater};
use std::{
    ffi::OsString,
    fs,
    io::{self, Write},
    path::PathBuf,
    time::{Duration, Instant},
};

#[test]
#[ignore = "requires two versioned portable builds in MWS_E2E_OLD_EXE and MWS_E2E_NEW_EXE"]
fn portable_update_downloads_verifies_swaps_relaunches_and_cleans_up() {
    let old = PathBuf::from(
        std::env::var_os("MWS_E2E_OLD_EXE").expect("the caller supplies the old portable build"),
    );
    let new = PathBuf::from(
        std::env::var_os("MWS_E2E_NEW_EXE").expect("the caller supplies the new portable build"),
    );
    let fixture = Fixture::new();
    fs::copy(old, &fixture.config.exe).unwrap();
    let new_bytes = fs::read(new).unwrap();
    let zip = archive(&new_bytes).unwrap();
    let server = Server::new(|base| routes(base, &zip)).unwrap();
    let desktop_name = format!("multiwindowshare-test-updater-{}", std::process::id());
    let desktop = Desktop::create(&desktop_name).unwrap();
    desktop.attach().unwrap();
    let job = native::Job::new().unwrap();
    let environment = [
        (
            "MULTIWINDOWSHARE_RELEASES_URL",
            OsString::from(server.url("/releases")),
        ),
        (
            "MULTIWINDOWSHARE_DATA_DIR",
            fixture.config.data.clone().into_os_string(),
        ),
    ];
    let watch = watch::Watch::new(&fixture.config.install).unwrap();
    let child = job
        .start(&fixture.config.exe, &desktop_name, &environment)
        .unwrap();
    let window = until(|| {
        native::main_window()
            .filter(|(_, process)| *process == child.id)
            .map(|(window, _)| window)
    });
    assert_eq!(
        native::version(window).unwrap(),
        "Version 2026.10.1.0. <a>Check for updates</a>"
    );
    writeln!(
        io::stdout().lock(),
        "old portable launched on isolated desktop: 2026.10.1.0"
    )
    .unwrap();
    let dialog = until(native::dialog);
    let request = server.request().unwrap();
    assert!(request.starts_with("GET /releases "));
    writeln!(
        io::stdout().lock(),
        "startup offer received from localhost: 2026.11.1.0"
    )
    .unwrap();
    native::update_now(dialog).unwrap();
    writeln!(
        io::stdout().lock(),
        "Update now selected through TDM_CLICK_BUTTON"
    )
    .unwrap();
    let integrity = server.request().unwrap();
    let asset = server.request().unwrap();
    assert!(integrity.starts_with("GET /MultiWindowShare-v2026.11.1.0.integrity.tsv "));
    assert!(asset.starts_with("GET /MultiWindowShare-v2026.11.1.0-win-x64.zip "));
    assert!(watch.has_renamed_old().unwrap());
    drop(watch);
    writeln!(
        io::stdout().lock(),
        "download verified: {} bytes, SHA-256 {}",
        zip.len(),
        checksum(&zip)
    )
    .unwrap();
    writeln!(
        io::stdout().lock(),
        "portable swap observed: MultiWindowShare.exe -> MultiWindowShare.exe.old"
    )
    .unwrap();
    let (relaunched, process) =
        until(|| native::main_window().filter(|(_, process)| *process != child.id));
    let new_child = job.child(process).unwrap();
    until(|| child.has_exited().then_some(()));
    assert_eq!(
        native::version(relaunched).unwrap(),
        "Version 2026.11.1.0. <a>Check for updates</a>"
    );
    assert_eq!(fs::read(&fixture.config.exe).unwrap(), new_bytes);
    let updater = Updater::new(fixture.config.clone());
    until(|| (!updater.old_exe().exists() && !updater.staging().exists()).then_some(()));
    writeln!(
        io::stdout().lock(),
        "relaunched version: 2026.11.1.0; executable bytes match the release"
    )
    .unwrap();
    writeln!(
        io::stdout().lock(),
        "next-start cleanup removed .old and the staging folder"
    )
    .unwrap();
    native::close(relaunched).unwrap();
    until(|| native::main_window().is_none().then_some(()));
    assert!(!fixture.config.data.join("update.log").exists());
    until(|| new_child.has_exited().then_some(()));
    job.stop().unwrap();
    drop(job);
    drop(child);
    drop(new_child);
    drop(desktop);
    drop(server);
    drop(fixture);
    writeln!(io::stdout().lock(), "cleanup complete: all test app processes, private desktop and temporary data/install folders removed").unwrap();
}

fn until<Value>(mut ready: impl FnMut() -> Option<Value>) -> Value {
    let deadline = Instant::now() + Duration::from_secs(45);
    loop {
        if let Some(value) = ready() {
            return value;
        }
        assert!(
            Instant::now() < deadline,
            "isolated updater did not reach the expected state"
        );
        native::pump();
    }
}
