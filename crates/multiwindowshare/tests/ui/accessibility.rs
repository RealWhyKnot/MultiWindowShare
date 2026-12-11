use multiwindowshare::native::WindowId;
use windows::{
    Win32::{
        System::Com::{
            CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx,
            CoUninitialize,
        },
        UI::Accessibility::{CUIAutomation, IUIAutomation, TreeScope_Subtree},
    },
    core::Result,
};

struct Apartment;

impl Drop for Apartment {
    fn drop(&mut self) {
        // SAFETY: this guard balances the successful CoInitializeEx call on the same test thread after COM objects drop.
        unsafe {
            CoUninitialize();
        }
    }
}

pub(super) fn names(window: WindowId) -> Result<Vec<String>> {
    // SAFETY: the test thread owns this COM initialization and reads only elements under its private dialog HWND.
    unsafe {
        CoInitializeEx(None, COINIT_MULTITHREADED).ok()?;
        let _apartment = Apartment;
        let automation: IUIAutomation =
            CoCreateInstance(&CUIAutomation, None, CLSCTX_INPROC_SERVER)?;
        let root = automation.ElementFromHandle(window.handle())?;
        let elements = root.FindAll(TreeScope_Subtree, &automation.CreateTrueCondition()?)?;
        let mut names = Vec::new();
        for index in 0..elements.Length()? {
            names.push(String::from_utf16_lossy(
                &elements.GetElement(index)?.CurrentName()?,
            ));
        }
        Ok(names)
    }
}
