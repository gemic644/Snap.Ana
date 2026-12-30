//! 启动游戏页（胡桃三标签布局）真实 UI 交互与持久化测试：
//! 覆盖「游戏选项 / 自定义启动 / 注入选项」三标签切换、参数行右侧开关与命令行同步、
//! 「注入」总开关联动三列网格开关、目标帧率输入、视野热开关联动迷雾开关、快捷分辨率下拉、
//! 服务器 config.ini 转换、本地版本读取、延时启动列表持久化，
//! 以及「自动化任务」行（开关 / BetterGI 路径展开项 / 联动结果提示）。

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use cpui::accesskit::Role;
use cpui_test::{Harness, Setup};
use snap_ana::background::TaskEvent;
use snap_ana::config::AppSettings;
use snap_ana::injector::{IslandEnvironment, UnlockerOptions};
use snap_ana::launcher::automation::AutomationOutcome;
use snap_ana::launcher::version::{RemoteGameVersions, RemoteVersionState};
use snap_ana::launcher::{
    build_arguments, convert_game_channel, read_local_game_info, LaunchSchemeKind,
};
use snap_ana::storage::Database;
use snap_ana::ui::{Page, SnapAnaApp};

struct LaunchHarness {
    h: Harness<SnapAnaApp>,
}

fn isolate_data_dir() {
    static INIT: std::sync::Once = std::sync::Once::new();
    INIT.call_once(|| {
        let dir = std::env::temp_dir().join(format!("snap-ana-launch-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).ok();
        std::env::set_var("SNAP_HUTAO_DATA_DIR", &dir);
    });
}

impl LaunchHarness {
    fn with_settings(mut settings: AppSettings) -> Self {
        settings.auto_check_update = false;
        let dir = tempfile::tempdir().unwrap();
        let db = Arc::new(Database::open(&dir.path().join("ui.sqlite")).unwrap());
        std::mem::forget(dir);
        Self::with_db(db, settings)
    }

    fn with_db(db: Arc<Database>, mut settings: AppSettings) -> Self {
        isolate_data_dir();
        settings.auto_check_update = false;
        let mut app = SnapAnaApp::new(db, settings);
        app.offline_mode = true;
        app.note_loading = false;
        app.update_checking = false;
        app.settings.launch.game_exe_path = r"D:\Game\YuanShen.exe".into();
        let mut h = Harness::with(Setup::new().size(1800.0, 1050.0), app);
        h.advance(Duration::from_millis(300));
        Self { h }
    }

    fn settle(&mut self) {
        self.h.advance(Duration::from_millis(400));
    }

    fn open_launch_tab(&mut self, tab_label: &str, expected_tab: usize) {
        self.h.click(Role::Tab, tab_label);
        self.settle();
        assert_eq!(self.h.app.page, Page::Launch);
        assert_eq!(
            self.h.app.launch_tab, expected_tab,
            "clicking tab {tab_label} must select index {expected_tab}"
        );
    }
}

/// 在 `dir` 下写入指定版本的 `config.ini` 与 `ScriptVersion`，返回游戏主程序路径。
fn write_fake_game_version(dir: &std::path::Path, version: &str) -> PathBuf {
    let exe = dir.join("YuanShen.exe");
    std::fs::write(&exe, b"fake-exe").unwrap();
    std::fs::write(
        dir.join("config.ini"),
        format!("[general]\nchannel=1\nsub_channel=1\ncps=gw_pc\ngame_version={version}\n"),
    )
    .unwrap();
    let persistent = dir.join("YuanShen_Data").join("Persistent");
    std::fs::create_dir_all(&persistent).unwrap();
    std::fs::write(persistent.join("ScriptVersion"), format!("{version}\n")).unwrap();
    exe
}

#[test]
fn version_card_shows_package_actions_and_greys_unavailable_ones_offline() {
    let mut t = LaunchHarness::with_settings(AppSettings::default());
    t.h.click(Role::Link, "启动游戏");
    t.settle();

    for label in [
        "刷新版本",
        "修复游戏",
        "更新游戏",
        "预下载",
        "打开官方启动器",
    ] {
        assert!(
            t.h.find(Role::Button, label).is_some(),
            "版本卡缺少按钮 {label}"
        );
    }
    assert!(t.h.find(Role::Label, "最新版本: 未获取").is_some());
    assert!(!t.h.get(Role::Button, "刷新版本").node.is_disabled());
    assert!(!t.h.get(Role::Button, "修复游戏").node.is_disabled());
    assert!(
        t.h.get(Role::Button, "更新游戏").node.is_disabled(),
        "未获取到远程版本时不应启用「更新游戏」"
    );
    assert!(
        t.h.get(Role::Button, "预下载").node.is_disabled(),
        "未获取到远程版本时不应启用「预下载」"
    );

    // 离线点击「刷新版本」不会发起查询
    t.h.click(Role::Button, "刷新版本");
    t.settle();
    assert_eq!(t.h.app.remote_versions, RemoteVersionState::Unknown);
}

#[test]
fn version_card_enables_update_and_predownload_from_remote_versions() {
    let dir = tempfile::tempdir().unwrap();
    let exe = write_fake_game_version(dir.path(), "7.3.0");
    let mut t = LaunchHarness::with_settings(AppSettings::default());
    t.h.app.settings.launch.game_exe_path = exe.display().to_string();
    t.h.app.remote_versions_scheme = Some(LaunchSchemeKind::CnOfficial);
    t.h.app.remote_versions = RemoteVersionState::Loaded(RemoteGameVersions {
        latest: Some("7.4.0".into()),
        predownload: Some("7.5.0".into()),
    });
    t.h.click(Role::Link, "启动游戏");
    t.settle();

    assert!(t.h.find(Role::Label, "本地版本: 7.3.0").is_some());
    assert!(t.h.find(Role::Label, "最新版本: 7.4.0").is_some());
    assert!(!t.h.get(Role::Button, "更新游戏").node.is_disabled());
    assert!(!t.h.get(Role::Button, "预下载").node.is_disabled());

    // 本地已等于最新版本：只剩预下载可用
    write_fake_game_version(dir.path(), "7.4.0");
    t.settle();
    assert!(t.h.get(Role::Button, "更新游戏").node.is_disabled());
    assert!(!t.h.get(Role::Button, "预下载").node.is_disabled());

    // 本地已不低于预下载版本：两者都不可用
    write_fake_game_version(dir.path(), "7.5.0");
    t.settle();
    assert!(t.h.get(Role::Button, "更新游戏").node.is_disabled());
    assert!(t.h.get(Role::Button, "预下载").node.is_disabled());

    // 两个版本来源冲突：不能据此判断是否有更新
    std::fs::write(
        dir.path().join("config.ini"),
        "[general]\nchannel=1\nsub_channel=1\ngame_version=7.3.0\n",
    )
    .unwrap();
    t.settle();
    assert!(t.h.find(Role::Label, "本地版本: 未知").is_some());
    assert!(t.h.get(Role::Button, "更新游戏").node.is_disabled());
    assert!(t.h.get(Role::Button, "预下载").node.is_disabled());

    // 切换服务器：旧服务器的远程版本作废，离线状态下不自动查询
    t.h.click(Role::ComboBox, "目标服务器");
    t.settle();
    t.h.click(Role::ListBoxOption, "渠道服 | Bili | Default");
    t.settle();
    assert_eq!(t.h.app.settings.launch.scheme, LaunchSchemeKind::CnBilibili);
    assert_eq!(t.h.app.remote_versions, RemoteVersionState::Unknown);
    assert!(t.h.find(Role::Label, "最新版本: 未获取").is_some());
}

#[test]
fn sidebar_launch_opens_three_tab_pivot_and_switches_tabs() {
    let mut t = LaunchHarness::with_settings(AppSettings::default());
    t.h.click(Role::Link, "启动游戏");
    t.settle();
    assert_eq!(t.h.app.page, Page::Launch);
    assert_eq!(t.h.app.launch_tab, 0);

    assert!(t.h.find(Role::Tab, "游戏选项").is_some());
    assert!(t.h.find(Role::Tab, "自定义启动").is_some());
    assert!(t.h.find(Role::Tab, "注入选项").is_some());

    // 顶栏工具栏与原版对齐
    for btn in ["打开截图文件夹", "选择游戏路径", "启动游戏"] {
        assert!(
            t.h.find(Role::Button, btn).is_some(),
            "missing toolbar button {btn}"
        );
    }

    t.open_launch_tab("自定义启动", 1);
    assert!(t.h.find(Role::Button, "启动自定义程序").is_some());
    assert!(t.h.find(Role::Button, "启动延迟启动清单中程序").is_some());
    assert!(t.h.find(Role::Heading, "延时启动程序列表").is_some());

    t.open_launch_tab("注入选项", 2);
    assert!(t.h.find(Role::Switch, "注入").is_some());

    t.open_launch_tab("游戏选项", 0);
    assert!(t.h.find(Role::Button, "转换").is_some());
    assert!(t.h.find(Role::Label, "-window-mode exclusive").is_some());
    assert!(t.h.find(Role::Label, "-screen-fullscreen").is_some());
    assert!(t.h.find(Role::Label, "-popupwindow").is_some());
}

#[test]
fn game_options_argument_rows_toggle_and_update_command_line() {
    let mut t = LaunchHarness::with_settings(AppSettings::default());
    t.h.click(Role::Link, "启动游戏");
    t.settle();

    assert!(t.h.app.settings.launch.arguments_enabled);

    // 默认 is_fullscreen = true -> 点击 -screen-fullscreen 开关关闭全屏
    t.h.click(Role::Switch, "-screen-fullscreen");
    t.settle();
    assert!(!t.h.app.settings.launch.is_fullscreen);

    // -popupwindow 开启
    t.h.click(Role::Switch, "-popupwindow");
    t.settle();
    assert!(t.h.app.settings.launch.is_borderless);

    // -window-mode exclusive 开启
    t.h.click(Role::Switch, "-window-mode exclusive");
    t.settle();
    assert!(t.h.app.settings.launch.is_exclusive);

    // -platform_type 开启
    t.h.click(Role::Switch, "-platform_type");
    t.settle();
    assert!(t.h.app.settings.launch.platform_type_enabled);

    let args = build_arguments(&t.h.app.settings.launch);
    let joined = args.join(" ");
    assert!(joined.contains("-popupwindow"), "args: {joined}");
    assert!(joined.contains("-window-mode exclusive"), "args: {joined}");
    assert!(joined.contains("-screen-fullscreen 0"), "args: {joined}");
    assert!(joined.contains("-platform_type 3"), "args: {joined}");

    // 关闭「启动参数」总开关后，子开关不再响应点击
    t.h.click(Role::Switch, "启用启动参数配置");
    t.settle();
    assert!(!t.h.app.settings.launch.arguments_enabled);
    t.h.click(Role::Switch, "-popupwindow");
    t.settle();
    assert!(
        t.h.app.settings.launch.is_borderless,
        "disabled arguments must ignore clicks on child switches"
    );
    assert_eq!(build_arguments(&t.h.app.settings.launch).len(), 0);

    // 点击折叠箭头收起参数区，参数开关隐藏
    t.h.click(Role::Button, "展开或收起启动参数");
    t.settle();
    assert!(!t.h.app.launch_args_expanded);
    assert!(t.h.find(Role::Switch, "-popupwindow").is_none());
}

#[test]
fn game_options_quick_resolution_select_updates_dimensions() {
    let mut t = LaunchHarness::with_settings(AppSettings::default());
    t.h.click(Role::Link, "启动游戏");
    t.settle();

    t.h.click(Role::ComboBox, "快捷设置分辨率");
    t.settle();
    t.h.click(Role::ListBoxOption, "2560 × 1440");
    t.settle();

    assert_eq!(t.h.app.settings.launch.width, 2560);
    assert_eq!(t.h.app.settings.launch.height, 1440);
    assert!(t.h.app.settings.launch.width_enabled);
    assert!(t.h.app.settings.launch.height_enabled);
}

#[test]
fn injection_tab_master_switch_gates_grid_and_matches_hutao_labels() {
    let mut t = LaunchHarness::with_settings(AppSettings::default());
    t.h.click(Role::Link, "启动游戏");
    t.settle();
    t.open_launch_tab("注入选项", 2);

    assert!(!t.h.app.unlocker_options.enabled);
    assert!(!t.h.app.should_inject_on_launch());

    // 「注入」总开关关闭时，下方热开关点击无效
    t.h.click(Role::Switch, "帧率热开关");
    t.settle();
    assert!(
        t.h.app.unlocker_options.enable_fps,
        "when 注入 is off, grid switches must be disabled"
    );

    // 开启「注入」总开关
    t.h.click(Role::Switch, "注入");
    t.settle();
    assert!(t.h.app.unlocker_options.enabled);
    assert!(
        t.h.app.should_inject_on_launch(),
        "启动游戏 must route to injection when 注入 is on"
    );

    // 对齐原版三列网格的关键开关（开关型与保留/移除型）
    for label in [
        "视野热开关",
        "帧率热开关",
        "反角色虚化",
        "后台限帧",
        "关闭地图横幅",
        "移除队伍配置进度条",
        "移除水下马赛克",
        "移除元素爆发镜头特写",
        "移除战斗伤害跳字",
        "凯瑟琳重定向",
        "重定向合成",
        "旧版派蒙菜单",
        "移除调整时间动画",
        "允许在秘境中打开地图",
        "使用触摸输入",
        "手柄热切换",
        "显示派蒙",
        "使用原粹树脂领取奖励",
        "使用原石领取奖励",
        "使用脆弱树脂领取奖励",
        "使用须臾树脂领取奖励",
        "使用浓缩树脂领取奖励",
        "隐藏草地",
        "调试模式",
    ] {
        assert!(
            t.h.find(Role::Switch, label).is_some(),
            "injection grid must contain switch labeled {label}"
        );
    }

    // 合成台快捷键下拉框默认 None
    assert!(t.h.find(Role::ComboBox, "合成台快捷键").is_some());

    // 关闭「视野热开关」会禁用「移除迷雾」
    t.h.click(Role::Switch, "视野热开关");
    t.settle();
    assert!(!t.h.app.unlocker_options.enable_fov);
    t.h.click(Role::Switch, "移除迷雾");
    t.settle();
    assert!(!t.h.app.unlocker_options.disable_fog);

    // 重新开启「视野热开关」后可切换「移除迷雾」，且持久化到 SQLite
    t.h.click(Role::Switch, "视野热开关");
    t.settle();
    assert!(t.h.app.unlocker_options.enable_fov);
    t.h.click(Role::Switch, "移除迷雾");
    t.settle();
    assert!(t.h.app.unlocker_options.disable_fog);

    // 目标帧率内嵌步进按钮（增加 / 减少）
    let before_fps = t.h.app.unlocker_options.target_fps;
    t.h.click(Role::Button, "增加 目标帧率");
    t.settle();
    assert_eq!(t.h.app.unlocker_options.target_fps, before_fps + 1);

    // 持久化校验：直接读数据库 app_settings_v1
    let raw =
        t.h.app
            .db
            .get_kv("app_settings_v1")
            .unwrap()
            .expect("app_settings_v1 must be persisted");
    let loaded: AppSettings = serde_json::from_str(&raw).unwrap();
    assert!(loaded.unlocker.enabled);
    assert!(loaded.unlocker.disable_fog);

    // 关闭「注入」总开关：下发配置变中性
    t.h.click(Role::Switch, "注入");
    t.settle();
    assert!(!t.h.app.unlocker_options.enabled);
    assert!(!t.h.app.should_inject_on_launch());
}

#[test]
fn custom_launch_co_start_and_delayed_entries_persist() {
    let dir = tempfile::tempdir().unwrap();
    let db_path: PathBuf = dir.path().join("ui.sqlite");
    {
        let db = Arc::new(Database::open(&db_path).unwrap());
        let mut app = SnapAnaApp::new(db, AppSettings::default());
        app.offline_mode = true;
        let mut h = Harness::with(Setup::new().size(1800.0, 1050.0), app);
        h.advance(Duration::from_millis(300));
        h.click(Role::Link, "启动游戏");
        h.advance(Duration::from_millis(300));
        h.click(Role::Tab, "自定义启动");
        h.advance(Duration::from_millis(400));

        h.click(Role::Switch, "启动自定义程序时触发延迟启动");
        h.advance(Duration::from_millis(400));
        h.click(Role::Switch, "启动游戏时触发延迟启动");
        h.advance(Duration::from_millis(400));
        h.click(Role::Button, "添加延时启动程序");
        h.advance(Duration::from_millis(400));

        assert!(h.app.launch_delayed.co_start_custom);
        assert!(h.app.launch_delayed.co_start_game);
        assert_eq!(h.app.launch_delayed.entries.len(), 1);
        assert_eq!(h.app.launch_delayed.entries[0].delay_seconds, 3);
    }

    // 重新从 SQLite 加载，验证持久化完整保留
    let db2 = Database::open(&db_path).unwrap();
    let loaded = db2
        .with_conn(snap_ana::launcher::extras::load_delayed_config)
        .unwrap();
    assert!(loaded.co_start_custom);
    assert!(loaded.co_start_game);
    assert_eq!(loaded.entries.len(), 1);
    assert_eq!(loaded.entries[0].delay_seconds, 3);
}

#[test]
fn channel_conversion_and_version_reader_work_on_temp_game_dir() {
    let dir = tempfile::tempdir().unwrap();
    let exe = dir.path().join("YuanShen.exe");
    std::fs::write(&exe, b"fake-exe").unwrap();
    let ini = dir.path().join("config.ini");
    std::fs::write(
        &ini,
        "[general]\nchannel=1\nsub_channel=1\ncps=gw_pc\ngame_version=7.3.0\n",
    )
    .unwrap();
    let data_persistent = dir.path().join("YuanShen_Data").join("Persistent");
    std::fs::create_dir_all(&data_persistent).unwrap();
    std::fs::write(data_persistent.join("ScriptVersion"), "7.3.0\n").unwrap();

    let info = read_local_game_info(&exe);
    assert_eq!(info.0.as_deref(), Some("7.3.0"));
    assert_eq!(info.2.as_deref(), Some("7.3.0"));
    assert_eq!(info.3, Some(1));
    assert_eq!(info.4, Some(1));

    // 转换为 B 服：channel=14, sub_channel=0，game_version 不受影响
    assert!(convert_game_channel(&exe, LaunchSchemeKind::CnBilibili).unwrap());
    let info2 = read_local_game_info(&exe);
    assert_eq!(info2.3, Some(14));
    assert_eq!(info2.4, Some(0));
    assert_eq!(info2.0.as_deref(), Some("7.3.0"));
    assert!(
        ini.with_extension("ini.bak").is_file(),
        "backup config.ini.bak must exist"
    );

    // 幂等：再次转换相同渠道返回 false（未发生修改）
    assert!(!convert_game_channel(&exe, LaunchSchemeKind::CnBilibili).unwrap());
}

#[test]
fn for_island_respects_master_switch_without_changing_apply_to_semantics() {
    let opts = UnlockerOptions {
        enabled: false,
        enable_fov: true,
        target_fov: 45.0,
        enable_fps: true,
        target_fps: 120,
        disable_fog: true,
        ..Default::default()
    };
    // 底层 apply_to 只按子开关映射（保持原有测试与调用方契约）
    let mut env = IslandEnvironment::default();
    opts.apply_to(&mut env, false, 120);
    assert_eq!(env.enable_set_field_of_view, 1);
    assert_eq!(env.disable_fog, 1);
    assert_eq!(env.enable_set_target_frame_rate, 1);

    // 注入总开关关闭时，for_island(false) 关闭各覆盖项；树脂允许列表保持原值不被误屏蔽
    // 若原本禁止了某种树脂，关闭「注入」总开关后也应恢复「全部允许」以关闭 ResinItem 过滤
    let mut restricted = opts.clone();
    restricted.resin_000106_allowed = false;
    let gated = restricted.for_island(false);
    let mut env_off = IslandEnvironment::default();
    gated.apply_to(&mut env_off, false, 60);
    assert_eq!(env_off.enable_set_field_of_view, 0);
    assert_eq!(env_off.disable_fog, 0);
    assert_eq!(env_off.enable_set_target_frame_rate, 0);
    assert_eq!(env_off.resin_item_000106_allowed, 1);

    // 注入总开关开启时原样返回
    let on = opts.for_island(true);
    assert!(on.enable_fov && on.disable_fog && on.enable_fps);
}

#[test]
fn fast_skip_talk_requires_confirmation_and_cancel_restores_off() {
    let mut t = LaunchHarness::with_settings(AppSettings::default());
    t.h.click(Role::Link, "启动游戏");
    t.settle();
    t.open_launch_tab("注入选项", 2);
    t.h.click(Role::Switch, "注入");
    t.settle();

    // 滚到网格底部让「移除对话跳过冷却」可见
    for _ in 0..4 {
        t.h.scroll_at((900.0, 600.0), 0.0, 350.0);
        t.settle();
    }
    assert!(!t.h.app.unlocker_options.fast_skip_talk);
    t.h.click(Role::Switch, "移除对话跳过冷却");
    t.settle();

    // 弹窗出现，先取消：保持关闭
    assert!(t.h.app.unlocker_options.fast_skip_talk == false);
    t.h.click(Role::Button, "取消");
    t.settle();
    assert!(!t.h.app.unlocker_options.fast_skip_talk);

    // 再次开启并确认
    t.h.click(Role::Switch, "移除对话跳过冷却");
    t.settle();
    t.h.click(Role::Button, "我知道我在做什么！");
    t.settle();
    assert!(t.h.app.unlocker_options.fast_skip_talk);
}

#[test]
fn inline_number_box_supports_clear_and_keyboard_input() {
    let mut t = LaunchHarness::with_settings(AppSettings::default());
    t.h.click(Role::Link, "启动游戏");
    t.settle();
    t.open_launch_tab("注入选项", 2);
    t.h.click(Role::Switch, "注入");
    t.settle();

    // 点击「目标帧率」文本输入框并清空后输入 240
    t.h.click(Role::TextInput, "目标帧率");
    t.settle();
    t.h.shortcut(cpui::Shortcut::command('a'));
    t.h.type_text("240");
    t.settle();
    assert_eq!(t.h.app.unlocker_options.target_fps, 240);
}

#[test]
fn launch_top_banner_has_outer_margin_aligned_with_content() {
    let mut t = LaunchHarness::with_settings(AppSettings::default());
    t.h.click(Role::Link, "启动游戏");
    t.settle();

    // 横幅卡片内边距 px(16)，下方内容区容器外边距 px(16) 且卡片默认内边距同为 16：
    // 「游戏选项」标签左缘应与下方首列卡片内紧贴左边距的标签文本左缘对齐（误差 <= 2px，无障碍框 focus 内缩），
    // 且与侧边栏右缘（展开宽 206px）保持 >= 30px 间距（16px 卡片外边距 + 16px 内边距），不再贴死侧边栏。
    let tab_rect = t.h.get(Role::Tab, "游戏选项").rect();
    let content_rect = t.h.get(Role::Label, "-window-mode exclusive").rect();
    assert!(
        tab_rect.x >= 206.0 + 30.0,
        "顶部横幅距侧边栏过近：tab_x={} content_x={}",
        tab_rect.x,
        content_rect.x
    );
    assert!(
        (tab_rect.x - content_rect.x).abs() <= 2.0,
        "顶部横幅左内边距应与下方内容卡片对齐：tab_x={} content_x={}",
        tab_rect.x,
        content_rect.x
    );
    assert!(
        tab_rect.y > 44.0,
        "顶部横幅应位于 44px 标题栏之下：y={}",
        tab_rect.y
    );

    // 切换三个标签，顶部横幅的位置与尺寸保持不变
    for label in ["自定义启动", "注入选项", "游戏选项"] {
        t.h.click(Role::Tab, label);
        t.settle();
        let tr = t.h.get(Role::Tab, "游戏选项").rect();
        assert!(
            (tr.x - tab_rect.x).abs() < 0.5 && (tr.y - tab_rect.y).abs() < 0.5,
            "切换标签后顶部横幅位置不应跳动：expected=({},{}) got=({},{})",
            tab_rect.x,
            tab_rect.y,
            tr.x,
            tr.y
        );
        assert_eq!(
            t.h.get(Role::Tab, label).node.is_selected(),
            Some(true),
            "标签 {label} 应被选中"
        );
    }

    // 点击标题栏「≡」收起侧边栏（宽 206 -> 56），横幅与下方卡片应一起左移并保持相同的内边距偏移
    t.h.click(Role::Button, "≡");
    t.settle();
    assert!(!t.h.app.sidebar_expanded);
    let collapsed_tab_x = t.h.get(Role::Tab, "游戏选项").rect().x;
    let collapsed_content_x = t.h.get(Role::Label, "-window-mode exclusive").rect().x;
    assert!(
        collapsed_tab_x < tab_rect.x - 100.0,
        "收起侧边栏后横幅应随之左移：before={} after={}",
        tab_rect.x,
        collapsed_tab_x
    );
    assert!(
        collapsed_tab_x >= 56.0 + 30.0,
        "收起侧边栏（宽 56）后横幅仍须留 16px 外间距：tab_x={collapsed_tab_x}"
    );
    assert!(
        (collapsed_tab_x - collapsed_content_x).abs() <= 2.0,
        "收起侧边栏后横幅与下方内容仍须对齐：tab_x={collapsed_tab_x} content_x={collapsed_content_x}"
    );
}

#[test]
fn launch_top_banner_toolbar_does_not_overflow_at_minimum_window_size() {
    let mut t = LaunchHarness::with_settings(AppSettings::default());
    t.h.click(Role::Link, "启动游戏");
    t.settle();

    // 缩放到接近最小窗口尺寸（1240 x 780），验证横幅右侧工具栏不超出窗口、与左侧标签组不重叠
    t.h.resize(1240.0, 780.0);
    t.settle();

    let tab_group_right =
        t.h.get(Role::Tab, "注入选项").rect().x + t.h.get(Role::Tab, "注入选项").rect().w;
    for btn in ["打开截图文件夹", "选择游戏路径", "启动游戏"] {
        let r = t.h.get(Role::Button, btn).rect();
        assert!(
            r.x >= tab_group_right,
            "窗口缩小时按钮「{btn}」不应与左侧标签重叠：btn_x={} tab_right={tab_group_right}",
            r.x
        );
        assert!(
            r.x + r.w <= 1240.0 + 1.0,
            "窗口缩小时按钮「{btn}」不应超出窗口右边缘：right={}",
            r.x + r.w
        );
    }
}

/// 从 SQLite 读回当前落盘的设置，验证「自动化任务」开关与路径确实持久化。
fn persisted_settings(t: &LaunchHarness) -> AppSettings {
    let raw =
        t.h.app
            .db
            .get_kv("app_settings_v1")
            .unwrap()
            .expect("app_settings_v1 must be persisted");
    serde_json::from_str(&raw).unwrap()
}

#[test]
fn automation_row_toggle_expand_pick_path_and_persist() {
    let mut t = LaunchHarness::with_settings(AppSettings::default());
    t.h.click(Role::Link, "启动游戏");
    t.settle();

    // 默认关闭且收起：行存在，展开项不可见
    assert!(t.h.find(Role::Label, "自动化任务").is_some());
    assert!(!t.h.app.settings.automation.enabled);
    assert!(!t.h.app.launch_automation_expanded);
    assert!(t.h.find(Role::TextInput, "BetterGI 路径").is_none());

    // 开关打开并落库
    t.h.click(Role::Switch, "自动化任务");
    t.settle();
    assert!(t.h.app.settings.automation.enabled);
    assert!(persisted_settings(&t).automation.enabled);

    // 展开后出现「BetterGI 路径」输入框，开关开启时可用
    t.h.click(Role::Button, "展开或收起自动化任务");
    t.settle();
    assert!(t.h.app.launch_automation_expanded);
    assert!(
        !t.h.get(Role::TextInput, "BetterGI 路径").node.is_disabled(),
        "开关开启时路径输入框应可用"
    );

    // 手动输入路径即时落库
    t.h.click(Role::TextInput, "BetterGI 路径");
    t.settle();
    t.h.type_text(r"D:\BetterGI\BetterGI.exe");
    t.settle();
    assert_eq!(
        t.h.app.settings.automation.bettergi_path,
        r"D:\BetterGI\BetterGI.exe"
    );
    assert_eq!(
        persisted_settings(&t).automation.bettergi_path,
        r"D:\BetterGI\BetterGI.exe"
    );

    // 关闭开关：展开项变为不可用，路径保留
    t.h.click(Role::Switch, "自动化任务");
    t.settle();
    assert!(!t.h.app.settings.automation.enabled);
    assert!(!persisted_settings(&t).automation.enabled);
    assert!(
        t.h.get(Role::TextInput, "BetterGI 路径").node.is_disabled(),
        "开关关闭时展开项应不可用"
    );
    assert!(
        t.h.get(Role::Button, "选择 BetterGI 可执行文件")
            .node
            .is_disabled(),
        "开关关闭时浏览按钮应不可用"
    );
    assert_eq!(
        t.h.app.settings.automation.bettergi_path,
        r"D:\BetterGI\BetterGI.exe"
    );

    // 重新打开后浏览选中的路径覆盖手输值并提示已保存（放在最后：提示出现后不再有点击）
    t.h.click(Role::Switch, "自动化任务");
    t.settle();
    let picked = PathBuf::from(r"E:\Program Files\BetterGI\BetterGI.exe");
    let out = t.h.click(Role::Button, "选择 BetterGI 可执行文件");
    let (dialog_id, _) = out
        .file_dialog
        .or_else(|| t.h.advance(Duration::from_millis(50)).file_dialog)
        .expect("点击浏览按钮必须打开文件对话框");
    t.h.ctx.input.file_dialog = Some((dialog_id, vec![picked.clone()]));
    t.settle();
    let picked_text = picked.display().to_string();
    assert_eq!(t.h.app.settings.automation.bettergi_path, picked_text);
    assert_eq!(persisted_settings(&t).automation.bettergi_path, picked_text);
    assert!(
        t.h.all(Role::Status)
            .iter()
            .any(|s| s.node.label() == Some("BetterGI 路径已保存")),
        "选择路径后应提示已保存"
    );
}

#[test]
fn automation_row_sits_above_playtime_and_shortcut_rows() {
    let mut t = LaunchHarness::with_settings(AppSettings::default());
    t.h.click(Role::Link, "启动游戏");
    t.settle();

    // 与原版「联动」区顺序一致：自动化任务 → 时长统计 → 在桌面上创建游戏启动快捷方式
    let y = |t: &LaunchHarness, name: &str| t.h.get(Role::Label, name).rect().y;
    let (automation, playtime, shortcut) = (
        y(&t, "自动化任务"),
        y(&t, "时长统计"),
        y(&t, "在桌面上创建游戏启动快捷方式"),
    );
    assert!(
        automation < playtime && playtime < shortcut,
        "行序应与原版一致：自动化任务({automation}) < 时长统计({playtime}) < 快捷方式({shortcut})"
    );
    assert_eq!(
        t.h.get(Role::Label, "自动化任务").rect().x,
        t.h.get(Role::Label, "时长统计").rect().x,
        "自动化任务标题应与同卡片其它行左对齐"
    );
}

#[test]
fn automation_outcome_events_show_original_hutao_messages() {
    let mut t = LaunchHarness::with_settings(AppSettings::default());

    let has_status = |t: &LaunchHarness, needle: &str| {
        t.h.all(Role::Status).iter().any(|s| {
            s.node.label().is_some_and(|l| l.contains(needle))
                || s.node.description().is_some_and(|d| d.contains(needle))
        })
    };

    for (outcome, expected) in [
        (AutomationOutcome::Started, "BetterGI 已启动"),
        (
            AutomationOutcome::ProtocolNotRegistered,
            "启动协议尚未注册，请确保 BetterGI 已安装并至少运行一次",
        ),
        (
            AutomationOutcome::NoMainWindow,
            "启动 BetterGI 时遇到问题：未找到游戏主窗口",
        ),
        (
            AutomationOutcome::LaunchFailed("拒绝访问".into()),
            "启动 BetterGI 失败",
        ),
    ] {
        t.h.app
            .bridge
            .inject_event(TaskEvent::AutomationDone(outcome));
        // 新提示始终是最新的那条，不受 3 条可见上限影响
        t.h.advance(Duration::from_millis(100));
        assert!(has_status(&t, expected), "联动结果应提示：{expected}");
    }

    // 启动失败时附带系统错误描述
    assert!(has_status(&t, "拒绝访问"));
}
