use super::{Capture, Device, SourceStatus};
use crate::native::{WindowId, enumeration::CaptureTarget};
use multiwindowshare_core::{
    grid_layout::{self, SourceSize, Tile},
    settled_size::SettledSize,
};
use num_traits::ToPrimitive;
use std::time::{Duration, Instant};
use windows::{
    Win32::{
        Foundation::{CloseHandle, E_INVALIDARG, E_POINTER, HANDLE},
        Graphics::{
            Direct3D::D3D_PRIMITIVE_TOPOLOGY_TRIANGLELIST,
            Direct3D11::*,
            Dxgi::{Common::*, *},
        },
        System::Threading::WaitForSingleObjectEx,
    },
    core::{Error, Interface, Result},
};

#[repr(C)]
#[derive(Clone, Copy)]
struct TileColorConstants {
    is_hdr: f32,
    sdr_white_scale: f32,
    peak_ratio: f32,
    pad: f32,
}

pub struct Compositor {
    device: Device,
    sources: Vec<Capture>,
    swap_chain: IDXGISwapChain1,
    render_target: Option<ID3D11RenderTargetView>,
    vertex_shader: ID3D11VertexShader,
    pixel_shader: ID3D11PixelShader,
    sampler: ID3D11SamplerState,
    tile_constants: ID3D11Buffer,
    frame_ready: HANDLE,
    canvas: SourceSize,
    stream_box: SourceSize,
    last_sizes: Vec<SourceSize>,
    fitted: SourceSize,
    fitted_tiles: Vec<Tile>,
    tiles: Vec<Tile>,
    settled: SettledSize,
    started: Instant,
    last_render: Instant,
    is_layout_stale: bool,
}

impl Compositor {
    pub(crate) fn present_solid(&self, color: &[f32; 4]) -> Result<()> {
        let target = self
            .render_target
            .as_ref()
            .ok_or_else(|| Error::from_hresult(E_POINTER))?;
        // SAFETY: this synthetic source clears and presents only its owned render target and swap chain.
        unsafe {
            self.device.context.ClearRenderTargetView(target, color);
            self.swap_chain.Present(0, DXGI_PRESENT(0)).ok()
        }
    }

    pub(crate) fn resize_synthetic(&mut self, size: SourceSize) -> Result<()> {
        self.resize(size)
    }

    pub(crate) fn tile_colors(&self) -> Result<Vec<[u8; 4]>> {
        let points: Vec<_> = self
            .tiles
            .iter()
            .map(|tile| (tile.left + tile.width / 2, tile.top + tile.height / 2))
            .collect();
        // SAFETY: the owned backbuffer remains live for the readback on the render thread.
        let texture: ID3D11Texture2D = unsafe { self.swap_chain.GetBuffer(0)? };
        self.device.colors(&texture, &points)
    }
    pub fn new(window: WindowId, stream_box: SourceSize) -> Result<Self> {
        if !(2..=16384).contains(&stream_box.width) || !(2..=16384).contains(&stream_box.height) {
            return Err(Error::from_hresult(E_INVALIDARG));
        }
        let device = Device::new()?;
        // SAFETY: the live HWND and device are borrowed while each API creates its owned COM resource from initialized descriptors.
        unsafe {
            let dxgi_device: IDXGIDevice = device.device.cast()?;
            let factory: IDXGIFactory2 = dxgi_device.GetAdapter()?.GetParent()?;
            let description = DXGI_SWAP_CHAIN_DESC1 {
                Width: stream_box.width.cast_unsigned(),
                Height: stream_box.height.cast_unsigned(),
                Format: DXGI_FORMAT_B8G8R8A8_UNORM,
                SampleDesc: DXGI_SAMPLE_DESC {
                    Count: 1,
                    Quality: 0,
                },
                BufferUsage: DXGI_USAGE_RENDER_TARGET_OUTPUT,
                BufferCount: 2,
                Scaling: DXGI_SCALING_STRETCH,
                SwapEffect: DXGI_SWAP_EFFECT_FLIP_DISCARD,
                AlphaMode: DXGI_ALPHA_MODE_IGNORE,
                Flags: DXGI_SWAP_CHAIN_FLAG_FRAME_LATENCY_WAITABLE_OBJECT
                    .0
                    .cast_unsigned(),
                ..Default::default()
            };
            let swap_chain = factory.CreateSwapChainForHwnd(
                &device.device,
                window.handle(),
                &description,
                None,
                None,
            )?;
            let chain2: IDXGISwapChain2 = swap_chain.cast()?;
            chain2.SetMaximumFrameLatency(1)?;
            let render_target = render_target(&device, &swap_chain)?;
            let mut vertex_shader = None;
            device.device.CreateVertexShader(
                include_bytes!(concat!(env!("OUT_DIR"), "/grid.vertex.bin")),
                None,
                Some(&mut vertex_shader),
            )?;
            let mut pixel_shader = None;
            device.device.CreatePixelShader(
                include_bytes!(concat!(env!("OUT_DIR"), "/grid.pixel.bin")),
                None,
                Some(&mut pixel_shader),
            )?;
            let mut sampler = None;
            device.device.CreateSamplerState(
                &D3D11_SAMPLER_DESC {
                    Filter: D3D11_FILTER_MIN_MAG_MIP_LINEAR,
                    AddressU: D3D11_TEXTURE_ADDRESS_CLAMP,
                    AddressV: D3D11_TEXTURE_ADDRESS_CLAMP,
                    AddressW: D3D11_TEXTURE_ADDRESS_CLAMP,
                    ComparisonFunc: D3D11_COMPARISON_NEVER,
                    MaxLOD: f32::MAX,
                    ..Default::default()
                },
                Some(&mut sampler),
            )?;
            let mut tile_constants = None;
            device.device.CreateBuffer(
                &D3D11_BUFFER_DESC {
                    ByteWidth: u32::try_from(std::mem::size_of::<TileColorConstants>())
                        .unwrap_or(16),
                    Usage: D3D11_USAGE_DYNAMIC,
                    BindFlags: D3D11_BIND_CONSTANT_BUFFER.0.cast_unsigned(),
                    CPUAccessFlags: D3D11_CPU_ACCESS_WRITE.0.cast_unsigned(),
                    MiscFlags: 0,
                    StructureByteStride: 0,
                },
                None,
                Some(&mut tile_constants),
            )?;
            let now = Instant::now();
            Ok(Self {
                device,
                sources: Vec::new(),
                swap_chain,
                render_target: Some(render_target),
                vertex_shader: vertex_shader.ok_or_else(|| Error::from_hresult(E_POINTER))?,
                pixel_shader: pixel_shader.ok_or_else(|| Error::from_hresult(E_POINTER))?,
                sampler: sampler.ok_or_else(|| Error::from_hresult(E_POINTER))?,
                tile_constants: tile_constants.ok_or_else(|| Error::from_hresult(E_POINTER))?,
                frame_ready: chain2.GetFrameLatencyWaitableObject(),
                canvas: stream_box,
                stream_box,
                last_sizes: Vec::new(),
                fitted: SourceSize::default(),
                fitted_tiles: Vec::new(),
                tiles: Vec::new(),
                settled: SettledSize::new(Duration::from_millis(300)),
                started: now,
                last_render: now,
                is_layout_stale: true,
            })
        }
    }

