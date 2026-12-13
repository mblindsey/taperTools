//! Plain top-level windows for plugins' own interfaces, one per platform:
//! Cocoa on macOS, Win32 on Windows and X11 (through Xlib loaded at run
//! time) on Linux. The plugin formats embed their view in [`Window::content`]
//! and size it with [`resize`]; when the user resizes a window (Windows and
//! Linux, where the host passes that on), the callback given to
//! [`Window::set_on_user_resize`] asks the plugin what size it takes.
//!
//! Every call must be made on the main thread.

/// Called with the size the user dragged a window to; returns the size the
/// plugin took instead, when that differs.
pub type OnUserResize = Box<dyn Fn(i32, i32) -> Option<(i32, i32)>>;

#[cfg(target_os = "macos")]
mod native {
    //! A plain Cocoa window, through the Objective-C runtime.
    use std::ffi::{c_char, c_void, CStr, CString};

    pub type Handle = *mut c_void;
    pub const NONE: Handle = std::ptr::null_mut();

    #[link(name = "objc")]
    extern "C" {
        fn objc_getClass(name: *const c_char) -> *mut c_void;
        fn sel_registerName(name: *const c_char) -> *mut c_void;
        fn objc_msgSend();
    }

    #[link(name = "AppKit", kind = "framework")]
    extern "C" {}

    #[repr(C)]
    #[derive(Clone, Copy)]
    struct Rect {
        x: f64,
        y: f64,
        w: f64,
        h: f64,
    }

    #[repr(C)]
    #[derive(Clone, Copy)]
    struct Size {
        w: f64,
        h: f64,
    }

    fn sel(name: &CStr) -> *mut c_void {
        unsafe { sel_registerName(name.as_ptr()) }
    }

    /// `objc_msgSend` with the signature `F` (each call site states the
    /// real one, as arm64 requires).
    unsafe fn msg<F: Copy>() -> F {
        let f = objc_msgSend as unsafe extern "C" fn();
        std::mem::transmute_copy(&f)
    }

    unsafe fn send0(obj: *mut c_void, name: &CStr) -> *mut c_void {
        msg::<unsafe extern "C" fn(*mut c_void, *mut c_void) -> *mut c_void>()(obj, sel(name))
    }

    pub struct Window(Handle);

    impl Window {
        pub fn new(title: &str, w: f64, h: f64, resizable: bool) -> Option<Window> {
            unsafe {
                let class = objc_getClass(c"NSWindow".as_ptr());
                if class.is_null() {
                    return None;
                }
                let alloc = send0(class, c"alloc");
                // Titled, closable, miniaturizable (+ resizable); buffered.
                let style: u64 = 1 | 2 | 4 | if resizable { 8 } else { 0 };
                let init = msg::<unsafe extern "C" fn(*mut c_void, *mut c_void, Rect, u64, u64, bool) -> *mut c_void>();
                let win = init(
                    alloc,
                    sel(c"initWithContentRect:styleMask:backing:defer:"),
                    Rect { x: 0.0, y: 0.0, w, h },
                    style,
                    2,
                    false,
                );
                if win.is_null() {
                    return None;
                }
                let set_bool = msg::<unsafe extern "C" fn(*mut c_void, *mut c_void, bool)>();
                set_bool(win, sel(c"setReleasedWhenClosed:"), false);
                let title = CString::new(title.replace('\0', "")).unwrap_or_default();
                let ns_string = objc_getClass(c"NSString".as_ptr());
                let from_utf8 = msg::<unsafe extern "C" fn(*mut c_void, *mut c_void, *const c_char) -> *mut c_void>();
                let t = from_utf8(ns_string, sel(c"stringWithUTF8String:"), title.as_ptr());
                let set_obj = msg::<unsafe extern "C" fn(*mut c_void, *mut c_void, *mut c_void)>();
                if !t.is_null() {
                    set_obj(win, sel(c"setTitle:"), t);
                }
                // Floats above TaperBench's window, as plugin windows do in
                // recording programs.
                let set_level = msg::<unsafe extern "C" fn(*mut c_void, *mut c_void, i64)>();
                set_level(win, sel(c"setLevel:"), 3);
                send0(win, c"center");
                Some(Window(win))
            }
        }

