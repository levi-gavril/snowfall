//! CoreAudio (AudioQueue) output for the procedural synth.

use snowfall_core::audio::SharedSynth;
use std::ffi::c_void;

pub const SAMPLE_RATE: u32 = 48_000;
const FRAMES: u32 = 1024;
const BUFFERS: usize = 3;

#[repr(C)]
struct AudioStreamBasicDescription {
    sample_rate: f64,
    format_id: u32,
    format_flags: u32,
    bytes_per_packet: u32,
    frames_per_packet: u32,
    bytes_per_frame: u32,
    channels_per_frame: u32,
    bits_per_channel: u32,
    reserved: u32,
}

#[repr(C)]
struct AudioQueueBuffer {
    capacity: u32,
    data: *mut c_void,
    byte_size: u32,
    user_data: *mut c_void,
    packet_description_capacity: u32,
    packet_descriptions: *mut c_void,
    packet_description_count: u32,
}

type AudioQueueRef = *mut c_void;
type Callback = extern "C" fn(*mut c_void, AudioQueueRef, *mut AudioQueueBuffer);

#[link(name = "AudioToolbox", kind = "framework")]
extern "C" {
    fn AudioQueueNewOutput(fmt: *const AudioStreamBasicDescription, cb: Callback, user: *mut c_void, run_loop: *const c_void, mode: *const c_void, flags: u32, out: *mut AudioQueueRef) -> i32;
    fn AudioQueueAllocateBuffer(q: AudioQueueRef, size: u32, out: *mut *mut AudioQueueBuffer) -> i32;
    fn AudioQueueEnqueueBuffer(q: AudioQueueRef, b: *mut AudioQueueBuffer, n: u32, d: *const c_void) -> i32;
    fn AudioQueueStart(q: AudioQueueRef, t: *const c_void) -> i32;
    fn AudioQueueStop(q: AudioQueueRef, immediate: u8) -> i32;
    fn AudioQueueDispose(q: AudioQueueRef, immediate: u8) -> i32;
}

extern "C" fn fill(user: *mut c_void, q: AudioQueueRef, buf: *mut AudioQueueBuffer) {
    unsafe {
        let synth = &*(user as *const SharedSynth);
        let b = &mut *buf;
        let samples = (b.capacity / 4) as usize;
        let out = std::slice::from_raw_parts_mut(b.data as *mut f32, samples);
        match synth.lock() {
            Ok(mut s) => s.render(out, 2),
            Err(_) => out.iter_mut().for_each(|v| *v = 0.0),
        }
        b.byte_size = b.capacity;
        AudioQueueEnqueueBuffer(q, buf, 0, std::ptr::null());
    }
}

pub struct AudioOut {
    queue: AudioQueueRef,
    _synth: Box<SharedSynth>,
}

impl AudioOut {
    pub fn start(synth: SharedSynth) -> Option<Self> {
        let boxed = Box::new(synth);
        let fmt = AudioStreamBasicDescription {
            sample_rate: SAMPLE_RATE as f64,
            format_id: u32::from_be_bytes(*b"lpcm"),
            format_flags: 1 | 8, // float, packed
            bytes_per_packet: 8,
            frames_per_packet: 1,
            bytes_per_frame: 8,
            channels_per_frame: 2,
            bits_per_channel: 32,
            reserved: 0,
        };
        unsafe {
            let mut q: AudioQueueRef = std::ptr::null_mut();
            let user = &*boxed as *const SharedSynth as *mut c_void;
            if AudioQueueNewOutput(&fmt, fill, user, std::ptr::null(), std::ptr::null(), 0, &mut q) != 0 {
                return None;
            }
            for _ in 0..BUFFERS {
                let mut b: *mut AudioQueueBuffer = std::ptr::null_mut();
                if AudioQueueAllocateBuffer(q, FRAMES * 8, &mut b) == 0 {
                    fill(user, q, b);
                }
            }
            AudioQueueStart(q, std::ptr::null());
            Some(AudioOut { queue: q, _synth: boxed })
        }
    }
}

impl Drop for AudioOut {
    fn drop(&mut self) {
        unsafe {
            AudioQueueStop(self.queue, 1);
            AudioQueueDispose(self.queue, 1);
        }
    }
}
