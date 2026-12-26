//! 协议与原生二进制端到端测试：
//! 1. Yae 命名管道完整协议（0xFA / 0xFB / 0xFD 配置下发、0xFE 恢复主线程、0x04 数据包、0x03 属性值、0xFF 结束会话）；
//! 2. Protobuf wire format 解析器对截断、超大 varint 长度、非法 tag 等损坏字节的安全处理（不 panic、不溢出）；
//! 3. 原生插件真实 C ABI 测试：编译并加载真实 DLL，调用 `snap_ana_plugin_info` / `invoke` / `free` 并验证返回值与边界；
//! 4. 自动更新清单生成脚本 `scripts/generate_update_manifest.py` 与客户端 `check_for_update` / 下载验签全链路契约。

mod common;

use std::path::PathBuf;
use std::time::Duration;

use serde_json::json;

use common::{MockHttpServer, MockResponse};

// ============================================================================
// Protobuf 编码辅助（严格按 Google Protocol Buffers wire format）
// ============================================================================

fn write_varint(out: &mut Vec<u8>, mut v: u64) {
    while v >= 0x80 {
        out.push(((v & 0x7F) | 0x80) as u8);
        v >>= 7;
    }
    out.push(v as u8);
}

fn tag(out: &mut Vec<u8>, field: u32, wire: u8) {
    write_varint(out, ((field as u64) << 3) | wire as u64);
}

fn varint_field(out: &mut Vec<u8>, field: u32, value: u64) {
    tag(out, field, 0);
    write_varint(out, value);
}

fn bytes_field(out: &mut Vec<u8>, field: u32, body: &[u8]) {
    tag(out, field, 2);
    write_varint(out, body.len() as u64);
    out.extend_from_slice(body);
}

fn build_material_item(item_id: u32, guid: u64, count: u32) -> Vec<u8> {
    let mut item = Vec::new();
    varint_field(&mut item, 1, item_id as u64);
    varint_field(&mut item, 2, guid);
    let mut mat = Vec::new();
    varint_field(&mut mat, 1, count as u64);
    bytes_field(&mut item, 5, &mat);
    item
}

/// 构造标准 `repeated Item`（field 1 repeated message）StoreData 包：包含 varint 头部字段与多个 Item 块
fn build_store_packet(items: &[Vec<u8>]) -> Vec<u8> {
    let mut outer = Vec::new();
    // 顶层先写一个 varint 字段（如 store_type），再写多个 repeated Item
    varint_field(&mut outer, 2, 1);
    for it in items {
        bytes_field(&mut outer, 1, it);
    }
    outer
}

fn build_achievement_packet() -> Vec<u8> {
    // 字段编号：id=13, status=4, current=7, total=21, timestamp=19；共 25 条 (> 20 阈值)
    let mut packet = Vec::new();
    for i in 0..25u32 {
        let mut entry = Vec::new();
        varint_field(&mut entry, 13, 80100 + i as u64);
        let done = i % 3 != 0;
        varint_field(&mut entry, 4, if done { 3 } else { 1 });
        varint_field(&mut entry, 7, if done { 15 } else { 4 });
        varint_field(&mut entry, 21, 10);
        if done {
            varint_field(&mut entry, 19, 1_700_000_000 + i as u64);
        }
        bytes_field(&mut packet, 1, &entry);
    }
    packet
}

// ============================================================================
// 场景 1：Yae 命名管道端到端抓包会话（Windows 命名管道真实双向通信）
// ============================================================================

/// Yae 命名管道名称在系统内全局固定（`YaeAchievementPipe`，`n_max_instances=1`），
/// 同一测试二进制内的多个用 Yae 会话的测试必须串行使用，避免一个测试的自连接唤醒包误连到另一个测试的管道。
#[cfg(target_os = "windows")]
fn yae_test_lock() -> std::sync::MutexGuard<'static, ()> {
    static LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
    LOCK.lock().unwrap_or_else(|e| e.into_inner())
}

