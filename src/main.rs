#![cfg_attr(all(target_os = "windows", not(debug_assertions)), windows_subsystem = "windows")]

mod audio;
mod i18n;
mod meta;
mod library;
#[cfg(target_os = "macos")]
mod macos_open;
mod settings;
mod stretch;
mod ui;
mod waveform;

use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use audio::{Engine, EQ_BANDS, FFT_SIZE};
use eframe::egui::{self, Color32, TextureHandle};
use i18n::{Lang, K};
use meta::Track;
use settings::SeekStyle;
use rustfft::num_complex::Complex;
use rustfft::{Fft, FftPlanner};

pub const BARS: usize = 64;

#[derive(Clone, Copy, PartialEq)]
pub enum Repeat {
    Off,
    All,
    One,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum View {
    Playlist,
    Equalizer,
    Settings,
    Library,
    Info,
}

impl View {
    /// State after the user clicks a header icon. `menu` is whether the playlist menu
    /// (toolbar + add/clear buttons) is expanded. The track list itself is never hidden:
    /// - Equalizer / Settings icons open their panel; a second click returns to the list.
    /// - The Playlist icon shows/hides only the playlist menu (from the list view), or
    ///   switches back to the list from another panel.
    pub fn after_click(self, target: View, menu: bool) -> (View, bool) {
        match (self, target) {
            (View::Playlist, View::Playlist) => (View::Playlist, !menu),
            (v, t) if v == t => (View::Playlist, menu),
            (_, t) => (t, menu),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn header_icons() {
        // Settings / Equalizer toggle back to the track list.
        assert_eq!(View::Playlist.after_click(View::Settings, false), (View::Settings, false));
        assert_eq!(View::Settings.after_click(View::Settings, false), (View::Playlist, false));
        assert_eq!(View::Equalizer.after_click(View::Equalizer, true), (View::Playlist, true));
        assert_eq!(View::Equalizer.after_click(View::Settings, false), (View::Settings, false));
        // Playlist icon only toggles the playlist menu; the list stays visible.
        assert_eq!(View::Playlist.after_click(View::Playlist, false), (View::Playlist, true));
        assert_eq!(View::Playlist.after_click(View::Playlist, true), (View::Playlist, false));
        // From another panel it just returns to the list, menu unchanged.
        assert_eq!(View::Settings.after_click(View::Playlist, true), (View::Playlist, true));
        // Library toggles like the other panels.
        assert_eq!(View::Playlist.after_click(View::Library, false), (View::Library, false));
        assert_eq!(View::Library.after_click(View::Library, false), (View::Playlist, false));
    }
}

pub const PRESETS: &[(&str, [f32; EQ_BANDS])] = &[
    ("Flat", [0.0; EQ_BANDS]),
    ("Rock", [5.0, 4.0, 2.0, -1.0, -2.0, 1.0, 3.0, 5.0, 5.0, 5.0]),
    ("Pop", [-1.0, 2.0, 4.0, 5.0, 3.0, 0.0, -1.0, -1.0, 2.0, 3.0]),
    ("Jazz", [3.0, 2.0, 1.0, 2.0, -2.0, -2.0, 0.0, 1.0, 2.0, 3.0]),
    ("Classical", [4.0, 3.0, 2.0, 1.0, -1.0, -1.0, 0.0, 2.0, 3.0, 4.0]),
    ("Bass Boost", [7.0, 6.0, 5.0, 3.0, 1.0, 0.0, 0.0, 0.0, 0.0, 0.0]),
    ("Vocal", [-2.0, -3.0, -2.0, 1.0, 4.0, 4.0, 3.0, 1.0, 0.0, -1.0]),
    ("Treble Boost", [0.0, 0.0, 0.0, 0.0, 0.0, 1.0, 3.0, 5.0, 6.0, 7.0]),
];

pub struct App {
    pub engine: Option<Engine>,
    pub error: Option<String>,
    pub tracks: Vec<Track>,
    pub current: Option<usize>,
    pub shuffle: bool,
    pub repeat: Repeat,
    pub volume: f32,
    /// Volume as last written to the settings file.
    saved_volume: f32,
    /// Playback speed (pitch is preserved).
    pub speed: f32,
    pub lang: Lang,
    pub lang_pref: Option<Lang>,
    pub view: View,
    /// Playlist menu (toolbar + add/clear buttons). Always starts closed.
    pub pl_menu: bool,
    pub seek_style: SeekStyle,
    pub waveform: Option<waveform::Waveform>,
    pub cover: Option<TextureHandle>,
    pub accent: Color32,
    pub seeking: Option<f32>,
    pub bars: [f32; BARS],
    pub peaks: [f32; BARS],
    pub eq_preset: usize,
    pub eq_on: bool,
    pub eq_gains: [f32; EQ_BANDS],
    pub preamp: f32,
    pub playlist_path: Option<PathBuf>,
    pub playlist_name: String,
    pub info: Option<(String, Vec<(K, String)>)>,
    pub library: Vec<library::Entry>,
    /// Library entry awaiting delete confirmation.
    pub lib_confirm: Option<PathBuf>,
    pub viz: bool,
    pub status: Option<(String, Instant)>,
    pub viz_style: usize,
    pub fullscreen: bool,
    fft: Arc<dyn Fft<f32>>,
    window: Vec<f32>,
    rng: u64,
    history: Vec<usize>,
    last_frame: Instant,
}

impl App {
    fn new(cc: &eframe::CreationContext<'_>, initial: Vec<PathBuf>) -> Self {
        #[cfg(target_os = "macos")]
        {
            macos_open::set_repaint(&cc.egui_ctx);
            macos_open::install();
        }
        ui::setup_style(&cc.egui_ctx);
        let saved = settings::Settings::load();
        let lang_pref = saved.language;
        let lang = lang_pref.unwrap_or_else(i18n::system_lang);
        let (engine, error) = match Engine::new() {
            Ok(e) => (Some(e), None),
            Err(e) => (None, Some(format!("{}: {e}", i18n::tr(lang, K::ErrNoDevice)))),
        };
        let fft = FftPlanner::new().plan_fft_forward(FFT_SIZE);
        let window = (0..FFT_SIZE)
            .map(|i| {
                0.5 - 0.5 * (2.0 * std::f32::consts::PI * i as f32 / (FFT_SIZE as f32 - 1.0)).cos()
            })
            .collect();
        let mut app = Self {
            engine,
            error,
            tracks: Vec::new(),
            current: None,
            shuffle: false,
            repeat: Repeat::Off,
            volume: saved.volume,
            saved_volume: saved.volume,
            speed: saved.speed,
            lang,
            lang_pref,
            view: View::Playlist,
            pl_menu: false,
            seek_style: saved.seek_style,
            waveform: None,
            cover: None,
            accent: ui::DEFAULT_ACCENT,
            seeking: None,
            bars: [0.0; BARS],
            peaks: [0.0; BARS],
            eq_preset: 0,
            eq_on: true,
            eq_gains: [0.0; EQ_BANDS],
            preamp: 0.0,
            playlist_path: None,
            playlist_name: String::new(),
            info: None,
            library: library::list(),
            lib_confirm: None,
            viz: false,
            status: None,
            viz_style: 0,
            fullscreen: false,
            fft,
            window,
            rng: std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos() as u64)
                .unwrap_or(0x9E3779B97F4A7C15)
                | 1,
            history: Vec::new(),
            last_frame: Instant::now(),
        };
        if let Some(e) = app.engine.as_mut() {
            e.set_volume(app.volume);
            e.set_speed(app.speed);
        }
        if initial.is_empty() && !app.library.is_empty() {
            // opened from the applications menu: offer the saved playlists
            app.view = View::Library;
        }
        if !initial.is_empty() {
            app.add_paths(&initial);
            if !app.tracks.is_empty() {
                app.play_index(&cc.egui_ctx, 0);
            }
        }
        app
    }

    fn rand_below(&mut self, n: usize) -> usize {
        // xorshift64*
        self.rng ^= self.rng >> 12;
        self.rng ^= self.rng << 25;
        self.rng ^= self.rng >> 27;
        (self.rng.wrapping_mul(0x2545F4914F6CDD1D) >> 33) as usize % n.max(1)
    }

    pub fn add_paths(&mut self, paths: &[PathBuf]) {
        let mut files = Vec::new();
        for p in paths {
            if meta::is_playlist(p) {
                match meta::load_playlist(p) {
                    Ok(list) => {
                        if self.tracks.is_empty() {
                            self.playlist_path = Some(p.clone());
                            self.playlist_name = p
                                .file_stem()
                                .map(|s| s.to_string_lossy().to_string())
                                .unwrap_or_default();
                        }
                        for f in list {
                            meta::collect_audio(&f, &mut files);
                        }
                    }
                    Err(e) => {
                        self.error = Some(format!("{}: {e}", i18n::tr(self.lang, K::ErrOpenPlaylist)))
                    }
                }
            } else {
                meta::collect_audio(p, &mut files);
            }
        }
        for f in files {
            self.tracks.push(meta::read_track(&f));
        }
        self.import_to_library();
    }

    /// Opens the full-information panel for a track in the list.
    pub fn open_info(&mut self, idx: usize) {
        if let Some(t) = self.tracks.get(idx) {
            self.info = Some((t.title.clone(), meta::read_info(&t.path)));
            self.view = View::Info;
        }
    }

    pub fn set_speed(&mut self, v: f32) {
        self.speed = v;
        if let Some(e) = &self.engine {
            e.set_speed(v);
        }
        self.save_settings();
    }

    /// Files handed over by the OS while running (macOS "Open With" / double-click):
    /// they are added to the playlist and the first new track starts playing.
    #[cfg(target_os = "macos")]
    pub fn open_external(&mut self, ctx: &egui::Context, paths: Vec<PathBuf>) {
        let start = self.tracks.len();
        self.add_paths(&paths);
        if self.tracks.len() > start {
            self.view = View::Playlist;
            self.play_index(ctx, start);
        }
    }

    pub fn refresh_library(&mut self) {
        self.library = library::list();
    }

    /// A playlist opened from outside the library is remembered by copying it in.
    fn import_to_library(&mut self) {
        let Some(path) = self.playlist_path.clone() else { return };
        if library::contains(&path) || self.tracks.is_empty() {
            return;
        }
        if let Some(target) = library::unique_path(&self.playlist_name) {
            if meta::save_playlist(&target, &self.tracks).is_ok() {
                self.playlist_path = Some(target);
                self.refresh_library();
            }
        }
    }

    /// Saves into the library (new auto-named playlist, or overwrites the current one).
    pub fn save_to_library(&mut self) {
        let target = match self.playlist_path.clone() {
            Some(p) => Some(p),
            None => {
                let base = i18n::tr(self.lang, K::UntitledPlaylist);
                library::unique_path(base)
            }
        };
        match target {
            Some(p) => self.save_playlist_to(p),
            None => self.error = Some(i18n::tr(self.lang, K::ErrSavePlaylist).to_string()),
        }
    }

    /// Loads a library playlist and starts playing it from the first track.
    pub fn play_library(&mut self, ctx: &egui::Context, path: PathBuf) {
        self.open_playlist(ctx, path);
        self.view = View::Playlist;
        if !self.tracks.is_empty() {
            self.play_index(ctx, 0);
        }
    }

    /// `None` = follow the system language.
    pub fn set_language(&mut self, pref: Option<Lang>) {
        self.lang_pref = pref;
        self.lang = pref.unwrap_or_else(i18n::system_lang);
        self.save_settings();
    }

    pub fn save_settings(&self) {
        let ok = settings::Settings { language: self.lang_pref, seek_style: self.seek_style, speed: self.speed, volume: self.volume }.save();
        if !ok {
            eprintln!("wavelet: could not write settings file");
        }
    }

    pub fn click_header_icon(&mut self, target: View) {
        let (view, menu) = self.view.after_click(target, self.pl_menu);
        if view == View::Library {
            self.refresh_library();
            self.lib_confirm = None;
        }
        self.view = view;
        self.pl_menu = menu;
    }

    pub fn new_playlist(&mut self) {
        self.clear();
        self.playlist_path = None;
        self.playlist_name.clear();
    }

    pub fn open_playlist(&mut self, _ctx: &egui::Context, path: PathBuf) {
        self.new_playlist();
        self.add_paths(&[path]);
        if !self.tracks.is_empty() {
            self.current = Some(0);
            self.status = Some((i18n::tr(self.lang, K::StatusOpened).into(), Instant::now()));
        }
    }

    pub fn save_playlist_to(&mut self, mut path: PathBuf) {
        if path.extension().is_none() {
            path.set_extension("m3u8");
        }
        match meta::save_playlist(&path, &self.tracks) {
            Ok(()) => {
                self.playlist_name = path
                    .file_stem()
                    .map(|s| s.to_string_lossy().to_string())
                    .unwrap_or_default();
                self.playlist_path = Some(path);
                self.refresh_library();
                self.error = None;
                self.status = Some((i18n::tr(self.lang, K::StatusSaved).into(), Instant::now()));
            }
            Err(e) => {
                self.error = Some(format!("{}: {e}", i18n::tr(self.lang, K::ErrSavePlaylist)))
            }
        }
    }

    pub fn play_index(&mut self, ctx: &egui::Context, idx: usize) {
        let Some(track) = self.tracks.get(idx).cloned() else {
            return;
        };
        let Some(engine) = self.engine.as_mut() else {
            return;
        };
        match engine.load(&track.path) {
            Ok(()) => {
                self.error = None;
                if self.current != Some(idx) {
                    if let Some(c) = self.current {
                        self.history.push(c);
                        if self.history.len() > 200 {
                            self.history.remove(0);
                        }
                    }
                }
                self.current = Some(idx);
                self.seeking = None;
                let (tex, accent) = ui::load_cover(ctx, &track.path);
                self.cover = tex;
                self.accent = accent;
                self.start_waveform(ctx);
                ctx.send_viewport_cmd(egui::ViewportCommand::Title(format!(
                    "{} — {}",
                    track.title,
                    if track.artist.is_empty() { "Wavelet" } else { &track.artist }
                )));
            }
            Err(e) => {
                self.error = Some(format!(
                    "{} «{}»: {e}",
                    i18n::tr(self.lang, K::ErrPlay),
                    track.title
                ));
                self.current = Some(idx);
            }
        }
    }

    /// (Re)computes the waveform of the current track if the waveform bar is selected.
    pub fn start_waveform(&mut self, ctx: &egui::Context) {
        self.waveform = None;
        if self.seek_style == SeekStyle::Waveform {
            if let Some(t) = self.current.and_then(|i| self.tracks.get(i)) {
                self.waveform = Some(waveform::Waveform::spawn(t.path.clone(), ctx.clone()));
            }
        }
    }

    pub fn toggle_play(&mut self, ctx: &egui::Context) {
        let active = self.engine.as_ref().map_or(false, |e| e.is_active());
        if !active {
            let idx = self.current.unwrap_or(0);
            self.play_index(ctx, idx);
        } else if let Some(e) = &self.engine {
            if e.is_paused() {
                e.resume();
            } else {
                e.pause();
            }
        }
    }

    pub fn stop(&mut self) {
        if let Some(e) = self.engine.as_mut() {
            e.stop();
        }
    }

    pub fn next(&mut self, ctx: &egui::Context, auto: bool) {
        let n = self.tracks.len();
        if n == 0 {
            return;
        }
        let cur = self.current;
        let target = if auto && self.repeat == Repeat::One {
            cur
        } else if self.shuffle && n > 1 {
            let mut i = self.rand_below(n);
            while Some(i) == cur {
                i = self.rand_below(n);
            }
            Some(i)
        } else {
            match cur {
                Some(c) if c + 1 < n => Some(c + 1),
                Some(_) if self.repeat == Repeat::All || !auto => Some(0),
                Some(_) => None,
                None => Some(0),
            }
        };
        match target {
            Some(i) => self.play_index(ctx, i),
            None => {
                self.stop();
                self.bars = [0.0; BARS];
            }
        }
    }

    pub fn prev(&mut self, ctx: &egui::Context) {
        // Restart the track if we are past the first seconds.
        if let Some(e) = &self.engine {
            if e.position() > Duration::from_secs(3) {
                e.seek(Duration::ZERO);
                return;
            }
        }
        if let Some(i) = self.history.pop() {
            let keep = self.current;
            self.play_index(ctx, i);
            // do not record the "back" jump itself
            if keep.is_some() {
                self.history.pop();
            }
            return;
        }
        let n = self.tracks.len();
        if n == 0 {
            return;
        }
        let i = match self.current {
            Some(c) if c > 0 => c - 1,
            _ => n - 1,
        };
        self.play_index(ctx, i);
    }

    pub fn remove(&mut self, idx: usize) {
        if idx >= self.tracks.len() {
            return;
        }
        self.tracks.remove(idx);
        self.history.retain(|&h| h != idx);
        for h in self.history.iter_mut() {
            if *h > idx {
                *h -= 1;
            }
        }
        match self.current {
            Some(c) if c == idx => {
                self.stop();
                self.current = None;
                self.cover = None;
                self.waveform = None;
                self.accent = ui::DEFAULT_ACCENT;
            }
            Some(c) if c > idx => self.current = Some(c - 1),
            _ => {}
        }
    }

    pub fn clear(&mut self) {
        self.stop();
        self.tracks.clear();
        self.history.clear();
        self.current = None;
        self.cover = None;
        self.waveform = None;
        self.accent = ui::DEFAULT_ACCENT;
        self.bars = [0.0; BARS];
    }

    pub fn apply_eq(&self) {
        if let Some(e) = &self.engine {
            for (i, g) in self.eq_gains.iter().enumerate() {
                e.shared.set_gain(i, *g);
            }
            e.shared.set_preamp(self.preamp);
            e.shared
                .eq_enabled
                .store(self.eq_on, std::sync::atomic::Ordering::Relaxed);
        }
    }

    pub fn is_playing(&self) -> bool {
        self.engine
            .as_ref()
            .map_or(false, |e| e.is_active() && !e.is_paused())
    }

    fn update_spectrum(&mut self, dt: f32) {
        let mut buf: Vec<Complex<f32>> = Vec::new();
        let mut sr = 44100.0;
        if self.is_playing() {
            if let Some(e) = &self.engine {
                sr = e.shared.sample_rate.load(std::sync::atomic::Ordering::Relaxed) as f32;
                if let Ok(scope) = e.shared.scope.lock() {
                    if scope.len() >= FFT_SIZE {
                        buf = scope
                            .iter()
                            .zip(&self.window)
                            .map(|(s, w)| Complex::new(s * w, 0.0))
                            .collect();
                    }
                }
            }
        }
        let mut target = [0.0f32; BARS];
        if !buf.is_empty() {
            self.fft.process(&mut buf);
            let (lo, hi) = (35.0f32, 16000.0f32.min(sr * 0.48));
            let bin_hz = sr / FFT_SIZE as f32;
            for (i, t) in target.iter_mut().enumerate() {
                let f0 = lo * (hi / lo).powf(i as f32 / BARS as f32);
                let f1 = lo * (hi / lo).powf((i + 1) as f32 / BARS as f32);
                let b0 = (f0 / bin_hz).floor() as usize;
                let b1 = ((f1 / bin_hz).ceil() as usize).max(b0 + 1).min(FFT_SIZE / 2);
                let mut m = 0.0f32;
                for c in &buf[b0.min(FFT_SIZE / 2 - 1)..b1] {
                    m = m.max(c.norm());
                }
                let m = m / (FFT_SIZE as f32 / 4.0);
                let db = 20.0 * (m + 1e-7).log10();
                // gentle tilt so highs are visible
                let tilt = 3.0 * (f0 / 1000.0).max(0.05).log2();
                *t = ((db + tilt + 72.0) / 62.0).clamp(0.0, 1.0);
            }
        }
        let fall = (dt * 2.2).min(1.0);
        for i in 0..BARS {
            if target[i] > self.bars[i] {
                self.bars[i] += (target[i] - self.bars[i]) * 0.65;
            } else {
                self.bars[i] = (self.bars[i] - fall * 0.5).max(target[i]).max(0.0);
            }
            if self.bars[i] >= self.peaks[i] {
                self.peaks[i] = self.bars[i];
            } else {
                self.peaks[i] = (self.peaks[i] - dt * 0.45).max(self.bars[i]);
            }
        }
    }
}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        #[cfg(target_os = "macos")]
        {
            let opened = macos_open::take();
            if !opened.is_empty() {
                self.open_external(&ctx, opened);
            }
        }
        let now = Instant::now();
        let dt = now.duration_since(self.last_frame).as_secs_f32().min(0.1);
        self.last_frame = now;

