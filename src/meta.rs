use std::path::{Path, PathBuf};
use std::time::Duration;

use lofty::file::{AudioFile, TaggedFileExt};
use lofty::tag::{Accessor, ItemKey};

use crate::i18n::K;

#[derive(Clone)]
pub struct Track {
    pub path: PathBuf,
    pub title: String,
    pub artist: String,
    pub album: String,
    pub duration: Duration,
}

pub const EXTENSIONS: &[&str] = &["mp3", "flac", "ogg", "wav", "m4a", "aac", "mp4"];

pub fn is_audio(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .map_or(false, |e| EXTENSIONS.contains(&e.to_lowercase().as_str()))
}

pub fn read_track(path: &Path) -> Track {
    let fallback = path
        .file_stem()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_default();
    let mut t = Track {
        path: path.to_path_buf(),
        title: fallback,
        artist: String::new(),
        album: String::new(),
        duration: Duration::ZERO,
    };
    if let Ok(f) = lofty::read_from_path(path) {
        t.duration = f.properties().duration();
        if let Some(tag) = f.primary_tag().or_else(|| f.first_tag()) {
            if let Some(v) = tag.title() {
                if !v.trim().is_empty() {
                    t.title = v.to_string();
                }
            }
            if let Some(v) = tag.artist() {
                t.artist = v.to_string();
            }
            if let Some(v) = tag.album() {
                t.album = v.to_string();
            }
        }
    }
    t
}

/// Raw embedded cover bytes (front cover preferred), or a cover.jpg/png next to the file.
pub fn read_cover(path: &Path) -> Option<Vec<u8>> {
    if let Ok(f) = lofty::read_from_path(path) {
        if let Some(tag) = f.primary_tag().or_else(|| f.first_tag()) {
            let pics = tag.pictures();
            let pic = pics
                .iter()
                .find(|p| p.pic_type() == lofty::picture::PictureType::CoverFront)
                .or_else(|| pics.first());
            if let Some(p) = pic {
                return Some(p.data().to_vec());
            }
        }
    }
    let dir = path.parent()?;
    for name in ["cover", "folder", "front", "album", "Cover", "Folder"] {
        for ext in ["jpg", "jpeg", "png"] {
            let p = dir.join(format!("{name}.{ext}"));
            if p.exists() {
                return std::fs::read(p).ok();
            }
        }
    }
    None
}

pub fn collect_audio(path: &Path, out: &mut Vec<PathBuf>) {
    if path.is_dir() {
        let mut entries: Vec<_> = std::fs::read_dir(path)
            .map(|r| r.filter_map(|e| e.ok().map(|e| e.path())).collect())
            .unwrap_or_default();
        entries.sort();
        for e in entries {
            collect_audio(&e, out);
        }
    } else if is_audio(path) {
        out.push(path.to_path_buf());
    }
}

// ───────────────────────── playlists (m3u / m3u8) ─────────────────────────

pub fn is_playlist(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .map_or(false, |e| matches!(e.to_lowercase().as_str(), "m3u" | "m3u8"))
}

/// Paths listed in an m3u/m3u8 file (relative entries are resolved against its folder).
pub fn load_playlist(path: &Path) -> Result<Vec<PathBuf>, String> {
    let text = std::fs::read_to_string(path).map_err(|e| e.to_string())?;
    let dir = path.parent().map(Path::to_path_buf).unwrap_or_default();
    Ok(text
        .lines()
        .map(str::trim)
        .map(|l| l.trim_start_matches('\u{feff}'))
        .filter(|l| !l.is_empty() && !l.starts_with('#'))
        .map(|l| {
            let p = PathBuf::from(l);
            if p.is_absolute() { p } else { dir.join(p) }
        })
        .collect())
}

