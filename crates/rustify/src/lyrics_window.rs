//! A borderless, non-activating layered window on the player's UI thread.
//! WS_EX_TRANSPARENT on a layered HWND passes input through across processes.
//! Only the explicit arrange mode opts into hit testing.
use super::{accent_color, css, lyrics, sung, tr, Desk, Event, LyricMode, Page, Route};
use std::{
    cell::{Cell, RefCell},
    ptr::{null, null_mut},
    rc::Rc,
    sync::Arc,
};
use windows_sys::{
    core::w,
    Win32::{
        Foundation::*,
        Graphics::Gdi::*,
        System::LibraryLoader::GetModuleHandleW,
        UI::{HiDpi::GetDpiForWindow, Input::KeyboardAndMouse::*, WindowsAndMessaging::*},
    },
};
mod paint;
use paint::{Canvas, Style};

/// Four samples of Rustify's already-blurred cover. No desktop capture or extra downloads.
pub fn corners(pixels: &[u8], side: usize) -> Option<[u32; 4]> {
    if side < 2 || side.checked_mul(side)?.checked_mul(4)? > pixels.len() {
        return None;
    }
    let a = side / 5;
    let b = side - 1 - a;
    Some([(a, a), (b, a), (a, b), (b, b)].map(|(x, y)| {
        let i = 4 * (y * side + x);
        u32::from_be_bytes([0, pixels[i], pixels[i + 1], pixels[i + 2]])
    }))
}

#[derive(Default)]
struct Lines {
    rows: Vec<(u64, Vec<u16>)>,
    // Keep each voice separate. Word offsets are UTF-8 byte positions in
    // the original line, not offsets into the combined UTF-16 display text.
    voices: Vec<Vec<(String, Vec<sung::Word>)>>,
    rtl: bool,
    position: u64,
    playing: bool,
    synced: bool,
    active: Option<usize>,
    scroll: Cell<usize>,
}
impl Lines {
    fn load(&mut self, l: &lyrics::Lyrics, duration: u64) {
        self.synced = l.sync_type != "UNSYNCED";
        self.rtl = l.is_rtl;
        for r in sung::rows(l, duration.max(1)) {
            let mut voices = Vec::new();
            if let Some(i) = r.line {
                voices.push((l.lines[i].words.clone(), r.words));
                for (j, words) in r.also {
                    voices.push((l.lines[j].words.clone(), words));
                }
            }
            let display = if voices.is_empty() {
                "•••".to_owned()
            } else {
                voices
                    .iter()
                    .map(|(text, _)| text.as_str())
                    .collect::<Vec<_>>()
                    .join("\n")
            };
            self.rows.push((r.from, display.encode_utf16().collect()));
            self.voices.push(voices);
        }
    }
    fn follow(&mut self, ms: u64) -> bool {
        self.position = ms;
        if !self.synced {
            return false;
        }
        let current = self
            .rows
            .partition_point(|(start, _)| *start <= ms)
            .checked_sub(1);
        let changed = current != self.active;
        self.active = current;
        changed
    }
}

const MODIFIERS: usize = 1;
const TWEEN: usize = 2;

#[derive(Default)]
struct Overlay {
    lines: RefCell<Lines>,
    canvas: RefCell<Canvas>,
    title: RefCell<String>,
    style: Cell<Style>,
    persistent: Cell<bool>,
    interactive: Cell<bool>,
    drag: Cell<Option<Drag>>,
    moved: Cell<bool>,
}

impl Overlay {
    fn draw(&self, hwnd: HWND, animate: bool) -> bool {
        // Updating the layered surface may synchronously deliver WM_SIZE.
        let Ok(mut canvas) = self.canvas.try_borrow_mut() else {
            return true;
        };
        let mut r = RECT::default();
        unsafe {
            if GetClientRect(hwnd, &mut r) == 0 || r.right <= 0 || r.bottom <= 0 {
                return false;
            }
            canvas.refresh(
                hwnd,
                r.right,
                r.bottom,
                GetDpiForWindow(hwnd).max(96),
                &self.lines.borrow(),
                &self.title.borrow(),
                self.style.get(),
                self.interactive.get(),
                animate,
            )
        }
    }

