use super::Device;
use crate::native::{
    WindowId,
    enumeration::{CaptureTarget, is_alive},
};
use multiwindowshare_core::{
    grid_layout::SourceSize,
    hdr::{HdrDisplayMeta, ToneMapTracker},
};
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};
use windows::{
    Foundation::TypedEventHandler,
    Graphics::{Capture::*, DirectX::DirectXPixelFormat, SizeInt32},
    Win32::{
        Foundation::{E_INVALIDARG, E_POINTER},
        Graphics::{
            Direct3D11::*,
            Dxgi::{Common::*, IDXGIDevice, IDXGIOutput6},
            Gdi::{MONITOR_DEFAULTTONEAREST, MonitorFromWindow},
        },
        System::WinRT::{
            Direct3D11::IDirect3DDxgiInterfaceAccess,
            Graphics::Capture::IGraphicsCaptureItemInterop,
        },
        UI::WindowsAndMessaging::IsIconic,
    },
    core::{Error, Interface, Result},
};

#[derive(Clone, Debug)]
pub struct SourceStatus {
    pub window: WindowId,
    pub title: String,
    pub size: SourceSize,
    pub has_frame: bool,
    pub frames_arrived: u64,
    pub last_error: Option<String>,
}

pub struct Capture {
    target: CaptureTarget,
    item: GraphicsCaptureItem,
    pool: Direct3D11CaptureFramePool,
    session: GraphicsCaptureSession,
    closed_token: i64,
    is_closed: Arc<AtomicBool>,
    pool_size: SizeInt32,
    pixel_format: DirectXPixelFormat,
    latest_format: DXGI_FORMAT,
    hdr_meta: HdrDisplayMeta,
    tone_tracker: ToneMapTracker,
    latest: Option<ID3D11Texture2D>,
    view: Option<ID3D11ShaderResourceView>,
    size: SourceSize,
    frames_arrived: u64,
    last_error: Option<String>,
}

fn detect_window_hdr(window: WindowId, device: &Device) -> HdrDisplayMeta {
    // SAFETY: MonitorFromWindow only reads the borrowed HWND and falls back to the nearest monitor.
    let monitor = unsafe { MonitorFromWindow(window.handle(), MONITOR_DEFAULTTONEAREST) };
    let Ok(dxgi_device) = device.device.cast::<IDXGIDevice>() else {
        return HdrDisplayMeta::default();
    };
    // SAFETY: dxgi_device is a live COM object owned by the current D3D11 device.
    let Ok(adapter) = (unsafe { dxgi_device.GetAdapter() }) else {
        return HdrDisplayMeta::default();
    };
    for index in 0.. {
        // SAFETY: EnumOutputs returns an error once index passes the last attached output.
        let Ok(output) = (unsafe { adapter.EnumOutputs(index) }) else {
            break;
        };
        let Ok(output6) = output.cast::<IDXGIOutput6>() else {
            continue;
        };
        // SAFETY: output6 is a live DXGI output interface.
        let Ok(desc) = (unsafe { output6.GetDesc1() }) else {
            continue;
        };
        if desc.Monitor == monitor {
            if desc.ColorSpace == DXGI_COLOR_SPACE_RGB_FULL_G2084_NONE_P2020 {
                return HdrDisplayMeta::hdr(desc.MaxLuminance, 200.0);
            }
            return HdrDisplayMeta::default();
        }
    }
    HdrDisplayMeta::default()
}

