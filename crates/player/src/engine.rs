
use std::path::Path;

use crate::scale::{self, Output, Pipeline, Surface};

use common::Fit;
use windows::Win32::Foundation::{HMODULE, HWND, LPARAM, RECT, WPARAM};
use windows::Win32::Graphics::Direct3D::{
    D3D_DRIVER_TYPE_HARDWARE, D3D_FEATURE_LEVEL_10_0, D3D_FEATURE_LEVEL_10_1, D3D_FEATURE_LEVEL_11_0,
    D3D_FEATURE_LEVEL_11_1,
};
use windows::Win32::Graphics::Direct3D11::{
    D3D11_CREATE_DEVICE_BGRA_SUPPORT, D3D11_CREATE_DEVICE_VIDEO_SUPPORT, D3D11_SDK_VERSION, D3D11CreateDevice,
    ID3D11Device, ID3D11DeviceContext, ID3D11Multithread,
};
use windows::Win32::Graphics::Dxgi::Common::{
    DXGI_ALPHA_MODE_IGNORE, DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_SAMPLE_DESC,
};
use windows::Win32::Graphics::Dxgi::{
    DXGI_PRESENT, DXGI_SCALING_STRETCH, DXGI_SWAP_CHAIN_DESC1, DXGI_SWAP_EFFECT_FLIP_DISCARD,
    DXGI_USAGE_RENDER_TARGET_OUTPUT, IDXGIDevice, IDXGIFactory2,
};
use windows::Win32::Media::MediaFoundation::{
    CLSID_MFMediaEngineClassFactory, IMFAttributes, IMFDXGIDeviceManager, IMFMediaEngine,
    IMFMediaEngineClassFactory, IMFMediaEngineNotify, IMFMediaEngineNotify_Impl, MF_MEDIA_ENGINE_CALLBACK,
    MF_MEDIA_ENGINE_DXGI_MANAGER, MF_MEDIA_ENGINE_EVENT_ERROR, MF_MEDIA_ENGINE_EVENT_LOADEDMETADATA,
    MF_MEDIA_ENGINE_VIDEO_OUTPUT_FORMAT, MF_LOW_LATENCY, MFCreateAttributes, MFCreateDXGIDeviceManager,
};
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance};
use windows::Win32::UI::WindowsAndMessaging::PostMessageW;
use windows::core::{BSTR, Interface, Result, implement};

pub const WM_APP_META: u32 = 0x8000 + 10;
pub const WM_APP_ERROR: u32 = 0x8000 + 11;

pub struct Gpu {
    device: ID3D11Device,
    ctx: ID3D11DeviceContext,
    factory: IDXGIFactory2,
    manager: IMFDXGIDeviceManager,
    pipeline: Pipeline,
}

impl Gpu {
    pub fn new() -> Result<Self> {
        unsafe {
            let levels = [D3D_FEATURE_LEVEL_11_1, D3D_FEATURE_LEVEL_11_0, D3D_FEATURE_LEVEL_10_1, D3D_FEATURE_LEVEL_10_0];
            let mut device = None;
            D3D11CreateDevice(
                None,
                D3D_DRIVER_TYPE_HARDWARE,
                HMODULE::default(),
                D3D11_CREATE_DEVICE_VIDEO_SUPPORT | D3D11_CREATE_DEVICE_BGRA_SUPPORT,
                Some(&levels),
                D3D11_SDK_VERSION,
                Some(&mut device),
                None,
                None,
            )?;
            let device = device.expect("D3D11CreateDevice gave a device");
            let _ = device.cast::<ID3D11Multithread>()?.SetMultithreadProtected(true);

            let factory: IDXGIFactory2 = device.cast::<IDXGIDevice>()?.GetAdapter()?.GetParent()?;

            let mut token = 0u32;
            let mut manager = None;
            MFCreateDXGIDeviceManager(&mut token, &mut manager)?;
            let manager = manager.expect("MFCreateDXGIDeviceManager gave a manager");
            manager.ResetDevice(&device, token)?;
            let ctx = device.GetImmediateContext()?;
            let pipeline = Pipeline::new(&device)?;
            Ok(Self { device, ctx, factory, manager, pipeline })
        }
    }

    pub fn output(&self, hwnd: HWND, width: u32, height: u32) -> Result<Output> {
        let desc = DXGI_SWAP_CHAIN_DESC1 {
            Width: width,
            Height: height,
            Format: DXGI_FORMAT_B8G8R8A8_UNORM,
            SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
            BufferUsage: DXGI_USAGE_RENDER_TARGET_OUTPUT,
            BufferCount: 2,
            Scaling: DXGI_SCALING_STRETCH,
            SwapEffect: DXGI_SWAP_EFFECT_FLIP_DISCARD,
            AlphaMode: DXGI_ALPHA_MODE_IGNORE,
            ..Default::default()
        };
        let chain = unsafe { self.factory.CreateSwapChainForHwnd(&self.device, hwnd, &desc, None, None)? };
        Output::new(&self.device, chain, width, height)
    }
}

#[implement(IMFMediaEngineNotify)]
struct Notify {
    hwnd: isize,
    tag: usize,
}

