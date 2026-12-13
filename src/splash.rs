//! The window shown at start: what happens until the game's own window opens (loading and
//! compiling the game), or why the game cannot start; the text goes to stderr too. Windows: a
//! plain Win32 window on its own thread, so it keeps answering while we work. Elsewhere only
//! stderr. None with HOGS_BATCH set (tests).

#[cfg(windows)]
mod win {
    use std::sync::Mutex;
    use std::sync::atomic::{AtomicBool, AtomicIsize, AtomicU32, Ordering};
    use std::thread::JoinHandle;
    use windows_sys::Win32::Foundation::*;
    use windows_sys::Win32::Graphics::Gdi::*;
    use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows_sys::Win32::UI::HiDpi::*;
    use windows_sys::Win32::UI::WindowsAndMessaging::*;

    static WINDOW: AtomicIsize = AtomicIsize::new(0);
    static TEXT: AtomicIsize = AtomicIsize::new(0);
    static BUTTON: AtomicIsize = AtomicIsize::new(0);
    static BAR: AtomicIsize = AtomicIsize::new(0);
    /// the bar's fill in 1/1000, u32::MAX: no bar
    static FILL: AtomicU32 = AtomicU32::new(u32::MAX);
    /// we close it (the game starts, or the player read an error): not the player quitting
    static OURS: AtomicBool = AtomicBool::new(false);
    static THREAD: Mutex<Option<JoinHandle<()>>> = Mutex::new(None);

    const CLOSE_ID: usize = 1;
    const TITLE: &str = "Hogs of War";