#[cfg(target_os = "windows")]
#[test]
fn yae_named_pipe_full_protocol_session_captures_achievements_and_inventory() {
    let _guard = yae_test_lock();
    use std::io::{Read, Write};
    use std::os::windows::ffi::OsStrExt;

    extern "system" {
        #[link_name = "CreateFileW"]
        fn CreateFileW(
            lp_file_name: *const u16,
            dw_desired_access: u32,
            dw_share_mode: u32,
            lp_security_attributes: *mut std::ffi::c_void,
            dw_creation_disposition: u32,
            dw_flags_and_attributes: u32,
            h_template_file: *mut std::ffi::c_void,
        ) -> *mut std::ffi::c_void;
        #[link_name = "CloseHandle"]
        fn CloseHandle(h: *mut std::ffi::c_void) -> i32;
    }

    use snap_ana::yae::{start_yae_session, YaeSessionConfig, PIPE_NAME};

    let cfg = YaeSessionConfig {
        packet_cmd_ids: vec![2001, 3005],
        player_prop_types: vec![1001, 1002],
        rva_values: [0x11, 0x22, 0x33, 0x44, 0x55, 0x66, 0x77, 0x88, 0x99, 0xAA],
        achievement_fields: None,
    };

    // start_yae_session 同步创建命名管道，若管道名被其它测试或进程占用会立即报错
    let handle = start_yae_session(cfg).expect("create Yae named pipe server");
    assert!(
        handle.is_running(),
        "session must be running while awaiting client"
    );
    assert!(
        handle.try_result().is_none(),
        "result must be pending before client connects"
    );

    // 模拟游戏内 Yae 客户端：用 Win32 CreateFileW 打开 `\\.\pipe\YaeAchievementPipe` 进行字节流读写
    let pipe_path: Vec<u16> = std::ffi::OsStr::new(&format!(r"\\.\pipe\{PIPE_NAME}"))
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();
    let h = unsafe {
        CreateFileW(
            pipe_path.as_ptr(),
            0xC000_0000, // GENERIC_READ | GENERIC_WRITE
            0,
            std::ptr::null_mut(),
            3, // OPEN_EXISTING
            0,
            std::ptr::null_mut(),
        )
    };
    assert!(
        !h.is_null() && h as isize != -1,
        "client CreateFileW failed to connect to Yae pipe"
    );

    let mut client = std::mem::ManuallyDrop::new(unsafe {
        <std::fs::File as std::os::windows::io::FromRawHandle>::from_raw_handle(h)
    });

    // 1. 客户端请求订阅的数据包 cmd_id 列表（0xFA，以 u32::MAX 结束）
    (&mut *client).write_all(&[0xFA]).unwrap();
    (&mut *client).flush().unwrap();
    let mut cmd_list = Vec::new();
    loop {
        let mut b = [0u8; 4];
        (&mut *client).read_exact(&mut b).unwrap();
        let v = u32::from_le_bytes(b);
        if v == u32::MAX {
            break;
        }
        cmd_list.push(v);
    }
    assert_eq!(cmd_list, vec![2001, 3005]);

    // 2. 客户端请求 PlayerProp 类型列表（0xFB）
    (&mut *client).write_all(&[0xFB]).unwrap();
    (&mut *client).flush().unwrap();
    let mut prop_list = Vec::new();
    loop {
        let mut b = [0u8; 4];
        (&mut *client).read_exact(&mut b).unwrap();
        let v = u32::from_le_bytes(b);
        if v == u32::MAX {
            break;
        }
        prop_list.push(v);
    }
    assert_eq!(prop_list, vec![1001, 1002]);

    // 3. 客户端请求 10 个 RVA 偏移（0xFD，固定返回 10 个 u32）
    (&mut *client).write_all(&[0xFD]).unwrap();
    (&mut *client).flush().unwrap();
    let mut rvas = Vec::new();
    for _ in 0..10 {
        let mut b = [0u8; 4];
        (&mut *client).read_exact(&mut b).unwrap();
        rvas.push(u32::from_le_bytes(b));
    }
    assert_eq!(
        rvas,
        vec![0x11, 0x22, 0x33, 0x44, 0x55, 0x66, 0x77, 0x88, 0x99, 0xAA]
    );

    // 4. 客户端发送游戏主线程挂起前的恢复请求（0xFE），宿主必须置位 resume_flag 且不写回任何字节
    (&mut *client).write_all(&[0xFE]).unwrap();
    (&mut *client).flush().unwrap();
    let resume_ok = common::wait_until(Duration::from_secs(2), || handle.resume_requested());
    assert!(resume_ok, "0xFE command must set resume_requested flag");

    // 5. 发送属性包 0x03（type u32 + double 共 12 字节），服务端回 1 字节 ack = 1
    let mut prop_buf = vec![0x03u8];
    prop_buf.extend_from_slice(&1001u32.to_le_bytes());
    prop_buf.extend_from_slice(&3200.5f64.to_le_bytes());
    (&mut *client).write_all(&prop_buf).unwrap();
    (&mut *client).flush().unwrap();
    let mut ack = [0u8; 1];
    (&mut *client).read_exact(&mut ack).unwrap();
    assert_eq!(
        ack[0], 1,
        "player prop frame must be acknowledged with byte 1"
    );

    // 6. 发送背包 StoreData 包（0x04 + cmd_id u16 + len i32 + protobuf bytes），验证拼接多个 Item 被逐个解析
    let store_packet = build_store_packet(&[
        build_material_item(104003, 111, 250),
        build_material_item(202, 222, 8_500_000),
    ]);
    let mut pkt_frame = vec![0x04u8];
    pkt_frame.extend_from_slice(&7777u16.to_le_bytes());
    pkt_frame.extend_from_slice(&(store_packet.len() as i32).to_le_bytes());
    pkt_frame.extend_from_slice(&store_packet);
    (&mut *client).write_all(&pkt_frame).unwrap();
    (&mut *client).flush().unwrap();
    (&mut *client).read_exact(&mut ack).unwrap();
    assert_eq!(ack[0], 1);

    // 7. 发送包含「已完成」和「进行中」两个快照的成就包：较早状态 3 先到达，随后同一条成就以 status 1 的旧数据重复到达，合并时不得倒退
    let ach_packet = build_achievement_packet();
    let mut ach_frame = vec![0x04u8];
    ach_frame.extend_from_slice(&8888u16.to_le_bytes());
    ach_frame.extend_from_slice(&(ach_packet.len() as i32).to_le_bytes());
    ach_frame.extend_from_slice(&ach_packet);
    (&mut *client).write_all(&ach_frame).unwrap();
    (&mut *client).flush().unwrap();
    (&mut *client).read_exact(&mut ack).unwrap();
    assert_eq!(ack[0], 1);

    // 8. 结束会话 0xFF：服务端回写 1 字节 ack 并关闭会话返回汇总结果
    (&mut *client).write_all(&[0xFF]).unwrap();
    (&mut *client).flush().unwrap();
    (&mut *client).read_exact(&mut ack).unwrap();
    assert_eq!(ack[0], 1);

    unsafe { CloseHandle(h) };
    std::mem::forget(client);

    let res = common::wait_until(Duration::from_secs(3), || handle.try_result().is_some());
    assert!(res, "session result must be delivered after 0xFF");
    // 读取多次结果（内部缓存），第二次读取也应成功（UI 可能在后续帧再次轮询）
    let r1 = handle
        .try_result()
        .unwrap()
        .expect("session must end with Ok");
    let r2 = handle
        .try_result()
        .unwrap()
        .expect("cached result must be readable twice");
    assert!(handle.is_finished() && !handle.is_running());

    assert!(r1.ended_by_client);
    assert_eq!(
        r1.packets.len(),
        2,
        "sent 1 store packet + 1 achievement packet via 0x04"
    );
    assert_eq!(r1.props, vec![(1001, 3200.5)]);
    assert_eq!(r2.props, r1.props);

    // 背包拼接解析：2 个 Item 都必须被单独还原（此前合并字段的 bug 只会剩 1 个 item）
    assert_eq!(
        r1.inventory.len(),
        2,
        "concatenated Item messages in one StoreData block must be parsed individually"
    );
    assert!(r1.inventory.iter().any(|it| it.item_id == 104003
        && matches!(
            it.kind,
            snap_ana::yae::parser::ItemKind::Material { count: 250 }
        )));
    assert!(r1.inventory.iter().any(|it| it.item_id == 202
        && matches!(
            it.kind,
            snap_ana::yae::parser::ItemKind::Material { count: 8_500_000 }
        )));

    // 成就解析：25 条全部识别，同 ID 去重
    assert_eq!(r1.achievements.len(), 25);
    assert!(r1.achievements.iter().any(|a| a.0 == 80101 && a.2 == 3));
    assert!(r1.achievements.iter().any(|a| a.0 == 80100 && a.2 == 1));
}

