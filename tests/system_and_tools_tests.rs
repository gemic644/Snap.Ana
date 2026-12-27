//! 系统工具与原生边界场景测试：
//! - 启动附加工具：只读属性递归清理、游戏时长会话记录防抖（短于 5 秒的误启动不计入统计）、计时器状态机；
//! - 解锁器共享内存布局保护：宿主周期下发 `write_env` 只能写配置区（16..140），不得覆盖 DLL 写入的状态头（0..16）与特征码偏移（140..320）；
//! - `UnlockerOptions` 参数安全裁剪与 `select_target_fps` 前后台帧率选择边界；
//! - 内嵌图鉴元数据完整性与跨表引用一致性；
//! - 主程序 `snap-ana --help` 真实二进制冒烟（带超时守护，不卡死）。

mod common;

use std::time::Duration;

use snap_ana::injector::{
    select_target_fps, IslandEnvironment, IslandState, UnlockerOptions, ISLAND_CONFIG_END,
    ISLAND_ENV_STRUCT_SIZE,
};
use snap_ana::launcher::extras::{
    clear_readonly_attributes, delete_preset, list_presets, playtime_stats,
    record_playtime_session, save_preset, PlaytimeTracker,
};
use snap_ana::launcher::LaunchConfig;
use snap_ana::metadata::{element_color_hex, MetadataStore};

// ============================================================================
// 场景 1：游戏目录只读属性清理（渠道转换前真实准备步骤）
// ============================================================================

#[test]
fn clear_readonly_attributes_recurses_into_subdirectories() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("Genshin Impact Game");
    let sub = root.join("YuanShen_Data").join("Managed");
    std::fs::create_dir_all(&sub).unwrap();

    let f1 = root.join("YuanShen.exe");
    let f2 = sub.join("metadata.dat");
    std::fs::write(&f1, b"MZ").unwrap();
    std::fs::write(&f2, b"meta").unwrap();

    // 将文件与只读子目录都设为只读
    for p in [&f1, &f2, &sub] {
        let mut perm = std::fs::metadata(p).unwrap().permissions();
        perm.set_readonly(true);
        std::fs::set_permissions(p, perm).unwrap();
    }
    assert!(std::fs::metadata(&f1).unwrap().permissions().readonly());

    let (dirs_ok, files_ok) = clear_readonly_attributes(root.clone()).unwrap();
    assert!(
        dirs_ok >= 1 && files_ok >= 2,
        "expected dirs>=1 and files>=2 cleared, got ({dirs_ok}, {files_ok})"
    );
    assert!(!std::fs::metadata(&f1).unwrap().permissions().readonly());
    assert!(!std::fs::metadata(&f2).unwrap().permissions().readonly());
    assert!(!std::fs::metadata(&sub).unwrap().permissions().readonly());

    // 清理后可以正常覆盖写入只读文件
    std::fs::write(&f1, b"MZ updated").unwrap();
    // 再次运行（已无可清理项）返回 0，不报错
    let second = clear_readonly_attributes(root).unwrap();
    assert_eq!(second, (0, 0));

    // 不存在的目录返回 Err 而不是 panic
    assert!(clear_readonly_attributes(dir.path().join("does_not_exist")).is_err());
}

// ============================================================================
// 场景 2：本地游戏时长统计（防抖、会话去重与格式化）
// ============================================================================

