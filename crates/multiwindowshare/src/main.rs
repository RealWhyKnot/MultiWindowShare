#![windows_subsystem = "windows"]

fn main() -> std::process::ExitCode {
    tracing_subscriber::fmt()
        .with_target(false)
        .with_writer(std::io::stderr)
        .init();
    std::panic::set_hook(Box::new(
        |information| tracing::error!(%information, "MultiWindowShare stopped unexpectedly"),
    ));
    let arguments: Vec<_> = std::env::args_os()
        .skip(1)
        .map(|argument| argument.to_string_lossy().into_owned())
        .collect();
    let mode = multiwindowshare::cli::Mode::parse(&arguments);
    mode.attach_console();
    match multiwindowshare::run(&mode) {
        Ok(()) => std::process::ExitCode::SUCCESS,
        Err(error) => {
            tracing::error!(%error, "MultiWindowShare could not run");
            std::process::ExitCode::FAILURE
        }
    }
}