impl IMFMediaEngineNotify_Impl for Notify_Impl {
    fn EventNotify(&self, event: u32, _param1: usize, _param2: u32) -> Result<()> {
        let msg = if event == MF_MEDIA_ENGINE_EVENT_LOADEDMETADATA.0 as u32 {
            WM_APP_META
        } else if event == MF_MEDIA_ENGINE_EVENT_ERROR.0 as u32 {
            WM_APP_ERROR
        } else {
            return Ok(());
        };
        unsafe {
            let _ = PostMessageW(Some(HWND(self.hwnd as *mut _)), msg, WPARAM(self.tag), LPARAM(0));
        }
        Ok(())
    }
}

pub struct Engine {
    me: IMFMediaEngine,
    playing: bool,
    last_pts: i64,
    video: Option<(u32, u32)>,
    frame: Option<Surface>,
    pending_seek: Option<f64>,
}

impl Engine {
    pub fn new(notify_hwnd: HWND, tag: usize, path: &Path, gpu: &Gpu, start_at: f64) -> Result<Self> {
        unsafe {
            let factory: IMFMediaEngineClassFactory =
                CoCreateInstance(&CLSID_MFMediaEngineClassFactory, None, CLSCTX_INPROC_SERVER)?;

            let mut attrs: Option<IMFAttributes> = None;
            MFCreateAttributes(&mut attrs, 3)?;
            let attrs = attrs.expect("MFCreateAttributes gave attributes");

            let notify: IMFMediaEngineNotify = Notify { hwnd: notify_hwnd.0 as isize, tag }.into();
            attrs.SetUnknown(&MF_MEDIA_ENGINE_CALLBACK, &notify)?;
            attrs.SetUnknown(&MF_MEDIA_ENGINE_DXGI_MANAGER, &gpu.manager)?;
            attrs.SetUINT32(&MF_MEDIA_ENGINE_VIDEO_OUTPUT_FORMAT, DXGI_FORMAT_B8G8R8A8_UNORM.0 as u32)?;
            attrs.SetUINT32(&MF_LOW_LATENCY, 1)?;

            let me = factory.CreateInstance(0, &attrs)?;
            me.SetMuted(true)?;
            me.SetLoop(true)?;
            me.SetAutoPlay(true)?;
            me.SetSource(&BSTR::from(path.to_string_lossy().as_ref()))?;
            me.Play()?;
            Ok(Self { me, playing: true, last_pts: -1, video: None, frame: None, pending_seek: (start_at > 0.0).then_some(start_at) })
        }
    }

    pub fn on_metadata(&mut self) {
        let (mut w, mut h) = (0u32, 0u32);
        unsafe {
            if self.me.GetNativeVideoSize(Some(&mut w), Some(&mut h)).is_ok() && w > 0 && h > 0 {
                self.video = Some((w, h));
            }
            if let Some(t) = self.pending_seek.take() {
                let _ = self.me.SetCurrentTime(t);
            }
        }
    }

    pub fn time(&self) -> f64 {
        unsafe { self.me.GetCurrentTime() }
    }

    pub fn is_playing(&self) -> bool {
        self.playing
    }

    pub fn set_playing(&mut self, play: bool) {
        if play == self.playing {
            return;
        }
        unsafe {
            let ok = if play { self.me.Play() } else { self.me.Pause() };
            if ok.is_ok() {
                self.playing = play;
            }
        }
    }

    pub fn tick(&mut self, gpu: &Gpu) -> Result<bool> {
        let Some((vw, vh)) = self.video else { return Ok(false) };
        unsafe {
            match self.me.OnVideoStreamTick() {
                Ok(pts) if pts != self.last_pts => self.last_pts = pts,
                _ => return Ok(false),
            }
            if self.frame.as_ref().is_none_or(|f| (f.width, f.height) != (vw, vh)) {
                self.frame = Some(Surface::new(&gpu.device, vw, vh)?);
            }
            let frame = self.frame.as_ref().expect("frame was just created");
            let full = RECT { left: 0, top: 0, right: vw as i32, bottom: vh as i32 };
            self.me.TransferVideoFrame(&frame.tex, None, &full, None)?;
        }
        Ok(true)
    }

    pub fn draw(&self, gpu: &Gpu, out: &Output, fit: Fit, sharpness: f32) -> Result<()> {
        let (Some((vw, vh)), Some(frame)) = (self.video, self.frame.as_ref()) else { return Ok(()) };
        let (w, h) = (out.width as f32, out.height as f32);
        let (vw, vh) = (vw as f32, vh as f32);
        let (src, dst) = match fit {
            Fit::Cover => {
                let s = (w / vw).max(h / vh);
                let fx = (w / (vw * s)).min(1.0);
                let fy = (h / (vh * s)).min(1.0);
                ([(1.0 - fx) / 2.0, (1.0 - fy) / 2.0, fx, fy], [0.0, 0.0, w, h])
            }
            Fit::Contain => {
                let s = (w / vw).min(h / vh);
                let (dw, dh) = ((vw * s).round(), (vh * s).round());
                ([0.0, 0.0, 1.0, 1.0], [((w - dw) / 2.0).floor(), ((h - dh) / 2.0).floor(), dw, dh])
            }
        };
        scale::draw(&gpu.ctx, &gpu.pipeline, frame, out, src, dst, sharpness);
        unsafe { out.chain.Present(1, DXGI_PRESENT(0)).ok() }
    }
}

impl Drop for Engine {
    fn drop(&mut self) {
        unsafe {
            let _ = self.me.Shutdown();
        }
    }
}