#[test]
fn playtime_tracking_ignores_short_flukes_and_aggregates_sessions() {
    let conn = rusqlite::Connection::open_in_memory().unwrap();
    assert_eq!(playtime_stats(&conn).unwrap(), (0, 0));

    // 误双击启动闪退（3 秒 < 5 秒阈值）不应计入总时长
    record_playtime_session(&conn, 3).unwrap();
    assert_eq!(playtime_stats(&conn).unwrap(), (0, 0));

    // 两段正常游戏会话：3600s 与 1850s
    record_playtime_session(&conn, 3600).unwrap();
    record_playtime_session(&conn, 1850).unwrap();
    assert_eq!(playtime_stats(&conn).unwrap(), (5450, 2));
    assert_eq!(PlaytimeTracker::format_hms(5450), "01:30:50");
    assert_eq!(PlaytimeTracker::format_hms(0), "00:00:00");

    // 状态机：未运行 -> 启动游戏 -> 持续运行 -> 退出 -> 持久化到 SQLite
    let mut tracker = PlaytimeTracker::default();
    assert!(tracker.current_session_secs().is_none());
    assert_eq!(
        tracker.on_running_change(true),
        None,
        "starting session returns None"
    );
    assert!(
        tracker.current_session_secs().is_some(),
        "running session exposes live timer"
    );
    // 重复检测到运行中不应重置起始时刻
    assert_eq!(tracker.on_running_change(true), None);
    assert!(tracker.current_session_secs().is_some());
    let elapsed = tracker.on_running_change(false);
    assert!(
        elapsed.is_some(),
        "stopping session returns elapsed seconds"
    );
    assert!(tracker.current_session_secs().is_none());
    // 再次轮询未运行状态不会重复产出会话
    assert_eq!(tracker.on_running_change(false), None);

    // 启动预设保存同名覆盖（upsert by name）不堆积重复行
    let cfg1 = LaunchConfig {
        width: 1920,
        ..Default::default()
    };
    let cfg2 = LaunchConfig {
        width: 2560,
        ..Default::default()
    };
    save_preset(&conn, "日常", &cfg1).unwrap();
    save_preset(&conn, "日常", &cfg2).unwrap();
    let presets = list_presets(&conn).unwrap();
    assert_eq!(
        presets.len(),
        1,
        "saving preset with same name overwrites in place"
    );
    assert_eq!(presets[0].config.width, 2560);
    delete_preset(&conn, presets[0].id).unwrap();
    assert!(list_presets(&conn).unwrap().is_empty());
}

// ============================================================================
// 场景 3：解锁器共享内存协议保护（宿主持久同步不破坏 DLL 侧数据）
// ============================================================================

#[test]
fn shared_mapping_write_env_preserves_dll_header_and_scanned_offsets() {
    // 纯内存模拟 320 字节布局 + 共享内存行为（不占用全局 ISLAND_ENV_NAME，避免与其它注入测试并行冲突）
    let mut raw = [0u8; 1024];
    let mut host_env = IslandEnvironment::default();

    // 1. 模拟初始 write_full：全部 320 字节写入
    raw[..ISLAND_ENV_STRUCT_SIZE].copy_from_slice(&host_env.to_bytes());
    assert_eq!(
        u32::from_ne_bytes(raw[4..8].try_into().unwrap()),
        IslandState::None as u32
    );

    // 2. 模拟注入的 DLL 启动后写入头部状态（State=Started(2), LastError=0, Uid=61234567）
    //    和特征码扫描结果 Offsets（140..320）
    raw[4..8].copy_from_slice(&(IslandState::Started as u32).to_ne_bytes());
    raw[12..16].copy_from_slice(&61234567u32.to_ne_bytes());
    for i in 0..45 {
        let off = 140 + i * 4;
        raw[off..off + 4].copy_from_slice(&(0xDEAD_0000u32 + i as u32).to_ne_bytes());
    }

    // 3. 宿主每 500ms 调用 write_env：只拷贝 16..ISLAND_CONFIG_END（140）配置区
    let mut opts = UnlockerOptions::default();
    opts.target_fov = 88.0;
    opts.target_fps = 240;
    opts.disable_fog = true;
    opts.apply_to(&mut host_env, false, opts.target_fps);
    raw[16..ISLAND_CONFIG_END].copy_from_slice(&host_env.to_bytes()[16..ISLAND_CONFIG_END]);

    // 验证头部和 Offsets 未被宿主覆盖，而 FOV 和 FPS 已被更新
    assert_eq!(
        u32::from_ne_bytes(raw[4..8].try_into().unwrap()),
        IslandState::Started as u32,
        "DLL state in header must be preserved across host config sync"
    );
    assert_eq!(
        u32::from_ne_bytes(raw[12..16].try_into().unwrap()),
        61234567
    );
    assert_eq!(
        u32::from_ne_bytes(raw[140..144].try_into().unwrap()),
        0xDEAD_0000,
        "DLL scanned offsets must never be reset to 0 by periodic host sync"
    );
    let fov_bits = f32::from_ne_bytes(raw[28..32].try_into().unwrap());
    assert!((fov_bits - 88.0).abs() < 1e-6);
    assert_eq!(i32::from_ne_bytes(raw[44..48].try_into().unwrap()), 240);
}

