#![windows_subsystem = "windows"]

mod host;
use host::{DesktopHost, Strategy};
use std::{cell::OnceCell, rc::Rc};
use windows::{
    Win32::{
        Foundation::*,
        Graphics::Gdi::*,
        System::LibraryLoader::GetModuleHandleW,
        UI::{HiDpi::*, WindowsAndMessaging::*},
    },
    core::*,
};

const CLASS: PCWSTR = w!("DesktopTiles.Phase0");
const TITLE: PCWSTR = w!("DesktopTiles · 桌面集成验证");
thread_local! {
    // The message loop owns the only long-lived strong reference. A callback may
    // re-enter through SetWindowPos, so no outstanding mutable UI borrow is allowed.
    static HOST:OnceCell<std::rc::Weak<DesktopHost>>=const{OnceCell::new()};
}
struct Window(HWND);
impl Drop for Window {
    fn drop(&mut self) {
        // SAFETY: the UI owns the popup, and tears down its event hook first.
        unsafe {
            if IsWindow(Some(self.0)).as_bool() {
                let _ = DestroyWindow(self.0);
            }
        }
    }
}
struct Paint(HWND, PAINTSTRUCT);
impl Drop for Paint {
    fn drop(&mut self) {
        // SAFETY: each successful BeginPaint is matched, including early errors.
        unsafe {
            let _ = EndPaint(self.0, &self.1);
        }
    }
}
struct Font(HFONT);
impl Drop for Font {
    fn drop(&mut self) {
        // SAFETY: this is a caller-created font, deselected before destruction.
        unsafe {
            let _ = DeleteObject(self.0.into());
        }
    }
}
struct Selected(HDC, HGDIOBJ);
impl Drop for Selected {
    fn drop(&mut self) {
        // SAFETY: restore the original borrowed object into the same live DC.
        unsafe {
            SelectObject(self.0, self.1);
        }
    }
}

fn scale(n: i32, dpi: u32) -> i32 {
    (n * dpi as i32 + 48) / 96
}
fn rgb(v: u32) -> COLORREF {
    COLORREF((v & 0xff00) | ((v & 255) << 16) | ((v >> 16) & 255))
}
fn err() -> Error {
    Error::new(E_FAIL, "GDI drawing failed")
}
fn text_line(
    dc: HDC,
    rect: RECT,
    label: &str,
    size: i32,
    weight: FONT_WEIGHT,
    color: u32,
) -> Result<()> {
    let mut buf: Vec<_> = label.encode_utf16().collect();
    // SAFETY: scoped selection guard drops before the owned font and before EndPaint.
    // The mutable slice and rectangle are valid for DrawTextW only.
    unsafe {
        let font = Font(CreateFontW(
            -size,
            0,
            0,
            0,
            weight.0 as i32,
            0,
            0,
            0,
            DEFAULT_CHARSET,
            OUT_DEFAULT_PRECIS,
            CLIP_DEFAULT_PRECIS,
            CLEARTYPE_QUALITY,
            0,
            w!("Segoe UI"),
        ));
        if font.0.is_invalid() {
            return Err(err());
        }
        let previous = SelectObject(dc, font.0.into());
        if previous.is_invalid() {
            return Err(err());
        }
        let _selected = Selected(dc, previous);
        let mut r = rect;
        if SetTextColor(dc, rgb(color)).0 == CLR_INVALID
            || DrawTextW(
                dc,
                &mut buf,
                &mut r,
                DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX,
            ) == 0
        {
            return Err(err());
        }
    }
    Ok(())
}
fn paint(h: HWND, mode: Strategy) -> Result<()> {
    let mut ps = PAINTSTRUCT::default();
    // SAFETY: the temporary DC belongs to this paint transaction. Borrow Windows'
    // DC_BRUSH for solid fills, never delete it or the system-owned cursor.
    unsafe {
        let dc = BeginPaint(h, &mut ps);
        if dc.is_invalid() {
            return Err(err());
        }
        let _paint = Paint(h, ps);
        let dpi = GetDpiForWindow(h).max(96);
        let r = |x, y, w, h| RECT {
            left: scale(x, dpi),
            top: scale(y, dpi),
            right: scale(x + w, dpi),
            bottom: scale(y + h, dpi),
        };
        let brush = GetStockObject(DC_BRUSH);
        if brush.is_invalid() || SetBkMode(dc, TRANSPARENT) == 0 {
            return Err(err());
        }
        let fill = |rect: RECT, v| -> Result<()> {
            if SetDCBrushColor(dc, rgb(v)).0 == CLR_INVALID
                || FillRect(dc, &rect, HBRUSH(brush.0)) == 0
            {
                return Err(err());
            }
            Ok(())
        };
        let mut client = RECT::default();
        GetClientRect(h, &mut client)?;
        fill(client, 0xbacbd9)?;
        fill(
            RECT {
                left: 1,
                top: 1,
                right: client.right - 1,
                bottom: client.bottom - 1,
            },
            0xf5f9fc,
        )?;
        for (x, y, c) in [
            (20, 21, 0x0867a6),
            (31, 21, 0x64afbd),
            (20, 32, 0x64afbd),
            (31, 32, 0x0867a6),
        ] {
            fill(r(x, y, 9, 9), c)?;
        }
        text_line(
            dc,
            r(51, 13, 176, 34),
            "DesktopTiles",
            scale(17, dpi),
            FW_SEMIBOLD,
            0x15334e,
        )?;
        let mode = match mode {
            Strategy::Anchor => "ANCHOR",
            Strategy::Bottom => "BOTTOM",
        };
        text_line(
            dc,
            r(238, 16, 80, 28),
            mode,
            scale(11, dpi),
            FW_SEMIBOLD,
            0x14658a,
        )?;
        fill(r(20, 58, 280, 1), 0xd4e2eb)?;
        text_line(
            dc,
            r(20, 65, 280, 32),
            "拖动卡片移动    ·    右键退出",
            scale(13, dpi),
            FW_NORMAL,
            0x46617a,
        )?;
    }
    Ok(())
}

