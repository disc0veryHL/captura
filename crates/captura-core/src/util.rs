//! Small helpers shared by the core: ids, paths, natural sort, Explorer/trash glue.

use std::cmp::Ordering;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

pub const IMAGE_EXT: &[&str] = &["jpg", "jpeg", "png", "webp", "gif", "bmp", "avif", "jfif"];

pub fn is_image(p: &Path) -> bool {
    p.extension().and_then(|e| e.to_str()).map(|e| IMAGE_EXT.contains(&e.to_ascii_lowercase().as_str())).unwrap_or(false)
}

/// Stable photo id: first 16 hex digits of SHA-1 of the lower-cased path (same as earlier versions).
pub fn id_for(path: &str) -> String {
    let mut h = sha1_smol::Sha1::new();
    h.update(path.to_lowercase().as_bytes());
    h.digest().to_string()[..16].to_string()
}

pub fn new_id() -> String {
    let n = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_nanos();
    id_for(&format!("{n}-{}", std::process::id()))[..12].to_string()
}

pub fn now_ms() -> f64 { SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_millis() as f64).unwrap_or(0.0) }

pub fn mtime_ms(md: &fs::Metadata) -> f64 {
    md.modified().ok().and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_secs() as f64 * 1000.0 + d.subsec_nanos() as f64 / 1e6).unwrap_or(0.0)
}

/// `child` is `root` or lies below it (case-insensitive, like Windows paths).
pub fn inside(child: &str, root: &str) -> bool {
    let sep = std::path::MAIN_SEPARATOR;
    format!("{child}{sep}").to_lowercase().starts_with(&format!("{root}{sep}").to_lowercase())
}

pub fn unique_file(dir: &Path, base: &str, ext: &str) -> PathBuf {
    let mut p = dir.join(format!("{base}{ext}"));
    let mut i = 1;
    while p.exists() { p = dir.join(format!("{base} ({i}){ext}")); i += 1; }
    p
}

/// Show a file selected in Explorer.
pub fn reveal(path: &str) {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        let _ = std::process::Command::new("explorer.exe").raw_arg(format!("/select,\"{path}\"")).spawn();
    }
    #[cfg(not(windows))]
    let _ = path;
}

/// Open a folder in Explorer (created if missing).
pub fn open_folder(p: &Path) {
    let _ = fs::create_dir_all(p);
    let _ = std::process::Command::new("explorer.exe").arg(p).spawn();
}

/// Move an image file to the Recycle Bin. Anything that is not an existing image is refused.
pub fn trash_file(p: &Path) -> bool { is_image(p) && p.exists() && trash::delete(p).is_ok() }

/// "IMG 2" < "IMG 10": compare digit runs by number, the rest case-insensitively.
pub fn natural_cmp(a: &str, b: &str) -> Ordering {
    let (mut ai, mut bi) = (a.chars().peekable(), b.chars().peekable());
    loop {
        match (ai.peek().copied(), bi.peek().copied()) {
            (None, None) => return Ordering::Equal,
            (None, _) => return Ordering::Less,
            (_, None) => return Ordering::Greater,
            (Some(x), Some(y)) if x.is_ascii_digit() && y.is_ascii_digit() => {
                let mut na = String::new();
                while let Some(c) = ai.peek().copied().filter(|c| c.is_ascii_digit()) { na.push(c); ai.next(); }
                let mut nb = String::new();
                while let Some(c) = bi.peek().copied().filter(|c| c.is_ascii_digit()) { nb.push(c); bi.next(); }
                let (na, nb) = (na.trim_start_matches('0'), nb.trim_start_matches('0'));
                let o = na.len().cmp(&nb.len()).then(na.cmp(nb));
                if o != Ordering::Equal { return o; }
            }
            (Some(x), Some(y)) => {
                let o = x.to_lowercase().cmp(y.to_lowercase());
                if o != Ordering::Equal { return o; }
                ai.next();
                bi.next();
            }
        }
    }
}

/// Data folder: `CAPTURA_DATA`, else `%APPDATA%\Captura`; copies a library left by the earlier "Lumen" app.
pub fn default_data_dir() -> PathBuf {
    if let Ok(d) = std::env::var("CAPTURA_DATA") { return PathBuf::from(d); }
    let base = dirs_next::data_dir().unwrap_or_default();
    let dir = base.join("Captura");
    let old = base.join("Lumen");
    if !dir.join("library.json").exists() && old.join("library.json").exists() {
        let _ = fs::create_dir_all(dir.join("thumbs"));
        let _ = fs::copy(old.join("library.json"), dir.join("library.json"));
        if let Ok(rd) = fs::read_dir(old.join("thumbs")) {
            for e in rd.flatten() { let _ = fs::copy(e.path(), dir.join("thumbs").join(e.file_name())); }
        }
    }
    dir
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn natural_order() {
        let mut v = vec!["IMG 10.jpg", "img 2.jpg", "IMG 1.jpg", "IMG 02a.jpg"];
        v.sort_by(|a, b| natural_cmp(a, b));
        assert_eq!(v, ["IMG 1.jpg", "img 2.jpg", "IMG 02a.jpg", "IMG 10.jpg"]);
    }

    #[test]
    fn ids_are_stable_and_case_insensitive() {
        assert_eq!(id_for("C:\\Photos\\A.JPG"), id_for("c:\\photos\\a.jpg"));
        assert_eq!(id_for("x").len(), 16);
    }

    #[test]
    fn inside_matches_whole_components_only() {
        let s = std::path::MAIN_SEPARATOR;
        assert!(inside(&format!("C:{s}Pics{s}a"), &format!("c:{s}pics")));
        assert!(inside(&format!("C:{s}Pics"), &format!("C:{s}Pics")));
        assert!(!inside(&format!("C:{s}Pics2"), &format!("C:{s}Pics")));
    }

    #[test]
    fn unique_file_adds_counter() {
        let d = tempfile::tempdir().unwrap();
        fs::write(d.path().join("a.png"), b"x").unwrap();
        assert_eq!(unique_file(d.path(), "a", ".png"), d.path().join("a (1).png"));
    }
}