#[test]
fn unlocker_options_clamps_unsafe_values_and_fps_selection_rules() {
    let mut env = IslandEnvironment::default();
    let opts = UnlockerOptions {
        enable_fps: false,
        background_fps_enabled: false,
        target_fov: 999.0,  // 超出视野安全上限
        target_fps: 100000, // 超出帧率上限
        ..Default::default()
    };
    opts.apply_to(&mut env, true, 99999);
    assert_eq!(env.field_of_view, 175.0, "FOV must be clamped to <=175");
    assert_eq!(env.target_frame_rate, 2000, "FPS must be clamped to <=2000");
    assert_eq!(env.is_oversea, 1);
    assert_eq!(env.provide_offsets, 0);
    assert_eq!(
        env.enable_set_target_frame_rate, 0,
        "when both fps switches disabled, DLL frame unlock must be disabled"
    );

    // 后台帧率开启但前台帧率关闭时，总开关仍应打开（后台省电生效）
    let opts_bg = UnlockerOptions {
        enable_fps: false,
        background_fps_enabled: true,
        target_fov: -50.0,
        ..Default::default()
    };
    opts_bg.apply_to(&mut env, false, 0);
    assert_eq!(env.enable_set_target_frame_rate, 1);
    assert_eq!(env.field_of_view, 10.0, "minimum FOV clamped to 10");
    assert_eq!(env.target_frame_rate, 1, "minimum FPS clamped to 1");

    // select_target_fps 规则矩阵
    assert_eq!(
        select_target_fps(true, 144, true, 30, 500, 500),
        144,
        "game focused -> fg fps"
    );
    assert_eq!(
        select_target_fps(true, 144, true, 30, 500, 999),
        30,
        "another window focused -> bg fps"
    );
    assert_eq!(
        select_target_fps(true, 144, true, 30, 500, 0),
        144,
        "foreground pid unknown (0) -> fg fps"
    );
    assert_eq!(
        select_target_fps(true, 144, true, 30, 0, 999),
        144,
        "game pid 0 -> fg fps"
    );
    assert_eq!(
        select_target_fps(true, 144, true, 0, 500, 999),
        144,
        "invalid background fps (0) -> fallback to fg fps"
    );
    assert_eq!(
        select_target_fps(false, 144, true, 30, 500, 999),
        144,
        "frame rate unlock disabled -> no bg switch"
    );
}

// ============================================================================
// 场景 4：内嵌图鉴元数据跨表引用与成长曲线一致性
// ============================================================================

#[test]
fn metadata_cross_references_and_progression_curves_are_consistent() {
    let meta = MetadataStore::get();

    // 所有角色的突破材料 ID 都能在材料表中查到（排除摩拉 202 等通用代币或经验书）
    let mut missing_refs = Vec::new();
    for avatar in meta.avatars() {
        for entries in avatar.costs.values() {
            for e in entries {
                if meta.material_by_id(e.id).is_none() {
                    missing_refs.push((avatar.name.clone(), e.id, e.name.clone()));
                }
            }
        }
    }
    assert!(
        missing_refs.is_empty(),
        "all avatar ascension material IDs must exist in materials metadata: {missing_refs:?}"
    );

    // 武器成长曲线：护摩之杖基础攻击力随等级单调递增
    let mut prev = 0.0;
    for lv in [1, 20, 40, 60, 80, 90] {
        let (atk, _) = meta.weapon_base_stats_at_level(13501, lv).unwrap();
        assert!(
            atk > prev,
            "weapon atk must increase with level: lv{lv}={atk} <= prev {prev}"
        );
        prev = atk;
    }

    // 元素颜色与图标 URL 生成
    assert_ne!(element_color_hex("火"), element_color_hex("水"));
    assert!(element_color_hex("未知元素") != 0);
    assert!(meta.avatar_icon_url(10000046).unwrap().ends_with(".png"));
    assert!(meta
        .weapon_icon_url(13501)
        .unwrap()
        .contains("enka.network"));
    // 部分名称模糊搜索（包含关系）能找到角色
    assert!(meta.avatar_by_name("胡桃").is_some());
}

// ============================================================================
// 场景 5：主程序二进制 CLI 冒烟（--help 带超时守护）
// ============================================================================

