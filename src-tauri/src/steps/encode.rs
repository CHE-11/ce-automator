//! Silent H.264 step slideshows through the Windows Media Foundation sink writer.

use std::path::Path;
use std::sync::OnceLock;

use windows::Win32::Foundation::HMODULE;
use windows::Win32::Graphics::Direct3D::D3D_DRIVER_TYPE_HARDWARE;
use windows::Win32::Graphics::Direct3D::D3D_FEATURE_LEVEL_11_0;
use windows::Win32::Graphics::Direct3D11::{
    D3D11_CREATE_DEVICE_BGRA_SUPPORT, D3D11_SDK_VERSION, D3D11CreateDevice,
};
use windows::Win32::Media::MediaFoundation::{
    IMFDXGIDeviceManager, IMFMediaBuffer, IMFSample, IMFSinkWriter, MF_MT_AVG_BITRATE,
    MF_MT_DEFAULT_STRIDE, MF_MT_FRAME_RATE, MF_MT_FRAME_SIZE, MF_MT_INTERLACE_MODE,
    MF_MT_MAJOR_TYPE, MF_MT_PIXEL_ASPECT_RATIO, MF_MT_SUBTYPE, MF_VERSION,
    MFCreateDXGIDeviceManager, MFCreateMediaType, MFCreateMemoryBuffer, MFCreateSample,
    MFCreateSinkWriterFromURL, MFMediaType_Video, MFSTARTUP_NOSOCKET, MFStartup,
    MFVideoFormat_H264, MFVideoFormat_RGB32, MFVideoInterlace_Progressive,
};
use windows::core::{HSTRING, IUnknown};

use super::output_size;

/// Slideshow exports hold each picture. Four frames a second is enough, and the media type uses
/// the same rate so a player shows each sample for as long as it was given.
pub const SLIDE_FPS: u32 = 4;
pub const SLIDE_HNS: i64 = 10_000_000 / SLIDE_FPS as i64;

pub struct Writer {
    writer: IMFSinkWriter,
    video: u32,
    width: u32,
    height: u32,
    /// Kept alive so a hardware encoder can keep using the device.
    _manager: Option<windows::Win32::Media::MediaFoundation::IMFDXGIDeviceManager>,
}

impl Writer {
    /// Video only, at the slideshow rate. A steps export has no microphone track.
    pub fn open_silent(path: &Path, width: u32, height: u32) -> Result<Self, String> {
        mf_startup()?;
        let (width, height) = output_size(width, height, width.max(height));
        if let Ok(writer) = open_configured(path, width, height, true, SLIDE_FPS) {
            return Ok(writer);
        }
        open_configured(path, width, height, false, SLIDE_FPS)
    }

    pub fn size(&self) -> (u32, u32) {
        (self.width, self.height)
    }

    pub fn video(&self, bgra: &[u8], time: i64, duration: i64) -> Result<(), String> {
        let bytes = (self.width as usize) * (self.height as usize) * 4;
        if bgra.len() < bytes {
            return Err("The video frame is the wrong size.".into());
        }
        unsafe {
            let sample = sample_from(&bgra[..bytes], time, duration.max(1))?;
            self.writer.WriteSample(self.video, &sample).map_err(text)
        }
    }

    pub fn finish(self) -> Result<(), String> {
        unsafe { self.writer.Finalize().map_err(text) }
    }
}

fn add_video(writer: &IMFSinkWriter, width: u32, height: u32, fps: u32) -> Result<u32, String> {
    unsafe {
        let output = video_type(width, height, true, fps)?;
        let index = writer.AddStream(&output).map_err(text)?;
        let input = video_type(width, height, false, fps)?;
        writer
            .SetInputMediaType(index, &input, None)
            .map_err(text)?;
        Ok(index)
    }
}

fn video_type(
    width: u32,
    height: u32,
    encoded: bool,
    fps: u32,
) -> Result<windows::Win32::Media::MediaFoundation::IMFMediaType, String> {
    unsafe {
        let kind = MFCreateMediaType().map_err(text)?;
        kind.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)
            .map_err(text)?;
        kind.SetGUID(
            &MF_MT_SUBTYPE,
            if encoded {
                &MFVideoFormat_H264
            } else {
                &MFVideoFormat_RGB32
            },
        )
        .map_err(text)?;
        kind.SetUINT64(&MF_MT_FRAME_SIZE, pack(width, height))
            .map_err(text)?;
        kind.SetUINT64(&MF_MT_FRAME_RATE, pack(fps.max(1), 1))
            .map_err(text)?;
        kind.SetUINT64(&MF_MT_PIXEL_ASPECT_RATIO, pack(1, 1))
            .map_err(text)?;
        kind.SetUINT32(&MF_MT_INTERLACE_MODE, MFVideoInterlace_Progressive.0 as u32)
            .map_err(text)?;
        if encoded {
            let pixels = u64::from(width) * u64::from(height);
            // Screen text falls apart under a low rate. About 8 bits per pixel per second.
            let bitrate = pixels.saturating_mul(8).clamp(12_000_000, 40_000_000) as u32;
            kind.SetUINT32(&MF_MT_AVG_BITRATE, bitrate).map_err(text)?;
        } else {
            kind.SetUINT32(&MF_MT_DEFAULT_STRIDE, width.saturating_mul(4))
                .map_err(text)?;
        }
        Ok(kind)
    }
}

