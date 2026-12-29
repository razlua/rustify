//! Cached, premultiplied BGRA for UpdateLayeredWindow. The backdrop changes
//! only on a theme/cover change or resize. Line transitions reuse both masks.
use super::{Lines, TWEEN};
use crate::Color;
use std::{
    ptr::{null, null_mut},
    time::Instant,
};
use windows_sys::{
    core::w,
    Win32::{Foundation::*, Graphics::Gdi::*, UI::WindowsAndMessaging::*},
};

#[derive(Clone, Copy, PartialEq)]
pub(super) struct Style {
    pub accent: Color,
    pub base: Option<Color>,
    pub tint: Option<u32>,
    pub art: Option<[u32; 4]>,
    pub clear: u8,
    pub shine: u8,
    pub bend: u8,
    pub blur: u8,
    pub size: usize,
    pub reduce: bool,
}
impl Default for Style {
    fn default() -> Self {
        Self {
            accent: Color::hex(0xb9a1ff),
            base: None,
            tint: None,
            art: None,
            clear: 48,
            shine: 50,
            bend: 50,
            blur: 55,
            size: 1,
            reduce: false,
        }
    }
}

struct Dib {
    dc: HDC,
    bitmap: HBITMAP,
    old: HGDIOBJ,
    pixels: *mut u32,
    w: i32,
    h: i32,
}
impl Dib {
    fn new(w: i32, h: i32) -> Option<Self> {
        if w <= 0 || h <= 0 || w as i64 * h as i64 > 24_000_000 {
            return None;
        }
        unsafe {
            let dc = CreateCompatibleDC(null_mut());
            if dc.is_null() {
                return None;
            }
            let info = BITMAPINFO {
                bmiHeader: BITMAPINFOHEADER {
                    biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                    biWidth: w,
                    biHeight: -h,
                    biPlanes: 1,
                    biBitCount: 32,
                    biCompression: BI_RGB,
                    ..Default::default()
                },
                ..Default::default()
            };
            let mut addr = null_mut();
            let bitmap = CreateDIBSection(dc, &info, DIB_RGB_COLORS, &mut addr, null_mut(), 0);
            if bitmap.is_null() || addr.is_null() {
                DeleteDC(dc);
                return None;
            }
            let old = SelectObject(dc, bitmap);
            Some(Self {
                dc,
                bitmap,
                old,
                pixels: addr.cast(),
                w,
                h,
            })
        }
    }
    fn data(&mut self) -> &mut [u32] {
        // GDI may batch writes. Flush before borrowing the top-down 32-bit bitmap.
        unsafe {
            GdiFlush();
            std::slice::from_raw_parts_mut(self.pixels, (self.w * self.h) as usize)
        }
    }
    fn show(&self, hwnd: HWND) -> bool {
        let blend = BLENDFUNCTION {
            BlendOp: AC_SRC_OVER as u8,
            BlendFlags: 0,
            SourceConstantAlpha: 255,
            AlphaFormat: AC_SRC_ALPHA as u8,
        };
        unsafe {
            UpdateLayeredWindow(
                hwnd,
                null_mut(),
                null(),
                &SIZE {
                    cx: self.w,
                    cy: self.h,
                },
                self.dc,
                &POINT::default(),
                0,
                &blend,
                ULW_ALPHA,
            ) != 0
        }
    }
}
impl Drop for Dib {
    fn drop(&mut self) {
        unsafe {
            SelectObject(self.dc, self.old);
            DeleteObject(self.bitmap);
            DeleteDC(self.dc);
        }
    }
}

fn unit(f: f32) -> f32 {
    f.clamp(0., 1.)
}
fn square(x: f32) -> f32 {
    x * x
}
fn pixel(c: Color, alpha: f32) -> u32 {
    let a = (255. * unit(alpha) + 0.5) as u32;
    let channel = |v: f32| (unit(v) * a as f32 + 0.5) as u32;
    a << 24 | channel(c.r) << 16 | channel(c.g) << 8 | channel(c.b)
}

