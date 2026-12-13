//! The same gain, as CLAP plugins, for the CLAP hosting tests. Written for
//! TaperBench's tests (MIT OR Apache-2.0, like the rest of this crate).
//!
//! The library exports `clap_entry` beside the VST3 factory, so one build
//! serves as both `Gain.vst3` and `Gain.clap`. Its factory lists three
//! plugins:
//!
//! - "Gain (CLAP)": a gain from 0 to 2 (so 0..1 in TaperBench is 0..2 here,
//!   and the default of 1 is 0.5), no latency.
//! - "Delayed Gain (CLAP)": the same, 100 frames late, reporting that
//!   latency, to test that the host makes up for it.
//! - "Test Synth (CLAP)": an instrument, which an effects host must skip.

use std::ffi::{c_char, c_void, CStr};
use std::sync::atomic::{AtomicU64, Ordering};

use clap_sys::entry::clap_plugin_entry;
use clap_sys::events::{clap_event_header, clap_event_param_value, clap_input_events, clap_output_events};
use clap_sys::events::{CLAP_CORE_EVENT_SPACE_ID, CLAP_EVENT_PARAM_VALUE};
use clap_sys::ext::audio_ports::{
    clap_audio_port_info, clap_plugin_audio_ports, CLAP_AUDIO_PORT_IS_MAIN, CLAP_EXT_AUDIO_PORTS, CLAP_PORT_STEREO,
};
use clap_sys::ext::latency::{clap_plugin_latency, CLAP_EXT_LATENCY};
use clap_sys::ext::params::{clap_param_info, clap_plugin_params, CLAP_EXT_PARAMS, CLAP_PARAM_IS_AUTOMATABLE};
use clap_sys::ext::state::{clap_plugin_state, CLAP_EXT_STATE};
use clap_sys::factory::plugin_factory::{clap_plugin_factory, CLAP_PLUGIN_FACTORY_ID};
use clap_sys::host::clap_host;
use clap_sys::id::{clap_id, CLAP_INVALID_ID};
use clap_sys::plugin::{clap_plugin, clap_plugin_descriptor};
use clap_sys::process::{clap_process, clap_process_status, CLAP_PROCESS_CONTINUE, CLAP_PROCESS_ERROR};
use clap_sys::stream::{clap_istream, clap_ostream};
use clap_sys::version::CLAP_VERSION;

struct Desc(clap_plugin_descriptor);
unsafe impl Sync for Desc {}

struct Features([*const c_char; 3]);
unsafe impl Sync for Features {}

static FX: Features = Features([c"audio-effect".as_ptr(), c"stereo".as_ptr(), std::ptr::null()]);
static SYNTH: Features = Features([c"instrument".as_ptr(), std::ptr::null(), std::ptr::null()]);

const fn desc(id: &'static CStr, name: &'static CStr, features: &'static Features) -> Desc {
    Desc(clap_plugin_descriptor {
        clap_version: CLAP_VERSION,
        id: id.as_ptr(),
        name: name.as_ptr(),
        vendor: c"TaperBench tests".as_ptr(),
        url: c"".as_ptr(),
        manual_url: c"".as_ptr(),
        support_url: c"".as_ptr(),
        version: c"1.0".as_ptr(),
        description: c"".as_ptr(),
        features: &features.0 as *const _ as *const *const c_char,
    })
}

static GAIN: Desc = desc(c"io.github.taperbench.test.gain", c"Gain (CLAP)", &FX);
static DELAYED: Desc = desc(c"io.github.taperbench.test.delayed-gain", c"Delayed Gain (CLAP)", &FX);
static SYNTH_DESC: Desc = desc(c"io.github.taperbench.test.synth", c"Test Synth (CLAP)", &SYNTH);

const LATENCY: usize = 100;

struct Gain {
    plugin: clap_plugin,
    gain: AtomicU64,
    latency: usize,
    /// Per channel: the last `latency` input frames.
    delay: Vec<std::collections::VecDeque<f32>>,
}

unsafe fn me<'a>(p: *const clap_plugin) -> &'a mut Gain {
    &mut *((*p).plugin_data as *mut Gain)
}

impl Gain {
    fn gain(&self) -> f64 {
        f64::from_bits(self.gain.load(Ordering::Relaxed))
    }

    fn set_gain(&self, v: f64) {
        self.gain.store(v.clamp(0.0, 2.0).to_bits(), Ordering::Relaxed);
    }

    unsafe fn take_events(&self, ev: *const clap_input_events) {
        let Some(ev) = ev.as_ref() else { return };
        let n = ev.size.map_or(0, |s| s(ev));
        for i in 0..n {
            let Some(h) = ev.get.and_then(|g| g(ev, i).as_ref()) else { continue };
            if h.space_id == CLAP_CORE_EVENT_SPACE_ID && h.type_ == CLAP_EVENT_PARAM_VALUE {
                let e = &*(h as *const clap_event_header as *const clap_event_param_value);
                if e.param_id == 0 {
                    self.set_gain(e.value);
                }
            }
        }
    }
}

