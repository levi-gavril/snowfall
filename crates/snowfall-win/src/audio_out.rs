//! WASAPI shared-mode output for the procedural synth. The thread only
//! exists while audio is enabled.

use snowfall_core::audio::SharedSynth;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread::JoinHandle;
use windows::Win32::Foundation::{CloseHandle, WAIT_OBJECT_0};
use windows::Win32::Media::Audio::*;
use windows::Win32::System::Com::{CoCreateInstance, CoInitializeEx, CoUninitialize, CLSCTX_ALL, COINIT_MULTITHREADED};
use windows::Win32::System::Threading::{CreateEventW, WaitForSingleObject};

pub const SAMPLE_RATE: u32 = 48_000;

pub struct AudioOut {
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl AudioOut {
    pub fn start(synth: SharedSynth) -> Self {
        let stop = Arc::new(AtomicBool::new(false));
        let s2 = stop.clone();
        let thread = std::thread::Builder::new()
            .name("snowfall-audio".into())
            .spawn(move || {
                unsafe {
                    let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
                }
                while !s2.load(Ordering::Relaxed) {
                    if let Err(e) = run_stream(&synth, &s2) {
                        crate::logf!("audio stream error: {e:?}; retrying");
                        std::thread::sleep(std::time::Duration::from_millis(1500));
                    }
                }
                unsafe { CoUninitialize() };
            })
            .ok();
        AudioOut { stop, thread }
    }
}

impl Drop for AudioOut {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

fn run_stream(synth: &SharedSynth, stop: &AtomicBool) -> windows::core::Result<()> {
    unsafe {
        let enumerator: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
        let device = enumerator.GetDefaultAudioEndpoint(eRender, eConsole)?;
        let client: IAudioClient = device.Activate(CLSCTX_ALL, None)?;
        let channels = 2u16;
        let fmt = WAVEFORMATEX {
            wFormatTag: 3, // WAVE_FORMAT_IEEE_FLOAT
            nChannels: channels,
            nSamplesPerSec: SAMPLE_RATE,
            nAvgBytesPerSec: SAMPLE_RATE * 4 * channels as u32,
            nBlockAlign: 4 * channels,
            wBitsPerSample: 32,
            cbSize: 0,
        };
        let flags = AUDCLNT_STREAMFLAGS_EVENTCALLBACK | AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM | AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY;
        // 30 ms buffer: low latency without risking glitches.
        client.Initialize(AUDCLNT_SHAREMODE_SHARED, flags, 300_000, 0, &fmt, None)?;
        let event = CreateEventW(None, false, false, None)?;
        client.SetEventHandle(event)?;
        let render: IAudioRenderClient = client.GetService()?;
        let total = client.GetBufferSize()?;
        client.Start()?;
        let mut scratch: Vec<f32> = Vec::new();
        let result = loop {
            if stop.load(Ordering::Relaxed) {
                break Ok(());
            }
            if WaitForSingleObject(event, 200) != WAIT_OBJECT_0 {
                continue;
            }
            let padding = match client.GetCurrentPadding() {
                Ok(p) => p,
                Err(e) => break Err(e),
            };
            let avail = total.saturating_sub(padding);
            if avail == 0 {
                continue;
            }
            let n = (avail * channels as u32) as usize;
            scratch.resize(n, 0.0);
            if let Ok(mut s) = synth.lock() {
                s.render(&mut scratch, channels as usize);
            } else {
                scratch.iter_mut().for_each(|v| *v = 0.0);
            }
            match render.GetBuffer(avail) {
                Ok(ptr) => {
                    std::ptr::copy_nonoverlapping(scratch.as_ptr(), ptr as *mut f32, n);
                    if let Err(e) = render.ReleaseBuffer(avail, 0) {
                        break Err(e);
                    }
                }
                Err(e) => break Err(e),
            }
        };
        let _ = client.Stop();
        let _ = CloseHandle(event);
        result
    }
}
