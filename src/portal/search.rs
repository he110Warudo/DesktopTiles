//! Per-card predicates operate on the watcher's immutable sorted snapshot.
use crate::{
    config::Widget,
    model::{Entry, Listing},
    title,
};
use std::{cell::RefCell, path::Path, sync::Arc};
use windows::{
    Win32::{
        Foundation::*,
        UI::{Controls::*, WindowsAndMessaging::*},
    },
    core::*,
};

pub struct Query {
    words: Vec<String>,
    extensions: Vec<String>,
    exclude: Vec<String>,
    folders: bool,
    files: bool,
}
impl Query {
    pub fn parse(input: &str) -> Option<Self> {
        let mut q = Self {
            words: vec![],
            extensions: vec![],
            exclude: vec![],
            folders: false,
            files: false,
        };
        for word in input.to_lowercase().split_whitespace() {
            match word {
                "folder:" => q.folders = true,
                "file:" => q.files = true,
                _ if word.starts_with("ext:") && word.len() > 4 => {
                    q.extensions.extend(
                        word[4..]
                            .split(',')
                            .map(|e| e.trim_start_matches('.'))
                            .filter(|e| !e.is_empty())
                            .map(str::to_owned),
                    );
                }
                _ if word.starts_with('-') && word.len() > 1 => q.exclude.push(word[1..].into()),
                _ => q.words.push(word.into()),
            }
        }
        (!input.trim().is_empty()).then_some(q)
    }
    fn matches(&self, e: &Entry) -> bool {
        (!self.folders || e.folder)
            && (!self.files || !e.folder)
            && (self.extensions.is_empty()
                || (!e.folder
                    && Path::new(&e.folded)
                        .extension()
                        .and_then(|s| s.to_str())
                        .is_some_and(|ext| self.extensions.iter().any(|x| x == ext))))
            && self.words.iter().all(|w| e.folded.contains(w))
            && !self.exclude.iter().any(|w| e.folded.contains(w))
    }
    pub fn apply(&self, base: &Listing) -> Arc<Listing> {
        let order = base
            .order
            .iter()
            .copied()
            .filter(|&i| self.matches(&base.items[i]))
            .collect();
        Arc::new(Listing {
            items: base.items.clone(),
            order,
            skipped: base.skipped,
        })
    }
}

#[derive(Default)]
pub struct Options {
    pub text: String,
    pub palette: u8,
    pub edges: bool,
    pub grid: bool,
}
thread_local! { static OPTIONS:RefCell<Option<Options>>=const{RefCell::new(None)}; }

