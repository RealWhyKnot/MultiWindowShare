use crate::{native::wide, settings::SettingsStore, ui::Endpoint, video::Apartment};
use multiwindowshare_core::virtual_sink::is_likely_virtual_sink;
use windows::{
    Win32::{
        Devices::FunctionDiscovery::PKEY_Device_FriendlyName,
        Globalization::{CSTR_GREATER_THAN, CSTR_LESS_THAN, CompareStringEx, NORM_IGNORECASE},
        Media::Audio::*,
        System::Com::{
            CLSCTX_ALL, CoCreateInstance, CoTaskMemFree, STGM_READ,
            StructuredStorage::PropVariantToStringAlloc,
        },
    },
    core::{PCWSTR, Result},
};

pub(super) fn enumerator() -> Result<IMMDeviceEnumerator> {
    // SAFETY: callers hold an initialized COM apartment and receive an owned interface.
    unsafe { CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL) }
}
pub(super) fn device(id: &str) -> Result<IMMDevice> {
    let id = wide(id);
    // SAFETY: the terminated ID remains alive for the synchronous lookup; no default endpoint is selected.
    unsafe { enumerator()?.GetDevice(PCWSTR(id.as_ptr())) }
}
pub(super) fn name(device: &IMMDevice) -> Result<String> {
    // SAFETY: the property store owns its values; returned COM allocations are copied and freed exactly once.
    unsafe {
        let store = device.OpenPropertyStore(STGM_READ)?;
        let value = store.GetValue(&PKEY_Device_FriendlyName)?;
        let text = PropVariantToStringAlloc(&value);
        text.and_then(|text| {
            let result = text.to_string();
            CoTaskMemFree(Some(text.0.cast()));
            Ok(result?)
        })
    }
}
pub fn render_endpoints() -> Result<Vec<Endpoint>> {
    let _apartment = Apartment::new()?;
    // SAFETY: COM is initialized; all collection interfaces and allocated endpoint IDs stay alive until copied.
    unsafe {
        let devices = enumerator()?.EnumAudioEndpoints(eRender, DEVICE_STATE_ACTIVE)?;
        let mut endpoints = Vec::new();
        for index in 0..devices.GetCount()? {
            let device = devices.Item(index)?;
            let id = device.GetId()?;
            let text = id.to_string();
            CoTaskMemFree(Some(id.0.cast()));
            let name = name(&device)?;
            endpoints.push(Endpoint {
                id: text?,
                is_virtual: is_likely_virtual_sink(&name),
                name,
            });
        }
        endpoints.sort_by(|left, right| {
            right
                .is_virtual
                .cmp(&left.is_virtual)
                .then_with(|| compare_names(&left.name, &right.name))
        });
        Ok(endpoints)
    }
}
fn compare_names(left: &str, right: &str) -> std::cmp::Ordering {
    let left: Vec<_> = left.encode_utf16().collect();
    let right: Vec<_> = right.encode_utf16().collect();
    // SAFETY: both UTF-16 slices are live; a null locale selects the user's locale without changing it.
    match unsafe {
        CompareStringEx(
            PCWSTR::null(),
            NORM_IGNORECASE,
            &left,
            &right,
            None,
            None,
            None,
        )
    } {
        CSTR_LESS_THAN => std::cmp::Ordering::Less,
        CSTR_GREATER_THAN => std::cmp::Ordering::Greater,
        _ => std::cmp::Ordering::Equal,
    }
}
pub fn saved_sink(store: &SettingsStore) -> Result<Option<Endpoint>> {
    let settings = store.load();
    let Some(id) = settings.sink_device_id else {
        return Ok(None);
    };
    Ok(select_saved(&id, &render_endpoints()?).cloned())
}

fn select_saved<'list>(id: &str, endpoints: &'list [Endpoint]) -> Option<&'list Endpoint> {
    endpoints.iter().find(|endpoint| endpoint.id == id)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn missing_saved_sink_never_falls_back_to_a_virtual_or_speaker_endpoint() {
        let endpoints = [
            Endpoint {
                id: "virtual".to_owned(),
                name: "VB-Audio".to_owned(),
                is_virtual: true,
            },
            Endpoint {
                id: "speaker".to_owned(),
                name: "Speakers".to_owned(),
                is_virtual: false,
            },
        ];
        assert!(select_saved("", &endpoints).is_none());
        assert!(select_saved("removed", &endpoints).is_none());
        assert_eq!(select_saved("speaker", &endpoints).unwrap().id, "speaker");
        assert_eq!(select_saved("virtual", &endpoints).unwrap().id, "virtual");
        assert!(select_saved("virtual", &[]).is_none());
    }
}