        pub fn handle(&self) -> Handle {
            self.0
        }

        pub fn content(&self) -> *mut c_void {
            unsafe { send0(self.0, c"contentView") }
        }

        pub fn show(&self) {
            unsafe {
                let set_obj = msg::<unsafe extern "C" fn(*mut c_void, *mut c_void, *mut c_void)>();
                set_obj(self.0, sel(c"makeKeyAndOrderFront:"), std::ptr::null_mut());
            }
        }

        pub fn visible(&self) -> bool {
            unsafe { msg::<unsafe extern "C" fn(*mut c_void, *mut c_void) -> bool>()(self.0, sel(c"isVisible")) }
        }

        /// Cocoa delivers the window's events itself.
        pub fn pump(&self) {}

        /// Cocoa resizes the plugin's view with the window itself.
        pub fn set_on_user_resize(&self, _f: Option<super::OnUserResize>) {}
    }

    impl Drop for Window {
        fn drop(&mut self) {
            unsafe {
                send0(self.0, c"close");
                send0(self.0, c"release");
            }
        }
    }

    pub fn resize(win: Handle, w: f64, h: f64) {
        if win.is_null() {
            return;
        }
        unsafe {
            let f = msg::<unsafe extern "C" fn(*mut c_void, *mut c_void, Size)>();
            f(win, sel(c"setContentSize:"), Size { w, h });
        }
    }
}

#[cfg(windows)]
mod native {
    //! A plain Win32 window. Its messages arrive through the message loop
    //! TaperBench's own window already runs on the main thread.
    use std::cell::Cell;
    use std::ffi::c_void;

    pub type Handle = *mut c_void;
    pub const NONE: Handle = std::ptr::null_mut();

    type Hwnd = *mut c_void;
    type WndProc = unsafe extern "system" fn(Hwnd, u32, usize, isize) -> isize;

    #[repr(C)]
    struct WndClassExW {
        size: u32,
        style: u32,
        proc_: Option<WndProc>,
        cls_extra: i32,
        wnd_extra: i32,
        instance: *mut c_void,
        icon: *mut c_void,
        cursor: *mut c_void,
        background: *mut c_void,
        menu_name: *const u16,
        class_name: *const u16,
        icon_small: *mut c_void,
    }

    #[repr(C)]
    #[derive(Default)]
    struct Rect {
        left: i32,
        top: i32,
        right: i32,
        bottom: i32,
    }

    #[link(name = "user32")]
    extern "system" {
        fn RegisterClassExW(c: *const WndClassExW) -> u16;
        fn CreateWindowExW(
            ex_style: u32,
            class: *const u16,
            title: *const u16,
            style: u32,
            x: i32,
            y: i32,
            w: i32,
            h: i32,
            parent: Hwnd,
            menu: *mut c_void,
            instance: *mut c_void,
            param: *mut c_void,
        ) -> Hwnd;
        fn DestroyWindow(w: Hwnd) -> i32;
        fn DefWindowProcW(w: Hwnd, msg: u32, wp: usize, lp: isize) -> isize;
        fn ShowWindow(w: Hwnd, cmd: i32) -> i32;
        fn SetForegroundWindow(w: Hwnd) -> i32;
        fn IsWindowVisible(w: Hwnd) -> i32;
        fn IsIconic(w: Hwnd) -> i32;
        fn GetActiveWindow() -> Hwnd;
        fn GetAncestor(w: Hwnd, flags: u32) -> Hwnd;
        fn GetWindowRect(w: Hwnd, r: *mut Rect) -> i32;
        fn SetWindowPos(w: Hwnd, after: Hwnd, x: i32, y: i32, cx: i32, cy: i32, flags: u32) -> i32;
        fn AdjustWindowRectExForDpi(r: *mut Rect, style: u32, menu: i32, ex_style: u32, dpi: u32) -> i32;
        fn GetDpiForWindow(w: Hwnd) -> u32;
        fn LoadCursorW(instance: *mut c_void, name: *const u16) -> *mut c_void;
        #[cfg(target_pointer_width = "64")]
        fn SetWindowLongPtrW(w: Hwnd, index: i32, v: isize) -> isize;
        #[cfg(target_pointer_width = "64")]
        fn GetWindowLongPtrW(w: Hwnd, index: i32) -> isize;
        #[cfg(target_pointer_width = "32")]
        #[link_name = "SetWindowLongW"]
        fn SetWindowLongPtrW(w: Hwnd, index: i32, v: isize) -> isize;
        #[cfg(target_pointer_width = "32")]
        #[link_name = "GetWindowLongW"]
        fn GetWindowLongPtrW(w: Hwnd, index: i32) -> isize;
    }

