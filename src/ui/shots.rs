//! 离屏渲染：使用 CPUI 自带的 `Offscreen` 在内存中真实渲染每个页面并导出 PNG。
//! 用于自动化 UI 冒烟测试、生成 README 截图，且无需用户桌面环境配合。

use std::path::Path;

use cpui::{Appearance, Context, Offscreen, Theme};

use super::{HutaoApp, Page};

pub fn render_screenshots(
    app: &mut HutaoApp,
    out_dir: &Path,
    dark: bool,
) -> Result<Vec<std::path::PathBuf>, String> {
    std::fs::create_dir_all(out_dir).map_err(|e| e.to_string())?;
    let accent =
        cpui::Color::hex(super::ACCENT_HEX[app.settings.accent_index % super::ACCENT_HEX.len()]);
    let base_theme = if dark { Theme::dark() } else { Theme::light() }
        .with_accent(accent)
        .with_radius(8.0);
    let mut ctx = Context::new(base_theme);
    let appearance = if dark {
        Appearance::Dark
    } else {
        Appearance::Light
    };
    app.settings.appearance_dark = dark;
    // 直接驱动 Context，让首帧的主题设置和 locale 生效
    app.initial_page_done = true;
    let light_theme = Theme::light().with_accent(accent).with_radius(8.0);
    let dark_theme = Theme::dark().with_accent(accent).with_radius(8.0);
    ctx.set_themes(light_theme, dark_theme);
    ctx.set_appearance(appearance);

    let mut target = Offscreen::new(1320.0, 840.0, 1.0).map_err(|e| e.to_string())?;
    let pages = [
        (Page::Home, "01-home"),
        (Page::Gacha, "02-gacha-overview"),
        (Page::Launch, "03-launch"),
        (Page::DailyNote, "04-daily-note"),
        (Page::Settings, "05-settings"),
    ];

    let mut written = Vec::new();
    for (page, stem) in pages {
        app.page = page;
        // 多跑几帧让入场动画稳定、初始 toast 清空
        for _ in 0..8 {
            ctx.frame(&mut target, app);
        }
        // 再切到 Gacha 页的其他 tab 供调用者需要时使用
        let snap = target.snapshot();
        let path = out_dir.join(format!("{stem}.png"));
        write_snapshot_png(snap, &path)?;
        written.push(path);
    }

    app.page = Page::Gacha;
    app.gacha_tab = super::GachaTab::FiveStars;
    for _ in 0..8 {
        ctx.frame(&mut target, app);
    }
    let snap = target.snapshot();
    let path = out_dir.join("06-gacha-five-stars.png");
    write_snapshot_png(snap, &path)?;
    written.push(path);

    app.gacha_tab = super::GachaTab::History;
    for _ in 0..8 {
        ctx.frame(&mut target, app);
    }
    let snap = target.snapshot();
    let path = out_dir.join("07-gacha-history.png");
    write_snapshot_png(snap, &path)?;
    written.push(path);

    Ok(written)
}

pub fn write_snapshot_png(snap: &cpui::Snapshot, path: &Path) -> Result<(), String> {
    let mut rgba = Vec::with_capacity((snap.width * snap.height * 4) as usize);
    for &px in &snap.pixels {
        // CPUI 像素格式为 0xAARRGGBB（不透明背景下 A = 0xFF）
        rgba.push(((px >> 16) & 0xFF) as u8);
        rgba.push(((px >> 8) & 0xFF) as u8);
        rgba.push((px & 0xFF) as u8);
        rgba.push(((px >> 24) & 0xFF) as u8);
    }

    let file = std::fs::File::create(path).map_err(|e| e.to_string())?;
    let mut encoder = png::Encoder::new(std::io::BufWriter::new(file), snap.width, snap.height);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    let mut writer = encoder.write_header().map_err(|e| e.to_string())?;
    writer.write_image_data(&rgba).map_err(|e| e.to_string())?;
    Ok(())
}