unsafe extern "system" fn dialog(h: HWND, m: u32, w: WPARAM, _: LPARAM) -> isize {
    // SAFETY: modal UI thread, synchronous calls into dialog-owned controls.
    // Values are moved out of TLS before sending messages. No borrowed pointers escape.
    std::panic::catch_unwind(|| unsafe {
        match m {
            WM_INITDIALOG => {
                let o = OPTIONS.take().unwrap_or_default();
                let text: Vec<_> = o.text.encode_utf16().chain([0]).collect();
                SendDlgItemMessageW(h, 100, 0x00C5, WPARAM(160), LPARAM(0));
                if SetDlgItemTextW(h, 100, PCWSTR(text.as_ptr())).is_err()
                    || CheckRadioButton(h, 10, 12, 10 + i32::from(o.palette)).is_err()
                    || (o.grid && CheckDlgButton(h, 20, BST_CHECKED).is_err())
                    || (o.edges && CheckDlgButton(h, 21, BST_CHECKED).is_err())
                {
                    let _ = EndDialog(h, -1);
                }
                1
            }
            WM_COMMAND if w.0 as u16 == 3 => {
                let _ = SetDlgItemTextW(h, 100, w!(""));
                1
            }
            WM_COMMAND if w.0 as u16 == 1 => {
                let mut buf = [0u16; 161];
                let n = GetDlgItemTextW(h, 100, &mut buf) as usize;
                let o = Options {
                    text: String::from_utf16_lossy(&buf[..n]).trim().to_owned(),
                    palette: (0..=2)
                        .find(|&i| IsDlgButtonChecked(h, 10 + i) == 1)
                        .unwrap_or(0) as u8,
                    grid: IsDlgButtonChecked(h, 20) == 1,
                    edges: IsDlgButtonChecked(h, 21) == 1,
                };
                OPTIONS.replace(Some(o));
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
pub fn show(h: HWND, w: &Widget) -> Result<Option<Options>> {
    let tab = WS_TABSTOP.0;
    let radio = BS_AUTORADIOBUTTON as u32;
    let check = WS_GROUP.0 | tab | BS_AUTOCHECKBOX as u32;
    let data = title::build(
        "卡片选项",
        260,
        182,
        &[
            (0x82, 101, 12, 9, 230, 12, 0, "在当前文件夹中搜索（&F）"),
            (
                0x81,
                100,
                12,
                24,
                187,
                16,
                tab | WS_BORDER.0 | ES_AUTOHSCROLL as u32,
                "",
            ),
            (0x80, 3, 204, 23, 44, 18, tab, "清空(&X)"),
            (
                0x82,
                102,
                12,
                45,
                238,
                24,
                0,
                "示例  项目 ext:pdf,docx -草稿\nfile: 只看文件    folder: 只看文件夹",
            ),
            (0x82, 103, 12, 75, 230, 12, 0, "卡片配色"),
            (
                0x80,
                10,
                12,
                89,
                70,
                14,
                WS_GROUP.0 | radio | tab,
                "海蓝(&B)",
            ),
            (0x80, 11, 90, 89, 70, 14, radio, "松绿(&G)"),
            (0x80, 12, 168, 89, 70, 14, radio, "鸢紫(&V)"),
            (0x80, 20, 12, 114, 115, 16, check, "对齐 16 DIP 网格(&D)"),
            (0x80, 21, 137, 114, 112, 16, check, "吸附屏幕边缘(&E)"),
            (
                0x80,
                1,
                135,
                151,
                54,
                19,
                tab | BS_DEFPUSHBUTTON as u32,
                "确定",
            ),
            (0x80, 2, 194, 151, 54, 19, tab, "取消"),
        ],
    );
    OPTIONS.replace(Some(Options {
        text: w.filter.clone(),
        palette: w.palette,
        edges: w.snap_edges,
        grid: w.snap_grid,
    }));
    // SAFETY: aligned template stays live throughout the modal call. The card
    // owns the parent HWND. Manager prevents concurrent editors on this STA.
    let code = unsafe {
        DialogBoxIndirectParamW(None, data.as_ptr().cast(), Some(h), Some(dialog), LPARAM(0))
    };
    let value = OPTIONS.take();
    match code {
        1 => Ok(value),
        2 => Ok(None),
        _ => Err(Error::from(E_FAIL)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Sort;
    #[test]
    fn search_shares_items_and_preserves_size_order() {
        let items = [
            "计划.TXT",
            "计划草稿.txt",
            "计划.Pdf",
            "计划.txt",
            "archive.tar.gz",
        ]
        .into_iter()
        .enumerate()
        .map(|(i, name)| {
            Arc::new(Entry::new(
                Path::new("."),
                name.into(),
                i == 3,
                false,
                false,
                i as u64,
                0,
            ))
        })
        .collect();
        let base = Listing::sorted(Arc::new(items), 0, Sort::Size);
        for (q, order) in [
            ("计划 EXT:txt,.pdf -草稿", vec![2, 0]),
            ("folder:", vec![3]),
            ("file: 计划", vec![2, 1, 0]),
            ("ext:tar", vec![]),
            ("ARC ext:gz", vec![4]),
        ] {
            let filtered = Query::parse(q).unwrap().apply(&base);
            assert_eq!(filtered.order, order);
            assert!(Arc::ptr_eq(&base.items, &filtered.items));
            assert!(filtered.at(order.len()).is_none());
        }
        assert!(Query::parse("   ").is_none());
    }
}
