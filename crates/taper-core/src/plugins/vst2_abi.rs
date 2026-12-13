// SPDX-License-Identifier: GPL-3.0-or-later OR MIT OR Apache-2.0
//
// This one file is offered under any of those three licenses, so that the
// test plugin (`crates/test-plugin`, MIT OR Apache-2.0) can compile it too.
// The rest of TaperBench is GPL-3.0-or-later.

//! A description of the VST 2.4 binary interface: the numbers, memory
//! layouts and function signatures a host and a VST2 plugin must agree on
//! to work together, and nothing else.
//!
//! # Where this comes from
//!
//! Written for TaperBench by Claude (an AI model) in December 2026, as a
//! list of interface facts. No Steinberg SDK file (Steinberg no longer
//! licenses the VST2 SDK) and no source file from any other project was
//! copied, translated or adapted into it or into `vst2.rs`. Because the
//! author is an AI model trained on public code, a true clean room (an
//! author who has never seen other implementations) can't be shown;
//! instead, the code was reviewed line by line against two other
//! implementations to make sure none of their code made it in. See
//! `docs/src/vst2-provenance.md` for that review.
//!
//! A VST2 plugin only works with a host that uses exactly the same numbers
//! and memory layout the plugin was built with, so the *values* here
//! necessarily match every other VST2 implementation; that is what
//! interoperability means. The names are TaperBench's own choices, mostly
//! plain words (`ID_TAG`, `Transport`, `Edges`, `op::OPEN`), some of which
//! inevitably coincide with words other implementations use.
//!
//! The values were checked two ways: by comparing each one with the
//! `vst2-sys` 0.2.0 (MIT OR Apache-2.0) and `vst` 0.4.0 (MIT) Rust crates,
//! and by running real VST2 plugins built with four different frameworks
//! (DPF, JUCE, LSP's own and Dragonfly's) through TaperBench on Linux.
//!
//! The same file is compiled into the test plugin (`crates/test-plugin`),
//! so both sides of TaperBench's VST2 tests share one definition.

#![allow(dead_code)]

use std::ffi::c_void;

/// The first field of every plugin's [`Effect`]: the four characters `VstP`
/// read as a big-endian 32-bit number.
pub const ID_TAG: i32 = i32::from_be_bytes(*b"VstP");

/// The interface version TaperBench reports (2.4).
pub const HOST_VERSION: isize = 2400;

/// What a plugin calls to talk to the host: the plugin, the request (one of
/// [`host_op`]), and request-specific arguments.
pub type HostCallback = unsafe extern "C" fn(
    effect: *mut Effect,
    opcode: i32,
    index: i32,
    value: isize,
    ptr: *mut c_void,
    opt: f32,
) -> isize;

/// The plugin's general-purpose entry: the same arguments as
/// [`HostCallback`], with a request from [`op`].
pub type Dispatch = unsafe extern "C" fn(
    effect: *mut Effect,
    opcode: i32,
    index: i32,
    value: isize,
    ptr: *mut c_void,
    opt: f32,
) -> isize;

/// Processes `frames` samples from the input channel buffers into the
/// output channel buffers.
pub type Process32 =
    unsafe extern "C" fn(effect: *mut Effect, inputs: *mut *mut f32, outputs: *mut *mut f32, frames: i32);

/// The same with 64-bit samples.
pub type Process64 =
    unsafe extern "C" fn(effect: *mut Effect, inputs: *mut *mut f64, outputs: *mut *mut f64, frames: i32);

/// Sets parameter `index` to a value from 0 to 1.
pub type SetParam = unsafe extern "C" fn(effect: *mut Effect, index: i32, value: f32);

/// Reads parameter `index` (0 to 1).
pub type GetParam = unsafe extern "C" fn(effect: *mut Effect, index: i32) -> f32;

/// The function a plugin library exports (as `VSTPluginMain`, or under the
/// older name `main_macho` on macOS): given the host's callback, it makes a
/// new plugin instance and returns it (null on failure).
pub type EntryPoint = unsafe extern "C" fn(host: HostCallback) -> *mut Effect;

/// The names the entry point is exported under, newest first.
pub const ENTRY_NAMES: [&[u8]; 2] = [b"VSTPluginMain\0", b"main_macho\0"];