fn sample_from(bytes: &[u8], time: i64, duration: i64) -> Result<IMFSample, String> {
    unsafe {
        let buffer: IMFMediaBuffer = MFCreateMemoryBuffer(bytes.len() as u32).map_err(text)?;
        let mut data = std::ptr::null_mut();
        buffer.Lock(&mut data, None, None).map_err(text)?;
        if !data.is_null() {
            std::ptr::copy_nonoverlapping(bytes.as_ptr(), data, bytes.len());
        }
        buffer.SetCurrentLength(bytes.len() as u32).map_err(text)?;
        buffer.Unlock().map_err(text)?;
        let sample: IMFSample = MFCreateSample().map_err(text)?;
        sample.AddBuffer(&buffer).map_err(text)?;
        sample.SetSampleTime(time.max(0)).map_err(text)?;
        sample.SetSampleDuration(duration.max(1)).map_err(text)?;
        Ok(sample)
    }
}

fn pack(high: u32, low: u32) -> u64 {
    (u64::from(high) << 32) | u64::from(low)
}

fn open_configured(
    path: &Path,
    width: u32,
    height: u32,
    hardware: bool,
    fps: u32,
) -> Result<Writer, String> {
    unsafe {
        let mut attrs = None;
        windows::Win32::Media::MediaFoundation::MFCreateAttributes(&mut attrs, 8).map_err(text)?;
        let manager = hardware.then(hardware_manager).flatten();
        if let Some(attrs) = attrs.as_ref() {
            let _ = attrs.SetUINT32(
                &windows::Win32::Media::MediaFoundation::MF_SINK_WRITER_DISABLE_THROTTLING,
                1,
            );
            let _ = attrs.SetUINT32(&windows::Win32::Media::MediaFoundation::MF_LOW_LATENCY, 1);
            if hardware {
                let _ = attrs.SetUINT32(
                    &windows::Win32::Media::MediaFoundation::MF_READWRITE_ENABLE_HARDWARE_TRANSFORMS,
                    1,
                );
                if let Some(manager) = manager.as_ref() {
                    let _ = attrs.SetUnknown(
                        &windows::Win32::Media::MediaFoundation::MF_SINK_WRITER_D3D_MANAGER,
                        manager,
                    );
                }
            }
        }
        let wide = HSTRING::from(path.to_string_lossy().as_ref());
        let writer = MFCreateSinkWriterFromURL(&wide, None, attrs.as_ref()).map_err(text)?;
        let video = add_video(&writer, width, height, fps)?;
        writer.BeginWriting().map_err(text)?;
        Ok(Writer {
            writer,
            video,
            width,
            height,
            _manager: manager,
        })
    }
}

fn hardware_manager() -> Option<IMFDXGIDeviceManager> {
    unsafe {
        let mut token = 0u32;
        let mut manager = None;
        MFCreateDXGIDeviceManager(&mut token, &mut manager).ok()?;
        let manager = manager?;
        let mut device = None;
        let mut context = None;
        let levels = [D3D_FEATURE_LEVEL_11_0];
        D3D11CreateDevice(
            None,
            D3D_DRIVER_TYPE_HARDWARE,
            HMODULE(std::ptr::null_mut()),
            D3D11_CREATE_DEVICE_BGRA_SUPPORT,
            Some(&levels),
            D3D11_SDK_VERSION,
            Some(&mut device),
            None,
            Some(&mut context),
        )
        .ok()?;
        let device = device?;
        let unknown: IUnknown = windows::core::Interface::cast(&device).ok()?;
        manager.ResetDevice(&unknown, token).ok()?;
        Some(manager)
    }
}

fn mf_startup() -> Result<(), String> {
    static READY: OnceLock<Result<(), String>> = OnceLock::new();
    READY
        .get_or_init(|| unsafe { MFStartup(MF_VERSION, MFSTARTUP_NOSOCKET).map_err(text) })
        .clone()
}

fn text(error: windows::core::Error) -> String {
    error.to_string()
}
