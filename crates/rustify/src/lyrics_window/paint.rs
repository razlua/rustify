//! Cached, premultiplied BGRA for UpdateLayeredWindow. The backdrop changes
//! only on a theme/cover change or resize. Line transitions reuse both masks.
use super::{sung, Lines, LyricMode, TWEEN};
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
    pub mode: LyricMode,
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
            mode: LyricMode::Line,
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

/// Bounds of one shaped word in the cached, full-brightness coverage mask.
/// Re-light the cached pixels as playback moves; GDI only runs on layout changes.
struct WordBox {
    rect: RECT,
    word: sung::Word,
    level: Option<u16>,
}

impl WordBox {
    fn level_at(&self, ms: u64, mode: LyricMode) -> u16 {
        let w = &self.word;
        if ms < w.from {
            return 0;
        }
        if ms >= w.until || mode == LyricMode::Line {
            return 1024;
        }
        let amount = if mode == LyricMode::Word {
            (ms - w.from) as f32 / sung::RISE as f32
        } else {
            // Same syllable clock as the main player, within this run.
            sung::progress(w, ms, |at| {
                (at - w.start) as f32 / (w.end - w.start).max(1) as f32
            })
        };
        (1024. * unit(amount)).round() as u16
    }
}

#[derive(Default)]
struct Lighting {
    words: Vec<WordBox>,
    mask: Vec<u8>,
    stride: usize,
    rtl: bool,
    mode: LyricMode,
}

impl Lighting {
    fn light(&mut self, out: &mut [u8], ms: u64) -> bool {
        let mut changed = false;
        for span in &mut self.words {
            let level = span.level_at(ms, self.mode);
            if span.level.replace(level) == Some(level) {
                continue;
            }
            changed = true;
            let r = span.rect;
            let amount = level as f32 / 1024.;
            for x in r.left..r.right {
                let t = if self.mode == LyricMode::Fill && level > 0 && level < 1024 {
                    let width = (r.right - r.left) as f32;
                    let pos = if self.rtl {
                        r.right - 1 - x
                    } else {
                        x - r.left
                    };
                    let soft = (0.10 * width).clamp(1.5, 10.);
                    unit((amount * (width + 2. * soft) - pos as f32) / (2. * soft))
                } else {
                    amount
                };
                let opacity = (107. + 148. * t).round() as u16;
                for y in r.top..r.bottom {
                    let i = y as usize * self.stride + x as usize;
                    out[i] = ((self.mask[i] as u16 * opacity + 127) / 255) as u8;
                }
            }
        }
        changed
    }
    fn has_motion(&self, ms: u64) -> bool {
        self.words.iter().any(|b| {
            let end = if self.mode == LyricMode::Word {
                b.word.until.min(b.word.from + sung::RISE)
            } else {
                b.word.until
            };
            ms < end && b.word.from <= ms + 160
        })
    }
}

/// A word is measured and drawn as the same UTF-16 run, even across a wrap.
/// Its source timing always comes from the original UTF-8 line.
struct Token<'a> {
    word: &'a sung::Word,
    text: Vec<u16>,
    gap: i32,
    width: i32,
    newline: bool,
}
fn tokens<'a>(font: &Font, voices: &'a [(String, Vec<sung::Word>)]) -> Vec<Token<'a>> {
    let measure = |s: &[u16]| {
        let mut extent = SIZE::default();
        if !s.is_empty() {
            unsafe {
                GetTextExtentPoint32W(font.dc, s.as_ptr(), s.len() as i32, &mut extent);
            }
        }
        extent.cx
    };
    let mut runs = Vec::new();
    for (line, words) in voices {
        let mut end = 0;
        for (i, word) in words.iter().enumerate() {
            let start = if i == 0 { 0 } else { word.start };
            let text: Vec<u16> = line[start..word.end].encode_utf16().collect();
            let gap = &line[end..start];
            let newline = i == 0 || gap.contains('\n');
            end = word.end;
            runs.push(Token {
                word,
                width: measure(&text),
                gap: measure(&gap.encode_utf16().collect::<Vec<_>>()),
                text,
                newline,
            });
        }
    }
    runs
}

