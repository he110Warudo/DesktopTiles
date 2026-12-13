use super::layout::{Hit, MODES, Theme, View, rect};
use desktop_host::renderer::{Canvas, Graphics, color};
use windows::Win32::Graphics::Direct2D::Common::D2D1_COLOR_F;

pub fn draw(c: &Canvas, g: &Graphics, v: View) {
    let (w, h) = v.size();
    let pair = |light, dark| if v.dark() { dark } else { light };
    let ink = color(pair(0x132843, 0xf3f8ff), 1.);
    let muted = color(pair(0x415d77, 0xb4c8df), 1.);
    let accent = color(pair(0x0067b9, 0x73ceff), 1.);
    let tint = |a| D2D1_COLOR_F { a, ..accent };
    let line = color(pair(0x254969, 0xc7e5ff), 0.17);
    let outer = rect(1., 1., w - 2., h - 2.);
    c.fill(outer, 16., color(pair(0xf7fbff, 0x142336), 0.94));
    if v.selected {
        c.outline(outer, 16., accent, 2.)
    } else {
        c.outline(outer, 16., color(pair(0x5c799e, 0xe3f3ff), 0.44), 1.)
    }

    for (i, shade) in [0x2786ee, 0x56bfdb, 0x1461c6, 0x1e94c7]
        .into_iter()
        .enumerate()
    {
        c.fill(
            rect(
                20. + (i % 2) as f32 * 12.,
                16. + (i / 2) as f32 * 12.,
                10.,
                10.,
            ),
            2.5,
            color(shade, 1.),
        );
    }
    c.text("DesktopTiles", &g.title, rect(53., 9., 142., 34.), ink);
    c.fill(
        rect(w - 151., 9., 100., 36.),
        10.,
        color(pair(0x355c84, 0xe2f1ff), 0.075),
    );
    for (mode, icon) in MODES.into_iter().zip(["\u{e7f4}", "\u{e706}", "\u{e708}"]) {
        let hit = Hit::Mode(mode);
        let r = v.button(hit);
        let active = v.theme == mode;
        let hover = v.hover == Some(hit);
        if active || hover {
            c.fill(
                r,
                7.,
                tint(match (active, hover) {
                    (true, true) => 0.26,
                    (true, false) => 0.17,
                    _ => 0.1,
                }),
            );
        }
        c.text(
            icon,
            &g.symbol,
            r,
            if active || hover { accent } else { muted },
        );
    }
    let close = v.button(Hit::Close);
    let hover = v.hover == Some(Hit::Close);
    if hover {
        c.fill(close, 7., color(0xc33542, 1.))
    }
    c.text(
        "\u{e8bb}",
        &g.symbol,
        close,
        if hover { color(0xffffff, 1.) } else { muted },
    );

    let middle = (h + 12.) / 2.;
    let half = (w / 2.).round();
    let rule = 96. / v.dpi as f32;
    c.fill(rect(20., 54., w - 40., rule), 0., line);
    c.fill(rect(half, middle - 22., rule, 44.), 0., line);
    let dimensions = format!("{:.0} × {:.0}", w, h);
    let zoom = format!("{}%", (v.dpi * 100 + 48) / 96);
    let scale = format!("显示缩放  ·  {} DPI", v.dpi);
    for (left, label, value) in [
        (21., "卡片尺寸  ·  DIP", dimensions.as_str()),
        (half + 21., scale.as_str(), zoom.as_str()),
    ] {
        c.text(
            label,
            &g.label,
            rect(left, middle - 27., half - 29., 20.),
            muted,
        );
        c.text(
            value,
            &g.value,
            rect(left, middle - 7., half - 29., 36.),
            ink,
        );
    }
    let hot = v.hover == Some(Hit::Body);
    let bottom = rect(14., h - 42., w - 28., 30.);
    if hot || v.selected {
        c.fill(bottom, 8., tint(if hot { 0.13 } else { 0.08 }))
    }
    let status = if v.selected {
        "已选中"
    } else {
        "单击选择"
    };
    let mark = if v.selected { "\u{e73a}" } else { "\u{e739}" };
    let fg = if hot || v.selected { accent } else { muted };
    c.text(mark, &g.symbol, rect(20., h - 41., 18., 29.), fg);
    c.text(status, &g.label, rect(46., h - 42., 100., 30.), fg);
    let mode = match v.theme {
        Theme::System => "跟随系统",
        Theme::Light => "浅色模式",
        Theme::Dark => "深色模式",
    };
    c.text(mode, &g.label, rect(w - 82., h - 42., 64., 30.), muted);
}
