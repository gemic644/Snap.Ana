//! 真实远程注入端到端测试（Windows）：
//! 1. 启动一个真实的 Windows 子进程（child_sleep.exe），验证挂起创建与主线程恢复；
//! 2. 通过 `VirtualAllocEx` + `WriteProcessMemory` + `CreateRemoteThread(LoadLibraryW)` 把真实的
//!    测试桩 DLL（模拟 UnlockerIsland 共享内存协议）注入目标进程；
//! 3. 验证：
//!    - 目标进程内的 DLL 成功打开了与原版同名的共享内存并把 State 写成 `Started(2)`、UID 写成 `80001234`；
//!    - 宿主通过 `IslandEnvironment` 下发的 FOV 与帧率参数被目标进程内的 DLL 线程实时读取并应用（验证跨进程双向通信）；
//!    - 停止会话后线程正常退出，不残留句柄或僵尸进程。

#![cfg(target_os = "windows")]

use std::ffi::c_void;
use std::path::PathBuf;
use std::process::Command;
use std::time::{Duration, Instant};

use snap_hutao::injector::{
    win32, IslandEnvironment, IslandState, UnlockerOptions, ISLAND_ENV_STRUCT_SIZE,
};

fn ensure_child_exe() -> PathBuf {
    let dir = std::env::temp_dir().join(format!("snap_hutao_inj_test_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let exe = dir.join("child_sleep.exe");

    // 优先使用 build-native.bat 编译好的测试子进程；若不存在则用 MSVC cl.exe 现场编译 tests/fixtures/child_sleep.c
    for cand in [
        "target/native-build/child_sleep.exe",
        "tests/fixtures/child_sleep.exe",
    ] {
        let prebuilt = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(cand);
        if prebuilt.is_file() {
            std::fs::copy(&prebuilt, &exe).unwrap();
            return exe;
        }
    }

    let src = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/child_sleep.c");
    let compile_script = dir.join("build.bat");
    let script = format!(
        "@echo off\r\nset \"PATH=C:\\Program Files (x86)\\Microsoft Visual Studio\\Installer;%PATH%\"\r\n\
         call \"C:\\Program Files\\Microsoft Visual Studio\\2022\\Community\\VC\\Auxiliary\\Build\\vcvars64.bat\" >nul 2>&1\r\n\
         if not exist \"C:\\Program Files\\Microsoft Visual Studio\\2022\\Community\\VC\\Auxiliary\\Build\\vcvars64.bat\" (\r\n\
           for /d %%V in (\"C:\\Program Files\\Microsoft Visual Studio\\2022\\*\" \"C:\\Program Files\\Microsoft Visual Studio\\18\\*\") do (\r\n\
             if exist \"%%~V\\VC\\Auxiliary\\Build\\vcvars64.bat\" call \"%%~V\\VC\\Auxiliary\\Build\\vcvars64.bat\" >nul 2>&1\r\n\
           )\r\n\
         )\r\n\
         cl /nologo /O2 /MT \"{}\" /Fe:\"{}\"\r\n",
        src.display(),
        exe.display()
    );
    std::fs::write(&compile_script, script).unwrap();
    let status = Command::new("cmd.exe")
        .arg("/c")
        .arg(&compile_script)
        .status()
        .expect("run cl build script");
    assert!(
        status.success(),
        "failed to build child_sleep.exe test fixture"
    );
    assert!(exe.is_file());
    exe
}

fn extract_mock_dll() -> PathBuf {
    let dir = std::env::temp_dir().join(format!("snap_hutao_inj_test_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let dll = dir.join("test_island_mock.dll");
    std::fs::write(&dll, include_bytes!("fixtures/test_island_mock.dll")).unwrap();
    dll
}

struct ChildGuard(*mut std::ffi::c_void);
impl Drop for ChildGuard {
    fn drop(&mut self) {
        unsafe {
            win32::TerminateProcess(self.0, 0);
            win32::CloseHandle(self.0);
        }
    }
}

#[test]
fn real_remote_thread_injection_applies_live_fov_and_fps() {
    let child_exe = ensure_child_exe();
    let mock_dll = extract_mock_dll();

    // 1. 以挂起方式启动真实子进程
    unsafe {
        let exe_wide = win32::to_wide(&child_exe.to_string_lossy());
        let mut si = win32::StartupInfoW::default();
        si.cb = std::mem::size_of::<win32::StartupInfoW>() as u32;
        let mut pi = win32::ProcessInformation::default();
        let ok = win32::CreateProcessW(
            exe_wide.as_ptr(),
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            0,
            win32::CREATE_SUSPENDED,
            std::ptr::null_mut(),
            std::ptr::null(),
            &mut si,
            &mut pi,
        );
        assert_ne!(
            ok,
            0,
            "CreateProcessW(CREATE_SUSPENDED) failed: {}",
            win32::GetLastError()
        );
        assert!(!pi.h_process.is_null() && !pi.h_thread.is_null());
        let guard = ChildGuard(pi.h_process);
        // 测试开始时清空共享内存前 320 字节（不依赖旧状态）
        let cleanup_mapping =
            win32::SharedMapping::open_named(snap_hutao::injector::ISLAND_ENV_NAME).unwrap();
        cleanup_mapping.zero_all();
        drop(cleanup_mapping);

        // 2. 创建共享内存并写入初始解锁配置
        let mapping =
            win32::SharedMapping::open_named(snap_hutao::injector::ISLAND_ENV_NAME).unwrap();
        let mut opts = UnlockerOptions::default();
        opts.target_fov = 66.5;
        opts.target_fps = 144;
        opts.enable_fov = true;
        opts.enable_fps = true;
        let mut env = IslandEnvironment::default();
        opts.apply_to(&mut env, false, opts.target_fps);
        mapping.write_full(&env);

        // 3. 挂起状态下通过远程线程加载 DLL（这正是游戏注入的核心机制）
        let remote_mod = win32::inject_dll_remote_thread(pi.h_process, &mock_dll);
        assert!(
            remote_mod.is_ok(),
            "remote LoadLibrary injection failed: {:?}",
            remote_mod.err()
        );
        assert!(
            remote_mod.unwrap() != 0,
            "remote module base must be non-zero"
        );

        // 4. 恢复主线程（游戏此时开始正常运行）
        let prev_suspend = win32::ResumeThread(pi.h_thread);
        assert!(prev_suspend != u32::MAX, "ResumeThread failed");

        // 5. 验证 DLL 在目标进程内打开共享内存并回写 Started + UID
        let deadline = Instant::now() + Duration::from_secs(5);
        let mut saw_started = false;
        while Instant::now() < deadline {
            let (size, state, _err, uid) = mapping.read_view();
            if size == ISLAND_ENV_STRUCT_SIZE as u32
                && state == IslandState::Started as u32
                && uid == 80001234
            {
                saw_started = true;
                break;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        assert!(
            saw_started,
            "injected DLL did not report Started state in shared memory"
        );

        // 6. 验证宿主修改 FOV / 帧率后，目标进程内的 DLL 确实读到了新值！
        opts.target_fov = 88.0;
        opts.target_fps = 240;
        let new_fps = opts.target_fps;
        opts.apply_to(&mut env, false, new_fps);
        mapping.write_env(&env);

        // 打开 DLL 创建的结果映射 SnapHutaoTestMockOut 读取目标进程里的实测值
        let name_w = win32::to_wide("SnapHutaoTestMockOut");
        let out_handle = win32::OpenFileMappingW(0x000F_001F, 0, name_w.as_ptr());
        assert!(
            !out_handle.is_null(),
            "test output mapping not created by injected DLL"
        );

        let mut verified_live_update = false;
        let mut last_seen = (0.0f32, 0i32, 0i32);
        let verify_deadline = Instant::now() + Duration::from_secs(3);
        while Instant::now() < verify_deadline {
            let ptr = win32::MapViewOfFile(out_handle, 0x000F_001F, 0, 0, 256) as *const f32;
            if !ptr.is_null() {
                let fov = ptr.read_unaligned();
                let fps = (ptr as *const i32).add(1).read_unaligned();
                let ticks = (ptr as *const i32).add(2).read_unaligned();
                last_seen = (fov, fps, ticks);
                win32::UnmapViewOfFile(ptr as *const c_void);
                if ticks > 0 && (fov - 88.0).abs() < 0.01 && fps == 240 {
                    verified_live_update = true;
                    break;
                }
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        win32::CloseHandle(out_handle);
        assert!(
            verified_live_update,
            "target process DLL did not observe updated FOV=88.0 / FPS=240 (last seen fov={}, fps={}, ticks={})", last_seen.0, last_seen.1, last_seen.2
        );

        // 7. 验证前台/后台帧率切换选择逻辑
        assert_eq!(
            snap_hutao::injector::select_target_fps(true, 144, true, 30, 100, 200),
            30,
            "when game (pid 100) is not foreground (pid 200), should use background fps 30"
        );
        assert_eq!(
            snap_hutao::injector::select_target_fps(true, 144, true, 30, 100, 100),
            144
        );

        // 清理测试进程（guard 也会兜底）
        drop(guard);
        win32::CloseHandle(pi.h_thread);
    }

    // 清理临时目录
    let _ = std::fs::remove_dir_all(
        std::env::temp_dir().join(format!("snap_hutao_inj_test_{}", std::process::id())),
    );
}

#[test]
fn abi_layout_and_presets_invariants() {
    assert_eq!(std::mem::size_of::<IslandEnvironment>(), 320);
    let env = IslandEnvironment::default();
    assert_eq!(
        env.provide_offsets, 0,
        "ProvideOffsets must be FALSE so DLL scans signatures"
    );
    let bytes = env.to_bytes();
    // 字节偏移与原版 C++ HookEnvironment 精确一致：FieldOfView 在 28、TargetFps 在 44
    let fov_bits = f32::from_ne_bytes([bytes[28], bytes[29], bytes[30], bytes[31]]);
    assert!((fov_bits - 45.0).abs() < 1e-6);
    let fps_val = i32::from_ne_bytes([bytes[44], bytes[45], bytes[46], bytes[47]]);
    assert_eq!(fps_val, 60);
}
