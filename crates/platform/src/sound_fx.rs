//! Opt-in procedural tactile micro-click audio synthesizer backed by a native WASAPI
//! shared-mode event-driven mixer.
//!
//! Pre-generates crisp 6ms–8ms exponentially damped sine/noise tactile cues, resamples them
//! to the default audio endpoint's native sample rate, and mixes overlapping cues directly
//! into WASAPI shared mode. Keeps the stream warm for 60 seconds after the last cue so
//! consecutive interactions play immediately with zero cold-start clipping or buffer underrun,
//! then stops cleanly to idle at 0% CPU when quiet. Automatically follows Windows default
//! output device switches via `IMMNotificationClient`.
use crate::util::{CoInitGuard, Event};
use std::collections::VecDeque;
use std::f32::consts::{PI, TAU};
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};
use windows::core::*;
use windows::Win32::Foundation::PROPERTYKEY;
use windows::Win32::Media::Audio::*;
use windows::Win32::System::Com::{CoCreateInstance, CoTaskMemFree, CLSCTX_ALL};
use windows::Win32::System::Threading::{WaitForMultipleObjects, INFINITE};

pub const SAMPLE_RATE: u32 = 44_100;
/// Keep the WASAPI stream warm (writing silence flags) while the user is actively clicking,
/// then stop and release the endpoint after 60 s of quiet so Windows can power-save.
const IDLE_STOP_AFTER: Duration = Duration::from_secs(60);
/// 45 ms silent pre-roll on cold stream startup so Realtek / USB DAC / HDMI / Bluetooth
/// amplifiers finish un-muting before the first tactile transient arrives.
const COLD_OPEN_PRE_ROLL_MS: u32 = 45;
const MAX_QUEUED_CUES: usize = 16;
const MAX_VOICES: usize = 8;

// Standard Windows KS format subtypes (matches `KSDATAFORMAT_SUBTYPE_PCM` / `_IEEE_FLOAT`).
const SUBTYPE_PCM: GUID = GUID::from_u128(0x00000001_0000_0010_8000_00aa00389b71);
const SUBTYPE_IEEE_FLOAT: GUID = GUID::from_u128(0x00000003_0000_0010_8000_00aa00389b71);
const WAVE_FORMAT_IEEE_FLOAT_TAG: u16 = 3;
const WAVE_FORMAT_EXTENSIBLE_TAG: u16 = 0xFFFE;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Cue {
    Click,
    ToggleOn,
    ToggleOff,
    Snap,
    Done,
    Alert,
}

impl Cue {
    pub const ALL: [Cue; 6] = [Cue::Click, Cue::ToggleOn, Cue::ToggleOff, Cue::Snap, Cue::Done, Cue::Alert];

    #[inline]
    const fn index(self) -> usize {
        match self {
            Cue::Click => 0,
            Cue::ToggleOn => 1,
            Cue::ToggleOff => 2,
            Cue::Snap => 3,
            Cue::Done => 4,
            Cue::Alert => 5,
        }
    }
}

/// Deterministic xorshift32 for micro-transient noise bursts (zero external RNG crates).
#[inline]
fn next_noise(state: &mut u32) -> f32 {
    let mut x = *state;
    x ^= x << 13;
    x ^= x >> 17;
    x ^= x << 5;
    *state = x;
    (x as f32 / u32::MAX as f32) * 2.0 - 1.0
}

