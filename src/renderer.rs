//! Single-threaded, per-pixel alpha drawing for independent layered popups.
use windows::{
    Win32::{
        Foundation::*,
        Graphics::{
            Direct2D::{Common::*, *},
            DirectWrite::*,
            Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM,
            Gdi::*,
        },
        UI::WindowsAndMessaging::*,
    },
    core::*,
};

/// Shared on one UI thread. Fonts are device independent, brushes are not.
pub struct Graphics {
    factory: ID2D1Factory,
    pub title: IDWriteTextFormat,
    pub label: IDWriteTextFormat,
    pub value: IDWriteTextFormat,
    pub symbol: IDWriteTextFormat,
    #[cfg(feature = "portal")]
    pub filename: IDWriteTextFormat,
}
impl Graphics {
    pub fn new() -> Result<Self> {
        // SAFETY: factory references and text formats are owned COM wrappers confined
        // to the constructing UI thread. Font names and locale have static storage.
        unsafe {
            let factory = D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)?;
            let dw: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?;
            let format = |size, bold: bool, symbol: bool| -> Result<IDWriteTextFormat> {
                let f = dw.CreateTextFormat(
                    if symbol {
                        w!("Segoe MDL2 Assets")
                    } else {
                        w!("Segoe UI")
                    },
                    None,
                    if bold {
                        DWRITE_FONT_WEIGHT_SEMI_BOLD
                    } else {
                        DWRITE_FONT_WEIGHT_NORMAL
                    },
                    DWRITE_FONT_STYLE_NORMAL,
                    DWRITE_FONT_STRETCH_NORMAL,
                    size,
                    w!("zh-CN"),
                )?;
                f.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP)?;
                f.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER)?;
                if symbol {
                    f.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_CENTER)?;
                }
                #[cfg(feature = "portal")]
                if !symbol {
                    let dots = dw.CreateEllipsisTrimmingSign(&f)?;
                    f.SetTrimming(
                        &DWRITE_TRIMMING {
                            granularity: DWRITE_TRIMMING_GRANULARITY_CHARACTER,
                            delimiter: '.' as u32,
                            delimiterCount: 1,
                        },
                        &dots,
                    )?;
                }
                Ok(f)
            };
            #[cfg(feature = "portal")]
            let filename = {
                let f = format(13., false, false)?;
                f.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_CENTER)?;
                f
            };
            Ok(Self {
                #[cfg(feature = "portal")]
                filename,
                factory,
                title: format(16., true, false)?,
                label: format(12., false, false)?,
                value: format(24., true, false)?,
                symbol: format(14., false, true)?,
            })
        }
    }
}

struct Dib {
    dc: HDC,
    bitmap: HBITMAP,
    previous: HGDIOBJ,
    size: SIZE,
    bits: *mut u32,
}
impl Dib {
    fn new(size: SIZE) -> Result<Self> {
        if size.cx <= 0 || size.cy <= 0 || i64::from(size.cx) * i64::from(size.cy) > 16_777_216 {
            return Err(Error::from(E_INVALIDARG));
        }
        let info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: size.cx,
                biHeight: -size.cy,
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };
        // SAFETY: memory DC and top-down 32-bit DIB belong only to this object.
        // Roll back each failed acquisition before transferring ownership to Drop.
        unsafe {
            let dc = CreateCompatibleDC(None);
            if dc.is_invalid() {
                return Err(Error::from(E_OUTOFMEMORY));
            }
            let mut bits = std::ptr::null_mut();
            let bitmap = match CreateDIBSection(Some(dc), &info, DIB_RGB_COLORS, &mut bits, None, 0)
            {
                Ok(b) => b,
                Err(e) => {
                    let _ = DeleteDC(dc);
                    return Err(e);
                }
            };
            let previous = SelectObject(dc, bitmap.into());
            if previous.is_invalid() {
                let _ = DeleteDC(dc);
                let _ = DeleteObject(bitmap.into());
                return Err(Error::from(E_FAIL));
            }
            Ok(Self {
                dc,
                bitmap,
                previous,
                size,
                bits: bits.cast(),
            })
        }
    }
}
impl Drop for Dib {
    fn drop(&mut self) {
        // SAFETY: the target has released its binding. Restore the borrowed bitmap
        // and destroy only our memory DC and bitmap, never the borrowed object.
        unsafe {
            SelectObject(self.dc, self.previous);
            let _ = DeleteDC(self.dc);
            let _ = DeleteObject(self.bitmap.into());
        }
    }
}
pub fn color(rgb: u32, a: f32) -> D2D1_COLOR_F {
    D2D1_COLOR_F {
        r: (rgb >> 16 & 255) as f32 / 255.,
        g: (rgb >> 8 & 255) as f32 / 255.,
        b: (rgb & 255) as f32 / 255.,
        a,
    }
}
fn rounded(rect: D2D_RECT_F, r: f32) -> D2D1_ROUNDED_RECT {
    D2D1_ROUNDED_RECT {
        rect,
        radiusX: r,
        radiusY: r,
    }
}