    pub fn add_source(&mut self, target: CaptureTarget) -> Result<()> {
        if !self
            .sources
            .iter()
            .any(|source| source.window() == target.window)
        {
            self.sources.push(Capture::new(target, &self.device)?);
            self.is_layout_stale = true;
        }
        Ok(())
    }

    pub fn remove_source(&mut self, window: WindowId) {
        self.sources.retain(|source| source.window() != window);
        self.is_layout_stale = true;
    }

    pub fn set_stream_box(&mut self, size: SourceSize) {
        if (2..=16384).contains(&size.width)
            && (2..=16384).contains(&size.height)
            && self.stream_box != size
        {
            self.stream_box = size;
            self.is_layout_stale = true;
        }
    }
    pub fn canvas(&self) -> SourceSize {
        self.canvas
    }
    pub fn statuses(&self) -> Vec<SourceStatus> {
        self.sources.iter().map(Capture::status).collect()
    }
    pub fn tiles(&self) -> &[Tile] {
        &self.tiles
    }
    pub fn is_device_lost(&self) -> bool {
        self.device.is_lost()
    }

    pub fn wait_for_frame(&self, timeout: Duration) {
        // SAFETY: the frame-latency event is owned by this live compositor; the bounded wait never resets a device.
        unsafe {
            WaitForSingleObjectEx(
                self.frame_ready,
                u32::try_from(timeout.as_millis()).unwrap_or(u32::MAX),
                true,
            );
        }
    }

