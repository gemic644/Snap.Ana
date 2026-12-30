//! 标题栏两个核心控件的行为测试：
//! - 「在线 · 切换离线 / 离线模式 · 重新连接」真正切换离线状态并重置联网标记；
//! - 「后台任务」面板展示真实运行中的后台任务，并支持取消可取消任务；
//! - 离线模式下会拦截手动发起的网络请求。

use std::sync::Arc;
use std::time::Duration;

use cpui::accesskit::Role;
use cpui_test::{Harness, Setup};
use snap_ana::config::AppSettings;
use snap_ana::storage::Database;
use snap_ana::ui::{Page, SnapAnaApp};

fn isolate_data_dir() {
    static INIT: std::sync::Once = std::sync::Once::new();
    INIT.call_once(|| {
        let dir =
            std::env::temp_dir().join(format!("snap-ana-titlebar-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).ok();
        std::env::set_var("SNAP_HUTAO_DATA_DIR", &dir);
    });
}

fn make_harness(offline: bool) -> Harness<SnapAnaApp> {
    isolate_data_dir();
    let dir = tempfile::tempdir().unwrap();
    let db = Arc::new(Database::open(&dir.path().join("ui.sqlite")).unwrap());
    std::mem::forget(dir);
    let mut settings = AppSettings::default();
    settings.auto_check_update = false;
    let mut app = SnapAnaApp::new(db, settings);
    app.offline_mode = offline;
    // 防止测试环境向真实外网自动发请求
    app.home_ann_auto_loaded = true;
    app.startup_update_checked = true;
    let mut h = Harness::with(Setup::new().size(1360.0, 860.0).motion(false), app);
    h.advance(Duration::from_millis(300));
    h
}

fn has_status_containing(h: &Harness<SnapAnaApp>, needle: &str) -> bool {
    h.all(Role::Status)
        .iter()
        .any(|el| el.name().is_some_and(|n| n.contains(needle)))
}

#[test]
fn offline_button_switches_online_to_offline() {
    let mut h = make_harness(false);
    assert!(h.find(Role::Button, "在线 · 切换离线").is_some());
    assert!(h.find(Role::Button, "离线模式 · 重新连接").is_none());

    h.click(Role::Button, "在线 · 切换离线");
    h.advance(Duration::from_millis(400));

    assert!(
        h.app.offline_mode,
        "clicking the button must enter offline mode"
    );
    assert!(h.find(Role::Button, "离线模式 · 重新连接").is_some());
    assert!(h.find(Role::Button, "在线 · 切换离线").is_none());
    assert!(
        has_status_containing(&h, "已进入离线模式"),
        "entering offline mode must show immediate feedback"
    );
}

#[test]
fn prepare_reconnect_resets_online_state_flags() {
    let mut h = make_harness(true);
    h.app.home_ann_auto_loaded = true;
    h.app.home_auto_loaded_for = Some("123:abc".into());
    h.app.startup_update_checked = true;
    h.app.home_auto_error = Some("旧错误".into());

    h.app.prepare_reconnect();

    assert!(!h.app.offline_mode);
    assert!(!h.app.home_ann_auto_loaded);
    assert!(h.app.home_auto_loaded_for.is_none());
    assert!(!h.app.startup_update_checked);
    assert!(h.app.home_auto_error.is_none());
}

#[test]
fn background_tasks_popover_lists_and_cancels_tasks() {
    let mut h = make_harness(true);
    let cancellable_id = h.app.bridge.register_test_task("可取消测试任务", true);
    let plain_id = h.app.bridge.register_test_task("只读测试任务", false);
    h.advance(Duration::from_millis(200));

    h.click(Role::Button, "后台任务 ⌄");
    h.advance(Duration::from_millis(400));

    assert!(h.find(Role::Label, "2 项运行中").is_some());
    assert!(h.find(Role::Label, "可取消测试任务").is_some());
    assert!(h.find(Role::Label, "只读测试任务").is_some());
    let cancel_buttons: Vec<_> = h
        .all(Role::Button)
        .into_iter()
        .filter(|b| b.name() == Some("取消"))
        .collect();
    assert_eq!(
        cancel_buttons.len(),
        1,
        "only cancellable tasks expose a cancel button"
    );

    h.click_at(cancel_buttons[0].center());
    h.advance(Duration::from_millis(400));
    assert!(h
        .app
        .bridge
        .active_tasks()
        .iter()
        .any(|t| t.id == cancellable_id && t.cancelling));
    assert!(h.find(Role::Label, "正在取消...").is_some());
    assert!(has_status_containing(&h, "正在取消后台任务"));

    h.app.bridge.remove_test_task(cancellable_id);
    h.app.bridge.remove_test_task(plain_id);
    h.advance(Duration::from_millis(400));
    assert!(h.find(Role::Label, "当前没有正在运行的后台任务").is_some());
}

#[test]
fn offline_mode_blocks_manual_gacha_fetch() {
    let mut h = make_harness(true);
    h.click(Role::Link, "祈愿记录");
    h.advance(Duration::from_millis(400));
    assert_eq!(h.app.page, Page::Gacha);

    h.click(Role::Button, "刷新");
    h.advance(Duration::from_millis(300));
    h.click(Role::Button, "增量更新");
    h.advance(Duration::from_millis(300));

    assert!(!h.app.fetch_in_flight);
    assert!(
        has_status_containing(&h, "离线模式下不会请求网络"),
        "manual network actions must be blocked in offline mode"
    );
}