impl Capture {
    pub fn new(target: CaptureTarget, device: &Device) -> Result<Self> {
        let factory: IGraphicsCaptureItemInterop =
            windows::core::factory::<GraphicsCaptureItem, IGraphicsCaptureItemInterop>()?;
        // SAFETY: the capture factory validates the borrowed HWND and returns an owned capture item for that exact window.
        let item: GraphicsCaptureItem =
            match unsafe { factory.CreateForWindow(target.window.handle()) } {
                Ok(item) => item,
                Err(error) => {
                    // SAFETY: IsIconic only queries the borrowed HWND state without mutating it.
                    if unsafe { IsIconic(target.window.handle()).as_bool() } {
                        return Err(Error::new(
                            E_INVALIDARG,
                            "window is minimized. Restore it before sharing.",
                        ));
                    }
                    return Err(error);
                }
            };
        let pool_size = item.Size()?;
        if pool_size.Width <= 0 || pool_size.Height <= 0 {
            // SAFETY: IsIconic only queries the borrowed HWND state without mutating it.
            if unsafe { IsIconic(target.window.handle()).as_bool() } {
                return Err(Error::new(
                    E_INVALIDARG,
                    "window is minimized. Restore it before sharing.",
                ));
            }
            return Err(Error::from_hresult(E_INVALIDARG));
        }
        let detected_hdr = detect_window_hdr(target.window, device);
        let (pool, pixel_format, hdr_meta) = if detected_hdr.is_hdr {
            match Direct3D11CaptureFramePool::CreateFreeThreaded(
                &device.runtime,
                DirectXPixelFormat::R16G16B16A16Float,
                2,
                pool_size,
            ) {
                Ok(pool) => (pool, DirectXPixelFormat::R16G16B16A16Float, detected_hdr),
                Err(error) => {
                    tracing::debug!(%error, "FP16 HDR capture unavailable; falling back to BGRA8");
                    let pool = Direct3D11CaptureFramePool::CreateFreeThreaded(
                        &device.runtime,
                        DirectXPixelFormat::B8G8R8A8UIntNormalized,
                        2,
                        pool_size,
                    )?;
                    (
                        pool,
                        DirectXPixelFormat::B8G8R8A8UIntNormalized,
                        HdrDisplayMeta::default(),
                    )
                }
            }
        } else {
            let pool = Direct3D11CaptureFramePool::CreateFreeThreaded(
                &device.runtime,
                DirectXPixelFormat::B8G8R8A8UIntNormalized,
                2,
                pool_size,
            )?;
            (
                pool,
                DirectXPixelFormat::B8G8R8A8UIntNormalized,
                HdrDisplayMeta::default(),
            )
        };
        let session = pool.CreateCaptureSession(&item)?;
        if let Err(error) = session.SetIsBorderRequired(false) {
            tracing::debug!(%error, "Capture border remains enabled");
        }
        let is_closed = Arc::new(AtomicBool::new(false));
        let closed = Arc::clone(&is_closed);
        let closed_token = item.Closed(&TypedEventHandler::new(move |_, _| {
            closed.store(true, Ordering::Release);
            Ok(())
        }))?;
        let capture = Self {
            target,
            item,
            pool,
            session,
            closed_token,
            is_closed,
            pool_size,
            pixel_format,
            latest_format: DXGI_FORMAT_UNKNOWN,
            hdr_meta,
            tone_tracker: ToneMapTracker::new(hdr_meta.peak_ratio()),
            latest: None,
            view: None,
            size: SourceSize::default(),
            frames_arrived: 0,
            last_error: None,
        };
        capture.session.StartCapture()?;
        Ok(capture)
    }

    pub fn status(&self) -> SourceStatus {
        SourceStatus {
            window: self.target.window,
            title: self.target.title.clone(),
            size: self.size,
            has_frame: self.view.is_some(),
            frames_arrived: self.frames_arrived,
            last_error: self.last_error.clone(),
        }
    }

    pub fn is_closed(&self) -> bool {
        self.is_closed.load(Ordering::Acquire)
    }
    pub fn window(&self) -> WindowId {
        self.target.window
    }
    pub(super) fn size(&self) -> SourceSize {
        self.size
    }
    pub(super) fn view(&self) -> Option<&ID3D11ShaderResourceView> {
        self.view.as_ref()
    }
    pub(super) fn hdr_meta(&self) -> HdrDisplayMeta {
        self.hdr_meta
    }
    pub(super) fn smoothed_peak_ratio(&mut self, dt_seconds: f32) -> f32 {
        self.tone_tracker
            .update(self.hdr_meta.peak_ratio(), dt_seconds)
    }

