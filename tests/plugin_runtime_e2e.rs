//! 真实动态库端到端测试：LoadLibrary/dlopen → init → start → 宿主回调 → 命令 → 配置 → stop。

#[path = "common/plugin_fixture.rs"]
mod fixture;

use std::path::{Path, PathBuf};

use serde_json::{json, Value};
use snap_ana::plugins::PluginRuntime;

fn find_file_named(dir: &Path, name: &str) -> Option<std::path::PathBuf> {
    for entry in std::fs::read_dir(dir).ok()? {
        let p = entry.ok()?.path();
        if p.is_dir() {
            if let Some(found) = find_file_named(&p, name) {
                return Some(found);
            }
        } else if p.file_name().and_then(|s| s.to_str()) == Some(name) {
            return Some(p);
        }
    }
    None
}

fn parse_last_json(rt: &PluginRuntime, id: &str) -> Value {
    let info = rt.scan().into_iter().find(|p| p.manifest.id == id).unwrap();
    serde_json::from_str(&info.last_result)
        .unwrap_or_else(|e| panic!("最近输出不是 JSON: {e}，原文: {}", info.last_result))
}

fn invoke_stats(rt: &PluginRuntime, id: &str) -> Value {
    let info = rt.scan().into_iter().find(|p| p.manifest.id == id).unwrap();
    rt.invoke_command(&info, "stats", json!({})).unwrap();
    fixture::wait_until(5, "stats 返回", || {
        let cur = rt.scan().into_iter().find(|p| p.manifest.id == id).unwrap();
        !cur.busy && !cur.last_result.is_empty()
    });
    parse_last_json(rt, id)
}

#[test]
fn real_dynamic_library_runs_lifecycle_and_host_api() {
    let base = fixture::fixture_root();
    let (plugins_root, dll_path) =
        fixture::write_plugin_package(&base, "hello-pkg", "real-e2e", "真实插件", false, json!({}));
    assert!(dll_path.is_file());

    let data_root = base.join("plugin-data");
    let rt = PluginRuntime::new(plugins_root, data_root.clone());

    // 启用即持久化并在后台启动（真实动态库 + init + start）
    let p = rt
        .scan()
        .into_iter()
        .find(|p| p.manifest.id == "real-e2e")
        .unwrap();
    assert!(!p.enabled);
    rt.set_plugin_enabled(&p, true).unwrap();

    fixture::wait_until(10, "插件运行中", || {
        let cur = rt
            .scan()
            .into_iter()
            .find(|p| p.manifest.id == "real-e2e")
            .unwrap();
        cur.running && !cur.busy
    });
    let cur = rt
        .scan()
        .into_iter()
        .find(|p| p.manifest.id == "real-e2e")
        .unwrap();
    assert!(cur.loaded);
    assert_eq!(
        cur.status_message, "mock 后台运行中",
        "插件通过 host->call 回调 status.set 生效"
    );

    // 插件 start 内部已调用 storage.set 写入持久化 kv.json
    let kv_path = find_file_named(&data_root, "kv.json").expect("插件写入了 kv.json");
    let kv_text = std::fs::read_to_string(kv_path).unwrap();
    assert!(kv_text.contains("last_start"), "kv 文件内容: {kv_text}");

    // 命令与配置默认值
    let stats = invoke_stats(&rt, "real-e2e");
    assert_eq!(stats["init"], 1);
    assert_eq!(stats["start"], 1);
    assert_eq!(stats["running"], 1);
    assert_eq!(stats["config"]["greeting"], json!("hello-default"));

    // 插件调用宿主 app.get_context
    let info = rt
        .scan()
        .into_iter()
        .find(|p| p.manifest.id == "real-e2e")
        .unwrap();
    rt.invoke_command(&info, "host-info", json!({})).unwrap();
    fixture::wait_until(5, "host-info 返回", || {
        let cur = rt
            .scan()
            .into_iter()
            .find(|p| p.manifest.id == "real-e2e")
            .unwrap();
        !cur.busy && cur.last_result.contains("plugin_id")
    });
    let ctx = parse_last_json(&rt, "real-e2e");
    assert_eq!(ctx["plugin_id"], json!("real-e2e"));
    assert_eq!(ctx["config"]["greeting"], json!("hello-default"));
    assert_eq!(ctx["offline_mode"], json!(false));

    // 运行期配置热更新
    rt.set_config_value(&info, "greeting", json!("updated-by-ui"))
        .unwrap();
    fixture::wait_until(5, "configure 回调", || {
        let s = invoke_stats(&rt, "real-e2e");
        s["configure"] == json!(1) && s["config"]["greeting"] == json!("updated-by-ui")
    });

    // 停用调用 stop，重新启用不重复 init（模块常驻复用）
    let cur = rt
        .scan()
        .into_iter()
        .find(|p| p.manifest.id == "real-e2e")
        .unwrap();
    rt.set_plugin_enabled(&cur, false).unwrap();
    fixture::wait_until(5, "插件停止", || {
        let cur = rt
            .scan()
            .into_iter()
            .find(|p| p.manifest.id == "real-e2e")
            .unwrap();
        !cur.running && !cur.busy
    });
    assert_eq!(rt.scan()[0].status_message, "已停用");

    let cur = rt
        .scan()
        .into_iter()
        .find(|p| p.manifest.id == "real-e2e")
        .unwrap();
    rt.set_plugin_enabled(&cur, true).unwrap();
    fixture::wait_until(5, "插件重新运行", || {
        let cur = rt
            .scan()
            .into_iter()
            .find(|p| p.manifest.id == "real-e2e")
            .unwrap();
        cur.running && !cur.busy
    });
    let stats = invoke_stats(&rt, "real-e2e");
    assert_eq!(stats["init"], 1, "同一模块重新启用只 init 一次");
    assert_eq!(stats["start"], 2);
    assert_eq!(stats["stop"], 1);

    rt.shutdown();
}

