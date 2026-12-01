//! GDI helpers for building the tray icon.

use std::ptr::{null, null_mut};

use studio_presence::canvas::{mark_image, Canvas};
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CreateIconIndirect, DestroyIcon, DrawIconEx, LoadImageW, DI_NORMAL, HICON, ICONINFO, IMAGE_ICON,
};

/// An off-screen bitmap whose pixels can be written directly and drawn on with GDI.
pub struct Surface {
    dc: HDC,
    bitmap: HBITMAP,
    previous: HGDIOBJ,
    bits: *mut u32,
    pub width: i32,
    pub height: i32,
}

impl Surface {
    pub fn new(width: i32, height: i32) -> Option<Surface> {
        if width <= 0 || height <= 0 {
            return None;
        }
        let mut info: BITMAPINFO = unsafe { std::mem::zeroed() };
        info.bmiHeader.biSize = size_of::<BITMAPINFOHEADER>() as u32;
        info.bmiHeader.biWidth = width;
        info.bmiHeader.biHeight = -height;
        info.bmiHeader.biPlanes = 1;
        info.bmiHeader.biBitCount = 32;
        let mut bits: *mut core::ffi::c_void = null_mut();
        // SAFETY: `info` describes a top-down 32-bit bitmap; the DC and bitmap are
        // checked for null and released in `drop`.
        unsafe {
            let dc = CreateCompatibleDC(null_mut());
            if dc.is_null() {
                return None;
            }
            let bitmap = CreateDIBSection(dc, &info, DIB_RGB_COLORS, &mut bits, null_mut(), 0);
            if bitmap.is_null() || bits.is_null() {
                DeleteDC(dc);
                return None;
            }
            let previous = SelectObject(dc, bitmap);
            SetBkMode(dc, TRANSPARENT as i32);
            Some(Surface { dc, bitmap, previous, bits: bits.cast(), width, height })
        }
    }

    pub fn dc(&self) -> HDC {
        self.dc
    }

    pub fn canvas(&mut self) -> Canvas<'_> {
        // SAFETY: the DIB section owns `width * height` u32 pixels for as long as
        // `self.bitmap` lives, and the returned borrow is tied to `&mut self`.
        let pixels = unsafe {
            GdiFlush();
            std::slice::from_raw_parts_mut(self.bits, (self.width * self.height) as usize)
        };
        Canvas::new(pixels, self.width, self.height)
    }

    pub fn pixels(&mut self) -> Vec<u32> {
        // SAFETY: as in `canvas`; the pixels are copied out.
        unsafe {
            GdiFlush();
            std::slice::from_raw_parts(self.bits, (self.width * self.height) as usize).to_vec()
        }
    }
}

impl Drop for Surface {
    fn drop(&mut self) {
        // SAFETY: the objects were created in `new` and are released exactly once.
        unsafe {
            SelectObject(self.dc, self.previous);
            DeleteObject(self.bitmap);
            DeleteDC(self.dc);
        }
    }
}

fn icon_from_pixels(size: i32, pixels: &[u32]) -> HICON {
    // SAFETY: `pixels` holds size*size 32-bit values for the colour bitmap; the
    // temporary bitmaps are deleted after the icon has copied them.
    unsafe {
        let color = CreateBitmap(size, size, 1, 32, pixels.as_ptr().cast());
        let mask = CreateBitmap(size, size, 1, 1, null());
        let info = ICONINFO { fIcon: 1, xHotspot: 0, yHotspot: 0, hbmMask: mask, hbmColor: color };
        let icon = CreateIconIndirect(&info);
        DeleteObject(color);
        DeleteObject(mask);
        icon
    }
}

/// Icon resources embedded by the build script.
pub const APP_ICON: u16 = 1;

/// Loads an embedded icon resource at the given size. Null when the build has none.
/// The caller destroys the icon.
fn resource_icon(id: u16, size: i32) -> HICON {
    // SAFETY: an icon resource of our own module, addressed by its integer ID; null is handled by callers.
    unsafe { LoadImageW(GetModuleHandleW(null()), id as usize as _, IMAGE_ICON, size, size, 0) as HICON }
}

pub fn app_icon(size: i32) -> HICON {
    resource_icon(APP_ICON, size)
}

/// Reads the application icon back as straight-alpha pixels by drawing it on
/// black and on white: the difference between the two gives the coverage.
fn app_icon_pixels(size: i32) -> Option<Vec<u32>> {
    let icon = app_icon(size);
    if icon.is_null() {
        return None;
    }
    let mut on_black = Surface::new(size, size)?;
    let mut on_white = Surface::new(size, size)?;
    on_black.canvas().fill(0x000000);
    on_white.canvas().fill(0xFFFFFF);
    // SAFETY: both surfaces and the icon are valid; the icon is destroyed afterwards.
    unsafe {
        DrawIconEx(on_black.dc(), 0, 0, icon, size, size, 0, null_mut(), DI_NORMAL);
        DrawIconEx(on_white.dc(), 0, 0, icon, size, size, 0, null_mut(), DI_NORMAL);
        DestroyIcon(icon);
    }
    let black = on_black.pixels();
    let white = on_white.pixels();
    let pixels = black
        .iter()
        .zip(white.iter())
        .map(|(b, w)| {
            let alpha = 255 - ((w >> 16) & 0xFF).saturating_sub((b >> 16) & 0xFF);
            if alpha == 0 {
                return 0;
            }
            let channel = |shift: u32| (((b >> shift) & 0xFF) * 255 / alpha).min(255) << shift;
            (alpha << 24) | channel(16) | channel(8) | channel(0)
        })
        .collect();
    Some(pixels)
}

/// Builds the tray icon: the application icon with a status dot in the corner.
/// The caller owns the icon and must destroy it.
pub fn status_icon(size: i32, accent: u32, dot: (u32, u32)) -> HICON {
    let Some(mut pixels) = app_icon_pixels(size) else {
        return icon_from_pixels(size, &mark_image(size, accent, Some(dot)));
    };
    let unit = size as f32 / 16.0;
    let mut canvas = Canvas::new(&mut pixels, size, size);
    canvas.circle(12.3 * unit, 12.3 * unit, 3.9 * unit, dot.1);
    canvas.circle(12.3 * unit, 12.3 * unit, 2.7 * unit, dot.0);
    icon_from_pixels(size, &pixels)
}