    #[link(name = "kernel32")]
    extern "system" {
        fn GetModuleHandleW(name: *const u16) -> *mut c_void;
    }

    const WM_SIZE: u32 = 0x0005;
    const WM_CLOSE: u32 = 0x0010;
    const SIZE_MINIMIZED: usize = 1;
    const GWL_STYLE: i32 = -16;
    const GWL_EXSTYLE: i32 = -20;
    const GWLP_USERDATA: i32 = -21;
    const GA_ROOTOWNER: u32 = 3;
    const SW_HIDE: i32 = 0;
    const SW_SHOW: i32 = 5;
    const SW_RESTORE: i32 = 9;
    const SWP_NOMOVE: u32 = 0x0002;
    const SWP_NOZORDER: u32 = 0x0004;
    const SWP_NOACTIVATE: u32 = 0x0010;
    const WS_CAPTION: u32 = 0x00C0_0000;
    const WS_SYSMENU: u32 = 0x0008_0000;
    const WS_THICKFRAME: u32 = 0x0004_0000;
    const WS_MINIMIZEBOX: u32 = 0x0002_0000;
    const WS_MAXIMIZEBOX: u32 = 0x0001_0000;
    const WS_CLIPCHILDREN: u32 = 0x0200_0000;
    const CW_USEDEFAULT: i32 = i32::MIN;
    const COLOR_BTNFACE: usize = 15;
    const IDC_ARROW: usize = 32512;

    fn wide(s: &str) -> Vec<u16> {
        s.encode_utf16().filter(|&c| c != 0).chain(std::iter::once(0)).collect()
    }