    pub fn poll(&mut self, device: &Device) -> Result<()> {
        let result = self.poll_frames(device);
        if let Err(error) = &result {
            if !is_alive(self.target.window) {
                self.is_closed.store(true, Ordering::Release);
            }
            let message = error.to_string();
            if self.last_error.as_ref() != Some(&message) {
                tracing::debug!(%error, window = self.target.window.value(), "Could not read capture frame");
                self.last_error = Some(message);
            }
        }
        result
    }

    fn poll_frames(&mut self, device: &Device) -> Result<()> {
        for _ in 0..2 {
            let frame = match self.pool.TryGetNextFrame() {
                Ok(frame) => Frame(frame),
                Err(error) if error.code().is_ok() => return Ok(()),
                Err(error) => return Err(error),
            };
            self.frames_arrived = self.frames_arrived.saturating_add(1);
            let content = frame.0.ContentSize()?;
            self.copy_frame(device, &frame.0, content)?;
            drop(frame);
            if content.Width > 0
                && content.Height > 0
                && (content.Width != self.pool_size.Width
                    || content.Height != self.pool_size.Height)
            {
                self.pool
                    .Recreate(&device.runtime, self.pixel_format, 2, content)?;
                self.pool_size = content;
            }
        }
        Ok(())
    }

    fn copy_frame(
        &mut self,
        device: &Device,
        frame: &Direct3D11CaptureFrame,
        content: SizeInt32,
    ) -> Result<()> {
        let surface = frame.Surface()?;
        let access: IDirect3DDxgiInterfaceAccess = surface.cast()?;
        // SAFETY: the frame remains open while its texture is copied; all descriptors and regions fit allocated textures.
        unsafe {
            let source: ID3D11Texture2D = access.GetInterface()?;
            let mut description = D3D11_TEXTURE2D_DESC::default();
            source.GetDesc(&mut description);
            let width = u32::try_from(content.Width.max(1))
                .unwrap_or(1)
                .min(description.Width);
            let height = u32::try_from(content.Height.max(1))
                .unwrap_or(1)
                .min(description.Height);
            let size = SourceSize::new(
                i32::try_from(width).unwrap_or(i32::MAX),
                i32::try_from(height).unwrap_or(i32::MAX),
            );
            if self.latest.is_none()
                || self.size != size
                || self.latest_format != description.Format
            {
                let format = description.Format;
                description.Width = width;
                description.Height = height;
                description.BindFlags = D3D11_BIND_SHADER_RESOURCE.0.cast_unsigned();
                description.Usage = D3D11_USAGE_DEFAULT;
                description.CPUAccessFlags = 0;
                description.MiscFlags = 0;
                let mut texture = None;
                device
                    .device
                    .CreateTexture2D(&description, None, Some(&mut texture))?;
                let texture = texture.ok_or_else(|| Error::from_hresult(E_POINTER))?;
                let mut view = None;
                device
                    .device
                    .CreateShaderResourceView(&texture, None, Some(&mut view))?;
                self.view = view;
                self.latest = Some(texture);
                self.latest_format = format;
                self.size = size;
            }
            let latest = self
                .latest
                .as_ref()
                .ok_or_else(|| Error::from_hresult(E_POINTER))?;
            let region = D3D11_BOX {
                left: 0,
                top: 0,
                front: 0,
                right: width,
                bottom: height,
                back: 1,
            };
            device
                .context
                .CopySubresourceRegion(latest, 0, 0, 0, 0, &source, 0, Some(&region));
        }
        Ok(())
    }
}

impl Drop for Capture {
    fn drop(&mut self) {
        if let Err(error) = self.item.RemoveClosed(self.closed_token) {
            tracing::debug!(%error, "Could not detach capture notification");
        }
        if let Err(error) = self.session.Close() {
            tracing::debug!(%error, "Could not close capture session");
        }
        if let Err(error) = self.pool.Close() {
            tracing::debug!(%error, "Could not close capture frame pool");
        }
    }
}

struct Frame(Direct3D11CaptureFrame);
impl Drop for Frame {
    fn drop(&mut self) {
        if let Err(error) = self.0.Close() {
            tracing::debug!(%error, "Could not release capture frame");
        }
    }
}
