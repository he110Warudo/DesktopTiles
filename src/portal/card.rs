use crate::{
    layout::{FOOT, Hit, rect},
    state::State,
};
use desktop_tiles::renderer::{Canvas, Graphics, color};
use windows::Win32::Graphics::Direct2D::Common::D2D1_COLOR_F;
fn folder(c: &Canvas, x: f32, y: f32, unit: f32) {
    let fill = |dx: f32, dy: f32, w: f32, h: f32, r: f32, shade| {
        c.fill(
            rect(x + dx * unit, y + dy * unit, w * unit, h * unit),
            r * unit,
            color(shade, 1.),
        )
    };
    fill(-10., -8., 9., 7., 2., 0x1769c7);
    fill(-10., -5.5, 20., 12.5, 2., 0x1769c7);
    fill(-8., -3.5, 16., 7., 1., 0xe8f6ff);
    fill(-10., -2., 20., 10., 2., 0x46a5ef);
}
pub fn draw(c: &Canvas, g: &Graphics, s: &mut State) {
    let grid = s.grid;
    let (w, h) = (grid.width, grid.height);
    let pair = |light, dark| if s.dark { dark } else { light };
    let ink = color(pair(0x142c43, 0xf2f7ff), 1.);
    let dim = color(pair(0x46627b, 0xb4c7dc), 1.);
    let (accent, background) = match s.saved.palette {
        1 => (pair(0x006b54, 0x72e5c1), pair(0xecfaf4, 0x102d2c)),
        2 => (pair(0x6940b4, 0xd1baff), pair(0xf5f1ff, 0x271e3d)),
        _ => (pair(0x0067b5, 0x73ccff), pair(0xf7fbff, 0x142336)),
    };
    let accent = color(accent, 1.);
    let tint = |a| D2D1_COLOR_F { a, ..accent };
    let rule = color(pair(0x365679, 0xc3ddfa), 0.16);
    let outer = rect(1., 1., w - 2., h - 2.);
    let style = &s.saved.appearance;
    let radius = style.corner_radius as f32;
    c.fill(
        outer,
        radius,
        color(style.color.unwrap_or(background), style.opacity),
    );
    c.outline(outer, radius, color(pair(0x59779b, 0xd4edff), 0.44), 1.);
    let line = 96. / grid.dpi as f32;
    if !grid.folded() {
        for y in [56., h - FOOT + 2.] {
            c.fill(rect(18., y, w - 36., line), 0., rule);
        }
    }
    for (hit, icon) in [
        (
            Hit::Fold,
            if grid.folded() {
                "\u{e70d}"
            } else {
                "\u{e70e}"
            },
        ),
        (Hit::Folder, "\u{e8b7}"),
        (Hit::Refresh, "\u{e72c}"),
        (Hit::Close, "\u{e8bb}"),
    ] {
        if hit == Hit::Refresh && s.path.is_none() {
            continue;
        }
        let r = grid.button(hit);
        let hot = s.hover == Some(hit);
        let close = hot && hit == Hit::Close;
        if hot || hit == Hit::Folder {
            c.fill(
                r,
                9.,
                if close {
                    color(0xc33542, 1.)
                } else {
                    tint(if hot { 0.19 } else { 0.10 })
                },
            );
        }
        if hit == Hit::Folder {
            folder(c, 33., 29., 1.);
            continue;
        }
        c.text(
            icon,
            &g.symbol,
            r,
            if close {
                color(0xffffff, 1.)
            } else if hot {
                accent
            } else {
                dim
            },
        );
    }
    c.text(&s.title(), &g.title, rect(63., 10., w - 258., 36.), ink);
    let search = grid.button(Hit::Search);
    let filtering = !s.saved.filter.is_empty();
    if filtering || s.hover == Some(Hit::Search) {
        c.fill(search, 8., tint(if filtering { 0.22 } else { 0.12 }));
    }
    c.text(
        if filtering { "\u{e71c}" } else { "\u{e721}" },
        &g.symbol,
        search,
        accent,
    );
    if grid.count > 0 {
        let r = grid.button(Hit::Sort);
        c.fill(
            r,
            8.,
            tint(if s.hover == Some(Hit::Sort) {
                0.18
            } else {
                0.075
            }),
        );
        c.text(s.sort.title(), &g.filename, r, accent);
    }
    if grid.folded() {
        return;
    }
    for (hit, icon) in [
        (Hit::View, if grid.list { "\u{e80a}" } else { "\u{ea37}" }),
        (Hit::Lock, if s.locked { "\u{e72e}" } else { "\u{e785}" }),
        (Hit::Edit, "\u{e70f}"),
        (Hit::Exit, "\u{e7e8}"),
        (Hit::Add, "\u{e710}"),
    ] {
        let r = grid.button(hit);
        let hot = s.hover == Some(hit);
        let marked = hit == Hit::Add || (hit == Hit::Lock && s.locked);
        if hot || marked {
            c.fill(r, 8., tint(if hot { 0.18 } else { 0.095 }))
        }
        c.text(icon, &g.symbol, r, if hot || marked { accent } else { dim });
    }
    if let Some(list) = &s.listing {
        for index in grid.visible() {
            let Some(entry) = list.at(index) else {
                continue;
            };
            let tile = grid.cell(index);
            let selected = Some(index) == s.selected.index();
            let hovered = s.hover == Some(Hit::Item(index));
            if selected || hovered {
                c.fill(tile, 10., tint(if selected { 0.15 } else { 0.08 }));
                if selected {
                    c.outline(tile, 10., tint(0.75), 1.2);
                }
            }
            let cx = (tile.left + tile.right) / 2.;
            let cy = (tile.top + tile.bottom) / 2.;
            let image = if grid.list {
                rect(tile.left + 9., cy - 13., 26., 26.)
            } else {
                {
                    let side = (style.icon_size as f32).min(52.);
                    rect(cx - side / 2., cy - 12. - side / 2., side, side)
                }
            };
            let ok = s
                .pictures
                .get(&entry.key)
                .and_then(|v| v.as_ref())
                .is_some_and(|p| c.icon(p.id, p.pixels.size, &p.pixels.bytes, image).is_ok());
            if !ok {
                c.fill(image, 9., tint(0.08));
                c.text(
                    if entry.folder { "\u{e8b7}" } else { "\u{e8a5}" },
                    &g.symbol,
                    image,
                    dim,
                );
            }
            let name = if s.saved.show_extensions || entry.folder {
                entry.name.as_os_str()
            } else {
                std::path::Path::new(&entry.name)
                    .file_stem()
                    .unwrap_or(&entry.name)
            };
            let label = name.to_string_lossy();
            if grid.list {
                c.text(
                    &label,
                    &g.label,
                    rect(
                        tile.left + 45.,
                        cy - 13.,
                        tile.right - tile.left - 140.,
                        26.,
                    ),
                    ink,
                );
                let detail = if entry.folder {
                    "文件夹".to_owned()
                } else if entry.size < 1024 {
                    format!("{} B", entry.size)
                } else if entry.size < 1048576 {
                    format!("{:.1} KB", entry.size as f64 / 1024.)
                } else {
                    format!("{:.1} MB", entry.size as f64 / 1048576.)
                };
                c.text(
                    &detail,
                    &g.filename,
                    rect(tile.right - 90., cy - 13., 86., 26.),
                    dim,
                );
                continue;
            }
            c.text(
                &label,
                &g.filename,
                rect(tile.left + 4., cy + 13., tile.right - tile.left - 8., 24.),
                ink,
            );
        }
    }
    if grid.max_row > 0 {
        c.fill(
            grid.thumb(),
            2.,
            if s.hover == Some(Hit::Track) {
                accent
            } else {
                color(pair(0x58738f, 0xd0edff), 0.52)
            },
        );
    }
    if grid.count == 0 {
        let cy = h / 2.;
        let label = if s.pending {
            "正在读取文件夹…"
        } else if let Some(p) = s.problem {
            p.label()
        } else if s.path.is_none() {
            "在桌面查看文件夹"
        } else if filtering {
            "没有匹配的项目"
        } else if s.listing.as_ref().is_some_and(|l| l.skipped > 0) {
            "没有可显示的项目"
        } else {
            "文件夹为空"
        };
        if s.problem.is_some() {
            c.fill(rect(w / 2. - 18., cy - 51., 36., 36.), 12., tint(0.10));
            c.text(
                "\u{e7ba}",
                &g.symbol,
                rect(w / 2. - 18., cy - 51., 36., 36.),
                accent,
            );
        } else {
            folder(c, w / 2., cy - 34., if h >= 300. { 2.7 } else { 2. });
        }
        c.text(label, &g.filename, rect(18., cy - 8., w - 36., 30.), ink);
        let choose = grid.button(Hit::Choose);
        c.fill(
            choose,
            9.,
            color(
                if s.hover == Some(Hit::Choose) {
                    0x075da3
                } else {
                    0x0067b5
                },
                1.,
            ),
        );
        c.text(
            if filtering && s.listing.is_some() {
                "清除筛选"
            } else {
                "选择文件夹"
            },
            &g.filename,
            choose,
            color(0xffffff, 1.),
        );
    }
    let hovered = s.hover;
    let hint = if s.opening {
        "正在打开…"
    } else if let Some(msg) = s.notice {
        msg
    } else if s.pending {
        "正在加载…"
    } else {
        match hovered {
            Some(Hit::View) => {
                if grid.list {
                    "切换到网格"
                } else {
                    "切换到列表"
                }
            }
            Some(Hit::Exit) => "退出全部卡片",
            Some(Hit::Add) => "新建卡片",
            Some(Hit::Edit) => "修改卡片名称",
            Some(Hit::Lock) => {
                if s.locked {
                    "解锁位置与大小"
                } else {
                    "锁定位置与大小"
                }
            }
            Some(Hit::Fold) => "折叠卡片",
            Some(Hit::Folder) => "选择文件夹",
            Some(Hit::Search) => "搜索、配色与吸附",
            Some(Hit::Sort) if grid.count > 0 => "切换排序方式",
            Some(Hit::Refresh) if s.path.is_some() => "重新读取文件夹",
            Some(Hit::Close) => "关闭卡片",
            Some(Hit::Track) => "拖动滚动条",
            _ => "",
        }
    };
    let label = if !hint.is_empty() {
        hint.to_owned()
    } else if s.listing.is_some() && !s.stats.live {
        "实时更新不可用 · 请手动刷新".into()
    } else if let Some(file) = s
        .listing
        .as_ref()
        .and_then(|list| s.selected.index().and_then(|i| list.at(i)))
    {
        file.name.to_string_lossy().into_owned()
    } else if let Some(list) = &s.listing {
        if filtering {
            format!(
                "{} / {} 项 · {}",
                grid.count,
                list.items.len(),
                s.saved.filter
            )
        } else if list.skipped > 0 {
            format!("{} 个项目 · {} 个未显示", grid.count, list.skipped)
        } else {
            if grid.max_row > 0 {
                let range = grid.visible();
                format!("{} – {} / {} 项", range.start + 1, range.end, grid.count)
            } else {
                format!("{} 个项目", grid.count)
            }
        }
    } else if s.path.is_some() {
        "可刷新或更换文件夹".into()
    } else {
        "仅支持本地文件夹".into()
    };
    c.text(&label, &g.label, rect(20., h - 38., w - 214., 34.), dim);
}
