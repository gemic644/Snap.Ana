//! 「自动化任务」联动（对齐原版 `LaunchExecutionBetterGenshinImpactAutomationHandler`）：
//! 游戏启动成功后等待游戏主窗口出现，再拉起 BetterGI —— 优先使用手动指定的 exe 路径，
//! 留空则通过 `bettergi://start` 协议启动；路径无效或协议未注册时不等待游戏窗口，直接提示。

use std::path::Path;
use std::time::Duration;

use serde::{Deserialize, Serialize};

/// BetterGI 启动协议（原版 `bettergi://start`）。
const BETTERGI_URI: &str = "bettergi://start";
/// 协议在注册表中的键名（`HKCR\bettergi`）。
const BETTERGI_SCHEME: &str = "bettergi";

/// 「自动化任务」联动配置（对应原版 `UsingBetterGenshinImpactAutomation` 与 `BetterGenshinImpactPath`）。
/// 属于全局联动开关，不随启动预设切换。
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct AutomationConfig {
    #[serde(default)]
    pub enabled: bool,
    /// 手动指定的 BetterGI 可执行文件路径，留空则使用默认 URI 协议启动。
    #[serde(default)]
    pub bettergi_path: String,
}

/// 一次联动结果，UI 按原版 InfoBar 级别提示。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AutomationOutcome {
    /// BetterGI 已启动（原版 Information）。
    Started,
    /// 指定的路径无效或协议未注册（原版 Warning）。
    ProtocolNotRegistered,
    /// 游戏主窗口出现前游戏进程已退出（原版 Error）。
    NoMainWindow,
    /// BetterGI 启动失败，附带系统错误。
    LaunchFailed(String),
}

/// 对游戏进程 `pid` 执行联动：先校验路径 / 协议，再等游戏主窗口出现，最后启动 BetterGI。
/// 会阻塞到游戏主窗口出现或游戏进程退出，请在后台线程调用。
pub fn run(pid: u32, cfg: &AutomationConfig) -> AutomationOutcome {
    let custom = cfg.bettergi_path.trim();
    if !custom.is_empty() {
        if !Path::new(custom).is_file() {
            return AutomationOutcome::ProtocolNotRegistered;
        }
    } else if !is_uri_scheme_registered(BETTERGI_SCHEME) {
        return AutomationOutcome::ProtocolNotRegistered;
    }

    if !wait_for_main_window(pid) {
        return AutomationOutcome::NoMainWindow;
    }

    let launched = if custom.is_empty() {
        super::open_url(BETTERGI_URI)
    } else {
        super::launch_executable(Path::new(custom), &[]).map(|_| ())
    };
    match launched {
        Ok(()) => AutomationOutcome::Started,
        Err(e) => AutomationOutcome::LaunchFailed(e.to_string()),
    }
}

/// 轮询直到 `pid` 出现主窗口；游戏进程在出现主窗口前退出则返回 `false`。
fn wait_for_main_window(pid: u32) -> bool {
    while !has_main_window(pid) {
        if !is_process_running(pid) {
            return false;
        }
        std::thread::sleep(Duration::from_millis(500));
    }
    true
}

/// 枚举 `pid` 的顶层窗口，命中第一个可见且无属主的窗口。
#[cfg(windows)]
fn has_main_window(pid: u32) -> bool {
    use windows_sys::Win32::Foundation::{BOOL, HWND, LPARAM};
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        EnumWindows, GetWindow, GetWindowThreadProcessId, IsWindowVisible, GW_OWNER,
    };

    struct Search {
        pid: u32,
        found: bool,
    }

    extern "system" fn visit(hwnd: HWND, lparam: LPARAM) -> BOOL {
        let search = unsafe { &mut *(lparam as *mut Search) };
        let mut owner_pid = 0u32;
        unsafe { GetWindowThreadProcessId(hwnd, &mut owner_pid) };
        if owner_pid == search.pid
            && unsafe { IsWindowVisible(hwnd) } != 0
            && unsafe { GetWindow(hwnd, GW_OWNER) }.is_null()
        {
            search.found = true;
            return 0;
        }
        1
    }

    let mut search = Search { pid, found: false };
    unsafe { EnumWindows(Some(visit), &mut search as *mut Search as LPARAM) };
    search.found
}

#[cfg(not(windows))]
fn has_main_window(_pid: u32) -> bool {
    false
}

#[cfg(windows)]
fn is_process_running(pid: u32) -> bool {
    use windows_sys::Win32::Foundation::{CloseHandle, STILL_ACTIVE};
    use windows_sys::Win32::System::Threading::{
        GetExitCodeProcess, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION,
    };
    unsafe {
        let handle = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if handle.is_null() {
            return false;
        }
        let mut code = 0u32;
        let ok = GetExitCodeProcess(handle, &mut code);
        CloseHandle(handle);
        ok != 0 && code == STILL_ACTIVE as u32
    }
}

#[cfg(not(windows))]
fn is_process_running(_pid: u32) -> bool {
    false
}