/// A plugin instance, as the plugin lays it out in memory. Field order and
/// sizes are fixed by the interface; the names are TaperBench's own.
#[repr(C)]
pub struct Effect {
    /// Always [`ID_TAG`].
    pub id_tag: i32,
    pub dispatch: Option<Dispatch>,
    /// The original, adding (rather than replacing) process call. Unused:
    /// TaperBench needs [`feature::REPLACING`].
    pub process_adding: Option<Process32>,
    pub set_param: Option<SetParam>,
    pub get_param: Option<GetParam>,
    pub program_count: i32,
    pub param_count: i32,
    pub input_count: i32,
    pub output_count: i32,
    /// Bits from [`feature`].
    pub features: i32,
    pub reserved_a: isize,
    pub reserved_b: isize,
    /// Latency, in samples.
    pub delay: i32,
    pub unused_quality_a: i32,
    pub unused_quality_b: i32,
    pub unused_ratio: f32,
    /// The plugin's own pointer to itself.
    pub plugin_object: *mut c_void,
    /// Left for whoever made the instance.
    pub user_data: *mut c_void,
    /// The plugin's registered four-character ID.
    pub registered_id: i32,
    pub plugin_version: i32,
    pub process: Option<Process32>,
    pub process_f64: Option<Process64>,
    pub padding: [u8; 56],
}

/// Bits of [`Effect::features`].
pub mod feature {
    /// It has a window of its own.
    pub const EDITOR: i32 = 1;
    /// It has [`super::Effect::process`] (it overwrites its outputs).
    pub const REPLACING: i32 = 1 << 4;
    /// Its settings are saved and loaded as one opaque block ("chunk")
    /// rather than as parameter values.
    pub const SETTINGS_BLOB: i32 = 1 << 5;
    /// It's an instrument.
    pub const INSTRUMENT: i32 = 1 << 8;
}

/// Requests a host sends a plugin through [`Effect::dispatch`].
pub mod op {
    /// Set up after creation.
    pub const OPEN: i32 = 0;
    /// Shut down and free the instance; it must not be used again.
    pub const CLOSE: i32 = 1;
    /// Switches to the program numbered by the value argument.
    pub const SET_PROGRAM: i32 = 2;
    /// Returns the current program.
    pub const GET_PROGRAM: i32 = 3;
    /// Writes the unit of the parameter numbered by the index argument
    /// ("dB", say) into the text buffer the pointer argument points at.
    pub const PARAM_UNIT: i32 = 6;
    /// The same for that parameter's current value, as the plugin shows it.
    pub const PARAM_VALUE_TEXT: i32 = 7;
    /// The same for that parameter's name.
    pub const PARAM_NAME: i32 = 8;
    /// Tells the plugin the sample rate, in the float argument.
    pub const SAMPLE_RATE: i32 = 10;
    /// Tells it, in the value argument, the most samples any one process
    /// call will have.
    pub const BLOCK_SIZE: i32 = 11;
    /// Switches audio processing on (a value of 1) or off (0).
    pub const POWER: i32 = 12;
    /// The plugin stores, where the pointer argument points, a pointer to
    /// its window's [`Edges`](super::Edges).
    pub const EDITOR_RECT: i32 = 13;
    /// Opens the plugin's window inside the native parent the pointer
    /// argument gives (an `NSView` on macOS, an `HWND` on Windows, an X11
    /// window ID on Linux).
    pub const EDITOR_OPEN: i32 = 14;
    /// Closes that window.
    pub const EDITOR_CLOSE: i32 = 15;
    /// Called regularly while the window is open.
    pub const EDITOR_IDLE: i32 = 19;
    /// The plugin stores, where the pointer argument points, a pointer to
    /// its saved settings (all of them for an index of 0, the current
    /// program's for 1) and returns their size in bytes.
    pub const GET_SETTINGS: i32 = 23;
    /// Loads settings saved by [`GET_SETTINGS`]: the pointer argument is the
    /// data and the value argument its size.
    pub const SET_SETTINGS: i32 = 24;
    /// Returns a [`category`].
    pub const CATEGORY: i32 = 35;
    /// Writes the plugin's name into the text buffer the pointer argument
    /// points at.
    pub const NAME: i32 = 45;
    /// The same for its maker.
    pub const VENDOR: i32 = 47;
    /// The same for its product name.
    pub const PRODUCT: i32 = 48;
    /// Processing is about to start (after [`POWER`] on).
    pub const START: i32 = 71;
    /// Processing has stopped (before [`POWER`] off).
    pub const STOP: i32 = 72;
}