    fn class_name() -> &'static [u16] {
        static NAME: std::sync::OnceLock<Vec<u16>> = std::sync::OnceLock::new();
        NAME.get_or_init(|| wide("TaperBenchPluginWindow"))
    }

    /// What the window procedure needs: where to pass the user's resizing
    /// on to the plugin.
    #[derive(Default)]
    struct State {
        on_resize: std::cell::RefCell<Option<super::OnUserResize>>,
        /// Set while we resize the window ourselves, so that doesn't come
        /// back to the plugin as the user's resizing.
        resizing: Cell<bool>,
    }

    unsafe fn state(w: Hwnd) -> Option<&'static State> {
        (GetWindowLongPtrW(w, GWLP_USERDATA) as *const State).as_ref()
    }

    unsafe extern "system" fn window_proc(w: Hwnd, msg: u32, wp: usize, lp: isize) -> isize {
        match msg {
            // Closing hides the window; the GUI notices and lets it go.
            WM_CLOSE => {
                ShowWindow(w, SW_HIDE);
                return 0;
            }
            WM_SIZE if wp != SIZE_MINIMIZED => {
                if let Some(st) = state(w) {
                    let (cw, ch) = ((lp & 0xffff) as i32, ((lp >> 16) & 0xffff) as i32);
                    if !st.resizing.get() {
                        let took = st.on_resize.borrow().as_ref().and_then(|f| f(cw, ch));
                        if let Some((nw, nh)) = took {
                            resize(w, nw as f64, nh as f64);
                        }
                    }
                }
            }
            _ => {}
        }
        DefWindowProcW(w, msg, wp, lp)
    }

    /// The window's outer size for a client area of `w` x `h`.
    unsafe fn outer(win: Hwnd, style: u32, ex_style: u32, w: i32, h: i32) -> (i32, i32) {
        let mut r = Rect { left: 0, top: 0, right: w, bottom: h };
        let dpi = if win.is_null() { 96 } else { GetDpiForWindow(win).max(96) };
        AdjustWindowRectExForDpi(&mut r, style, 0, ex_style, dpi);
        (r.right - r.left, r.bottom - r.top)
    }

    pub struct Window {
        hwnd: Hwnd,
        _state: Box<State>,
    }

    impl Window {
        pub fn new(title: &str, w: f64, h: f64, resizable: bool) -> Option<Window> {
            unsafe {
                let instance = GetModuleHandleW(std::ptr::null());
                static REGISTER: std::sync::Once = std::sync::Once::new();
                REGISTER.call_once(|| {
                    let class = WndClassExW {
                        size: std::mem::size_of::<WndClassExW>() as u32,
                        style: 0,
                        proc_: Some(window_proc),
                        cls_extra: 0,
                        wnd_extra: 0,
                        instance,
                        icon: std::ptr::null_mut(),
                        cursor: LoadCursorW(std::ptr::null_mut(), IDC_ARROW as *const u16),
                        background: (COLOR_BTNFACE + 1) as *mut c_void,
                        menu_name: std::ptr::null(),
                        class_name: class_name().as_ptr(),
                        icon_small: std::ptr::null_mut(),
                    };
                    RegisterClassExW(&class);
                });
                // Owned by TaperBench's window, so it stays above it and
                // minimizes with it, as plugin windows do in recording
                // programs.
                let active = GetActiveWindow();
                let owner = if active.is_null() { active } else { GetAncestor(active, GA_ROOTOWNER) };
                let style = WS_CAPTION
                    | WS_SYSMENU
                    | WS_MINIMIZEBOX
                    | WS_CLIPCHILDREN
                    | if resizable { WS_THICKFRAME | WS_MAXIMIZEBOX } else { 0 };
                let (ow, oh) = outer(owner, style, 0, w.round() as i32, h.round() as i32);
                let title = wide(title);
                let hwnd = CreateWindowExW(
                    0,
                    class_name().as_ptr(),
                    title.as_ptr(),
                    style,
                    CW_USEDEFAULT,
                    CW_USEDEFAULT,
                    ow,
                    oh,
                    owner,
                    std::ptr::null_mut(),
                    instance,
                    std::ptr::null_mut(),
                );
                if hwnd.is_null() {
                    return None;
                }
                let state = Box::<State>::default();
                SetWindowLongPtrW(hwnd, GWLP_USERDATA, &*state as *const State as isize);
                // The DPI is known now the window exists: size it again for
                // it, centred on TaperBench's window.
                let (ow, oh) = outer(hwnd, style, 0, w.round() as i32, h.round() as i32);
                let mut r = Rect::default();
                if !owner.is_null() && GetWindowRect(owner, &mut r) != 0 {
                    let (x, y) = ((r.left + r.right - ow) / 2, (r.top + r.bottom - oh) / 2);
                    SetWindowPos(hwnd, std::ptr::null_mut(), x.max(0), y.max(0), ow, oh, SWP_NOZORDER | SWP_NOACTIVATE);
                } else {
                    SetWindowPos(hwnd, std::ptr::null_mut(), 0, 0, ow, oh, SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE);
                }
                Some(Window { hwnd, _state: state })
            }
        }

        pub fn handle(&self) -> Handle {
            self.hwnd
        }

        pub fn content(&self) -> *mut c_void {
            self.hwnd
        }

        pub fn show(&self) {
            unsafe {
                ShowWindow(self.hwnd, if IsIconic(self.hwnd) != 0 { SW_RESTORE } else { SW_SHOW });
                SetForegroundWindow(self.hwnd);
            }
        }

        pub fn visible(&self) -> bool {
            unsafe { IsWindowVisible(self.hwnd) != 0 }
        }

        /// The main thread's message loop delivers the window's messages.
        pub fn pump(&self) {}

        pub fn set_on_user_resize(&self, f: Option<super::OnUserResize>) {
            *self._state.on_resize.borrow_mut() = f;
        }
    }

    impl Drop for Window {
        fn drop(&mut self) {
            unsafe {
                SetWindowLongPtrW(self.hwnd, GWLP_USERDATA, 0);
                DestroyWindow(self.hwnd);
            }
        }
    }

    pub fn resize(win: Handle, w: f64, h: f64) {
        if win.is_null() {
            return;
        }
        unsafe {
            let style = GetWindowLongPtrW(win, GWL_STYLE) as u32;
            let ex_style = GetWindowLongPtrW(win, GWL_EXSTYLE) as u32;
            let (ow, oh) = outer(win, style, ex_style, w.round() as i32, h.round() as i32);
            let st = state(win);
            if let Some(st) = st {
                st.resizing.set(true);
            }
            SetWindowPos(win, std::ptr::null_mut(), 0, 0, ow, oh, SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE);
            if let Some(st) = st {
                st.resizing.set(false);
            }
        }
    }
}

