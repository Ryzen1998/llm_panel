//! Screenshots on Windows: the whole virtual screen (every monitor, in their layout) with GDI, in
//! physical pixels whatever each monitor's scaling. Windows asks nobody.

use std::ptr::null_mut;
use std::sync::atomic::AtomicBool;

use image::RgbaImage;
use windows_sys::Win32::Graphics::Gdi::{
    BI_RGB, BITMAPINFO, BITMAPINFOHEADER, BitBlt, CAPTUREBLT, CreateCompatibleBitmap, CreateCompatibleDC, DIB_RGB_COLORS, DeleteDC, DeleteObject, GetDC, GetDIBits,
    ReleaseDC, SRCCOPY, SelectObject,
};
use windows_sys::Win32::UI::HiDpi::{DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetThreadDpiAwarenessContext};
use windows_sys::Win32::UI::WindowsAndMessaging::{GetSystemMetrics, SM_CMONITORS, SM_CXVIRTUALSCREEN, SM_CYVIRTUALSCREEN, SM_XVIRTUALSCREEN, SM_YVIRTUALSCREEN};

use super::{Shot, ShotError};

/// Windows never asks the user first.
pub fn would_ask() -> bool {
    false
}

/// Takes the screenshot. Over at once, so there's nothing for `cancel` to stop.
pub fn capture(_cancel: &AtomicBool) -> Result<Shot, ShotError> {
    // SAFETY: changes this thread's DPI awareness only, and puts it back
    unsafe {
        let mut old = SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        if old.is_null() {
            // before Windows 10 1703
            old = SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE);
        }
        let shot = grab();
        if !old.is_null() {
            SetThreadDpiAwarenessContext(old);
        }
        shot
    }
}

/// The virtual screen's pixels, top row first.
unsafe fn grab() -> Result<Shot, ShotError> {
    let fail = |what: &str| ShotError::Failed(format!("Windows wouldn't give the screen's pixels ({what} failed: {})", std::io::Error::last_os_error()));
    // SAFETY: plain GDI calls on handles made here and freed before returning
    unsafe {
        let (x, y) = (GetSystemMetrics(SM_XVIRTUALSCREEN), GetSystemMetrics(SM_YVIRTUALSCREEN));
        let (w, h) = (GetSystemMetrics(SM_CXVIRTUALSCREEN), GetSystemMetrics(SM_CYVIRTUALSCREEN));
        if w <= 0 || h <= 0 {
            return Err(ShotError::Failed("Windows reports no screen (no desktop in this session)".into()));
        }
        let screen = GetDC(null_mut());
        if screen.is_null() {
            return Err(fail("GetDC"));
        }
        let mem = CreateCompatibleDC(screen);
        let bmp = if mem.is_null() { null_mut() } else { CreateCompatibleBitmap(screen, w, h) };
        let mut data = vec![0u8; w as usize * h as usize * 4];
        let mut result = Err(fail(if mem.is_null() { "CreateCompatibleDC" } else { "CreateCompatibleBitmap" }));
        if !bmp.is_null() {
            let old = SelectObject(mem, bmp);
            // CAPTUREBLT: layered (see-through) windows too
            let copied = BitBlt(mem, 0, 0, w, h, screen, x, y, SRCCOPY | CAPTUREBLT) != 0;
            SelectObject(mem, old);
            let mut info: BITMAPINFO = std::mem::zeroed();
            info.bmiHeader.biSize = size_of::<BITMAPINFOHEADER>() as u32;
            info.bmiHeader.biWidth = w;
            // negative: rows top to bottom
            info.bmiHeader.biHeight = -h;
            info.bmiHeader.biPlanes = 1;
            info.bmiHeader.biBitCount = 32;
            info.bmiHeader.biCompression = BI_RGB;
            result = if !copied {
                Err(fail("BitBlt"))
            } else if GetDIBits(mem, bmp, 0, h as u32, data.as_mut_ptr().cast(), &mut info, DIB_RGB_COLORS) != h {
                Err(fail("GetDIBits"))
            } else {
                Ok(())
            };
            DeleteObject(bmp);
        }
        if !mem.is_null() {
            DeleteDC(mem);
        }
        ReleaseDC(null_mut(), screen);
        result?;
        // BGRA → RGBA, every pixel opaque
        for px in data.chunks_exact_mut(4) {
            px.swap(0, 2);
            px[3] = 255;
        }
        let img = RgbaImage::from_raw(w as u32, h as u32, data).ok_or_else(|| ShotError::Failed("the screen's pixels didn't add up".into()))?;
        Ok(Shot { img, monitors: GetSystemMetrics(SM_CMONITORS).max(1) as usize, missed: 0, method: "GDI, the whole virtual screen".into() })
    }
}
