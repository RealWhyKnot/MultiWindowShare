use windows::{
    Graphics::DirectX::Direct3D11::IDirect3DDevice,
    Win32::{
        Foundation::{E_POINTER, HMODULE},
        Graphics::{
            Direct3D::{D3D_DRIVER_TYPE_HARDWARE, D3D_DRIVER_TYPE_WARP},
            Direct3D11::*,
            Dxgi::IDXGIDevice,
        },
        System::WinRT::{
            Direct3D11::CreateDirect3D11DeviceFromDXGIDevice, RO_INIT_MULTITHREADED, RoInitialize,
            RoUninitialize,
        },
    },
    core::{Error, Interface, Result},
};

pub struct Apartment(std::marker::PhantomData<std::rc::Rc<()>>);

impl Apartment {
    pub fn new() -> Result<Self> {
        // SAFETY: this thread balances each successful WinRT apartment initialization with one uninitialization.
        unsafe {
            RoInitialize(RO_INIT_MULTITHREADED)?;
        }
        Ok(Self(std::marker::PhantomData))
    }
}

impl Drop for Apartment {
    fn drop(&mut self) {
        // SAFETY: this guard remains on its creating thread and outlives all WinRT objects created under it.
        unsafe {
            RoUninitialize();
        }
    }
}

pub struct Device {
    pub(super) device: ID3D11Device,
    pub(super) context: ID3D11DeviceContext,
    pub(super) runtime: IDirect3DDevice,
}

impl Device {
    pub(super) fn colors(
        &self,
        texture: &ID3D11Texture2D,
        points: &[(i32, i32)],
    ) -> Result<Vec<[u8; 4]>> {
        // SAFETY: the staging copy is owned, coordinates are checked against its descriptor, and mapped bytes are read before Unmap.
        unsafe {
            let mut description = D3D11_TEXTURE2D_DESC::default();
            texture.GetDesc(&mut description);
            if description.Format
                != windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM
                || points.iter().any(|(px, py)| {
                    *px < 0
                        || *py < 0
                        || px.cast_unsigned() >= description.Width
                        || py.cast_unsigned() >= description.Height
                })
            {
                return Err(Error::from_hresult(
                    windows::Win32::Foundation::E_INVALIDARG,
                ));
            }
            description.Usage = D3D11_USAGE_STAGING;
            description.BindFlags = 0;
            description.CPUAccessFlags = D3D11_CPU_ACCESS_READ.0.cast_unsigned();
            description.MiscFlags = 0;
            let mut staging = None;
            self.device
                .CreateTexture2D(&description, None, Some(&mut staging))?;
            let staging = staging.ok_or_else(|| Error::from_hresult(E_POINTER))?;
            self.context.CopyResource(&staging, texture);
            let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
            self.context
                .Map(&staging, 0, D3D11_MAP_READ, 0, Some(&mut mapped))?;
            let colors = points
                .iter()
                .map(|(px, py)| {
                    let offset = usize::try_from(*py).unwrap_or_default()
                        * usize::try_from(mapped.RowPitch).unwrap_or_default()
                        + usize::try_from(*px).unwrap_or_default() * 4;
                    let pixel =
                        std::slice::from_raw_parts(mapped.pData.cast::<u8>().add(offset), 4);
                    [pixel[2], pixel[1], pixel[0], pixel[3]]
                })
                .collect();
            self.context.Unmap(&staging, 0);
            Ok(colors)
        }
    }
    pub fn new() -> Result<Self> {
        let mut device = None;
        let mut context = None;
        // SAFETY: D3D writes owned COM interfaces into initialized outputs; only this render thread uses its context.
        unsafe {
            if let Err(hardware_error) = D3D11CreateDevice(
                None,
                D3D_DRIVER_TYPE_HARDWARE,
                HMODULE::default(),
                D3D11_CREATE_DEVICE_BGRA_SUPPORT,
                None,
                D3D11_SDK_VERSION,
                Some(&mut device),
                None,
                Some(&mut context),
            ) {
                tracing::warn!(
                    %hardware_error,
                    "Hardware D3D11 unavailable; falling back to software WARP adapter"
                );
                D3D11CreateDevice(
                    None,
                    D3D_DRIVER_TYPE_WARP,
                    HMODULE::default(),
                    D3D11_CREATE_DEVICE_BGRA_SUPPORT,
                    None,
                    D3D11_SDK_VERSION,
                    Some(&mut device),
                    None,
                    Some(&mut context),
                )?;
            }
            let device = device.ok_or_else(|| Error::from_hresult(E_POINTER))?;
            let context = context.ok_or_else(|| Error::from_hresult(E_POINTER))?;
            let multithread: ID3D11Multithread = device.cast()?;
            let _ = multithread.SetMultithreadProtected(true);
            let dxgi: IDXGIDevice = device.cast()?;
            let runtime = CreateDirect3D11DeviceFromDXGIDevice(&dxgi)?.cast()?;
            Ok(Self {
                device,
                context,
                runtime,
            })
        }
    }

    pub fn is_lost(&self) -> bool {
        // SAFETY: querying device status neither resets nor changes the physical device.
        unsafe { self.device.GetDeviceRemovedReason().is_err() }
    }
}
