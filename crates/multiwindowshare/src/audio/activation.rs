use super::checked;
use multiwindowshare_core::process_tree::ProcessId;
use std::{
    mem::ManuallyDrop,
    sync::mpsc::{self, SyncSender},
    time::Duration,
};
use windows::{
    Win32::{
        Foundation::{E_FAIL, E_POINTER},
        Media::Audio::*,
        System::{
            Com::{BLOB, IAgileObject, IAgileObject_Impl, StructuredStorage::*},
            Variant::VT_BLOB,
        },
    },
    core::{Error, HRESULT, Interface, Ref, Result, implement},
};

struct SendClient(IAudioClient);

// SAFETY: both ActivateAudioInterfaceAsync callbacks and callers operate in the process MTA.
unsafe impl Send for SendClient {}

#[implement(IActivateAudioInterfaceCompletionHandler, IAgileObject)]
struct Completion {
    response: SyncSender<Result<SendClient>>,
    parameters: Box<AUDIOCLIENT_ACTIVATION_PARAMS>,
}

impl IAgileObject_Impl for Completion_Impl {}

impl IActivateAudioInterfaceCompletionHandler_Impl for Completion_Impl {
    fn ActivateCompleted(
        &self,
        operation: Ref<IActivateAudioInterfaceAsyncOperation>,
    ) -> Result<()> {
        let result = (|| {
            let mut status = HRESULT(0);
            let mut interface = None;
            // SAFETY: Windows supplies the callback operation; both output locations are initialized and writable.
            unsafe {
                operation
                    .ok()?
                    .GetActivateResult(&mut status, &mut interface)?;
            }
            checked(status.ok(), "process loopback activation")?;
            let client: IAudioClient = interface
                .ok_or_else(|| {
                    Error::new(
                        E_POINTER,
                        "process loopback activation returned no audio client",
                    )
                })?
                .cast()?;
            Ok(SendClient(client))
        })();
        let _ = self.response.send(result);
        Ok(())
    }
}

pub(super) fn activate(process: ProcessId) -> Result<IAudioClient> {
    let (response, receiver) = mpsc::sync_channel(1);
    let completion = Completion {
        response,
        parameters: Box::new(AUDIOCLIENT_ACTIVATION_PARAMS {
            ActivationType: AUDIOCLIENT_ACTIVATION_TYPE_PROCESS_LOOPBACK,
            Anonymous: AUDIOCLIENT_ACTIVATION_PARAMS_0 {
                ProcessLoopbackParams: AUDIOCLIENT_PROCESS_LOOPBACK_PARAMS {
                    TargetProcessId: process.0,
                    ProcessLoopbackMode: PROCESS_LOOPBACK_MODE_INCLUDE_TARGET_PROCESS_TREE,
                },
            },
        }),
    };
    let variant = ManuallyDrop::new(PROPVARIANT {
        Anonymous: PROPVARIANT_0 {
            Anonymous: ManuallyDrop::new(PROPVARIANT_0_0 {
                vt: VT_BLOB,
                Anonymous: PROPVARIANT_0_0_0 {
                    blob: BLOB {
                        cbSize: u32::try_from(size_of::<AUDIOCLIENT_ACTIVATION_PARAMS>())
                            .expect("activation structure fits u32"),
                        pBlobData: std::ptr::from_ref(completion.parameters.as_ref())
                            .cast_mut()
                            .cast(),
                    },
                },
                ..Default::default()
            }),
        },
    });
    let handler: IActivateAudioInterfaceCompletionHandler = completion.into();
    // SAFETY: the callback owns the boxed blob until Windows releases it; the borrowed PROPVARIANT is never cleared as an owning allocation.
    let _operation = unsafe {
        ActivateAudioInterfaceAsync(
            VIRTUAL_AUDIO_DEVICE_PROCESS_LOOPBACK,
            &IAudioClient::IID,
            Some(&*variant),
            &handler,
        )?
    };
    let wrapped = receiver
        .recv_timeout(Duration::from_secs(5))
        .map_err(|error| {
            tracing::debug!(%error, "Audio activation did not complete");
            Error::new(E_FAIL, "process loopback activation did not complete")
        })??;
    Ok(wrapped.0)
}