    fn interaction(&self, hwnd: HWND, modifiers: bool) {
        let edit = self.persistent.get() || modifiers || self.drag.get().is_some();
        if self.interactive.replace(edit) == edit {
            return;
        }
        unsafe {
            let style = GetWindowLongW(hwnd, GWL_EXSTYLE) as u32;
            let next = if edit {
                style & !WS_EX_TRANSPARENT
            } else {
                style | WS_EX_TRANSPARENT
            };
            SetWindowLongW(hwnd, GWL_EXSTYLE, next as i32);
            SetWindowPos(
                hwnd,
                null_mut(),
                0,
                0,
                0,
                0,
                SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_FRAMECHANGED | SWP_NOACTIVATE,
            );
        }
        self.draw(hwnd, false);
    }
}

pub struct Popout {
    hwnd: HWND,
    // This allocation stays valid across Desk moves and until the HWND is detached.
    state: Rc<Overlay>,
    page: Option<Arc<Page>>,
    status: &'static str,
}

fn bounds(hwnd: HWND) -> [i32; 4] {
    let mut r = RECT::default();
    unsafe {
        GetWindowRect(hwnd, &mut r);
    }
    [r.left, r.top, r.right - r.left, r.bottom - r.top]
}

fn placed(saved: Option<[i32; 4]>, work: RECT, dpi: i32) -> [i32; 4] {
    let unit = |v: i32| v * dpi / 96;
    let width = (work.right - work.left).max(1);
    let height = (work.bottom - work.top).max(1);
    let [x, y, w, h] = saved.unwrap_or([
        work.right - unit(522),
        work.bottom - unit(264),
        unit(504),
        unit(246),
    ]);
    let w = w.clamp(unit(270), unit(1120)).min(width);
    let h = h.clamp(unit(116), unit(720)).min(height);
    [
        x.clamp(work.left, work.right - w),
        y.clamp(work.top, work.bottom - h),
        w,
        h,
    ]
}

impl Popout {
    pub fn new(saved: Option<[i32; 4]>) -> Option<Self> {
        unsafe {
            let name = w!("Rustify.GlassLyrics");
            let instance = GetModuleHandleW(null());
            let class = WNDCLASSW {
                lpfnWndProc: Some(messages),
                hInstance: instance,
                lpszClassName: name,
                hCursor: LoadCursorW(null_mut(), IDC_SIZEALL),
                ..Default::default()
            };
            RegisterClassW(&class);
            let mut cursor = POINT::default();
            GetCursorPos(&mut cursor);
            if let Some([x, y, w, h]) = saved {
                cursor = POINT {
                    x: x.saturating_add(w / 2),
                    y: y.saturating_add(h / 2),
                };
            }
            let monitor = MonitorFromPoint(cursor, MONITOR_DEFAULTTONEAREST);
            let mut info = MONITORINFO {
                cbSize: std::mem::size_of::<MONITORINFO>() as u32,
                ..Default::default()
            };
            if GetMonitorInfoW(monitor, &mut info) == 0 {
                return None;
            }
            let work = info.rcWork;
            let hwnd = CreateWindowExW(
                WS_EX_TOPMOST
                    | WS_EX_TOOLWINDOW
                    | WS_EX_NOACTIVATE
                    | WS_EX_LAYERED
                    | WS_EX_TRANSPARENT,
                name,
                w!("Rustify Lyrics"),
                WS_POPUP,
                work.left,
                work.top,
                8,
                8,
                null_mut(),
                null_mut(),
                instance,
                null(),
            );
            if hwnd.is_null() {
                return None;
            }
            let view = Self {
                hwnd,
                state: Rc::new(Overlay::default()),
                page: None,
                status: "",
            };
            let [x, y, w, h] = placed(saved, work, GetDpiForWindow(hwnd).max(96) as i32);
            SetWindowPos(hwnd, HWND_TOPMOST, x, y, w, h, SWP_NOACTIVATE);
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, Rc::as_ptr(&view.state) as isize);
            SetTimer(hwnd, MODIFIERS, 80, None);
            ShowWindow(hwnd, SW_SHOWNOACTIVATE);
            Some(view)
        }
    }
    pub fn adjusting(&self) -> bool {
        self.state.persistent.get()
    }
    pub fn adjust(&self, on: bool) {
        self.state.persistent.set(on);
        self.state.interaction(self.hwnd, false);
    }
    fn update(
        &mut self,
        title: &str,
        page: Option<Arc<Page>>,
        status: &'static str,
        duration: u64,
        now: u64,
        playing: bool,
        style: Style,
    ) -> bool {
        let changed = *self.state.title.borrow() != title
            || self.status != status
            || match (&self.page, &page) {
                (Some(a), Some(b)) => !Arc::ptr_eq(a, b),
                (None, None) => false,
                _ => true,
            };
        let restyle = self.state.style.replace(style) != style;
        if changed {
            self.state.title.replace(title.to_owned());
            self.status = status;
            self.page = page;
            let mut next = Lines::default();
            if let Some(Page::Lyrics(l)) = self.page.as_deref() {
                next.load(l, duration)
            }
            if next.rows.is_empty() {
                next.rows.push((0, status.encode_utf16().collect()));
            }
            self.state.lines.replace(next);
        }
        let advanced = {
            let mut lines = self.state.lines.borrow_mut();
            lines.playing = playing;
            lines.follow(now)
        };
        if changed || advanced || restyle {
            return self
                .state
                .draw(self.hwnd, advanced && !changed && !style.reduce);
        }
        unsafe {
            self.state.canvas.borrow_mut().sync(self.hwnd, now, playing);
        }
        true
    }
}
impl Drop for Popout {
    fn drop(&mut self) {
        unsafe {
            SetWindowLongPtrW(self.hwnd, GWLP_USERDATA, 0);
            DestroyWindow(self.hwnd);
        }
    }
}