pub fn save_playlist(path: &Path, tracks: &[Track]) -> Result<(), String> {
    let mut out = String::from("#EXTM3U\n");
    for t in tracks {
        let name = if t.artist.is_empty() {
            t.title.clone()
        } else {
            format!("{} - {}", t.artist, t.title)
        };
        out.push_str(&format!("#EXTINF:{},{}\n", t.duration.as_secs(), name));
        out.push_str(&t.path.to_string_lossy());
        out.push('\n');
    }
    std::fs::write(path, out).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn playlist_roundtrip() {
        let dir = std::env::temp_dir().join("wavelet_pl_test");
        let _ = std::fs::create_dir_all(&dir);
        let t = Track {
            path: dir.join("a b.mp3"),
            title: "Тест".into(),
            artist: "Артист".into(),
            album: String::new(),
            duration: Duration::from_secs(61),
        };
        let pl = dir.join("x.m3u8");
        save_playlist(&pl, &[t.clone()]).unwrap();
        assert_eq!(load_playlist(&pl).unwrap(), vec![t.path.clone()]);
        std::fs::write(&pl, "#EXTM3U\nrel/song.flac\n").unwrap();
        assert_eq!(load_playlist(&pl).unwrap(), vec![dir.join("rel/song.flac")]);
    }
}

// ───────────────────────── full track information ─────────────────────────

/// Everything known about a file: label + value rows (empty values are left out).
pub fn read_info(path: &Path) -> Vec<(K, String)> {
    let mut rows: Vec<(K, String)> = Vec::new();
    let mut add = |k: K, v: String| {
        if !v.trim().is_empty() {
            rows.push((k, v));
        }
    };
    let tagged = lofty::read_from_path(path).ok();
    if let Some(f) = &tagged {
        if let Some(tag) = f.primary_tag().or_else(|| f.first_tag()) {
            add(K::InfoTitle, tag.title().map(|v| v.to_string()).unwrap_or_default());
            add(K::InfoArtist, tag.artist().map(|v| v.to_string()).unwrap_or_default());
            add(K::InfoAlbum, tag.album().map(|v| v.to_string()).unwrap_or_default());
            add(K::InfoAlbumArtist, tag.get_string(ItemKey::AlbumArtist).unwrap_or("").to_string());
            add(K::InfoGenre, tag.genre().map(|v| v.to_string()).unwrap_or_default());
            add(K::InfoYear, tag.date().map(|d| d.year.to_string()).unwrap_or_default());
            let num = |n: Option<u32>, total: Option<u32>| match (n, total) {
                (Some(n), Some(t)) => format!("{n} / {t}"),
                (Some(n), None) => n.to_string(),
                _ => String::new(),
            };
            add(K::InfoTrackNo, num(tag.track(), tag.track_total()));
            add(K::InfoDisc, num(tag.disk(), tag.disk_total()));
            add(K::InfoComposer, tag.get_string(ItemKey::Composer).unwrap_or("").to_string());
            add(K::InfoComment, tag.comment().map(|v| v.to_string()).unwrap_or_default());
        }
        let p = f.properties();
        let d = p.duration().as_secs();
        add(K::InfoDuration, format!("{}:{:02}", d / 60, d % 60));
        let ext = path.extension().map(|e| e.to_string_lossy().to_uppercase()).unwrap_or_default();
        add(K::InfoFormat, ext);
        if let Some(b) = p.audio_bitrate().or(p.overall_bitrate()) {
            add(K::InfoBitrate, format!("{b} kbps"));
        }
        if let Some(sr) = p.sample_rate() {
            add(K::InfoSampleRate, format!("{:.1} kHz", sr as f32 / 1000.0));
        }
        if let Some(c) = p.channels() {
            add(
                K::InfoChannels,
                match c {
                    1 => "Mono".to_string(),
                    2 => "Stereo".to_string(),
                    n => format!("{n}"),
                },
            );
        }
        if let Some(b) = p.bit_depth() {
            add(K::InfoBitDepth, format!("{b} bit"));
        }
    }
    if let Ok(md) = std::fs::metadata(path) {
        let b = md.len() as f64;
        add(
            K::InfoFileSize,
            if b >= 1_048_576.0 { format!("{:.1} MB", b / 1_048_576.0) } else { format!("{:.0} KB", b / 1024.0) },
        );
    }
    if let Some(img) = read_cover(path).and_then(|b| image::load_from_memory(&b).ok()) {
        add(K::InfoCover, format!("{} × {}", img.width(), img.height()));
    }
    add(K::InfoPath, path.display().to_string());
    rows
}
