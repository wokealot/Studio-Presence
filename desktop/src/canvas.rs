//! Software drawing of the few anti-aliased shapes the interface needs.
//!
//! Pixels are `0xAARRGGBB`, which is the in-memory layout of a 32-bit Windows
//! bitmap, so the interface can draw straight into its back buffer with no
//! graphics library loaded. Everything here is safe and platform independent.

pub struct Canvas<'a> {
    pixels: &'a mut [u32],
    width: i32,
    height: i32,
}

impl<'a> Canvas<'a> {
    /// `pixels` must hold at least `width * height` entries, top row first.
    pub fn new(pixels: &'a mut [u32], width: i32, height: i32) -> Self {
        let needed = (width.max(0) as usize) * (height.max(0) as usize);
        let (width, height) = if pixels.len() < needed { (0, 0) } else { (width.max(0), height.max(0)) };
        Self { pixels, width, height }
    }

    pub fn fill(&mut self, color: u32) {
        let count = (self.width * self.height) as usize;
        self.pixels[..count].fill(0xFF00_0000 | color);
    }

    pub fn rect(&mut self, x: i32, y: i32, w: i32, h: i32, color: u32) {
        let (x0, y0) = (x.max(0), y.max(0));
        let (x1, y1) = ((x + w).min(self.width), (y + h).min(self.height));
        for row in y0..y1 {
            let start = (row * self.width + x0) as usize;
            let end = (row * self.width + x1.max(x0)) as usize;
            self.pixels[start..end].fill(0xFF00_0000 | color);
        }
    }

    fn blend(&mut self, x: i32, y: i32, color: u32, coverage: f32) {
        if coverage <= 0.0 || x < 0 || y < 0 || x >= self.width || y >= self.height {
            return;
        }
        let index = (y * self.width + x) as usize;
        let under = self.pixels[index];
        let under_alpha = (under >> 24) as f32 / 255.0;
        let alpha = coverage.min(1.0);
        let out_alpha = alpha + under_alpha * (1.0 - alpha);
        let mix = |shift: u32| {
            let top = ((color >> shift) & 0xFF) as f32;
            let bottom = ((under >> shift) & 0xFF) as f32;
            let value = (top * alpha + bottom * under_alpha * (1.0 - alpha)) / out_alpha.max(1e-6);
            (value.round().clamp(0.0, 255.0) as u32) << shift
        };
        self.pixels[index] = (((out_alpha * 255.0).round() as u32) << 24) | mix(16) | mix(8) | mix(0);
    }

    /// Filled rectangle with rounded, anti-aliased corners.
    pub fn round_rect(&mut self, x: i32, y: i32, w: i32, h: i32, radius: i32, color: u32) {
        self.round_fill(x, y, w, h, radius, &|_| color);
    }

    /// Like `round_rect`, with the colour blending from `left` to `right`.
    #[allow(clippy::too_many_arguments)]
    pub fn round_gradient(&mut self, x: i32, y: i32, w: i32, h: i32, radius: i32, left: u32, right: u32) {
        let span = (w - 1).max(1) as f32;
        self.round_fill(x, y, w, h, radius, &|column| mix(left, right, (column - x) as f32 / span));
    }

    fn round_fill(&mut self, x: i32, y: i32, w: i32, h: i32, radius: i32, color: &dyn Fn(i32) -> u32) {
        if w <= 0 || h <= 0 {
            return;
        }
        let radius = radius.clamp(0, w.min(h) / 2);
        for column in x.max(0)..(x + w).min(self.width) {
            let inset = if column < x + radius || column >= x + w - radius { radius } else { 0 };
            self.rect(column, y + inset, 1, h - 2 * inset, color(column));
        }
        let r = radius as f32;
        for dy in 0..radius {
            for dx in 0..radius {
                // Distance from the corner circle's centre to this pixel's centre.
                let px = r - dx as f32 - 0.5;
                let py = r - dy as f32 - 0.5;
                let coverage = (r - (px * px + py * py).sqrt() + 0.5).clamp(0.0, 1.0);
                if coverage <= 0.0 {
                    continue;
                }
                let (left, right) = (color(x + dx), color(x + w - 1 - dx));
                self.blend(x + dx, y + dy, left, coverage);
                self.blend(x + w - 1 - dx, y + dy, right, coverage);
                self.blend(x + dx, y + h - 1 - dy, left, coverage);
                self.blend(x + w - 1 - dx, y + h - 1 - dy, right, coverage);
            }
        }
    }

