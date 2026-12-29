//! Tiny, quiet, procedurally synthesized effects over the PulseAudio simple
//! API (which PipeWire serves on most Hyprland systems).
//!
//! No audio file assets, no decoder, no heavy framework. A single worker thread
//! is spawned lazily on the first audible effect and sleeps on a channel for
//! the rest of the process lifetime. Sounds are short (120-260 ms), low gain,
//! slightly randomized in pitch/length, and never loop.

use std::ffi::{c_char, c_int, c_void, CString};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{sync_channel, SyncSender, TrySendError};
use std::thread::{self, JoinHandle};

use crate::physics::SoundKind;

const SAMPLE_RATE: u32 = 48_000;
const CHANNELS: u8 = 1;
/// PA_SAMPLE_S16LE
const PA_SAMPLE_S16LE: c_int = 3;
/// PA_STREAM_PLAYBACK
const PA_STREAM_PLAYBACK: c_int = 1;

#[repr(C)]
struct PaSampleSpec {
    format: c_int,
    rate: u32,
    channels: u8,
}

#[repr(C)]
struct PaBufferAttr {
    maxlength: u32,
    tlength: u32,
    prebuf: u32,
    minreq: u32,
    fragsize: u32,
}

#[link(name = "pulse-simple")]
extern "C" {
    fn pa_simple_new(
        server: *const c_char,
        name: *const c_char,
        dir: c_int,
        dev: *const c_char,
        stream_name: *const c_char,
        ss: *const PaSampleSpec,
        map: *const c_void,
        attr: *const PaBufferAttr,
        error: *mut c_int,
    ) -> *mut c_void;
    fn pa_simple_free(s: *mut c_void);
    fn pa_simple_write(s: *mut c_void, data: *const c_void, bytes: usize, error: *mut c_int) -> c_int;
}

struct Cmd {
    kind: SoundKind,
    strength: f32,
    seed: u64,
}

/// Cheap handle: holds no thread until the first sound actually plays.
pub struct Audio {
    tx: Option<SyncSender<Cmd>>,
    worker: Option<JoinHandle<()>>,
    volume: f32,
    counter: AtomicU64,
}

impl Audio {
    pub fn new(volume: f32) -> Self {
        Self {
            tx: None,
            worker: None,
            volume: volume.clamp(0.0, 1.0),
            counter: AtomicU64::new(1),
        }
    }

    pub fn set_volume(&mut self, volume: f32) {
        self.volume = volume.clamp(0.0, 1.0);
    }

    pub fn play(&mut self, kind: SoundKind, strength: f32) {
        if self.volume <= 0.0 {
            return;
        }
        if self.tx.is_none() {
            let (tx, rx) = sync_channel::<Cmd>(3);
            let volume = self.volume;
            let log = std::env::var_os("BUTTER_TOY_LOG_AUDIO").is_some();
            match thread::Builder::new()
                .name("butter-audio".into())
                .spawn(move || audio_worker(rx, volume, log))
            {
                Ok(handle) => {
                    self.tx = Some(tx);
                    self.worker = Some(handle);
                }
                Err(_) => return,
            }
        }
        let seed = self.counter.fetch_add(1, Ordering::Relaxed).wrapping_mul(0x9E37_79B9_7F4A_7C15)
            ^ std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos() as u64)
                .unwrap_or(0);
        if let Some(tx) = &self.tx {
            let cmd = Cmd { kind, strength, seed };
            match tx.try_send(cmd) {
                Ok(()) => {}
                Err(TrySendError::Full(_)) => {} // overload: drop, never queue latency
                Err(TrySendError::Disconnected(_)) => {
                    self.tx = None;
                    self.worker = None;
                }
            }
        }
    }
}

impl Drop for Audio {
    fn drop(&mut self) {
        self.tx.take();
        if let Some(handle) = self.worker.take() {
            let _ = handle.join();
        }
    }
}

struct PulseStream {
    handle: *mut c_void,
}

