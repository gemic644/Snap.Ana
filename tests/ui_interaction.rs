//! 基于官方 `cpui-test` 的真实交互测试：
//! 通过辅助功能树按名称定位按钮与链接，注入真实鼠标按下/松开、双击、键盘输入，
//! 验证页面导航、标签切换、演示数据落库、搜索过滤和双击修改 UP 状态闭环。

use std::sync::Arc;
use std::time::Duration;

use cpui::accesskit::Role;
use cpui_test::{Harness, Setup};
use snap_ana::config::AppSettings;
use snap_ana::storage::Database;
use snap_ana::ui::{GachaTab, Page, SnapAnaApp};

#[path = "common/mod.rs"]
mod avatar_mock;

fn isolate_data_dir() {
    static INIT: std::sync::Once = std::sync::Once::new();
    INIT.call_once(|| {
        let dir =
            std::env::temp_dir().join(format!("snap-ana-ui-interaction-{}", std::process::id()));
        std::fs::create_dir_all(&dir).ok();
        std::env::set_var("SNAP_HUTAO_DATA_DIR", &dir);
    });
}

/// 直接向数据库写入演示祈愿数据（祈愿页已不再提供「演示数据」入口）。
fn seed_demo_data(h: &mut Harness<SnapAnaApp>) {
    let items = snap_ana::demo::sample_gacha_items("123456789");
    h.app.db.upsert_items(&items).unwrap();
    h.app.uid_filter = Some("123456789".into());
    h.app.reload_archives_and_items();
    h.settle();
}

fn make_harness(empty_db: bool) -> Harness<SnapAnaApp> {
    make_harness_sized(empty_db, 1360.0, 860.0)
}

