//! Win32 desktop host and Direct2D rendering for DesktopTiles.
#[cfg(feature = "portal")]
pub mod cache;
#[cfg(feature = "renderer")]
pub mod frame;
mod host;
#[cfg(feature = "renderer")]
pub mod renderer;
pub use host::{DesktopHost, Strategy};
use windows::{
    Win32::{Foundation::*, System::LibraryLoader::GetModuleHandleW, UI::WindowsAndMessaging::*},
    core::*,
};

/// One owned independent popup. Drop the host and rendering resources before the window.
pub struct Window(HWND);
impl Window {
    pub fn handle(&self) -> HWND {
        self.0
    }

    /// # Safety
    /// Class and title must be valid static UTF-16 strings. The procedure must be
    /// a permanent WNDPROC which catches panics and handles reentrant creation.
    pub unsafe fn create(
        class_name: PCWSTR,
        title: PCWSTR,
        procedure: WNDPROC,
        bounds: RECT,
        extra: WINDOW_EX_STYLE,
        style: WNDCLASS_STYLES,
    ) -> Result<Self> {
        // SAFETY: static callback and class as required by the caller. User32 retains
        // the stock cursor. No window state is passed through a borrowed pointer.
        unsafe {
            let class = WNDCLASSW {
                style,
                lpszClassName: class_name,
                lpfnWndProc: procedure,
                hInstance: GetModuleHandleW(None)?.into(),
                hCursor: LoadCursorW(None, IDC_ARROW)?,
                ..Default::default()
            };
            if RegisterClassW(&class) == 0 {
                let err = GetLastError();
                let mut existing = WNDCLASSW::default();
                if err != ERROR_CLASS_ALREADY_EXISTS {
                    return Err(Error::from(err));
                }
                GetClassInfoW(Some(class.hInstance), class_name, &mut existing)?;
                if existing.lpfnWndProc.map(|f| f as usize) != procedure.map(|f| f as usize)
                    || existing.style != style
                {
                    return Err(Error::from(E_UNEXPECTED));
                }
            }
            Ok(Self(CreateWindowExW(
                WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | extra,
                class_name,
                title,
                WS_POPUP,
                bounds.left,
                bounds.top,
                bounds.right - bounds.left,
                bounds.bottom - bounds.top,
                None,
                None,
                Some(class.hInstance),
                None,
            )?))
        }
    }
}
impl Drop for Window {
    fn drop(&mut self) {
        // SAFETY: created on this UI thread. A system teardown may already have destroyed it.
        unsafe {
            if IsWindow(Some(self.0)).as_bool() {
                let _ = DestroyWindow(self.0);
            }
        }
    }
}
pub fn message_loop() -> Result<()> {
    let mut msg = MSG::default();
    // SAFETY: dispatch only messages populated by successful GetMessageW calls.
    unsafe {
        loop {
            match GetMessageW(&mut msg, None, 0, 0).0 {
                -1 => return Err(Error::from_thread()),
                0 if msg.wParam.0 == 0 => return Ok(()),
                0 => return Err(Error::from(E_FAIL)),
                _ => {
                    let _ = TranslateMessage(&msg);
                    DispatchMessageW(&msg);
                }
            }
        }
    }
}