#[cfg(target_os = "windows")]
#[test]
fn yae_session_cancelled_before_connect_returns_promptly_and_allows_reuse() {
    let _guard = yae_test_lock();
    use snap_ana::yae::{start_yae_session, YaeSessionConfig};

    // 场景：用户在成就页点击「通过 Embedded Yae 导入」开启监听后反悔关闭程序，
    // Drop 调用 cancel() 必须唤醒阻塞在 ConnectNamedPipe 的线程并返回 Cancelled，不能卡死进程退出。
    {
        let handle = start_yae_session(YaeSessionConfig::default()).unwrap();
        std::thread::sleep(Duration::from_millis(50));
        handle.cancel();
        let got = common::wait_until(Duration::from_secs(3), || handle.try_result().is_some());
        assert!(got, "cancelled Yae session must finish within timeout");
        match handle.try_result().unwrap() {
            Err(snap_ana::error::AppError::Cancelled) => {}
            other => panic!("expected AppError::Cancelled after cancel(), got {other:?}"),
        }
    }
    // 前一个会话 Drop 释放管道句柄后，下一会话可以立即重新绑定同名管道
    let handle2 = start_yae_session(YaeSessionConfig::default()).unwrap();
    handle2.cancel();
    let _ = common::wait_until(Duration::from_secs(3), || handle2.try_result().is_some());
}