    /// Rounded rectangle with a one-pixel-style border of the given thickness.
    #[allow(clippy::too_many_arguments)]
    pub fn bordered(&mut self, x: i32, y: i32, w: i32, h: i32, radius: i32, thickness: i32, border: u32, fill: u32) {
        self.round_rect(x, y, w, h, radius, border);
        self.round_rect(x + thickness, y + thickness, w - 2 * thickness, h - 2 * thickness, (radius - thickness).max(0), fill);
    }

    pub fn circle(&mut self, cx: f32, cy: f32, radius: f32, color: u32) {
        let (x0, x1) = ((cx - radius - 1.0).floor() as i32, (cx + radius + 1.0).ceil() as i32);
        let (y0, y1) = ((cy - radius - 1.0).floor() as i32, (cy + radius + 1.0).ceil() as i32);
        for y in y0..=y1 {
            for x in x0..=x1 {
                let dx = x as f32 + 0.5 - cx;
                let dy = y as f32 + 0.5 - cy;
                self.blend(x, y, color, radius - (dx * dx + dy * dy).sqrt() + 0.5);
            }
        }
    }

    /// Anti-aliased line with round caps.
    pub fn line(&mut self, from: (f32, f32), to: (f32, f32), thickness: f32, color: u32) {
        let half = thickness / 2.0;
        let (x0, x1) = ((from.0.min(to.0) - half - 1.0).floor() as i32, (from.0.max(to.0) + half + 1.0).ceil() as i32);
        let (y0, y1) = ((from.1.min(to.1) - half - 1.0).floor() as i32, (from.1.max(to.1) + half + 1.0).ceil() as i32);
        let (dx, dy) = (to.0 - from.0, to.1 - from.1);
        let length_squared = (dx * dx + dy * dy).max(1e-6);
        for y in y0..=y1 {
            for x in x0..=x1 {
                let (px, py) = (x as f32 + 0.5 - from.0, y as f32 + 0.5 - from.1);
                let along = ((px * dx + py * dy) / length_squared).clamp(0.0, 1.0);
                let (ex, ey) = (px - along * dx, py - along * dy);
                self.blend(x, y, color, half - (ex * ex + ey * ey).sqrt() + 0.5);
            }
        }
    }

    /// Anti-aliased circle outline.
    pub fn ring(&mut self, cx: f32, cy: f32, radius: f32, thickness: f32, color: u32) {
        let reach = radius + thickness;
        for y in (cy - reach).floor() as i32..=(cy + reach).ceil() as i32 {
            for x in (cx - reach).floor() as i32..=(cx + reach).ceil() as i32 {
                let (dx, dy) = (x as f32 + 0.5 - cx, y as f32 + 0.5 - cy);
                let distance = ((dx * dx + dy * dy).sqrt() - radius).abs();
                self.blend(x, y, color, thickness / 2.0 - distance + 0.5);
            }
        }
    }

    /// Anti-aliased outline of a rounded rectangle.
    #[allow(clippy::too_many_arguments)]
    pub fn round_outline(&mut self, x: f32, y: f32, w: f32, h: f32, radius: f32, thickness: f32, color: u32) {
        let (cx, cy) = (x + w / 2.0, y + h / 2.0);
        let (hx, hy) = (w / 2.0 - radius, h / 2.0 - radius);
        for py in (y - thickness).floor() as i32..=(y + h + thickness).ceil() as i32 {
            for px in (x - thickness).floor() as i32..=(x + w + thickness).ceil() as i32 {
                let qx = (px as f32 + 0.5 - cx).abs() - hx;
                let qy = (py as f32 + 0.5 - cy).abs() - hy;
                let outside = (qx.max(0.0).powi(2) + qy.max(0.0).powi(2)).sqrt();
                let distance = (outside + qx.max(qy).min(0.0) - radius).abs();
                self.blend(px, py, color, thickness / 2.0 - distance + 0.5);
            }
        }
    }
}

/// Blends two 0xRRGGBB colours; `amount` 0 gives `from`, 1 gives `to`.
pub fn mix(from: u32, to: u32, amount: f32) -> u32 {
    let amount = amount.clamp(0.0, 1.0);
    let channel = |shift: u32| {
        let a = ((from >> shift) & 0xFF) as f32;
        let b = ((to >> shift) & 0xFF) as f32;
        ((a + (b - a) * amount).round() as u32) << shift
    };
    channel(16) | channel(8) | channel(0)
}

/// Line icons drawn in code, so they look the same on every Windows version
/// and need no icon font or image files.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Icon {
    Home,
    Controller,
    Picture,
    Shield,
    Monitor,
    Gear,
    Sliders,
    Info,
    Check,
    Play,
    Layout,
    Clock,
    Code,
    Chat,
    Chevron,
    Pause,
    Link,
    Timer,
    Layers,
    Brush,
    Folder,
    File,
    ChevronRight,
    External,
}

