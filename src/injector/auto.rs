//! 游戏启动时自动注入监控。
//!
//! 为什么放在独立后台线程而不是 UI 的 `run_periodic`：
//! CPUI 在窗口最小化时跳过整帧渲染（`view.rs` 的 `if self.minimized { return None; }`），
//! 若监控挂在 UI 定时器上，用户最小化本工具、再从官方启动器或快捷方式启动游戏时不会触发。
//! 因此由独立线程按固定间隔轮询进程列表，直接复用 `TaskBridge` 的单注入会话槽位驱动注入
//! （UnlockerIsland 使用全局唯一命名共享内存，不能并行跑多个会话互相覆盖配置）。

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc, Mutex, Weak};
use std::thread;
use std::time::{Duration, Instant};

use crate::background::TaskEvent;
use crate::injector::{find_pids_by_names, InjectionSession, UnlockerOptions};
use crate::launcher::{resolve_game_executable, LaunchConfig};

/// 默认监控的原神可执行文件名（小写）。
pub const DEFAULT_GAME_PROCESS_NAMES: &[&str] = &["yuanshen.exe", "genshinimpact.exe"];

/// 新发现的游戏进程先等待的预热时间，避开启动器拉起与早期初始化阶段。
pub const DEFAULT_WARMUP_SECS: u64 = 2;

#[derive(Default)]
pub struct AutoInjectState {
    first_seen: HashMap<u32, Instant>,
    /// 本次进程存活期间已尝试过（或已被用户手动停止）的 PID，不再自动重试，避免失败弹窗轰炸
    handled_pids: HashSet<u32>,
}

/// 自动注入监控的共享配置与状态（挂在 `TaskBridge` 上，随 `TaskBridge` 销毁而释放）。
pub struct AutoInjectShared {
    pub launch_cfg: Mutex<LaunchConfig>,
    pub unlocker_cfg: Mutex<UnlockerOptions>,
    pub waker: Mutex<Option<cpui::Waker>>,
    /// 候选游戏 PID 来源（默认查真实进程快照，测试可替换以隔离真实环境）
    pub pid_provider: Mutex<Arc<dyn Fn() -> Vec<u32> + Send + Sync>>,
    /// 进程可执行文件路径查询（测试可替换）
    pub pid_exe_provider: Mutex<Arc<dyn Fn(u32) -> Option<PathBuf> + Send + Sync>>,
    /// 本工具主动发起的注入（挂起启动 / 手动附加）进行中时置 true，防止监控并发注入同一进程
    pub manual_inject_busy: AtomicBool,
    pub warmup: Mutex<Duration>,
    pub state: Mutex<AutoInjectState>,
}

impl AutoInjectShared {
    pub fn new(launch_cfg: LaunchConfig, unlocker_cfg: UnlockerOptions) -> Self {
        Self {
            launch_cfg: Mutex::new(launch_cfg),
            unlocker_cfg: Mutex::new(unlocker_cfg),
            waker: Mutex::new(None),
            pid_provider: Mutex::new(Arc::new(|| find_pids_by_names(DEFAULT_GAME_PROCESS_NAMES))),
            pid_exe_provider: Mutex::new(Arc::new(process_exe_path)),
            manual_inject_busy: AtomicBool::new(false),
            warmup: Mutex::new(Duration::from_secs(DEFAULT_WARMUP_SECS)),
            state: Mutex::new(AutoInjectState::default()),
        }
    }

    pub fn sync_from(&self, launch_cfg: &LaunchConfig, unlocker_cfg: &UnlockerOptions) {
        if let Ok(mut c) = self.launch_cfg.lock() {
            *c = launch_cfg.clone();
        }
        if let Ok(mut c) = self.unlocker_cfg.lock() {
            *c = unlocker_cfg.clone();
        }
    }

    pub fn wake(&self) {
        if let Some(w) = self.waker.lock().ok().and_then(|g| g.clone()) {
            w.wake();
        }
    }

    /// 标记某个 PID 不再自动注入（如用户手动点击了「停止配置同步」）。
    pub fn mark_handled(&self, pid: u32) {
        if pid != 0 {
            if let Ok(mut st) = self.state.lock() {
                st.handled_pids.insert(pid);
            }
        }
    }

    /// 清空已处理记录（如用户重新开启「游戏启动时自动注入」开关，立即作用于当前已运行的游戏）。
    pub fn clear_handled(&self) {
        if let Ok(mut st) = self.state.lock() {
            st.handled_pids.clear();
            st.first_seen.clear();
        }
    }
}