    pub fn render(&mut self) -> Result<Vec<WindowId>> {
        let closed = self
            .sources
            .iter()
            .filter(|source| source.is_closed())
            .map(Capture::window)
            .collect();
        self.sources.retain(|source| !source.is_closed());
        for source in &mut self.sources {
            if let Err(error) = source.poll(&self.device)
                && self.device.is_lost()
            {
                return Err(error);
            }
        }
        self.update_layout()?;
        let dt_seconds = self.last_render.elapsed().as_secs_f32();
        self.last_render = Instant::now();
        let target = self
            .render_target
            .as_ref()
            .ok_or_else(|| Error::from_hresult(E_POINTER))?;
        // SAFETY: every shader/view/buffer belongs to this device; mapped constant memory is written within bounds before unmap.
        unsafe {
            self.device
                .context
                .OMSetRenderTargets(Some(&[Some(target.clone())]), None);
            self.device
                .context
                .ClearRenderTargetView(target, &[0.0, 0.0, 0.0, 1.0]);
            self.device
                .context
                .IASetPrimitiveTopology(D3D_PRIMITIVE_TOPOLOGY_TRIANGLELIST);
            self.device.context.VSSetShader(&self.vertex_shader, None);
            self.device.context.PSSetShader(&self.pixel_shader, None);
            self.device
                .context
                .PSSetSamplers(0, Some(&[Some(self.sampler.clone())]));
            self.device
                .context
                .PSSetConstantBuffers(0, Some(&[Some(self.tile_constants.clone())]));
            for (source, tile) in self.sources.iter_mut().zip(&self.tiles) {
                let hdr = source.hdr_meta();
                let peak_ratio = source.smoothed_peak_ratio(dt_seconds);
                if let Some(view) = source.view() {
                    let constants = TileColorConstants {
                        is_hdr: if hdr.is_hdr { 1.0 } else { 0.0 },
                        sdr_white_scale: hdr.sdr_white_scale(),
                        peak_ratio,
                        pad: 0.0,
                    };
                    let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
                    self.device.context.Map(
                        &self.tile_constants,
                        0,
                        D3D11_MAP_WRITE_DISCARD,
                        0,
                        Some(&mut mapped),
                    )?;
                    if !mapped.pData.is_null() {
                        mapped.pData.cast::<TileColorConstants>().write(constants);
                    }
                    self.device.context.Unmap(&self.tile_constants, 0);
                    self.device.context.RSSetViewports(Some(&[D3D11_VIEWPORT {
                        TopLeftX: tile.left.to_f32().unwrap_or_default(),
                        TopLeftY: tile.top.to_f32().unwrap_or_default(),
                        Width: tile.width.to_f32().unwrap_or_default(),
                        Height: tile.height.to_f32().unwrap_or_default(),
                        MinDepth: 0.0,
                        MaxDepth: 1.0,
                    }]));
                    self.device
                        .context
                        .PSSetShaderResources(0, Some(&[Some(view.clone())]));
                    self.device.context.Draw(3, 0);
                }
            }
            self.device.context.PSSetShaderResources(0, Some(&[None]));
            self.device.context.PSSetConstantBuffers(0, Some(&[None]));
            self.swap_chain.Present(1, DXGI_PRESENT(0)).ok()?;
        }
        Ok(closed)
    }

    fn update_layout(&mut self) -> Result<()> {
        let changed = self.is_layout_stale
            || self.sources.len() != self.last_sizes.len()
            || self
                .sources
                .iter()
                .zip(&self.last_sizes)
                .any(|(source, size)| source.size() != *size);
        if changed {
            self.last_sizes = self.sources.iter().map(Capture::size).collect();
            let fitted = grid_layout::fit(
                &self.last_sizes,
                self.stream_box.width,
                self.stream_box.height,
            );
            self.fitted = SourceSize::new(fitted.width, fitted.height);
            self.fitted_tiles = fitted.tiles;
            self.is_layout_stale = false;
        }
        let resized = self.settled.offer(self.fitted, self.started.elapsed())
            && self.settled.size() != self.canvas;
        if resized {
            self.resize(self.settled.size())?;
        }
        if changed || resized {
            self.tiles = if self.canvas == self.fitted {
                self.fitted_tiles.clone()
            } else {
                grid_layout::compute(&self.last_sizes, self.canvas.width, self.canvas.height)
            };
        }
        Ok(())
    }

    fn resize(&mut self, size: SourceSize) -> Result<()> {
        // SAFETY: all references to the old backbuffer are unbound and released before ResizeBuffers; the new dimensions are fitted positive sizes.
        unsafe {
            self.device.context.OMSetRenderTargets(None, None);
            self.render_target = None;
            self.swap_chain.ResizeBuffers(
                0,
                size.width.cast_unsigned(),
                size.height.cast_unsigned(),
                DXGI_FORMAT_UNKNOWN,
                DXGI_SWAP_CHAIN_FLAG_FRAME_LATENCY_WAITABLE_OBJECT,
            )?;
        }
        self.render_target = Some(render_target(&self.device, &self.swap_chain)?);
        self.canvas = size;
        Ok(())
    }
}

fn render_target(device: &Device, swap_chain: &IDXGISwapChain1) -> Result<ID3D11RenderTargetView> {
    // SAFETY: the buffer and returned render view belong to the live swap chain/device and retain their own COM references.
    unsafe {
        let buffer: ID3D11Texture2D = swap_chain.GetBuffer(0)?;
        let mut target = None;
        device
            .device
            .CreateRenderTargetView(&buffer, None, Some(&mut target))?;
        target.ok_or_else(|| Error::from_hresult(E_POINTER))
    }
}

impl Drop for Compositor {
    fn drop(&mut self) {
        self.sources.clear();
        // SAFETY: clearing the owned context releases bindings before COM resources drop; the waitable handle is closed exactly once.
        unsafe {
            self.device.context.ClearState();
            self.device.context.Flush();
            if let Err(error) = CloseHandle(self.frame_ready) {
                tracing::debug!(%error, "Could not close frame signal");
            }
        }
    }
}