fn glass(w: i32, h: i32, d: f32, style: Style, edit: bool) -> Vec<u32> {
    let mut image = Vec::with_capacity((w * h) as usize);
    let half = [w as f32 * 0.5, h as f32 * 0.5];
    let pad = 8. * d;
    let radius = (30. * d).min(half[1] * 0.55);
    let inner = [half[0] - pad - radius, half[1] - pad - radius];
    let shine = style.shine as f32 / 50.;
    let bend = style.bend as f32 / 50.;
    let accent = style.accent;
    let tint = style.tint.map(Color::hex).unwrap_or(accent);
    let base = Color::hex(0x0b0b17).lerp(style.base.unwrap_or(tint), 0.10);
    let colors = style
        .art
        .map(|rgb| rgb.map(Color::hex))
        .unwrap_or([tint, accent, accent, tint]);
    let blurred = unit(style.blur as f32 / 100.);
    let opacity = 0.92 - 0.30 * unit(style.clear as f32 / 100.);
    for y in 0..h {
        let py = y as f32 + 0.5 - half[1];
        let v = py / half[1];
        let qy = py.abs() - inner[1];
        let mix = unit(0.5 + v * (0.78 - 0.32 * blurred));
        let left = colors[0].lerp(colors[2], mix);
        let right = colors[1].lerp(colors[3], mix);
        for x in 0..w {
            let px = x as f32 + 0.5 - half[0];
            let u = px / half[0];
            let qx = px.abs() - inner[0];
            let distance =
                radius - (square(qx.max(0.)) + square(qy.max(0.))).sqrt() - qx.max(qy).min(0.);
            let cover = unit(distance + 0.5);
            if cover == 0. {
                let shadow = unit(1. + distance / pad);
                image.push(pixel(
                    Color::BLACK,
                    0.22 * shadow * shadow * (0.75 + 0.25 * v),
                ));
                continue;
            }
            // Rounded glass with a rolled edge, diagonal sheen and opposite corner lights.
            let z = distance / d;
            let roll = square(unit(1. - z / 6.));
            let hue = left.lerp(
                right,
                unit(0.5 + u * (0.58 - 0.20 * blurred + roll * bend * 0.20)),
            );
            let a = unit(1. - 0.65 * square(u + 0.95) - 0.25 * square(v + 1.));
            let b = unit(1. - 0.48 * square(u - 1.) - 0.44 * square(v - 0.9));
            let mut color = base.lerp(hue, 0.13 + 0.36 * a + 0.30 * b);
            color = color.lerp(accent, 0.13 * b + 0.08 * a);
            // Keep white text readable even when the entire cover is white.
            let luma = color.luma();
            if luma > 0.37 {
                color = Color::BLACK.lerp(color, 0.37 / luma);
            }
            let sheen = unit(0.5 - 0.46 * v - 0.25 * u);
            let rim = unit(1.38 - z);
            let light =
                0.24 + 0.56 * square((0.58 * u + 0.58 * v).clamp(-1., 1.)) + 0.19 * unit(-v);
            let inner_shine = square(unit(1. - (z - 3.5).abs() / 3.5)) * (a + b);
            let glint = shine
                * (0.10 * square(sheen) + rim * light * 0.8 + 0.09 * roll + 0.065 * inner_shine);
            color = color.lerp(Color::WHITE, unit(glint));
            if edit {
                color = color.lerp(accent, unit(2.6 - z) * 0.84)
            }
            let alpha = unit(opacity + 0.046 * (1. - square(v)) + 0.15 * rim + 0.04 * roll);
            image.push(pixel(color, cover * alpha));
        }
    }
    image
}

