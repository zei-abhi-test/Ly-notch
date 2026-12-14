use std::ffi::c_void;
use std::sync::mpsc::Sender;
use std::thread::{self, JoinHandle};

use windows::Win32::Foundation::{CloseHandle, HANDLE, HWND, LPARAM, WAIT_OBJECT_0, WPARAM};
use windows::Win32::Media::Audio::{
    eConsole, eRender, IAudioCaptureClient, IAudioClient, IMMDeviceEnumerator, MMDeviceEnumerator,
    AUDCLNT_SHAREMODE_SHARED, AUDCLNT_STREAMFLAGS_EVENTCALLBACK, AUDCLNT_STREAMFLAGS_LOOPBACK,
    WAVEFORMATEX, WAVEFORMATEXTENSIBLE,
};
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CoTaskMemFree, CoUninitialize, CLSCTX_ALL,
    COINIT_MULTITHREADED,
};
use windows::Win32::System::Threading::{CreateEventW, SetEvent, WaitForMultipleObjects, INFINITE};
use windows::Win32::UI::WindowsAndMessaging::PostMessageW;

use crate::core::events::PlatformEvent;
use crate::platform::window::WM_APP_WAKE;

const WAVE_FORMAT_PCM: u16 = 1;
const WAVE_FORMAT_IEEE_FLOAT: u16 = 3;
const WAVE_FORMAT_EXTENSIBLE_TAG: u16 = 0xFFFE;
const KSDATAFORMAT_SUBTYPE_IEEE_FLOAT: windows::core::GUID =
    windows::core::GUID::from_u128(0x00000003_0000_0010_8000_00aa00389b71);

pub struct AudioLoopbackMonitor {
    stop_event: HANDLE,
    thread: Option<JoinHandle<()>>,
}

impl AudioLoopbackMonitor {
    pub fn start(hwnd: HWND, event_tx: Sender<PlatformEvent>) -> windows::core::Result<Self> {
        let stop_event = unsafe { CreateEventW(None, true, false, None)? };
        let stop_raw = stop_event.0 as usize;
        let hwnd_raw = hwnd.0 as usize;

        let thread = thread::Builder::new()
            .name("ly-notch-wasapi-loopback".to_string())
            .spawn(move || {
                loopback_worker(
                    HANDLE(stop_raw as *mut c_void),
                    HWND(hwnd_raw as *mut c_void),
                    event_tx,
                );
            })
            .expect("spawn WASAPI loopback thread");

        Ok(Self {
            stop_event,
            thread: Some(thread),
        })
    }
}

impl Drop for AudioLoopbackMonitor {
    fn drop(&mut self) {
        unsafe {
            let _ = SetEvent(self.stop_event);
        }
        if let Some(handle) = self.thread.take() {
            let _ = handle.join();
        }
        unsafe {
            let _ = CloseHandle(self.stop_event);
        }
    }
}

fn loopback_worker(stop_event: HANDLE, hwnd: HWND, event_tx: Sender<PlatformEvent>) {
    let com_ok = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }.is_ok();

    let _ = run_capture_loop(stop_event, hwnd, &event_tx);

    if com_ok {
        unsafe { CoUninitialize() };
    }
}

fn run_capture_loop(
    stop_event: HANDLE,
    hwnd: HWND,
    event_tx: &Sender<PlatformEvent>,
) -> windows::core::Result<()> {
    let enumerator: IMMDeviceEnumerator =
        unsafe { CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)? };
    let device = unsafe { enumerator.GetDefaultAudioEndpoint(eRender, eConsole)? };
    let audio_client: IAudioClient = unsafe { device.Activate(CLSCTX_ALL, None)? };

    let format_ptr = unsafe { audio_client.GetMixFormat()? };
    if format_ptr.is_null() {
        return Ok(());
    }

    let format = unsafe { *format_ptr };
    let is_float = detect_float_format(format_ptr);
    let channels = format.nChannels.max(1) as usize;
    let sample_rate = format.nSamplesPerSec.max(1);
    let bits_per_sample = format.wBitsPerSample;

    let init_res = unsafe {
        audio_client.Initialize(
            AUDCLNT_SHAREMODE_SHARED,
            AUDCLNT_STREAMFLAGS_LOOPBACK | AUDCLNT_STREAMFLAGS_EVENTCALLBACK,
            200_000,
            0,
            format_ptr,
            None,
        )
    };
    unsafe { CoTaskMemFree(Some(format_ptr as *const c_void)) };
    init_res?;

    let audio_event = unsafe { CreateEventW(None, false, false, None)? };
    if let Err(err) = unsafe { audio_client.SetEventHandle(audio_event) } {
        unsafe {
            let _ = CloseHandle(audio_event);
        }
        return Err(err);
    }

    let capture: IAudioCaptureClient = match unsafe { audio_client.GetService() } {
        Ok(c) => c,
        Err(err) => {
            unsafe {
                let _ = CloseHandle(audio_event);
            }
            return Err(err);
        }
    };

    if let Err(err) = unsafe { audio_client.Start() } {
        unsafe {
            let _ = CloseHandle(audio_event);
        }
        return Err(err);
    }

    let handles = [stop_event, audio_event];
    loop {
        let wait = unsafe { WaitForMultipleObjects(&handles, false, INFINITE) };
        if wait == WAIT_OBJECT_0 {
            break;
        }
        if wait.0 != WAIT_OBJECT_0.0 + 1 {
            break;
        }

        drain_packets(
            &capture,
            channels,
            bits_per_sample,
            is_float,
            sample_rate,
            hwnd,
            event_tx,
        );
    }

    unsafe {
        let _ = audio_client.Stop();
        let _ = CloseHandle(audio_event);
    }
    Ok(())
}

