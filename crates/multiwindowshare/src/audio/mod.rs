mod activation;
pub(crate) mod cancel_render;
mod cancel_session;
mod capture;
pub(crate) mod controller;
mod endpoints;
mod event;
mod hosted_worker;
mod output;
pub(crate) mod processes;
mod share;
pub(crate) mod shm;
pub mod smoke;
mod worker;

pub use endpoints::{default_render_endpoint, render_endpoints, saved_sink};
pub use share::{AudioShare, Status};
use windows::{Win32::Media::Audio::WAVEFORMATEX, core::Error};

const SAMPLE_RATE: u32 = 48000;
const CHANNELS: u16 = 2;

fn format() -> WAVEFORMATEX {
    WAVEFORMATEX {
        wFormatTag: 3,
        nChannels: CHANNELS,
        nSamplesPerSec: SAMPLE_RATE,
        nAvgBytesPerSec: SAMPLE_RATE * u32::from(CHANNELS) * 4,
        nBlockAlign: CHANNELS * 4,
        wBitsPerSample: 32,
        cbSize: 0,
    }
}

pub fn describe(error: &Error) -> String {
    match error.code().0.cast_unsigned() {
        0x8889_0004 => "the device was removed, disabled or reconfigured".to_owned(),
        0x8889_000a => "another app is using the device in exclusive mode".to_owned(),
        0x8889_000e => "exclusive mode is not allowed on the device".to_owned(),
        0x8889_000f => "the device could not be opened".to_owned(),
        0x8889_0010 => "the Windows Audio service is not running".to_owned(),
        0x8007_0490 => "the device is not connected".to_owned(),
        _ => error.message(),
    }
}

fn checked<Value>(
    result: windows::core::Result<Value>,
    operation: &str,
) -> windows::core::Result<Value> {
    result.map_err(|error| {
        Error::new(
            error.code(),
            format!(
                "{operation} failed (0x{:08X})",
                error.code().0.cast_unsigned()
            ),
        )
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::core::HRESULT;

    #[test]
    fn audio_hresult_descriptions_match_the_existing_messages() {
        for (code, message) in [
            (
                0x8889_0004_u32,
                "the device was removed, disabled or reconfigured",
            ),
            (
                0x8889_000a,
                "another app is using the device in exclusive mode",
            ),
            (0x8889_000e, "exclusive mode is not allowed on the device"),
            (0x8889_000f, "the device could not be opened"),
            (0x8889_0010, "the Windows Audio service is not running"),
            (0x8007_0490, "the device is not connected"),
        ] {
            assert_eq!(
                describe(&Error::from_hresult(HRESULT(code.cast_signed()))),
                message
            );
        }
        assert_eq!(
            describe(&Error::new(
                windows::Win32::Foundation::E_FAIL,
                "sample failure"
            )),
            "sample failure"
        );
    }
}