fn wrap(tokens: &[Token<'_>], width: i32) -> Vec<(std::ops::Range<usize>, i32)> {
    let mut rows = Vec::new();
    let (mut start, mut used) = (0, 0);
    for (i, t) in tokens.iter().enumerate() {
        if i > start && (t.newline || used + t.gap + t.width > width) {
            rows.push((start..i, used));
            start = i;
            used = 0;
        }
        used += t.width + if i == start { 0 } else { t.gap };
    }
    if start < tokens.len() {
        rows.push((start..tokens.len(), used))
    }
    rows
}

#[allow(clippy::too_many_arguments)]
fn timed_row(
    dc: HDC,
    voices: &[(String, Vec<sung::Word>)],
    light: &mut Lighting,
    area: RECT,
    size: &mut i32,
    minimum: i32,
    factor: i32,
) -> (i32, i32) {
    let width = area.right - area.left;
    let height = area.bottom - area.top;
    let (font, runs, mut rows, line_h) = loop {
        let font = Font::new(dc, *size, FW_BOLD);
        let runs = tokens(&font, voices);
        let rows = wrap(&runs, width);
        let line_h = font.measure(&[b'M' as u16], width).max(*size);
        if *size <= minimum
            || (line_h * rows.len() as i32 <= height && rows.iter().all(|(_, n)| *n <= width))
        {
            break (font, runs, rows, line_h);
        }
        *size = (*size - 2 * factor).max(minimum);
    };
    if rows.len() > 1 {
        let mut lo = runs.iter().map(|t| t.width).max().unwrap_or(0);
        let mut hi = width;
        while lo < hi {
            let mid = (lo + hi) / 2;
            let candidate = wrap(&runs, mid);
            if candidate.len() > rows.len() {
                lo = mid + 1
            } else {
                hi = mid;
                rows = candidate;
            }
        }
    }
    let top = area.top + ((height - line_h * rows.len() as i32) / 2).max(0);
    let mut y = top;
    for (range, used) in rows {
        if y >= area.bottom {
            break;
        }
        let mut x = if light.rtl {
            area.right - (width - used) / 2
        } else {
            area.left + (width - used) / 2
        };
        for i in range.clone() {
            let t = &runs[i];
            let gap = if i == range.start { 0 } else { t.gap };
            let left = if light.rtl {
                x - gap - t.width
            } else {
                x + gap
            };
            x = if light.rtl { left } else { left + t.width };
            let rect = RECT {
                left,
                top: y,
                right: left + t.width,
                bottom: (y + line_h).min(area.bottom),
            };
            let clip = RECT {
                left: rect.left.max(area.left),
                right: rect.right.min(area.right),
                ..rect
            };
            if clip.right <= clip.left {
                continue;
            }
            font.draw(
                &t.text,
                clip,
                255,
                DT_SINGLELINE
                    | DT_VCENTER
                    | DT_END_ELLIPSIS
                    | if light.rtl { DT_RTLREADING } else { 0 },
            );
            let scaled = |p: i32| (p + factor / 2) / factor;
            light.words.push(WordBox {
                rect: RECT {
                    left: scaled(clip.left),
                    top: scaled(clip.top),
                    right: scaled(clip.right),
                    bottom: scaled(clip.bottom),
                },
                word: t.word.clone(),
                level: None,
            });
        }
        y += line_h;
    }
    (top, y)
}

fn text_layer(
    w: i32,
    h: i32,
    d: f32,
    lines: &Lines,
    title: &str,
    style: Style,
    edit: bool,
) -> Option<(Vec<u8>, Lighting)> {
    let mut lighting = Lighting {
        stride: w as usize,
        rtl: lines.rtl,
        mode: style.mode,
        ..Default::default()
    };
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
        let voices = lines
            .voices
            .get(focus)
            .filter(|v| !v.is_empty() && v.iter().all(|(_, words)| !words.is_empty()));
        if let Some(voices) =
            voices.filter(|_| lines.synced && !style.reduce && style.mode != LyricMode::Line)
        {
            let (start, end) = timed_row(
                dc,
                voices,
                &mut lighting,
                RECT {
                    left: margin,
                    right: w - margin,
                    top,
                    bottom,
                },
                &mut size,
                px(14.),
                factor,
            );
            above = start - gap;
            below = end + gap;
        } else if large {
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
    if !lighting.words.is_empty() {
        lighting.mask = alpha.clone();
        lighting.light(&mut alpha, lines.position);
    }
    Some((alpha, lighting))
}

#[derive(Default)]
pub(super) struct Canvas {
    key: Option<(i32, i32, u32, Style, bool)>,
    surface: Option<Dib>,
    glass: Vec<u32>,
    text: Vec<u8>,
    last: Vec<u8>,
    transition: Option<Instant>,
    lighting: Lighting,
    clock: Option<(u64, Instant, bool)>,
    ticking: bool,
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
        let Some((text, lighting)) = text_layer(w, h, d, lines, title, style, edit) else {
            return false;
        };
        self.last = std::mem::replace(&mut self.text, text);
        self.lighting = lighting;
        self.transition =
            (animate && same && self.last.len() == self.text.len()).then(Instant::now);
        self.clock = Some((lines.position, Instant::now(), lines.playing));
        self.paint(hwnd, true)
    }

    /// The main player supplies the authoritative timestamp even while minimized.
    /// Interpolate only up to the next tick; a stalled player cannot run ahead.
    pub(super) unsafe fn sync(&mut self, hwnd: HWND, ms: u64, playing: bool) {
        if self.lighting.words.is_empty() {
            return;
        }
        self.clock = Some((ms, Instant::now(), playing));
        self.paint(hwnd, false);
    }

    pub(super) unsafe fn step(&mut self, hwnd: HWND) {
        self.paint(hwnd, false);
    }

    unsafe fn paint(&mut self, hwnd: HWND, force: bool) -> bool {
        let Some(surface) = self.surface.as_mut() else {
            return false;
        };
        let (position, stamp, playing) = self.clock.unwrap_or((0, Instant::now(), false));
        let elapsed = if playing {
            stamp.elapsed().as_millis().min(160) as u64
        } else {
            0
        };
        let now = position.saturating_add(elapsed);
        let dirty = self.lighting.light(&mut self.text, now);
        let fading = self.transition.is_some();
        let t = self
            .transition
            .map_or(1., |start| unit(start.elapsed().as_secs_f32() / 0.18));
        if t >= 1. {
            self.transition = None
        }
        let moving = self.transition.is_some()
            || (playing && elapsed < 160 && self.lighting.has_motion(now));
        if moving && !self.ticking {
            self.ticking = SetTimer(hwnd, TWEEN, 16, None) != 0;
        } else if !moving && self.ticking {
            KillTimer(hwnd, TWEEN);
            self.ticking = false;
        }
        if !dirty && !fading && !force {
            return true;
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
            let (text, _) = text_layer(w, h, d, &lines, "After Midnight", style, edit).unwrap();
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

#[cfg(test)]
mod timing_tests {
    use super::*;
    use crate::lyrics::{LyricLine, Lyrics, Syllable};

    fn sample() -> Lines {
        let song = Lyrics {
            sync_type: "SYLLABLE_SYNCED".into(),
            lines: vec![LyricLine {
                words: "Blue skies over the valley".into(),
                start_ms: 1000,
                end_ms: Some(4800),
                syllables: [(0, 1000), (5, 1750), (11, 2650), (16, 3000), (20, 3500)]
                    .into_iter()
                    .map(|(start, start_ms)| Syllable {
                        start,
                        start_ms,
                        end_ms: None,
                    })
                    .collect(),
            }],
            ..Default::default()
        };
        let mut lines = Lines::default();
        lines.load(&song, 5000);
        lines.follow(1250);
        lines
    }
    #[test]
    fn word_mode_changes_actual_pixels_within_one_line_and_rewinds() {
        let lines = sample();
        let style = Style {
            mode: LyricMode::Word,
            ..Default::default()
        };
        let (mut text, mut light) = text_layer(270, 220, 1., &lines, "Test", style, false).unwrap();
        assert_eq!(light.words.len(), 5);
        assert!(light.words[0].rect.top < light.words[4].rect.top);
        let first = text.clone();
        let peak = |layer: &[u8], r: RECT| {
            (r.top..r.bottom)
                .map(|y| {
                    layer[(270 * y + r.left) as usize..(270 * y + r.right) as usize]
                        .iter()
                        .copied()
                        .max()
                        .unwrap()
                })
                .max()
                .unwrap()
        };
        assert_eq!(peak(&text, light.words[0].rect), 255);
        assert_eq!(peak(&text, light.words[1].rect), 107);
        assert!(!light.light(&mut text, 1700));
        assert!(light.light(&mut text, 1900));
        assert_eq!(peak(&text, light.words[1].rect), 255);
        assert_eq!(peak(&text, light.words[2].rect), 107);
        assert!(light.light(&mut text, 1250));
        assert_eq!(text, first);
        if let Some(path) = std::env::var_os("RUSTIFY_OVERLAY_PREVIEW") {
            let (layer, _) = text_layer(504, 246, 1., &lines, "Timing test", style, false).unwrap();
            let bg = glass(504, 246, 1., style, false);
            let mut out = vec![0; bg.len()];
            composite(&mut out, &bg, &[], &layer, 255);
            let rgba: Vec<u8> = out
                .into_iter()
                .flat_map(|p| {
                    let [a, r, g, b] = p.to_be_bytes();
                    [r, g, b, a]
                })
                .collect();
            image::save_buffer(
                std::path::Path::new(&path).join("words.png"),
                &rgba,
                504,
                246,
                image::ColorType::Rgba8,
            )
            .unwrap();
        }
    }
    #[test]
    fn line_fill_and_reduced_motion_are_distinct() {
        let lines = sample();
        for (mode, reduce) in [
            (LyricMode::Line, false),
            (LyricMode::Word, true),
            (LyricMode::Fill, false),
        ] {
            let style = Style {
                mode,
                reduce,
                ..Default::default()
            };
            let (mut text, mut light) =
                text_layer(504, 246, 1., &lines, "Test", style, false).unwrap();
            if mode == LyricMode::Fill {
                assert!(light.words[0].level.unwrap() > 0 && light.words[0].level.unwrap() < 1024);
                assert!(light.light(&mut text, 1400));
            } else {
                assert!(light.words.is_empty());
            }
        }
    }
    #[test]
    fn plain_line_timing_and_overlapping_voices() {
        let mut lines = Lines::default();
        let song = Lyrics {
            sync_type: "LINE_SYNCED".into(),
            lines: ["Étoile bleue", "second voice"]
                .iter()
                .map(|s| LyricLine {
                    words: s.to_string(),
                    start_ms: 1000,
                    end_ms: Some(3400),
                    ..Default::default()
                })
                .collect(),
            ..Default::default()
        };
        lines.load(&song, 4000);
        lines.follow(1150);
        let (mut text, mut light) = text_layer(
            504,
            246,
            1.,
            &lines,
            "",
            Style {
                mode: LyricMode::Word,
                ..Default::default()
            },
            false,
        )
        .unwrap();
        assert_eq!(light.words.len(), 4);
        assert!(light.words[0].rect.top < light.words[2].rect.top);
        assert_eq!(light.words[0].level, Some(1024));
        assert_eq!(light.words[2].level, Some(1024));
        assert_eq!(light.words[3].level, Some(0));
        assert!(light.light(&mut text, 3300));
        assert!(light.words.iter().all(|span| span.level == Some(1024)));
    }
}
