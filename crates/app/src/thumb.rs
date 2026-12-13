
use std::path::Path;

use windows::Win32::Media::MediaFoundation::{
    IMFAttributes, MF_MT_DEFAULT_STRIDE, MF_MT_FRAME_SIZE, MF_MT_MAJOR_TYPE, MF_MT_SUBTYPE,
    MF_SOURCE_READER_ENABLE_VIDEO_PROCESSING, MF_SOURCE_READER_FIRST_VIDEO_STREAM, MF_SOURCE_READERF_ENDOFSTREAM,
    MFCreateAttributes, MFCreateMediaType, MFCreateSourceReaderFromURL, MFMediaType_Video, MFVideoFormat_RGB32,
};
use windows::Win32::System::Com::StructuredStorage::PROPVARIANT;
use windows::Win32::System::Variant::VT_I8;
use windows::core::{GUID, HSTRING};

const THUMB_W: u32 = 640;
pub const HERO_W: u32 = 1920;

pub fn extract(video: &Path, out: &Path) -> Result<(), String> {
    extract_width(video, out, THUMB_W)
}

pub fn extract_width(video: &Path, out: &Path, width: u32) -> Result<(), String> {
    let (w, h, rgba) = unsafe { read_frame(video) }.map_err(|e| e.to_string())?;
    let img = image::RgbaImage::from_raw(w, h, rgba).ok_or("bad frame")?;
    let width = width.min(w);
    let th = (width as f32 * h as f32 / w as f32).round().max(1.0) as u32;
    let small = image::imageops::resize(&img, width, th, image::imageops::FilterType::Triangle);
    let rgb = image::DynamicImage::ImageRgba8(small).to_rgb8();
    rgb.save_with_format(out, image::ImageFormat::Jpeg).map_err(|e| e.to_string())
}

unsafe fn read_frame(video: &Path) -> windows::core::Result<(u32, u32, Vec<u8>)> {
    unsafe {
        let mut attrs: Option<IMFAttributes> = None;
        MFCreateAttributes(&mut attrs, 1)?;
        let attrs = attrs.expect("MFCreateAttributes gave attributes");
        attrs.SetUINT32(&MF_SOURCE_READER_ENABLE_VIDEO_PROCESSING, 1)?;
        let reader = MFCreateSourceReaderFromURL(&HSTRING::from(video.as_os_str()), &attrs)?;

        let stream = MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32;
        let mt = MFCreateMediaType()?;
        mt.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)?;
        mt.SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_RGB32)?;
        reader.SetCurrentMediaType(stream, None, &mt)?;

        let cur = reader.GetCurrentMediaType(stream)?;
        let size = cur.GetUINT64(&MF_MT_FRAME_SIZE)?;
        let (w, h) = ((size >> 32) as u32, (size & 0xFFFF_FFFF) as u32);
        let stride = cur.GetUINT32(&MF_MT_DEFAULT_STRIDE).map(|s| s as i32).unwrap_or(w as i32 * 4);

        let mut pos = PROPVARIANT::default();
        (*pos.Anonymous.Anonymous).vt = VT_I8;
        (*pos.Anonymous.Anonymous).Anonymous.hVal = 10_000_000;
        let _ = reader.SetCurrentPosition(&GUID::zeroed(), &pos);

        for _ in 0..60 {
            let mut flags = 0u32;
            let mut sample = None;
            reader.ReadSample(stream, 0, None, Some(&mut flags), None, Some(&mut sample))?;
            if flags & MF_SOURCE_READERF_ENDOFSTREAM.0 as u32 != 0 {
                break;
            }
            let Some(sample) = sample else { continue };
            let buf = sample.ConvertToContiguousBuffer()?;
            let mut ptr = std::ptr::null_mut();
            let mut len = 0u32;
            buf.Lock(&mut ptr, None, Some(&mut len))?;
            let data = std::slice::from_raw_parts(ptr, len as usize);
            let mut rgba = Vec::with_capacity((w * h * 4) as usize);
            let row = stride.unsigned_abs() as usize;
            for y in 0..h as usize {
                let src_y = if stride < 0 { h as usize - 1 - y } else { y };
                let line = &data[src_y * row..src_y * row + w as usize * 4];
                for px in line.chunks_exact(4) {
                    rgba.extend_from_slice(&[px[2], px[1], px[0], 255]);
                }
            }
            let _ = buf.Unlock();
            return Ok((w, h, rgba));
        }
        Err(windows::core::Error::from_hresult(windows::core::HRESULT(0x80004005u32 as i32)))
    }
}