// Rasterize in grayscale at 2x. Subpixel ClearType is unsuitable for translucent surfaces.
struct Font {
    dc: HDC,
    handle: HFONT,
    old: HGDIOBJ,
}
impl Font {
    fn new(dc: HDC, size: i32, weight: u32) -> Self {
        unsafe {
            let handle = CreateFontW(
                -size,
                0,
                0,
                0,
                weight as i32,
                0,
                0,
                0,
                DEFAULT_CHARSET as u32,
                0,
                0,
                ANTIALIASED_QUALITY as u32,
                0,
                w!("Segoe UI Variable Display"),
            );
            let old = SelectObject(dc, handle);
            Self { dc, handle, old }
        }
    }
    fn measure(&self, text: &[u16], width: i32) -> i32 {
        let mut r = RECT {
            right: width,
            ..Default::default()
        };
        unsafe {
            DrawTextW(
                self.dc,
                text.as_ptr(),
                text.len() as i32,
                &mut r,
                DT_CALCRECT | DT_WORDBREAK | DT_NOPREFIX,
            );
        }
        r.bottom
    }
    fn draw(&self, text: &[u16], mut r: RECT, brightness: u32, flags: u32) {
        unsafe {
            SetTextColor(self.dc, brightness * 0x010101);
            DrawTextW(
                self.dc,
                text.as_ptr(),
                text.len() as i32,
                &mut r,
                DT_CENTER | DT_NOPREFIX | flags,
            );
        }
    }
}
impl Drop for Font {
    fn drop(&mut self) {
        unsafe {
            SelectObject(self.dc, self.old);
            DeleteObject(self.handle);
        }
    }
}