/// Synthesize a 44.1 kHz, 16-bit mono tactile PCM buffer (6 ms – 8 ms) for `cue`.
///
/// Uses a smooth micro-attack ramp, exponential damping envelope, and zero-crossing release
/// tail, normalized below `0.85` full-scale so playback never clips.
pub fn synthesize(cue: Cue) -> Vec<i16> {
    let (dur_ms, f_start, f_end, harmonic_ratio, harmonic_amp, noise_amp, tau_ms, seed): (f32, f32, f32, f32, f32, f32, f32, u32) = match cue {
        Cue::Click => (6.0, 1750.0, 1080.0, 2.0, 0.16, 0.24, 1.5, 0x51A7_1001),
        Cue::ToggleOn => (7.5, 640.0, 1260.0, 2.0, 0.24, 0.08, 2.1, 0x51A7_2002),
        Cue::ToggleOff => (7.0, 1040.0, 520.0, 1.5, 0.18, 0.08, 1.9, 0x51A7_3003),
        Cue::Snap => (6.5, 2250.0, 860.0, 0.5, 0.30, 0.22, 1.6, 0x51A7_4004),
        Cue::Done => (8.0, 1046.5, 1046.5, 1.5, 0.35, 0.04, 2.3, 0x51A7_5005),
        Cue::Alert => (8.0, 880.0, 980.0, 1.5, 0.32, 0.10, 2.4, 0x51A7_6006),
    };

    let n = ((SAMPLE_RATE as f32 * dur_ms / 1000.0).round() as usize).clamp(176, 353);
    let sr = SAMPLE_RATE as f32;
    let tau_s = tau_ms / 1000.0;
    let attack_samples = 16usize.min(n / 6);
    let release_samples = 24usize.min(n / 4);
    let noise_cutoff_s = 0.0014;

    let mut raw = Vec::with_capacity(n);
    let mut phase = 0.0f32;
    let mut h_phase = 0.0f32;
    let mut rng = seed;
    let mut lp_noise = 0.0f32;
    let mut peak = 0.0f32;

    for i in 0..n {
        let t = i as f32 / sr;
        let frac = i as f32 / (n.saturating_sub(1).max(1)) as f32;
        let freq = f_start + (f_end - f_start) * frac;
        phase += TAU * freq / sr;
        h_phase += TAU * (freq * harmonic_ratio) / sr;

        // One-pole lowpass filtered noise impulse for physical crispness without harsh hiss.
        let n_white = next_noise(&mut rng);
        lp_noise += 0.38 * (n_white - lp_noise);
        let noise_env = (-t / (noise_cutoff_s * 0.45)).exp();

        let tone = phase.sin() + harmonic_amp * h_phase.sin();
        let decay = (-t / tau_s).exp();
        let attack = if i < attack_samples { 0.5 * (1.0 - (PI * i as f32 / attack_samples as f32).cos()) } else { 1.0 };
        let release = if i + release_samples >= n {
            let rem = (n - 1 - i) as f32 / release_samples as f32;
            0.5 * (1.0 - (PI * rem).cos())
        } else {
            1.0
        };

        let sample = (tone * decay + lp_noise * noise_amp * noise_env) * attack * release;
        peak = peak.max(sample.abs());
        raw.push(sample);
    }

    // Normalize peak to 0.85 full-scale so even volume = 1.0 has clean headroom and never clips.
    let norm = if peak > 1e-6 { 0.85 / peak } else { 0.0 };
    let mut out = Vec::with_capacity(n);
    for (i, s) in raw.into_iter().enumerate() {
        let v = if i + 1 == n { 0 } else { (s * norm * 32_767.0).round().clamp(-32_767.0, 32_767.0) as i16 };
        out.push(v);
    }
    out
}

/// Scale a synthesized PCM buffer by `volume` in `[0.0, 1.0]` without clipping.
pub fn scale_pcm(src: &[i16], volume: f32) -> Vec<i16> {
    let v = if volume.is_finite() { volume.clamp(0.0, 1.0) } else { 0.0 };
    src.iter().map(|&s| ((s as f32 * v).round().clamp(-32_767.0, 32_767.0)) as i16).collect()
}