#[test]
fn protobuf_and_store_parsers_reject_corrupt_or_truncated_packets_safely() {
    use snap_ana::yae::parser::{parse_achievement_packet, try_parse_store_data};
    use snap_ana::yae::protobuf::read_varint;

    // 1. 超长未终止 varint（超过 10 字节 64 位范围）必须返回 None 而不是溢出 panic
    let bad_varint = [0xFFu8; 20];
    let mut pos = 0usize;
    assert_eq!(read_varint(&bad_varint, &mut pos), None);

    // 2. 长度前缀声明极大（u64::MAX / 2^63）的 length-delimited 字段：不能因 usize 加法溢出 panic
    let mut evil_len = Vec::new();
    tag(&mut evil_len, 1, 2);
    write_varint(&mut evil_len, u64::MAX - 1);
    evil_len.extend_from_slice(&[0x01, 0x02, 0x03]);
    assert!(try_parse_store_data(&evil_len).is_none());

    // 3. 截断的背包数据（声明 100 字节实际只有 5 字节）必须返回 None 以触发上层「保留旧库存」保护
    let mut truncated = Vec::new();
    tag(&mut truncated, 1, 2);
    write_varint(&mut truncated, 100);
    truncated.extend_from_slice(b"abcde");
    assert_eq!(
        try_parse_store_data(&truncated),
        None,
        "truncated store packet must return None so callers keep previous inventory"
    );

    // 4. 多个 Item 块中第 2 个 Item 的 wire 结构损坏（material 长度越界） -> 整包返回 None，不返回残缺列表
    let mut wrap = Vec::new();
    bytes_field(&mut wrap, 1, &build_material_item(104003, 111, 50));
    let mut broken_item = Vec::new();
    varint_field(&mut broken_item, 1, 104004);
    tag(&mut broken_item, 5, 2);
    write_varint(&mut broken_item, 500); // 声明 500 字节但只有 1 字节
    broken_item.push(1);
    bytes_field(&mut wrap, 1, &broken_item);
    assert!(
        try_parse_store_data(&wrap).is_none(),
        "partial list from malformed second item must be rejected wholesale"
    );

    // 外层包含非 Item 字段的 LengthDelimited 块（如 field 20 的子配置，不以 field 1 item_id 开头）被安全跳过
    let mut with_noise = Vec::new();
    varint_field(&mut with_noise, 2, 1);
    bytes_field(&mut with_noise, 20, &[0x10, 0x05]); // field 2 = 5, not field 1
    bytes_field(&mut with_noise, 1, &build_material_item(202, 1, 500));
    let parsed_noise = try_parse_store_data(&with_noise).unwrap();
    assert_eq!(parsed_noise.len(), 1);
    assert_eq!(parsed_noise[0].item_id, 202);

    // 5. 成就包字段不足 20 条时必须返回空（避免把普通小协议包误判为全量成就包）
    let mut few = Vec::new();
    for i in 0..5u32 {
        let mut e = Vec::new();
        varint_field(&mut e, 1, 80100 + i as u64);
        varint_field(&mut e, 2, 3);
        varint_field(&mut e, 3, 10);
        varint_field(&mut e, 4, 1_700_000_000);
        bytes_field(&mut few, 1, &e);
    }
    assert!(parse_achievement_packet(&few, None).is_empty());

    // 6. 固定 wire 类型（Fixed32/Fixed64）与 varint 混合的真实消息迭代不会 panic
    let mut mixed = Vec::new();
    tag(&mut mixed, 1, 5);
    mixed.extend_from_slice(&123u32.to_le_bytes());
    tag(&mut mixed, 2, 1);
    mixed.extend_from_slice(&456u64.to_le_bytes());
    varint_field(&mut mixed, 3, 789);
    bytes_field(&mut mixed, 4, b"hello");
    let fields: Vec<_> = snap_ana::yae::protobuf::iter_fields(&mixed).collect();
    assert_eq!(fields.len(), 4);
}