fn text_layer(
    w: i32,
    h: i32,
    d: f32,
    lines: &Lines,
    title: &str,
    style: Style,
    edit: bool,
) -> Option<Vec<u8>> {
    let factor = if w * h > 3_000_000 { 1 } else { 2 };
    let (w, h, d) = (w * factor, h * factor, d * factor as f32);
    let px = |n: f32| (n * d).round() as i32;
    let mut mask = Dib::new(w, h)?;
    mask.data().fill(0);
    let dc = mask.dc;
    unsafe {
        SetBkMode(dc, TRANSPARENT as i32);
    }
    let margin = px(32.).min(w / 9);
    let width = w - 2 * margin;
    let compact = h < px(190.);
    let mut top = px(19.);
    let bottom = h - px(20.);
    if edit || (!compact && !title.is_empty()) {
        let font = Font::new(dc, px(13.), FW_SEMIBOLD);
        let heading = if edit {
            if w < px(340.) {
                "Drag to move"
            } else if w < px(390.) {
                "Drag to move  ·  Resize at edges"
            } else {
                "Drag to move    ·    Drag edges to resize"
            }
        } else {
            title
        };
        let utf: Vec<u16> = heading.encode_utf16().collect();
        let mut r = RECT::default();
        unsafe {
            DrawTextW(
                dc,
                utf.as_ptr(),
                utf.len() as i32,
                &mut r,
                DT_NOPREFIX | DT_SINGLELINE | DT_CALCRECT,
            );
        }
        let span = r.right.min(width - px(if edit { 72. } else { 28. })).max(0);
        let start = (w - span - px(26.)) / 2;
        let y = px(33.);
        // Music indicator and centered, ellipsized song title.
        for (i, len) in [5., 11., 16., 9., 6.].iter().enumerate() {
            let x = start + px(3.6 * i as f32);
            let dy = px(*len / 2.);
            unsafe {
                let br = CreateSolidBrush(0xececec);
                let old = SelectObject(dc, br);
                let pen = SelectObject(dc, GetStockObject(NULL_PEN));
                RoundRect(dc, x, y - dy, x + px(2.2), y + dy, px(2.2), px(2.2));
                SelectObject(dc, pen);
                SelectObject(dc, old);
                DeleteObject(br);
            }
        }
        let x = start + px(26.);
        font.draw(
            &utf,
            RECT {
                left: x,
                top: y - px(12.),
                right: x + span + 2,
                bottom: y + px(12.),
            },
            if edit { 255 } else { 192 },
            DT_SINGLELINE | DT_VCENTER | DT_END_ELLIPSIS,
        );
        if edit {
            let x = w - px(35.);
            let r = px(5.);
            unsafe {
                let pen = CreatePen(PS_SOLID, px(1.7), 0xf6f6f6);
                let old = SelectObject(dc, pen);
                for sign in [-1, 1] {
                    MoveToEx(dc, x - r, y + sign * r, null_mut());
                    LineTo(dc, x + r, y - sign * r);
                }
                SelectObject(dc, old);
                DeleteObject(pen);
            }
        }
        top = px(51.);
    }
    let focus = lines.active.unwrap_or(lines.scroll.get());
    if let Some((_, words)) = lines.rows.get(focus) {
        let area = bottom - top;
        let large = lines.synced || lines.rows.len() == 1;
        let scale = [0.86, 1., 1.14][style.size.min(2)];
        let mut size = ((w as f32 / 17.8).clamp(20. * d, 35. * d) * scale) as i32;
        let mut above = top;
        let mut below = top;
        let gap = px(13.);
        if large {
            // Balance the line breaks without changing the number of rows.
            let mut font = Font::new(dc, size, FW_BOLD);
            let mut height = font.measure(words, width);
            while height > area && size > px(14.) {
                size -= factor * 2;
                drop(font);
                font = Font::new(dc, size, FW_BOLD);
                height = font.measure(words, width);
            }
            let mut lo = width / 2;
            let mut hi = width;
            if height > size * 3 / 2 {
                for _ in 0..7 {
                    let mid = (lo + hi) / 2;
                    if font.measure(words, mid) > height {
                        lo = mid + 1
                    } else {
                        hi = mid
                    }
                }
            }
            let left = ((w - hi) / 2 - 2).max(margin);
            let y = top + ((area - height) / 2).max(0);
            font.draw(
                words,
                RECT {
                    left,
                    top: y,
                    right: w - left,
                    bottom: (y + height + 1).min(bottom),
                },
                255,
                DT_WORDBREAK,
            );
            above = y - gap;
            below = y + height + gap;
        }
        let small = Font::new(dc, (size * 66 / 100).clamp(px(15.), px(22.)), FW_SEMIBOLD);
        let row = |i: usize, y: i32, before: bool| {
            let text = &lines.rows[i].1;
            let height = small.measure(text, width);
            let yy = if before { y - height } else { y };
            let opacity = if large { 143 } else { 218 };
            if height <= if before { y - top } else { bottom - y } {
                small.draw(
                    text,
                    RECT {
                        left: margin,
                        top: yy,
                        right: w - margin,
                        bottom: yy + height + 1,
                    },
                    opacity,
                    DT_WORDBREAK,
                );
                if before {
                    yy - gap
                } else {
                    yy + height + gap
                }
            } else {
                let free = if before { y - top } else { bottom - y };
                if free >= px(23.) {
                    let yy = if before { y - px(24.) } else { y };
                    small.draw(
                        text,
                        RECT {
                            left: margin,
                            top: yy,
                            right: w - margin,
                            bottom: yy + px(24.),
                        },
                        opacity,
                        DT_END_ELLIPSIS | DT_SINGLELINE | DT_VCENTER,
                    );
                }
                if before {
                    top
                } else {
                    bottom
                }
            }
        };
        for i in (0..focus).rev() {
            if above <= top {
                break;
            }
            above = row(i, above, true);
        }
        for i in focus + usize::from(large)..lines.rows.len() {
            if below >= bottom {
                break;
            }
            below = row(i, below, false);
        }
    }
    let data = mask.data();
    let mut alpha = Vec::with_capacity((w * h / (factor * factor)) as usize);
    if factor == 1 {
        alpha.extend(data.iter().map(|p| *p as u8))
    } else {
        let stride = w as usize;
        for pair in data.chunks_exact(stride * 2) {
            for x in (0..stride).step_by(2) {
                let sum = (pair[x] & 255)
                    + (pair[x + 1] & 255)
                    + (pair[x + stride] & 255)
                    + (pair[x + stride + 1] & 255);
                alpha.push(((sum + 2) / 4) as u8);
            }
        }
    }
    Some(alpha)
}

#[derive(Default)]
pub(super) struct Canvas {
    key: Option<(i32, i32, u32, Style, bool)>,
    surface: Option<Dib>,
    glass: Vec<u32>,
    text: Vec<u8>,
    last: Vec<u8>,
    transition: Option<Instant>,
}