/// Draws `icon` inside a square of `size` pixels whose top-left corner is (`x`, `y`).
pub fn draw_icon(canvas: &mut Canvas<'_>, icon: Icon, x: i32, y: i32, size: i32, color: u32) {
    let unit = size as f32 / 24.0;
    let stroke = (1.7 * unit).max(1.2);
    let at = |px: f32, py: f32| (x as f32 + px * unit, y as f32 + py * unit);
    let path = |canvas: &mut Canvas<'_>, points: &[(f32, f32)]| {
        for pair in points.windows(2) {
            canvas.line(at(pair[0].0, pair[0].1), at(pair[1].0, pair[1].1), stroke, color);
        }
    };
    let ring = |canvas: &mut Canvas<'_>, cx: f32, cy: f32, radius: f32| {
        let (px, py) = at(cx, cy);
        canvas.ring(px, py, radius * unit, stroke, color);
    };
    let dot = |canvas: &mut Canvas<'_>, cx: f32, cy: f32, radius: f32| {
        let (px, py) = at(cx, cy);
        canvas.circle(px, py, radius * unit, color);
    };
    let frame = |canvas: &mut Canvas<'_>, fx: f32, fy: f32, w: f32, h: f32, radius: f32| {
        let (px, py) = at(fx, fy);
        canvas.round_outline(px, py, w * unit, h * unit, radius * unit, stroke, color);
    };
    match icon {
        Icon::Home => {
            path(canvas, &[(3.0, 11.5), (12.0, 3.5), (21.0, 11.5)]);
            path(canvas, &[(5.5, 10.0), (5.5, 20.0), (18.5, 20.0), (18.5, 10.0)]);
            path(canvas, &[(10.0, 20.0), (10.0, 14.5), (14.0, 14.5), (14.0, 20.0)]);
        }
        Icon::Controller => {
            frame(canvas, 2.5, 7.0, 19.0, 11.0, 5.0);
            path(canvas, &[(7.5, 10.5), (7.5, 14.5)]);
            path(canvas, &[(5.5, 12.5), (9.5, 12.5)]);
            dot(canvas, 15.0, 11.3, 1.1);
            dot(canvas, 17.5, 13.8, 1.1);
        }
        Icon::Picture => {
            frame(canvas, 3.0, 4.5, 18.0, 15.0, 3.0);
            dot(canvas, 8.5, 9.5, 1.5);
            path(canvas, &[(4.5, 17.5), (10.0, 12.5), (13.5, 16.0), (16.5, 13.5), (19.5, 16.5)]);
        }
        Icon::Shield => {
            path(
                canvas,
                &[(12.0, 3.0), (19.5, 6.0), (19.5, 12.0), (16.5, 17.5), (12.0, 21.0), (7.5, 17.5), (4.5, 12.0), (4.5, 6.0), (12.0, 3.0)],
            );
            path(canvas, &[(8.5, 12.0), (11.0, 14.5), (15.5, 9.5)]);
        }
        Icon::Monitor => {
            frame(canvas, 3.0, 4.5, 18.0, 12.0, 2.0);
            path(canvas, &[(12.0, 16.5), (12.0, 20.0)]);
            path(canvas, &[(8.0, 20.0), (16.0, 20.0)]);
        }
        Icon::Gear => {
            ring(canvas, 12.0, 12.0, 3.0);
            ring(canvas, 12.0, 12.0, 7.0);
            for step in 0..8 {
                let angle = step as f32 * std::f32::consts::FRAC_PI_4;
                let (sin, cos) = angle.sin_cos();
                path(canvas, &[(12.0 + cos * 7.5, 12.0 + sin * 7.5), (12.0 + cos * 9.8, 12.0 + sin * 9.8)]);
            }
        }
        Icon::Sliders => {
            for (row, knob) in [(7.0, 9.0), (12.0, 15.0), (17.0, 8.0)] {
                path(canvas, &[(4.0, row), (20.0, row)]);
                dot(canvas, knob, row, 2.3);
            }
        }
        Icon::Info => {
            ring(canvas, 12.0, 12.0, 8.5);
            dot(canvas, 12.0, 8.0, 1.2);
            path(canvas, &[(12.0, 11.5), (12.0, 16.5)]);
        }
        Icon::Check => {
            ring(canvas, 12.0, 12.0, 8.5);
            path(canvas, &[(8.0, 12.3), (10.8, 15.0), (16.0, 9.3)]);
        }
        Icon::Play => path(canvas, &[(8.0, 5.0), (19.0, 12.0), (8.0, 19.0), (8.0, 5.0)]),
        Icon::Layout => {
            frame(canvas, 3.0, 4.5, 18.0, 15.0, 2.5);
            path(canvas, &[(3.5, 10.5), (20.5, 10.5)]);
            path(canvas, &[(11.0, 10.5), (11.0, 19.0)]);
        }
        Icon::Clock | Icon::Timer => {
            ring(canvas, 12.0, 12.0, 8.5);
            path(canvas, &[(12.0, 7.0), (12.0, 12.0), (15.5, 14.0)]);
        }
        Icon::Code => {
            path(canvas, &[(8.5, 7.0), (3.5, 12.0), (8.5, 17.0)]);
            path(canvas, &[(15.5, 7.0), (20.5, 12.0), (15.5, 17.0)]);
            path(canvas, &[(13.5, 5.0), (10.5, 19.0)]);
        }
        Icon::Chat => {
            frame(canvas, 3.0, 4.0, 18.0, 13.0, 4.0);
            path(canvas, &[(8.0, 17.0), (8.0, 21.0), (12.5, 17.0)]);
            dot(canvas, 9.0, 10.5, 1.1);
            dot(canvas, 15.0, 10.5, 1.1);
        }
        Icon::Chevron => path(canvas, &[(7.0, 10.0), (12.0, 15.0), (17.0, 10.0)]),
        Icon::Pause => {
            path(canvas, &[(9.0, 6.0), (9.0, 18.0)]);
            path(canvas, &[(15.0, 6.0), (15.0, 18.0)]);
        }
        Icon::Layers => {
            path(canvas, &[(12.0, 3.5), (21.0, 8.0), (12.0, 12.5), (3.0, 8.0), (12.0, 3.5)]);
            path(canvas, &[(3.0, 12.0), (12.0, 16.5), (21.0, 12.0)]);
            path(canvas, &[(3.0, 16.0), (12.0, 20.5), (21.0, 16.0)]);
        }
        Icon::Brush => {
            path(canvas, &[(20.0, 4.0), (10.5, 13.5)]);
            path(canvas, &[(21.0, 5.5), (12.0, 15.0)]);
            path(canvas, &[(10.5, 13.5), (12.0, 15.0)]);
            path(canvas, &[(9.0, 14.5), (5.5, 16.0), (4.0, 20.0), (8.0, 19.0), (10.5, 16.0)]);
        }
        Icon::Folder => path(canvas, &[(3.5, 6.0), (9.0, 6.0), (11.0, 8.5), (20.5, 8.5), (20.5, 19.0), (3.5, 19.0), (3.5, 6.0)]),
        Icon::File => {
            path(canvas, &[(6.0, 3.5), (14.0, 3.5), (18.5, 8.0), (18.5, 20.5), (6.0, 20.5), (6.0, 3.5)]);
            path(canvas, &[(14.0, 3.5), (14.0, 8.0), (18.5, 8.0)]);
            path(canvas, &[(9.5, 15.5), (11.0, 14.0)]);
            path(canvas, &[(13.0, 14.0), (14.5, 15.5)]);
        }
        Icon::ChevronRight => path(canvas, &[(9.5, 7.0), (14.5, 12.0), (9.5, 17.0)]),
        Icon::External => {
            path(canvas, &[(11.0, 5.0), (5.0, 5.0), (5.0, 19.0), (19.0, 19.0), (19.0, 13.0)]);
            path(canvas, &[(14.0, 4.5), (19.5, 4.5), (19.5, 10.0)]);
            path(canvas, &[(19.5, 4.5), (11.5, 12.5)]);
        }
        Icon::Link => {
            frame(canvas, 3.0, 8.5, 10.5, 7.0, 3.5);
            frame(canvas, 10.5, 8.5, 10.5, 7.0, 3.5);
        }
    }
}

