use crate::{
    config::{Theme, View},
    desktop,
    icons::{Icons, Key},
    model::{Cache, Entry, HEADER, Rect, dip},
    widget::Card,
};
use windows::{
    Win32::{
        Foundation::*,
        Graphics::{
            Direct2D::{Common::*, *},
            DirectWrite::*,
            Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM,
            Gdi::*,
        },
        Storage::FileSystem::FileTimeToLocalFileTime,
        System::{Registry::*, Time::FileTimeToSystemTime},
        UI::WindowsAndMessaging::*,
    },
    core::*,
};
pub struct Renderer {
    factory: ID2D1Factory,
    title: IDWriteTextFormat,
    label: IDWriteTextFormat,
    grid: IDWriteTextFormat,
    small: IDWriteTextFormat,
    symbol: IDWriteTextFormat,
    pub icons: Icons,
    pub dark: bool,
    pub thumbs: bool,
}
pub struct Surface {
    target: ID2D1HwndRenderTarget,
    brush: ID2D1SolidColorBrush,
    images: Cache<Key, ID2D1Bitmap>,
}
fn color(rgb: u32, a: f32) -> D2D1_COLOR_F {
    D2D1_COLOR_F {
        r: ((rgb >> 16) & 255) as f32 / 255.,
        g: ((rgb >> 8) & 255) as f32 / 255.,
        b: (rgb & 255) as f32 / 255.,
        a,
    }
}
fn rect(x: i32, y: i32, w: i32, h: i32) -> D2D_RECT_F {
    D2D_RECT_F {
        left: x as f32,
        top: y as f32,
        right: (x + w) as f32,
        bottom: (y + h) as f32,
    }
}
fn rounded(r: D2D_RECT_F, radius: f32) -> D2D1_ROUNDED_RECT {
    D2D1_ROUNDED_RECT {
        rect: r,
        radiusX: radius,
        radiusY: radius,
    }
}
pub fn dark(theme: Theme) -> bool {
    if theme != Theme::System {
        return theme == Theme::Dark;
    }
    let mut light = 1u32;
    let mut size = 4;
    // SAFETY: buffer is exactly one DWORD. Fall back to light if no user preference exists.
    unsafe {
        let _ = RegGetValueW(
            HKEY_CURRENT_USER,
            w!("Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize"),
            w!("AppsUseLightTheme"),
            RRF_RT_REG_DWORD,
            None,
            Some((&raw mut light).cast()),
            Some(&mut size),
        );
    }
    light == 0
}
fn details(e: &Entry) -> String {
    let size = if e.dir {
        "文件夹".into()
    } else if e.size < 1024 {
        format!("{} B", e.size)
    } else if e.size < 1048576 {
        format!("{:.1} KB", e.size as f64 / 1024.)
    } else {
        format!("{:.1} MB", e.size as f64 / 1048576.)
    };
    let ft = FILETIME {
        dwLowDateTime: e.modified as u32,
        dwHighDateTime: (e.modified >> 32) as u32,
    };
    let mut local = FILETIME::default();
    let mut t = SYSTEMTIME::default();
    // SAFETY: distinct stack input/output structures, no pointers retained.
    unsafe {
        if FileTimeToLocalFileTime(&ft, &mut local).is_err()
            || FileTimeToSystemTime(&local, &mut t).is_err()
        {
            return size;
        }
    }
    format!(
        "{size}   ·   {:04}-{:02}-{:02}  {:02}:{:02}",
        t.wYear, t.wMonth, t.wDay, t.wHour, t.wMinute
    )
}
impl Renderer {
    pub fn new(h: HWND, theme: Theme, thumbs: bool) -> Result<Self> {
        // SAFETY: shared factories and formats stay in the UI STA. COM wrappers own their references.
        unsafe {
            let factory = D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)?;
            let dw: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?;
            let format = |size, weight, center, symbol| -> Result<IDWriteTextFormat> {
                let f = dw.CreateTextFormat(
                    if symbol {
                        w!("Segoe MDL2 Assets")
                    } else {
                        w!("Segoe UI")
                    },
                    None,
                    weight,
                    DWRITE_FONT_STYLE_NORMAL,
                    DWRITE_FONT_STRETCH_NORMAL,
                    size,
                    w!("zh-CN"),
                )?;
                f.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER)?;
                if center {
                    f.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_CENTER)?
                }
                f.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP)?;
                let ellipsis = dw.CreateEllipsisTrimmingSign(&f)?;
                f.SetTrimming(
                    &DWRITE_TRIMMING {
                        granularity: DWRITE_TRIMMING_GRANULARITY_CHARACTER,
                        ..Default::default()
                    },
                    &ellipsis,
                )?;
                Ok(f)
            };
            Ok(Self {
                factory,
                title: format(15., DWRITE_FONT_WEIGHT_SEMI_BOLD, false, false)?,
                label: format(13., DWRITE_FONT_WEIGHT_NORMAL, false, false)?,
                grid: format(12.5, DWRITE_FONT_WEIGHT_NORMAL, true, false)?,
                small: format(11.5, DWRITE_FONT_WEIGHT_NORMAL, false, false)?,
                symbol: format(15., DWRITE_FONT_WEIGHT_NORMAL, true, true)?,
                icons: Icons::start(h).map_err(|_| Error::from(E_FAIL))?,
                dark: dark(theme),
                thumbs,
            })
        }
    }
    fn surface(&self, h: HWND, size: D2D_SIZE_U, dpi: f32) -> Result<Surface> {
        let props = D2D1_RENDER_TARGET_PROPERTIES {
            r#type: D2D1_RENDER_TARGET_TYPE_SOFTWARE,
            dpiX: dpi,
            dpiY: dpi,
            ..Default::default()
        };
        let window = D2D1_HWND_RENDER_TARGET_PROPERTIES {
            hwnd: h,
            pixelSize: size,
            presentOptions: D2D1_PRESENT_OPTIONS_RETAIN_CONTENTS,
        };
        // SAFETY: each target, brush and bitmap is limited to this HWND and this thread.
        unsafe {
            let target = self.factory.CreateHwndRenderTarget(&props, &window)?;
            target.SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE);
            let brush = target.CreateSolidColorBrush(&color(0, 1.), None)?;
            Ok(Surface {
                target,
                brush,
                images: Cache::new(96),
            })
        }
    }
    pub fn paint(&mut self, c: &mut Card) {
        let h = c.h;
        let mut ps = PAINTSTRUCT::default();
        // SAFETY: BeginPaint and EndPaint are paired even for hidden windows and failed targets.
        unsafe {
            let dc = BeginPaint(h, &mut ps);
            if !dc.is_invalid() && IsWindowVisible(h).as_bool() && !IsIconic(h).as_bool() {
                let mut surface = c.surface.take();
                let mut result = self.frame(c, &mut surface, ps.rcPaint);
                if result.is_err() {
                    surface = None;
                    result = self.frame(c, &mut surface, ps.rcPaint);
                }
                if result.is_ok() {
                    c.surface = surface
                } else {
                    crate::log(&format!("Direct2D: {result:?}"))
                }
            }
            let _ = EndPaint(h, &ps);
        }
    }
    fn frame(&mut self, c: &Card, slot: &mut Option<Surface>, clip: RECT) -> Result<()> {
        let dpi = desktop::dpi(c.h);
        let bounds = desktop::bounds(c.h)?;
        let size = D2D_SIZE_U {
            width: bounds.w as u32,
            height: bounds.h as u32,
        };
        let mut full = slot.is_none();
        if full {
            *slot = Some(self.surface(c.h, size, dpi as f32)?)
        }
        let s = slot.as_mut().ok_or_else(|| Error::from(E_FAIL))?;
        // SAFETY: BeginDraw/EndDraw and both clip stack pairs are balanced on this render target.
        unsafe {
            if s.target.GetPixelSize() != size {
                s.target.Resize(&size)?;
                full = true
            }
            s.target.SetDpi(dpi as f32, dpi as f32);
            s.target.BeginDraw();
            let area = if full {
                rect(0, 0, bounds.w, bounds.h)
            } else {
                rect(
                    dip(clip.left, dpi) - 1,
                    dip(clip.top, dpi) - 1,
                    dip(clip.right - clip.left, dpi) + 3,
                    dip(clip.bottom - clip.top, dpi) + 3,
                )
            };
            s.target
                .PushAxisAlignedClip(&area, D2D1_ANTIALIAS_MODE_ALIASED);
            self.draw(c, s, area);
            s.target.PopAxisAlignedClip();
            s.target.EndDraw(None, None)
        }
    }
    fn draw(&mut self, c: &Card, s: &mut Surface, area: D2D_RECT_F) {
        let l = c.layout();
        let (w, h) = (l.width, l.height);
        let bg = c
            .cfg
            .appearance
            .color
            .unwrap_or(if self.dark { 0x19202b } else { 0xf5f8fc });
        let dark = ((bg >> 16) & 255) * 299 + ((bg >> 8) & 255) * 587 + (bg & 255) * 114 < 145000;
        let (fg, accent) = if dark {
            (0xf4f7fc, 0x82caff)
        } else {
            (0x182536, 0x0068b1)
        };
        let ink = color(fg, 1.);
        let dim = color(fg, 0.66);
        // SAFETY: only UI-owned resources are used between BeginDraw and EndDraw.
        unsafe { s.target.Clear(Some(&color(bg, 1.))) }
        let count = match &c.data {
            None => "…".into(),
            Some(data) if data.error.is_some() => "!".into(),
            Some(data) if !data.live => format!("{} !", c.items.len()),
            _ => c.items.len().to_string(),
        };
        let cw = (count.len() as i32 * 8 + 16).max(32);
        let blue = color(accent, 1.);
        s.fill(rect(16, 17, 8, 5), 2., blue);
        s.fill(rect(16, 20, 18, 12), 2.5, blue);
        s.fill(rect(18, 22, 14, 8), 1., color(bg, 1.));
        s.fill(rect(18, 22, 14, 8), 1., color(accent, 0.15));
        s.text(
            &c.cfg.title,
            &self.title,
            rect(43, 0, w - cw - 128, HEADER),
            ink,
        );
        s.text(&count, &self.small, rect(w - cw - 78, 0, cw, HEADER), dim);
        s.text(
            if c.cfg.collapsed {
                "\u{e70d}"
            } else {
                "\u{e70e}"
            },
            &self.symbol,
            rect(w - 76, 0, 32, HEADER),
            dim,
        );
        s.text("\u{e712}", &self.symbol, rect(w - 42, 0, 34, HEADER), ink);
        if !c.cfg.collapsed {
            s.fill(rect(16, HEADER - 1, w - 32, 1), 0., color(fg, 0.11));
            // SAFETY: the content clip excludes the fixed header and is popped below.
            unsafe {
                s.target.PushAxisAlignedClip(
                    &rect(0, HEADER, w, h - HEADER - 5),
                    D2D1_ANTIALIAS_MODE_ALIASED,
                )
            }
            if c.items.is_empty() {
                let msg = match &c.data {
                    None => "正在读取文件夹…",
                    Some(d) => d.error.as_deref().unwrap_or(if c.cfg.filter.is_empty() {
                        "此文件夹为空"
                    } else {
                        "没有符合筛选条件的项目"
                    }),
                };
                s.text(
                    msg,
                    &self.grid,
                    rect(12, HEADER, w - 24, h - HEADER - 6),
                    dim,
                );
            }
            for i in l.visible() {
                let r = l.rect(i);
                if r.y as f32 > area.bottom || ((r.y + r.h) as f32) < area.top {
                    continue;
                }
                let e = &c.items[i];
                let selected = c.selection.names.contains(&e.name);
                let cell = rect(r.x, r.y, r.w, r.h);
                if selected || c.hover == Some(i) {
                    s.fill(
                        cell,
                        8.,
                        if selected {
                            color(accent, 0.20)
                        } else {
                            color(fg, 0.075)
                        },
                    )
                }
                if c.focused && c.selection.focus == Some(i) {
                    s.stroke(cell, 8., color(accent, 0.72))
                }
                let name = e.display(c.cfg.show_extensions);
                let mut size = c.cfg.appearance.icon_size;
                let (x, y) = match c.cfg.view {
                    View::Grid => {
                        s.text(
                            name,
                            &self.grid,
                            rect(r.x + 4, r.y + size + 14, r.w - 8, 24),
                            ink,
                        );
                        (r.x + (r.w - size) / 2, r.y + 11)
                    }
                    View::List => {
                        size = size.clamp(22, 48);
                        let left = r.x + size + 22;
                        s.text(
                            name,
                            &self.label,
                            rect(left, r.y + r.h / 2 - 20, r.w - size - 30, 21),
                            ink,
                        );
                        s.text(
                            &details(e),
                            &self.small,
                            rect(left, r.y + r.h / 2 + 1, r.w - size - 30, 18),
                            dim,
                        );
                        (r.x + 10, r.y + (r.h - size) / 2)
                    }
                };
                let key = Key::for_item(&c.cfg.path, e, self.thumbs);
                if !s.image(
                    &mut self.icons,
                    key,
                    Rect {
                        x,
                        y,
                        w: size,
                        h: size,
                    },
                ) {
                    s.text(
                        if e.dir { "\u{e8b7}" } else { "\u{e8a5}" },
                        &self.symbol,
                        rect(x, y, size, size),
                        dim,
                    );
                }
            }
            if l.max_scroll > 0 {
                let track = h - HEADER - 16;
                let bar =
                    ((track as i64 * track as i64 / (track + l.max_scroll) as i64) as i32).max(16);
                let top = (l.scroll as i64 * (track - bar) as i64 / l.max_scroll as i64) as i32;
                s.fill(rect(w - 7, HEADER + 6 + top, 3, bar), 1.5, color(fg, 0.36));
            }
            // SAFETY: matches content clip.
            unsafe { s.target.PopAxisAlignedClip() }
        }
        s.stroke(
            rect(1, 1, w - 2, h - 2),
            c.cfg.appearance.corner_radius as f32,
            color(fg, 0.15),
        );
    }
}
impl Surface {
    fn text(&self, t: &str, font: &IDWriteTextFormat, r: D2D_RECT_F, ink: D2D1_COLOR_F) {
        let text: Vec<_> = t.encode_utf16().collect();
        // SAFETY: DrawText consumes the text and format synchronously, brush belongs to target.
        unsafe {
            self.brush.SetColor(&ink);
            self.target.DrawText(
                &text,
                font,
                &r,
                &self.brush,
                D2D1_DRAW_TEXT_OPTIONS_CLIP,
                DWRITE_MEASURING_MODE_NATURAL,
            )
        }
    }
    fn fill(&self, r: D2D_RECT_F, radius: f32, ink: D2D1_COLOR_F) {
        // SAFETY: same target and brush, stack geometry lives until return.
        unsafe {
            self.brush.SetColor(&ink);
            self.target
                .FillRoundedRectangle(&rounded(r, radius), &self.brush)
        }
    }
    fn stroke(&self, r: D2D_RECT_F, radius: f32, ink: D2D1_COLOR_F) {
        // SAFETY: same target and brush, stack geometry lives until return.
        unsafe {
            self.brush.SetColor(&ink);
            self.target
                .DrawRoundedRectangle(&rounded(r, radius), &self.brush, 1., None)
        }
    }
    fn image(&mut self, icons: &mut Icons, key: Key, r: Rect) -> bool {
        // SAFETY: CreateBitmap copies the validated WIC pixels. Cache is local to this render target.
        unsafe {
            if self.images.get(&key).is_none() {
                let Some(p) = icons.get(&key) else {
                    return false;
                };
                let props = D2D1_BITMAP_PROPERTIES {
                    pixelFormat: D2D1_PIXEL_FORMAT {
                        format: DXGI_FORMAT_B8G8R8A8_UNORM,
                        alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
                    },
                    dpiX: 96.,
                    dpiY: 96.,
                };
                let Ok(b) = self.target.CreateBitmap(
                    D2D_SIZE_U {
                        width: p.w,
                        height: p.h,
                    },
                    Some(p.data.as_ptr().cast()),
                    4 * p.w,
                    &props,
                ) else {
                    return false;
                };
                self.images.insert(key.clone(), b);
            }
            let Some(b) = self.images.get(&key) else {
                return false;
            };
            let size = b.GetPixelSize();
            let factor = r.w as f32 / size.width.max(size.height) as f32;
            let (w, h) = (
                (size.width as f32 * factor) as i32,
                (size.height as f32 * factor) as i32,
            );
            self.target.DrawBitmap(
                b,
                Some(&rect(r.x + (r.w - w) / 2, r.y + (r.h - h) / 2, w, h)),
                1.,
                D2D1_BITMAP_INTERPOLATION_MODE_LINEAR,
                None,
            );
            true
        }
    }
}