#[cfg(target_os = "linux")]
mod native {
    //! A plain X11 window, through Xlib loaded at run time (so TaperBench
    //! still starts where it's missing). VST3 and CLAP plugins on Linux embed
    //! their interface in an X11 window, under Wayland too (through XWayland).
    //! Each window has its own connection, whose events [`Window::pump`]
    //! handles on the main thread.
    use std::cell::Cell;
    use std::ffi::{c_char, c_int, c_long, c_uchar, c_uint, c_ulong, c_void, CStr, CString};

    #[derive(Clone, Copy)]
    pub struct Handle {
        dpy: *mut c_void,
        win: c_ulong,
        resizable: bool,
    }

    pub const NONE: Handle = Handle { dpy: std::ptr::null_mut(), win: 0, resizable: false };

    type Display = c_void;
    type Xid = c_ulong;

    #[repr(C)]
    #[derive(Clone, Copy)]
    struct ClientMessage {
        kind: c_int,
        serial: c_ulong,
        send_event: c_int,
        display: *mut Display,
        window: Xid,
        message_type: Xid,
        format: c_int,
        data: [c_long; 5],
    }

    #[repr(C)]
    #[derive(Clone, Copy)]
    struct Configure {
        kind: c_int,
        serial: c_ulong,
        send_event: c_int,
        display: *mut Display,
        event: Xid,
        window: Xid,
        x: c_int,
        y: c_int,
        width: c_int,
        height: c_int,
    }

    #[repr(C)]
    union Event {
        kind: c_int,
        client: ClientMessage,
        configure: Configure,
        pad: [c_long; 24],
    }

    #[repr(C)]
    #[derive(Default)]
    struct SizeHints {
        flags: c_long,
        x: c_int,
        y: c_int,
        width: c_int,
        height: c_int,
        min_width: c_int,
        min_height: c_int,
        max_width: c_int,
        max_height: c_int,
        width_inc: c_int,
        height_inc: c_int,
        min_aspect: [c_int; 2],
        max_aspect: [c_int; 2],
        base_width: c_int,
        base_height: c_int,
        win_gravity: c_int,
    }

    const CONFIGURE_NOTIFY: c_int = 22;
    const CLIENT_MESSAGE: c_int = 33;
    const STRUCTURE_NOTIFY_MASK: c_long = 1 << 17;
    const P_POSITION: c_long = 1 << 2;
    const P_SIZE: c_long = 1 << 3;
    const P_MIN_SIZE: c_long = 1 << 4;
    const P_MAX_SIZE: c_long = 1 << 5;
    const XA_CARDINAL: Xid = 6;
    const XA_STRING: Xid = 31;
    const XA_WINDOW: Xid = 33;

