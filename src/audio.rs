use std::f32::consts::PI;
use std::fs::File;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use rodio::source::SeekError;
use rodio::{ChannelCount, Decoder, DeviceSinkBuilder, MixerDeviceSink, Player, SampleRate, Source};

pub const EQ_BANDS: usize = 10;
pub const EQ_FREQS: [f32; EQ_BANDS] = [
    31.0, 62.0, 125.0, 250.0, 500.0, 1000.0, 2000.0, 4000.0, 8000.0, 16000.0,
];
pub const FFT_SIZE: usize = 2048;

/// State shared between the UI thread and the audio thread.
pub struct Shared {
    gains_db: [AtomicU32; EQ_BANDS],
    preamp_db: AtomicU32,
    pub eq_enabled: AtomicBool,
    /// Latest mono samples for the spectrum analyser.
    pub scope: Mutex<Vec<f32>>,
    pub sample_rate: AtomicU32,
    /// Playback speed (f32 bits), read live by the time stretcher.
    pub speed: AtomicU32,
    /// Current position in the source, in frames (written by the time stretcher).
    pub pos_frames: AtomicU64,
}

impl Shared {
    pub fn new() -> Arc<Self> {
        Arc::new(Self {
            gains_db: std::array::from_fn(|_| AtomicU32::new(0f32.to_bits())),
            preamp_db: AtomicU32::new(0f32.to_bits()),
            eq_enabled: AtomicBool::new(true),
            scope: Mutex::new(Vec::with_capacity(FFT_SIZE * 2)),
            sample_rate: AtomicU32::new(44100),
            speed: AtomicU32::new(1.0f32.to_bits()),
            pos_frames: AtomicU64::new(0),
        })
    }
    pub fn set_gain(&self, band: usize, db: f32) {
        self.gains_db[band].store(db.to_bits(), Ordering::Relaxed);
    }
    pub fn gain(&self, band: usize) -> f32 {
        f32::from_bits(self.gains_db[band].load(Ordering::Relaxed))
    }
    pub fn set_preamp(&self, db: f32) {
        self.preamp_db.store(db.to_bits(), Ordering::Relaxed);
    }
    pub fn preamp(&self) -> f32 {
        f32::from_bits(self.preamp_db.load(Ordering::Relaxed))
    }
}

#[derive(Clone, Copy, Default)]
struct Biquad {
    b0: f32,
    b1: f32,
    b2: f32,
    a1: f32,
    a2: f32,
    z1: f32,
    z2: f32,
}

impl Biquad {
    fn peaking(freq: f32, gain_db: f32, q: f32, sr: f32) -> Self {
        let a = 10f32.powf(gain_db / 40.0);
        let w0 = 2.0 * PI * (freq / sr).min(0.49);
        let alpha = w0.sin() / (2.0 * q);
        let cos = w0.cos();
        let a0 = 1.0 + alpha / a;
        Self {
            b0: (1.0 + alpha * a) / a0,
            b1: (-2.0 * cos) / a0,
            b2: (1.0 - alpha * a) / a0,
            a1: (-2.0 * cos) / a0,
            a2: (1.0 - alpha / a) / a0,
            z1: 0.0,
            z2: 0.0,
        }
    }
    #[inline]
    fn process(&mut self, x: f32) -> f32 {
        let y = self.b0 * x + self.z1;
        self.z1 = self.b1 * x - self.a1 * y + self.z2;
        self.z2 = self.b2 * x - self.a2 * y;
        y
    }
    fn set_coeffs(&mut self, o: &Biquad) {
        self.b0 = o.b0;
        self.b1 = o.b1;
        self.b2 = o.b2;
        self.a1 = o.a1;
        self.a2 = o.a2;
    }
}

/// Wraps a source: applies the 10-band equaliser and feeds the visualiser.
pub struct EqSource<S: Source> {
    inner: S,
    shared: Arc<Shared>,
    channels: usize,
    sr: f32,
    filters: Vec<[Biquad; EQ_BANDS]>, // per channel
    preamp: f32,
    ch_idx: usize,
    frame_acc: f32,
    counter: usize,
    chunk: Vec<f32>,
}