// The raw pointer is only ever used from the single audio worker thread; this
// wrapper never leaves that thread.
impl PulseStream {
    fn open() -> Option<Self> {
        let name = CString::new("butter-toy").ok()?;
        let stream = CString::new("Butter toy effects").ok()?;
        let spec = PaSampleSpec {
            format: PA_SAMPLE_S16LE,
            rate: SAMPLE_RATE,
            channels: CHANNELS,
        };
        // Keep the stream's target latency around 70 ms so effects feel direct.
        let bytes_per_sec = SAMPLE_RATE * CHANNELS as u32 * 2;
        let attr = PaBufferAttr {
            maxlength: u32::MAX,
            tlength: bytes_per_sec * 70 / 1000,
            prebuf: u32::MAX,
            minreq: u32::MAX,
            fragsize: u32::MAX,
        };
        let mut err: c_int = 0;
        let handle = unsafe {
            pa_simple_new(
                std::ptr::null(),
                name.as_ptr(),
                PA_STREAM_PLAYBACK,
                std::ptr::null(),
                stream.as_ptr(),
                &spec,
                std::ptr::null(),
                &attr,
                &mut err,
            )
        };
        if handle.is_null() {
            None
        } else {
            Some(Self { handle })
        }
    }

    fn write(&mut self, samples: &[i16]) -> bool {
        let mut err: c_int = 0;
        let bytes = std::mem::size_of_val(samples);
        let rc = unsafe {
            pa_simple_write(
                self.handle,
                samples.as_ptr() as *const c_void,
                bytes,
                &mut err,
            )
        };
        rc == 0
    }
}

impl Drop for PulseStream {
    fn drop(&mut self) {
        if !self.handle.is_null() {
            unsafe { pa_simple_free(self.handle) };
            self.handle = std::ptr::null_mut();
        }
    }
}

fn audio_worker(rx: std::sync::mpsc::Receiver<Cmd>, volume: f32, log: bool) {
    let mut stream: Option<PulseStream> = None;
    let mut rng = Rng::new(0xB077_EE01);
    while let Ok(cmd) = rx.recv() {
        rng.reseed(cmd.seed);
        if stream.is_none() {
            stream = PulseStream::open();
        }
        let Some(s) = stream.as_mut() else {
            if log {
                eprintln!("butter-toy: audio server unavailable; effects disabled");
            }
            // Drain commands until the sender is dropped so we don't spin.
            while rx.recv().is_ok() {}
            break;
        };
        let samples = synthesize(cmd.kind, cmd.strength, volume, &mut rng);
        if !s.write(&samples) {
            // Sink may have changed; reconnect once and retry.
            stream = PulseStream::open();
            if let Some(s2) = stream.as_mut() {
                let _ = s2.write(&samples);
            }
        }
    }
}

/// Small deterministic-per-call xorshift generator; no `rand` dependency.
struct Rng(u64);

impl Rng {
    fn new(seed: u64) -> Self {
        Self(seed | 1)
    }

    fn reseed(&mut self, extra: u64) {
        self.0 ^= extra.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1;
        if self.0 == 0 {
            self.0 = 0x1234_5678_9ABC_DEF1;
        }
    }

    fn next_u64(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.0 = x;
        x
    }

    /// Uniform in [-1, 1).
    fn bipolar(&mut self) -> f64 {
        (self.next_u64() >> 11) as f64 / (1u64 << 52) as f64 - 1.0
    }

    fn range(&mut self, lo: f64, hi: f64) -> f64 {
        lo + (hi - lo) * (self.bipolar() * 0.5 + 0.5)
    }
}

