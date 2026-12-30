//! UI 交互链路测试：在「插件管理」页点击启用开关 → 后台真实加载 DLL 运行 → 点击命令按钮 → 看到结果。

#[path = "common/plugin_fixture.rs"]
mod fixture;

use cpui::accesskit::Role;
use cpui_test::{Harness, Setup};
use snap_ana::config::AppSettings;
use snap_ana::plugins::default_plugins_dir;
use snap_ana::storage::Database;
use snap_ana::ui::{Page, SnapAnaApp};
use std::sync::Arc;

#[test]
fn plugins_page_toggle_runs_plugin_and_command_button_executes() {
    let base = fixture::fixture_root();
    // 隔离全局数据目录，确保 default_plugins_dir 落在测试临时目录内
    std::env::set_var("SNAP_HUTAO_DATA_DIR", &base);
    let plugins_dir = default_plugins_dir();
    fixture::write_plugin_package(
        &base,
        "ui-plugin",
        "ui-e2e-plugin",
        "界面联动插件",
        false,
        serde_json::json!({
            "id": "ui-e2e-plugin",
            "name": "界面联动插件"
        }),
    );
    let _ = plugins_dir;

    let db = Arc::new(Database::in_memory().unwrap());
    let settings = AppSettings {
        auto_check_update: false,
        ..AppSettings::default()
    };
    let mut app = SnapAnaApp::new(db, settings);
    app.offline_mode = true;
    app.page = Page::Plugins;
    // 初始列表已随构造扫描得到，不再依赖手动刷新
    assert_eq!(app.plugin_list.len(), 1);
    assert!(!app.plugin_list[0].enabled);

    let mut h = Harness::with(Setup::new().size(1400.0, 900.0), app);
    h.settle();

    h.click(Role::Switch, "启用 界面联动插件");
    fixture::wait_until(10, "UI 开关触发后台插件运行", || {
        h.frame();
        h.app.plugin_list.iter().any(|p| p.running)
    });
    assert!(h.app.plugin_list[0].enabled);

    // 展开详情并点击声明式命令按钮
    h.click(Role::Button, "详情与命令");
    h.settle();
    h.click(Role::Button, "查看统计");
    fixture::wait_until(5, "命令执行结果写入页面状态", || {
        h.frame();
        h.app.plugin_list[0].last_result.contains("\"start\"")
    });
    assert!(
        h.app.plugin_list[0].last_result.contains("\"running\": 1")
            || h.app.plugin_list[0].last_result.contains("\"running\":1")
    );

    // 原始 invoke 调试请求也可用
    h.click(Role::Button, "发送 invoke");
    fixture::wait_until(5, "调试 invoke 返回", || {
        h.frame();
        h.app.plugin_list[0]
            .last_result
            .contains("pong from native plugin")
    });

    // 停用后真正停止，开关状态持久化
    h.click(Role::Switch, "启用 界面联动插件");
    fixture::wait_until(5, "插件停用完成", || {
        h.frame();
        let p = &h.app.plugin_list[0];
        !p.running && !p.busy && !p.enabled
    });
    let states: serde_json::Value = serde_json::from_str(
        &std::fs::read_to_string(default_plugins_dir().join(".states.json")).unwrap(),
    )
    .unwrap();
    assert_eq!(states["ui-e2e-plugin"], false);
}