/// Linearly resample a 44.1 kHz `i16` cue into normalized `f32` (`[-1.0, 1.0]`) at `target_rate`.
fn resample_cue_f32(src: &[i16], target_rate: u32) -> Vec<f32> {
    if src.is_empty() || target_rate == 0 {
        return Vec::new();
    }
    if target_rate == SAMPLE_RATE {
        return src.iter().map(|&s| s as f32 / 32_768.0).collect();
    }
    let ratio = SAMPLE_RATE as f64 / target_rate as f64;
    let out_len = ((src.len() as f64 / ratio).round() as usize).max(1);
    let mut out = Vec::with_capacity(out_len);
    for i in 0..out_len {
        let pos = i as f64 * ratio;
        let idx = (pos.floor() as usize).min(src.len() - 1);
        let frac = (pos - idx as f64) as f32;
        let a = src[idx] as f32 / 32_768.0;
        let b = src[(idx + 1).min(src.len() - 1)] as f32 / 32_768.0;
        out.push(a + (b - a) * frac);
    }
    out
}

struct CueBank {
    pcm: [Vec<i16>; 6],
}

impl CueBank {
    fn get() -> &'static CueBank {
        static BANK: OnceLock<CueBank> = OnceLock::new();
        BANK.get_or_init(|| CueBank { pcm: Cue::ALL.map(synthesize) })
    }

    fn resampled(&self, target_rate: u32) -> [Vec<f32>; 6] {
        std::array::from_fn(|i| resample_cue_f32(&self.pcm[i], target_rate))
    }
}

#[derive(Clone, Copy, Debug)]
struct Voice {
    cue: Cue,
    volume: f32,
    delay: usize,
    pos: usize,
}

#[derive(Default)]
struct Mixer {
    voices: Vec<Voice>,
}

impl Mixer {
    fn trigger(&mut self, cue: Cue, volume: f32, delay_frames: usize) {
        if !volume.is_finite() || volume <= 0.001 {
            return;
        }
        let vol = volume.clamp(0.0, 1.0);
        if self.voices.len() >= MAX_VOICES {
            self.voices.remove(0);
        }
        self.voices.push(Voice { cue, volume: vol, delay: delay_frames, pos: 0 });
    }

    fn is_idle(&self) -> bool {
        self.voices.is_empty()
    }

    /// Mix `frames` mono samples into `out` and return whether any non-zero audio was written.
    fn render_mono(&mut self, cues: &[Vec<f32>; 6], out: &mut [f32]) -> bool {
        let mut any_audio = false;
        for slot in out.iter_mut() {
            let mut sum = 0.0f32;
            for v in &mut self.voices {
                if v.delay > 0 {
                    v.delay -= 1;
                    continue;
                }
                let buf = &cues[v.cue.index()];
                if v.pos < buf.len() {
                    sum += buf[v.pos] * v.volume;
                    v.pos += 1;
                }
            }
            if sum != 0.0 {
                any_audio = true;
            }
            *slot = sum.clamp(-0.95, 0.95);
        }
        self.voices.retain(|v| v.pos < cues[v.cue.index()].len());
        any_audio
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum SampleFmt {
    F32,
    I16,
}

struct MixFormatGuard(*mut WAVEFORMATEX);
impl Drop for MixFormatGuard {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe { CoTaskMemFree(Some(self.0 as _)) };
        }
    }
}

unsafe fn detect_sample_format(fmt: *const WAVEFORMATEX) -> Option<(u32, usize, SampleFmt)> {
    if fmt.is_null() {
        return None;
    }
    let f = unsafe { &*fmt };
    let rate = f.nSamplesPerSec;
    let channels = f.nChannels as usize;
    let bits = f.wBitsPerSample;
    if !(8_000..=384_000).contains(&rate) || channels == 0 || channels > 16 {
        return None;
    }
    let tag = f.wFormatTag;
    let enc = if tag == WAVE_FORMAT_IEEE_FLOAT_TAG && bits == 32 {
        SampleFmt::F32
    } else if tag == WAVE_FORMAT_PCM as u16 && bits == 16 {
        SampleFmt::I16
    } else if tag == WAVE_FORMAT_EXTENSIBLE_TAG && f.cbSize >= 22 {
        let ext = unsafe { &*(fmt as *const WAVEFORMATEXTENSIBLE) };
        let sub = ext.SubFormat;
        if sub == SUBTYPE_IEEE_FLOAT && bits == 32 {
            SampleFmt::F32
        } else if sub == SUBTYPE_PCM && bits == 16 {
            SampleFmt::I16
        } else {
            return None;
        }
    } else {
        return None;
    };
    Some((rate, channels, enc))
}

