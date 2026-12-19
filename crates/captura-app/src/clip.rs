//! Clipboard, toast notifications and "start with Windows".

use image::RgbaImage;

pub fn copy_image(img: &RgbaImage) -> bool {
    let Ok(mut cb) = arboard::Clipboard::new() else { return false };
    cb.set_image(arboard::ImageData { width: img.width() as usize, height: img.height() as usize, bytes: std::borrow::Cow::Borrowed(img.as_raw()) }).is_ok()
}

pub fn copy_text(s: &str) -> bool { arboard::Clipboard::new().and_then(|mut c| c.set_text(s.to_string())).is_ok() }

pub fn notify(title: &str, body: &str) {
    #[cfg(windows)]
    { let _ = winrt_notification::Toast::new(winrt_notification::Toast::POWERSHELL_APP_ID).title(title).text1(body).show(); }
    #[cfg(not(windows))]
    { let _ = (title, body); }
}

const RUN_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";

pub fn autostart_enabled() -> bool {
    #[cfg(windows)]
    { return winreg::RegKey::predef(winreg::enums::HKEY_CURRENT_USER).open_subkey(RUN_KEY).and_then(|k| k.get_value::<String, _>("Captura")).is_ok(); }
    #[cfg(not(windows))]
    false
}

pub fn set_autostart(on: bool) {
    #[cfg(windows)]
    if let Ok((k, _)) = winreg::RegKey::predef(winreg::enums::HKEY_CURRENT_USER).create_subkey(RUN_KEY) {
        if on {
            if let Ok(exe) = std::env::current_exe() { let _ = k.set_value("Captura", &format!("\"{}\" --hidden", exe.display())); }
        } else { let _ = k.delete_value("Captura"); }
    }
    #[cfg(not(windows))]
    let _ = on;
}