impl<S: Source> EqSource<S> {
    pub fn new(inner: S, shared: Arc<Shared>) -> Self {
        let channels = inner.channels().get() as usize;
        let sr = inner.sample_rate().get() as f32;
        shared.sample_rate.store(sr as u32, Ordering::Relaxed);
        let mut s = Self {
            inner,
            shared,
            channels,
            sr,
            filters: vec![[Biquad::default(); EQ_BANDS]; channels],
            preamp: 1.0,
            ch_idx: 0,
            frame_acc: 0.0,
            counter: 0,
            chunk: Vec::with_capacity(512),
        };
        s.update_coeffs(true);
        s
    }

    fn update_coeffs(&mut self, reset: bool) {
        let on = self.shared.eq_enabled.load(Ordering::Relaxed);
        for b in 0..EQ_BANDS {
            let g = if on { self.shared.gain(b) } else { 0.0 };
            let c = Biquad::peaking(EQ_FREQS[b], g, 1.41, self.sr);
            for ch in 0..self.channels {
                if reset {
                    self.filters[ch][b] = c;
                } else {
                    self.filters[ch][b].set_coeffs(&c);
                }
            }
        }
        let pre = if on { self.shared.preamp() } else { 0.0 };
        self.preamp = 10f32.powf(pre / 20.0);
    }
}

impl<S: Source> Iterator for EqSource<S> {
    type Item = f32;

    fn next(&mut self) -> Option<f32> {
        let x = self.inner.next()?;
        if self.counter % 1024 == 0 {
            self.update_coeffs(false);
        }
        self.counter = self.counter.wrapping_add(1);

        let mut y = x * self.preamp;
        for f in self.filters[self.ch_idx].iter_mut() {
            y = f.process(y);
        }
        let y = y.clamp(-1.0, 1.0);

        // Tap a mono mix for the analyser.
        self.frame_acc += y;
        self.ch_idx += 1;
        if self.ch_idx >= self.channels {
            self.chunk.push(self.frame_acc / self.channels as f32);
            self.frame_acc = 0.0;
            self.ch_idx = 0;
            if self.chunk.len() >= 512 {
                if let Ok(mut scope) = self.shared.scope.try_lock() {
                    scope.extend_from_slice(&self.chunk);
                    let len = scope.len();
                    if len > FFT_SIZE {
                        scope.drain(0..len - FFT_SIZE);
                    }
                }
                self.chunk.clear();
            }
        }
        Some(y)
    }

    fn size_hint(&self) -> (usize, Option<usize>) {
        self.inner.size_hint()
    }
}

impl<S: Source> Source for EqSource<S> {
    fn current_span_len(&self) -> Option<usize> {
        self.inner.current_span_len()
    }
    fn channels(&self) -> ChannelCount {
        self.inner.channels()
    }
    fn sample_rate(&self) -> SampleRate {
        self.inner.sample_rate()
    }
    fn total_duration(&self) -> Option<Duration> {
        self.inner.total_duration()
    }
    fn try_seek(&mut self, pos: Duration) -> Result<(), SeekError> {
        for ch in self.filters.iter_mut() {
            for f in ch.iter_mut() {
                f.z1 = 0.0;
                f.z2 = 0.0;
            }
        }
        self.ch_idx = 0;
        self.frame_acc = 0.0;
        self.inner.try_seek(pos)
    }
}

/// Owns the output device and the currently playing track.
pub struct Engine {
    sink: MixerDeviceSink,
    player: Option<Player>,
    pub shared: Arc<Shared>,
    volume: f32,
    /// Position offset used when seeking is not supported natively.
    started: bool,
    /// Set by the audio backend when the output stream died and must be rebuilt.
    broken: Arc<AtomicBool>,
    current: Option<PathBuf>,
    /// Track + position + paused state to restore once the output device is back.
    pending: Option<(PathBuf, Duration, bool)>,
    last_recover: Option<Instant>,
}

