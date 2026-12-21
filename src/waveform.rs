//! Background computation of a track's loudness envelope (for the waveform progress bar).

use std::fs::File;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use rodio::{Decoder, Source};

/// Envelope resolution: windows per second of audio.
const WINDOWS_PER_SEC: usize = 20;

pub struct Waveform {
    /// `None` while the track is still being analysed.
    pub peaks: Arc<Mutex<Option<Vec<f32>>>>,
    cancel: Arc<AtomicBool>,
}

impl Waveform {
    pub fn spawn(path: PathBuf, ctx: eframe::egui::Context) -> Waveform {
        let peaks = Arc::new(Mutex::new(None));
        let cancel = Arc::new(AtomicBool::new(false));
        let (p, c) = (peaks.clone(), cancel.clone());
        std::thread::spawn(move || {
            if let Some(v) = compute(&path, &c) {
                if !c.load(Ordering::Relaxed) {
                    if let Ok(mut g) = p.lock() {
                        *g = Some(v);
                    }
                    ctx.request_repaint();
                }
            }
        });
        Waveform { peaks, cancel }
    }
}

impl Drop for Waveform {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Relaxed);
    }
}

fn compute(path: &Path, cancel: &AtomicBool) -> Option<Vec<f32>> {
    let file = File::open(path).ok()?;
    let dec = Decoder::try_from(file).ok()?;
    let ch = dec.channels().get() as usize;
    let sr = dec.sample_rate().get() as usize;
    let window = (sr / WINDOWS_PER_SEC).max(1) * ch.max(1);

    let mut out = Vec::new();
    let (mut sum_sq, mut n) = (0.0f32, 0usize);
    for s in dec {
        sum_sq += s * s;
        n += 1;
        if n >= window {
            out.push((sum_sq / n as f32).sqrt());
            sum_sq = 0.0;
            n = 0;
            if out.len() % 256 == 0 && cancel.load(Ordering::Relaxed) {
                return None;
            }
        }
    }
    if n > 0 {
        out.push((sum_sq / n as f32).sqrt());
    }
    Some(normalize(out))
}

/// Scale so the loud parts reach ~1.0 (97th percentile), then compress a little.
pub fn normalize(mut v: Vec<f32>) -> Vec<f32> {
    if v.is_empty() {
        return v;
    }
    let mut sorted = v.clone();
    sorted.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    let top = sorted[((sorted.len() - 1) as f32 * 0.97) as usize].max(1e-4);
    for x in v.iter_mut() {
        *x = (*x / top).clamp(0.0, 1.0).powf(0.8);
    }
    v
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalize_range() {
        let v = normalize(vec![0.0, 0.1, 0.2, 0.4, 0.2, 0.1]);
        assert!(v.iter().all(|x| (0.0..=1.0).contains(x)));
        assert!(v.iter().cloned().fold(0.0, f32::max) > 0.95);
        assert_eq!(normalize(vec![]), Vec::<f32>::new());
    }
}