#[test]
fn startup_reconcile_and_single_file_plugin_work() {
    let base = fixture::fixture_root();
    // 1. 应用启动 reconcile 自动恢复已启用插件（无需手动点击开关）
    let (plugins_root, _dll) = fixture::write_plugin_package(
        &base,
        "auto-start-pkg",
        "auto-start-pkg",
        "自启插件",
        true,
        json!({ "id": "auto-start-pkg" }),
    );
    let rt = PluginRuntime::new(plugins_root.clone(), base.join("auto-data"));
    let list = rt.scan();
    rt.reconcile(&list);
    fixture::wait_until(10, "自启插件进入运行状态", || {
        rt.scan()
            .iter()
            .any(|p| p.manifest.id == "auto-start-pkg" && p.running)
    });
    rt.shutdown();

    // 2. 直接扔一个 .dll 到插件根目录（无 manifest），靠 info() 提供元数据与命令
    let base2 = fixture::fixture_root();
    let root2 = base2.join("plugins");
    std::fs::create_dir_all(&root2).unwrap();
    fixture::build_native_plugin_library(&root2);
    let single_src = root2.join("mock.dll");
    let single_dst = root2.join("my-single-plugin.dll");
    std::fs::rename(single_src, single_dst).unwrap();

    let rt2 = PluginRuntime::new(root2.clone(), base2.join("data"));
    let scanned = rt2.scan();
    assert_eq!(scanned.len(), 1);
    assert!(!scanned[0].has_manifest);
    let p = scanned.into_iter().next().unwrap();
    rt2.set_plugin_enabled(&p, true).unwrap();
    fixture::wait_until(10, "单文件插件启动", || {
        rt2.scan().iter().any(|p| p.running)
    });

    let cur = rt2.scan().into_iter().next().unwrap();
    assert!(cur
        .manifest
        .contributes
        .commands
        .iter()
        .any(|c| c.id == "stats"));
    // info() 提供的名称与版本展示到卡片
    assert_eq!(cur.manifest.name, "测试插件");
    assert_eq!(cur.manifest.version, "1.2.3");

    rt2.invoke_command(&cur, "ping", json!({})).unwrap();
    fixture::wait_until(5, "单文件插件命令返回", || {
        rt2.scan()[0]
            .last_result
            .contains("pong from native plugin")
    });
    rt2.shutdown();
}