fn handle(h: HWND, m: u32, w: WPARAM) -> Result<Option<LRESULT>> {
    let host = HOST.with(|slot| slot.get().and_then(std::rc::Weak::upgrade));
    if let Some(host) = &host
        && host.handle(m, w)?
    {
        return Ok(Some(LRESULT(0)));
    }
    Ok(Some(match m {
        WM_NCHITTEST => LRESULT(HTCAPTION as isize),
        WM_MOUSEACTIVATE => LRESULT(MA_NOACTIVATE as isize),
        WM_ERASEBKGND => LRESULT(1),
        WM_PAINT => {
            paint(h, host.as_ref().map_or(Strategy::Anchor, |s| s.strategy()))?;
            LRESULT(0)
        }
        WM_CLOSE | WM_NCRBUTTONUP | WM_RBUTTONUP | WM_DESTROY => {
            // SAFETY: exits only the UI loop. Its guards release the hook and window.
            unsafe { PostQuitMessage(0) }
            LRESULT(0)
        }
        _ => return Ok(None),
    }))
}
unsafe extern "system" fn procedure(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    match std::panic::catch_unwind(|| handle(h, m, w)) {
        Ok(Ok(Some(r))) => r,
        Ok(Ok(None)) => {
            // SAFETY: forward original values unchanged for caption drag and default behavior.
            unsafe { DefWindowProcW(h, m, w, l) }
        }
        _ => {
            // SAFETY: avoid unwinding into user32. RAII cleanup occurs outside the callback.
            unsafe { PostQuitMessage(1) }
            LRESULT(0)
        }
    }
}
fn run() -> Result<()> {
    let mode = if std::env::args_os().skip(1).any(|arg| arg == "--bottom") {
        Strategy::Bottom
    } else {
        Strategy::Anchor
    };
    // SAFETY: set process awareness before creating any HWND. The class name and
    // callback are static. Only the new top-level window is owned by the UI.
    let window = unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_SYSTEM_AWARE);
        let dpi = GetDpiForSystem().max(96);
        let class = WNDCLASSW {
            lpszClassName: CLASS,
            lpfnWndProc: Some(procedure),
            hInstance: GetModuleHandleW(None)?.into(),
            hCursor: LoadCursorW(None, IDC_ARROW)?,
            ..Default::default()
        };
        if RegisterClassW(&class) == 0 {
            return Err(Error::from_thread());
        }
        let width = scale(320, dpi);
        let x = ((GetSystemMetrics(SM_CXSCREEN) - width) / 2).max(0);
        let y = (GetSystemMetrics(SM_CYSCREEN) / 3).max(0);
        Window(CreateWindowExW(
            WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
            CLASS,
            TITLE,
            WS_POPUP,
            x,
            y,
            width,
            scale(106, dpi),
            None,
            None,
            Some(class.hInstance),
            None,
        )?)
    };
    let host = Rc::new(DesktopHost::attach(window.0, mode)?);
    HOST.with(|slot| slot.set(Rc::downgrade(&host)))
        .map_err(|_| Error::from(E_UNEXPECTED))?;
    host.show()?;
    let mut msg = MSG::default();
    // SAFETY: only dispatch messages written by GetMessageW on successful retrieval.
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
fn main() {
    if let Err(e) = run() {
        let message: Vec<u16> = format!("DesktopHost 启动或运行失败\n{e}\0")
            .encode_utf16()
            .collect();
        // SAFETY: synchronous message box borrows the terminated local string.
        unsafe {
            MessageBoxW(None, PCWSTR(message.as_ptr()), TITLE, MB_ICONERROR | MB_OK);
        }
        std::process::exit(1);
    }
}