    /// The Xlib functions used here.
    struct Xlib {
        open_display: unsafe extern "C" fn(*const c_char) -> *mut Display,
        close_display: unsafe extern "C" fn(*mut Display) -> c_int,
        default_screen: unsafe extern "C" fn(*mut Display) -> c_int,
        root_window: unsafe extern "C" fn(*mut Display, c_int) -> Xid,
        display_width: unsafe extern "C" fn(*mut Display, c_int) -> c_int,
        display_height: unsafe extern "C" fn(*mut Display, c_int) -> c_int,
        create_simple_window:
            unsafe extern "C" fn(*mut Display, Xid, c_int, c_int, c_uint, c_uint, c_uint, c_ulong, c_ulong) -> Xid,
        destroy_window: unsafe extern "C" fn(*mut Display, Xid) -> c_int,
        map_raised: unsafe extern "C" fn(*mut Display, Xid) -> c_int,
        unmap_window: unsafe extern "C" fn(*mut Display, Xid) -> c_int,
        resize_window: unsafe extern "C" fn(*mut Display, Xid, c_uint, c_uint) -> c_int,
        select_input: unsafe extern "C" fn(*mut Display, Xid, c_long) -> c_int,
        store_name: unsafe extern "C" fn(*mut Display, Xid, *const c_char) -> c_int,
        intern_atom: unsafe extern "C" fn(*mut Display, *const c_char, c_int) -> Xid,
        change_property:
            unsafe extern "C" fn(*mut Display, Xid, Xid, Xid, c_int, c_int, *const c_uchar, c_int) -> c_int,
        get_window_property: unsafe extern "C" fn(
            *mut Display,
            Xid,
            Xid,
            c_long,
            c_long,
            c_int,
            Xid,
            *mut Xid,
            *mut c_int,
            *mut c_ulong,
            *mut c_ulong,
            *mut *mut c_uchar,
        ) -> c_int,
        free: unsafe extern "C" fn(*mut c_void) -> c_int,
        set_wm_protocols: unsafe extern "C" fn(*mut Display, Xid, *mut Xid, c_int) -> c_int,
        set_wm_normal_hints: unsafe extern "C" fn(*mut Display, Xid, *mut SizeHints),
        set_transient_for_hint: unsafe extern "C" fn(*mut Display, Xid, Xid) -> c_int,
        pending: unsafe extern "C" fn(*mut Display) -> c_int,
        next_event: unsafe extern "C" fn(*mut Display, *mut Event) -> c_int,
        flush: unsafe extern "C" fn(*mut Display) -> c_int,
        _lib: libloading::Library,
    }