/// Opens the default output device; stream errors raise `broken` instead of only being printed.
fn open_sink(broken: &Arc<AtomicBool>) -> Result<MixerDeviceSink, String> {
    let flag = broken.clone();
    DeviceSinkBuilder::from_default_device()
        .map_err(|e| e.to_string())
        .and_then(|b| {
            b.with_error_callback(move |e| {
                eprintln!("audio stream error: {e}");
                flag.store(true, Ordering::Relaxed);
            })
            .open_stream()
            .map_err(|e| e.to_string())
        })
        .or_else(|e| DeviceSinkBuilder::open_default_sink().map_err(|_| e))
}

impl Engine {
    pub fn new() -> Result<Self, String> {
        let broken = Arc::new(AtomicBool::new(false));
        let sink = open_sink(&broken)?;
        Ok(Self {
            sink,
            broken,
            current: None,
            pending: None,
            last_recover: None,
            player: None,
            shared: Shared::new(),
            volume: 1.0,
            started: false,
        })
    }

    pub fn load(&mut self, path: &Path) -> Result<(), String> {
        self.stop();
        let file = File::open(path).map_err(|e| e.to_string())?;
        let decoder = Decoder::try_from(file).map_err(|e| e.to_string())?;
        let stretched = crate::stretch::Stretch::new(decoder, self.shared.clone());
        let source = EqSource::new(stretched, self.shared.clone());
        let player = Player::connect_new(self.sink.mixer());
        player.set_volume(self.volume);
        player.append(source);
        self.player = Some(player);
        self.started = true;
        self.current = Some(path.to_path_buf());
        Ok(())
    }

    pub fn stop(&mut self) {
        if let Some(p) = self.player.take() {
            p.stop();
        }
        self.started = false;
        self.current = None;
        if let Ok(mut s) = self.shared.scope.lock() {
            s.clear();
        }
    }

    pub fn pause(&self) {
        if let Some(p) = &self.player {
            p.pause();
        }
    }
    pub fn resume(&self) {
        if let Some(p) = &self.player {
            p.play();
        }
    }
    pub fn is_paused(&self) -> bool {
        self.player.as_ref().map_or(false, |p| p.is_paused())
    }
    pub fn is_active(&self) -> bool {
        self.player.is_some()
    }
    /// True when a loaded track has played to the end.
    pub fn is_finished(&self) -> bool {
        self.started && self.player.as_ref().map_or(false, |p| p.empty())
    }
    pub fn position(&self) -> Duration {
        if self.player.is_none() {
            return Duration::ZERO;
        }
        let sr = self.shared.sample_rate.load(Ordering::Relaxed).max(1) as f64;
        Duration::from_secs_f64(self.shared.pos_frames.load(Ordering::Relaxed) as f64 / sr)
    }
    pub fn seek(&self, pos: Duration) {
        if let Some(p) = &self.player {
            let _ = p.try_seek(pos);
        }
    }
    /// Call regularly: if the output stream broke, reopens the device and resumes the track.
    pub fn poll_recover(&mut self) {
        if !self.broken.load(Ordering::Relaxed) && self.pending.is_none() {
            return;
        }
        if self.last_recover.is_some_and(|t| t.elapsed() < Duration::from_secs(2)) {
            return;
        }
        self.last_recover = Some(Instant::now());
        if self.pending.is_none() {
            if let Some(path) = self.current.clone() {
                self.pending = Some((path, self.position(), self.is_paused()));
            }
        }
        self.stop();
        self.broken.store(false, Ordering::Relaxed);
        match open_sink(&self.broken) {
            Ok(sink) => self.sink = sink,
            Err(_) => {
                self.broken.store(true, Ordering::Relaxed); // try again shortly
                return;
            }
        }
        if let Some((path, pos, paused)) = self.pending.take() {
            if self.load(&path).is_ok() {
                self.seek(pos);
                if paused {
                    self.pause();
                }
            }
        }
    }

    pub fn set_speed(&self, v: f32) {
        self.shared.speed.store(v.to_bits(), Ordering::Relaxed);
    }
    pub fn set_volume(&mut self, v: f32) {
        self.volume = v;
        if let Some(p) = &self.player {
            p.set_volume(v);
        }
    }
}
