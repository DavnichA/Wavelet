//! The playlist library: saved playlists live as `.m3u8` files in `<config>/wavelet/playlists/`.

use std::path::{Path, PathBuf};

pub struct Entry {
    pub name: String,
    pub path: PathBuf,
    pub count: usize,
}

pub fn dir() -> Option<PathBuf> {
    let base = match std::env::var_os("WAVELET_CONFIG_DIR") {
        Some(d) => PathBuf::from(d),
        None => dirs::config_dir()?.join("wavelet"),
    };
    Some(base.join("playlists"))
}

pub fn ensure_dir() -> Option<PathBuf> {
    let d = dir()?;
    std::fs::create_dir_all(&d).ok()?;
    Some(d)
}

pub fn contains(path: &Path) -> bool {
    match (dir(), path.parent()) {
        (Some(d), Some(p)) => p == d,
        _ => false,
    }
}

fn count_tracks(path: &Path) -> usize {
    std::fs::read_to_string(path)
        .map(|t| t.lines().filter(|l| !l.trim().is_empty() && !l.trim_start().starts_with('#')).count())
        .unwrap_or(0)
}

/// Saved playlists, most recently modified first.
pub fn list() -> Vec<Entry> {
    let Some(d) = dir() else { return Vec::new() };
    let Ok(rd) = std::fs::read_dir(d) else { return Vec::new() };
    let mut v: Vec<(std::time::SystemTime, Entry)> = rd
        .flatten()
        .filter(|e| crate::meta::is_playlist(&e.path()))
        .map(|e| {
            let path = e.path();
            let mtime = e.metadata().and_then(|m| m.modified()).unwrap_or(std::time::UNIX_EPOCH);
            let name = path.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
            let count = count_tracks(&path);
            (mtime, Entry { name, path, count })
        })
        .collect();
    v.sort_by(|a, b| b.0.cmp(&a.0));
    v.into_iter().map(|(_, e)| e).collect()
}

/// A path in the library for `name` that does not overwrite anything ("name 2", "name 3", …).
pub fn unique_path(name: &str) -> Option<PathBuf> {
    let d = ensure_dir()?;
    let clean: String = name.chars().map(|c| if "/\\:*?\"<>|".contains(c) { '_' } else { c }).collect();
    let clean = if clean.trim().is_empty() { "playlist".to_string() } else { clean.trim().to_string() };
    let mut p = d.join(format!("{clean}.m3u8"));
    let mut n = 2;
    while p.exists() {
        p = d.join(format!("{clean} {n}.m3u8"));
        n += 1;
    }
    Some(p)
}

/// Removes a playlist file, only if it is inside the library folder.
pub fn delete(path: &Path) -> bool {
    contains(path) && std::fs::remove_file(path).is_ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn library_flow() {
        let t = std::env::temp_dir().join(format!("wavelet-lib-test-{}", std::process::id()));
        // SAFETY: only this test touches the variable.
        unsafe { std::env::set_var("WAVELET_CONFIG_DIR", &t) };
        let p = unique_path("My: list").unwrap();
        assert!(p.ends_with("My_ list.m3u8"));
        std::fs::write(&p, "#EXTM3U\n#EXTINF:1,a\n/x/a.mp3\n/x/b.mp3\n").unwrap();
        assert_eq!(unique_path("My: list").unwrap().file_name().unwrap(), "My_ list 2.m3u8");
        let l = list();
        assert_eq!(l.len(), 1);
        assert_eq!((l[0].name.as_str(), l[0].count), ("My_ list", 2));
        assert!(contains(&p));
        assert!(!delete(&t.join("elsewhere.m3u8")));
        assert!(delete(&p));
        assert!(list().is_empty());
        let _ = std::fs::remove_dir_all(&t);
    }
}