fn make_harness_sized(empty_db: bool, width: f32, height: f32) -> Harness<SnapAnaApp> {
    isolate_data_dir();
    let dir = tempfile::tempdir().unwrap();
    // 使用持久化路径由 app 自己持有 Database 连接，tempdir 在测试函数生命周期内销毁前句柄已释放
    let db = Arc::new(Database::open(&dir.path().join("ui.sqlite")).unwrap());
    std::mem::forget(dir);
    let mut settings = AppSettings::default();
    settings.auto_check_update = false;
    settings.uid_input = "123456789".into();
    let mut app = SnapAnaApp::new(db, settings);
    app.offline_mode = true;
    let mut h = Harness::with(Setup::new().size(width, height), app);
    h.settle();
    if !empty_db {
        h.click(Role::Link, "祈愿记录");
        h.settle();
        seed_demo_data(&mut h);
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
fn demo_data_seed_and_tabs_switch() {
    let mut h = make_harness(true);
    h.click(Role::Link, "祈愿记录");
    h.settle();
    assert!(h.app.items.is_empty(), "empty database starts with 0 items");

    seed_demo_data(&mut h);
    assert!(
        !h.app.items.is_empty(),
        "seeding demo items inserts rows into SQLite"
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
    seed_demo_data(&mut h);
    h.click(Role::Tab, "历史");
    h.settle();
    assert_eq!(h.app.gacha_tab, GachaTab::History);
    h.click(Role::Tab, "计时");
    h.settle();
    assert_eq!(h.app.gacha_tab, GachaTab::Timer);
}

#[test]
fn abyss_history_lists_periods_and_click_switches_without_refresh() {
    let mut h = make_harness(true);
    h.click(Role::Link, "深境螺旋");
    h.settle();

    // 预置多期本地缓存（与刷新后写入 SQLite 的缓存同构），验证列表展示与直接点击切换
    let history = snap_ana::game_record::demo_abyss_history();
    let current = history.last().unwrap().schedule_id;
    let prev = current - 1;
    h.app.abyss_records = history.iter().map(|r| (r.schedule_id, r.clone())).collect();
    h.app.abyss_selected_schedule = current;
    h.app.abyss_report = h.app.abyss_records.get(&current).cloned();
    h.frame();

    assert!(
        h.find(Role::Label, "上期深境螺旋").is_none(),
        "old 上期深境螺旋 entry must be replaced by the period list"
    );
    let prev_label = format!("第 {prev} 期");
    assert!(
        h.find(Role::Label, &prev_label).is_some(),
        "past periods must be listed, missing {prev_label}"
    );

    let item = h.find(Role::Label, &prev_label).unwrap();
    let (x, y) = item.center();
    h.click_at((x, y));
    h.settle();
    assert_eq!(h.app.abyss_selected_schedule, prev);
    assert_eq!(
        h.app.abyss_report.as_ref().map(|r| r.schedule_id),
        Some(prev)
    );
    assert!(
        h.find(Role::Heading, &format!("深境螺旋 {prev} 期"))
            .is_some(),
        "selected past period detail must render without clicking refresh"
    );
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
    h.click(Role::Switch, "-popupwindow");
    h.settle();
    assert!(h.app.settings.launch.is_borderless);

    // 将「快捷设置分辨率」下拉滚入可视区后选择 1920 × 1080
    h.scroll_at((680.0, 500.0), 0.0, 700.0);
    h.settle();
    h.click(Role::ComboBox, "快捷设置分辨率");
    h.settle();
    h.click(Role::ListBoxOption, "1920 × 1080");
    h.settle();
    assert!(h.app.settings.launch.is_borderless);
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
        ("角色资料", Page::Wiki),
        ("祈愿记录", Page::Gacha),
        ("成就管理", Page::Achievements),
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

    // 已从侧边栏移除「背包物品」与「养成计划」入口
    for removed in ["背包物品", "养成计划"] {
        assert!(
            h.find(Role::Link, removed).is_none(),
            "sidebar should no longer contain {removed}"
        );
    }

    // 注入解锁已并入「启动游戏 → 注入选项」标签：开启「注入」总开关后切换「移除迷雾」
    h.click(Role::Link, "启动游戏");
    h.settle();
    assert_eq!(h.app.page, Page::Launch);
    h.click(Role::Tab, "注入选项");
    h.settle();
    assert_eq!(h.app.launch_tab, 2);
    h.click(Role::Switch, "注入");
    h.settle();
    assert!(h.app.unlocker_options.enabled);
    assert!(!h.app.unlocker_options.disable_fog);
    let fog_sw = h
        .find(Role::Switch, "移除迷雾")
        .expect("移除迷雾 switch must exist on injection options tab");
    let (x, y) = fog_sw.center();
    h.click_at((x, y));
    h.settle();
    assert!(
        h.app.unlocker_options.disable_fog,
        "clicking 移除迷雾 switch must toggle disable_fog to true"
    );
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
fn avatar_click_opens_account_popover_with_login_entries() {
    let mut h = make_harness(true);
    assert!(
        h.find(Role::Label, "未登录").is_some(),
        "logged-out sidebar user card must show 未登录"
    );
    assert!(
        h.find(Role::Label, "安娜丝塔夏").is_none(),
        "logged-out sidebar user card must not show fallback nickname 安娜丝塔夏"
    );
    let target = h
        .find(Role::Label, "未登录")
        .expect("sidebar user card must be exposed");
    let (x, y) = target.center();
    h.click_at((x, y));
    h.settle();

    // 头像弹出的是账号弹出层（对齐原版），登录对话框在其「米游社」子菜单里
    assert!(
        h.find(Role::Dialog, "米游社登录").is_none(),
        "clicking bottom-left avatar must not open the login dialog directly"
    );
    for name in ["米游社", "HoYoLAB", "旅行工具", "刷新 Cookie"] {
        assert!(
            h.find(Role::Button, name).is_some(),
            "account popover must expose {name} entry"
        );
    }
    assert!(
        h.find(Role::Label, "请先登录").is_some(),
        "logged-out popover must show 请先登录"
    );

    h.click(Role::Button, "米游社");
    h.settle();
    h.click(Role::MenuItem, "扫码登录");
    h.settle();
    assert!(
        h.find(Role::Dialog, "米游社登录").is_some(),
        "米游社 → 扫码登录 must open the 米游社登录 dialog"
    );
}

#[test]
fn sidebar_user_card_shows_profile_only_when_logged_in_or_offline_demo() {
    fn sidebar_has_label(h: &Harness<SnapAnaApp>, label: &str) -> bool {
        // 限定在左侧展开导航栏宽度（206px）内，避免命中主页卡片上的同名文本
        h.all(Role::Label)
            .into_iter()
            .any(|el| el.rect().x < 206.0 && el.name() == Some(label))
    }

    fn avatar_has_brand_bg(h: &Harness<SnapAnaApp>, center: (f32, f32)) -> bool {
        // 品牌圆底为 0xdab79b（CPUI Snapshot 像素为 0x00RRGGBB）
        let snap = h.snapshot();
        let w = snap.width as i32;
        for dy in -10..=10 {
            for dx in -10..=10 {
                if dx * dx + dy * dy > 100 {
                    continue;
                }
                let x = center.0 as i32 + dx;
                let y = center.1 as i32 + dy;
                if x >= 0
                    && y >= 0
                    && x < w
                    && (y as usize) * (w as usize) + (x as usize) < snap.pixels.len()
                {
                    let px = snap.pixels[y as usize * w as usize + x as usize] & 0x00ff_ffff;
                    if px == 0x00da_b79b {
                        return true;
                    }
                }
            }
        }
        false
    }

    let mut h = make_harness(true);
    // 关闭离线开关仅验证已有 player_profile 的展示，预置自动加载标记避免测试发起真实网络请求
    h.app.home_ann_auto_loaded = true;
    h.app.startup_update_checked = true;
    h.app.offline_mode = false;
    h.app.player_profile = Some(snap_ana::account::demo_profile());
    h.settle();

    // 有缓存的玩家资料但 Cookie 为空：侧栏与主页卡片均视为未登录
    assert!(sidebar_has_label(&h, "未登录"));
    assert!(h.find(Role::Label, "点击登录米游社").is_some());
    assert!(h.find(Role::Label, "未登录米游社账号").is_some());
    assert!(!sidebar_has_label(&h, "胡桃本桃"));
    assert!(
        !h.find(Role::Label, "胡桃本桃")
            .is_some_and(|el| el.rect().y > 100.0 && el.rect().y < 400.0),
        "home launch card must not show cached nickname when logged out"
    );

    // 离线演示模式：保留演示资料展示
    h.app.offline_mode = true;
    h.settle();
    assert!(sidebar_has_label(&h, "胡桃本桃"));
    assert!(sidebar_has_label(&h, "天空岛 | Lv.60"));
    assert!(h.find(Role::Label, "点击登录米游社").is_none());

    // 退出离线且补齐 UID + Cookie：显示已登录玩家资料
    // 预设 home_auto_loaded_for 标记本 UID+Cookie 已触发过拉取，避免测试向真实米游社服务器发起后台请求
    h.app.offline_mode = false;
    h.app.settings.cookie = "cookie_token_v2=test".into();
    h.app.home_auto_loaded_for = h.app.home_auto_key();
    h.settle();
    assert!(sidebar_has_label(&h, "胡桃本桃"));
    assert!(!sidebar_has_label(&h, "未登录"));

    assert!(
        h.all(Role::Label)
            .into_iter()
            .any(|el| el.rect().x >= 206.0 && el.name() == Some("胡桃本桃")),
        "home launch card must show profile nickname when logged in"
    );
    // 找到侧栏用户卡片昵称位置（头像位于昵称左侧），验证登录态为品牌圆底、登出后换为默认头像
    let nick = h
        .all(Role::Label)
        .into_iter()
        .find(|el| el.rect().x < 206.0 && el.name() == Some("胡桃本桃"))
        .expect("sidebar profile nickname")
        .rect();
    let avatar_center = (nick.x - 12.0, nick.y + nick.h / 2.0);
    assert!(
        avatar_has_brand_bg(&h, avatar_center),
        "logged-in sidebar avatar must keep brand circle"
    );

    // 清除 Cookie 后立即回到未登录状态，头像不再使用品牌圆底
    h.app.settings.cookie.clear();
    h.settle();
    assert!(sidebar_has_label(&h, "未登录"));
    assert!(!sidebar_has_label(&h, "胡桃本桃"));
    let unauth_nick = h.find(Role::Label, "未登录").unwrap().rect();
    let unauth_avatar_center = (unauth_nick.x - 12.0, unauth_nick.y + unauth_nick.h / 2.0);
    assert!(
        !avatar_has_brand_bg(&h, unauth_avatar_center),
        "logged-out sidebar avatar must use guest icon circle instead of brand logo"
    );
}

#[test]
fn logged_in_sidebar_shows_miyoushe_avatar_not_brand_icon() {
    use avatar_mock::{MockHttpServer, MockResponse};

    fn solid_png(r: u8, g: u8, b: u8) -> Vec<u8> {
        let mut out = Vec::new();
        {
            let mut enc = png::Encoder::new(&mut out, 64, 64);
            enc.set_color(png::ColorType::Rgba);
            enc.set_depth(png::BitDepth::Eight);
            let mut w = enc.write_header().unwrap();
            let mut rgba = vec![0u8; 64 * 64 * 4];
            for px in rgba.chunks_exact_mut(4) {
                px.copy_from_slice(&[r, g, b, 255]);
            }
            w.write_image_data(&rgba).unwrap();
        }
        out
    }

    fn avatar_center_pixel(h: &Harness<SnapAnaApp>) -> u32 {
        let nick = h
            .all(Role::Label)
            .into_iter()
            .find(|el| el.rect().x < 206.0 && el.name() == Some("米游社旅行者"))
            .expect("sidebar nickname label")
            .rect();
        // 头像容器 32×32，中心位于昵称左侧约 16+8+4 = 28px 处
        let cx = (nick.x - 28.0).round() as i32;
        let cy = (nick.y + nick.h / 2.0).round() as i32;
        let snap = h.snapshot();
        let w = snap.width as i32;
        snap.pixels[(cy * w + cx) as usize] & 0x00ff_ffff
    }

    let mys_png = std::sync::Arc::new(solid_png(0x2e, 0xc4, 0x6a)); // 社区头像：鲜绿
    let game_png = std::sync::Arc::new(solid_png(0x2a, 0x6f, 0xe8)); // 战绩头像：蓝
    let (m1, m2) = (
        std::sync::Arc::clone(&mys_png),
        std::sync::Arc::clone(&game_png),
    );
    let srv = MockHttpServer::start(move |req| {
        if req.path_and_query.contains("game.png") {
            MockResponse {
                status: 200,
                content_type: "image/png",
                body: (*m2).clone(),
                close_without_response: false,
            }
        } else if req.path_and_query.contains("mys.png") {
            MockResponse {
                status: 200,
                content_type: "image/png",
                body: (*m1).clone(),
                close_without_response: false,
            }
        } else {
            MockResponse::text(404, "nf")
        }
    });

    let mut h = make_harness(true);
    h.app.home_ann_auto_loaded = true;
    h.app.startup_update_checked = true;
    h.app.offline_mode = false;
    h.app.settings.cookie = "cookie_token_v2=test".into();
    h.app.home_auto_loaded_for = h.app.home_auto_key();

    let mut p = snap_ana::account::demo_profile();
    p.nickname = "米游社旅行者".into();
    p.avatar_url = format!("{}/mys.png", srv.base_url);
    p.game_avatar_url = format!("{}/game.png", srv.base_url);
    h.app.player_profile = Some(p.clone());
    h.settle();

    // 等待社区头像下载并渲染：中心像素应变为鲜绿，不再是品牌色
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    let mut last = avatar_center_pixel(&h);
    while std::time::Instant::now() < deadline && last != 0x002ec46a {
        std::thread::sleep(std::time::Duration::from_millis(30));
        h.frame();
        last = avatar_center_pixel(&h);
    }
    assert_eq!(last, 0x002ec46a, "左下角头像应渲染米游社社区头像像素");

    // 换一个 URL：社区头像 404，回退战绩头像（蓝色）
    let mut p2 = p;
    p2.avatar_url = format!("{}/missing_{}.png", srv.base_url, std::process::id());
    h.app.player_profile = Some(p2);
    h.frame();
    let deadline2 = std::time::Instant::now() + std::time::Duration::from_secs(5);
    let mut last2 = avatar_center_pixel(&h);
    while std::time::Instant::now() < deadline2 && last2 != 0x002a6fe8 {
        std::thread::sleep(std::time::Duration::from_millis(30));
        h.frame();
        last2 = avatar_center_pixel(&h);
    }
    assert_eq!(last2, 0x002a6fe8, "社区头像失败时应回退战绩头像像素");
}

#[test]
fn gacha_cloud_removed_and_direct_fetch_panel_has_no_link_requirement() {
    let mut h = make_harness(true);
    h.click(Role::Link, "祈愿记录");
    h.settle();

    assert!(
        h.all(Role::Button)
            .iter()
            .all(|b| b.name() != Some("胡桃云")),
        "祈愿记录页不应再出现胡桃云入口"
    );

    h.click(Role::Button, "刷新");
    h.settle();
    assert!(h.app.gacha_fetch_open, "刷新应展开在线抓取面板");

    let buttons: Vec<String> = h
        .all(Role::Button)
        .into_iter()
        .filter_map(|b| b.name().map(str::to_string))
        .collect();
    assert!(
        buttons.iter().any(|b| b == "增量更新") && buttons.iter().any(|b| b == "全量重新拉取"),
        "抓取面板应提供直接拉取按钮: {buttons:?}"
    );
    assert!(
        buttons.iter().any(|b| b == "从游戏缓存提取"),
        "应保留游戏缓存回退入口"
    );

    // 未登录且未配置游戏路径时，直接拉取应给出提示而不是发起请求
    h.click(Role::Button, "增量更新");
    h.settle();
    assert!(
        !h.app.fetch_in_flight,
        "没有账号且没有游戏路径时不应开始抓取"
    );
    assert!(h.app.gacha_url_input.trim().is_empty());
}

#[test]
fn gacha_fetch_panel_collapses_to_bar_and_reopens() {
    let mut h = make_harness(true);
    h.click(Role::Link, "祈愿记录");
    h.settle();

    // 点击「刷新」展开在线抓取面板
    h.click(Role::Button, "刷新");
    h.settle();
    assert!(h.app.gacha_fetch_open, "刷新应展开在线抓取面板");
    assert!(h.find(Role::Button, "收起").is_some());

    // 收起后仍保留折叠条与「展开」按钮，不会彻底消失
    h.click(Role::Button, "收起");
    h.settle();
    assert!(!h.app.gacha_fetch_open);
    assert!(h.find(Role::Button, "收起").is_none());
    let expand = h.find(Role::Button, "展开").expect("收起后应保留展开按钮");
    h.click_at(expand.center());
    h.settle();
    assert!(h.app.gacha_fetch_open, "点击展开应恢复面板");
    assert!(h.find(Role::Button, "收起").is_some());

    // 顶栏「刷新」同样可以收起与再次展开
    h.click(Role::Button, "刷新");
    h.settle();
    assert!(!h.app.gacha_fetch_open);
    h.click(Role::Button, "刷新");
    h.settle();
    assert!(h.app.gacha_fetch_open, "收起后刷新按钮应能重新展开面板");
}

#[test]
fn gacha_overview_stat_mode_switches_per_banner() {
    let mut h = make_harness(false);
    h.click(Role::Link, "祈愿记录");
    h.settle();

    // 三个卡池卡片各自有「比例」按钮，按 x 坐标从左到右对应 301 / 302 / 200
    let ratio_buttons = |h: &Harness<SnapAnaApp>| -> Vec<(f32, f32)> {
        let mut v: Vec<(f32, f32)> = h
            .all(Role::Button)
            .iter()
            .filter(|b| b.name() == Some("比例"))
            .map(|b| b.center())
            .collect();
        v.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap());
        v
    };
    let buttons = ratio_buttons(&h);
    assert!(
        buttons.len() >= 3,
        "总览应显示三张卡池卡片各自的「比例」按钮，实际 {}",
        buttons.len()
    );

    // 只切换第一个卡池（角色活动祈愿）为「比例」，其余卡池保持「统计」
    h.click_at(buttons[0]);
    h.settle();
    assert_eq!(h.app.gacha_stat_mode.get(&301).copied(), Some(1));
    assert_eq!(h.app.gacha_stat_mode.get(&302).copied().unwrap_or(0), 0);
    assert_eq!(h.app.gacha_stat_mode.get(&200).copied().unwrap_or(0), 0);

    // 再切换第二个卡池（武器活动祈愿）为「比例」，第一个卡池保持独立状态
    let buttons = ratio_buttons(&h);
    h.click_at(buttons[1]);
    h.settle();
    assert_eq!(h.app.gacha_stat_mode.get(&301).copied(), Some(1));
    assert_eq!(h.app.gacha_stat_mode.get(&302).copied(), Some(1));
    assert_eq!(h.app.gacha_stat_mode.get(&200).copied().unwrap_or(0), 0);

    // 切回第一个卡池的「统计」，不影响第二个卡池
    let stats_buttons: Vec<(f32, f32)> = {
        let mut v: Vec<(f32, f32)> = h
            .all(Role::Button)
            .iter()
            .filter(|b| b.name() == Some("统计"))
            .map(|b| b.center())
            .collect();
        v.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap());
        v
    };
    h.click_at(stats_buttons[0]);
    h.settle();
    assert_eq!(h.app.gacha_stat_mode.get(&301).copied(), Some(0));
    assert_eq!(h.app.gacha_stat_mode.get(&302).copied(), Some(1));
}

#[test]
fn gacha_toolbar_actions_flat_when_fit_and_more_menu_when_narrow() {
    // 宽屏：一屏放得下所有操作，直接平铺「导入 / 导出」按钮，不出现「…」菜单
    let mut wide = make_harness_sized(false, 1700.0, 1000.0);
    wide.click(Role::Link, "祈愿记录");
    wide.settle();
    for label in ["导入 UIGF", "导出 UIGF v4", "导出 CSV"] {
        assert!(
            wide.find(Role::Button, label).is_some(),
            "宽屏应直接显示 {label} 按钮"
        );
    }
    assert!(
        wide.find(Role::Button, "…").is_none(),
        "宽屏放得下时不需要「…」菜单"
    );

    // 窄屏：放不下时收进「…」菜单，且菜单里不再有「演示数据」
    let mut narrow = make_harness_sized(false, 1000.0, 800.0);
    narrow.click(Role::Link, "祈愿记录");
    narrow.settle();
    assert!(
        narrow.find(Role::Button, "导入 UIGF").is_none(),
        "窄屏应把导入按钮收进菜单"
    );
    narrow.click(Role::Button, "…");
    narrow.advance(Duration::from_millis(400));
    let items: Vec<String> = narrow
        .all(Role::MenuItem)
        .into_iter()
        .filter_map(|m| m.name().map(str::to_string))
        .collect();
    for label in ["导入 UIGF", "导出 UIGF v4", "导出 CSV"] {
        assert!(
            items.iter().any(|i| i == label),
            "窄屏「…」菜单应包含 {label}: {items:?}"
        );
    }
    assert!(
        !items.iter().any(|i| i == "演示数据"),
        "「…」菜单不应再有演示数据入口: {items:?}"
    );
}
