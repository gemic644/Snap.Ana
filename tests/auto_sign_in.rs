//! 「启动时/每天自动签到」开关交互与持久化测试。

use std::sync::Arc;
use std::time::Duration;

use cpui::accesskit::{Role, Toggled};
use cpui_test::{Harness, Setup};
use snap_ana::config::AppSettings;
use snap_ana::storage::Database;
use snap_ana::ui::{Page, SnapAnaApp};

fn isolate_data_dir() {
    static INIT: std::sync::Once = std::sync::Once::new();
    INIT.call_once(|| {
        let dir =
            std::env::temp_dir().join(format!("snap-ana-auto-sign-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).ok();
        std::env::set_var("SNAP_HUTAO_DATA_DIR", &dir);
    });
}

fn make_harness() -> (Harness<SnapAnaApp>, tempfile::TempDir) {
    isolate_data_dir();
    let db_dir = tempfile::tempdir().unwrap();
    let db = Arc::new(Database::open(&db_dir.path().join("ui.sqlite")).unwrap());
    let mut settings = AppSettings::default();
    settings.auto_check_update = false;
    let mut app = SnapAnaApp::new(db, settings);
    app.offline_mode = true;
    app.page = Page::Services;
    app.services_tab = 0;
    let mut h = Harness::with(Setup::new().size(1600.0, 1000.0), app);
    h.advance(Duration::from_millis(300));
    (h, db_dir)
}

fn switch_toggled(h: &Harness<SnapAnaApp>, label: &str) -> bool {
    h.find(Role::Switch, label)
        .unwrap_or_else(|| panic!("无障碍树中应存在开关 {label}"))
        .node
        .toggled()
        == Some(Toggled::True)
}

#[test]
fn auto_sign_in_switch_defaults_off_and_persists() {
    let (mut h, _db_dir) = make_harness();
    assert!(!h.app.settings.auto_sign_in);
    assert!(!switch_toggled(&h, "启动时/每天自动签到"));

    h.click(Role::Switch, "启动时/每天自动签到");
    h.advance(Duration::from_millis(300));

    assert!(h.app.settings.auto_sign_in);
    assert!(switch_toggled(&h, "启动时/每天自动签到"));
    assert!(
        h.app.auto_sign_in_attempted.is_none(),
        "离线模式下不应发起自动签到"
    );
    assert!(
        AppSettings::load(&h.app.db).auto_sign_in,
        "开关状态应持久化到数据库"
    );
}