#[implement(IMMNotificationClient)]
struct DeviceWatcher {
    changed: Arc<AtomicBool>,
    wake: Arc<Event>,
}

impl IMMNotificationClient_Impl for DeviceWatcher_Impl {
    fn OnDeviceStateChanged(&self, _: &PCWSTR, _: DEVICE_STATE) -> Result<()> {
        self.changed.store(true, Relaxed);
        let _ = self.wake.set();
        Ok(())
    }
    fn OnDeviceAdded(&self, _: &PCWSTR) -> Result<()> {
        Ok(())
    }
    fn OnDeviceRemoved(&self, _: &PCWSTR) -> Result<()> {
        self.changed.store(true, Relaxed);
        let _ = self.wake.set();
        Ok(())
    }
    fn OnDefaultDeviceChanged(&self, flow: EDataFlow, role: ERole, _: &PCWSTR) -> Result<()> {
        if flow == eRender && (role == eConsole || role == eMultimedia) {
            self.changed.store(true, Relaxed);
            let _ = self.wake.set();
        }
        Ok(())
    }
    fn OnPropertyValueChanged(&self, _: &PCWSTR, _: &PROPERTYKEY) -> Result<()> {
        Ok(())
    }
}

/// Ultra-quiet (-96 dBFS) alternating keep-alive dither written with `flags = 0` while the
/// WASAPI stream is warm so Windows AudioDG and hardware DAC / HDMI / Bluetooth silence-gates
/// stay awake during the cold pre-roll and active 60 s window without any audible noise.
const KEEP_ALIVE_F32: f32 = 1.5e-5;

struct WasapiStream {
    client: IAudioClient,
    render: IAudioRenderClient,
    audio_evt: Event,
    buf_frames: u32,
    rate: u32,
    channels: usize,
    fmt: SampleFmt,
    cues: [Vec<f32>; 6],
    mono_scratch: Vec<f32>,
    dither_phase: bool,
}

impl WasapiStream {
    fn open(enumerator: &IMMDeviceEnumerator) -> Result<Self> {
        unsafe {
            let device = enumerator.GetDefaultAudioEndpoint(eRender, eConsole).or_else(|_| enumerator.GetDefaultAudioEndpoint(eRender, eMultimedia))?;
            let client: IAudioClient = device.Activate(CLSCTX_ALL, None)?;
            let mix_guard = MixFormatGuard(client.GetMixFormat()?);
            let (rate, channels, fmt) = if let Some(native) = detect_sample_format(mix_guard.0) {
                client.Initialize(AUDCLNT_SHAREMODE_SHARED, AUDCLNT_STREAMFLAGS_EVENTCALLBACK, 0, 0, mix_guard.0, None)?;
                native
            } else {
                // Fallback for unusual endpoint mix formats: let WASAPI convert from 48 kHz 32-bit float stereo.
                let fallback =
                    WAVEFORMATEX { wFormatTag: WAVE_FORMAT_IEEE_FLOAT_TAG, nChannels: 2, nSamplesPerSec: 48_000, nAvgBytesPerSec: 48_000 * 2 * 4, nBlockAlign: 8, wBitsPerSample: 32, cbSize: 0 };
                client.Initialize(AUDCLNT_SHAREMODE_SHARED, AUDCLNT_STREAMFLAGS_EVENTCALLBACK | AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM | AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY, 0, 0, &fallback, None)?;
                (48_000, 2, SampleFmt::F32)
            };
            drop(mix_guard);

            let buf_frames = client.GetBufferSize()?;
            let audio_evt = Event::new_auto(None)?;
            client.SetEventHandle(audio_evt.handle())?;
            let render: IAudioRenderClient = client.GetService()?;

            // Prime the initial shared-mode buffer with non-silent zeroed PCM (`flags = 0`)
            // so Start() genuinely wakes the audio graph instead of being skipped as silent.
            if buf_frames > 0 {
                let ptr = render.GetBuffer(buf_frames)?;
                if !ptr.is_null() {
                    let bytes = (buf_frames as usize)
                        * channels
                        * match fmt {
                            SampleFmt::F32 => 4,
                            SampleFmt::I16 => 2,
                        };
                    std::ptr::write_bytes(ptr, 0, bytes);
                    render.ReleaseBuffer(buf_frames, 0)?;
                }
            }
            client.Start()?;

            let cues = CueBank::get().resampled(rate);
            Ok(Self { client, render, audio_evt, buf_frames, rate, channels, fmt, cues, mono_scratch: Vec::with_capacity(buf_frames as usize), dither_phase: false })
        }
    }