fn synthesize(kind: SoundKind, strength: f32, volume: f32, rng: &mut Rng) -> Vec<i16> {
    let gain = (volume as f64) * (strength.clamp(0.15, 1.3) as f64) * 0.23;
    let (dur, mut phase) = match kind {
        SoundKind::Squish => (rng.range(0.125, 0.175), 0.0f64),
        SoundKind::Stretch => (rng.range(0.180, 0.260), 0.0f64),
        SoundKind::Impact => (rng.range(0.140, 0.200), 0.0f64),
    };
    let n = (dur * SAMPLE_RATE as f64) as usize;
    let mut out = Vec::with_capacity(n);
    let mut noise_lp = 0.0f64;
    let mut noise_lp2 = 0.0f64;
    let inv_sr = 1.0 / SAMPLE_RATE as f64;

    match kind {
        SoundKind::Squish => {
            // Soft descending "bwip" with a tiny filtered noise smooch.
            let f0 = rng.range(225.0, 290.0);
            let f1 = rng.range(95.0, 130.0);
            let sweep = rng.range(0.055, 0.085);
            let noise_alpha = 0.18;
            for i in 0..n {
                let t = i as f64 * inv_sr;
                let f = f1 + (f0 - f1) * (-t / sweep).exp();
                phase += std::f64::consts::TAU * f * inv_sr;
                let env = (t / 0.004).min(1.0) * (-t / 0.050).exp();
                let attack_noise = (-t / 0.018).exp();
                noise_lp += noise_alpha * (rng.bipolar() - noise_lp);
                let tone = phase.sin() * 0.78 + (phase * 2.0).sin() * 0.14 + (phase * 0.5).sin() * 0.08;
                let s = tone * env + noise_lp * attack_noise * 0.55;
                out.push(fade_and_quantize(s * gain, i, n, 0.012));
            }
        }
        SoundKind::Stretch => {
            // Gentle upward glide, like a soft rubbery pull.
            let f0 = rng.range(165.0, 205.0);
            let f1 = rng.range(285.0, 345.0);
            let vib_hz = rng.range(10.0, 14.0);
            let vib_depth = rng.range(0.004, 0.008);
            for i in 0..n {
                let t = i as f64 * inv_sr;
                let u = (t / 0.16).min(1.0);
                let f = f0 + (f1 - f0) * (0.5 - 0.5 * (u * std::f64::consts::PI).cos());
                let vibrato = 1.0 + vib_depth * (std::f64::consts::TAU * vib_hz * t).sin();
                phase += std::f64::consts::TAU * f * vibrato * inv_sr;
                let env = (t / 0.016).min(1.0) * (-t / 0.090).exp();
                let breath = (phase * 0.5).sin() * 0.08;
                let s = (phase.sin() * 0.72 + (phase * 2.0).sin() * 0.10 + breath) * env;
                out.push(fade_and_quantize(s * gain, i, n, 0.018));
            }
        }
        SoundKind::Impact => {
            // Feathery thump: a low, quick pitch drop plus a whisper of noise.
            let f0 = rng.range(118.0, 148.0);
            let f1 = rng.range(58.0, 72.0);
            let drop = rng.range(0.028, 0.045);
            let noise_alpha = 0.10;
            let mut thump_phase = 0.0f64;
            for i in 0..n {
                let t = i as f64 * inv_sr;
                let f = f1 + (f0 - f1) * (-t / drop).exp();
                thump_phase += std::f64::consts::TAU * f * inv_sr;
                let env = (t / 0.004).min(1.0) * (-t / 0.048).exp();
                noise_lp2 += noise_alpha * (rng.bipolar() - noise_lp2);
                let noise_env = (t / 0.002).min(1.0) * (-t / 0.020).exp();
                let body = thump_phase.sin() * 0.95 + (thump_phase * 2.0).sin() * 0.06;
                let s = body * env + noise_lp2 * noise_env * 0.50;
                out.push(fade_and_quantize(s * gain, i, n, 0.016));
            }
            let _ = &mut phase;
        }
    }
    out
}

fn fade_and_quantize(sample: f64, i: usize, n: usize, release_secs: f64) -> i16 {
    let remaining = (n - 1 - i) as f64 / SAMPLE_RATE as f64;
    let release = if remaining < release_secs { remaining / release_secs } else { 1.0 };
    let attack = (i as f64 / (0.0025 * SAMPLE_RATE as f64)).min(1.0);
    let s = (sample * release * attack).clamp(-0.95, 0.95);
    (s * i16::MAX as f64) as i16
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn synthesis_is_short_quiet_and_bounded() {
        let mut rng = Rng::new(42);
        for kind in [SoundKind::Squish, SoundKind::Stretch, SoundKind::Impact] {
            let samples = synthesize(kind, 1.0, 0.8, &mut rng);
            assert!(samples.len() >= 5000 && samples.len() <= 13000, "{kind:?} len {}", samples.len());
            let peak = samples.iter().map(|s| s.unsigned_abs() as i32).max().unwrap_or(0);
            // Quiet by design: peak stays well below a quarter of full scale.
            assert!(peak > 500, "{kind:?} peak too quiet: {peak}");
            assert!(peak < 8000, "{kind:?} peak too loud: {peak}");
            // Fades in and out to zero to avoid clicks.
            assert_eq!(samples[0], 0);
            assert!(samples[samples.len() - 1].abs() <= 2);
        }
    }

    #[test]
    fn synthesis_varies_between_plays() {
        let mut rng = Rng::new(7);
        let a = synthesize(SoundKind::Impact, 0.8, 0.6, &mut rng);
        let b = synthesize(SoundKind::Impact, 0.8, 0.6, &mut rng);
        assert_ne!(a, b, "random pitch/jitter should prevent robotic repeats");
    }
}