    fn xlib() -> Option<&'static Xlib> {
        static X: std::sync::OnceLock<Option<Xlib>> = std::sync::OnceLock::new();
        X.get_or_init(|| unsafe {
            let lib =
                libloading::Library::new("libX11.so.6").or_else(|_| libloading::Library::new("libX11.so")).ok()?;
            macro_rules! f {
                ($name:literal) => {
                    *lib.get(concat!($name, "\0").as_bytes()).ok()?
                };
            }
            Some(Xlib {
                open_display: f!("XOpenDisplay"),
                close_display: f!("XCloseDisplay"),
                default_screen: f!("XDefaultScreen"),
                root_window: f!("XRootWindow"),
                display_width: f!("XDisplayWidth"),
                display_height: f!("XDisplayHeight"),
                create_simple_window: f!("XCreateSimpleWindow"),
                destroy_window: f!("XDestroyWindow"),
                map_raised: f!("XMapRaised"),
                unmap_window: f!("XUnmapWindow"),
                resize_window: f!("XResizeWindow"),
                select_input: f!("XSelectInput"),
                store_name: f!("XStoreName"),
                intern_atom: f!("XInternAtom"),
                change_property: f!("XChangeProperty"),
                get_window_property: f!("XGetWindowProperty"),
                free: f!("XFree"),
                set_wm_protocols: f!("XSetWMProtocols"),
                set_wm_normal_hints: f!("XSetWMNormalHints"),
                set_transient_for_hint: f!("XSetTransientForHint"),
                pending: f!("XPending"),
                next_event: f!("XNextEvent"),
                flush: f!("XFlush"),
                _lib: lib,
            })
        })
        .as_ref()
    }

    unsafe fn atom(x: &Xlib, dpy: *mut Display, name: &CStr) -> Xid {
        (x.intern_atom)(dpy, name.as_ptr(), 0)
    }

    /// One 32-bit value of a window property (returned as a C long).
    unsafe fn prop(x: &Xlib, dpy: *mut Display, win: Xid, name: &CStr, kind: Xid) -> Option<c_ulong> {
        let (mut actual, mut format, mut n, mut after) = (0, 0, 0, 0);
        let mut data: *mut c_uchar = std::ptr::null_mut();
        let ok = (x.get_window_property)(
            dpy,
            win,
            atom(x, dpy, name),
            0,
            1,
            0,
            kind,
            &mut actual,
            &mut format,
            &mut n,
            &mut after,
            &mut data,
        ) == 0;
        if data.is_null() {
            return None;
        }
        let v = (ok && format == 32 && n >= 1).then(|| *(data as *const c_ulong));
        (x.free)(data as *mut c_void);
        v
    }

    /// Fixed-size windows tell the window manager so (minimum = maximum).
    unsafe fn set_hints(x: &Xlib, h: Handle, w: c_int, ht: c_int, pos: Option<(c_int, c_int)>) {
        let mut hints = SizeHints { flags: P_SIZE, width: w, height: ht, ..Default::default() };
        if let Some((px, py)) = pos {
            hints.flags |= P_POSITION;
            hints.x = px;
            hints.y = py;
        }
        if !h.resizable {
            hints.flags |= P_MIN_SIZE | P_MAX_SIZE;
            (hints.min_width, hints.min_height, hints.max_width, hints.max_height) = (w, ht, w, ht);
        }
        (x.set_wm_normal_hints)(h.dpy, h.win, &mut hints);
    }

    pub struct Window {
        h: Handle,
        wm_delete: Xid,
        visible: Cell<bool>,
        on_resize: std::cell::RefCell<Option<super::OnUserResize>>,
    }

    impl Window {
        pub fn new(title: &str, w: f64, h: f64, resizable: bool) -> Option<Window> {
            let x = xlib()?;
            unsafe {
                let dpy = (x.open_display)(std::ptr::null());
                if dpy.is_null() {
                    return None;
                }
                let screen = (x.default_screen)(dpy);
                let root = (x.root_window)(dpy, screen);
                let (w, h) = (w.round() as c_int, h.round() as c_int);
                let px = (((x.display_width)(dpy, screen) - w) / 2).max(0);
                let py = (((x.display_height)(dpy, screen) - h) / 2).max(0);
                let win = (x.create_simple_window)(dpy, root, px, py, w as c_uint, h as c_uint, 0, 0, 0);
                if win == 0 {
                    (x.close_display)(dpy);
                    return None;
                }
                let handle = Handle { dpy, win, resizable };
                (x.select_input)(dpy, win, STRUCTURE_NOTIFY_MASK);
                let title_c = CString::new(title.replace('\0', "")).unwrap_or_default();
                (x.store_name)(dpy, win, title_c.as_ptr());
                let bytes = title_c.as_bytes();
                (x.change_property)(
                    dpy,
                    win,
                    atom(x, dpy, c"_NET_WM_NAME"),
                    atom(x, dpy, c"UTF8_STRING"),
                    8,
                    0,
                    bytes.as_ptr(),
                    bytes.len() as c_int,
                );
                let class = b"taperbench\0TaperBench\0";
                (x.change_property)(
                    dpy,
                    win,
                    atom(x, dpy, c"WM_CLASS"),
                    XA_STRING,
                    8,
                    0,
                    class.as_ptr(),
                    class.len() as c_int,
                );
                let mut wm_delete = atom(x, dpy, c"WM_DELETE_WINDOW");
                (x.set_wm_protocols)(dpy, win, &mut wm_delete, 1);
                set_hints(x, handle, w, h, Some((px, py)));
                // Kept above TaperBench's window, as plugin windows are in
                // recording programs, when that window is an X11 one (it's
                // the active window just after the click that opens this).
                if let Some(active) = prop(x, dpy, root, c"_NET_ACTIVE_WINDOW", XA_WINDOW) {
                    if active != 0 && prop(x, dpy, active, c"_NET_WM_PID", XA_CARDINAL) == Some(std::process::id() as _)
                    {
                        (x.set_transient_for_hint)(dpy, win, active);
                    }
                }
                (x.flush)(dpy);
                Some(Window { h: handle, wm_delete, visible: Cell::new(false), on_resize: Default::default() })
            }
        }

        pub fn handle(&self) -> Handle {
            self.h
        }

        pub fn content(&self) -> *mut c_void {
            self.h.win as *mut c_void
        }

        pub fn show(&self) {
            let Some(x) = xlib() else { return };
            unsafe {
                (x.map_raised)(self.h.dpy, self.h.win);
                (x.flush)(self.h.dpy);
            }
            self.visible.set(true);
        }

        pub fn visible(&self) -> bool {
            self.visible.get()
        }

        /// Handle the window's events: closing it, and the user resizing it.
        pub fn pump(&self) {
            let Some(x) = xlib() else { return };
            unsafe {
                while (x.pending)(self.h.dpy) > 0 {
                    let mut ev: Event = std::mem::zeroed();
                    (x.next_event)(self.h.dpy, &mut ev);
                    match ev.kind {
                        CLIENT_MESSAGE if ev.client.data[0] as Xid == self.wm_delete => {
                            // Closing hides the window; the GUI notices and
                            // lets it go.
                            (x.unmap_window)(self.h.dpy, self.h.win);
                            self.visible.set(false);
                        }
                        CONFIGURE_NOTIFY if ev.configure.window == self.h.win => {
                            let (w, h) = (ev.configure.width, ev.configure.height);
                            let took = self.on_resize.borrow().as_ref().and_then(|f| f(w, h));
                            if let Some((nw, nh)) = took {
                                resize(self.h, nw as f64, nh as f64);
                            }
                        }
                        _ => {}
                    }
                }
                (x.flush)(self.h.dpy);
            }
        }

        pub fn set_on_user_resize(&self, f: Option<super::OnUserResize>) {
            *self.on_resize.borrow_mut() = f;
        }
    }

    impl Drop for Window {
        fn drop(&mut self) {
            let Some(x) = xlib() else { return };
            unsafe {
                (x.destroy_window)(self.h.dpy, self.h.win);
                (x.close_display)(self.h.dpy);
            }
        }
    }

    pub fn resize(win: Handle, w: f64, h: f64) {
        let Some(x) = xlib() else { return };
        if win.dpy.is_null() {
            return;
        }
        let (w, h) = (w.round().max(1.0) as c_int, h.round().max(1.0) as c_int);
        unsafe {
            set_hints(x, win, w, h, None);
            (x.resize_window)(win.dpy, win.win, w as c_uint, h as c_uint);
            (x.flush)(win.dpy);
        }
    }
}

#[cfg(not(any(target_os = "macos", windows, target_os = "linux")))]
mod native {
    //! Plugin windows aren't shown on this system.
    use std::ffi::c_void;

    pub type Handle = *mut c_void;
    pub const NONE: Handle = std::ptr::null_mut();

    pub struct Window;

    impl Window {
        pub fn new(_title: &str, _w: f64, _h: f64, _resizable: bool) -> Option<Window> {
            None
        }
        pub fn handle(&self) -> Handle {
            NONE
        }
        pub fn content(&self) -> *mut c_void {
            NONE
        }
        pub fn show(&self) {}
        pub fn visible(&self) -> bool {
            false
        }
        pub fn pump(&self) {}
        pub fn set_on_user_resize(&self, _f: Option<super::OnUserResize>) {}
    }

    pub fn resize(_win: Handle, _w: f64, _h: f64) {}
}

pub use native::*;