/// One per HWND. Field order releases the Direct2D objects before their backing DC.
pub struct Canvas {
    #[cfg(feature = "portal")]
    images: std::cell::RefCell<crate::cache::Cache<u64, ID2D1Bitmap>>,
    brush: ID2D1SolidColorBrush,
    target: ID2D1DCRenderTarget,
    dib: Dib,
    dpi: u32,
}
impl Canvas {
    fn new(g: &Graphics, size: SIZE, dpi: u32) -> Result<Self> {
        let dib = Dib::new(size)?;
        // SAFETY: the memory DC lives through all target operations. D2D owns the
        // returned target and brush references, released by windows-rs in field order.
        unsafe {
            let target = g
                .factory
                .CreateDCRenderTarget(&D2D1_RENDER_TARGET_PROPERTIES {
                    r#type: D2D1_RENDER_TARGET_TYPE_SOFTWARE,
                    pixelFormat: D2D1_PIXEL_FORMAT {
                        format: DXGI_FORMAT_B8G8R8A8_UNORM,
                        alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
                    },
                    dpiX: dpi as f32,
                    dpiY: dpi as f32,
                    ..Default::default()
                })?;
            target.BindDC(
                dib.dc,
                &RECT {
                    left: 0,
                    top: 0,
                    right: size.cx,
                    bottom: size.cy,
                },
            )?;
            target.SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE);
            let brush = target.CreateSolidColorBrush(&color(0, 1.), None)?;
            Ok(Self {
                #[cfg(feature = "portal")]
                images: std::cell::RefCell::new(crate::cache::Cache::new(128)),
                brush,
                target,
                dib,
                dpi,
            })
        }
    }
    pub fn fill(&self, r: D2D_RECT_F, radius: f32, ink: D2D1_COLOR_F) {
        // SAFETY: stack geometry is read immediately with this target's own brush.
        unsafe {
            self.brush.SetColor(&ink);
            self.target
                .FillRoundedRectangle(&rounded(r, radius), &self.brush);
        }
    }
    pub fn outline(&self, r: D2D_RECT_F, radius: f32, ink: D2D1_COLOR_F, width: f32) {
        // SAFETY: same target and brush, all geometry valid for this synchronous call.
        unsafe {
            self.brush.SetColor(&ink);
            self.target
                .DrawRoundedRectangle(&rounded(r, radius), &self.brush, width, None);
        }
    }
    pub fn text(&self, s: &str, font: &IDWriteTextFormat, r: D2D_RECT_F, ink: D2D1_COLOR_F) {
        let buf: Vec<u16> = s.encode_utf16().collect();
        // SAFETY: D2D consumes the slice and format in this call. The brush belongs
        // to this target and neither the buffer nor geometry escapes.
        unsafe {
            self.brush.SetColor(&ink);
            self.target.DrawText(
                &buf,
                font,
                &r,
                &self.brush,
                D2D1_DRAW_TEXT_OPTIONS_CLIP,
                DWRITE_MEASURING_MODE_NATURAL,
            );
        }
    }
    /// A serial identifies the immutable source pixels until their LRU eviction.
    #[cfg(feature = "portal")]
    pub fn icon(&self, serial: u64, (w, h): (u32, u32), data: &[u8], r: D2D_RECT_F) -> Result<()> {
        if w == 0 || h == 0 || w > 128 || h > 128 || data.len() != (4 * w * h) as usize {
            return Err(E_INVALIDARG.into());
        }
        let mut images = self
            .images
            .try_borrow_mut()
            .map_err(|_| Error::from(E_UNEXPECTED))?;
        // SAFETY: the checked, premultiplied BGRA slice has exactly h rows of
        // w*4 bytes. D2D copies it. Only this target owns and draws the bitmap.
        unsafe {
            if images.get(&serial).is_none() {
                let b = self.target.CreateBitmap(
                    D2D_SIZE_U {
                        width: w,
                        height: h,
                    },
                    Some(data.as_ptr().cast()),
                    w * 4,
                    &D2D1_BITMAP_PROPERTIES {
                        pixelFormat: D2D1_PIXEL_FORMAT {
                            format: DXGI_FORMAT_B8G8R8A8_UNORM,
                            alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
                        },
                        dpiX: 96.,
                        dpiY: 96.,
                    },
                )?;
                images.insert(serial, b);
            }
            let b = images.get(&serial).ok_or(E_UNEXPECTED)?;
            self.target
                .DrawBitmap(b, Some(&r), 1., D2D1_BITMAP_INTERPOLATION_MODE_LINEAR, None);
        }
        Ok(())
    }
    fn draw(&self, dirty: RECT, scene: &impl Fn(&Self)) -> Result<()> {
        let dip = |v: i32| v as f32 * 96. / self.dpi as f32;
        let clip = D2D_RECT_F {
            left: dip(dirty.left),
            top: dip(dirty.top),
            right: dip(dirty.right),
            bottom: dip(dirty.bottom),
        };
        // SAFETY: only the UI thread accesses this target and its bound DIB.
        // One matching clip and EndDraw per frame, including an unwinding scene.
        unsafe {
            self.target.BeginDraw();
            self.target
                .PushAxisAlignedClip(&clip, D2D1_ANTIALIAS_MODE_ALIASED);
            self.target.Clear(Some(&color(0, 0.)));
            let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| scene(self)));
            self.target.PopAxisAlignedClip();
            let end = self.target.EndDraw(None, None);
            if let Err(e) = result {
                std::panic::resume_unwind(e)
            }
            end
        }
    }
    fn present(&self, h: HWND, dirty: RECT) -> Result<()> {
        let blend = BLENDFUNCTION {
            BlendOp: AC_SRC_OVER as u8,
            BlendFlags: 0,
            SourceConstantAlpha: 255,
            AlphaFormat: AC_SRC_ALPHA as u8,
        };
        let origin = POINT::default();
        let info = UPDATELAYEREDWINDOWINFO {
            cbSize: size_of::<UPDATELAYEREDWINDOWINFO>() as u32,
            hdcSrc: self.dib.dc,
            psize: &self.dib.size,
            pptSrc: &origin,
            pblend: &blend,
            dwFlags: UPDATE_LAYERED_WINDOW_FLAGS(ULW_ALPHA.0 | ULW_EX_NORESIZE.0),
            prcDirty: &dirty,
            ..Default::default()
        };
        // SAFETY: origin, blend, size, dirty region and source DC live across the call.
        // No destination position is supplied, so presenting never moves the HWND.
        unsafe { UpdateLayeredWindowIndirect(h, &info).ok() }
    }
}