impl Canvas {
    #[allow(clippy::too_many_arguments)]
    pub(super) unsafe fn refresh(
        &mut self,
        hwnd: HWND,
        w: i32,
        h: i32,
        dpi: u32,
        lines: &Lines,
        title: &str,
        style: Style,
        edit: bool,
        animate: bool,
    ) -> bool {
        let d = dpi as f32 / 96.;
        let key = (w, h, dpi, style, edit);
        let same = self.key == Some(key);
        if !same {
            let Some(surface) = Dib::new(w, h) else {
                return false;
            };
            self.surface = Some(surface);
            self.glass = glass(w, h, d, style, edit);
            self.key = Some(key);
        }
        let Some(text) = text_layer(w, h, d, lines, title, style, edit) else {
            return false;
        };
        self.last = std::mem::replace(&mut self.text, text);
        self.transition = None;
        KillTimer(hwnd, TWEEN);
        if animate
            && same
            && self.last.len() == self.text.len()
            && SetTimer(hwnd, TWEEN, 16, None) != 0
        {
            self.transition = Some(Instant::now());
        }
        self.step(hwnd)
    }
    pub(super) unsafe fn step(&mut self, hwnd: HWND) -> bool {
        let Some(surface) = self.surface.as_mut() else {
            return false;
        };
        let t = self
            .transition
            .map_or(1., |start| unit(start.elapsed().as_secs_f32() / 0.18));
        if t >= 1. && self.transition.take().is_some() {
            KillTimer(hwnd, TWEEN);
        }
        let mix = (255. * t * t * (3. - 2. * t)) as u32;
        composite(surface.data(), &self.glass, &self.last, &self.text, mix);
        surface.show(hwnd)
    }
}

/// White coverage over premultiplied glass, including alpha. No color fringes on bright desktops.
fn composite(out: &mut [u32], glass: &[u32], old: &[u8], new: &[u8], mix: u32) {
    for (i, p) in out.iter_mut().enumerate() {
        let a = if mix == 255 {
            new[i] as u32
        } else {
            (new[i] as u32 * mix + old[i] as u32 * (255 - mix) + 127) / 255
        };
        let bg = glass[i];
        if a == 0 {
            *p = bg;
            continue;
        }
        let channel = |shift: u32| a + (((bg >> shift) & 255) * (255 - a) + 127) / 255;
        *p = channel(24) << 24 | channel(16) << 16 | channel(8) << 8 | channel(0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn transparent_corners_and_legible_type() {
        let style = Style {
            tint: Some(0x5e4885),
            art: Some([0x208b9f, 0x26374d, 0x1e2146, 0x97466b]),
            ..Default::default()
        };
        let lines = Lines {
            rows: [
                "A little closer to the morning",
                "Let the light find its way through",
                "Over the city, into the blue",
            ]
            .iter()
            .map(|s| (0, s.encode_utf16().collect()))
            .collect(),
            active: Some(1),
            synced: true,
            ..Default::default()
        };
        for (w, h, d, edit) in [
            (504, 246, 1., false),
            (420, 240, 1., true),
            (270, 116, 1., false),
            (756, 369, 1.5, false),
        ] {
            let bg = glass(w, h, d, style, edit);
            let text = text_layer(w, h, d, &lines, "After Midnight", style, edit).unwrap();
            let mut out = vec![0; bg.len()];
            composite(&mut out, &bg, &[], &text, 255);
            assert_eq!(out[0], 0);
            assert_eq!(out.last(), Some(&0));
            assert!(out.contains(&0xffffffff));
            assert!(out.iter().all(|p| {
                let [a, r, g, b] = p.to_be_bytes();
                r <= a && g <= a && b <= a
            }));
            if let Some(path) = std::env::var_os("RUSTIFY_OVERLAY_PREVIEW") {
                let mut rgba = Vec::new();
                for p in out {
                    let [a, r, g, b] = p.to_be_bytes();
                    let un = |v: u8| {
                        if a == 0 {
                            0
                        } else {
                            (v as u32 * 255 / a as u32) as u8
                        }
                    };
                    rgba.extend([un(r), un(g), un(b), a]);
                }
                image::save_buffer(
                    std::path::Path::new(&path).join(format!("overlay-{w}.png")),
                    &rgba,
                    w as u32,
                    h as u32,
                    image::ColorType::Rgba8,
                )
                .unwrap();
            }
        }
    }
}