#[test]
fn rust_sdk_example_cdylib_builds_loads_and_runs_background_thread() {
    let base = fixture::fixture_root();
    let repo = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let built_lib = if let Ok(prebuilt) = std::env::var("SNAP_ANA_EXAMPLE_DLL") {
        PathBuf::from(prebuilt)
    } else {
        let target_dir = repo.join("target/plugin-example-e2e");
        let example_manifest = repo.join("examples/plugins/hello/Cargo.toml");
        let output = std::process::Command::new(env!("CARGO"))
            .arg("build")
            .arg("--offline")
            .arg("--manifest-path")
            .arg(&example_manifest)
            .arg("--target-dir")
            .arg(&target_dir)
            .output()
            .expect("invoke cargo build for example plugin");
        assert!(
            output.status.success(),
            "示例插件编译失败：\n{}",
            String::from_utf8_lossy(&output.stderr)
        );
        if cfg!(windows) {
            target_dir.join("debug/snap_ana_hello_plugin.dll")
        } else {
            target_dir.join("debug/libsnap_ana_hello_plugin.so")
        }
    };
    assert!(
        built_lib.is_file(),
        "示例插件动态库应存在：{}",
        built_lib.display()
    );

    let root = base.join("plugins");
    let pkg = root.join("sdk-hello");
    std::fs::create_dir_all(&pkg).unwrap();
    std::fs::copy(&built_lib, pkg.join("snap_ana_hello_plugin.dll")).unwrap();
    std::fs::copy(
        repo.join("examples/plugins/hello/manifest.json"),
        pkg.join("manifest.json"),
    )
    .unwrap();
    snap_ana::plugins::set_plugin_enabled(&root, "example.hello", true).unwrap();

    let rt = PluginRuntime::new(root, base.join("data"));
    let list = rt.scan();
    // 走与正常桌面启动一致的 reconcile 自动启动链路
    rt.reconcile(&list);
    fixture::wait_until(10, "Rust SDK 示例插件启动", || {
        rt.scan().iter().any(|p| p.running)
    });

    let p = rt
        .scan()
        .into_iter()
        .find(|p| p.manifest.id == "example.hello")
        .unwrap();
    assert_eq!(p.status_message, "Hello 插件后台线程已启动");

    rt.invoke_command(&p, "stats", json!({})).unwrap();
    fixture::wait_until(5, "stats 返回", || {
        let cur = rt
            .scan()
            .into_iter()
            .find(|p| p.manifest.id == "example.hello")
            .unwrap();
        !cur.busy && cur.last_result.contains("worker_running")
    });
    let st = parse_last_json(&rt, "example.hello");
    assert_eq!(st["worker_running"], json!(true));

    rt.invoke_command(&p, "ping", json!({})).unwrap();
    fixture::wait_until(5, "ping 返回", || {
        rt.scan()
            .iter()
            .any(|p| p.last_result.contains("旅行者你好"))
    });

    // stop 必须唤醒 Condvar 并 join 后台线程（默认间隔 10 秒，若未唤醒会超时）
    let cur = rt
        .scan()
        .into_iter()
        .find(|p| p.manifest.id == "example.hello")
        .unwrap();
    rt.set_plugin_enabled(&cur, false).unwrap();
    fixture::wait_until(3, "后台线程被 stop 立即唤醒并回收", || {
        let cur = rt
            .scan()
            .into_iter()
            .find(|p| p.manifest.id == "example.hello")
            .unwrap();
        !cur.running && !cur.busy
    });
    rt.shutdown();
}