        // Drag & drop files / folders.
        let dropped: Vec<PathBuf> = ctx.input(|i| {
            i.raw
                .dropped_files
                .iter()
                .map(|f| f.path().to_path_buf()).filter(|p| !p.as_os_str().is_empty())
                .collect()
        });
        if !dropped.is_empty() {
            let was_empty = self.tracks.is_empty();
            self.add_paths(&dropped);
            if was_empty && !self.tracks.is_empty() {
                self.play_index(&ctx, 0);
            }
        }

        // Output device changed or went away (headphones, Bluetooth, sample-rate switch…):
        // reopen it and carry on from the same position.
        if let Some(e) = self.engine.as_mut() {
            e.poll_recover();
        }

        // Auto-advance.
        if self.engine.as_ref().map_or(false, |e| e.is_finished()) {
            self.next(&ctx, true);
        }

        self.update_spectrum(dt);

        ui::handle_keys(self, &ctx);
        ui::draw(self, ui);

        // Remember the volume; while the slider is being dragged wait for the release.
        if self.volume != self.saved_volume && !ctx.input(|i| i.pointer.any_down()) {
            self.saved_volume = self.volume;
            self.save_settings();
        }

        if self.is_playing() || self.bars.iter().any(|b| *b > 0.001) {
            ctx.request_repaint_after(Duration::from_millis(16));
        }
    }
}

/// Window / taskbar icon (Windows and Linux; macOS uses the bundle icon).
fn app_icon() -> egui::IconData {
    match image::load_from_memory(include_bytes!("../assets/icon-256.png")) {
        Ok(img) => {
            let rgba = img.to_rgba8();
            egui::IconData { width: rgba.width(), height: rgba.height(), rgba: rgba.into_raw() }
        }
        Err(_) => egui::IconData::default(),
    }
}

fn main() -> eframe::Result<()> {
    #[cfg(target_os = "macos")]
    macos_open::install_at_launch();
    let initial: Vec<PathBuf> = std::env::args().skip(1).map(PathBuf::from).collect();
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("Wavelet")
            .with_inner_size([440.0, 860.0])
            .with_min_inner_size([380.0, 820.0])
            .with_icon(app_icon())
            .with_drag_and_drop(true),
        ..Default::default()
    };
    eframe::run_native(
        "Wavelet",
        options,
        Box::new(|cc| Ok(Box::new(App::new(cc, initial)))),
    )
}