unsafe extern "C" fn init(_p: *const clap_plugin) -> bool {
    true
}

unsafe extern "C" fn destroy(p: *const clap_plugin) {
    drop(Box::from_raw((*p).plugin_data as *mut Gain));
}

unsafe extern "C" fn activate(p: *const clap_plugin, _rate: f64, _min: u32, _max: u32) -> bool {
    let g = me(p);
    g.delay = (0..2).map(|_| std::iter::repeat(0.0).take(g.latency).collect()).collect();
    true
}

unsafe extern "C" fn deactivate(_p: *const clap_plugin) {}

unsafe extern "C" fn start_processing(_p: *const clap_plugin) -> bool {
    true
}

unsafe extern "C" fn stop_processing(_p: *const clap_plugin) {}

unsafe extern "C" fn reset(_p: *const clap_plugin) {}

unsafe extern "C" fn process(p: *const clap_plugin, pr: *const clap_process) -> clap_process_status {
    let g = me(p);
    let Some(pr) = pr.as_ref() else { return CLAP_PROCESS_ERROR };
    g.take_events(pr.in_events);
    if pr.audio_inputs_count != 1 || pr.audio_outputs_count != 1 {
        return CLAP_PROCESS_ERROR;
    }
    let (inp, out) = (&*pr.audio_inputs, &*pr.audio_outputs);
    let gain = g.gain() as f32;
    let n = pr.frames_count as usize;
    for c in 0..(out.channel_count.min(inp.channel_count) as usize).min(2) {
        let src = std::slice::from_raw_parts(*inp.data32.add(c), n);
        let dst = std::slice::from_raw_parts_mut(*out.data32.add(c), n);
        for (o, &x) in dst.iter_mut().zip(src) {
            let x = if g.latency > 0 {
                g.delay[c].push_back(x);
                g.delay[c].pop_front().unwrap_or(0.0)
            } else {
                x
            };
            *o = x * gain;
        }
    }
    CLAP_PROCESS_CONTINUE
}

unsafe extern "C" fn on_main_thread(_p: *const clap_plugin) {}

// ---- params

unsafe extern "C" fn params_count(_p: *const clap_plugin) -> u32 {
    1
}

unsafe extern "C" fn params_get_info(_p: *const clap_plugin, i: u32, info: *mut clap_param_info) -> bool {
    if i != 0 {
        return false;
    }
    let info = &mut *info;
    info.id = 0;
    info.flags = CLAP_PARAM_IS_AUTOMATABLE;
    info.cookie = std::ptr::null_mut();
    for (d, s) in info.name.iter_mut().zip(b"Gain\0") {
        *d = *s as c_char;
    }
    info.module[0] = 0;
    info.min_value = 0.0;
    info.max_value = 2.0;
    info.default_value = 1.0;
    true
}

unsafe extern "C" fn params_get_value(p: *const clap_plugin, id: clap_id, v: *mut f64) -> bool {
    if id != 0 {
        return false;
    }
    *v = me(p).gain();
    true
}

unsafe extern "C" fn params_value_to_text(
    _p: *const clap_plugin,
    id: clap_id,
    v: f64,
    buf: *mut c_char,
    cap: u32,
) -> bool {
    if id != 0 || cap == 0 {
        return false;
    }
    let s = format!("{v:.2}x\0");
    let n = s.len().min(cap as usize);
    std::ptr::copy_nonoverlapping(s.as_ptr() as *const c_char, buf, n);
    *buf.add(n - 1) = 0;
    true
}

unsafe extern "C" fn params_flush(p: *const clap_plugin, ins: *const clap_input_events, _out: *const clap_output_events) {
    me(p).take_events(ins);
}

static PARAMS: clap_plugin_params = clap_plugin_params {
    count: Some(params_count),
    get_info: Some(params_get_info),
    get_value: Some(params_get_value),
    value_to_text: Some(params_value_to_text),
    text_to_value: None,
    flush: Some(params_flush),
};

// ---- state: the gain as 8 bytes

unsafe extern "C" fn state_save(p: *const clap_plugin, s: *const clap_ostream) -> bool {
    let b = me(p).gain().to_le_bytes();
    let s = &*s;
    s.write.is_some_and(|w| w(s, b.as_ptr() as *const c_void, 8) == 8)
}

