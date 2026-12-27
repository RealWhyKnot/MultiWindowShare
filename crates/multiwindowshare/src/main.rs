#![windows_subsystem = "windows"]

fn main() -> std::process::ExitCode {
    let arguments: Vec<_> = std::env::args_os()
        .skip(1)
        .map(|argument| argument.to_string_lossy().into_owned())
        .collect();
    let (filtered_arguments, debug_log) =
        multiwindowshare::logging::strip_debug_log_flag(&arguments);
    let mode = multiwindowshare::cli::Mode::parse(&filtered_arguments);
    mode.attach_console();
    let log_guard = multiwindowshare::logging::init(&mode, debug_log);
    log_guard.install_panic_hook();
    tracing::info!(
        version = multiwindowshare::VERSION,
        channel = ?multiwindowshare::logging::build_channel(),
        ?mode,
        "MultiWindowShare starting"
    );
    let outcome = match multiwindowshare::run(&mode) {
        Ok(()) => {
            tracing::info!("MultiWindowShare exiting cleanly");
            std::process::ExitCode::SUCCESS
        }
        Err(error) => {
            tracing::error!(%error, "MultiWindowShare could not run");
            std::process::ExitCode::FAILURE
        }
    };
    log_guard.flush();
    outcome
}
