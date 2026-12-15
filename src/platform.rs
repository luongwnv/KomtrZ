use egui::Color32;

#[derive(Clone, Copy, Default)]
pub struct NativeWindow(#[allow(dead_code)] isize);

impl NativeWindow {
    pub fn from_handle(h: &impl raw_window_handle::HasWindowHandle) -> Self {
        #[cfg(windows)]
        if let Ok(w) = h.window_handle()
            && let raw_window_handle::RawWindowHandle::Win32(w) = w.as_raw()
        {
            return Self(w.hwnd.get());
        }
        let _ = h;
        Self(0)
    }

    #[cfg(windows)]
    pub fn apply_chrome(&self, dark: bool, caption: Color32, text: Color32) {
        use windows::Win32::Foundation::HWND;
        use windows::Win32::Graphics::Dwm::{
            DWMWA_BORDER_COLOR, DWMWA_CAPTION_COLOR, DWMWA_TEXT_COLOR, DWMWA_USE_IMMERSIVE_DARK_MODE, DWMWA_WINDOW_CORNER_PREFERENCE,
            DWMWCP_DONOTROUND, DwmSetWindowAttribute,
        };
        if self.0 == 0 {
            return;
        }
        let hwnd = HWND(self.0 as *mut core::ffi::c_void);
        let colorref = |c: Color32| c.r() as u32 | (c.g() as u32) << 8 | (c.b() as u32) << 16;
        let set = |attr, value: u32| unsafe {
            let _ = DwmSetWindowAttribute(hwnd, attr, (&value as *const u32).cast(), 4);
        };
        set(DWMWA_USE_IMMERSIVE_DARK_MODE, dark as u32);
        set(DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_DONOTROUND.0 as u32);
        set(DWMWA_BORDER_COLOR, 0xFFFF_FFFE);
        set(DWMWA_CAPTION_COLOR, colorref(caption));
        set(DWMWA_TEXT_COLOR, colorref(text));
    }

    #[cfg(not(windows))]
    pub fn apply_chrome(&self, _dark: bool, _caption: Color32, _text: Color32) {}
}