impl Desk {
    pub fn sync_lyrics_window(&mut self) -> bool {
        let Some(mut window) = self.v.lyrics_window.take() else {
            return false;
        };
        if unsafe { IsWindowVisible(window.hwnd) } == 0 {
            return false;
        }
        if window.state.moved.replace(false) {
            self.extra.lyrics_bounds = Some(bounds(window.hwnd));
        }
        let mut page = None;
        let mut status = tr("No lyrics yet");
        let theme = css::active();
        let style = self.extra.glass();
        let mut material = Style {
            accent: accent_color(),
            clear: style.clear.unwrap_or(48),
            shine: style.shine.unwrap_or(50),
            bend: style.bend.unwrap_or(50),
            blur: style.blur.unwrap_or(55),
            reduce: self.extra.reduce,
            mode: self.extra.lyric_mode,
            size: self.extra.lyric_size.min(2),
            base: theme.surface_bg,
            ..Style::default()
        };
        if let Some(t) = self.audio.now_playing.clone() {
            if self.extra.theme_choice("background") != "From the theme" {
                material.tint = t.color.or_else(|| self.art.color(&t.art));
                if self.extra.theme_switch("blurred-artwork") {
                    material.art = self.art.glass_colors(&t.art);
                }
            }
            let key = Route::Lyrics(t.uri.clone());
            if t.uri.starts_with("spotify:track:") {
                self.ensure(&key)
            }
            page = self.pages.get(&key).cloned();
            status = tr("Lyrics unavailable");
            // Minimized playback queues replies. Leave them for the main UI.
            if let Some(id) = self.loading.get(&key) {
                status = tr("Loading lyrics…");
                for event in self.waiting.iter().rev() {
                    if let Event::Page(route, request, result) = event {
                        if *route == key && request == id {
                            page = result.as_ref().ok().cloned();
                            status = tr("Lyrics unavailable");
                            break;
                        }
                    }
                }
            }
        }
        if !window.update(
            self.audio
                .now_playing
                .as_ref()
                .map_or("", |t| t.title.as_str()),
            page,
            status,
            self.audio.duration_ms,
            self.audio
                .position_ms
                .saturating_add_signed(self.extra.offset as i64),
            self.audio.is_playing(),
            material,
        ) {
            return false;
        }
        self.v.lyrics_window = Some(window);
        true
    }
}

