//! Pitch-preserving time stretching (WSOLA) so books can be played at 1.5×, 2× … without
//! "chipmunk" voices. The speed is read live from `Shared::speed`.

use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::time::Duration;

use rodio::source::SeekError;
use rodio::{ChannelCount, SampleRate, Source};

use crate::audio::Shared;

pub struct Stretch<S: Source> {
    inner: S,
    shared: Arc<Shared>,
    ch: usize,
    sr: u32,
    /// Interleaved input; `buf_start` is the absolute frame index of its first frame.
    buf: Vec<f32>,
    buf_start: usize,
    eof: bool,
    /// Window length, hop (= n/2) and search tolerance, in frames.
    n: usize,
    hs: usize,
    tol: usize,
    win: Vec<f32>,
    tail: Vec<f32>,
    out: Vec<f32>,
    out_pos: usize,
    first: bool,
    finished: bool,
    ana_nom: f64,
    prev_start: usize,
}

impl<S: Source> Stretch<S> {
    pub fn new(inner: S, shared: Arc<Shared>) -> Self {
        let ch = inner.channels().get() as usize;
        let sr = inner.sample_rate().get();
        shared.sample_rate.store(sr, Ordering::Relaxed);
        shared.pos_frames.store(0, Ordering::Relaxed);
        let n = (((sr as f32 * 0.04) as usize) & !1).max(64);
        let hs = n / 2;
        let tol = (sr as f32 * 0.012) as usize;
        let win = (0..n)
            .map(|i| 0.5 - 0.5 * (2.0 * std::f32::consts::PI * i as f32 / n as f32).cos())
            .collect();
        Self {
            inner,
            shared,
            ch,
            sr,
            buf: Vec::new(),
            buf_start: 0,
            eof: false,
            n,
            hs,
            tol,
            win,
            tail: vec![0.0; hs * ch],
            out: Vec::new(),
            out_pos: 0,
            first: true,
            finished: false,
            ana_nom: 0.0,
            prev_start: 0,
        }
    }

    fn buf_end(&self) -> usize {
        self.buf_start + self.buf.len() / self.ch
    }

    /// Pulls input until frames up to `upto` (absolute) are buffered or the input ends.
    fn fill(&mut self, upto: usize) {
        while !self.eof && self.buf_end() < upto {
            for _ in 0..self.ch {
                match self.inner.next() {
                    Some(s) => self.buf.push(s),
                    None => {
                        self.eof = true;
                        // pad a partial frame
                        while self.buf.len() % self.ch != 0 {
                            self.buf.push(0.0);
                        }
                        break;
                    }
                }
            }
        }
    }

    #[inline]
    fn at(&self, abs: usize, c: usize) -> f32 {
        if abs < self.buf_start {
            return 0.0;
        }
        self.buf.get((abs - self.buf_start) * self.ch + c).copied().unwrap_or(0.0)
    }

    #[inline]
    fn mono(&self, abs: usize) -> f32 {
        let mut s = 0.0;
        for c in 0..self.ch {
            s += self.at(abs, c);
        }
        s / self.ch as f32
    }

