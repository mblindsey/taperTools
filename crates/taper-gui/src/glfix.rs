//! Keep our OpenGL context current on the main thread.
//!
//! Some plugins draw their own interfaces with OpenGL (Native Instruments'
//! Qt-based ones, for one) and leave their own context current on the main
//! thread when they are loaded or called. On macOS, eframe only checks that
//! its context still belongs to our window, not that it is the current one,
//! so it would go on drawing into the plugin's context: the window turns
//! black and flickers. Each frame, before and after the app's own code
//! (which is where plugins are loaded and called), put ours back.

#[cfg(target_os = "macos")]
mod imp {
    use std::ffi::{c_char, c_void};
    use std::sync::atomic::{AtomicPtr, Ordering};

    #[link(name = "objc")]
    extern "C" {
        fn objc_getClass(name: *const c_char) -> *mut c_void;
        fn sel_registerName(name: *const c_char) -> *mut c_void;
        fn objc_msgSend();
    }

    // AppKit, where NSOpenGLContext lives, is already linked by winit.

    /// Our context, from the first frame (owned by eframe for the life of
    /// the window).
    static OURS: AtomicPtr<c_void> = AtomicPtr::new(std::ptr::null_mut());

    unsafe fn send(receiver: *mut c_void, selector: &[u8]) -> *mut c_void {
        // SAFETY: both messages used here take no arguments and return an
        // object pointer (or nothing), matching this signature.
        let f: unsafe extern "C" fn(*mut c_void, *mut c_void) -> *mut c_void =
            std::mem::transmute(objc_msgSend as unsafe extern "C" fn());
        f(receiver, sel_registerName(selector.as_ptr() as *const c_char))
    }

    fn current() -> *mut c_void {
        // SAFETY: a class method with no arguments, on the main thread.
        unsafe {
            let class = objc_getClass(c"NSOpenGLContext".as_ptr());
            if class.is_null() {
                return std::ptr::null_mut();
            }
            send(class, b"currentContext\0")
        }
    }

    pub fn restore() {
        let now = current();
        let ours = OURS.load(Ordering::Relaxed);
        if ours.is_null() {
            // First frame: eframe has just made its context current.
            OURS.store(now, Ordering::Relaxed);
        } else if now != ours {
            // SAFETY: `ours` is eframe's NSOpenGLContext, alive while the
            // window is; makeCurrentContext takes no arguments.
            unsafe {
                send(ours, b"makeCurrentContext\0");
            }
        }
    }
}

#[cfg(not(target_os = "macos"))]
mod imp {
    /// Elsewhere eframe notices a changed context itself.
    pub fn restore() {}
}

/// Puts our context back when made and again when dropped: hold one for
/// the whole of each frame's app code.
#[derive(Default)]
pub struct Guard;

impl Guard {
    pub fn new() -> Guard {
        imp::restore();
        Guard
    }
}

impl Drop for Guard {
    fn drop(&mut self) {
        imp::restore();
    }
}