#[test]
fn cli_binary_help_exits_cleanly_with_timeout_guard() {
    let bin = env!("CARGO_BIN_EXE_snap-ana");
    let mut child = std::process::Command::new(bin)
        .arg("--help")
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .expect("spawn snap-ana --help");

    let deadline = std::time::Instant::now() + Duration::from_secs(10);
    loop {
        match child.try_wait().expect("try_wait child") {
            Some(status) => {
                assert!(
                    status.success(),
                    "snap-ana --help should exit with success code: {status}"
                );
                break;
            }
            None => {
                if std::time::Instant::now() > deadline {
                    let _ = child.kill();
                    let _ = child.wait();
                    panic!("snap-ana --help did not exit within 10 seconds (GUI subsystem attach hang?)");
                }
                std::thread::sleep(Duration::from_millis(50));
            }
        }
    }
}

// ============================================================================
// 场景 6：Cookie 隐私保护（记住/不记住 Cookie 的磁盘写入与清除）与自定义数据目录
// ============================================================================
// 子进程方式隔离 `SNAP_HUTAO_DATA_DIR` 环境变量，避免修改进程级环境变量影响并行运行的其他测试。

#[test]
fn cookie_privacy_and_custom_data_dir_subprocess() {
    if std::env::var("SNAP_ANA_COOKIE_PRIVACY_CHILD").is_ok() {
        // —— 子进程内部执行真实断言 ——
        use snap_ana::config::AppSettings;
        let dir = std::env::var("SNAP_HUTAO_DATA_DIR").unwrap();
        let data_dir = std::path::PathBuf::from(&dir);
        assert_eq!(snap_ana::storage::default_data_dir(), data_dir);
        assert_eq!(
            snap_ana::storage::default_db_path(),
            data_dir.join("gacha.sqlite")
        );

        let db_path = data_dir.join("user.sqlite");
        let db = snap_ana::storage::Database::open(&db_path).unwrap();
        let cookie_local = data_dir.join("cookie.local");

        // 1. 默认未开启 remember_cookie：保存带 Cookie 的配置，SQLite 与 cookie.local 都不能留存 Cookie
        let mut s = AppSettings {
            cookie: "cookie_token=SECRET_SHOULD_NOT_HIT_DISK".into(),
            remember_cookie: false,
            ..Default::default()
        };
        s.save(&db).unwrap();
        assert!(
            !cookie_local.exists(),
            "cookie.local must NOT be created when remember_cookie=false"
        );
        let raw_kv = db.get_kv("app_settings_v1").unwrap().unwrap();
        assert!(
            !raw_kv.contains("SECRET_SHOULD_NOT_HIT_DISK"),
            "cookie must be stripped from SQLite when remember_cookie=false"
        );
        assert_eq!(AppSettings::load(&db).cookie, "");

        // 2. 开启 remember_cookie：写入 cookie.local 并可在重新加载时恢复
        s.remember_cookie = true;
        s.cookie = "cookie_token=REMEMBERED_OK".into();
        s.save(&db).unwrap();
        assert!(cookie_local.exists());
        assert_eq!(
            std::fs::read_to_string(&cookie_local).unwrap(),
            "cookie_token=REMEMBERED_OK"
        );
        assert_eq!(AppSettings::load(&db).cookie, "cookie_token=REMEMBERED_OK");

        // 3. 重新关闭 remember_cookie：磁盘 cookie.local 必须立即删除，下次 load 不会带出 Cookie
        s.remember_cookie = false;
        s.save(&db).unwrap();
        assert!(
            !cookie_local.exists(),
            "turning off remember_cookie must delete existing cookie.local"
        );
        assert_eq!(AppSettings::load(&db).cookie, "");

        // 4. 损坏的 JSON 设置项不会导致 panic，回退到默认配置
        db.set_kv("app_settings_v1", "{ corrupted json").unwrap();
        let fallback = AppSettings::load(&db);
        assert_eq!(fallback.uid_input, "");
        assert!(
            fallback.auto_check_update,
            "default auto_check_update should be true"
        );

        return;
    }

    let dir = tempfile::tempdir().unwrap();
    let exe = std::env::current_exe().unwrap();
    let out = std::process::Command::new(exe)
        .args([
            "--exact",
            "cookie_privacy_and_custom_data_dir_subprocess",
            "--nocapture",
        ])
        .env("SNAP_ANA_COOKIE_PRIVACY_CHILD", "1")
        .env("SNAP_HUTAO_DATA_DIR", dir.path())
        .output()
        .expect("spawn child test process");

    assert!(
        out.status.success(),
        "cookie privacy subprocess assertions failed:\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
}

#[test]
fn device_identity_and_fp_cache_persist_subprocess() {
    if std::env::var("SNAP_ANA_DEVICE_FP_CHILD").is_ok() {
        use snap_ana::hoyolab::{persistent_device_id, request_device_fp_at, resolve_device_pair};
        let data_dir = std::path::PathBuf::from(std::env::var("SNAP_HUTAO_DATA_DIR").unwrap());

        // 1. persistent_device_id 生成合法 36 位 UUID 并写入本机目录，多次调用保持一致
        let did1 = persistent_device_id();
        assert_eq!(did1.len(), 36);
        assert_eq!(did1.chars().filter(|c| *c == '-').count(), 4);
        assert_eq!(persistent_device_id(), did1);
        assert!(data_dir.join("device_identity.json").exists());

        // 2. 本地模拟 getFp 服务器返回指纹后，请求战绩接口会自动申请、携带 x-rpc-device_fp 并落盘缓存
        //    注意：模拟服务器是回环地址，因此这里直接测试 request_device_fp_at 的请求体契约
        let server = common::MockHttpServer::start(|req| {
            let body: serde_json::Value = serde_json::from_slice(&req.body).unwrap();
            assert_eq!(body["platform"], serde_json::json!("2"));
            assert_eq!(body["app_name"], serde_json::json!("bbs_cn"));
            let ext: serde_json::Value =
                serde_json::from_str(body["ext_fields"].as_str().unwrap()).unwrap();
            assert!(ext["oaid"].as_str().is_some_and(|s| !s.is_empty()));
            assert_eq!(ext["debugStatus"], serde_json::json!(0));
            assert!(body["bbs_device_id"]
                .as_str()
                .is_some_and(|s| !s.is_empty()));
            common::MockResponse::json(&serde_json::json!({
                "retcode": 0, "message": "OK",
                "data": { "code": 200, "device_fp": "fp_test_abcdef123", "msg": "ok" }
            }))
        });
        let fp = request_device_fp_at(
            &format!("{}/getFp", server.base_url),
            &did1,
            "0123456789ABCDEF",
        )
        .unwrap();
        assert_eq!(fp, "fp_test_abcdef123");
        assert_eq!(server.request_count(), 1);

        // 3. 回环地址的战绩请求不会自动写入或携带本机持久化指纹（隔离离线测试）
        let rec = common::MockHttpServer::start(|_| {
            common::MockResponse::json(
                &serde_json::json!({ "retcode": 0, "message": "OK", "data": { "ok": true } }),
            )
        });
        let url = format!("{}/game_record?role_id=123456789", rec.base_url);
        let acc = snap_ana::hoyolab::HoyolabAccount::new("123456789", "cookie_token=x").unwrap();
        acc.get_game_record(&url, &url).unwrap();
        assert!(
            rec.snapshot_requests()[0]
                .header("x-rpc-device_fp")
                .is_none(),
            "loopback mock requests must not carry local cached device_fp"
        );
        // 直接传入指纹时回环地址会携带
        let acc2 = acc.with_device_info("did-fixed", "fp-explicit");
        acc2.get_game_record(&url, &url).unwrap();
        assert_eq!(
            rec.snapshot_requests()[1].header("x-rpc-device_fp"),
            Some("fp-explicit")
        );
        assert_eq!(
            rec.snapshot_requests()[1].header("x-rpc-device_id"),
            Some("did-fixed")
        );

        // 4. 非回环地址在已有有效缓存（通过预写 device_fp.json 模拟）时不发网络请求、直接返回缓存配对
        std::fs::write(
            data_dir.join("device_fp.json"),
            serde_json::json!({
                "device_id": did1,
                "device_fp": "fp_cached_valid_123",
                "fetched_at": chrono::Utc::now().timestamp(),
            })
            .to_string(),
        )
        .unwrap();
        let (pdid, pfp) =
            resolve_device_pair("", "", "https://api-takumi-record.mihoyo.com/game_record");
        assert_eq!(pdid, did1);
        assert_eq!(pfp, "fp_cached_valid_123");
        return;
    }

    let dir = tempfile::tempdir().unwrap();
    let exe = std::env::current_exe().unwrap();
    let out = std::process::Command::new(exe)
        .args([
            "--exact",
            "device_identity_and_fp_cache_persist_subprocess",
            "--nocapture",
        ])
        .env("SNAP_ANA_DEVICE_FP_CHILD", "1")
        .env("SNAP_HUTAO_DATA_DIR", dir.path())
        .output()
        .expect("spawn child test process");

    assert!(
        out.status.success(),
        "device identity subprocess assertions failed:\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
}

// ============================================================================
// 场景 7：启动器接口的远程版本查询（本地模拟 getGameBranches，不访问外网）
// ============================================================================

#[test]
fn remote_versions_are_read_from_the_launcher_branch_api() {
    use snap_ana::launcher::version::fetch_remote_versions_from;
    use snap_ana::launcher::LaunchSchemeKind;

    let server = common::MockHttpServer::start(|_| {
        common::MockResponse::json(&serde_json::json!({
            "retcode": 0,
            "message": "OK",
            "data": {
                "game_branches": [
                    {
                        "game": { "id": "gopR6Cufr3", "biz": "hk4e_global" },
                        "main": { "package_id": "p", "branch": "main", "password": "x", "tag": "7.4.0" },
                        "pre_download": { "package_id": "p", "branch": "predownload", "password": "x", "tag": "7.5.0" }
                    },
                    {
                        "game": { "id": "1Z8W5NHUQb", "biz": "hk4e_cn" },
                        "main": { "package_id": "q", "branch": "main", "password": "y", "tag": "7.3.0" },
                        "pre_download": null
                    }
                ]
            }
        }))
    });

    // 国际服：最新 7.4.0、预下载 7.5.0
    let oversea = fetch_remote_versions_from(LaunchSchemeKind::OverseaOfficial, &server.base_url)
        .expect("oversea branches");
    assert_eq!(oversea.latest.as_deref(), Some("7.4.0"));
    assert_eq!(oversea.predownload.as_deref(), Some("7.5.0"));
    assert!(oversea.has_update(Some("7.3.0")));
    assert!(oversea.has_predownload(Some("7.3.0")));
    assert!(!oversea.has_update(Some("7.4.0")));

    // 国服：最新 7.3.0、未开放预下载
    let cn = fetch_remote_versions_from(LaunchSchemeKind::CnOfficial, &server.base_url)
        .expect("cn branches");
    assert_eq!(cn.latest.as_deref(), Some("7.3.0"));
    assert_eq!(cn.predownload, None);
    assert!(!cn.has_update(Some("7.3.0")));
    assert!(!cn.has_predownload(Some("7.3.0")));

    // 每次请求带的是该服务器自己的 launcher_id 与 game_id
    let reqs = server.snapshot_requests();
    assert_eq!(reqs.len(), 2);
    assert!(reqs[0]
        .path_and_query
        .starts_with("/hyp/hyp-connect/api/getGameBranches"));
    assert_eq!(
        reqs[0].query_param("game_ids[]").as_deref(),
        Some("gopR6Cufr3")
    );
    assert_eq!(
        reqs[0].query_param("launcher_id").as_deref(),
        Some("VYTpXlbWo8")
    );
    assert_eq!(
        reqs[1].query_param("game_ids[]").as_deref(),
        Some("1Z8W5NHUQb")
    );
    assert_eq!(
        reqs[1].query_param("launcher_id").as_deref(),
        Some("jGHBHlcOq1")
    );
}

#[test]
fn remote_versions_report_api_errors_and_skip_cloud() {
    use snap_ana::launcher::version::fetch_remote_versions_from;
    use snap_ana::launcher::LaunchSchemeKind;

    let rejected = common::MockHttpServer::start(|_| {
        common::MockResponse::json(&serde_json::json!({
            "retcode": -1, "message": "boom", "data": null
        }))
    });
    let err = fetch_remote_versions_from(LaunchSchemeKind::CnOfficial, &rejected.base_url)
        .expect_err("non-zero retcode must be an error");
    assert!(err.to_string().contains("boom"), "unexpected error: {err}");

    let empty = common::MockHttpServer::start(|_| {
        common::MockResponse::json(&serde_json::json!({
            "retcode": 0, "message": "OK", "data": { "game_branches": [] }
        }))
    });
    assert!(
        fetch_remote_versions_from(LaunchSchemeKind::CnOfficial, &empty.base_url).is_err(),
        "缺少本游戏分支时必须报错，而不是静默当作没有更新"
    );

    // 云·原神没有本地游戏版本：不发请求直接报错
    assert!(fetch_remote_versions_from(LaunchSchemeKind::Cloud, &empty.base_url).is_err());
    assert_eq!(empty.request_count(), 1);
}

// ============================================================================
// 场景 N：「自动化任务」联动接线与旧版设置兼容
// ============================================================================

/// 旧版本落库的设置没有 `automation` 字段：必须按默认值补齐，而不是整体回退导致用户设置丢失。
#[test]
fn legacy_settings_without_automation_field_load_with_defaults() {
    use snap_ana::config::AppSettings;

    let dir = tempfile::tempdir().unwrap();
    let db = snap_ana::storage::Database::open(&dir.path().join("user.sqlite")).unwrap();

    let mut settings = AppSettings::default();
    settings.launch.width = 2560;
    settings.accent_index = 3;
    let mut legacy = serde_json::to_value(settings).unwrap();
    legacy
        .as_object_mut()
        .expect("设置应序列化为对象")
        .remove("automation");
    db.set_kv("app_settings_v1", &legacy.to_string()).unwrap();

    let loaded = AppSettings::load(&db);
    assert!(!loaded.automation.enabled);
    assert_eq!(loaded.automation.bettergi_path, "");
    // 其余字段按原值保留，证明没有整体回退到默认配置
    assert_eq!(loaded.launch.width, 2560);
    assert_eq!(loaded.accent_index, 3);
}

/// 开启「自动化任务」时启动线程必须派生联动，且先回报「游戏已启动」再回报联动结果；
/// 关闭时不得派生联动线程。
#[cfg(windows)]
#[test]
fn launch_with_automation_reports_game_started_before_automation_outcome() {
    use std::path::PathBuf;

    use cpui::Waker;
    use snap_ana::background::{TaskBridge, TaskEvent};
    use snap_ana::launcher::automation::{AutomationConfig, AutomationOutcome};

    let sys32 = std::env::var("SystemRoot").unwrap_or_else(|_| r"C:\Windows".into());
    let cmd_exe = PathBuf::from(sys32).join("System32").join("cmd.exe");
    assert!(cmd_exe.is_file());

    let dir = tempfile::tempdir().unwrap();
    let exe_copy = dir.path().join("fake_yuanshen_automation.exe");
    std::fs::copy(&cmd_exe, &exe_copy).unwrap();
    let cfg = LaunchConfig {
        game_exe_path: exe_copy.display().to_string(),
        arguments_enabled: false,
        extra_args: "/c exit".into(),
        ..Default::default()
    };

    // 1. 开启联动：指定的路径不存在时联动立即返回「协议未注册」，不会等待游戏主窗口
    let bridge = TaskBridge::new();
    bridge.start_launch(
        Waker::new(|| {}),
        cfg.clone(),
        String::new(),
        AutomationConfig {
            enabled: true,
            bettergi_path: r"Z:\definitely-missing\BetterGI.exe".into(),
        },
    );
    let mut events = Vec::new();
    let collected = common::wait_until(Duration::from_secs(10), || {
        events.extend(bridge.drain());
        events.len() >= 2
    });
    assert!(collected, "应收到启动与联动两个事件，实际：{events:?}");
    assert!(
        matches!(events[0], TaskEvent::GameLaunched(Ok(_))),
        "第一个事件应为游戏已启动：{events:?}"
    );
    assert!(
        matches!(
            events[1],
            TaskEvent::AutomationDone(AutomationOutcome::ProtocolNotRegistered)
        ),
        "第二个事件应为联动结果：{events:?}"
    );

    // 2. 关闭联动：只收到启动事件
    let bridge = TaskBridge::new();
    bridge.start_launch(
        Waker::new(|| {}),
        cfg,
        String::new(),
        AutomationConfig::default(),
    );
    let mut events = Vec::new();
    let launched = common::wait_until(Duration::from_secs(10), || {
        events.extend(bridge.drain());
        !events.is_empty()
    });
    assert!(launched, "应收到游戏已启动事件");
    std::thread::sleep(Duration::from_millis(300));
    events.extend(bridge.drain());
    assert_eq!(events.len(), 1, "关闭联动时不应有额外事件：{events:?}");
    assert!(matches!(events[0], TaskEvent::GameLaunched(Ok(_))));
}
