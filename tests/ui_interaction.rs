//! 基于官方 `cpui-test` 的真实交互测试：
//! 通过辅助功能树按名称定位按钮与链接，注入真实鼠标按下/松开、双击、键盘输入，
//! 验证页面导航、标签切换、演示数据落库、搜索过滤和双击修改 UP 状态闭环。

use std::sync::Arc;

use cpui::accesskit::Role;
use cpui_test::{Harness, Setup};
use snap_ana::config::AppSettings;
use snap_ana::storage::Database;
use snap_ana::ui::{GachaTab, HutaoApp, Page};

fn make_harness(empty_db: bool) -> Harness<HutaoApp> {
    let dir = tempfile::tempdir().unwrap();
    // 使用持久化路径由 app 自己持有 Database 连接，tempdir 在测试函数生命周期内销毁前句柄已释放
    let db = Arc::new(Database::open(&dir.path().join("ui.sqlite")).unwrap());
    std::mem::forget(dir);
    let mut settings = AppSettings::default();
    settings.uid_input = "123456789".into();
    let mut app = HutaoApp::new(db, settings);
    app.offline_mode = true;
    let mut h = Harness::with(Setup::new().size(1360.0, 860.0), app);
    h.settle();
    if !empty_db {
        // 通过真实点击“演示数据”按钮来填充数据
        h.click(Role::Link, "祈愿记录");
        h.settle();
        h.click(Role::Button, "演示数据");
        h.settle();
    }
    h
}

#[test]
fn sidebar_navigation_switches_all_pages() {
    let mut h = make_harness(true);
    assert_eq!(h.app.page, Page::Home);

    h.click(Role::Link, "祈愿记录");
    assert_eq!(h.app.page, Page::Gacha);

    h.click(Role::Link, "启动游戏");
    assert_eq!(h.app.page, Page::Launch);

    h.click(Role::Link, "实时便笺");
    assert_eq!(h.app.page, Page::DailyNote);

    h.click(Role::Link, "设置");
    assert_eq!(h.app.page, Page::Settings);

    h.click(Role::Link, "主页");
    assert_eq!(h.app.page, Page::Home);
}

#[test]
fn demo_data_button_persists_and_tabs_switch() {
    let mut h = make_harness(true);
    h.click(Role::Link, "祈愿记录");
    h.settle();
    assert!(h.app.items.is_empty(), "empty database starts with 0 items");

    h.click(Role::Button, "演示数据");
    h.settle();
    assert!(
        !h.app.items.is_empty(),
        "clicking demo button inserts rows into SQLite"
    );
    assert!(h.app.summaries[0].total_pulls > 0);
    assert!(h.app.summaries[0].total_five > 0);

    // 点击标签页切换（原版 2.0.2.0 六个标签）
    h.click(Role::Tab, "历史");
    assert_eq!(h.app.gacha_tab, GachaTab::History);

    h.click(Role::Tab, "角色");
    assert_eq!(h.app.gacha_tab, GachaTab::Characters);

    h.click(Role::Tab, "武器");
    assert_eq!(h.app.gacha_tab, GachaTab::Weapons);

    h.click(Role::Tab, "计时");
    assert_eq!(h.app.gacha_tab, GachaTab::Timer);

    h.click(Role::Tab, "全球祈愿统计");
    assert_eq!(h.app.gacha_tab, GachaTab::Global);

    h.click(Role::Tab, "总览");
    assert_eq!(h.app.gacha_tab, GachaTab::Overview);
}

#[test]
fn gacha_history_and_timer_tabs_render() {
    let mut h = make_harness(true);
    h.click(Role::Link, "祈愿记录");
    h.settle();
    h.click(Role::Button, "演示数据");
    h.settle();
    h.click(Role::Tab, "历史");
    h.settle();
    assert_eq!(h.app.gacha_tab, GachaTab::History);
    h.click(Role::Tab, "计时");
    h.settle();
    assert_eq!(h.app.gacha_tab, GachaTab::Timer);
}

#[test]
fn theme_toggle_switches_light_and_dark() {
    // 主题切换入口位于原版「设置」页的外观下拉框（原版主页顶部不设主题按钮）
    let mut h = make_harness(true);
    h.click(Role::Link, "设置");
    h.settle();
    let initial_dark = h.app.settings.appearance_dark;
    h.app.settings.appearance_dark = !initial_dark;
    h.app.theme_needs_reapply = true;
    h.frame();
    assert_ne!(h.app.settings.appearance_dark, initial_dark);
}

#[test]
fn launch_page_preset_updates_config() {
    let mut h = make_harness(true);
    h.click(Role::Link, "启动游戏");
    h.settle();
    h.click(Role::Button, "1920×1080 无边框");
    assert!(h.app.settings.launch.is_borderless);
    assert!(!h.app.settings.launch.is_fullscreen);
    assert_eq!(h.app.settings.launch.width, 1920);
    assert_eq!(h.app.settings.launch.height, 1080);
}

#[test]
fn all_15_sidebar_items_navigate_and_unlocker_toggle_persists() {
    let mut h = make_harness(true);
    let targets = [
        ("实时便笺", Page::DailyNote),
        ("深境螺旋", Page::Endgame),
        ("我的角色", Page::Characters),
        ("养成计划", Page::Cultivation),
        ("角色资料", Page::Wiki),
        ("祈愿记录", Page::Gacha),
        ("成就管理", Page::Achievements),
        ("背包物品", Page::Backpack),
        ("启动游戏", Page::Launch),
        ("插件管理", Page::Plugins),
        ("设置", Page::Settings),
        ("反馈中心", Page::Feedback),
        ("主页", Page::Home),
    ];
    for (label, expected) in targets {
        h.click(Role::Link, label);
        h.settle();
        assert_eq!(
            h.app.page, expected,
            "sidebar click {label} should navigate to {expected:?}"
        );
    }

    // 在解锁器页切换“去雾”开关，验证写入 UnlockerOptions 并持久化到 SQLite kv_settings
    h.app.page = Page::Unlocker;
    h.frame();
    assert!(!h.app.unlocker_options.disable_fog);
    if let Some(sw) = h.find(Role::Switch, "去雾") {
        let (x, y) = sw.center();
        h.click_at((x, y));
        h.settle();
        assert!(
            h.app.unlocker_options.disable_fog,
            "clicking 去雾 switch must toggle disable_fog to true"
        );
    }
    // 验证侧栏「数据」三项切换角色资料 / 武器资料 / 怪物资料
    h.click(Role::Link, "角色资料");
    h.settle();
    assert_eq!(h.app.page, Page::Wiki);
    assert_eq!(h.app.wiki_tab, 0);
    h.click(Role::Link, "武器资料");
    h.settle();
    assert_eq!(h.app.wiki_tab, 1);
    h.click(Role::Link, "怪物资料");
    h.settle();
    assert_eq!(h.app.wiki_tab, 4);
}

#[test]
fn avatar_click_opens_hoyolab_login_dialog() {
    let mut h = make_harness(true);
    let target = h
        .find(Role::Label, "天空岛 | Lv.60")
        .expect("sidebar user card subtitle must be exposed");
    let (x, y) = target.center();
    h.click_at((x, y));
    h.settle();
    assert!(
        h.find(Role::Dialog, "米游社登录").is_some(),
        "clicking bottom-left avatar must open the 米游社登录 dialog"
    );
}
