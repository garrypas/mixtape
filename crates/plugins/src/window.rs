//! A plain native window for a plugin's editor: an `NSWindow` on macOS, a Win32 window on
//! Windows. It floats above the app, like Logic's plugin windows. Closing it only hides it;
//! the owner notices ([`Window::is_open`]) and drops it, which destroys it.

use std::ffi::c_void;

#[cfg(target_os = "macos")]
pub use mac::Window;
#[cfg(windows)]
pub use win::Window;

/// Something that resizes a window's content area from a plugin callback (main thread).
pub type Resizer = Box<dyn Fn(i32, i32) + Send>;

#[cfg(target_os = "macos")]
mod mac {
    use super::*;
    use objc2::rc::Retained;
    use objc2::{MainThreadMarker, MainThreadOnly};
    use objc2_app_kit::{
        NSBackingStoreType, NSFloatingWindowLevel, NSView, NSWindow, NSWindowStyleMask,
    };
    use objc2_foundation::{NSPoint, NSRect, NSSize, NSString};

    pub struct Window {
        window: Retained<NSWindow>,
    }

    impl Window {
        /// A window whose content area is `w` × `h` points. Main thread only.
        pub fn new(title: &str, w: f64, h: f64, resizable: bool) -> Option<Window> {
            let mtm = MainThreadMarker::new()?;
            let mut style = NSWindowStyleMask::Titled
                | NSWindowStyleMask::Closable
                | NSWindowStyleMask::Miniaturizable;
            if resizable {
                style |= NSWindowStyleMask::Resizable;
            }
            let rect = NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(w, h));
            let window = unsafe {
                NSWindow::initWithContentRect_styleMask_backing_defer(
                    NSWindow::alloc(mtm),
                    rect,
                    style,
                    NSBackingStoreType::Buffered,
                    false,
                )
            };
            unsafe { window.setReleasedWhenClosed(false) };
            window.setTitle(&NSString::from_str(title));
            window.setLevel(NSFloatingWindowLevel);
            window.center();
            window.makeKeyAndOrderFront(None);
            Some(Window { window })
        }

        /// The content view (`NSView*`), to attach a plugin's view to.
        pub fn handle(&self) -> *mut c_void {
            self.content_view().map_or(std::ptr::null_mut(), |v| {
                Retained::as_ptr(&v) as *mut c_void
            })
        }

        pub fn content_view(&self) -> Option<Retained<NSView>> {
            self.window.contentView()
        }

        pub fn set_content_size(&self, w: f64, h: f64) {
            self.window.setContentSize(NSSize::new(w, h));
        }

        pub fn content_size(&self) -> (f64, f64) {
            self.content_view().map_or((0.0, 0.0), |v| {
                let s = v.frame().size;
                (s.width, s.height)
            })
        }

        /// For a plugin's frame: resizes this window (which must outlive its use).
        pub fn resizer(&self) -> Resizer {
            let ptr = Retained::as_ptr(&self.window) as usize;
            Box::new(move |w, h| {
                // Called by the plugin on the main thread while the window exists.
                let window = unsafe { &*(ptr as *const NSWindow) };
                window.setContentSize(NSSize::new(w as f64, h as f64));
            })
        }

        pub fn is_open(&self) -> bool {
            self.window.isVisible()
        }

        pub fn bring_to_front(&self) {
            self.window.makeKeyAndOrderFront(None);
        }
    }

    impl Drop for Window {
        fn drop(&mut self) {
            self.window.close();
        }
    }
}

