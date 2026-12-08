//! libburn, built from its unaltered 1.5.6 source (`vendor/`), and the
//! C shim TaperTools burns audio CDs through on Linux (`src/shim.c`). The
//! functions are the shim's; see it for what each argument means. On
//! other systems this crate is empty.

#![allow(clippy::too_many_arguments)]

#[cfg(target_os = "linux")]
mod ffi {
    use std::os::raw::{c_char, c_int, c_longlong, c_void};

    /// Progress (sectors done, sectors in all); nonzero cancels.
    pub type Progress = extern "C" fn(ctx: *mut c_void, done: c_int, total: c_int) -> c_int;

    extern "C" {
        pub fn tt_init() -> c_int;
        pub fn tt_scan(buf: *mut c_char, len: c_int) -> c_int;
        pub fn tt_grab(
            adr: *const c_char,
            name: *mut c_char,
            namelen: c_int,
            err: *mut c_char,
            errlen: c_int,
        ) -> *mut c_void;
        pub fn tt_release(h: *mut c_void, eject: c_int);
        pub fn tt_media(h: *mut c_void, kind: *mut c_int, blank: *mut c_int, capacity: *mut c_int) -> c_int;
        pub fn tt_blank(
            h: *mut c_void,
            fast: c_int,
            progress: Progress,
            ctx: *mut c_void,
            err: *mut c_char,
            errlen: c_int,
        ) -> c_int;
        pub fn tt_write(
            h: *mut c_void,
            ntracks: c_int,
            fds: *const c_int,
            sizes: *const c_longlong,
            pregaps: *const c_int,
            nidx: *const c_int,
            indices: *const c_int,
            flags: *const c_int,
            titles: *const *const c_char,
            performers: *const *const c_char,
            album: *const c_char,
            band: *const c_char,
            cd_text: c_int,
            speed: c_int,
            simulate: c_int,
            progress: Progress,
            ctx: *mut c_void,
            err: *mut c_char,
            errlen: c_int,
        ) -> c_int;
    }
}

#[cfg(target_os = "linux")]
pub use ffi::*;