    fn gen_block(&mut self) {
        let (n, hs, ch) = (self.n, self.hs, self.ch);
        let speed = f32::from_bits(self.shared.speed.load(Ordering::Relaxed)).clamp(0.25, 4.0);
        self.out.clear();
        self.out_pos = 0;

        let c;
        if self.first {
            c = self.ana_nom.round() as usize;
            self.fill(c + n);
            self.first = false;
            if self.eof && c >= self.buf_end() {
                self.finished = true;
                return;
            }
            // Nothing to overlap with yet: emit the first half as it is.
            for i in 0..hs {
                for k in 0..ch {
                    self.out.push(self.at(c + i, k));
                }
            }
        } else {
            let nom = self.ana_nom.round().max(0.0) as usize;
            self.fill(nom + self.tol + n + hs);
            if self.eof && nom >= self.buf_end() {
                // flush the remaining overlap and stop
                self.out = std::mem::take(&mut self.tail);
                self.finished = true;
                return;
            }
            let tol = if (speed - 1.0).abs() < 0.001 { 0 } else { self.tol };
            let base = nom.saturating_sub(tol).max(self.buf_start);
            let cmax = nom + tol;
            // mono copy of the search region
            let m: Vec<f32> = (base..cmax + hs).map(|a| self.mono(a)).collect();
            let r = self.prev_start + hs;
            let refm: Vec<f32> = (0..hs).step_by(4).map(|k| self.mono(r + k)).collect();
            let mut best = (f32::MAX, nom.max(base));
            if tol == 0 {
                best.1 = nom;
            } else {
                for cand in base..=cmax {
                    let off = cand - base;
                    let mut e = 0.0;
                    for (j, rv) in refm.iter().enumerate() {
                        let d = rv - m[off + j * 4];
                        e += d * d;
                        if e >= best.0 {
                            break;
                        }
                    }
                    if e < best.0 {
                        best = (e, cand);
                    }
                }
            }
            c = best.1;
            for i in 0..hs {
                for k in 0..ch {
                    let v = self.tail[i * ch + k] + self.at(c + i, k) * self.win[i];
                    self.out.push(v);
                }
            }
        }

        // new tail = second half of this segment, fading out
        for i in 0..hs {
            for k in 0..ch {
                self.tail[i * ch + k] = self.at(c + hs + i, k) * self.win[hs + i];
            }
        }
        self.prev_start = c;
        self.ana_nom += hs as f64 * speed as f64;
        self.shared.pos_frames.store(c as u64, Ordering::Relaxed);

        // drop input we will never look at again
        let keep_from = c.saturating_sub(2 * self.tol + hs);
        if keep_from > self.buf_start + 8192 {
            let drop_frames = keep_from - self.buf_start;
            self.buf.drain(..drop_frames * ch);
            self.buf_start = keep_from;
        }
    }
}

impl<S: Source> Iterator for Stretch<S> {
    type Item = f32;

    fn next(&mut self) -> Option<f32> {
        if self.out_pos >= self.out.len() {
            if self.finished {
                return None;
            }
            self.gen_block();
            if self.out.is_empty() {
                return None;
            }
        }
        let s = self.out[self.out_pos];
        self.out_pos += 1;
        Some(s)
    }
}

impl<S: Source> Source for Stretch<S> {
    fn current_span_len(&self) -> Option<usize> {
        None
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
        self.inner.try_seek(pos)?;
        let frames = (pos.as_secs_f64() * self.sr as f64) as usize;
        self.buf.clear();
        self.buf_start = frames;
        self.eof = false;
        self.finished = false;
        self.first = true;
        self.ana_nom = frames as f64;
        self.prev_start = frames;
        self.out.clear();
        self.out_pos = 0;
        self.tail.iter_mut().for_each(|v| *v = 0.0);
        self.shared.pos_frames.store(frames as u64, Ordering::Relaxed);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rodio::buffer::SamplesBuffer;
    use std::num::NonZero;

    fn tone(secs: f32, sr: u32) -> SamplesBuffer {
        let n = (secs * sr as f32) as usize;
        let data: Vec<f32> = (0..n)
            .flat_map(|i| {
                let v = (2.0 * std::f32::consts::PI * 440.0 * i as f32 / sr as f32).sin() * 0.5;
                [v, v]
            })
            .collect();
        SamplesBuffer::new(NonZero::new(2).unwrap(), NonZero::new(sr).unwrap(), data)
    }

    fn run(speed: f32) -> Vec<f32> {
        let shared = Shared::new();
        shared.speed.store(speed.to_bits(), Ordering::Relaxed);
        Stretch::new(tone(4.0, 44100), shared).collect()
    }

    #[test]
    fn unity_speed_is_transparent() {
        let out = run(1.0);
        let want = 4 * 44100 * 2;
        assert!((out.len() as i64 - want as i64).abs() < 4 * 882 * 2, "len {}", out.len());
        // the middle is a clean sine of unchanged amplitude
        let peak = out[44100..88200].iter().fold(0.0f32, |a, b| a.max(b.abs()));
        assert!((peak - 0.5).abs() < 0.02, "peak {peak}");
    }

    #[test]
    fn double_speed_halves_length_and_keeps_pitch() {
        let out = run(2.0);
        let secs = out.len() as f32 / 2.0 / 44100.0;
        assert!((secs - 2.0).abs() < 0.15, "secs {secs}");
        // pitch: count rising zero crossings in a 0.5 s slice of the left channel → ~220 for 440 Hz
        let slice: Vec<f32> = out.iter().step_by(2).skip(44100 / 2).take(44100 / 2).cloned().collect();
        let zc = slice.windows(2).filter(|w| w[0] < 0.0 && w[1] >= 0.0).count();
        assert!((zc as i32 - 220).abs() <= 8, "crossings {zc}");
    }
}
