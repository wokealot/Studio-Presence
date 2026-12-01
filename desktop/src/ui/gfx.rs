//! GDI helpers: an off-screen 32-bit surface, fonts, text and icons.

use std::ptr::{null, null_mut};

use studio_presence::canvas::{mark_image, Canvas};
use studio_presence::platform::wide;
use windows_sys::Win32::Foundation::{HWND, RECT};
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CreateIconIndirect, DestroyIcon, DrawIconEx, LoadImageW, DI_NORMAL, HICON, ICONINFO, IMAGE_ICON,
};

/// 0xRRGGBB to the 0x00BBGGRR order GDI expects.
pub fn colorref(rgb: u32) -> u32 {
    ((rgb & 0xFF) << 16) | (rgb & 0xFF00) | ((rgb >> 16) & 0xFF)
}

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

    pub fn blit(&self, target: HDC, x: i32, y: i32) {
        // SAFETY: both device contexts are valid for the duration of the call.
        unsafe { BitBlt(target, x, y, self.width, self.height, self.dc, 0, 0, SRCCOPY) };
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

pub struct Fonts {
    pub title: HFONT,
    pub hero: HFONT,
    pub lead: HFONT,
    pub brand: HFONT,
    pub nav: HFONT,
    pub nav_bold: HFONT,
    pub banner: HFONT,
    pub section: HFONT,
    pub heading: HFONT,
    pub body: HFONT,
    pub bold: HFONT,
    pub small: HFONT,
    pub code: HFONT,
}

fn font(pixels: i32, weight: i32, face: &str) -> HFONT {
    // SAFETY: the face name is NUL-terminated; a null result is tolerated by GDI callers.
    // Quality 5 is ClearType; character set 1 lets Windows pick fallbacks for any script.
    unsafe { CreateFontW(-pixels, 0, 0, 0, weight, 0, 0, 0, 1, 0, 0, 5, 0, wide(face).as_ptr()) }
}

impl Fonts {
    pub fn new(scale: impl Fn(i32) -> i32) -> Fonts {
        Fonts {
            title: font(scale(34), 600, "Segoe UI"),
            hero: font(scale(24), 600, "Segoe UI"),
            lead: font(scale(16), 400, "Segoe UI"),
            brand: font(scale(18), 600, "Segoe UI"),
            nav: font(scale(16), 400, "Segoe UI"),
            nav_bold: font(scale(16), 600, "Segoe UI"),
            banner: font(scale(19), 600, "Segoe UI"),
            section: font(scale(19), 600, "Segoe UI"),
            heading: font(scale(16), 600, "Segoe UI"),
            body: font(scale(15), 400, "Segoe UI"),
            bold: font(scale(15), 600, "Segoe UI"),
            small: font(scale(13), 400, "Segoe UI"),
            code: font(scale(28), 600, "Segoe UI"),
        }
    }
}

impl Drop for Fonts {
    fn drop(&mut self) {
        for handle in [
            self.title,
            self.hero,
            self.lead,
            self.brand,
            self.nav,
            self.nav_bold,
            self.banner,
            self.section,
            self.heading,
            self.body,
            self.bold,
            self.small,
            self.code,
        ] {
            // SAFETY: each font was created in `new` and is no longer selected anywhere.
            unsafe { DeleteObject(handle) };
        }
    }
}

pub const LEFT: u32 = DT_LEFT | DT_SINGLELINE | DT_VCENTER | DT_END_ELLIPSIS | DT_NOPREFIX;
pub const RIGHT: u32 = DT_RIGHT | DT_SINGLELINE | DT_VCENTER | DT_END_ELLIPSIS | DT_NOPREFIX;
pub const CENTER: u32 = DT_CENTER | DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX;
pub const WRAP: u32 = DT_LEFT | DT_WORDBREAK | DT_NOPREFIX;

pub fn text(dc: HDC, font: HFONT, color: u32, rect: (i32, i32, i32, i32), value: &str, format: u32) {
    if value.is_empty() || rect.2 <= 0 {
        return;
    }
    let buffer: Vec<u16> = value.encode_utf16().collect();
    let mut bounds = RECT { left: rect.0, top: rect.1, right: rect.0 + rect.2, bottom: rect.1 + rect.3 };
    // SAFETY: `buffer` holds `len` UTF-16 units and `bounds` is writable.
    unsafe {
        let previous = SelectObject(dc, font);
        SetTextColor(dc, colorref(color));
        SetBkMode(dc, TRANSPARENT as i32);
        DrawTextW(dc, buffer.as_ptr(), buffer.len() as i32, &mut bounds, format);
        SelectObject(dc, previous);
    }
}

/// Height of `value` when wrapped to `width`.
pub fn wrapped_height(window: HWND, font: HFONT, value: &str, width: i32) -> i32 {
    let buffer: Vec<u16> = value.encode_utf16().collect();
    let mut bounds = RECT { left: 0, top: 0, right: width.max(1), bottom: 0 };
    // SAFETY: the window DC is released before returning; `buffer` and `bounds` are valid.
    unsafe {
        let dc = GetDC(window);
        let previous = SelectObject(dc, font);
        DrawTextW(dc, buffer.as_ptr(), buffer.len() as i32, &mut bounds, WRAP | DT_CALCRECT);
        SelectObject(dc, previous);
        ReleaseDC(window, dc);
    }
    bounds.bottom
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
pub const DISCORD_ICON: u16 = 2;

/// Loads an embedded icon resource at the given size. Null when the build has none.
/// The caller destroys the icon.
fn resource_icon(id: u16, size: i32) -> HICON {
    // SAFETY: an icon resource of our own module, addressed by its integer ID; null is handled by callers.
    unsafe { LoadImageW(GetModuleHandleW(null()), id as usize as _, IMAGE_ICON, size, size, 0) as HICON }
}

pub fn app_icon(size: i32) -> HICON {
    resource_icon(APP_ICON, size)
}

// Scaled application icons by pixel size, kept only while the settings window is open.
// The initializer is already const; this lint misfires on it.
#[allow(clippy::missing_const_for_thread_local)]
mod icon_cache {
    use super::HICON;
    thread_local! {
        pub static ICONS: std::cell::RefCell<Vec<(u16, i32, HICON)>> = const { std::cell::RefCell::new(Vec::new()) };
    }
}
use icon_cache::ICONS;

fn cached_icon(id: u16, size: i32) -> HICON {
    ICONS.with(|icons| {
        let mut icons = icons.borrow_mut();
        if let Some((_, _, icon)) = icons.iter().find(|(i, s, _)| *i == id && *s == size) {
            return *icon;
        }
        let icon = resource_icon(id, size);
        icons.push((id, size, icon));
        icon
    })
}

/// Draws an embedded icon resource. Returns false when the build doesn't contain it.
pub fn draw_resource_icon(surface: &mut Surface, id: u16, x: i32, y: i32, size: i32) -> bool {
    let icon = cached_icon(id, size);
    if icon.is_null() {
        return false;
    }
    // SAFETY: `icon` is a valid cached icon handle.
    unsafe { DrawIconEx(surface.dc(), x, y, icon, size, size, 0, null_mut(), DI_NORMAL) };
    true
}

/// Destroys the cached icons. Called when the settings window closes.
pub fn release_icons() {
    ICONS.with(|icons| {
        for (_, _, icon) in icons.borrow_mut().drain(..) {
            if !icon.is_null() {
                // SAFETY: each icon came from LoadImageW and is destroyed once.
                unsafe { DestroyIcon(icon) };
            }
        }
    });
}

/// Draws the application icon, falling back to the built-in mark when none is embedded.
pub fn draw_app_icon(surface: &mut Surface, x: i32, y: i32, size: i32, accent: u32) {
    if !draw_resource_icon(surface, APP_ICON, x, y, size) {
        studio_presence::canvas::draw_mark(&mut surface.canvas(), x, y, size, accent, None);
    }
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
