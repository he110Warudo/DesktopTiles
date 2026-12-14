//! Native, owner-modal title editor. No child controls on the layered card.
use std::cell::Cell;
use windows::{
    Win32::{Foundation::*, UI::WindowsAndMessaging::*},
    core::*,
};

const NAME: i32 = 100;
thread_local! {
    static ANSWER:Cell<Option<String>>=const{Cell::new(None)};
}
fn string(words: &mut Vec<u16>, text: &str) {
    words.extend(text.encode_utf16());
    words.push(0);
}
// Standard DLGTEMPLATE followed by DWORD-aligned DLGITEMTEMPLATE records.
// The final Vec<u32> provides alignment independent of the allocator.
fn template(file: bool) -> Vec<u32> {
    let controls = [
        (
            0x82,
            101,
            10,
            8,
            200,
            12,
            0,
            if file {
                "输入完整文件名（含扩展名）"
            } else {
                "留空可恢复文件夹名称"
            },
        ),
        (
            0x81,
            NAME as u16,
            10,
            23,
            200,
            16,
            (WS_BORDER | WS_TABSTOP).0 | ES_AUTOHSCROLL as u32,
            "",
        ),
        (
            0x80,
            1,
            101,
            51,
            52,
            17,
            WS_TABSTOP.0 | BS_DEFPUSHBUTTON as u32,
            "确定",
        ),
        (0x80, 2, 158, 51, 52, 17, WS_TABSTOP.0, "取消"),
    ];
    build(if file { "重命名" } else { "卡片名称" }, 220, 80, &controls)
}

pub type Control<'a> = (u16, u16, u16, u16, u16, u16, u32, &'a str);
pub fn build(caption: &str, width: u16, height: u16, controls: &[Control<'_>]) -> Vec<u32> {
    let style =
        (WS_POPUP | WS_CAPTION | WS_SYSMENU).0 | (DS_MODALFRAME | DS_SETFONT | DS_CENTER) as u32;
    let mut words = vec![
        style as u16,
        (style >> 16) as u16,
        0,
        0,
        controls.len() as u16,
        0,
        0,
        width,
        height,
        0,
        0,
    ];
    string(&mut words, caption);
    words.push(9);
    string(&mut words, "Segoe UI");
    // Predefined classes 0x80 button, 0x81 edit, 0x82 static.
    for &(class, id, x, y, w, h, extra, text) in controls {
        if words.len() % 2 != 0 {
            words.push(0)
        }
        let flags = (WS_CHILD | WS_VISIBLE).0 | extra;
        words.extend([
            flags as u16,
            (flags >> 16) as u16,
            0,
            0,
            x,
            y,
            w,
            h,
            id,
            0xffff,
            class,
        ]);
        string(&mut words, text);
        words.push(0);
    }
    words.push(0);
    words
        .chunks_exact(2)
        .map(|p| p[0] as u32 | ((p[1] as u32) << 16))
        .collect()
}
unsafe extern "system" fn dialog(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> isize {
    // SAFETY: User32 owns the dialog and controls. Strings are copied synchronously.
    // No pointers from messages are dereferenced. Only the UI thread reads ANSWER.
    std::panic::catch_unwind(|| unsafe {
        match m {
            WM_INITDIALOG => {
                let initial = ANSWER.take().unwrap_or_default();
                let text: Vec<_> = initial.encode_utf16().chain([0]).collect();
                if SetDlgItemTextW(h, NAME, PCWSTR(text.as_ptr())).is_err() {
                    let _ = EndDialog(h, -1);
                    return 0;
                }
                SendDlgItemMessageW(
                    h,
                    NAME,
                    0x00C5,
                    WPARAM(if l.0 == 1 { 255 } else { 80 }),
                    LPARAM(0),
                ); // EM_SETLIMITTEXT
                1
            }
            WM_COMMAND if w.0 as u16 == 1 => {
                let mut buf = [0u16; 256];
                let n = GetDlgItemTextW(h, NAME, &mut buf) as usize;
                ANSWER.set(Some(String::from_utf16_lossy(&buf[..n])));
                let _ = EndDialog(h, 1);
                1
            }
            WM_CLOSE | WM_COMMAND if m == WM_CLOSE || w.0 as u16 == 2 => {
                let _ = EndDialog(h, 2);
                1
            }
            _ => 0,
        }
    })
    .unwrap_or(0)
}
pub fn edit(owner: HWND, initial: String) -> Result<Option<String>> {
    Ok(input(owner, initial, false)?.map(|s| s.trim().to_owned()))
}
pub fn rename(owner: HWND, initial: String) -> Result<Option<String>> {
    input(owner, initial, true)
}
fn input(owner: HWND, initial: String, file: bool) -> Result<Option<String>> {
    let data = template(file);
    ANSWER.set(Some(initial));
    // SAFETY: aligned, self-contained template lives through the entire modal
    // call. Only one editor is allowed on the UI thread at a time.
    let code = unsafe {
        DialogBoxIndirectParamW(
            None,
            data.as_ptr().cast(),
            Some(owner),
            Some(dialog),
            LPARAM(file as isize),
        )
    };
    let value = ANSWER.take();
    match code {
        1 => Ok(value),
        2 => Ok(None),
        _ => Err(Error::from(E_FAIL)),
    }
}
