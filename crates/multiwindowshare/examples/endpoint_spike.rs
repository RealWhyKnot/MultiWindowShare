fn main() -> std::process::ExitCode {
    tracing_subscriber::fmt()
        .with_writer(std::io::stderr)
        .with_target(false)
        .init();
    match multiwindowshare::audio::smoke::spike::run() {
        Ok(code) => code,
        Err(error) => {
            tracing::error!(%error);
            std::process::ExitCode::FAILURE
        }
    }
}