#[cfg(windows)]
mod win {
    use super::*;
    use std::sync::Once;
    use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM};
    use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::GetActiveWindow;
    use windows_sys::Win32::UI::WindowsAndMessaging::*;

    const CLASS: &str = "MixtapePluginWindow";

    fn wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(std::iter::once(0)).collect()
    }

    unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
        if msg == WM_CLOSE {
            // Hide: the owner sees it's closed and destroys it.
            unsafe { ShowWindow(hwnd, SW_HIDE) };
            return 0;
        }
        unsafe { DefWindowProcW(hwnd, msg, w, l) }
    }

    fn register() {
        static ONCE: Once = Once::new();
        ONCE.call_once(|| unsafe {
            let class = wide(CLASS);
            let wc = WNDCLASSW {
                style: CS_HREDRAW | CS_VREDRAW,
                lpfnWndProc: Some(wndproc),
                hInstance: GetModuleHandleW(std::ptr::null()),
                hCursor: LoadCursorW(std::ptr::null_mut(), IDC_ARROW),
                lpszClassName: class.as_ptr(),
                ..std::mem::zeroed()
            };
            RegisterClassW(&wc);
            // The class name must outlive the registration.
            std::mem::forget(class);
        });
    }

    fn style(resizable: bool) -> u32 {
        let mut s = WS_CAPTION | WS_SYSMENU | WS_MINIMIZEBOX | WS_CLIPCHILDREN;
        if resizable {
            s |= WS_THICKFRAME | WS_MAXIMIZEBOX;
        }
        s
    }

    /// Outer window size for a content area of `w` × `h`.
    fn outer(w: i32, h: i32, style: u32) -> (i32, i32) {
        let mut r = RECT {
            left: 0,
            top: 0,
            right: w,
            bottom: h,
        };
        unsafe { AdjustWindowRectEx(&mut r, style, 0, 0) };
        (r.right - r.left, r.bottom - r.top)
    }

    pub struct Window {
        hwnd: HWND,
        style: u32,
    }

    impl Window {
        /// A window whose content area is `w` × `h` pixels, owned by the app's main window
        /// (so it stays above it).
        pub fn new(title: &str, w: f64, h: f64, resizable: bool) -> Option<Window> {
            register();
            let style = style(resizable);
            let (ow, oh) = outer(w as i32, h as i32, style);
            let class = wide(CLASS);
            let title = wide(title);
            let hwnd = unsafe {
                CreateWindowExW(
                    0,
                    class.as_ptr(),
                    title.as_ptr(),
                    style,
                    CW_USEDEFAULT,
                    CW_USEDEFAULT,
                    ow,
                    oh,
                    main_window(),
                    std::ptr::null_mut(),
                    GetModuleHandleW(std::ptr::null()),
                    std::ptr::null(),
                )
            };
            if hwnd.is_null() {
                return None;
            }
            unsafe {
                ShowWindow(hwnd, SW_SHOW);
            }
            Some(Window { hwnd, style })
        }

        pub fn handle(&self) -> *mut c_void {
            self.hwnd as *mut c_void
        }

        pub fn set_content_size(&self, w: f64, h: f64) {
            set_size(self.hwnd, self.style, w as i32, h as i32);
        }

        pub fn content_size(&self) -> (f64, f64) {
            let mut r: RECT = unsafe { std::mem::zeroed() };
            unsafe { GetClientRect(self.hwnd, &mut r) };
            ((r.right - r.left) as f64, (r.bottom - r.top) as f64)
        }

        pub fn resizer(&self) -> Resizer {
            let (hwnd, style) = (self.hwnd as usize, self.style);
            Box::new(move |w, h| set_size(hwnd as HWND, style, w, h))
        }

        pub fn is_open(&self) -> bool {
            unsafe { IsWindowVisible(self.hwnd) != 0 }
        }

        pub fn bring_to_front(&self) {
            unsafe {
                ShowWindow(self.hwnd, SW_SHOWNORMAL);
                SetForegroundWindow(self.hwnd);
            }
        }
    }

    fn set_size(hwnd: HWND, style: u32, w: i32, h: i32) {
        let (ow, oh) = outer(w, h, style);
        unsafe {
            SetWindowPos(
                hwnd,
                std::ptr::null_mut(),
                0,
                0,
                ow,
                oh,
                SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE,
            );
        }
    }

    /// The app's own top-level window (the active one on this thread when a plugin window is
    /// opened, which is the main window since the click came from there).
    fn main_window() -> HWND {
        unsafe { GetActiveWindow() }
    }

    impl Drop for Window {
        fn drop(&mut self) {
            unsafe { DestroyWindow(self.hwnd) };
        }
    }
}