/// Requests a plugin sends the host through its [`HostCallback`].
pub mod host_op {
    /// The plugin's window changed the parameter numbered by the index
    /// argument to the float argument (0 to 1).
    pub const PARAM_CHANGED: i32 = 0;
    /// Returns the interface version the host supports.
    pub const VERSION: i32 = 1;
    /// The plugin is busy and lets the host do its own idle work.
    pub const IDLE: i32 = 3;
    /// Asks where the transport is (the value argument says which fields
    /// the plugin needs); the host returns a pointer to a
    /// [`Transport`](super::Transport), or 0.
    pub const TIME: i32 = 7;
    /// The plugin's inputs, outputs or latency changed.
    pub const IO_CHANGED: i32 = 13;
    /// The plugin's window wants to be index-argument pixels wide and
    /// value-argument pixels high.
    pub const RESIZE_WINDOW: i32 = 15;
    /// Asks the sample rate.
    pub const SAMPLE_RATE: i32 = 16;
    /// Asks the block size.
    pub const BLOCK_SIZE: i32 = 17;
    /// Returns a [`level`].
    pub const PROCESS_LEVEL: i32 = 23;
    /// The host writes its maker's name into the 64-byte text buffer the
    /// pointer argument points at.
    pub const VENDOR: i32 = 32;
    /// The same for the host's own name.
    pub const PRODUCT: i32 = 33;
    /// Returns the host's version number.
    pub const HOST_VERSION: i32 = 34;
    /// Asks whether the host can do something, named by the text the
    /// pointer argument points at; the host answers 1 for yes, -1 for no
    /// and 0 for don't know.
    pub const ASK_FEATURE: i32 = 37;
    /// Returns the host's language (1: English).
    pub const LANGUAGE: i32 = 38;
    /// Something about the plugin changed (its program name, say).
    pub const UPDATE_DISPLAY: i32 = 42;
    /// The window started changing parameter `index`.
    pub const EDIT_START: i32 = 43;
    /// It finished.
    pub const EDIT_END: i32 = 44;
}

/// What [`op::CATEGORY`] returns.
pub mod category {
    pub const UNKNOWN: isize = 0;
    pub const EFFECT: isize = 1;
    pub const INSTRUMENT: isize = 2;
    pub const ANALYSIS: isize = 3;
    pub const MASTERING: isize = 4;
    pub const SPATIAL: isize = 5;
    pub const ROOM: isize = 6;
    pub const SURROUND: isize = 7;
    pub const RESTORATION: isize = 8;
    pub const OFFLINE: isize = 9;
    /// A library holding many plugins (TaperBench doesn't load these).
    pub const SHELL: isize = 10;
    pub const GENERATOR: isize = 11;
}

/// What [`host_op::PROCESS_LEVEL`] returns.
pub mod level {
    /// Live: each block must be ready in time.
    pub const REALTIME: isize = 2;
    /// Rendering, as fast as the computer allows.
    pub const OFFLINE: isize = 4;
}

/// A window's edges, in pixels.
#[repr(C)]
#[derive(Clone, Copy, Default, Debug)]
pub struct Edges {
    pub top: i16,
    pub left: i16,
    pub bottom: i16,
    pub right: i16,
}

/// The transport, as [`host_op::TIME`] returns it.
#[repr(C)]
#[derive(Clone, Copy, Default, Debug)]
pub struct Transport {
    /// Samples since the start.
    pub position: f64,
    pub rate: f64,
    pub clock_ns: f64,
    /// Position in quarter notes.
    pub quarter_pos: f64,
    pub tempo: f64,
    /// Where the current bar started, in quarter notes.
    pub bar_start: f64,
    pub loop_start: f64,
    pub loop_end: f64,
    pub time_sig_top: i32,
    pub time_sig_bottom: i32,
    pub frame_offset: i32,
    pub frame_rate: i32,
    pub to_next_tick: i32,
    /// Bits from [`transport`].
    pub bits: i32,
}

/// Bits of [`Transport::bits`].
pub mod transport {
    pub const PLAYING: i32 = 1 << 1;
    pub const HAS_BEATS: i32 = 1 << 9;
    pub const HAS_TEMPO: i32 = 1 << 10;
    pub const HAS_BAR_START: i32 = 1 << 11;
    pub const HAS_METER: i32 = 1 << 13;
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The layout the interface fixes, on 64-bit systems (TaperBench's
    /// only kind).
    #[test]
    fn layouts() {
        assert_eq!(ID_TAG, 0x5673_7450);
        assert_eq!(std::mem::size_of::<Edges>(), 8);
        assert_eq!(std::mem::size_of::<Transport>(), 8 * 8 + 6 * 4);
        if cfg!(target_pointer_width = "64") {
            assert_eq!(std::mem::offset_of!(Effect, dispatch), 8);
            assert_eq!(std::mem::offset_of!(Effect, program_count), 40);
            assert_eq!(std::mem::offset_of!(Effect, features), 56);
            assert_eq!(std::mem::offset_of!(Effect, delay), 80);
            assert_eq!(std::mem::offset_of!(Effect, plugin_object), 96);
            assert_eq!(std::mem::offset_of!(Effect, registered_id), 112);
            assert_eq!(std::mem::offset_of!(Effect, process), 120);
            assert_eq!(std::mem::size_of::<Effect>(), 192);
        }
    }
}
