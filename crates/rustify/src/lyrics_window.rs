//! A separate window serviced by winit's existing Windows message loop.
use super::{lyrics, sung, tr, Desk, Event, Page, Route};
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
        UI::{HiDpi::GetDpiForWindow, WindowsAndMessaging::*},
    },
};

#[derive(Default)]
struct Lines {
    rows: Vec<(u64, Vec<u16>)>,
    synced: bool,
    active: Option<usize>,
    scroll: Cell<usize>,
}
impl Lines {
    fn load(&mut self, l: &lyrics::Lyrics, duration: u64) {
        self.synced = l.sync_type != "UNSYNCED";
        self.rows = sung::rows(l, duration.max(1))
            .into_iter()
            .map(|r| {
                let mut s = r
                    .line
                    .map_or_else(|| "•••".to_owned(), |i| l.lines[i].words.clone());
                for (i, _) in r.also {
                    s.push('\n');
                    s.push_str(&l.lines[i].words);
                }
                (r.from, s.encode_utf16().collect())
            })
            .collect();
    }
    fn follow(&mut self, ms: u64) -> bool {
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
pub struct Popout {
    hwnd: HWND,
    // The address registered with Windows stays stable until Drop.
    lines: Rc<RefCell<Lines>>,
    page: Option<Arc<Page>>,
    title: String,
    status: &'static str,
}
impl Popout {
    pub fn new() -> Option<Self> {
        unsafe {
            let name = w!("Rustify.FloatingLyrics");
            let instance = GetModuleHandleW(null());
            let class = WNDCLASSW {
                lpfnWndProc: Some(messages),
                hInstance: instance,
                lpszClassName: name,
                hCursor: LoadCursorW(null_mut(), IDC_ARROW),
                style: CS_HREDRAW | CS_VREDRAW,
                ..Default::default()
            };
            RegisterClassW(&class);
            let hwnd = CreateWindowExW(
                WS_EX_TOPMOST | WS_EX_TOOLWINDOW,
                name,
                w!("Rustify Lyrics"),
                WS_CAPTION | WS_SYSMENU | WS_THICKFRAME,
                CW_USEDEFAULT,
                CW_USEDEFAULT,
                460,
                300,
                null_mut(),
                null_mut(),
                instance,
                null(),
            );
            if hwnd.is_null() {
                return None;
            }
            let lines = Rc::new(RefCell::new(Lines::default()));
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, Rc::as_ptr(&lines) as isize);
            ShowWindow(hwnd, SW_SHOWNOACTIVATE);
            Some(Self {
                hwnd,
                lines,
                page: None,
                title: String::new(),
                status: "",
            })
        }
    }
    fn update(
        &mut self,
        title: String,
        page: Option<Arc<Page>>,
        status: &'static str,
        duration: u64,
        now: u64,
    ) {
        let changed = self.title != title
            || self.status != status
            || match (&self.page, &page) {
                (Some(a), Some(b)) => !Arc::ptr_eq(a, b),
                (None, None) => false,
                _ => true,
            };
        if changed {
            self.title = title;
            self.status = status;
            self.page = page;
            let mut next = Lines::default();
            if let Some(Page::Lyrics(l)) = self.page.as_deref() {
                next.load(l, duration)
            }
            if next.rows.is_empty() {
                next.rows.push((0, status.encode_utf16().collect()));
            }
            self.lines.replace(next);
            let caption: Vec<u16> = format!("{}  ·  Rustify Lyrics\0", self.title)
                .encode_utf16()
                .collect();
            unsafe {
                SetWindowTextW(self.hwnd, caption.as_ptr());
            }
        }
        let advanced = self.lines.borrow_mut().follow(now);
        if advanced || changed {
            unsafe {
                InvalidateRect(self.hwnd, null(), 0);
            }
        }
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
        let mut page = None;
        let mut status = tr("No lyrics yet");
        let mut title = String::new();
        if let Some(t) = self.audio.now_playing.clone() {
            title = format!("{} — {}", t.title, t.artist_names);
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
        window.update(
            title,
            page,
            status,
            self.audio.duration_ms,
            self.audio
                .position_ms
                .saturating_add_signed(self.extra.offset as i64),
        );
        self.v.lyrics_window = Some(window);
        true
    }
}

// Only the UI thread accesses the data. WM_CLOSE hides the window until
// the next player tick releases the handle and the backing storage together.
unsafe extern "system" fn messages(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *const RefCell<Lines>;
    match msg {
        WM_CLOSE => {
            ShowWindow(hwnd, SW_HIDE);
            0
        }
        WM_GETMINMAXINFO => {
            let m = &mut *(lp as *mut MINMAXINFO);
            m.ptMinTrackSize = POINT { x: 240, y: 130 };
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
        WM_MOUSEWHEEL if !ptr.is_null() => {
            let lines = (*ptr).borrow();
            if !lines.synced {
                let step = if (wp >> 16) as i16 > 0 { -1 } else { 1 };
                lines.scroll.set(
                    lines
                        .scroll
                        .get()
                        .saturating_add_signed(step)
                        .min(lines.rows.len().saturating_sub(1)),
                );
                InvalidateRect(hwnd, null(), 0);
            }
            0
        }
        WM_PAINT if !ptr.is_null() => {
            let mut ps = PAINTSTRUCT::default();
            let target = BeginPaint(hwnd, &mut ps);
            let mut r = RECT::default();
            GetClientRect(hwnd, &mut r);
            if !target.is_null() && r.right > 0 && r.bottom > 0 {
                let dc = CreateCompatibleDC(target);
                let bitmap = CreateCompatibleBitmap(target, r.right, r.bottom);
                if !dc.is_null() && !bitmap.is_null() {
                    let old = SelectObject(dc, bitmap);
                    paint(
                        dc,
                        r,
                        &(*ptr).borrow(),
                        GetDpiForWindow(hwnd).max(96) as i32,
                    );
                    BitBlt(target, 0, 0, r.right, r.bottom, dc, 0, 0, SRCCOPY);
                    SelectObject(dc, old);
                }
                DeleteObject(bitmap);
                DeleteDC(dc);
            }
            EndPaint(hwnd, &ps);
            0
        }
        _ => DefWindowProcW(hwnd, msg, wp, lp),
    }
}

unsafe fn paint(dc: HDC, r: RECT, lines: &Lines, dpi: i32) {
    let brush = CreateSolidBrush(0x201916);
    FillRect(dc, &r, brush);
    DeleteObject(brush);
    SetBkMode(dc, TRANSPARENT as i32);
    let margin = (18 * dpi / 96).min(r.right / 5);
    let size = (r.right / 19).clamp(17 * dpi / 96, 32 * dpi / 96);
    let font = CreateFontW(
        -size,
        0,
        0,
        0,
        600,
        0,
        0,
        0,
        DEFAULT_CHARSET as u32,
        0,
        0,
        CLEARTYPE_QUALITY as u32,
        0,
        w!("Segoe UI"),
    );
    let old = SelectObject(dc, font);
    let focus = lines.active.unwrap_or(lines.scroll.get());
    let flags = DT_CENTER | DT_WORDBREAK | DT_NOPREFIX | DT_EDITCONTROL;
    let draw = |i: usize, edge: i32, above: bool| {
        let text = &lines.rows[i].1;
        let mut b = RECT {
            left: margin,
            right: r.right - margin,
            top: 0,
            bottom: 0,
        };
        DrawTextW(
            dc,
            text.as_ptr(),
            text.len() as i32,
            &mut b,
            flags | DT_CALCRECT,
        );
        let height = b.bottom.max(size);
        b.right = r.right - margin;
        b.top = if above {
            edge - height
        } else if i == focus && (lines.synced || lines.rows.len() == 1) {
            ((r.bottom - height) / 2).max(0)
        } else {
            edge
        };
        b.bottom = b.top + height;
        let color = if lines.active == Some(i) {
            0xB4F690
        } else if !lines.synced {
            0xFBF8F5
        } else {
            0xBEB1AB
        };
        SetTextColor(dc, color);
        DrawTextW(dc, text.as_ptr(), text.len() as i32, &mut b, flags);
        if above {
            b.top - margin
        } else {
            b.bottom + margin
        }
    };
    let mut y = margin;
    for i in focus..lines.rows.len() {
        y = draw(i, y, false);
        if y >= r.bottom {
            break;
        }
    }
    if lines.synced && focus > 0 {
        let text = &lines.rows[focus].1;
        let mut b = RECT {
            left: margin,
            right: r.right - margin,
            top: 0,
            bottom: 0,
        };
        DrawTextW(
            dc,
            text.as_ptr(),
            text.len() as i32,
            &mut b,
            flags | DT_CALCRECT,
        );
        y = (r.bottom - b.bottom.max(size)) / 2 - margin;
        for i in (0..focus).rev() {
            if y <= 0 {
                break;
            }
            y = draw(i, y, true);
        }
    }
    SelectObject(dc, old);
    DeleteObject(font);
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
    fn window_is_topmost_and_closes_independently() {
        unsafe {
            let mut window = Popout::new().unwrap();
            let hwnd = window.hwnd;
            assert_ne!(GetWindowLongW(hwnd, GWL_EXSTYLE) as u32 & WS_EX_TOPMOST, 0);
            window.update("Window test".into(), None, "No lyrics yet", 1000, 0);
            UpdateWindow(hwnd);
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
            window.update("Track".into(), Some(page), "Lyrics unavailable", 3000, 0);
            UpdateWindow(hwnd);
            SendMessageW(hwnd, WM_MOUSEWHEEL, ((-120i16) as u16 as usize) << 16, 0);
            assert_eq!(window.lines.borrow().scroll.get(), 1);
            window.update("Next".into(), None, "Loading lyrics…", 3000, 0);
            assert_eq!(window.lines.borrow().scroll.get(), 0);
            assert_eq!(window.lines.borrow().rows.len(), 1);
            SendMessageW(hwnd, WM_CLOSE, 0, 0);
            assert_eq!(IsWindowVisible(hwnd), 0);
            drop(window);
            assert_eq!(IsWindow(hwnd), 0);
        }
    }
}
