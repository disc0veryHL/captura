//! One running instance: a lock file held for the process lifetime. A second launch hands its
//! request (a file to open, or "show the library") to the first through small files in the data
//! folder and exits. (shortcut: polling every 250 ms; fine for a handful of launches a day.)

use std::fs::{self, File, OpenOptions};
use std::path::{Path, PathBuf};
use std::sync::mpsc::Sender;
use std::time::Duration;

pub struct Guard { _lock: File }

#[cfg(windows)]
fn open_exclusive(p: &Path) -> std::io::Result<File> {
    use std::os::windows::fs::OpenOptionsExt;
    OpenOptions::new().write(true).create(true).truncate(false).share_mode(0).open(p)
}
#[cfg(not(windows))]
fn open_exclusive(p: &Path) -> std::io::Result<File> { OpenOptions::new().write(true).create(true).truncate(false).open(p) }

/// `Ok(guard)` for the first instance; `Err(())` when another one is running.
pub fn acquire(data_dir: &Path) -> Result<Guard, ()> {
    let _ = fs::create_dir_all(data_dir.join("ipc"));
    open_exclusive(&data_dir.join("instance.lock")).map(|f| Guard { _lock: f }).map_err(|_| ())
}

/// Ask the running instance to open `file` (or the library when `None`).
pub fn send(data_dir: &Path, file: Option<&str>) {
    let dir = data_dir.join("ipc");
    let name = format!("{}-{}.req", std::process::id(), std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0));
    let tmp = dir.join(format!("{name}.tmp"));
    if fs::write(&tmp, file.unwrap_or("")).is_ok() { let _ = fs::rename(&tmp, dir.join(name)); }
}

pub fn listen(data_dir: PathBuf, f: impl Fn(Option<String>) + Send + 'static) {
    let dir = data_dir.join("ipc");
    std::thread::spawn(move || loop {
        if let Ok(rd) = fs::read_dir(&dir) {
            for e in rd.flatten() {
                let p = e.path();
                if p.extension().map(|x| x == "req").unwrap_or(false) {
                    let s = fs::read_to_string(&p).unwrap_or_default();
                    let _ = fs::remove_file(&p);
                    f(Some(s.trim().to_string()).filter(|s| !s.is_empty()));
                }
            }
        }
        std::thread::sleep(Duration::from_millis(250));
    });
}

pub fn forward(tx: Sender<crate::core::Msg>, ctx: eframe::egui::Context) -> impl Fn(Option<String>) + Send + 'static {
    move |f| { let _ = tx.send(crate::core::Msg::Ipc(f)); ctx.request_repaint(); }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn second_instance_is_refused_and_requests_arrive() {
        let d = tempfile::tempdir().unwrap();
        let g = acquire(d.path()).unwrap();
        #[cfg(windows)]
        assert!(acquire(d.path()).is_err());
        send(d.path(), Some(r"C:\a.jpg"));
        let (tx, rx) = std::sync::mpsc::channel();
        let tx = std::sync::Mutex::new(tx);
        listen(d.path().to_path_buf(), move |f| { let _ = tx.lock().unwrap().send(f); });
        assert_eq!(rx.recv_timeout(Duration::from_secs(3)).unwrap().as_deref(), Some(r"C:\a.jpg"));
        drop(g);
    }
}