    fn pre_roll_frames(&self) -> usize {
        ((self.rate as u64 * COLD_OPEN_PRE_ROLL_MS as u64) / 1000) as usize
    }

    fn pump(&mut self, mixer: &mut Mixer) -> Result<bool> {
        unsafe {
            let padding = self.client.GetCurrentPadding()?;
            let avail = self.buf_frames.saturating_sub(padding);
            if avail == 0 {
                return Ok(false);
            }
            let ptr = self.render.GetBuffer(avail)?;
            if ptr.is_null() {
                let _ = self.render.ReleaseBuffer(0, 0);
                return Ok(false);
            }

            let frames = avail as usize;
            let ch = self.channels;
            if mixer.is_idle() {
                // Keep-alive frames with `flags = 0` prevent AudioDG / DAC silence-gates
                // from suspending the endpoint between clicks during the 60 s warm window.
                match self.fmt {
                    SampleFmt::F32 => {
                        let dst = std::slice::from_raw_parts_mut(ptr as *mut f32, frames * ch);
                        for i in 0..frames {
                            self.dither_phase = !self.dither_phase;
                            let s = if self.dither_phase { KEEP_ALIVE_F32 } else { -KEEP_ALIVE_F32 };
                            let base = i * ch;
                            for c in 0..ch {
                                dst[base + c] = s;
                            }
                        }
                    }
                    SampleFmt::I16 => {
                        let dst = std::slice::from_raw_parts_mut(ptr as *mut i16, frames * ch);
                        for i in 0..frames {
                            self.dither_phase = !self.dither_phase;
                            let s = if self.dither_phase { 1i16 } else { -1i16 };
                            let base = i * ch;
                            for c in 0..ch {
                                dst[base + c] = s;
                            }
                        }
                    }
                }
                self.render.ReleaseBuffer(avail, 0)?;
                return Ok(false);
            }

            self.mono_scratch.resize(frames, 0.0);
            let _had_audio = mixer.render_mono(&self.cues, &mut self.mono_scratch[..frames]);

            match self.fmt {
                SampleFmt::F32 => {
                    let dst = std::slice::from_raw_parts_mut(ptr as *mut f32, frames * ch);
                    for (i, &s) in self.mono_scratch[..frames].iter().enumerate() {
                        self.dither_phase = !self.dither_phase;
                        let out_s = if s == 0.0 {
                            if self.dither_phase {
                                KEEP_ALIVE_F32
                            } else {
                                -KEEP_ALIVE_F32
                            }
                        } else {
                            s
                        };
                        let base = i * ch;
                        for c in 0..ch {
                            dst[base + c] = out_s;
                        }
                    }
                }
                SampleFmt::I16 => {
                    let dst = std::slice::from_raw_parts_mut(ptr as *mut i16, frames * ch);
                    for (i, &s) in self.mono_scratch[..frames].iter().enumerate() {
                        self.dither_phase = !self.dither_phase;
                        let sample = if s == 0.0 {
                            if self.dither_phase {
                                1i16
                            } else {
                                -1i16
                            }
                        } else {
                            (s * 32_767.0).round().clamp(-32_767.0, 32_767.0) as i16
                        };
                        let base = i * ch;
                        for c in 0..ch {
                            dst[base + c] = sample;
                        }
                    }
                }
            }
            self.render.ReleaseBuffer(avail, 0)?;
            Ok(true)
        }
    }
}

