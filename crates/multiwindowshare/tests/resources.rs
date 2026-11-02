use windows::{
    Win32::{
        Foundation::HINSTANCE,
        System::LibraryLoader::{
            FindResourceW, GetModuleHandleW, LoadResource, LockResource, SizeofResource,
        },
        UI::WindowsAndMessaging::{LoadIconW, RT_MANIFEST, RT_VERSION},
    },
    core::PCWSTR,
};

fn resource(kind: PCWSTR) -> Vec<u8> {
    // SAFETY: the resource belongs to this executable and remains mapped while the byte slice is copied.
    unsafe {
        let instance = GetModuleHandleW(None).expect("the running test executable is loaded");
        let resource = FindResourceW(
            Some(instance),
            PCWSTR(std::ptr::with_exposed_provenance(1)),
            kind,
        );
        assert!(
            !resource.is_invalid(),
            "embed-resource links this resource into every target"
        );
        let size = usize::try_from(SizeofResource(Some(instance), resource))
            .expect("resource size fits usize");
        let data = LoadResource(Some(instance), resource)
            .expect("the resource is in the loaded executable");
        std::slice::from_raw_parts(LockResource(data).cast::<u8>(), size).to_vec()
    }
}

#[test]
fn executable_has_the_original_icon_and_v6_per_monitor_v2_manifest() {
    let manifest = String::from_utf8(resource(RT_MANIFEST)).unwrap();
    assert!(manifest.contains("Microsoft.Windows.Common-Controls"));
    assert!(manifest.contains("version=\"6.0.0.0\""));
    assert!(manifest.contains(">PerMonitorV2<"));
    assert!(manifest.contains("asInvoker"));
    // SAFETY: the executable owns the shared icon resource for the entire process lifetime.
    unsafe {
        assert!(
            LoadIconW(
                Some(HINSTANCE(GetModuleHandleW(None).unwrap().0)),
                PCWSTR(std::ptr::with_exposed_provenance(1))
            )
            .is_ok()
        );
    }
    assert!(include_bytes!("../assets/AppIcon.ico").starts_with(&[0, 0, 1, 0]));
}

#[test]
fn executable_version_resource_matches_the_build_environment() {
    let resource = resource(RT_VERSION);
    let version: Vec<u8> = multiwindowshare::VERSION
        .encode_utf16()
        .chain([0])
        .flat_map(u16::to_le_bytes)
        .collect();
    assert!(resource.windows(version.len()).any(|part| part == version));
    let position = resource
        .windows(4)
        .position(|part| part == 0xfeef04bd_u32.to_le_bytes())
        .unwrap();
    let words: Vec<u32> = resource[position..position + 24]
        .as_chunks::<4>()
        .0
        .iter()
        .map(|bytes| u32::from_le_bytes(*bytes))
        .collect();
    let numeric = multiwindowshare::VERSION
        .trim_start_matches(['v', 'V'])
        .split(['-', '+'])
        .next()
        .unwrap();
    let mut numbers: Vec<u16> = numeric
        .split('.')
        .map(|part| part.parse().unwrap())
        .collect();
    numbers.resize(4, 0);
    assert_eq!(
        words[2],
        u32::from(numbers[0]) * 65536 + u32::from(numbers[1])
    );
    assert_eq!(
        words[3],
        u32::from(numbers[2]) * 65536 + u32::from(numbers[3])
    );
    assert_eq!(&words[2..4], &words[4..6]);
}