/// Draws the application mark into a square of `size` pixels at (`x`, `y`):
/// three "lines of code" on an accent tile, with a status dot when `dot` is set.
pub fn draw_mark(canvas: &mut Canvas<'_>, x: i32, y: i32, size: i32, accent: u32, dot: Option<(u32, u32)>) {
    let unit = size as f32 / 16.0;
    let px = |v: f32| (v * unit).round() as i32;
    canvas.round_rect(x, y, size, size, px(3.6), accent);
    let bar = px(1.7).max(1);
    for (row, length) in [(4.0, 8.0), (7.2, 5.5), (10.4, 7.0)] {
        canvas.round_rect(x + px(3.2), y + px(row), px(length), bar, bar / 2, 0xFF_FFFF);
    }
    if let Some((color, ring)) = dot {
        let centre_x = x as f32 + 12.3 * unit;
        let centre_y = y as f32 + 12.3 * unit;
        canvas.circle(centre_x, centre_y, 3.9 * unit, ring);
        canvas.circle(centre_x, centre_y, 2.7 * unit, color);
    }
}

/// Encodes square images as a Windows `.ico` file (32-bit entries).
pub fn encode_ico(images: &[(i32, Vec<u32>)]) -> Vec<u8> {
    let mut file = Vec::new();
    file.extend_from_slice(&[0, 0, 1, 0]);
    file.extend_from_slice(&(images.len() as u16).to_le_bytes());
    let mut offset = 6 + 16 * images.len();
    let mut bodies: Vec<Vec<u8>> = Vec::new();
    for (size, pixels) in images {
        let size = *size as usize;
        let mask_row = size.div_ceil(32) * 4;
        let mut body = Vec::with_capacity(40 + size * size * 4 + mask_row * size);
        body.extend_from_slice(&40u32.to_le_bytes());
        body.extend_from_slice(&(size as i32).to_le_bytes());
        body.extend_from_slice(&(size as i32 * 2).to_le_bytes());
        body.extend_from_slice(&1u16.to_le_bytes());
        body.extend_from_slice(&32u16.to_le_bytes());
        body.extend_from_slice(&[0u8; 24]);
        for row in (0..size).rev() {
            for pixel in &pixels[row * size..(row + 1) * size] {
                body.extend_from_slice(&pixel.to_le_bytes());
            }
        }
        body.resize(body.len() + mask_row * size, 0);
        file.push(if size >= 256 { 0 } else { size as u8 });
        file.push(if size >= 256 { 0 } else { size as u8 });
        file.extend_from_slice(&[0, 0, 1, 0, 32, 0]);
        file.extend_from_slice(&(body.len() as u32).to_le_bytes());
        file.extend_from_slice(&(offset as u32).to_le_bytes());
        offset += body.len();
        bodies.push(body);
    }
    for body in bodies {
        file.extend_from_slice(&body);
    }
    file
}

