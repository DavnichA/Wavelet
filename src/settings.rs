//! Persistent user settings (`<config dir>/wavelet/settings.conf`, plain `key=value` lines).

use std::path::PathBuf;

use crate::i18n::Lang;

/// How the playback range (progress bar) is drawn.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum SeekStyle {
    Line,
    Waveform,
}

impl SeekStyle {
    pub fn code(self) -> &'static str {
        match self {
            SeekStyle::Line => "line",
            SeekStyle::Waveform => "waveform",
        }
    }
    pub fn from_code(s: &str) -> Option<SeekStyle> {
        match s {
            "line" => Some(SeekStyle::Line),
            "waveform" | "wave" => Some(SeekStyle::Waveform),
            _ => None,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Settings {
    /// `None` = follow the system language.
    pub language: Option<Lang>,
    pub seek_style: SeekStyle,
    /// Playback speed, 1.0 = normal.
    pub speed: f32,
    /// 0.0..=1.0; 0.0 = muted.
    pub volume: f32,
}

impl Default for Settings {
    fn default() -> Self {
        Self { language: None, seek_style: SeekStyle::Line, speed: 1.0, volume: 1.0 }
    }
}

impl Settings {
    /// `WAVELET_CONFIG_DIR` overrides the folder (portable mode, tests).
    pub fn path() -> Option<PathBuf> {
        if let Some(dir) = std::env::var_os("WAVELET_CONFIG_DIR") {
            return Some(PathBuf::from(dir).join("settings.conf"));
        }
        dirs::config_dir().map(|d| d.join("wavelet").join("settings.conf"))
    }

    pub fn load() -> Settings {
        Self::path()
            .and_then(|p| std::fs::read_to_string(p).ok())
            .map(|t| Self::parse(&t))
            .unwrap_or_default()
    }

    /// Writes the file; returns false if it could not be written.
    pub fn save(&self) -> bool {
        let Some(path) = Self::path() else { return false };
        if let Some(dir) = path.parent() {
            if std::fs::create_dir_all(dir).is_err() {
                return false;
            }
        }
        std::fs::write(path, self.serialize()).is_ok()
    }

    /// Unknown keys (e.g. from older versions) are ignored.
    pub fn parse(text: &str) -> Settings {
        let mut s = Settings::default();
        for line in text.lines() {
            let Some((k, v)) = line.trim().split_once('=') else { continue };
            match k.trim() {
                "language" => s.language = Lang::from_code(v.trim()),
                "seek_style" => {
                    if let Some(st) = SeekStyle::from_code(v.trim()) {
                        s.seek_style = st;
                    }
                }
                "speed" => {
                    if let Ok(v) = v.trim().parse::<f32>() {
                        if (0.25..=4.0).contains(&v) {
                            s.speed = v;
                        }
                    }
                }
                "volume" => {
                    if let Ok(v) = v.trim().parse::<f32>() {
                        if (0.0..=1.0).contains(&v) {
                            s.volume = v;
                        }
                    }
                }
                _ => {}
            }
        }
        s
    }

    pub fn serialize(&self) -> String {
        format!(
            "language={}\nseek_style={}\nspeed={}\nvolume={}\n",
            self.language.map_or("auto", |l| l.code()),
            self.seek_style.code(),
            self.speed,
            self.volume
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip() {
        for lang in [None, Some(Lang::Uk), Some(Lang::Zh)] {
            for seek_style in [SeekStyle::Line, SeekStyle::Waveform] {
                for speed in [1.0f32, 1.5, 0.75] {
                    let s = Settings { language: lang, seek_style, speed, volume: 0.35 };
                    assert_eq!(Settings::parse(&s.serialize()), s);
                }
                let s = Settings { language: lang, seek_style, speed: 1.0, volume: 0.0 };
                assert_eq!(Settings::parse(&s.serialize()), s);
            }
        }
    }

    #[test]
    fn tolerant_parsing() {
        assert_eq!(Settings::parse("garbage\nlanguage=xx\n"), Settings::default());
        assert_eq!(Settings::parse("language = de \n").language, Some(Lang::De));
        // old files had playlist_menu=...; it must be ignored, and defaults stay
        let s = Settings::parse("language=auto\nplaylist_menu=1\n");
        assert_eq!(s, Settings::default());
        assert_eq!(s.seek_style, SeekStyle::Line);
        // files written before the volume was saved start at full volume
        assert_eq!(s.volume, 1.0);
    }
}