#[derive(Clone, Copy)]
struct Drag {
    origin: POINT,
    start: [i32; 4],
    x: i32,
    y: i32,
    dpi: i32,
}
impl Drag {
    fn at(hwnd: HWND) -> Self {
        let start = bounds(hwnd);
        let [x, y, w, h] = start;
        let mut origin = POINT::default();
        let dpi = unsafe {
            GetCursorPos(&mut origin);
            GetDpiForWindow(hwnd).max(96) as i32
        };
        let grip = 22 * dpi / 96;
        let edge = |coord: i32, extent: i32| {
            if coord < grip {
                -1
            } else if coord > extent - grip {
                1
            } else {
                0
            }
        };
        Self {
            start,
            origin,
            x: edge(origin.x - x, w),
            y: edge(origin.y - y, h),
            dpi,
        }
    }
    fn rect(self, p: POINT) -> [i32; 4] {
        let [x, y, w, h] = self.start;
        let dx = p.x - self.origin.x;
        let dy = p.y - self.origin.y;
        if (self.x, self.y) == (0, 0) {
            return [x + dx, y + dy, w, h];
        }
        let nw = (w + self.x * dx).clamp(270 * self.dpi / 96, 1120 * self.dpi / 96);
        let nh = (h + self.y * dy).clamp(116 * self.dpi / 96, 720 * self.dpi / 96);
        [
            if self.x < 0 { x + w - nw } else { x },
            if self.y < 0 { y + h - nh } else { y },
            nw,
            nh,
        ]
    }
    fn close_button(self) -> bool {
        let [x, y, w, _] = self.start;
        let x = x + w - 35 * self.dpi / 96;
        let y = y + 33 * self.dpi / 96;
        let radius = 11 * self.dpi / 96;
        self.origin.x.abs_diff(x) <= radius as u32 && self.origin.y.abs_diff(y) <= radius as u32
    }
    fn cursor(self) -> *const u16 {
        if self.close_button() {
            return IDC_HAND;
        }
        match (self.x, self.y) {
            (0, 0) => IDC_SIZEALL,
            (0, _) => IDC_SIZENS,
            (_, 0) => IDC_SIZEWE,
            (x, y) if x == y => IDC_SIZENWSE,
            _ => IDC_SIZENESW,
        }
    }
}

// Read only the state of the two modifiers. No hook or global shortcut registration.
unsafe fn modifiers() -> bool {
    GetAsyncKeyState(VK_CONTROL as i32) < 0 && GetAsyncKeyState(VK_MENU as i32) < 0
}