impl Drop for WasapiStream {
    fn drop(&mut self) {
        unsafe {
            let _ = self.client.Stop();
        }
    }
}

struct SharedQueue {
    cues: Mutex<VecDeque<(Cue, f32)>>,
    wake: Arc<Event>,
}

struct WatcherGuard<'a> {
    en: &'a IMMDeviceEnumerator,
    cb: IMMNotificationClient,
}

impl Drop for WatcherGuard<'_> {
    fn drop(&mut self) {
        unsafe {
            let _ = self.en.UnregisterEndpointNotificationCallback(&self.cb);
        }
    }
}

fn worker_loop(shared: Arc<SharedQueue>) {
    let _com = CoInitGuard::mta();
    let enumerator: Option<IMMDeviceEnumerator> = unsafe { CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL).ok() };
    let device_changed = Arc::new(AtomicBool::new(false));
    let _watcher: Option<WatcherGuard<'_>> = enumerator.as_ref().and_then(|en| {
        let cb: IMMNotificationClient = DeviceWatcher { changed: device_changed.clone(), wake: shared.wake.clone() }.into();
        unsafe { en.RegisterEndpointNotificationCallback(&cb).ok() }.map(|()| WatcherGuard { en, cb })
    });

    let mut stream: Option<WasapiStream> = None;
    let mut mixer = Mixer::default();
    let mut last_activity = Instant::now();
    let mut last_open_fail: Option<Instant> = None;

    let drain_incoming = |pending: &mut Vec<(Cue, f32)>| {
        let mut q = shared.cues.lock().unwrap_or_else(|e| e.into_inner());
        while let Some(item) = q.pop_front() {
            pending.push(item);
        }
    };
    let mut incoming: Vec<(Cue, f32)> = Vec::with_capacity(MAX_QUEUED_CUES);

    loop {
        if stream.is_none() {
            // Dormant: zero CPU, zero open audio handles until a cue arrives.
            incoming.clear();
            drain_incoming(&mut incoming);
            if incoming.is_empty() {
                shared.wake.wait(INFINITE);
                device_changed.store(false, Relaxed);
                drain_incoming(&mut incoming);
                if incoming.is_empty() {
                    continue;
                }
            }

            // Avoid spinning if no audio output device exists on this machine.
            if last_open_fail.is_some_and(|t| t.elapsed() < Duration::from_millis(400)) {
                incoming.clear();
                continue;
            }
            let Some(ref en) = enumerator else {
                incoming.clear();
                continue;
            };
            match WasapiStream::open(en) {
                Ok(s) => {
                    last_open_fail = None;
                    device_changed.store(false, Relaxed);
                    let pre_roll = s.pre_roll_frames();
                    for (cue, vol) in incoming.drain(..) {
                        mixer.trigger(cue, vol, pre_roll);
                    }
                    last_activity = Instant::now();
                    stream = Some(s);
                }
                Err(_) => {
                    last_open_fail = Some(Instant::now());
                    incoming.clear();
                    continue;
                }
            }
        }

        // Active warm WASAPI loop.
        let mut reopen_needed = false;
        let mut idle_expired = false;

        if let Some(ref mut s) = stream {
            let handles = [s.audio_evt.handle(), shared.wake.handle()];
            let r = unsafe { WaitForMultipleObjects(&handles, false, 15) };

            if device_changed.swap(false, Relaxed) {
                reopen_needed = true;
            } else {
                incoming.clear();
                drain_incoming(&mut incoming);
                if !incoming.is_empty() {
                    for (cue, vol) in incoming.drain(..) {
                        mixer.trigger(cue, vol, 0);
                    }
                    last_activity = Instant::now();
                }

                // Always pump available frames so the warm stream never underruns.
                let _ = r;
                match s.pump(&mut mixer) {
                    Ok(active) => {
                        if active {
                            last_activity = Instant::now();
                        }
                    }
                    Err(_) => {
                        reopen_needed = true;
                    }
                }

                if mixer.is_idle() && last_activity.elapsed() >= IDLE_STOP_AFTER {
                    idle_expired = true;
                }
            }
        }

        if reopen_needed {
            // Preserve any still-queued or just-triggered cues across a device switch / invalidation.
            let carry: Vec<(Cue, f32)> = mixer.voices.drain(..).filter(|v| v.pos == 0).map(|v| (v.cue, v.volume)).collect();
            stream = None;
            if !carry.is_empty() {
                let mut q = shared.cues.lock().unwrap_or_else(|e| e.into_inner());
                for item in carry.into_iter().rev() {
                    if q.len() < MAX_QUEUED_CUES {
                        q.push_front(item);
                    }
                }
                let _ = shared.wake.set();
            }
        } else if idle_expired {
            mixer.voices.clear();
            stream = None;
        }
    }
}

