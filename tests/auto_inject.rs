//! 「游戏启动时自动注入」测试：
//! 覆盖 UI 开关位置与持久化、与「注入」总开关的联动、自动注入触发条件（总开关、预热、防重入）、
//! 用户手动停止同步后的抑制、按游戏路径过滤候选 PID。
//!
//! 安全说明：测试只使用受控的假 PID 列表驱动纯内存决策逻辑，不调用真实注入，也不打开
//! 全局命名共享内存，避免影响测试机可能正在运行的真实游戏解锁器。

use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use cpui::accesskit::Role;
use cpui_test::{Harness, Setup};
use snap_ana::config::AppSettings;
use snap_ana::injector::auto::{decide_auto_inject, filter_game_pids, AutoInjectState};
use snap_ana::launcher::{LaunchConfig, LaunchSchemeKind};
use snap_ana::storage::Database;
use snap_ana::ui::SnapAnaApp;

struct AutoHarness {
    h: Harness<SnapAnaApp>,
}

impl AutoHarness {
    fn new(settings: AppSettings) -> Self {
        let mut settings = settings;
        settings.auto_check_update = false;
        let dir = tempfile::tempdir().unwrap();
        let db = Arc::new(Database::open(&dir.path().join("ui.sqlite")).unwrap());
        std::mem::forget(dir);
        let mut app = SnapAnaApp::new(db, settings);
        // 安全隔离：在首次帧渲染启动监控线程之前，将候选进程源替换为空列表，
        // 确保 UI 测试即使开启「自动注入」也绝不会扫描到并注入测试机上真实运行的游戏进程。
        *app.bridge.auto_inject_shared().pid_provider.lock().unwrap() = Arc::new(Vec::new);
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

    fn open_injection_tab_scrolled_to_auto_switch(&mut self) {
        self.h.click(Role::Link, "启动游戏");
        self.settle();
        self.h.click(Role::Tab, "注入选项");
        self.settle();
        // 滚动到下方「注入方式与运行状态」卡片，让新开关进入渲染视口
        for _ in 0..12 {
            self.h.scroll_at((900.0, 600.0), 0.0, 500.0);
            self.settle();
            if self.h.find(Role::Switch, "游戏启动时自动注入").is_some() {
                return;
            }
        }
        panic!("未在「注入选项」中找到「游戏启动时自动注入」开关");
    }
}

#[test]
fn auto_inject_option_defaults_off_and_persists_via_switch() {
    let mut t = AutoHarness::new(AppSettings::default());
    assert!(!t.h.app.unlocker_options.auto_inject_on_game_start);

    t.open_injection_tab_scrolled_to_auto_switch();
    assert!(t.h.find(Role::Switch, "游戏启动时自动注入").is_some());

    // 开启自动注入会自动开启「注入」总开关
    assert!(!t.h.app.unlocker_options.enabled);
    t.h.click(Role::Switch, "游戏启动时自动注入");
    t.settle();
    assert!(t.h.app.unlocker_options.auto_inject_on_game_start);
    assert!(t.h.app.unlocker_options.enabled);

    // 持久化到数据库
    let loaded = AppSettings::load(&t.h.app.db);
    assert!(loaded.unlocker.auto_inject_on_game_start);
    assert!(loaded.unlocker.enabled);

    // 关闭「注入」总开关时联动关闭自动注入
    t.h.scroll_at((900.0, 600.0), 0.0, -5000.0);
    t.settle();
    t.h.click(Role::Switch, "注入");
    t.settle();
    assert!(!t.h.app.unlocker_options.enabled);
    assert!(!t.h.app.unlocker_options.auto_inject_on_game_start);
    let loaded_off = AppSettings::load(&t.h.app.db);
    assert!(!loaded_off.unlocker.enabled);
    assert!(!loaded_off.unlocker.auto_inject_on_game_start);
}

#[test]
fn auto_inject_decision_respects_master_switch_warmup_and_active_session() {
    let mut st = AutoInjectState::default();
    let t0 = Instant::now();
    let warmup = Duration::from_secs(2);
    let pids = vec![1001];

    // 总开关关闭 -> 不注入
    assert_eq!(
        decide_auto_inject(false, true, false, None, &pids, &mut st, warmup, t0),
        None
    );
    // 自动注入开关关闭 -> 不注入
    assert_eq!(
        decide_auto_inject(true, false, false, None, &pids, &mut st, warmup, t0),
        None
    );
    // 手动注入正在进行 -> 不抢注
    assert_eq!(
        decide_auto_inject(true, true, true, None, &pids, &mut st, warmup, t0),
        None
    );
    // 已有活跃注入会话（例如手动附加或本工具挂起注入） -> 不重复注入
    assert_eq!(
        decide_auto_inject(
            true,
            true,
            false,
            Some(1001),
            &pids,
            &mut st,
            warmup,
            t0 + Duration::from_secs(10),
        ),
        None
    );

    // 第一次发现进程：处于预热窗口内暂不注入
    assert_eq!(
        decide_auto_inject(true, true, false, None, &pids, &mut st, warmup, t0),
        None
    );
    assert_eq!(
        decide_auto_inject(
            true,
            true,
            false,
            None,
            &pids,
            &mut st,
            warmup,
            t0 + Duration::from_secs(1),
        ),
        None
    );
    // 超过预热时间 -> 触发注入
    assert_eq!(
        decide_auto_inject(
            true,
            true,
            false,
            None,
            &pids,
            &mut st,
            warmup,
            t0 + Duration::from_millis(2000),
        ),
        Some(1001)
    );
}

#[test]
fn auto_inject_suppressed_until_game_restarts_after_stop_or_failure() {
    let shared = Arc::new(snap_ana::injector::auto::AutoInjectShared::new(
        LaunchConfig::default(),
        snap_ana::injector::UnlockerOptions::default(),
    ));
    let dir = tempfile::tempdir().unwrap();
    let fake_exe = dir.path().join("YuanShen.exe");
    std::fs::write(&fake_exe, b"MZ").unwrap();
    shared.sync_from(
        &LaunchConfig {
            game_exe_path: fake_exe.display().to_string(),
            ..Default::default()
        },
        &snap_ana::injector::UnlockerOptions {
            enabled: true,
            auto_inject_on_game_start: true,
            ..Default::default()
        },
    );
    *shared.warmup.lock().unwrap() = Duration::ZERO;
    let canonical_fake = fake_exe.canonicalize().unwrap();
    // 注意：只改闭包捕获路径，不调用真实注入；poll_once 是纯内存决策，不会发起注入
    *shared.pid_exe_provider.lock().unwrap() = Arc::new(move |_| Some(canonical_fake.clone()));
    *shared.pid_provider.lock().unwrap() = Arc::new(|| vec![4321]);

    let slot: std::sync::Mutex<Option<Arc<snap_ana::injector::InjectionSession>>> =
        std::sync::Mutex::new(None);
    let now = Instant::now();

    // 第一次发现新进程 -> 触发一次，并标记为已处理
    assert_eq!(
        snap_ana::injector::auto::poll_once(&shared, &slot, now),
        Some(4321)
    );
    // 后续轮询（无论上次成功后会话被停止，还是上次注入失败）都不会对同一游戏进程反复重注
    assert_eq!(
        snap_ana::injector::auto::poll_once(&shared, &slot, now + Duration::from_secs(5)),
        None
    );
    assert_eq!(
        snap_ana::injector::auto::poll_once(&shared, &slot, now + Duration::from_secs(30)),
        None
    );

    // 游戏退出（候选为空）后再次启动，同一个 PID 也应重新进入自动注入流程
    *shared.pid_provider.lock().unwrap() = Arc::new(Vec::new);
    assert_eq!(
        snap_ana::injector::auto::poll_once(&shared, &slot, now + Duration::from_secs(35)),
        None
    );
    *shared.pid_provider.lock().unwrap() = Arc::new(|| vec![4321]);
    assert_eq!(
        snap_ana::injector::auto::poll_once(&shared, &slot, now + Duration::from_secs(40)),
        Some(4321)
    );
}

#[test]
fn stop_injection_suppresses_auto_reinject_for_current_game_process() {
    let bridge = snap_ana::background::TaskBridge::new();
    let launch_cfg = LaunchConfig {
        game_exe_path: String::new(), // 未配置路径时按进程名放行候选
        ..Default::default()
    };
    bridge.sync_auto_inject(
        &launch_cfg,
        &snap_ana::injector::UnlockerOptions {
            enabled: true,
            auto_inject_on_game_start: true,
            ..Default::default()
        },
        None,
    );
    let shared = bridge.auto_inject_shared();
    *shared.warmup.lock().unwrap() = Duration::ZERO;
    *shared.pid_provider.lock().unwrap() = Arc::new(|| vec![7777]);

    // 在 bridge 自己的会话槽放置一个活动的会话（PID 7777，纯内存对象不触碰任何真实进程或共享内存）
    bridge.set_current_session_for_test(7777);
    assert_eq!(
        bridge.poll_auto_inject_decision_only(),
        None,
        "会话活跃期间不应发起新的自动注入"
    );

    // 用户点击「停止配置同步」-> stop_injection 应将当前会话 PID 标记为不再自动注入
    bridge.stop_injection();
    assert_eq!(
        bridge.poll_auto_inject_decision_only(),
        None,
        "手动停止后当前游戏进程不得被自动重注"
    );

    // 重新打开自动注入开关 -> clear_handled 后当前进程可以重新被自动注入
    shared.clear_handled();
    assert_eq!(bridge.poll_auto_inject_decision_only(), Some(7777));
}

#[test]
fn poll_and_spawn_emits_auto_inject_failed_once_without_touching_shared_memory() {
    // 注入在 resolve_unlocker_dll 阶段就失败（返回 Err），因此绝不会打开目标进程或命名共享内存。
    let bridge = snap_ana::background::TaskBridge::new();
    let tmp = tempfile::tempdir().unwrap();
    let fake_exe = tmp.path().join("YuanShen.exe");
    std::fs::write(&fake_exe, b"MZ").unwrap();
    bridge.sync_auto_inject(
        &LaunchConfig {
            game_exe_path: fake_exe.display().to_string(),
            ..Default::default()
        },
        &snap_ana::injector::UnlockerOptions {
            enabled: true,
            auto_inject_on_game_start: true,
            dll_path: tmp
                .path()
                .join("nonexistent_unlocker.dll")
                .display()
                .to_string(),
            ..Default::default()
        },
        None,
    );
    let shared = bridge.auto_inject_shared();
    *shared.warmup.lock().unwrap() = Duration::ZERO;
    let canonical_fake = fake_exe.canonicalize().unwrap();
    *shared.pid_exe_provider.lock().unwrap() = Arc::new(move |_| Some(canonical_fake.clone()));
    *shared.pid_provider.lock().unwrap() = Arc::new(|| vec![54321]);

    assert_eq!(bridge.poll_auto_inject_once(), Some(54321));

    let deadline = Instant::now() + Duration::from_secs(5);
    let mut failed_events = 0usize;
    while Instant::now() < deadline && failed_events == 0 {
        for ev in bridge.drain() {
            if let snap_ana::background::TaskEvent::AutoInjectFailed(msg) = ev {
                assert!(msg.contains("54321"), "message: {msg}");
                failed_events += 1;
            }
        }
        std::thread::sleep(Duration::from_millis(30));
    }
    assert_eq!(failed_events, 1, "应投递一次 AutoInjectFailed 事件");
    // 再次轮询不应对同一游戏进程反复注入/报错
    assert_eq!(bridge.poll_auto_inject_once(), None);
}

#[test]
fn filter_game_pids_matches_configured_executable() {
    let dir = tempfile::tempdir().unwrap();
    let game_dir = dir.path().join("Game");
    std::fs::create_dir_all(&game_dir).unwrap();
    let exe = game_dir.join("YuanShen.exe");
    std::fs::write(&exe, b"MZ").unwrap();
    let other_exe = dir.path().join("other_YuanShen.exe");
    std::fs::write(&other_exe, b"MZ").unwrap();

    let path_of = |pid: u32| match pid {
        101 => Some(exe.clone()),
        102 => Some(other_exe.clone()),
        103 => None, // 权限不足读不到路径
        _ => None,
    };
    let picked = filter_game_pids(
        &game_dir.display().to_string(),
        LaunchSchemeKind::CnOfficial,
        &[101, 102, 103],
        path_of,
    );
    assert!(picked.contains(&101), "must match configured game exe");
    assert!(!picked.contains(&102), "must skip different directory exe");
    assert!(
        picked.contains(&103),
        "unreadable path must be kept so permission error surfaces to user"
    );

    // 未设置有效路径时退化为按进程名匹配全部候选
    let all = filter_game_pids("", LaunchSchemeKind::CnOfficial, &[101, 102], path_of);
    assert_eq!(all.len(), 2);

    let no_zero = filter_game_pids(
        &game_dir.display().to_string(),
        LaunchSchemeKind::CnOfficial,
        &[0],
        |_| Some(PathBuf::from(&exe)),
    );
    assert!(no_zero.is_empty());
}

#[test]
fn background_monitor_thread_auto_detects_new_game_without_manual_trigger() {
    use std::sync::atomic::{AtomicUsize, Ordering};

    let bridge = snap_ana::background::TaskBridge::new();
    let tmp = tempfile::tempdir().unwrap();
    let fake_exe = tmp.path().join("YuanShen.exe");
    std::fs::write(&fake_exe, b"MZ").unwrap();
    let canonical_fake = fake_exe.canonicalize().unwrap();

    bridge.sync_auto_inject(
        &LaunchConfig {
            game_exe_path: fake_exe.display().to_string(),
            ..Default::default()
        },
        &snap_ana::injector::UnlockerOptions {
            enabled: true,
            auto_inject_on_game_start: true,
            dll_path: tmp
                .path()
                .join("nonexistent_unlocker_for_bg_test.dll")
                .display()
                .to_string(),
            ..Default::default()
        },
        None,
    );
    let shared = bridge.auto_inject_shared();
    *shared.warmup.lock().unwrap() = Duration::from_millis(120);
    // 模拟外部先没有游戏进程，随后新启动一个游戏进程
    let visible = Arc::new(AtomicUsize::new(0));
    *shared.pid_provider.lock().unwrap() = {
        let visible = Arc::clone(&visible);
        Arc::new(move || {
            if visible.load(Ordering::Acquire) == 0 {
                Vec::new()
            } else {
                vec![999001]
            }
        })
    };
    *shared.pid_exe_provider.lock().unwrap() = Arc::new(move |_| Some(canonical_fake.clone()));

    // 启动独立后台监控线程（60ms 轮询间隔），之后完全不再手动调用任何 poll
    bridge.start_auto_inject_monitor(Duration::from_millis(60));
    std::thread::sleep(Duration::from_millis(150));
    visible.store(1, Ordering::Release);

    // 预热 120ms 后由监控线程自动捕获并发起附加（因 dll_path 不存在而在 LoadLibrary 前安全失败）
    let deadline = Instant::now() + Duration::from_secs(5);
    let mut failed_msgs = Vec::new();
    while Instant::now() < deadline && failed_msgs.is_empty() {
        for ev in bridge.drain() {
            if let snap_ana::background::TaskEvent::AutoInjectFailed(msg) = ev {
                failed_msgs.push(msg);
            }
        }
        std::thread::sleep(Duration::from_millis(30));
    }
    assert_eq!(
        failed_msgs.len(),
        1,
        "后台监控线程应自动发现新出现的游戏进程并执行一次自动注入尝试"
    );
    assert!(failed_msgs[0].contains("999001"), "msg: {}", failed_msgs[0]);

    // 继续运行一段时间，确认不会对同一游戏进程重复发起注入
    std::thread::sleep(Duration::from_millis(500));
    let extra = bridge
        .drain()
        .into_iter()
        .filter(|ev| matches!(ev, snap_ana::background::TaskEvent::AutoInjectFailed(_)))
        .count();
    assert_eq!(extra, 0, "同一游戏进程失败后不得反复自动重试轰炸");
}

#[test]
fn legacy_settings_json_without_auto_inject_field_defaults_to_off() {
    // 模拟 v0.7.0 老版本保存的配置 JSON（没有 auto_inject_on_game_start 字段）
    let mut value = serde_json::to_value(AppSettings::default()).unwrap();
    value["unlocker"]["enabled"] = serde_json::json!(true);
    value["unlocker"]
        .as_object_mut()
        .unwrap()
        .remove("auto_inject_on_game_start");

    let s: AppSettings = serde_json::from_value(value).expect("legacy JSON must deserialize");
    assert!(s.unlocker.enabled);
    assert!(
        !s.unlocker.auto_inject_on_game_start,
        "老配置默认不开启自动注入，避免升级后未经同意自动注入"
    );
}

// ============================================================================
// 以下为纯 CPUI 交互层测试：全部通过无障碍树（Role / Toggled / is_disabled / Toast Status）
// 与真实鼠标/键盘事件驱动，验证用户可见行为而非直接改内部字段。
// ============================================================================

fn switch_on(h: &Harness<SnapAnaApp>, label: &str) -> bool {
    use cpui::accesskit::Toggled;
    h.find(Role::Switch, label)
        .unwrap_or_else(|| panic!("无障碍树中应存在开关 {label}"))
        .node
        .toggled()
        == Some(Toggled::True)
}

fn scroll_to_auto_switch(h: &mut Harness<SnapAnaApp>) {
    for _ in 0..15 {
        h.scroll_at((900.0, 600.0), 0.0, 500.0);
        h.advance(Duration::from_millis(200));
        if h.find(Role::Switch, "游戏启动时自动注入").is_some() {
            return;
        }
    }
    panic!("滚动后仍未找到「游戏启动时自动注入」开关");
}

#[test]
fn cpui_auto_inject_switch_supports_mouse_and_keyboard_and_updates_master_switch() {
    use cpui::{accesskit::Toggled, Key};

    let mut t = AutoHarness::new(AppSettings::default());
    t.h.click(Role::Link, "启动游戏");
    t.settle();
    t.h.click(Role::Tab, "注入选项");
    t.settle();

    // 初始状态：注入总开关与自动注入开关均为关（从无障碍树 Toggled 断言）
    assert!(!switch_on(&t.h, "注入"));
    scroll_to_auto_switch(&mut t.h);
    assert!(!switch_on(&t.h, "游戏启动时自动注入"));

    // 鼠标点击开启自动注入 -> 自身与顶部「注入」总开关同时变为开
    t.h.click(Role::Switch, "游戏启动时自动注入");
    t.settle();
    assert!(switch_on(&t.h, "游戏启动时自动注入"));
    assert!(switch_on(&t.h, "注入"));

    // 滚回顶部，顶部「注入」开关无障碍状态确实为开
    for _ in 0..10 {
        t.h.scroll_at((900.0, 600.0), 0.0, -500.0);
    }
    t.settle();
    assert_eq!(
        t.h.get(Role::Switch, "注入").node.toggled(),
        Some(Toggled::True)
    );

    // 键盘交互：点击聚焦顶部「注入」开关（使其关闭），再通过 Tab 找到可聚焦控件并用 Space 切换
    t.h.click(Role::Switch, "注入");
    t.settle();
    assert_eq!(
        t.h.get(Role::Switch, "注入").node.toggled(),
        Some(Toggled::False),
        "点击后「注入」开关应关闭"
    );
    // 关闭「注入」后，自动注入也应被联动关闭
    scroll_to_auto_switch(&mut t.h);
    assert!(!switch_on(&t.h, "游戏启动时自动注入"));
    assert_eq!(
        t.h.get(Role::Switch, "游戏启动时自动注入").node.toggled(),
        Some(Toggled::False)
    );

    // 键盘 Space 激活：先点一下外部空白处再点击目标开关聚焦（鼠标点击不改变开关状态的方式是 Tab 导航）
    // 直接用 Tab 键循环焦点直到「游戏启动时自动注入」获得焦点，再按 Space 切换
    let mut focused_auto = false;
    for _ in 0..40 {
        t.h.key(Key::Tab);
        t.settle();
        if t.h
            .focused()
            .and_then(|el| el.name().map(str::to_owned))
            .as_deref()
            == Some("游戏启动时自动注入")
        {
            focused_auto = true;
            break;
        }
    }
    assert!(
        focused_auto,
        "通过 Tab 键应能将键盘焦点移到「游戏启动时自动注入」开关"
    );
    t.h.key(Key::Space);
    t.settle();
    assert!(
        switch_on(&t.h, "游戏启动时自动注入"),
        "按 Space 应开启自动注入开关"
    );
    assert!(
        switch_on(&t.h, "注入"),
        "键盘开启自动注入也应联动开启「注入」总开关"
    );
}

#[test]
fn cpui_auto_inject_setting_survives_navigation_tabs_and_app_restart() {
    let dir = tempfile::tempdir().unwrap();
    let db_path = dir.path().join("ui.sqlite");
    let db = Arc::new(Database::open(&db_path).unwrap());

    let mut settings = AppSettings::default();
    settings.auto_check_update = false;
    let mut app = SnapAnaApp::new(db, settings);
    *app.bridge.auto_inject_shared().pid_provider.lock().unwrap() = Arc::new(Vec::new);
    app.offline_mode = true;
    app.note_loading = false;
    app.update_checking = false;
    let mut h = Harness::with(Setup::new().size(1800.0, 1050.0), app);
    h.advance(Duration::from_millis(300));

    h.click(Role::Link, "启动游戏");
    h.advance(Duration::from_millis(300));
    h.click(Role::Tab, "注入选项");
    h.advance(Duration::from_millis(300));
    scroll_to_auto_switch(&mut h);
    h.click(Role::Switch, "游戏启动时自动注入");
    h.advance(Duration::from_millis(300));
    assert!(switch_on(&h, "游戏启动时自动注入"));
    drop(h);

    // 1. 模拟重新打开软件：用同一个 SQLite 文件新建 SnapAnaApp 与 Harness
    let reopened_db = Arc::new(Database::open(&db_path).unwrap());
    let reopened_settings = AppSettings::load(&reopened_db);
    assert!(reopened_settings.unlocker.auto_inject_on_game_start);

    let mut app2 = SnapAnaApp::new(reopened_db, reopened_settings);
    *app2
        .bridge
        .auto_inject_shared()
        .pid_provider
        .lock()
        .unwrap() = Arc::new(Vec::new);
    app2.offline_mode = true;
    app2.note_loading = false;
    app2.update_checking = false;
    let mut h2 = Harness::with(Setup::new().size(1800.0, 1050.0), app2);
    h2.advance(Duration::from_millis(300));

    // 默认落在主页：再导航到启动游戏 -> 注入选项，开关仍为开
    h2.click(Role::Link, "祈愿记录");
    h2.advance(Duration::from_millis(300));
    h2.click(Role::Link, "启动游戏");
    h2.advance(Duration::from_millis(300));
    h2.click(Role::Tab, "自定义启动");
    h2.advance(Duration::from_millis(300));
    h2.click(Role::Tab, "注入选项");
    h2.advance(Duration::from_millis(300));

    scroll_to_auto_switch(&mut h2);
    assert!(
        switch_on(&h2, "游戏启动时自动注入"),
        "重启并切换页面后「游戏启动时自动注入」开关仍须显示为开"
    );
    assert!(switch_on(&h2, "注入"), "「注入」总开关同样恢复为开");
}

#[test]
fn cpui_auto_inject_banner_is_aligned_with_injection_card() {
    // 「注入选项」页下，顶部标签横幅与下方「注入」卡片都应有 16px 外边距（不再紧贴侧边栏）
    let mut t = AutoHarness::new(AppSettings::default());
    t.h.click(Role::Link, "启动游戏");
    t.settle();
    t.h.click(Role::Tab, "注入选项");
    t.settle();

    // 第一个 tab「游戏选项」的外框左缘 = 横幅卡片外框左缘 + 卡片内边距(16)；
    // 下方卡片内「游戏启动时自动注入」文字左缘 = 下方卡片外框左缘 + 16px。
    // 两者均应为 206(侧边栏右缘) + 16(各自容器外边距) + 16 = 238，即横幅与下方卡片外框严格对齐且与侧边栏隔 16px。
    let tabs_left_x = t.h.get(Role::Tab, "游戏选项").rect().x;
    scroll_to_auto_switch(&mut t.h);
    let card_heading_x = t.h.get(Role::Label, "游戏启动时自动注入").rect().x;
    assert!(
        (tabs_left_x - card_heading_x).abs() <= 2.5,
        "横幅与注入卡片左边距应一致：tabs_left_x={tabs_left_x} card_heading_x={card_heading_x}"
    );
    assert!(tabs_left_x >= 206.0 + 30.0, "tabs_left_x={tabs_left_x}");

    // 横幅右侧「启动游戏」按钮完整落在窗口内且不遮挡右侧控件
    let launch_btn = t.h.get(Role::Button, "启动游戏").rect();
    assert!(launch_btn.x + launch_btn.w <= 1800.0);
}

#[test]
fn cpui_stop_sync_button_toasts_and_keeps_auto_inject_state_consistent() {
    let mut t = AutoHarness::new(AppSettings::default());
    t.open_injection_tab_scrolled_to_auto_switch();

    // 开启自动注入后，注入总开关自动打开；点击「停止配置同步」不应篡改用户的开关配置，只停运行中会话
    t.h.click(Role::Switch, "游戏启动时自动注入");
    // 等待滚轮惯性滑行与开关动画完全结束（CPUI 会用「刹停滚动的按下」吞掉第一次点击）
    t.h.settle();
    t.h.app.injection_running = true;
    t.h.settle();

    t.h.click(Role::Button, "停止配置同步");
    t.h.settle();

    assert!(
        !t.h.app.injection_running,
        "点击停止配置同步后运行标志应复位"
    );
    // 开关状态保持用户选择（用户显式点停止同步只是停当前进程，不是改偏好）
    assert!(switch_on(&t.h, "游戏启动时自动注入"));
    assert!(switch_on(&t.h, "注入"));

    // 验证 Toast 通知出现在无障碍树中（Role::Status 的 label / description）
    let statuses: Vec<_> = t.h.all(Role::Status);
    let found_toast = statuses.iter().any(|s| {
        let label = s.node.label().unwrap_or("");
        let desc = s.node.description().unwrap_or("");
        label.contains("已停止配置同步") || desc.contains("已停止配置同步")
    });
    assert!(
        found_toast,
        "点击「停止配置同步」后应弹出 Toast 提示，当前 Status 节点: {:?}",
        statuses
            .iter()
            .map(|s| (s.node.label(), s.node.description()))
            .collect::<Vec<_>>()
    );
}

#[test]
fn cpui_injection_grid_disabled_state_matches_master_switch() {
    let mut t = AutoHarness::new(AppSettings::default());
    t.h.click(Role::Link, "启动游戏");
    t.settle();
    t.h.click(Role::Tab, "注入选项");
    t.settle();

    // 初始「注入」关：无障碍树中「帧率热开关」为禁用且为开（默认值不被网格禁用改变）
    assert!(!switch_on(&t.h, "注入"));
    let fps_sw = t.h.get(Role::Switch, "帧率热开关");
    assert!(fps_sw.node.is_disabled(), "注入关闭时网格开关应标记禁用");
    // 点击被禁用的开关不应改变数值
    t.h.click(Role::Switch, "帧率热开关");
    t.h.settle();
    assert!(switch_on(&t.h, "帧率热开关"), "禁用的网格开关点击无效");

    // 开启「注入」：网格开关解除禁用且可正常点击切换
    t.h.click(Role::Switch, "注入");
    t.h.settle();
    assert!(
        !t.h.get(Role::Switch, "帧率热开关").node.is_disabled(),
        "开启「注入」后网格开关应解除禁用"
    );
    t.h.click(Role::Switch, "帧率热开关");
    t.h.settle();
    assert!(
        !switch_on(&t.h, "帧率热开关"),
        "解除禁用后点击开关应正常关闭"
    );
}

#[test]
fn cpui_inject_launch_without_game_path_shows_warning_toast_without_injecting() {
    let mut t = AutoHarness::new(AppSettings::default());
    t.h.app.settings.launch.game_exe_path.clear();
    t.open_injection_tab_scrolled_to_auto_switch();

    // 「挂起启动并注入」按钮可能刚好在视口内，若不在则继续向下滚一点
    for _ in 0..5 {
        if t.h.get(Role::Button, "挂起启动并注入").rect().y + 32.0 < 1040.0 {
            break;
        }
        t.h.scroll_at((900.0, 600.0), 0.0, 300.0);
        t.h.advance(Duration::from_millis(200));
    }
    t.h.settle();
    t.h.click(Role::Button, "挂起启动并注入");
    t.h.settle();

    assert!(!t.h.app.injection_running, "游戏路径为空时不得启动注入");
    assert!(t.h.app.bridge.current_injection_status().is_none());
    let has_warning = t.h.all(Role::Status).iter().any(|s| {
        let l = s.node.label().unwrap_or("");
        let d = s.node.description().unwrap_or("");
        l.contains("请先设置游戏可执行文件路径") || d.contains("请先设置游戏可执行文件路径")
    });
    assert!(
        has_warning,
        "路径为空点击挂起启动并注入应提示设置游戏路径，Status={:?}",
        t.h.all(Role::Status)
            .iter()
            .map(|s| s.node.label().map(str::to_owned))
            .collect::<Vec<_>>()
    );
}
