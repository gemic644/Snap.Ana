//! 离屏渲染：使用 CPUI 自带的 `Offscreen` 在内存中真实渲染每个页面并导出 PNG。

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
    let mut light_theme = Theme::light().with_accent(accent).with_radius(8.0);
    light_theme.background = cpui::Color::hex(0xf6f6f6);
    light_theme.surface = cpui::Color::hex(0xffffff);
    light_theme.muted = cpui::Color::hex(0xf1f2f4);
    light_theme.border = cpui::Color::hex(0xe6e7eb);
    let base_theme = if dark {
        Theme::dark()
    } else {
        light_theme.clone()
    };
    let mut ctx = Context::new(base_theme);
    let appearance = if dark {
        Appearance::Dark
    } else {
        Appearance::Light
    };
    app.settings.appearance_dark = dark;
    app.initial_page_done = true;
    let dark_theme = Theme::dark().with_accent(accent).with_radius(8.0);
    ctx.set_themes(light_theme, dark_theme);
    ctx.set_appearance(appearance);

    let mut target = Offscreen::new(1600.0, 956.0, 1.0).map_err(|e| e.to_string())?;
    let pages = [
        (Page::Home, "01-home"),
        (Page::Gacha, "02-gacha-overview"),
        (Page::Endgame, "03-endgame"),
        (Page::Characters, "04-characters"),
        (Page::Backpack, "05-backpack"),
        (Page::Achievements, "06-achievements"),
        (Page::Wiki, "07-wiki"),
        (Page::Cultivation, "08-cultivation"),
        (Page::DailyNote, "09-daily-note"),
        (Page::Services, "10-services"),
        (Page::Launch, "12-launch"),
        (Page::Unlocker, "13-injection"),
        (Page::Plugins, "14-plugins"),
        (Page::Feedback, "15-feedback"),
        (Page::Settings, "16-settings"),
    ];

    let mut written = Vec::new();
    let saved_island_enabled = app.unlocker_options.enabled;
    for (page, stem) in pages {
        app.page = page;
        match page {
            Page::Launch => app.launch_tab = 0,
            Page::Unlocker => {
                // 截图展示「注入」开启后的完整可交互网格（仅内存态，不落库）
                app.launch_tab = 2;
                app.unlocker_options.enabled = true;
            }
            _ => {}
        }
        for _ in 0..6 {
            ctx.frame(&mut target, app);
        }
        let snap = target.snapshot();
        let path = out_dir.join(format!("{stem}.png"));
        write_snapshot_png(snap, &path)?;
        written.push(path);

        if page == Page::Unlocker {
            // 额外导出「自定义启动」标签截图
            app.page = Page::Launch;
            app.launch_tab = 1;
            for _ in 0..6 {
                ctx.frame(&mut target, app);
            }
            let snap = target.snapshot();
            let path = out_dir.join("12b-custom-launch.png");
            write_snapshot_png(snap, &path)?;
            written.push(path);
        }
    }
    app.unlocker_options.enabled = saved_island_enabled;

    Ok(written)
}

pub fn write_snapshot_png(snap: &cpui::Snapshot, path: &Path) -> Result<(), String> {
    let mut rgba = Vec::with_capacity((snap.width * snap.height * 4) as usize);
    for &px in &snap.pixels {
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