fn drain_packets(
    capture: &IAudioCaptureClient,
    channels: usize,
    bits_per_sample: u16,
    is_float: bool,
    sample_rate: u32,
    hwnd: HWND,
    event_tx: &Sender<PlatformEvent>,
) {
    loop {
        let Ok(packet_frames) = (unsafe { capture.GetNextPacketSize() }) else {
            break;
        };
        if packet_frames == 0 {
            break;
        }

        let mut data_ptr: *mut u8 = std::ptr::null_mut();
        let mut num_frames: u32 = 0;
        let mut flags: u32 = 0;
        if unsafe { capture.GetBuffer(&mut data_ptr, &mut num_frames, &mut flags, None, None) }
            .is_err()
        {
            break;
        }

        const AUDCLNT_BUFFERFLAGS_SILENT: u32 = 0x2;
        if (flags & AUDCLNT_BUFFERFLAGS_SILENT) == 0 && !data_ptr.is_null() && num_frames > 0 {
            let mono = decode_mono_samples(
                data_ptr,
                num_frames as usize,
                channels,
                bits_per_sample,
                is_float,
            );
            if !mono.is_empty() {
                let _ = event_tx.send(PlatformEvent::AudioPcmFrame {
                    samples: mono,
                    sample_rate,
                });
                unsafe {
                    let _ = PostMessageW(hwnd, WM_APP_WAKE, WPARAM(0), LPARAM(0));
                }
            }
        }

        unsafe {
            let _ = capture.ReleaseBuffer(num_frames);
        }
    }
}

fn detect_float_format(format_ptr: *const WAVEFORMATEX) -> bool {
    let wf = unsafe { std::ptr::read_unaligned(format_ptr) };
    let tag = wf.wFormatTag;
    if tag == WAVE_FORMAT_IEEE_FLOAT {
        return true;
    }
    if tag == WAVE_FORMAT_EXTENSIBLE_TAG {
        let ext = unsafe { std::ptr::read_unaligned(format_ptr as *const WAVEFORMATEXTENSIBLE) };
        let subformat = ext.SubFormat;
        return subformat == KSDATAFORMAT_SUBTYPE_IEEE_FLOAT;
    }
    false
}

fn decode_mono_samples(
    ptr: *const u8,
    frames: usize,
    channels: usize,
    bits_per_sample: u16,
    is_float: bool,
) -> Vec<f32> {
    let mut out = Vec::with_capacity(frames);
    if is_float && bits_per_sample == 32 {
        let slice = unsafe { std::slice::from_raw_parts(ptr as *const f32, frames * channels) };
        for frame in slice.chunks_exact(channels) {
            let sum: f32 = frame.iter().copied().sum();
            out.push((sum / channels as f32).clamp(-1.0, 1.0));
        }
    } else if !is_float && bits_per_sample == 16 && (ptr as usize) % 2 == 0 {
        let slice = unsafe { std::slice::from_raw_parts(ptr as *const i16, frames * channels) };
        for frame in slice.chunks_exact(channels) {
            let sum: f32 = frame.iter().map(|&s| s as f32 / 32768.0).sum();
            out.push((sum / channels as f32).clamp(-1.0, 1.0));
        }
    } else if wf_pcm_tag_check(bits_per_sample, is_float) {
        for i in 0..frames {
            let mut sum = 0.0f32;
            for ch in 0..channels {
                let offset = (i * channels + ch) * 2;
                let sample = unsafe { std::ptr::read_unaligned(ptr.add(offset) as *const i16) };
                sum += sample as f32 / 32768.0;
            }
            out.push((sum / channels as f32).clamp(-1.0, 1.0));
        }
    }
    out
}

fn wf_pcm_tag_check(bits_per_sample: u16, is_float: bool) -> bool {
    !is_float && bits_per_sample == 16 && WAVE_FORMAT_PCM == 1
}