fn queue() -> Option<&'static Arc<SharedQueue>> {
    static Q: OnceLock<Option<Arc<SharedQueue>>> = OnceLock::new();
    Q.get_or_init(|| {
        let wake = Arc::new(Event::new_auto(None).ok()?);
        let shared = Arc::new(SharedQueue { cues: Mutex::new(VecDeque::with_capacity(MAX_QUEUED_CUES)), wake });
        let worker_shared = shared.clone();
        std::thread::Builder::new().name("sheen-sound-fx".into()).stack_size(256 * 1024).spawn(move || worker_loop(worker_shared)).ok()?;
        Some(shared)
    })
    .as_ref()
}

/// Trigger a subtle tactile audio cue.
///
/// Immediately returns without spawning threads or touching Windows audio when `suppressed` is
/// `true` or `volume <= 0.001` (or non-finite).
pub fn play(cue: Cue, volume: f32, suppressed: bool) {
    if suppressed || !volume.is_finite() || volume <= 0.001 {
        return;
    }
    let vol = volume.clamp(0.0, 1.0);
    if let Some(q) = queue() {
        {
            let mut lock = q.cues.lock().unwrap_or_else(|e| e.into_inner());
            while lock.len() >= MAX_QUEUED_CUES {
                lock.pop_front();
            }
            lock.push_back((cue, vol));
        }
        let _ = q.wake.set();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn synthesized_cues_respect_duration_bounds_headroom_and_peak_decay() {
        let min_samples = (SAMPLE_RATE as f32 * 0.004).floor() as usize;
        let max_samples = (SAMPLE_RATE as f32 * 0.008).ceil() as usize;

        for cue in Cue::ALL {
            let pcm = synthesize(cue);
            assert!((min_samples..=max_samples).contains(&pcm.len()), "{cue:?}: expected 4ms–8ms ({min_samples}..={max_samples} samples), got {}", pcm.len());

            // Deterministic output across repeated synthesis calls.
            assert_eq!(pcm, synthesize(cue), "{cue:?} synthesis must be deterministic");

            // Headroom & non-clipping bounds: strong signal without hitting i16::MIN/MAX.
            let max_abs = pcm.iter().map(|&s| s.unsigned_abs()).max().unwrap_or(0);
            assert!(max_abs > 10_000, "{cue:?}: signal too quiet (peak={max_abs})");
            assert!(max_abs < 30_000, "{cue:?}: signal risks clipping (peak={max_abs})");
            assert!(pcm.iter().all(|&s| s != i16::MIN && s != i16::MAX), "{cue:?}: clipped sample");

            // Smooth start/end boundaries to avoid DC pops.
            assert_eq!(pcm[0], 0, "{cue:?}: first sample must start at zero");
            assert_eq!(*pcm.last().unwrap(), 0, "{cue:?}: final sample must end at zero");

            // Exponential decay: peak in the final quarter is well below peak in the first half.
            let half_peak = pcm[..pcm.len() / 2].iter().map(|&s| s.unsigned_abs()).max().unwrap_or(0);
            let tail_start = pcm.len() * 3 / 4;
            let tail_peak = pcm[tail_start..].iter().map(|&s| s.unsigned_abs()).max().unwrap_or(0);
            assert!((tail_peak as f32) < (half_peak as f32) * 0.35, "{cue:?}: insufficient decay (half_peak={half_peak}, tail_peak={tail_peak})");
        }
    }

    #[test]
    fn scale_pcm_and_suppressed_play_guards() {
        let click = synthesize(Cue::Click);
        let half = scale_pcm(&click, 0.5);
        assert_eq!(half.len(), click.len());
        let orig_peak = click.iter().map(|&s| s.unsigned_abs()).max().unwrap();
        let half_peak = half.iter().map(|&s| s.unsigned_abs()).max().unwrap();
        assert!((half_peak as i32 - (orig_peak as f32 * 0.5).round() as i32).abs() <= 2);

        assert!(scale_pcm(&click, 0.0).iter().all(|&s| s == 0));
        assert!(scale_pcm(&click, f32::NAN).iter().all(|&s| s == 0));
        assert_eq!(scale_pcm(&click, 5.0), click);

        // Suppressed and muted play calls return immediately without error or thread spawn.
        play(Cue::Click, 0.5, true);
        play(Cue::ToggleOn, 0.0, false);
        play(Cue::Snap, 0.0005, false);
        play(Cue::Alert, f32::NAN, false);
        play(Cue::Done, -1.0, false);
    }

    #[test]
    fn resampler_and_polyphonic_mixer_preserve_pre_roll_and_headroom() {
        let bank = CueBank::get();
        let cues_48k = bank.resampled(48_000);
        let click_44k = bank.pcm[Cue::Click.index()].len();
        let click_48k = cues_48k[Cue::Click.index()].len();
        assert!(click_48k > click_44k, "48 kHz cue should have more frames than 44.1 kHz");

        let mut mixer = Mixer::default();
        assert!(mixer.is_idle());

        // Cold pre-roll keeps leading frames strictly silent, then emits audio cleanly.
        let pre_roll = 100usize;
        mixer.trigger(Cue::Click, 0.8, pre_roll);
        let mut lead = vec![0.0f32; pre_roll];
        assert!(!mixer.render_mono(&cues_48k, &mut lead));
        assert!(lead.iter().all(|&s| s == 0.0));
        assert!(!mixer.is_idle());

        // Overlapping rapid clicks mix polyphonically and clamp below +/-0.95.
        mixer.trigger(Cue::ToggleOn, 1.0, 0);
        mixer.trigger(Cue::Snap, 1.0, 0);
        let mut body = vec![0.0f32; 512];
        assert!(mixer.render_mono(&cues_48k, &mut body));
        assert!(body.iter().any(|&s| s.abs() > 0.1));
        assert!(body.iter().all(|&s| s.abs() <= 0.95));
        assert!(mixer.is_idle(), "all short cues must finish within 512 frames at 48 kHz");
    }
}
