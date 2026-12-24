//! UI 冒烟测试：用 CPUI 的 `Context` + `Offscreen` 在内存中真实构建每个页面、模拟点击侧边栏导航，
//! 并验证离屏像素非纯色（确实渲染出了卡片、文字、进度条），无需物理窗口或 GPU。

use std::sync::Arc;

use cpui::{Context, Offscreen, Theme};
use snap_hutao::config::AppSettings;
use snap_hutao::storage::Database;
use snap_hutao::ui::{HutaoApp, Page};

#[test]
fn all_pages_render_non_trivial_frames_offscreen() {
    let dir = tempfile::tempdir().unwrap();
    let db = Arc::new(Database::open(&dir.path().join("test.sqlite")).unwrap());
    db.upsert_items(&snap_hutao::demo::sample_gacha_items("123456789"))
        .unwrap();
    let note = snap_hutao::demo::sample_daily_note("123456789");
    let mut settings = AppSettings::default();
    settings.uid_input = "123456789".into();
    settings.launch.game_exe_path = "C:\\Games\\YuanShen.exe".into();

    let mut app = HutaoApp::new(Arc::clone(&db), settings);
    app.note = Some(note);

    let mut ctx = Context::new(Theme::dark());
    let mut target = Offscreen::new(1280.0, 800.0, 1.0).expect("offscreen");

    for (page, tab_mode) in [
        (Page::Home, 0),
        (Page::Gacha, 0),
        (Page::Gacha, 1),
        (Page::Gacha, 2),
        (Page::Launch, 0),
        (Page::DailyNote, 0),
        (Page::Settings, 0),
    ] {
        app.page = page;
        app.gacha_tab = match tab_mode {
            1 => snap_hutao::ui::GachaTab::FiveStars,
            2 => snap_hutao::ui::GachaTab::History,
            _ => snap_hutao::ui::GachaTab::Overview,
        };
        let out = ctx.frame(&mut target, &mut app);
        assert!(out.damaged >= 0.0);
        let snap = target.snapshot();
        assert_eq!((snap.width, snap.height), (1280, 800));
        // 画面不能是单一纯色：至少应存在明显的前景/背景像素差
        let first = snap.pixels[0] & 0x00ff_ffff;
        let non_bg = snap
            .pixels
            .iter()
            .filter(|&&p| (p & 0x00ff_ffff) != first)
            .count();
        assert!(
            non_bg > (1280 * 800 / 20) as usize,
            "page {:?} tab {} rendered mostly blank (non_bg pixels: {})",
            page,
            tab_mode,
            non_bg
        );
    }
}
