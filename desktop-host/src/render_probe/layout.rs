use windows::Win32::{
    Foundation::RECT, Graphics::Direct2D::Common::D2D_RECT_F, UI::WindowsAndMessaging::*,
};

pub const MIN: (i32, i32) = (340, 174);
pub const INITIAL: (i32, i32) = (398, 192);
pub fn pixels(dip: i32, dpi: u32) -> i32 {
    ((i64::from(dip) * i64::from(dpi) + 48) / 96) as i32
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Theme {
    System,
    Light,
    Dark,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Hit {
    Body,
    Mode(Theme),
    Close,
}
pub const MODES: [Theme; 3] = [Theme::System, Theme::Light, Theme::Dark];

#[derive(Clone, Copy, PartialEq, Eq)]
pub struct View {
    pub width: i32,
    pub height: i32,
    pub dpi: u32,
    pub theme: Theme,
    pub system_dark: bool,
    pub selected: bool,
    pub hover: Option<Hit>,
}
pub fn rect(x: f32, y: f32, w: f32, h: f32) -> D2D_RECT_F {
    D2D_RECT_F {
        left: x,
        top: y,
        right: x + w,
        bottom: y + h,
    }
}
impl View {
    pub fn new(dpi: u32, system_dark: bool) -> Self {
        Self {
            width: pixels(INITIAL.0, dpi),
            height: pixels(INITIAL.1, dpi),
            dpi,
            theme: Theme::System,
            system_dark,
            selected: false,
            hover: None,
        }
    }
    pub fn dark(self) -> bool {
        match self.theme {
            Theme::System => self.system_dark,
            Theme::Dark => true,
            Theme::Light => false,
        }
    }
    pub fn dip(self, n: i32) -> f32 {
        n as f32 * 96.0 / self.dpi as f32
    }
    pub fn size(self) -> (f32, f32) {
        (self.dip(self.width), self.dip(self.height))
    }
    pub fn button(self, hit: Hit) -> D2D_RECT_F {
        let (width, height) = self.size();
        let offset = match hit {
            Hit::Mode(Theme::System) => 148.,
            Hit::Mode(Theme::Light) => 116.,
            Hit::Mode(Theme::Dark) => 84.,
            Hit::Close => 44.,
            Hit::Body => return rect(0., 54., width, height - 54.),
        };
        rect(width - offset, 12., 30., 30.)
    }
    pub fn hit(self, x: i32, y: i32) -> Option<Hit> {
        if x < 0 || y < 0 || x >= self.width || y >= self.height {
            return None;
        }
        let (x, y) = (self.dip(x), self.dip(y));
        MODES
            .into_iter()
            .map(Hit::Mode)
            .chain([Hit::Close, Hit::Body])
            .find(|&hit| {
                let r = self.button(hit);
                x >= r.left && x < r.right && y >= r.top && y < r.bottom
            })
    }
    pub fn nonclient(self, x: i32, y: i32) -> u32 {
        let edge = pixels(6, self.dpi);
        let (l, r, t, b) = (
            x < edge,
            x >= self.width - edge,
            y < edge,
            y >= self.height - edge,
        );
        match (l, r, t, b) {
            (true, _, true, _) => HTTOPLEFT,
            (_, true, true, _) => HTTOPRIGHT,
            (true, _, _, true) => HTBOTTOMLEFT,
            (_, true, _, true) => HTBOTTOMRIGHT,
            (true, _, _, _) => HTLEFT,
            (_, true, _, _) => HTRIGHT,
            (_, _, true, _) => HTTOP,
            (_, _, _, true) => HTBOTTOM,
            _ if self.hit(x, y).is_some() => HTCLIENT,
            _ => HTCAPTION,
        }
    }
    pub fn damage(self, hit: Hit) -> RECT {
        let r = self.button(hit);
        let scale = self.dpi as f32 / 96.;
        RECT {
            left: ((r.left * scale).floor() as i32 - 2).max(0),
            top: ((r.top * scale).floor() as i32 - 2).max(0),
            right: ((r.right * scale).ceil() as i32 + 2).min(self.width),
            bottom: ((r.bottom * scale).ceil() as i32 + 2).min(self.height),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn dpi_geometry_and_hit_testing_agree() {
        for dpi in [96, 120, 144, 168, 192, 240] {
            let view = View::new(dpi, false);
            assert!((view.size().0 - 398.).abs() <= 0.5);
            assert_eq!(view.nonclient(0, 0), HTTOPLEFT);
            assert_eq!(
                view.nonclient(view.width - 2, view.height - 2),
                HTBOTTOMRIGHT
            );
            assert_eq!(view.nonclient(pixels(64, dpi), pixels(28, dpi)), HTCAPTION);
            for hit in [
                Hit::Mode(Theme::System),
                Hit::Mode(Theme::Light),
                Hit::Mode(Theme::Dark),
                Hit::Close,
                Hit::Body,
            ] {
                let r = view.button(hit);
                let x = pixels(((r.left + r.right) / 2.).round() as i32, dpi);
                let y = pixels(((r.top + r.bottom) / 2.).round() as i32, dpi);
                assert_eq!(view.hit(x, y), Some(hit));
                assert_eq!(view.nonclient(x, y), HTCLIENT);
                let dirty = view.damage(hit);
                assert!(dirty.left <= x && dirty.right > x && dirty.top <= y && dirty.bottom > y);
                assert!(
                    dirty.left >= 0
                        && dirty.top >= 0
                        && dirty.right <= view.width
                        && dirty.bottom <= view.height
                );
            }
        }
    }
}