/// Renders the mark on a transparent background.
pub fn mark_image(size: i32, accent: u32, dot: Option<(u32, u32)>) -> Vec<u32> {
    let mut pixels = vec![0u32; (size * size) as usize];
    draw_mark(&mut Canvas::new(&mut pixels, size, size), 0, 0, size, accent, dot);
    pixels
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rounded_corners_are_antialiased_and_clipped() {
        let mut pixels = vec![0u32; 20 * 20];
        let mut canvas = Canvas::new(&mut pixels, 20, 20);
        canvas.fill(0x000000);
        canvas.round_rect(-4, 2, 30, 16, 6, 0xFFFFFF);
        assert_eq!(pixels[10 * 20 + 10], 0xFFFF_FFFF);
        assert_eq!(pixels[0], 0xFF00_0000);
        let mut pixels = vec![0u32; 16 * 16];
        let mut canvas = Canvas::new(&mut pixels, 16, 16);
        canvas.round_rect(0, 0, 16, 16, 6, 0xFFFFFF);
        assert_eq!(pixels[0] >> 24, 0, "the very corner stays transparent");
        let edge = pixels[1] >> 24;
        assert!(pixels.iter().any(|p| (1..255).contains(&(p >> 24))), "some edge pixels are partially covered: {edge}");
    }

    #[test]
    fn undersized_buffers_are_ignored_instead_of_panicking() {
        let mut pixels = vec![0u32; 4];
        let mut canvas = Canvas::new(&mut pixels, 100, 100);
        canvas.fill(0xFFFFFF);
        canvas.round_rect(0, 0, 100, 100, 8, 0xFFFFFF);
        canvas.circle(5.0, 5.0, 3.0, 0xFFFFFF);
        assert_eq!(pixels, vec![0u32; 4]);
    }

    #[test]
    fn ico_has_a_valid_directory() {
        let ico = encode_ico(&[(16, mark_image(16, 0x3B82F6, None)), (32, mark_image(32, 0x3B82F6, None))]);
        assert_eq!(&ico[..6], &[0, 0, 1, 0, 2, 0]);
        let first_offset = u32::from_le_bytes(ico[18..22].try_into().unwrap()) as usize;
        assert_eq!(first_offset, 6 + 32);
        assert_eq!(u32::from_le_bytes(ico[first_offset..first_offset + 4].try_into().unwrap()), 40);
    }
}