unsafe extern "system" fn messages(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *const Overlay;
    let Some(s) = ptr.as_ref() else {
        return DefWindowProcW(hwnd, msg, wp, lp);
    };
    match msg {
        WM_CLOSE => {
            ShowWindow(hwnd, SW_HIDE);
            0
        }
        WM_MOUSEACTIVATE => MA_NOACTIVATE as isize,
        WM_NCHITTEST if !s.interactive.get() => HTTRANSPARENT as isize,
        WM_SETCURSOR if s.interactive.get() => {
            SetCursor(LoadCursorW(
                null_mut(),
                s.drag.get().unwrap_or_else(|| Drag::at(hwnd)).cursor(),
            ));
            1
        }
        WM_TIMER if wp == MODIFIERS => {
            s.interaction(hwnd, modifiers());
            0
        }
        WM_TIMER if wp == TWEEN => {
            if let Ok(mut canvas) = s.canvas.try_borrow_mut() {
                canvas.step(hwnd);
            }
            0
        }
        WM_DPICHANGED => {
            let r = &*(lp as *const RECT);
            SetWindowPos(
                hwnd,
                null_mut(),
                r.left,
                r.top,
                r.right - r.left,
                r.bottom - r.top,
                SWP_NOACTIVATE | SWP_NOZORDER,
            );
            0
        }
        WM_SIZE => {
            s.draw(hwnd, false);
            0
        }
        WM_LBUTTONDOWN if s.interactive.get() => {
            let drag = Drag::at(hwnd);
            if drag.close_button() {
                ShowWindow(hwnd, SW_HIDE);
                return 0;
            }
            SetCapture(hwnd);
            if GetCapture() == hwnd {
                s.drag.set(Some(drag));
            }
            0
        }
        WM_MOUSEMOVE if s.drag.get().is_some() => {
            let mut p = POINT::default();
            if GetCursorPos(&mut p) != 0 {
                if let Some(drag) = s.drag.get() {
                    let [x, y, w, h] = drag.rect(p);
                    SetWindowPos(hwnd, null_mut(), x, y, w, h, SWP_NOACTIVATE | SWP_NOZORDER);
                }
            }
            0
        }
        WM_LBUTTONUP | WM_CAPTURECHANGED | WM_CANCELMODE => {
            if s.drag.take().is_some() {
                if GetCapture() == hwnd {
                    ReleaseCapture();
                }
                s.moved.set(true);
                s.interaction(hwnd, modifiers());
            }
            0
        }
        WM_MOUSEWHEEL if s.interactive.get() => {
            let changed = {
                let lines = s.lines.borrow();
                if lines.synced {
                    return 0;
                }
                let step = if (wp >> 16) as i16 > 0 { -1 } else { 1 };
                let next = lines
                    .scroll
                    .get()
                    .saturating_add_signed(step)
                    .min(lines.rows.len().saturating_sub(1));
                lines.scroll.replace(next) != next
            };
            if changed {
                s.draw(hwnd, false);
            }
            0
        }
        _ => DefWindowProcW(hwnd, msg, wp, lp),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn follows_seeks_and_leaves_plain_text_alone() {
        let mut lines = Lines {
            synced: true,
            rows: vec![(100, vec![]), (200, vec![])],
            ..Default::default()
        };
        assert!(!lines.follow(99));
        assert!(lines.follow(200));
        assert_eq!(lines.active, Some(1));
        assert!(lines.follow(100));
        assert_eq!(lines.active, Some(0));
        assert!(!lines.follow(150));
        lines.synced = false;
        assert!(!lines.follow(300));
    }
    #[test]
    fn overlay_passes_through_until_adjusted() {
        let mut window = Popout::new(None).unwrap();
        let hwnd = window.hwnd;
        let style = Style::default();
        let page = Arc::new(Page::Lyrics(lyrics::Lyrics {
            sync_type: "UNSYNCED".into(),
            lines: ["One", "Two", "Three"]
                .into_iter()
                .map(|s| lyrics::LyricLine {
                    words: s.into(),
                    ..Default::default()
                })
                .collect(),
            ..Default::default()
        }));
        assert!(window.update("Track", Some(page), "", 4000, 0, false, style));
        unsafe {
            let flags = WS_EX_TOPMOST | WS_EX_TRANSPARENT | WS_EX_NOACTIVATE | WS_EX_LAYERED;
            assert_eq!(GetWindowLongW(hwnd, GWL_EXSTYLE) as u32 & flags, flags);
            assert_eq!(GetWindowLongW(hwnd, GWL_STYLE) as u32 & WS_CAPTION, 0);
            let [x, y, w, h] = bounds(hwnd);
            let point = POINT {
                x: x + w / 2,
                y: y + h / 2,
            };
            assert_ne!(WindowFromPoint(point), hwnd);
            let wheel = ((-120i16) as u16 as usize) << 16;
            SendMessageW(hwnd, WM_MOUSEWHEEL, wheel, 0);
            assert_eq!(window.state.lines.borrow().scroll.get(), 0);
            window.adjust(true);
            assert_eq!(
                GetWindowLongW(hwnd, GWL_EXSTYLE) as u32 & WS_EX_TRANSPARENT,
                0
            );
            assert_eq!(WindowFromPoint(point), hwnd);
            SendMessageW(hwnd, WM_MOUSEWHEEL, wheel, 0);
            assert_eq!(window.state.lines.borrow().scroll.get(), 1);
            window.adjust(false);
            assert_ne!(WindowFromPoint(point), hwnd);
            window.update("Next", None, "Loading lyrics…", 1000, 0, false, style);
            assert_eq!(window.state.lines.borrow().scroll.get(), 0);
            SendMessageW(hwnd, WM_CLOSE, 0, 0);
            assert_eq!(IsWindowVisible(hwnd), 0);
            drop(window);
            assert_eq!(IsWindow(hwnd), 0);
        }
    }

    #[test]
    fn keep_visible_and_resize_from_opposite_corner() {
        let work = RECT {
            left: -1600,
            top: 0,
            right: 0,
            bottom: 900,
        };
        assert_eq!(
            placed(Some([1920, 920, 500, 300]), work, 96),
            [-500, 600, 500, 300]
        );
        let drag = Drag {
            start: [-1000, 200, 500, 300],
            origin: POINT { x: -1000, y: 200 },
            x: -1,
            y: -1,
            dpi: 96,
        };
        assert_eq!(drag.rect(POINT { x: -960, y: 220 }), [-960, 220, 460, 280]);
        assert_eq!(drag.rect(POINT { x: 100, y: 900 }), [-770, 384, 270, 116]);
    }
}
