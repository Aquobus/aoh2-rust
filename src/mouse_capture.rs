//! Win32: получать движение и отпускание кнопки за пределами окна при перетаскивании.
use std::ffi::c_void;
type Hwnd = *mut c_void;

#[link(name = "user32")]
extern "system" {
    fn GetActiveWindow() -> Hwnd;
    fn GetCapture() -> Hwnd;
    fn SetCapture(window: Hwnd) -> Hwnd;
    fn ReleaseCapture() -> i32;
}

pub struct Capture(Hwnd);

impl Capture {
    pub fn begin() -> Option<Self> {
        // SAFETY: вызов на потоке окна. Передаём только HWND активного окна этого потока.
        unsafe {
            let window = GetActiveWindow();
            if window.is_null() || !GetCapture().is_null() {
                return None;
            }
            SetCapture(window);
            (GetCapture() == window).then(|| Self(window))
        }
    }

    pub fn active() -> bool {
        // SAFETY: запросы состояния текущего потока без разыменования HWND.
        unsafe {
            let window = GetActiveWindow();
            !window.is_null() && GetCapture() == window
        }
    }
}

impl Drop for Capture {
    fn drop(&mut self) {
        // SAFETY: освобождаем захват только если он всё ещё у нашего окна.
        unsafe {
            if GetCapture() == self.0 {
                ReleaseCapture();
            }
        }
    }
}