/// 从候选 PID 中筛出当前游戏配置对应的进程：
/// - 若配置了 `game_exe_path` 且能解析出真实文件路径，只匹配同一可执行文件（忽略大小写）；
/// - 若读不到目标进程路径（例如游戏以更高权限运行导致查询受限），保留候选以便注入阶段给出明确权限报错；
/// - 未配置有效路径时退回按进程名匹配全部候选。
pub fn filter_game_pids(
    game_exe_path: &str,
    scheme: crate::launcher::LaunchSchemeKind,
    candidate_pids: &[u32],
    pid_exe_path: impl Fn(u32) -> Option<PathBuf>,
) -> Vec<u32> {
    let expected = resolve_game_executable(game_exe_path, scheme)
        .ok()
        .and_then(|p| p.canonicalize().ok());
    candidate_pids
        .iter()
        .copied()
        .filter(|pid| {
            *pid != 0
                && match (&expected, pid_exe_path(*pid)) {
                    (Some(exp), Some(actual)) => actual
                        .canonicalize()
                        .map(|p| path_eq(&p, exp))
                        .unwrap_or_else(|_| path_eq(&actual, exp)),
                    _ => true,
                }
        })
        .collect()
}

fn path_eq(a: &Path, b: &Path) -> bool {
    a.to_string_lossy()
        .eq_ignore_ascii_case(&b.to_string_lossy())
}

/// 一次监控步进的纯决策：返回本次应当发起自动注入的 PID（最多一个）。
pub fn decide_auto_inject(
    master_enabled: bool,
    auto_inject_enabled: bool,
    manual_inject_busy: bool,
    active_session_pid: Option<u32>,
    candidate_pids: &[u32],
    state: &mut AutoInjectState,
    warmup: Duration,
    now: Instant,
) -> Option<u32> {
    if !master_enabled || !auto_inject_enabled || manual_inject_busy {
        return None;
    }
    // 当前已有正在运行的注入会话时不抢注，避免两个会话交替写同一块全局共享内存
    if active_session_pid.is_some() {
        return None;
    }

    // 清理已退出进程的跟踪记录（进程重启后或 PID 复用时按新进程对待）
    let alive: HashSet<u32> = candidate_pids.iter().copied().collect();
    state.first_seen.retain(|pid, _| alive.contains(pid));
    state.handled_pids.retain(|pid| alive.contains(pid));

    for &pid in candidate_pids {
        if pid == 0 || state.handled_pids.contains(&pid) {
            continue;
        }
        let first = *state.first_seen.entry(pid).or_insert(now);
        if now.duration_since(first) >= warmup {
            return Some(pid);
        }
    }
    None
}

/// 执行一轮监控决策（纯内存状态更新，不触碰进程或共享内存）：返回本次应当发起自动注入的 PID。
pub fn poll_once(
    shared: &AutoInjectShared,
    session_slot: &Mutex<Option<Arc<InjectionSession>>>,
    now: Instant,
) -> Option<u32> {
    let (enabled, auto_on) = shared
        .unlocker_cfg
        .lock()
        .map(|c| (c.enabled, c.auto_inject_on_game_start))
        .unwrap_or((false, false));
    if !enabled || !auto_on || shared.manual_inject_busy.load(Ordering::Acquire) {
        return None;
    }

    let active_pid = session_slot
        .lock()
        .ok()
        .and_then(|g| g.as_ref().map(|s| s.snapshot()))
        .and_then(|st| {
            if st.running {
                Some(st.process_id)
            } else {
                None
            }
        });
    if active_pid.is_some() {
        return None;
    }

    let (game_exe_path, scheme) = shared
        .launch_cfg
        .lock()
        .map(|c| (c.game_exe_path.clone(), c.scheme))
        .unwrap_or_else(|_| (String::new(), LaunchConfig::default().scheme));
    let candidates_raw = shared.pid_provider.lock().map(|p| p()).unwrap_or_default();
    let exe_provider = shared
        .pid_exe_provider
        .lock()
        .map(|p| p.clone())
        .unwrap_or_else(|_| Arc::new(process_exe_path));
    let candidates = filter_game_pids(&game_exe_path, scheme, &candidates_raw, |pid| {
        exe_provider(pid)
    });
    let warmup = shared
        .warmup
        .lock()
        .map(|w| *w)
        .unwrap_or(Duration::from_secs(DEFAULT_WARMUP_SECS));

    let Ok(mut st) = shared.state.lock() else {
        return None;
    };
    let target = decide_auto_inject(
        enabled,
        auto_on,
        shared.manual_inject_busy.load(Ordering::Acquire),
        active_pid,
        &candidates,
        &mut st,
        warmup,
        now,
    );
    if let Some(pid) = target {
        // 立即标记为已处理：成功则由活跃会话保护，失败也不会对每个 tick 反复重试轰炸
        st.handled_pids.insert(pid);
    }
    target
}