#[derive(Default)]
pub struct Surface {
    canvas: Option<Canvas>,
    pub frames: u64,
    pub partials: u64,
    pub draws: u64,
    pub creations: u64,
    pub recoveries: u64,
    simulated_losses: u8,
}
impl Surface {
    /// A hidden or minimized HWND has no use for the backing DIB or its
    /// target-bound bitmaps. The next paint always starts with a full redraw.
    pub(crate) fn release_canvas(&mut self) {
        self.canvas = None;
    }

    /// Diagnostic only. The next complete draw reports the target-loss HRESULT.
    pub fn simulate_loss(&mut self) {
        self.simulated_losses = 1;
    }
    fn render(
        &mut self,
        g: &Graphics,
        size: SIZE,
        dpi: u32,
        dirty: RECT,
        scene: impl Fn(&Canvas),
    ) -> Result<RECT> {
        let full = RECT {
            left: 0,
            top: 0,
            right: size.cx,
            bottom: size.cy,
        };
        if dpi == 0
            || dirty.left < 0
            || dirty.top < 0
            || dirty.right > size.cx
            || dirty.bottom > size.cy
            || dirty.left >= dirty.right
            || dirty.top >= dirty.bottom
        {
            return Err(Error::from(E_INVALIDARG));
        }
        if self
            .canvas
            .as_ref()
            .is_some_and(|c| c.dib.size != size || c.dpi != dpi)
        {
            self.canvas = None
        }
        for attempt in 0..2 {
            let area = if self.canvas.is_none() { full } else { dirty };
            // Publish the backing store only after EndDraw succeeded. On a failed
            // or unwinding first draw, no diagnostic caller may read the DIB.
            let result = (|| {
                let canvas = if let Some(c) = self.canvas.take() {
                    c
                } else {
                    let c = Canvas::new(g, size, dpi)?;
                    self.creations += 1;
                    c
                };
                self.draws += 1;
                canvas.draw(area, &scene)?;
                if self.simulated_losses > 0 {
                    self.simulated_losses -= 1;
                    return Err(Error::from(D2DERR_RECREATE_TARGET));
                }
                Ok(canvas)
            })();
            match result {
                Ok(canvas) => {
                    self.canvas = Some(canvas);
                    if attempt > 0 {
                        self.recoveries += 1
                    }
                    return Ok(area);
                }
                Err(e) if e.code() == D2DERR_RECREATE_TARGET => {
                    if attempt > 0 {
                        return Err(e);
                    }
                }
                Err(e) => return Err(e),
            }
        }
        Err(Error::from(E_UNEXPECTED))
    }
    pub fn paint(
        &mut self,
        g: &Graphics,
        h: HWND,
        size: SIZE,
        dpi: u32,
        dirty: RECT,
        scene: impl Fn(&Canvas),
    ) -> Result<()> {
        let area = self.render(g, size, dpi, dirty, scene)?;
        self.canvas.as_ref().ok_or(E_UNEXPECTED)?.present(h, area)?;
        self.frames += 1;
        if area.left != 0 || area.top != 0 || area.right != size.cx || area.bottom != size.cy {
            self.partials += 1
        }
        Ok(())
    }
    /// Diagnostic view of a fully painted top-down premultiplied BGRA frame.
    pub fn pixels(&self) -> Result<&[u8]> {
        let d = &self.canvas.as_ref().ok_or(E_UNEXPECTED)?.dib;
        let len = (d.size.cx * d.size.cy * 4) as usize;
        if d.bits.is_null() {
            return Err(Error::from(E_POINTER));
        }
        // SAFETY: the first draw clears the whole surface. Each row is exactly
        // width*4 bytes. The capped allocation is live and cannot be rebound or
        // drawn into while this slice borrows the surface. Flush pending GDI first.
        unsafe {
            GdiFlush().ok()?;
            Ok(std::slice::from_raw_parts(d.bits.cast(), len))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn pixel(s: &Surface, x: i32, y: i32) -> u32 {
        let w = s.canvas.as_ref().unwrap().dib.size.cx;
        let i = ((y * w + x) * 4) as usize;
        u32::from_le_bytes(s.pixels().unwrap()[i..i + 4].try_into().unwrap())
    }
    #[test]
    fn persistent_target_loss_is_bounded() -> Result<()> {
        let g = Graphics::new()?;
        let mut s = Surface {
            simulated_losses: 2,
            ..Surface::default()
        };
        let size = SIZE { cx: 60, cy: 40 };
        let partial = RECT {
            top: 1,
            left: 1,
            right: 10,
            bottom: 12,
        };
        let error = s.render(&g, size, 120, partial, |_| {}).unwrap_err();
        assert_eq!(error.code(), D2DERR_RECREATE_TARGET);
        assert_eq!((s.creations, s.draws, s.recoveries), (2, 2, 0));
        assert!(s.pixels().is_err());
        assert_ne!(s.render(&g, size, 120, partial, |_| {})?, partial);
        Ok(())
    }
    #[test]
    fn restore_recreates_entire_surface_after_hide() -> Result<()> {
        let g = Graphics::new()?;
        let mut s = Surface::default();
        let size = SIZE { cx: 80, cy: 60 };
        let area = RECT {
            left: 5,
            top: 4,
            right: 20,
            bottom: 10,
        };
        let full = s.render(&g, size, 96, area, |_| {})?;
        assert_ne!(full, area);
        s.release_canvas();
        s.release_canvas();
        assert!(s.pixels().is_err());
        assert_eq!(s.render(&g, size, 96, area, |_| {})?, full);
        assert_eq!((s.creations, s.recoveries), (2, 0));
        Ok(())
    }
    #[test]
    fn alpha_clip_and_recovery() -> Result<()> {
        let g = Graphics::new()?;
        let mut s = Surface::default();
        let size = SIZE { cx: 100, cy: 80 };
        let area = RECT {
            left: 20,
            top: 16,
            right: 40,
            bottom: 28,
        };
        let r = D2D_RECT_F {
            left: 0.,
            top: 0.,
            right: 100.,
            bottom: 80.,
        };
        let red = |c: &Canvas| c.fill(r, 14., color(0xff0000, 0.8));
        let blue = |c: &Canvas| c.fill(r, 14., color(0x0000ff, 0.8));
        assert_ne!(s.render(&g, size, 96, area, red)?, area);
        assert_eq!(pixel(&s, 0, 0), 0);
        assert_eq!(pixel(&s, 21, 17), 0xcccc0000);
        assert_eq!(s.render(&g, size, 96, area, blue)?, area);
        assert_eq!(pixel(&s, 21, 17), 0xcc0000cc);
        assert_eq!(pixel(&s, 19, 17), 0xcccc0000);
        assert_eq!(pixel(&s, 40, 17), 0xcccc0000);
        s.simulate_loss();
        assert_ne!(s.render(&g, size, 96, area, blue)?, area);
        assert_eq!(pixel(&s, 40, 17), 0xcc0000cc);
        assert_eq!((s.creations, s.recoveries, s.draws), (2, 1, 4));
        Ok(())
    }
}
