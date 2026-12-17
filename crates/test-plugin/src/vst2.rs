//! The test plugin as a VST2 plugin: "Gain (VST2)", with one parameter
//! (0 to 1 is a gain of 0 to 2, so 0.5 leaves the sound as it is) and a
//! delay of [`LATENCY`] samples that, as many real VST2 plugins do, it only
//! reports once it has processed some audio. Written for TaperBench's tests
//! from TaperBench's own description of the VST2 interface
//! (`taper-core/src/plugins/vst2_abi.rs`, compiled in here as well).

use std::collections::VecDeque;
use std::ffi::c_void;

#[path = "../../taper-core/src/plugins/vst2_abi.rs"]
mod abi;

use abi::{op, Effect};

const LATENCY: usize = 100;

/// The instance: the interface's part first, so a pointer to it is a
/// pointer to the whole.
#[repr(C)]
struct Gain {
    effect: Effect,
    gain: f32,
    delay: Vec<VecDeque<f32>>,
    program: i32,
}

unsafe fn me<'a>(e: *mut Effect) -> &'a mut Gain {
    &mut *(e as *mut Gain)
}

unsafe fn put(ptr: *mut c_void, s: &str) {
    if ptr.is_null() {
        return;
    }
    std::ptr::copy_nonoverlapping(s.as_ptr(), ptr as *mut u8, s.len());
    *(ptr as *mut u8).add(s.len()) = 0;
}

unsafe extern "C" fn dispatch(e: *mut Effect, opcode: i32, index: i32, value: isize, ptr: *mut c_void, _opt: f32) -> isize {
    let g = me(e);
    match opcode {
        op::CLOSE => {
            drop(Box::from_raw(e as *mut Gain));
            1
        }
        op::SET_PROGRAM => {
            // Like plugins that index their program list without checking:
            // a host must only ask for programs the plugin has.
            if value != 0 {
                std::process::abort();
            }
            g.program = value as i32;
            0
        }
        op::GET_PROGRAM => g.program as isize,
        op::PARAM_NAME if index == 0 => {
            put(ptr, "Gain");
            1
        }
        op::PARAM_UNIT if index == 0 => {
            put(ptr, "x");
            1
        }
        op::PARAM_VALUE_TEXT if index == 0 => {
            put(ptr, &format!("{:.2}", g.gain * 2.0));
            1
        }
        op::POWER => {
            if value != 0 {
                g.delay = (0..2).map(|_| VecDeque::from(vec![0.0; LATENCY])).collect();
                g.effect.delay = 0;
            }
            1
        }
        op::CATEGORY => abi::category::EFFECT,
        op::NAME => {
            put(ptr, "Gain (VST2)");
            1
        }
        op::VENDOR => {
            put(ptr, "TaperBench tests");
            1
        }
        op::PRODUCT => {
            put(ptr, "TaperBench test plugin");
            1
        }
        _ => 0,
    }
}

// Like plugins that index their parameter array without checking: a host
// must only use indexes below `param_count`.
unsafe extern "C" fn set_param(e: *mut Effect, index: i32, value: f32) {
    if index != 0 {
        std::process::abort();
    }
    me(e).gain = value.clamp(0.0, 1.0);
}

unsafe extern "C" fn get_param(e: *mut Effect, index: i32) -> f32 {
    if index != 0 {
        std::process::abort();
    }
    if index == 0 {
        me(e).gain
    } else {
        0.0
    }
}

unsafe extern "C" fn process(e: *mut Effect, inputs: *mut *mut f32, outputs: *mut *mut f32, frames: i32) {
    let g = me(e);
    let n = frames.max(0) as usize;
    let gain = g.gain * 2.0;
    for c in 0..2 {
        let src = std::slice::from_raw_parts(*inputs.add(c), n);
        let dst = std::slice::from_raw_parts_mut(*outputs.add(c), n);
        for (o, &x) in dst.iter_mut().zip(src) {
            g.delay[c].push_back(x);
            *o = g.delay[c].pop_front().unwrap_or(0.0) * gain;
        }
    }
    // Like many real plugins: the latency is known once audio has run.
    g.effect.delay = LATENCY as i32;
}

/// The library's entry point: a new instance each call.
#[no_mangle]
pub unsafe extern "C" fn VSTPluginMain(host: abi::HostCallback) -> *mut Effect {
    // A host that doesn't answer the version request isn't a VST2 host.
    if host(std::ptr::null_mut(), abi::host_op::VERSION, 0, 0, std::ptr::null_mut(), 0.0) < 2400 {
        return std::ptr::null_mut();
    }
    let g = Box::new(Gain {
        effect: Effect {
            id_tag: abi::ID_TAG,
            dispatch: Some(dispatch),
            process_adding: None,
            set_param: Some(set_param),
            get_param: Some(get_param),
            program_count: 1,
            param_count: 1,
            input_count: 2,
            output_count: 2,
            features: abi::feature::REPLACING,
            reserved_a: 0,
            reserved_b: 0,
            delay: 0,
            unused_quality_a: 0,
            unused_quality_b: 0,
            unused_ratio: 1.0,
            plugin_object: std::ptr::null_mut(),
            user_data: std::ptr::null_mut(),
            registered_id: i32::from_be_bytes(*b"TTgn"),
            plugin_version: 1,
            process: Some(process),
            process_f64: None,
            padding: [0; 56],
        },
        gain: 0.5,
        delay: Vec::new(),
        program: 0,
    });
    Box::into_raw(g) as *mut Effect
}