/// 执行一轮监控并异步发起附加注入（供后台线程调用）。
pub fn poll_and_spawn(
    shared: &Arc<AutoInjectShared>,
    session_slot: &Arc<Mutex<Option<Arc<InjectionSession>>>>,
    tx: &mpsc::Sender<TaskEvent>,
    now: Instant,
) -> Option<u32> {
    let pid = poll_once(shared, session_slot, now)?;
    let mut lc = shared
        .launch_cfg
        .lock()
        .map(|c| c.clone())
        .unwrap_or_default();
    let mut uc = shared
        .unlocker_cfg
        .lock()
        .map(|c| c.clone())
        .unwrap_or_default();
    // 外部进程注入只负责注入本体，不改写注册表或申请登录票（登录票由本工具启动流程负责）
    lc.windows_hdr_enabled = false;
    lc.hoyolab_login_enabled = false;
    uc.enabled = true;

    let weak_shared = Arc::downgrade(shared);
    let session_slot = Arc::clone(session_slot);
    let tx = tx.clone();
    thread::spawn(move || {
        let res = InjectionSession::start(lc, uc, true, Some(pid));
        match res {
            Ok(session) => {
                if let Ok(mut slot) = session_slot.lock() {
                    // 若手动注入恰好在此期间完成并占用了槽位，不覆盖它，直接停掉本次自动会话
                    let occupied = slot.as_ref().is_some_and(|cur| cur.snapshot().running);
                    if occupied {
                        session.stop();
                    } else {
                        if let Some(old) = slot.replace(session) {
                            old.stop();
                        }
                        let msg = format!("已自动注入游戏进程 PID {pid}");
                        let _ = tx.send(TaskEvent::InjectionStarted(Ok(msg)));
                    }
                }
            }
            Err(e) => {
                let _ = tx.send(TaskEvent::AutoInjectFailed(format!(
                    "游戏已启动（PID {pid}），但自动注入失败：{e}"
                )));
            }
        }
        if let Some(s) = weak_shared.upgrade() {
            s.wake();
        }
    });

    Some(pid)
}

/// 启动独立监控线程（非阻塞）。
pub fn monitor_loop_spawn(
    weak_shared: Weak<AutoInjectShared>,
    weak_slot: Weak<Mutex<Option<Arc<InjectionSession>>>>,
    tx: mpsc::Sender<TaskEvent>,
    interval: Duration,
) {
    thread::spawn(move || monitor_loop(weak_shared, weak_slot, tx, interval));
}

/// 后台监控循环：用 `Weak` 引用绑定 `TaskBridge` 生命周期，工具关闭或桥销毁后自动退出。
fn monitor_loop(
    weak_shared: Weak<AutoInjectShared>,
    weak_slot: Weak<Mutex<Option<Arc<InjectionSession>>>>,
    tx: mpsc::Sender<TaskEvent>,
    interval: Duration,
) {
    loop {
        thread::sleep(interval);
        let (Some(shared), Some(slot)) = (weak_shared.upgrade(), weak_slot.upgrade()) else {
            break;
        };
        let now = Instant::now();
        poll_and_spawn(&shared, &slot, &tx, now);
        drop((shared, slot));
    }
}

/// 获取进程的可执行文件完整路径（只读查询）。
pub fn process_exe_path(pid: u32) -> Option<PathBuf> {
    #[cfg(windows)]
    {
        unsafe {
            extern "system" {
                fn OpenProcess(access: u32, inherit: i32, pid: u32) -> *mut std::ffi::c_void;
                fn QueryFullProcessImageNameW(
                    h: *mut std::ffi::c_void,
                    flags: u32,
                    buf: *mut u16,
                    size: *mut u32,
                ) -> i32;
            }
            use crate::injector::win32::CloseHandle;
            // PROCESS_QUERY_LIMITED_INFORMATION = 0x1000
            let h = OpenProcess(0x1000, 0, pid);
            if h.is_null() {
                return None;
            }
            let mut buf = vec![0u16; 1024];
            let mut len = buf.len() as u32;
            let ok = QueryFullProcessImageNameW(h, 0, buf.as_mut_ptr(), &mut len);
            CloseHandle(h);
            if ok == 0 || len == 0 {
                return None;
            }
            buf.truncate(len as usize);
            Some(PathBuf::from(String::from_utf16_lossy(&buf)))
        }
    }
    #[cfg(not(windows))]
    {
        let _ = pid;
        None
    }
}