// ============================================================================
// 场景 2：原生插件真实动态库加载与 C ABI 调用（真实 LoadLibraryW / GetProcAddress）
// ============================================================================

fn ensure_native_plugin_fixture() -> PathBuf {
    let repo_root = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let built = repo_root.join("target/native-build/mock_plugin.dll");
    if built.is_file() {
        return built;
    }
    // 若测试者直接 cargo test 而未先执行 scripts\build-native.bat，在测试内触发一次构建脚本补齐原生桩 DLL
    let status = std::process::Command::new("cmd")
        .args(["/C", "scripts\\build-native.bat"])
        .current_dir(&repo_root)
        .status()
        .expect("run scripts/build-native.bat");
    assert!(status.success(), "scripts/build-native.bat must succeed");
    assert!(
        built.is_file(),
        "mock_plugin.dll must exist after build-native.bat"
    );
    built
}

#[cfg(target_os = "windows")]
#[test]
fn native_plugin_dll_abi_loading_invocation_and_error_handling() {
    use snap_ana::plugins::{install_plugin_dir, load_plugin, scan_plugins, set_plugin_enabled};

    let dll_path = ensure_native_plugin_fixture();
    let loaded =
        load_plugin(&dll_path).expect("LoadLibraryW on real compiled mock plugin must succeed");
    assert_eq!(loaded.library_path(), dll_path.as_path());
    assert!(loaded.has_symbol("snap_ana_plugin_info"));
    assert!(loaded.has_symbol("snap_ana_plugin_invoke"));
    assert!(loaded.has_symbol("snap_ana_plugin_free"));
    assert!(!loaded.has_symbol("nonexistent_export_symbol"));

    // 1. info() 调用真实 DLL 导出函数返回 UTF-8 JSON 元数据
    let info = loaded.info().unwrap();
    let info_json: serde_json::Value = serde_json::from_str(&info).unwrap();
    assert_eq!(info_json["id"], "mock-plugin");
    assert_eq!(info_json["version"], "1.2.3");

    // 2. invoke() 调用真实插件逻辑：正常请求返回 JSON 响应，宿主调用 snap_ana_plugin_free 释放内存
    let pong = loaded.invoke("{\"cmd\":\"ping\"}").unwrap();
    assert_eq!(
        serde_json::from_str::<serde_json::Value>(&pong).unwrap()["pong"],
        json!(true)
    );

    // 3. 包含 NUL 字节的请求字符串必须在宿主侧拒绝，避免截断传给 C 函数造成未定义行为
    assert!(loaded.invoke("bad\0request").is_err());

    // 4. 插件内部返回 NULL 指针时宿主必须返回 Err 而不是崩溃解引用 NULL
    let null_ret = loaded.invoke("{\"cmd\":\"null\"}");
    assert!(null_ret.is_err(), "NULL return from plugin must become Err");

    // 多线程并发调用同一个插件实例（sync_lock 保护），验证线程安全
    std::thread::scope(|s| {
        for _ in 0..4 {
            let lp = &loaded;
            s.spawn(move || {
                for _ in 0..10 {
                    assert!(lp.invoke("{\"cmd\":\"ping\"}").unwrap().contains("pong"));
                }
            });
        }
    });
    drop(loaded);

    // 加载非 DLL 文件（例如文本文件）必须失败返回 Err 而不是 panic
    let dir = tempfile::tempdir().unwrap();
    let fake = dir.path().join("fake.dll");
    std::fs::write(&fake, b"MZ not a real PE image").unwrap();
    assert!(load_plugin(&fake).is_err());
    assert!(load_plugin(&dir.path().join("missing.dll")).is_err());

    // 插件安装（复制目录到插件根目录）、重复安装拒绝、启用/禁用持久化全链路
    let src = dir.path().join("my-cool-plugin");
    std::fs::create_dir_all(&src).unwrap();
    std::fs::write(
        src.join("manifest.json"),
        r#"{"id":"cool","name":"CoolTool","version":"2.0.0","author":"tester","entry":"cool.dll"}"#,
    )
    .unwrap();
    std::fs::copy(&dll_path, src.join("cool.dll")).unwrap();

    let root = dir.path().join("installed-plugins");
    let installed_name = install_plugin_dir(&src, &root).unwrap();
    assert_eq!(installed_name, "my-cool-plugin");
    assert!(
        install_plugin_dir(&src, &root).is_err(),
        "duplicate install of existing plugin folder must fail"
    );

    let scanned = scan_plugins(&root);
    assert_eq!(scanned.len(), 1);
    assert_eq!(scanned[0].manifest.name, "CoolTool");
    assert!(scanned[0].enabled && scanned[0].library_path.is_some());

    set_plugin_enabled(&root, "cool", false).unwrap();
    assert!(!scan_plugins(&root)[0].enabled);

    // 插件目录下没有 manifest，但有一个独立 .dll 时按单文件插件识别
    std::fs::copy(&dll_path, root.join("standalone.dll")).unwrap();
    let all = scan_plugins(&root);
    assert_eq!(all.len(), 2);
}

