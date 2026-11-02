pub mod audio;
pub mod native;
pub mod preview;
pub mod settings;
pub mod ui;
pub mod updater;
pub mod video;

pub const VERSION: &str = env!("MWS_VERSION");

#[derive(Debug, thiserror::Error)]
pub enum AppError {
    #[error(transparent)]
    Windows(#[from] windows::core::Error),
    #[error(transparent)]
    Io(#[from] std::io::Error),
    #[error("Video smoke failed: {0}")]
    Smoke(&'static str),
    #[error("Audio smoke failed: {0}")]
    AudioSmoke(&'static str),
}

pub fn run(mode: &cli::Mode) -> Result<(), AppError> {
    match mode {
        cli::Mode::Window => {
            let options = ui::WindowOptions::user()?;
            let data = options
                .store
                .path()
                .parent()
                .expect("settings path includes a file name");
            let updater = updater::Updater::new(updater::Config::for_process(data, VERSION)?);
            let mut window = ui::MainWindow::new(options)?;
            window.enable_updates(updater);
            window.run()?;
            Ok(())
        }
        cli::Mode::List => cli::list_windows(),
        cli::Mode::Devices => audio::smoke::list_devices(),
        cli::Mode::Smoke => {
            video::smoke::run()?;
            audio::smoke::run()
        }
        cli::Mode::SmokeTone(id) => audio::smoke::play_tone(id),
    }
}
pub mod cli;
