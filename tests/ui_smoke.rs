//! 全部 15 个页面的 CPUI 离屏渲染冒烟测试：
//! 验证空数据库初始态与填充演示数据态下，每一页都能完整渲染出非纯色像素界面（不 panic、不空白）。

use std::sync::Arc;

use cpui::{Context, Offscreen};
use snap_ana::config::AppSettings;
use snap_ana::storage::Database;
use snap_ana::ui::{GachaTab, HutaoApp, Page};

fn populate_demo(app: &mut HutaoApp) {
    let items = snap_ana::demo::sample_gacha_items("123456789");
    app.db.upsert_items(&items).unwrap();
    app.uid_filter = Some("123456789".into());
    app.reload_archives_and_items();
    app.note = Some(snap_ana::demo::sample_daily_note("123456789"));

    app.abyss_report = Some(snap_ana::game_record::demo_abyss());
    app.combat_report = Some(snap_ana::game_record::demo_role_combat());
    app.hard_challenge_report = Some(snap_ana::game_record::demo_hard_challenge());
    app.ledger_report = Some(snap_ana::game_record::demo_ledger());
    app.calendar_items = snap_ana::game_record::demo_calendar();
    app.act_calendar = Some(snap_ana::game_record::demo_act_calendar());

    app.char_details = snap_ana::account::demo_character_details();
    app.char_list = snap_ana::account::demo_characters();
    app.player_profile = Some(snap_ana::account::demo_profile());

    app.sign_in_status = Some(snap_ana::signin::demo_sign_in());
    app.announcements = snap_ana::announcement::demo_announcements();
    if let Some(first) = app.announcements.first() {
        app.selected_ann_id = first.id;
        app.selected_ann_content = format!("{}：版本更新内容示例。", first.title);
    }

    let conn_db = app.db.clone();
    let demo_ach = snap_ana::interchange::demo_achievements();
    app.with_db_conn(|c| {
        snap_ana::interchange::save_achievement_archive(
            c,
            &snap_ana::interchange::AchievementArchive {
                name: "演示成就".into(),
                items: demo_ach,
                updated_at: "2026-12-25 00:00:00".into(),
            },
        )
    })
    .unwrap();
    app.achievement_archives = app
        .with_db_conn(snap_ana::interchange::list_achievement_archives)
        .unwrap();
    app.achievement_archive_sel = "演示成就".into();

    app.with_db_conn(|c| {
        snap_ana::interchange::save_material_counts(
            c,
            &snap_ana::interchange::demo_material_counts(),
        )
    })
    .unwrap();
    app.backpack_summary_note = "已导入演示背包库存（125 种材料）".into();
    let _ = conn_db;

    app.community_rates = snap_ana::community::demo_rates();
}

fn set_launch_path(app: &mut HutaoApp) {
    app.settings.launch.game_exe_path =
        "D:\\Games\\Genshin Impact\\Genshin Impact Game\\YuanShen.exe".into();
}

#[test]
fn all_15_pages_render_in_empty_and_populated_states() {
    let data_dir = tempfile::tempdir().unwrap();
    std::env::set_var("SNAP_HUTAO_DATA_DIR", data_dir.path());
    let dir = tempfile::tempdir().unwrap();
    let db = Arc::new(Database::open(&dir.path().join("ui.sqlite")).unwrap());
    let mut app = HutaoApp::new(db, AppSettings::default());
    app.settings.auto_check_update = false;
    app.offline_mode = true;
    set_launch_path(&mut app);

    let pages = [
        Page::Home,
        Page::Feedback,
        Page::Gacha,
        Page::Endgame,
        Page::Characters,
        Page::Backpack,
        Page::Achievements,
        Page::Wiki,
        Page::Cultivation,
        Page::DailyNote,
        Page::Services,
        Page::Launch,
        Page::Unlocker,
        Page::Plugins,
        Page::Settings,
    ];

    for populated in [false, true] {
        if populated {
            populate_demo(&mut app);
            app.settings.launch.game_exe_path =
                "D:\\Games\\Genshin Impact\\Genshin Impact Game\\YuanShen.exe".into();
        }

        for dark in [false, true] {
            app.settings.appearance_dark = dark;
            let (light, dark_t) = app.themes();
            let mut ctx = Context::new(if dark { dark_t.clone() } else { light.clone() });
            let mut target = Offscreen::new(1600.0, 956.0, 1.0).expect("offscreen");
            ctx.set_themes(light, dark_t);
            ctx.set_appearance(if dark {
                cpui::Appearance::Dark
            } else {
                cpui::Appearance::Light
            });

            for page in pages {
                app.page = page;
                if page == Page::Gacha {
                    for tab in [
                        GachaTab::Overview,
                        GachaTab::History,
                        GachaTab::Characters,
                        GachaTab::Weapons,
                        GachaTab::Timer,
                        GachaTab::Global,
                    ] {
                        app.gacha_tab = tab;
                        for _ in 0..3 {
                            ctx.frame(&mut target, &mut app);
                        }
                    }
                    app.gacha_tab = GachaTab::Overview;
                } else if page == Page::Endgame {
                    for tab in 0..6usize {
                        app.endgame_tab = tab;
                        for _ in 0..2 {
                            ctx.frame(&mut target, &mut app);
                        }
                    }
                    app.endgame_tab = 0;
                } else {
                    for _ in 0..4 {
                        ctx.frame(&mut target, &mut app);
                    }
                }

                let snap = target.snapshot();
                assert_eq!((snap.width, snap.height), (1600, 956));
                let bg = snap.pixels[0] & 0x00ff_ffff;
                let non_bg = snap
                    .pixels
                    .iter()
                    .filter(|&&p| (p & 0x00ff_ffff) != bg)
                    .count();
                assert!(
                    non_bg > 10_000,
                    "page {:?} populated={} dark={} rendered mostly blank ({non_bg} non-bg px)",
                    page,
                    populated,
                    dark
                );
            }
        }
    }
}