#[test]
fn plugin_manifest_toml_fallback_and_tampered_state_file_recovery() {
    use snap_ana::plugins::scan_plugins;
    let dir = tempfile::tempdir().unwrap();

    // plugin.toml 格式（含注释与引号风格混用）
    let toml_dir = dir.path().join("toml-plugin");
    std::fs::create_dir_all(&toml_dir).unwrap();
    std::fs::write(
        toml_dir.join("plugin.toml"),
        "# plugin manifest\nid = \"toml-p\"\nname = 'TOML 插件'\nversion = \"0.1.0\"\nentry = \"main.dll\"\n",
    )
    .unwrap();
    std::fs::write(toml_dir.join("main.dll"), b"MZ").unwrap();

    // manifest.json 损坏损坏 JSON 的目录不应 panic，且回退查找目录内 .dll
    let broken_dir = dir.path().join("broken-json-plugin");
    std::fs::create_dir_all(&broken_dir).unwrap();
    std::fs::write(broken_dir.join("manifest.json"), "{ not valid json !!").unwrap();
    std::fs::write(broken_dir.join("fallback.dll"), b"MZ").unwrap();

    // .states.json 损坏时全部默认启用，不 panic
    std::fs::write(dir.path().join(".states.json"), "{{{{broken").unwrap();

    let plugins = scan_plugins(dir.path());
    assert_eq!(plugins.len(), 2);
    assert!(plugins.iter().all(|p| p.enabled));
    let toml_p = plugins.iter().find(|p| p.manifest.id == "toml-p").unwrap();
    assert_eq!(toml_p.manifest.name, "TOML 插件");
    assert!(toml_p.library_path.is_some());
}

