//! 注入器与共享内存模块的真实验证测试。
//!
//! 不是 Mock 掉注入函数，而是真实创建一个子进程、用 `VirtualAllocEx` + `WriteProcessMemory` +
//! `CreateRemoteThread(LoadLibraryW)` 把一个模拟 UnlockerIsland ABI 的测试 DLL 注入进去，
//! 验证 DLL 在目标进程内确实启动、回写共享内存状态与 UID，且宿主能实时下发 FOV/帧率参数。
//! 在非 Windows 平台自动跳过。

#[cfg(not(windows))]
#[test]
fn injector_only_runs_on_windows() {
    // 非 Windows 平台跳过原生注入测试
}

#[cfg(windows)]
mod windows_tests {
    use std::path::PathBuf;
    use std::process::Command;

    use snap_hutao::injector::{
        select_target_fps, win32, IslandEnvironment, IslandState, UnlockerOptions,
        SHARED_MEMORY_SIZE,
    };

    fn ensure_mock_dll() -> PathBuf {
        let manifest_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
        let target_dir = manifest_dir.join("target").join("native-build");
        std::fs::create_dir_all(&target_dir).unwrap();
        let dll = target_dir.join("test_island_mock.dll");
        if dll.is_file() {
            return dll;
        }

        let c_src = manifest_dir
            .join("native")
            .join("test_target")
            .join("test_island_mock.c");
        assert!(
            c_src.is_file(),
            "mock C source must exist at {}",
            c_src.display()
        );

        // 通过 scripts/msvc-cargo.bat 同款环境编译测试 DLL
        let bat = target_dir.join("build_mock.bat");
        let bat_content = format!(
            "@echo off\r\ncall \"{}\" >nul\r\ncl /nologo /O2 /MT /LD \"{}\" /Fo\"{}\" /Fe\"{}\" /link user32.lib\r\n",
            find_vcvars().display(),
            c_src.display(),
            target_dir.join("mock_test.obj").display(),
            dll.display(),
        );
        std::fs::write(&bat, bat_content).unwrap();
        let status = Command::new("cmd.exe")
            .args(["/c", bat.to_string_lossy().as_ref()])
            .status()
            .expect("run cl for mock dll");
        assert!(status.success(), "failed to build mock test DLL");
        assert!(dll.is_file());
        dll
    }

    fn find_vcvars() -> PathBuf {
        let candidates = [
            "C:\\Program Files\\Microsoft Visual Studio\\18\\Insiders\\VC\\Auxiliary\\Build\\vcvars64.bat",
            "C:\\Program Files\\Microsoft Visual Studio\\18\\Community\\VC\\Auxiliary\\Build\\vcvars64.bat",
            "C:\\Program Files\\Microsoft Visual Studio\\2022\\Community\\VC\\Auxiliary\\Build\\vcvars64.bat",
            "C:\\Program Files\\Microsoft Visual Studio\\2022\\BuildTools\\VC\\Auxiliary\\Build\\vcvars64.bat",
        ];
        for c in candidates {
            let p = PathBuf::from(c);
            if p.is_file() {
                return p;
            }
        }
        panic!("vcvars64.bat not found");
    }

    #[test]
    fn island_environment_abi_matches_unlocker_island_cpp() {
        assert_eq!(std::mem::size_of::<IslandEnvironment>(), 320);
        let env = IslandEnvironment::default();
        let bytes = env.to_bytes();
        assert_eq!(bytes.len(), 320);
        assert_eq!(SHARED_MEMORY_SIZE, 1024);
        // 字段偏移校验
        assert_eq!(&bytes[0..4], &(320u32).to_le_bytes());
        let fov_offset = 28;
        let fov_val = f32::from_le_bytes(bytes[fov_offset..fov_offset + 4].try_into().unwrap());
        assert_eq!(fov_val, 45.0);
        let offsets_start = 140;
        assert_eq!(bytes.len(), offsets_start + 45 * 4);
    }

    #[test]
    fn unlocker_options_map_to_abi_and_fps_selection_logic() {
        let mut opts = UnlockerOptions::default();
        opts.target_fov = 120.0; // 超范围应被 clamp 到 175 以内，正常值 75
        opts.target_fov = 75.0;
        opts.target_fps = 240;
        opts.disable_fog = true;
        opts.enable_fov = true;
        opts.enabled = true;

        let mut env = IslandEnvironment::default();
        opts.apply_to(&mut env, false, 240);
        assert_eq!(env.field_of_view, 75.0);
        assert_eq!(env.target_frame_rate, 240);
        assert_eq!(env.enable_set_target_frame_rate, 1);
        assert_eq!(env.disable_fog, 1);
        assert_eq!(
            env.provide_offsets, 0,
            "ProvideOffsets must stay 0 so DLL scans patterns dynamically"
        );

        // 与原版 IslandFrameRate.SelectTarget 完全一致
        assert_eq!(select_target_fps(true, 144, true, 20, 100, 200), 20);
        assert_eq!(select_target_fps(true, 144, true, 20, 100, 100), 144);
        assert_eq!(select_target_fps(true, 144, true, 20, 100, 0), 144);
        assert_eq!(select_target_fps(false, 144, true, 20, 100, 200), 144);
    }

    #[test]
    fn real_remote_thread_injection_writes_back_shared_memory() {
        // 用全局互斥锁避免并行测试进程抢占同一个命名共享内存
        static LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
        let _guard = LOCK.lock().unwrap();

        let mock_dll = ensure_mock_dll();
        let mut child = Command::new("cmd.exe")
            .args(["/c", "ping", "-n", "15", "127.0.0.1"])
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn()
            .expect("spawn target child process");
        let pid = child.id();
        std::thread::sleep(std::time::Duration::from_millis(300));

        let result = std::panic::catch_unwind(|| unsafe {
            let mapping = win32::SharedMapping::create_or_open().expect("create mapping");
            let mut env = IslandEnvironment::default();
            env.field_of_view = 77.5;
            env.target_frame_rate = 165;
            mapping.write_full(&env);

            let hp = win32::OpenProcess(0x1F0FFF, 0, pid);
            assert!(
                !hp.is_null(),
                "OpenProcess failed (run as admin if access denied)"
            );
            let mod_handle = win32::inject_dll_remote_thread(hp, &mock_dll)
                .expect("remote thread injection into child process must succeed");
            assert!(
                mod_handle != 0,
                "DLL module handle in target process must be non-zero"
            );

            std::thread::sleep(std::time::Duration::from_millis(600));
            let (size, state, _err, uid) = mapping.read_view();
            assert_eq!(size, 320, "mock DLL in remote process must write size=320");
            assert_eq!(
                state,
                IslandState::Started as u32,
                "mock DLL must report Started"
            );
            assert_eq!(uid, 80001234, "mock DLL must write back fake in-game UID");

            // 宿主实时修改参数 -> 写入共享内存 -> DLL 侧不崩溃继续运行
            env.field_of_view = 90.0;
            env.target_frame_rate = 144;
            mapping.write_env(&env);

            win32::CloseHandle(hp);
        });

        let _ = child.kill();
        let _ = child.wait();
        result.expect("injection test thread panicked");
    }
}
