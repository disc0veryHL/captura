//! Small Windows glue: cursor position, monitor under the cursor.

use captura_core::capture::Grab;

/// Cursor in virtual-screen physical pixels.
pub fn cursor_pos() -> Option<(i32, i32)> {
    #[cfg(windows)]
    unsafe {
        use windows_sys::Win32::Foundation::POINT;
        use windows_sys::Win32::UI::WindowsAndMessaging::GetCursorPos;
        let mut p = POINT { x: 0, y: 0 };
        if GetCursorPos(&mut p) != 0 { return Some((p.x, p.y)); }
    }
    None
}

/// Capture of the monitor under the cursor.
pub fn grab_under_cursor() -> Option<Grab> {
    let (x, y) = cursor_pos().unwrap_or((0, 0));
    captura_core::capture::grab_at(x, y)
}