    fn wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain([0]).collect()
    }

    pub fn show() {
        let mut t = THREAD.lock().unwrap_or_else(|e| e.into_inner());
        if t.is_some() || std::env::var_os("HOGS_BATCH").is_some() {
            return;
        }
        let (ready, wait) = std::sync::mpsc::channel();
        *t = Some(std::thread::spawn(move || unsafe { run(ready) }));
        let _ = wait.recv();
    }

    pub fn status(text: &str) {
        let h = TEXT.load(Ordering::Acquire);
        if h != 0 {
            let w = wide(text);
            unsafe { SetWindowTextW(h as HWND, w.as_ptr()) };
        }
    }

    /// The bar: `fill` 0.0 to 1.0, None hides it.
    pub fn bar(fill: Option<f32>) {
        let v = fill.map_or(u32::MAX, |f| (f.clamp(0.0, 1.0) * 1000.0) as u32);
        if FILL.swap(v, Ordering::AcqRel) == v {
            return;
        }
        let h = BAR.load(Ordering::Acquire) as HWND;
        if !h.is_null() {
            unsafe {
                ShowWindow(h, if fill.is_some() { SW_SHOWNA } else { SW_HIDE });
                InvalidateRect(h, std::ptr::null(), 0);
            }
        }
    }

    pub fn close() {
        OURS.store(true, Ordering::Release);
        let h = WINDOW.load(Ordering::Acquire);
        if h != 0 {
            unsafe { PostMessageW(h as HWND, WM_CLOSE, 0, 0) };
        }
    }

    /// Show an error with a Close button and wait until the player closes it.
    pub fn fail(text: &str) {
        show();
        if WINDOW.load(Ordering::Acquire) == 0 {
            return;
        }
        OURS.store(true, Ordering::Release);
        bar(None);
        status(text);
        unsafe { ShowWindow(BUTTON.load(Ordering::Acquire) as HWND, SW_SHOW) };
        let t = THREAD.lock().unwrap_or_else(|e| e.into_inner()).take();
        if let Some(t) = t {
            let _ = t.join();
        }
    }

    unsafe fn run(ready: std::sync::mpsc::Sender<()>) {
        unsafe {
            // as winit does: the game's window must see the display's real pixels
            SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
            let px = |v: i32| v * GetDpiForSystem() as i32 / 96;
            let inst = GetModuleHandleW(std::ptr::null());
            let class = wide("HogsSplash");
            let wc = WNDCLASSW {
                lpfnWndProc: Some(proc_),
                hInstance: inst,
                hCursor: LoadCursorW(std::ptr::null_mut(), IDC_ARROW),
                hbrBackground: (COLOR_BTNFACE + 1) as usize as HBRUSH,
                lpszClassName: class.as_ptr(),
                ..std::mem::zeroed()
            };
            RegisterClassW(&wc);
            let bar_class = wide("HogsSplashBar");
            let wc = WNDCLASSW { lpfnWndProc: Some(bar_proc), lpszClassName: bar_class.as_ptr(), hbrBackground: std::ptr::null_mut(), ..wc };
            RegisterClassW(&wc);
            let (w, h) = (px(560), px(340));
            let (sw, sh) = (GetSystemMetrics(SM_CXSCREEN), GetSystemMetrics(SM_CYSCREEN));
            let title = wide(TITLE);
            let hwnd = CreateWindowExW(
                0,
                class.as_ptr(),
                title.as_ptr(),
                WS_CAPTION | WS_SYSMENU | WS_VISIBLE,
                (sw - w) / 2,
                (sh - h) / 2,
                w,
                h,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                inst,
                std::ptr::null(),
            );
            if hwnd.is_null() {
                let _ = ready.send(());
                return;
            }
            let font = |size: i32, weight: i32| {
                let face = wide("Segoe UI");
                CreateFontW(-px(size), 0, 0, 0, weight, 0, 0, 0, 1, 0, 0, 5, 0, face.as_ptr())
            };
            let (big, normal) = (font(22, 600), font(15, 400));
            let child = |class: &str, text: &str, style: u32, x: i32, y: i32, w: i32, h: i32, id: usize, f: HFONT| {
                let (c, t) = (wide(class), wide(text));
                let c = CreateWindowExW(
                    0,
                    c.as_ptr(),
                    t.as_ptr(),
                    WS_CHILD | style,
                    px(x),
                    px(y),
                    px(w),
                    px(h),
                    hwnd,
                    id as HMENU,
                    inst,
                    std::ptr::null(),
                );
                SendMessageW(c, WM_SETFONT, f as WPARAM, 1);
                c
            };
            // SS_NOPREFIX: an & in a path is not an underline; SS_EDITCONTROL:
            // long paths wrap
            child("STATIC", TITLE, WS_VISIBLE | 0x80, 20, 16, 510, 32, 0, big);
            let text = child("STATIC", "Starting...", WS_VISIBLE | 0x80 | 0x2000, 20, 58, 510, 140, 0, normal);
            let fill = FILL.load(Ordering::Acquire) != u32::MAX;
            let bar = child("HogsSplashBar", "", if fill { WS_VISIBLE } else { 0 }, 20, 210, 510, 20, 0, normal);
            BAR.store(bar as isize, Ordering::Release);
            let button = child("BUTTON", "Close", BS_DEFPUSHBUTTON as u32 | WS_TABSTOP, 430, 255, 100, 28, CLOSE_ID, normal);
            TEXT.store(text as isize, Ordering::Release);
            BUTTON.store(button as isize, Ordering::Release);
            WINDOW.store(hwnd as isize, Ordering::Release);
            SetForegroundWindow(hwnd);
            let _ = ready.send(());
            let mut msg: MSG = std::mem::zeroed();
            while GetMessageW(&mut msg, std::ptr::null_mut(), 0, 0) > 0 {
                TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
            WINDOW.store(0, Ordering::Release);
            TEXT.store(0, Ordering::Release);
            BAR.store(0, Ordering::Release);
            DeleteObject(big as HGDIOBJ);
            DeleteObject(normal as HGDIOBJ);
        }
    }

    /// The bar: a frame, filled from the left in the selection colour.
    unsafe extern "system" fn bar_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
        unsafe {
            if msg != WM_PAINT {
                return DefWindowProcW(hwnd, msg, wp, lp);
            }
            let mut ps: PAINTSTRUCT = std::mem::zeroed();
            let dc = BeginPaint(hwnd, &mut ps);
            let mut r: RECT = std::mem::zeroed();
            GetClientRect(hwnd, &mut r);
            FillRect(dc, &r, GetSysColorBrush(COLOR_BTNSHADOW));
            let inner = RECT { left: r.left + 1, top: r.top + 1, right: r.right - 1, bottom: r.bottom - 1 };
            FillRect(dc, &inner, GetSysColorBrush(COLOR_WINDOW));
            let fill = FILL.load(Ordering::Acquire).min(1000) as i32;
            let done = RECT { right: inner.left + (inner.right - inner.left) * fill / 1000, ..inner };
            FillRect(dc, &done, GetSysColorBrush(COLOR_HIGHLIGHT));
            EndPaint(hwnd, &ps);
            0
        }
    }

    unsafe extern "system" fn proc_(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
        unsafe {
            match msg {
                WM_COMMAND if wp & 0xffff == CLOSE_ID => {
                    DestroyWindow(hwnd);
                    0
                }
                WM_CLOSE => {
                    DestroyWindow(hwnd);
                    0
                }
                WM_DESTROY => {
                    if !OURS.load(Ordering::Acquire) {
                        // the player closed it while we were starting
                        std::process::exit(0);
                    }
                    PostQuitMessage(0);
                    0
                }
                _ => DefWindowProcW(hwnd, msg, wp, lp),
            }
        }
    }
}

/// Open the window (does nothing when it is open, or with HOGS_BATCH).
pub fn show() {
    #[cfg(windows)]
    win::show();
}

/// What happens now.
pub fn status(text: &str) {
    eprintln!("{text}");
    #[cfg(windows)]
    win::status(text);
}

/// Progress: the text and the bar's fill (0.0 to 1.0), not on stderr (it comes often).
pub fn progress(text: &str, fill: f32) {
    #[cfg(windows)]
    {
        win::status(text);
        win::bar(Some(fill));
    }
    #[cfg(not(windows))]
    let _ = (text, fill);
}

/// The game's window is there: close ours.
pub fn close() {
    #[cfg(windows)]
    win::close();
}

/// Why the game cannot start: in the window (until the player closes it), and on stderr.
pub fn fail(text: &str) {
    eprintln!("{text}");
    #[cfg(windows)]
    win::fail(text);
}