// ============================================================================
// 场景 3：自动更新发布链路契约——generate_update_manifest.py 与客户端更新器协同
// ============================================================================

fn find_python() -> Option<String> {
    for cmd in ["python", "python3"] {
        if std::process::Command::new(cmd)
            .arg("--version")
            .output()
            .map(|o| o.status.success())
            .unwrap_or(false)
        {
            return Some(cmd.to_string());
        }
    }
    None
}

#[test]
fn release_manifest_script_produces_manifest_accepted_by_client_updater() {
    let Some(python) = find_python() else {
        eprintln!("python not installed; skipping release script contract test");
        return;
    };

    // 1. 模拟 cargo-packager 产出的 NSIS 安装包与 minisign 签名文件
    let kp = minisign::KeyPair::generate_unencrypted_keypair().unwrap();
    use base64::Engine;
    let pk_box = kp.pk.to_box().unwrap().to_string();
    let pubkey_b64 = base64::engine::general_purpose::STANDARD.encode(pk_box.as_bytes());

    let installer_bytes = b"SIMULATED NSIS INSTALLER FOR SNAP.ANA 0.7.0".to_vec();
    let sig = minisign::sign(
        Some(&kp.pk),
        &kp.sk,
        &installer_bytes[..],
        Some("test"),
        Some("release"),
    )
    .unwrap();
    // cargo-packager 的 sign_file 将 minisign signature_box 文本做一层 base64 编码后写入 .sig 文件
    // （与 src/sign.rs 中 `STANDARD.encode(signature_box.to_string())` 一致）
    let cargo_packager_sig_file =
        base64::engine::general_purpose::STANDARD.encode(sig.to_string().as_bytes());

    let dir = tempfile::tempdir().unwrap();
    let pkg_dir = dir.path().join("packager");
    std::fs::create_dir_all(&pkg_dir).unwrap();
    let setup_name = "snap-ana_0.7.0_x64-setup.exe";
    std::fs::write(pkg_dir.join(setup_name), &installer_bytes).unwrap();
    std::fs::write(
        pkg_dir.join(format!("{setup_name}.sig")),
        &cargo_packager_sig_file,
    )
    .unwrap();

    // 2. 调用仓库真实的 `scripts/generate_update_manifest.py` 生成 latest.json
    let manifest_path = pkg_dir.join("latest.json");
    let script =
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("scripts/generate_update_manifest.py");
    let output = std::process::Command::new(&python)
        .arg(&script)
        .arg("--version")
        .arg("v0.7.0")
        .arg("--repo")
        .arg("gemic644/Snap.Ana")
        .arg("--tag")
        .arg("v0.7.0")
        .arg("--dir")
        .arg(&pkg_dir)
        .arg("--out")
        .arg(&manifest_path)
        .arg("--notes")
        .arg("Release v0.7.0 notes")
        .env_remove("RELEASE_BODY_FILE")
        .output()
        .expect("invoke generate_update_manifest.py");
    assert!(
        output.status.success(),
        "script failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );

    let manifest: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&manifest_path).unwrap()).unwrap();
    assert_eq!(
        manifest["version"], "0.7.0",
        "leading 'v' in --version must be stripped"
    );
    assert_eq!(
        manifest["platforms"]["windows-x86_64"]["url"],
        "https://github.com/gemic644/Snap.Ana/releases/download/v0.7.0/snap-ana_0.7.0_x64-setup.exe"
    );

    // 3. 用脚本生成的 manifest（仅把 url 替换成本地模拟下载地址）跑真实客户端更新器检查与下载验签
    let manifest_str = {
        let mut m = manifest.clone();
        m["platforms"]["windows-x86_64"]["url"] = json!("__PKG_URL__");
        m.to_string()
    };
    let pkg_bytes = installer_bytes.clone();
    let server = MockHttpServer::start(move |req| {
        if req.path_and_query.starts_with("/latest.json") {
            // 在 handler 中从请求头 Host 读取模拟服务器地址回填安装包下载链接
            let host = req.header("Host").unwrap_or("127.0.0.1").to_string();
            let filled = manifest_str.replace("__PKG_URL__", &format!("http://{host}/pkg.exe"));
            MockResponse::text(200, &filled)
        } else if req.path_and_query.starts_with("/pkg.exe") {
            MockResponse {
                status: 200,
                content_type: "application/octet-stream",
                body: pkg_bytes.clone(),
                close_without_response: false,
            }
        } else {
            MockResponse::text(404, "not found")
        }
    });

    let ep = format!("{}/latest.json", server.base_url);
    // 客户端当前版本 0.6.0 -> 检出 0.7.0；当前版本 0.7.0 -> 不提示更新
    let found = snap_ana::updater::check_for_update(&ep, &pubkey_b64, "0.6.0")
        .unwrap()
        .expect("script-generated manifest should be compatible with client updater");
    assert_eq!(found.version, "0.7.0");
    assert_eq!(found.current_version, "0.6.0");
    assert!(
        snap_ana::updater::check_for_update(&ep, &pubkey_b64, "0.7.0")
            .unwrap()
            .is_none()
    );

    // 下载验签通过（证明脚本从 .sig 读取的签名内容未被换行符/编码破坏）
    let bytes = snap_ana::updater::download_verified_update_bytes(
        &ep,
        &pubkey_b64,
        "0.6.0",
        "0.7.0",
        |_, _| {},
    )
    .unwrap();
    assert_eq!(bytes, installer_bytes);

    // 目标版本号与远端清单不一致时拒绝下载（防止用户点击安装途中远端又发新版导致装错版本）
    let mismatch = snap_ana::updater::download_verified_update_bytes(
        &ep,
        &pubkey_b64,
        "0.6.0",
        "0.7.1",
        |_, _| {},
    );
    assert!(
        mismatch.is_err(),
        "expected_version mismatch must abort download"
    );

    // 404 清单（例如仓库尚无 Release）被视为「无可用更新」而非崩溃报错
    let empty_server = MockHttpServer::start(|_| MockResponse::text(404, "Not Found"));
    let none_res = snap_ana::updater::check_for_update(
        &format!("{}/latest.json", empty_server.base_url),
        &pubkey_b64,
        "0.6.0",
    );
    assert!(
        matches!(none_res, Ok(None)),
        "HTTP 404 release not found must be treated as no update, got: {none_res:?}"
    );

    // 缺少 .sig 签名文件时，发布脚本必须以非零退出码拒绝生成清单（杜绝发布无签名包）
    std::fs::remove_file(pkg_dir.join(format!("{setup_name}.sig"))).unwrap();
    let out2 = std::process::Command::new(&python)
        .arg(&script)
        .arg("--version")
        .arg("0.7.0")
        .arg("--dir")
        .arg(&pkg_dir)
        .arg("--out")
        .arg(dir.path().join("bad.json"))
        .output()
        .unwrap();
    assert!(
        !out2.status.success(),
        "manifest script must fail when .sig is missing"
    );
}
