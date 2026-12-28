//! Opt-in procedural tactile micro-click audio synthesizer.
//!
//! Pre-generates tiny 4ms–8ms exponentially damped sine/noise PCM cues (44.1 kHz, 16-bit mono)
//! and plays them on a single lazy background thread via Win32 `waveOut`. Remains completely
//! dormant (zero threads, zero open audio handles, zero CPU) until called unsuppressed.
use std::f32::consts::{PI, TAU};
use std::sync::mpsc::{self, RecvTimeoutError, SyncSender};
use std::sync::OnceLock;
use std::time::{Duration, Instant};
use windows::core::PSTR;
use windows::Win32::Foundation::{CloseHandle, HANDLE, WAIT_OBJECT_0};
use windows::Win32::Media::Audio::{
    waveOutClose, waveOutOpen, waveOutPrepareHeader, waveOutReset, waveOutUnprepareHeader, waveOutWrite, CALLBACK_EVENT, HWAVEOUT, WAVEFORMATEX, WAVEHDR, WAVE_FORMAT_PCM, WAVE_MAPPER, WHDR_DONE,
};
use windows::Win32::System::Threading::{CreateEventW, ResetEvent, WaitForSingleObject};

pub const SAMPLE_RATE: u32 = 44_100;
const IDLE_CLOSE_AFTER: Duration = Duration::from_secs(5);
const PLAY_WAIT_TIMEOUT_MS: u32 = 120;
/// 20 ms zero-sample wake-up lead-in on cold `waveOutOpen` so Windows audio mixer/DAC fade-in
/// never swallows the 4.5–8 ms tactile transient.
const COLD_OPEN_LEAD_IN_SAMPLES: usize = (SAMPLE_RATE as usize) / 50;
/// 4 ms trailing silence pad so WASAPI-bridged `waveOut` finishes flushing the final samples.
const TAIL_PAD_SAMPLES: usize = (SAMPLE_RATE as usize) / 250;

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

/// Synthesize a 44.1 kHz, 16-bit mono tactile PCM buffer (4 ms – 8 ms) for `cue`.
///
/// Uses a smooth micro-attack ramp, exponential damping envelope, and zero-crossing release
/// tail, normalized below `0.85` full-scale so playback never clips.
pub fn synthesize(cue: Cue) -> Vec<i16> {
    let (dur_ms, f_start, f_end, harmonic_ratio, harmonic_amp, noise_amp, tau_ms, seed): (f32, f32, f32, f32, f32, f32, f32, u32) = match cue {
        Cue::Click => (4.5, 1850.0, 1180.0, 2.0, 0.14, 0.28, 1.0, 0x51A7_1001),
        Cue::ToggleOn => (6.5, 640.0, 1220.0, 2.0, 0.22, 0.08, 1.8, 0x51A7_2002),
        Cue::ToggleOff => (6.0, 1020.0, 520.0, 1.5, 0.16, 0.08, 1.6, 0x51A7_3003),
        Cue::Snap => (5.5, 2400.0, 880.0, 0.5, 0.30, 0.24, 1.3, 0x51A7_4004),
        Cue::Done => (8.0, 1046.5, 1046.5, 1.5, 0.35, 0.04, 2.2, 0x51A7_5005),
        Cue::Alert => (8.0, 880.0, 960.0, 1.5, 0.32, 0.12, 2.4, 0x51A7_6006),
    };

    let n = ((SAMPLE_RATE as f32 * dur_ms / 1000.0).round() as usize).clamp(176, 353);
    let sr = SAMPLE_RATE as f32;
    let tau_s = tau_ms / 1000.0;
    let attack_samples = 16usize.min(n / 6);
    let release_samples = 24usize.min(n / 4);
    let noise_cutoff_s = 0.0012;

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

struct CueBank {
    buffers: [Vec<i16>; 6],
}

impl CueBank {
    fn get() -> &'static CueBank {
        static BANK: OnceLock<CueBank> = OnceLock::new();
        BANK.get_or_init(|| CueBank { buffers: Cue::ALL.map(synthesize) })
    }

    fn pcm(&self, cue: Cue) -> &[i16] {
        &self.buffers[cue.index()]
    }
}

struct EventGuard(HANDLE);

impl EventGuard {
    fn new() -> Option<Self> {
        let h = unsafe { CreateEventW(None, false, false, None) }.ok()?;
        Some(Self(h))
    }

    fn reset(&self) {
        unsafe {
            let _ = ResetEvent(self.0);
        }
    }

    fn wait_ms(&self, ms: u32) -> bool {
        unsafe { WaitForSingleObject(self.0, ms) == WAIT_OBJECT_0 }
    }
}

impl Drop for EventGuard {
    fn drop(&mut self) {
        unsafe {
            let _ = CloseHandle(self.0);
        }
    }
}

struct WaveOutGuard(HWAVEOUT);

impl WaveOutGuard {
    fn open(event: &EventGuard) -> Option<Self> {
        let fmt = WAVEFORMATEX { wFormatTag: WAVE_FORMAT_PCM as u16, nChannels: 1, nSamplesPerSec: SAMPLE_RATE, nAvgBytesPerSec: SAMPLE_RATE * 2, nBlockAlign: 2, wBitsPerSample: 16, cbSize: 0 };
        let mut hwo = HWAVEOUT::default();
        let rc = unsafe { waveOutOpen(Some(&mut hwo), WAVE_MAPPER, &fmt, Some(event.0 .0 as usize), None, CALLBACK_EVENT) };
        if rc == 0 && !hwo.0.is_null() {
            Some(Self(hwo))
        } else {
            None
        }
    }

