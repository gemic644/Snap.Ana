//! 原生测试插件动态库夹具：把 mock_plugin.c 编译/复制为独立路径的真实动态库。
//! 每次生成独立文件路径，保证 Windows 下每个测试拥有独立模块实例与计数器。
#![allow(dead_code)]

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use serde_json::{json, Value};

static COUNTER: AtomicUsize = AtomicUsize::new(0);

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

pub fn fixture_root() -> PathBuf {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let n = COUNTER.fetch_add(1, Ordering::SeqCst);
    let dir = repo_root()
        .join("target")
        .join("plugin-fixtures")
        .join(format!("{}-{nanos}-{n}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn compile_unix_library(src: &Path, out: &Path) -> bool {
    let flag = if cfg!(target_os = "macos") {
        "-dynamiclib"
    } else {
        "-shared"
    };
    let mut cmd = Command::new("cc");
    cmd.arg(flag)
        .arg("-fPIC")
        .arg("-O2")
        .arg(src)
        .arg("-o")
        .arg(out);
    let status = cmd.status();
    status.map(|s| s.success()).unwrap_or(false)
}

pub fn build_native_plugin_library(dir: &Path) -> PathBuf {
    let out = dir.join("mock.dll");
    #[cfg(unix)]
    let src = repo_root().join("native/test_target/mock_plugin.c");

    #[cfg(windows)]
    {
        let prebuilt = repo_root().join("target/native-build/mock_plugin.dll");
        if !prebuilt.is_file() {
            let status = Command::new("cmd")
                .args(["/C", "scripts\\build-native.bat"])
                .current_dir(repo_root())
                .status()
                .expect("run scripts/build-native.bat");
            assert!(status.success(), "构建测试桩 DLL 失败");
        }
        std::fs::copy(&prebuilt, &out).expect("copy prebuilt mock_plugin.dll");
    }

    #[cfg(unix)]
    {
        let ok = compile_unix_library(&src, &out);
        if !ok {
            panic!("当前环境缺少 cc 编译器，无法构建原生插件测试桩 .so");
        }
    }

    out
}

pub fn write_plugin_package(
    base: &Path,
    folder: &str,
    plugin_id: &str,
    name: &str,
    enabled: bool,
    extra_manifest: Value,
) -> (PathBuf, PathBuf) {
    let root = base.join("plugins");
    let dir = root.join(folder);
    std::fs::create_dir_all(&dir).unwrap();
    build_native_plugin_library(&dir);

    let mut manifest = json!({
        "id": plugin_id,
        "name": name,
        "version": "1.0.0",
        "author": "fixture",
        "description": "真实动态库端到端测试插件",
        "entry": "mock.dll",
        "permissions": ["context", "storage", "toast", "status", "log"],
        "contributes": {
            "commands": [
                { "id": "stats", "title": "查看统计", "description": "返回生命周期计数" },
                { "id": "host-info", "title": "读取宿主信息" }
            ],
            "settings": [
                { "key": "greeting", "label": "问候语", "type": "string", "default": "hello-default" },
                { "key": "verbose", "label": "详细模式", "type": "boolean", "default": false }
            ]
        }
    });
    if let Some(extra) = extra_manifest.as_object() {
        for (k, v) in extra {
            manifest[k] = v.clone();
        }
    }
    std::fs::write(
        dir.join("manifest.json"),
        serde_json::to_string_pretty(&manifest).unwrap(),
    )
    .unwrap();
    snap_ana::plugins::set_plugin_enabled(&root, plugin_id, enabled).unwrap();
    (root, dir.join("mock.dll"))
}

pub fn wait_until(timeout_secs: u64, label: &str, mut cond: impl FnMut() -> bool) {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(timeout_secs);
    while !cond() {
        assert!(std::time::Instant::now() < deadline, "等待超时：{label}");
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
}