unsafe extern "C" fn state_load(p: *const clap_plugin, s: *const clap_istream) -> bool {
    let mut b = [0u8; 8];
    let s = &*s;
    let mut got = 0;
    while got < 8 {
        let n = s.read.map_or(-1, |r| r(s, b[got..].as_mut_ptr() as *mut c_void, (8 - got) as u64));
        if n <= 0 {
            return false;
        }
        got += n as usize;
    }
    me(p).set_gain(f64::from_le_bytes(b));
    true
}

static STATE: clap_plugin_state = clap_plugin_state { save: Some(state_save), load: Some(state_load) };

// ---- latency and ports

unsafe extern "C" fn latency_get(p: *const clap_plugin) -> u32 {
    me(p).latency as u32
}

static LATENCY_EXT: clap_plugin_latency = clap_plugin_latency { get: Some(latency_get) };

unsafe extern "C" fn ports_count(_p: *const clap_plugin, _is_input: bool) -> u32 {
    1
}

unsafe extern "C" fn ports_get(_p: *const clap_plugin, i: u32, is_input: bool, info: *mut clap_audio_port_info) -> bool {
    if i != 0 {
        return false;
    }
    let info = &mut *info;
    info.id = if is_input { 0 } else { 1 };
    info.name[0] = 0;
    info.flags = CLAP_AUDIO_PORT_IS_MAIN;
    info.channel_count = 2;
    info.port_type = CLAP_PORT_STEREO.as_ptr();
    info.in_place_pair = CLAP_INVALID_ID;
    true
}

static PORTS: clap_plugin_audio_ports = clap_plugin_audio_ports { count: Some(ports_count), get: Some(ports_get) };

unsafe extern "C" fn get_extension(_p: *const clap_plugin, id: *const c_char) -> *const c_void {
    let id = CStr::from_ptr(id);
    if id == CLAP_EXT_PARAMS {
        &PARAMS as *const _ as *const c_void
    } else if id == CLAP_EXT_STATE {
        &STATE as *const _ as *const c_void
    } else if id == CLAP_EXT_LATENCY {
        &LATENCY_EXT as *const _ as *const c_void
    } else if id == CLAP_EXT_AUDIO_PORTS {
        &PORTS as *const _ as *const c_void
    } else {
        std::ptr::null()
    }
}

// ---- factory and entry

unsafe extern "C" fn factory_count(_f: *const clap_plugin_factory) -> u32 {
    3
}

unsafe extern "C" fn factory_desc(_f: *const clap_plugin_factory, i: u32) -> *const clap_plugin_descriptor {
    match i {
        0 => &GAIN.0,
        1 => &DELAYED.0,
        2 => &SYNTH_DESC.0,
        _ => std::ptr::null(),
    }
}

unsafe extern "C" fn factory_create(
    _f: *const clap_plugin_factory,
    _host: *const clap_host,
    id: *const c_char,
) -> *const clap_plugin {
    let id = CStr::from_ptr(id);
    let (d, latency): (&'static clap_plugin_descriptor, usize) = if id == CStr::from_ptr(GAIN.0.id) {
        (&GAIN.0, 0)
    } else if id == CStr::from_ptr(DELAYED.0.id) {
        (&DELAYED.0, LATENCY)
    } else {
        return std::ptr::null();
    };
    let g = Box::into_raw(Box::new(Gain {
        plugin: clap_plugin {
            desc: d,
            plugin_data: std::ptr::null_mut(),
            init: Some(init),
            destroy: Some(destroy),
            activate: Some(activate),
            deactivate: Some(deactivate),
            start_processing: Some(start_processing),
            stop_processing: Some(stop_processing),
            reset: Some(reset),
            process: Some(process),
            get_extension: Some(get_extension),
            on_main_thread: Some(on_main_thread),
        },
        gain: AtomicU64::new(1f64.to_bits()),
        latency,
        delay: Vec::new(),
    }));
    (*g).plugin.plugin_data = g as *mut c_void;
    &(*g).plugin
}

static FACTORY: clap_plugin_factory = clap_plugin_factory {
    get_plugin_count: Some(factory_count),
    get_plugin_descriptor: Some(factory_desc),
    create_plugin: Some(factory_create),
};

unsafe extern "C" fn entry_init(_path: *const c_char) -> bool {
    true
}

unsafe extern "C" fn entry_deinit() {}

unsafe extern "C" fn entry_get_factory(id: *const c_char) -> *const c_void {
    if CStr::from_ptr(id) == CLAP_PLUGIN_FACTORY_ID {
        &FACTORY as *const _ as *const c_void
    } else {
        std::ptr::null()
    }
}

#[no_mangle]
#[used]
pub static clap_entry: clap_plugin_entry = clap_plugin_entry {
    clap_version: CLAP_VERSION,
    init: Some(entry_init),
    deinit: Some(entry_deinit),
    get_factory: Some(entry_get_factory),
};