/// URI 协议是否已在系统注册：`HKCR\<scheme>` 存在且带 `URL Protocol` 值
/// （HKCR 是 HKCU / HKLM `Software\Classes` 的合并视图）。
#[cfg(windows)]
fn is_uri_scheme_registered(scheme: &str) -> bool {
    use windows_sys::Win32::Foundation::{ERROR_MORE_DATA, ERROR_SUCCESS};
    use windows_sys::Win32::System::Registry::{
        RegCloseKey, RegOpenKeyExW, RegQueryValueExW, HKEY_CLASSES_ROOT, KEY_READ,
    };
    let wide = |s: &str| -> Vec<u16> { s.encode_utf16().chain(Some(0)).collect() };
    let (subkey, url_protocol) = (wide(scheme), wide("URL Protocol"));
    unsafe {
        let mut key = std::ptr::null_mut();
        if RegOpenKeyExW(HKEY_CLASSES_ROOT, subkey.as_ptr(), 0, KEY_READ, &mut key) != ERROR_SUCCESS
        {
            return false;
        }
        // 缓冲区给足：值为空串或短串时返回 ERROR_SUCCESS，超长时返回 ERROR_MORE_DATA，两者都表示值存在
        let mut data = [0u8; 64];
        let mut len = data.len() as u32;
        let mut value_type = 0u32;
        let rc = RegQueryValueExW(
            key,
            url_protocol.as_ptr(),
            std::ptr::null(),
            &mut value_type,
            data.as_mut_ptr(),
            &mut len,
        );
        RegCloseKey(key);
        rc == ERROR_SUCCESS || rc == ERROR_MORE_DATA
    }
}

#[cfg(not(windows))]
fn is_uri_scheme_registered(_scheme: &str) -> bool {
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    fn with_path(path: &str) -> AutomationConfig {
        AutomationConfig {
            enabled: true,
            bettergi_path: path.into(),
        }
    }

    #[test]
    fn missing_custom_path_warns_without_waiting_for_game_window() {
        let started = std::time::Instant::now();
        let outcome = run(u32::MAX, &with_path(r"Z:\definitely-missing\BetterGI.exe"));
        assert_eq!(outcome, AutomationOutcome::ProtocolNotRegistered);
        assert!(started.elapsed() < Duration::from_secs(1));
    }

    #[test]
    fn game_process_gone_before_window_reports_error_instead_of_waiting_forever() {
        let cfg = with_path(&std::env::current_exe().unwrap().display().to_string());
        assert_eq!(run(u32::MAX, &cfg), AutomationOutcome::NoMainWindow);
    }

    #[cfg(windows)]
    #[test]
    fn uri_scheme_registration_distinguishes_known_and_unknown_schemes() {
        assert!(is_uri_scheme_registered("http"));
        assert!(!is_uri_scheme_registered("snap-ana-no-such-scheme-7f3a"));
    }

    /// 游戏主窗口由辅助线程延迟创建，BetterGI 用 `child_sleep` 替身：
    /// 必须等到窗口出现才拉起替身（不等待的话首次轮询就会因没有窗口而失败）。
    #[cfg(windows)]
    #[test]
    fn waits_for_delayed_game_window_then_launches_custom_program() {
        use std::sync::mpsc;
        use windows_sys::Win32::UI::WindowsAndMessaging::{CreateWindowExW, WS_VISIBLE};

        let dir = tempfile::tempdir().unwrap();
        // 用唯一文件名，只回收本测试拉起的替身进程，不影响机器上其他同名测试夹具
        let stand_in_name = format!("snap-ana-automation-standin-{}.exe", std::process::id());
        let stand_in = dir.path().join(&stand_in_name);
        std::fs::write(
            &stand_in,
            include_bytes!("../../tests/fixtures/child_sleep_bin.bin"),
        )
        .unwrap();

        let (created_tx, created_rx) = mpsc::channel::<isize>();
        let (close_tx, close_rx) = mpsc::channel::<()>();
        let creator = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(1200));
            let wide = |s: &str| -> Vec<u16> { s.encode_utf16().chain(Some(0)).collect() };
            let (class, title) = (wide("STATIC"), wide("snap-ana-automation-test"));
            // 放到屏幕外，避免测试时在桌面上闪现
            let hwnd = unsafe {
                CreateWindowExW(
                    0,
                    class.as_ptr(),
                    title.as_ptr(),
                    WS_VISIBLE,
                    -32000,
                    -32000,
                    1,
                    1,
                    std::ptr::null_mut(),
                    std::ptr::null_mut(),
                    std::ptr::null_mut(),
                    std::ptr::null(),
                )
            };
            let _ = created_tx.send(hwnd as isize);
            // 窗口随创建线程存活，收到信号后再退出
            let _ = close_rx.recv();
        });

        let outcome = run(
            std::process::id(),
            &with_path(&stand_in.display().to_string()),
        );
        let _ = close_tx.send(());
        creator.join().unwrap();
        assert_ne!(created_rx.recv().unwrap(), 0, "test window must be created");
        assert_eq!(outcome, AutomationOutcome::Started);

        let pids = crate::injector::find_pids_by_names(&[stand_in_name.as_str()]);
        assert!(!pids.is_empty(), "stand-in program must be running");
        for pid in pids {
            unsafe {
                use crate::injector::win32;
                let handle = win32::OpenProcess(1 /* PROCESS_TERMINATE */, 0, pid);
                if !handle.is_null() {
                    win32::TerminateProcess(handle, 1);
                    win32::CloseHandle(handle);
                }
            }
        }
    }
}