    fn play_pcm(&self, event: &EventGuard, pcm: &mut [i16]) -> bool {
        if pcm.is_empty() {
            return true;
        }
        let Ok(byte_len) = u32::try_from(std::mem::size_of_val(pcm)) else {
            return false;
        };
        let mut hdr = WAVEHDR { lpData: PSTR(pcm.as_mut_ptr().cast()), dwBufferLength: byte_len, ..Default::default() };
        let hdr_ptr: *mut WAVEHDR = &mut hdr;
        let hdr_size = std::mem::size_of::<WAVEHDR>() as u32;
        event.reset();
        let prep_rc = unsafe { waveOutPrepareHeader(self.0, hdr_ptr, hdr_size) };
        if prep_rc != 0 {
            return false;
        }

        #[inline]
        unsafe fn is_done(hdr: *const WAVEHDR) -> bool {
            // Win32 waveOut updates `dwFlags` asynchronously from the audio driver thread,
            // and `WAVEHDR` is packed(1) so read via raw unaligned pointer after an acquire fence.
            std::sync::atomic::compiler_fence(std::sync::atomic::Ordering::Acquire);
            let flags = std::ptr::read_unaligned(std::ptr::addr_of!((*hdr).dwFlags));
            (flags & WHDR_DONE) != 0
        }

        // Guard guarantees waveOutUnprepareHeader runs before `pcm` / `hdr` leave scope.
        struct Prepared {
            hwo: HWAVEOUT,
            hdr: *mut WAVEHDR,
            hdr_size: u32,
        }
        impl Drop for Prepared {
            fn drop(&mut self) {
                unsafe {
                    if !is_done(self.hdr) {
                        let _ = waveOutReset(self.hwo);
                    }
                    let _ = waveOutUnprepareHeader(self.hwo, self.hdr, self.hdr_size);
                }
            }
        }
        let guard = Prepared { hwo: self.0, hdr: hdr_ptr, hdr_size };

        let write_rc = unsafe { waveOutWrite(self.0, guard.hdr, hdr_size) };
        if write_rc != 0 {
            return false;
        }

        let deadline = Instant::now() + Duration::from_millis(PLAY_WAIT_TIMEOUT_MS as u64);
        while !unsafe { is_done(guard.hdr) } {
            let Some(rem) = deadline.checked_duration_since(Instant::now()) else {
                break;
            };
            let wait = rem.as_millis().clamp(1, PLAY_WAIT_TIMEOUT_MS as u128) as u32;
            if !event.wait_ms(wait) {
                break;
            }
        }
        unsafe { is_done(guard.hdr) }
    }
}

impl Drop for WaveOutGuard {
    fn drop(&mut self) {
        unsafe {
            let _ = waveOutReset(self.0);
            let _ = waveOutClose(self.0);
        }
    }
}

fn worker_loop(rx: mpsc::Receiver<(Cue, f32)>) {
    let Some(event) = EventGuard::new() else {
        return;
    };
    let bank = CueBank::get();
    let mut wave: Option<WaveOutGuard> = None;
    let mut scratch: Vec<i16> = Vec::with_capacity(384);

    loop {
        let first = match &wave {
            None => match rx.recv() {
                Ok(msg) => msg,
                Err(_) => break,
            },
            Some(_) => match rx.recv_timeout(IDLE_CLOSE_AFTER) {
                Ok(msg) => msg,
                Err(RecvTimeoutError::Timeout) => {
                    // Release audio device cleanly when quiet so Windows can sleep the endpoint.
                    wave = None;
                    continue;
                }
                Err(RecvTimeoutError::Disconnected) => break,
            },
        };

        // Coalesce burst clicks so rapid hover/key events only play the newest cue.
        let mut msg = first;
        while let Ok(newer) = rx.try_recv() {
            msg = newer;
        }
        let (cue, volume) = msg;
        if !volume.is_finite() || volume <= 0.001 {
            continue;
        }

        let src = bank.pcm(cue);
        let was_cold = wave.is_none();
        if was_cold {
            wave = WaveOutGuard::open(&event);
        }
        scratch.clear();
        if was_cold {
            scratch.resize(COLD_OPEN_LEAD_IN_SAMPLES, 0);
        }
        scratch.extend(src.iter().map(|&s| ((s as f32 * volume).round().clamp(-32_767.0, 32_767.0)) as i16));
        scratch.resize(scratch.len() + TAIL_PAD_SAMPLES, 0);

        if let Some(ref w) = wave {
            if !w.play_pcm(&event, &mut scratch) {
                // Device may have changed or been disconnected; reopen on next cue.
                wave = None;
            }
        }
    }
}

fn sender() -> Option<&'static SyncSender<(Cue, f32)>> {
    static TX: OnceLock<Option<SyncSender<(Cue, f32)>>> = OnceLock::new();
    TX.get_or_init(|| {
        let (tx, rx) = mpsc::sync_channel::<(Cue, f32)>(4);
        std::thread::Builder::new().name("sheen-sound-fx".into()).spawn(move || worker_loop(rx)).ok()?;
        Some(tx)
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
    if let Some(tx) = sender() {
        let _ = tx.try_send((cue, vol));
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
}
