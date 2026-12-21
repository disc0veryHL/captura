// Embeds the app icon and version info into captura.exe (Explorer, taskbar pin, shortcuts).
fn main() {
    #[cfg(windows)]
    {
        let mut res = winresource::WindowsResource::new();
        res.set_icon("../../src-tauri/icons/icon.ico");
        res.set("ProductName", "Captura").set("FileDescription", "Captura").set("LegalCopyright", "MIT License");
        if let Err(e) = res.compile() { println!("cargo:warning=icon not embedded: {e}"); }
    }
}
