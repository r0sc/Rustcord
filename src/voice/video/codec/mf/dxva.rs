//! GPU decoding through Windows' own H.264 decoder: the transform every Windows ships is a
//! synchronous one that decodes on the graphics card (DXVA) once it is handed a Direct3D 11
//! device. Many PCs list no hardware decoder transform of their own (AMD, NVIDIA), so this is
//! what "hardware decoding" means there. Output comes as NV12 textures; `Gpu::read` copies one
//! into a staging texture and reads it back to system memory.

use super::*;
use windows::Win32::Graphics::Direct3D::D3D_DRIVER_TYPE_HARDWARE;
use windows::Win32::Graphics::Direct3D11::{
    D3D11_CPU_ACCESS_READ, D3D11_CREATE_DEVICE_VIDEO_SUPPORT, D3D11_MAP_READ, D3D11_MAPPED_SUBRESOURCE, D3D11_SDK_VERSION, D3D11_TEXTURE2D_DESC, D3D11_USAGE_STAGING,
    D3D11CreateDevice, ID3D11Device, ID3D11DeviceContext, ID3D11Multithread, ID3D11Texture2D,
};
use windows::Win32::Graphics::Dxgi::IDXGIAdapter;
use windows::Win32::Media::MediaFoundation::{IMFDXGIBuffer, IMFDXGIDeviceManager, MF_SA_D3D11_AWARE, MFCreateDXGIDeviceManager, MFT_MESSAGE_SET_D3D_MANAGER};

/// The graphics card's Direct3D device, shared with the decoder through a device manager.
pub(super) struct Gpu {
    ctx: ID3D11DeviceContext,
    mgr: IMFDXGIDeviceManager,
    device: ID3D11Device,
    staging: Option<(ID3D11Texture2D, (u32, u32))>,
}

// SAFETY: the device is made multithread-protected and the one owner (a receive thread) uses it at a time.
unsafe impl Send for Gpu {}

impl Gpu {
    pub fn new() -> Result<Gpu, String> {
        // SAFETY: plain COM calls; every out-pointer is a local.
        unsafe {
            let (mut device, mut ctx) = (None, None);
            D3D11CreateDevice(None::<&IDXGIAdapter>, D3D_DRIVER_TYPE_HARDWARE, Default::default(), D3D11_CREATE_DEVICE_VIDEO_SUPPORT, None, D3D11_SDK_VERSION, Some(&raw mut device), None, Some(&raw mut ctx))
                .map_err(err("No Direct3D device"))?;
            let (device, ctx) = (device.ok_or("No Direct3D device.")?, ctx.ok_or("No Direct3D device.")?);
            if let Ok(mt) = device.cast::<ID3D11Multithread>() {
                let _ = mt.SetMultithreadProtected(true);
            }
            let (mut token, mut mgr) = (0u32, None);
            MFCreateDXGIDeviceManager(&raw mut token, &raw mut mgr).map_err(err("No device manager"))?;
            let mgr: IMFDXGIDeviceManager = mgr.ok_or("No device manager.")?;
            mgr.ResetDevice(&device, token).map_err(err("The device manager refused the device"))?;
            Ok(Gpu { ctx, mgr, device, staging: None })
        }
    }

    /// Give `t` the device; false when the transform cannot use one (it then decodes in software, which openh264 does as well).
    pub fn attach(&self, t: &IMFTransform) -> Result<(), String> {
        // SAFETY: plain COM calls; the message carries the manager's interface pointer, which outlives the call.
        unsafe {
            if !t.GetAttributes().and_then(|a| a.GetUINT32(&MF_SA_D3D11_AWARE)).is_ok_and(|v| v != 0) {
                return Err("The decoder cannot use the graphics card.".into());
            }
            t.ProcessMessage(MFT_MESSAGE_SET_D3D_MANAGER, self.mgr.as_raw() as usize).map_err(err("The decoder refused the graphics card"))
        }
    }

    /// An output texture of the decoder as bytes: (NV12 data, row pitch, rows before the chroma plane).
    pub fn read(&mut self, s: &IMFSample) -> Result<(Vec<u8>, usize, usize), String> {
        // SAFETY: the mapped memory is valid until Unmap and `pitch * rows * 3 / 2` bytes long (NV12 of that texture).
        unsafe {
            let dxgi: IMFDXGIBuffer = s.GetBufferByIndex(0).and_then(|b| b.cast()).map_err(err("The picture is not a texture"))?;
            let mut raw = std::ptr::null_mut();
            dxgi.GetResource(&ID3D11Texture2D::IID, &raw mut raw).map_err(err("The picture has no texture"))?;
            let tex = ID3D11Texture2D::from_raw(raw);
            let index = dxgi.GetSubresourceIndex().map_err(err("The picture has no index"))?;
            let mut desc = D3D11_TEXTURE2D_DESC::default();
            tex.GetDesc(&raw mut desc);
            if self.staging.as_ref().is_none_or(|(_, size)| *size != (desc.Width, desc.Height)) {
                let mut sd = desc;
                (sd.Usage, sd.BindFlags, sd.MiscFlags, sd.ArraySize, sd.MipLevels, sd.CPUAccessFlags) = (D3D11_USAGE_STAGING, 0, 0, 1, 1, D3D11_CPU_ACCESS_READ.0 as u32);
                let mut t = None;
                self.device.CreateTexture2D(&raw const sd, None, Some(&raw mut t)).map_err(err("No staging texture"))?;
                self.staging = Some((t.ok_or("No staging texture.")?, (desc.Width, desc.Height)));
            }
            let staging = &self.staging.as_ref().ok_or("no staging")?.0;
            self.ctx.CopySubresourceRegion(staging, 0, 0, 0, 0, &tex, index, None);
            let mut map = D3D11_MAPPED_SUBRESOURCE::default();
            self.ctx.Map(staging, 0, D3D11_MAP_READ, 0, Some(&raw mut map)).map_err(err("Could not read the picture"))?;
            let (pitch, rows) = (map.RowPitch as usize, desc.Height as usize);
            let bytes = std::slice::from_raw_parts(map.pData.cast::<u8>(), pitch * rows * 3 / 2).to_vec();
            self.ctx.Unmap(staging, 0);
            Ok((bytes, pitch, rows))
        }
    }
}

/// The name the settings page shows for GPU decoding through Windows' decoder, None when this PC has no Direct3D device or the decoder cannot use it.
pub fn name() -> Option<String> {
    let (act, name) = enumerate(MFT_CATEGORY_VIDEO_DECODER, Kind::Software, MFVideoFormat_H264, MFVideoFormat_NV12).into_iter().next()?;
    let gpu = Gpu::new().ok()?;
    let m = Mft::open(&act, name.clone()).ok()?;
    gpu.attach(&m.t).ok()?;
    Some(format!("{name} (GPU)"))
}
