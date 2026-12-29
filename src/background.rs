//! 后台任务执行桥：把网络请求、游戏启动、DLL 注入、UIGF 读写与 Yae 抓包放到后台线程执行，
//! 通过 `mpsc` 投递结果并用 `cpui::Waker` 唤醒主线程重绘，确保界面永不卡死。

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{mpsc, Arc, Mutex};
use std::time::{Duration, Instant};

use cpui::Waker;

use crate::dailynote::DailyNote;
use crate::error::{AppError, AppResult};
use crate::gacha::{
    extract_url_from_webcache, resolve_gacha_query, FetchProgress, GachaLogClient, GachaQuery,
};
use crate::injector::{InjectionSession, InjectionStatus, UnlockerOptions};
use crate::launcher::automation::{AutomationConfig, AutomationOutcome};
use crate::launcher::LaunchConfig;
use crate::models::{GachaItem, QUERY_TYPES};
use crate::storage::Database;

#[derive(Debug)]
pub enum TaskEvent {
    FetchProgress(FetchProgress),
    FetchDone(AppResult<(usize, Vec<GachaItem>)>),
    UrlExtracted(AppResult<String>),
    /// `epoch` 是发起请求时的账号批次号：切换 / 移除 / 刷新账号后，早于那一刻发出的结果全部作废。
    NoteFetched {
        epoch: u64,
        res: AppResult<DailyNote>,
        quiet: bool,
    },
    GameLaunched(AppResult<u32>),
    /// 「自动化任务」联动执行完毕（游戏启动后拉起 BetterGI 的结果）
    AutomationDone(AutomationOutcome),
    /// 自动注入已找到新启动的游戏，但注入失败（与手动注入失败区分提示，不覆盖手动注入状态）
    AutoInjectFailed(String),
    UigfImported(AppResult<(usize, String, usize)>),
    UigfExported(AppResult<usize>),

    AbyssLoaded {
        epoch: u64,
        uid: String,
        res: AppResult<Vec<crate::game_record::SpiralAbyssReport>>,
    },
    RoleCombatLoaded(u64, AppResult<crate::game_record::RoleCombatReport>),
    HardChallengeLoaded(u64, AppResult<crate::game_record::HardChallengeReport>),
    LedgerLoaded {
        epoch: u64,
        res: AppResult<crate::game_record::LedgerReport>,
        quiet: bool,
    },
    CalendarLoaded {
        epoch: u64,
        res: AppResult<crate::game_record::ActCalendarData>,
        quiet: bool,
    },
    DemoEndgameLoaded {
        epoch: u64,
        abyss: Vec<crate::game_record::SpiralAbyssReport>,
        combat: crate::game_record::RoleCombatReport,
        hard: crate::game_record::HardChallengeReport,
        ledger: crate::game_record::LedgerReport,
        calendar: crate::game_record::ActCalendarData,
    },

    CharactersLoaded(
        u64,
        AppResult<(
            Vec<crate::account::CharacterSummary>,
            Vec<crate::account::CharacterDetail>,
        )>,
    ),
    PlayerProfileLoaded {
        epoch: u64,
        res: AppResult<crate::account::PlayerProfile>,
        quiet: bool,
    },

    QrCreated(u64, AppResult<crate::qrcode_login::QrSession>),
    QrPolled(u64, AppResult<crate::qrcode_login::QrPollResult>),
    /// 扫码确认后的后台收尾：拉取绑定角色、回填 UID 并查询玩家概览。
    QrFinalizeDone {
        generation: u64,
        uid: String,
        cookie: String,
        roles: Vec<crate::hoyolab::GameRole>,
        profile: AppResult<crate::account::PlayerProfile>,
    },
    /// 手动填入 Cookie 后「校验并登录」的后台结果。
    CookieLoginChecked {
        attempt: u64,
        cookie: String,
        uid: String,
        roles: Vec<crate::hoyolab::GameRole>,
        profile: AppResult<crate::account::PlayerProfile>,
        warning: Option<String>,
    },
    /// 「刷新 Cookie」的后台结果：`id` 是发起刷新的账号，`Ok` 为换出的新 Cookie。
    CookieRefreshed {
        id: String,
        result: Result<String, String>,
    },
    /// 账号绑定角色的补查结果（打开账号弹出层时角色列表为空则补查一次）。
    RolesFetched {
        id: String,
        roles: Vec<crate::hoyolab::GameRole>,
    },
    /// 账号米游社社区头像查询结果（与玩家概览解耦，登录/切号/刷新资料后独立补拉）。
    AccountAvatarLoaded {
        id: String,
        res: AppResult<String>,
    },
    /// 角色名片头像查询结果（`roleBasicInfo` 的 `AvatarUrl`）。
    RoleAvatarsLoaded {
        id: String,
        avatars: Vec<(String, String)>,
    },

    SignInQueried {
        epoch: u64,
        res: AppResult<crate::signin::SignInStatus>,
        quiet: bool,
    },
    SignInPerformed {
        epoch: u64,
        res: AppResult<(crate::signin::SignInStatus, String)>,
        auto: bool,
    },
    AnnouncementsLoaded(AppResult<Vec<crate::announcement::AnnouncementItem>>),
    AnnContentLoaded(AppResult<(i64, String)>),
    LivestreamCodesLoaded(AppResult<Vec<String>>),

    RatesLoaded(AppResult<Vec<crate::community::AvatarRateItem>>),
    OverviewLoaded(AppResult<crate::community::AbyssOverview>),

    InjectionStarted(AppResult<String>),
    YaeCaptureDone(AppResult<String>),

    UpdateCheckDone {
        manual: bool,
        result: AppResult<Option<crate::updater::AvailableUpdate>>,
    },
    UpdateDownloadProgress(u64, Option<u64>),
    UpdateInstallFailed(String),
    /// 游戏远程版本查询结果；`scheme` 为查询时的服务器，`manual` 表示由「刷新版本」触发。
    RemoteVersionsLoaded {
        scheme: crate::launcher::LaunchSchemeKind,
        manual: bool,
        res: AppResult<crate::launcher::version::RemoteGameVersions>,
    },
}

pub fn is_valid_game_uid(uid: &str) -> bool {
    let u = uid.trim();
    (8..=10).contains(&u.len()) && u.chars().all(|c| c.is_ascii_digit())
}

/// 登录成功判定与 `index` 战绩接口解耦：优先用概览接口结果（`fetch_player_index` 已附带社区头像）；
/// 若概览查询失败但已通过 stoken 获取到匹配 `uid` 的绑定角色，则用绑定角色昵称/等级兜底完成登录。
pub fn resolve_login_profile(
    queried: crate::error::AppResult<crate::account::PlayerProfile>,
    roles: &[crate::hoyolab::GameRole],
    uid: &str,
) -> crate::error::AppResult<crate::account::PlayerProfile> {
    resolve_login_profile_inner(queried, roles, uid, None)
}

fn resolve_login_profile_inner(
    queried: crate::error::AppResult<crate::account::PlayerProfile>,
    roles: &[crate::hoyolab::GameRole],
    uid: &str,
    acc: Option<&crate::hoyolab::HoyolabAccount>,
) -> crate::error::AppResult<crate::account::PlayerProfile> {
    match queried {
        Ok(p) => Ok(p),
        Err(e) => roles
            .iter()
            .find(|r| r.game_uid == uid)
            .map(crate::account::profile_from_game_role)
            .map(|mut p| {
                if let Some(avatar) = acc
                    .and_then(|a| crate::account::fetch_bbs_avatar_url(a).ok())
                    .filter(|u| !u.is_empty())
                {
                    p.avatar_url = avatar;
                }
                p
            })
            .map(Ok)
            .unwrap_or(Err(e)),
    }
}

#[derive(Clone, Default)]
pub struct CancelFlag(Arc<AtomicBool>);

impl CancelFlag {
    pub fn cancel(&self) {
        self.0.store(true, Ordering::Relaxed);
    }

    pub fn is_cancelled(&self) -> bool {
        self.0.load(Ordering::Relaxed)
    }

    pub fn inner(&self) -> Arc<AtomicBool> {
        self.0.clone()
    }
}

/// 后台任务类别：用于标题栏「后台任务」面板区分进度展示与可取消动作。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TaskKind {
    GachaFetch,
    Other,
}

/// 标题栏「后台任务」面板展示的当前运行任务快照。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ActiveTaskInfo {
    pub id: u64,
    pub kind: TaskKind,
    pub label: String,
    pub cancellable: bool,
    pub cancelling: bool,
}

struct TaskEntry {
    id: u64,
    kind: TaskKind,
    label: String,
    cancel: Option<CancelFlag>,
    cancelling: bool,
}

/// 任务线程的 RAII 守卫：线程结束（无论正常或 panic）时从注册表移除对应条目。
struct TaskGuard {
    tasks: Arc<Mutex<Vec<TaskEntry>>>,
    id: u64,
}

impl Drop for TaskGuard {
    fn drop(&mut self) {
        if let Ok(mut tasks) = self.tasks.lock() {
            tasks.retain(|t| t.id != self.id);
        }
    }
}

pub struct TaskBridge {
    tx: mpsc::Sender<TaskEvent>,
    rx: mpsc::Receiver<TaskEvent>,
    injection_session: Arc<Mutex<Option<Arc<InjectionSession>>>>,
    auto_inject_shared: Arc<crate::injector::auto::AutoInjectShared>,
    auto_monitor_started: Arc<AtomicBool>,
    account_epoch: Arc<AtomicU64>,
    tasks: Arc<Mutex<Vec<TaskEntry>>>,
    next_task_id: AtomicU64,
}

impl Default for TaskBridge {
    fn default() -> Self {
        Self::new()
    }
}

impl TaskBridge {
    pub fn new() -> Self {
        let (tx, rx) = mpsc::channel();
        Self {
            tx,
            rx,
            injection_session: Arc::new(Mutex::new(None)),
            auto_inject_shared: Arc::new(crate::injector::auto::AutoInjectShared::new(
                LaunchConfig::default(),
                UnlockerOptions::default(),
            )),
            auto_monitor_started: Arc::new(AtomicBool::new(false)),
            account_epoch: Arc::new(AtomicU64::new(0)),
            tasks: Arc::new(Mutex::new(Vec::new())),
            next_task_id: AtomicU64::new(1),
        }
    }

    fn register_task(&self, kind: TaskKind, label: &str, cancel: Option<CancelFlag>) -> TaskGuard {
        let id = self.next_task_id.fetch_add(1, Ordering::Relaxed);
        if let Ok(mut tasks) = self.tasks.lock() {
            tasks.push(TaskEntry {
                id,
                kind,
                label: label.to_string(),
                cancel,
                cancelling: false,
            });
        }
        TaskGuard {
            tasks: Arc::clone(&self.tasks),
            id,
        }
    }

    fn spawn_tracked<F>(&self, kind: TaskKind, label: &str, cancel: Option<CancelFlag>, f: F)
    where
        F: FnOnce() + Send + 'static,
    {
        let guard = self.register_task(kind, label, cancel);
        std::thread::spawn(move || {
            let _guard = guard;
            f();
        });
    }

    /// 当前正在运行的后台任务快照（标题栏「后台任务」面板使用）。
    pub fn active_tasks(&self) -> Vec<ActiveTaskInfo> {
        self.tasks
            .lock()
            .map(|tasks| {
                tasks
                    .iter()
                    .map(|t| ActiveTaskInfo {
                        id: t.id,
                        kind: t.kind,
                        label: t.label.clone(),
                        cancellable: t.cancel.is_some(),
                        cancelling: t.cancelling,
                    })
                    .collect()
            })
            .unwrap_or_default()
    }

    /// 请求取消指定后台任务；仅支持取消的任务返回 true。
    pub fn cancel_task(&self, id: u64) -> bool {
        if let Ok(mut tasks) = self.tasks.lock() {
            if let Some(task) = tasks.iter_mut().find(|t| t.id == id) {
                if let Some(flag) = &task.cancel {
                    flag.cancel();
                    task.cancelling = true;
                    return true;
                }
            }
        }
        false
    }

    /// 测试注入：注册一个不启动线程的后台任务条目，返回任务 id。
    #[doc(hidden)]
    pub fn register_test_task(&self, label: &str, cancellable: bool) -> u64 {
        let id = self.next_task_id.fetch_add(1, Ordering::Relaxed);
        if let Ok(mut tasks) = self.tasks.lock() {
            tasks.push(TaskEntry {
                id,
                kind: TaskKind::Other,
                label: label.to_string(),
                cancel: cancellable.then(CancelFlag::default),
                cancelling: false,
            });
        }
        id
    }

    /// 测试注入：移除 `register_test_task` 注册的条目。
    #[doc(hidden)]
    pub fn remove_test_task(&self, id: u64) {
        if let Ok(mut tasks) = self.tasks.lock() {
            tasks.retain(|t| t.id != id);
        }
    }

    /// 当前账号批次号：账号数据请求发起时带上它，结果返回时据此判断是否已被切换 / 移除 / 刷新作废。
    fn account_epoch(&self) -> u64 {
        self.account_epoch.load(Ordering::Acquire)
    }

    /// 使所有早于此刻发出的账号数据请求结果作废，返回新的批次号。
    pub fn bump_account_epoch(&self) -> u64 {
        self.account_epoch.fetch_add(1, Ordering::AcqRel) + 1
    }

    /// 同步最新启动/注入配置给自动注入监控；首次提供 `waker` 时启动独立监控线程（仅一次）。
    pub fn sync_auto_inject(
        &self,
        launch_cfg: &LaunchConfig,
        unlocker_cfg: &UnlockerOptions,
        waker: Option<Waker>,
    ) {
        self.auto_inject_shared.sync_from(launch_cfg, unlocker_cfg);
        if let Some(w) = waker {
            if let Ok(mut slot) = self.auto_inject_shared.waker.lock() {
                *slot = Some(w);
            }
        }
        // 仅在自动注入开关开启时才拉起常驻监控线程（幂等），避免默认关闭状态下产生后台轮询
        if unlocker_cfg.enabled && unlocker_cfg.auto_inject_on_game_start {
            self.start_auto_inject_monitor(Duration::from_millis(500));
        }
    }

    /// 供测试访问自动注入监控内部状态（如注入受控 PID 列表、调整预热时长）。
    #[doc(hidden)]
    pub fn auto_inject_shared(&self) -> Arc<crate::injector::auto::AutoInjectShared> {
        Arc::clone(&self.auto_inject_shared)
    }

    /// 启动常驻监控循环（内部按开关状态决定是否动作；若循环已在运行则幂等返回）。
    pub fn start_auto_inject_monitor(&self, interval: Duration) {
        if self.auto_monitor_started.swap(true, Ordering::AcqRel) {
            return;
        }
        crate::injector::auto::monitor_loop_spawn(
            Arc::downgrade(&self.auto_inject_shared),
            Arc::downgrade(&self.injection_session),
            self.tx.clone(),
            interval,
        );
    }

    /// 立即触发一次自动注入判定与异步附加（测试用）。
    #[doc(hidden)]
    pub fn poll_auto_inject_once(&self) -> Option<u32> {
        crate::injector::auto::poll_and_spawn(
            &self.auto_inject_shared,
            &self.injection_session,
            &self.tx,
            Instant::now(),
        )
    }

    /// 只跑纯内存决策（不触发异步注入），测试会话占用/抑制状态用。
    #[doc(hidden)]
    pub fn poll_auto_inject_decision_only(&self) -> Option<u32> {
        crate::injector::auto::poll_once(
            &self.auto_inject_shared,
            &self.injection_session,
            Instant::now(),
        )
    }

    pub fn drain(&self) -> Vec<TaskEvent> {
        let mut out = Vec::new();
        while let Ok(ev) = self.rx.try_recv() {
            out.push(ev);
        }
        out
    }

    /// 供集成测试直接向事件队列投递结果，走与真实后台线程一致的 `drain` 分发路径。
    #[doc(hidden)]
    pub fn inject_event(&self, ev: TaskEvent) {
        let _ = self.tx.send(ev);
    }

    fn execute_gacha_fetch(
        tx: &mpsc::Sender<TaskEvent>,
        waker: &Waker,
        query: GachaQuery,
        only_type: Option<u32>,
        lazy: bool,
        db: Arc<Database>,
        flag: Arc<AtomicBool>,
    ) {
        let result = (|| -> AppResult<Vec<GachaItem>> {
            let client = GachaLogClient::new()?;
            let db_for_known = Arc::clone(&db);
            let items = client.fetch_all(
                &query,
                only_type,
                lazy,
                &move |uid, t| db_for_known.newest_id_for_type(Some(uid), t).ok().flatten(),
                &flag,
                &mut |p| {
                    let _ = tx.send(TaskEvent::FetchProgress(p));
                    waker.wake();
                },
            )?;
            Ok(items)
        })();
        let final_res = match result {
            Ok(items) => {
                let n = items.len();
                let cancelled = flag.load(Ordering::Relaxed);
                match Self::persist_fetched_items(&db, &items, only_type, lazy, cancelled) {
                    Ok(()) => {
                        let uid_filter = items.first().map(|i| i.uid.clone());
                        let loaded = db.load_items(uid_filter.as_deref()).unwrap_or(items);
                        Ok((n, loaded))
                    }
                    Err(e) => Err(e),
                }
            }
            Err(e) => Err(e),
        };
        let _ = tx.send(TaskEvent::FetchDone(final_res));
        waker.wake();
    }

    /// 全量重新拉取成功结束时用服务端结果替换所选卡池的本地记录；
    /// 增量更新或中途取消（结果可能不完整）时只 UPSERT，避免误删本地历史。
    fn persist_fetched_items(
        db: &Database,
        items: &[GachaItem],
        only_type: Option<u32>,
        lazy: bool,
        cancelled: bool,
    ) -> AppResult<()> {
        if lazy || cancelled {
            db.upsert_items(items).map(|_| ())
        } else {
            let types: Vec<u32> = only_type
                .map(|t| vec![t])
                .unwrap_or_else(|| QUERY_TYPES.to_vec());
            db.replace_fetched_items(&types, items).map(|_| ())
        }
    }

    pub fn start_fetch(
        &self,
        waker: Waker,
        query: GachaQuery,
        only_type: Option<u32>,
        lazy: bool,
        db: Arc<Database>,
        cancel: CancelFlag,
    ) {
        let tx = self.tx.clone();
        let flag = cancel.inner();
        self.spawn_tracked(
            TaskKind::GachaFetch,
            "祈愿记录抓取",
            Some(cancel.clone()),
            move || {
                Self::execute_gacha_fetch(&tx, &waker, query, only_type, lazy, db, flag);
            },
        );
    }

    /// 直接抓取：后台先用当前登录账号的 stoken 换取祈愿授权（失败则回退游戏缓存），
    /// 无需用户先粘贴祈愿链接；最终结果仍走 `FetchProgress` / `FetchDone` 事件。
    pub fn start_fetch_auto(
        &self,
        waker: Waker,
        account: Option<crate::hoyolab::HoyolabAccount>,
        exe_path: Option<PathBuf>,
        only_type: Option<u32>,
        lazy: bool,
        db: Arc<Database>,
        cancel: CancelFlag,
    ) {
        let tx = self.tx.clone();
        let flag = cancel.inner();
        self.spawn_tracked(
            TaskKind::GachaFetch,
            "祈愿记录抓取",
            Some(cancel.clone()),
            move || {
                let _ = tx.send(TaskEvent::FetchProgress(FetchProgress {
                    message: "正在通过当前账号获取祈愿记录授权...".into(),
                    ..Default::default()
                }));
                waker.wake();
                match resolve_gacha_query(account.as_ref(), exe_path.as_deref()) {
                    Ok(query) => {
                        if flag.load(Ordering::Relaxed) {
                            let _ = tx.send(TaskEvent::FetchDone(Err(AppError::Cancelled)));
                            waker.wake();
                            return;
                        }
                        Self::execute_gacha_fetch(&tx, &waker, query, only_type, lazy, db, flag);
                    }
                    Err(e) => {
                        let _ = tx.send(TaskEvent::FetchDone(Err(e)));
                        waker.wake();
                    }
                }
            },
        );
    }

    pub fn start_extract_url(&self, waker: Waker, exe_path: String) {
        let tx = self.tx.clone();
        self.spawn_tracked(
            TaskKind::Other,
            "从游戏缓存提取祈愿链接",
            None,
            move || {
                let res = extract_url_from_webcache(&PathBuf::from(exe_path));
                let _ = tx.send(TaskEvent::UrlExtracted(res));
                waker.wake();
            },
        );
    }

    pub fn start_fetch_note(
        &self,
        waker: Waker,
        uid: String,
        cookie: String,
        is_demo: bool,
        quiet: bool,
    ) {
        let (tx, epoch) = (self.tx.clone(), self.account_epoch());
        self.spawn_tracked(TaskKind::Other, "刷新实时便笺", None, move || {
            let res = if is_demo {
                Ok(crate::demo::sample_daily_note(&uid))
            } else {
                crate::dailynote::DailyNoteClient::new().and_then(|c| c.fetch(&uid, &cookie))
            };
            let _ = tx.send(TaskEvent::NoteFetched { epoch, res, quiet });
            waker.wake();
        });
    }

    pub fn start_launch(
        &self,
        waker: Waker,
        mut cfg: LaunchConfig,
        hoyolab_cookie: String,
        automation: AutomationConfig,
    ) {
        let tx = self.tx.clone();
        self.spawn_tracked(TaskKind::Other, "启动游戏", None, move || {
            let res = crate::launcher::prepare_launch_config(&mut cfg, &hoyolab_cookie)
                .and_then(|_| crate::launcher::launch_game(&cfg));
            let pid = res.as_ref().ok().copied();
            let _ = tx.send(TaskEvent::GameLaunched(res));
            // 先入队启动事件再派生联动线程，保证 UI 提示顺序固定为「游戏已启动」→ 联动结果
            if let Some(pid) = pid {
                spawn_automation(&tx, &waker, pid, &automation);
            }
            waker.wake();
        });
    }

    /// 后台查询启动器接口中的游戏最新版本与预下载版本。
    pub fn start_fetch_remote_versions(
        &self,
        waker: Waker,
        scheme: crate::launcher::LaunchSchemeKind,
        manual: bool,
    ) {
        let tx = self.tx.clone();
        self.spawn_tracked(
            TaskKind::Other,
            "查询游戏远程版本",
            None,
            move || {
                let res = crate::launcher::version::fetch_remote_versions(scheme);
                let _ = tx.send(TaskEvent::RemoteVersionsLoaded {
                    scheme,
                    manual,
                    res,
                });
                waker.wake();
            },
        );
    }

    pub fn start_uigf_import(&self, waker: Waker, path: PathBuf, db_path: PathBuf) {
        let tx = self.tx.clone();
        self.spawn_tracked(TaskKind::Other, "导入 UIGF 记录", None, move || {
            let res = (|| -> AppResult<(usize, String, usize)> {
                let (items, uids, version) = crate::uigf::import_uigf_file(&path)?;
                let db = Database::open(&db_path)?;
                db.upsert_items(&items)?;
                Ok((items.len(), version, uids.len()))
            })();
            let _ = tx.send(TaskEvent::UigfImported(res));
            waker.wake();
        });
    }

    pub fn start_uigf_export(&self, waker: Waker, items: Vec<GachaItem>, path: PathBuf, csv: bool) {
        let tx = self.tx.clone();
        self.spawn_tracked(TaskKind::Other, "导出祈愿记录", None, move || {
            let res = if csv {
                crate::uigf::export_csv(&items, &path)
            } else {
                crate::uigf::export_uigf_json(&items, &path)
            };
            let _ = tx.send(TaskEvent::UigfExported(res));
            waker.wake();
        });
    }

    /// 刷新深境螺旋：对齐原版，一次同时拉取当期（schedule_type=1）与上期（2），
    /// 上期失败不影响当期展示。
    pub fn start_fetch_abyss(&self, waker: Waker, acc: crate::hoyolab::HoyolabAccount) {
        let (tx, epoch) = (self.tx.clone(), self.account_epoch());
        self.spawn_tracked(
            TaskKind::Other,
            "查询深境螺旋记录",
            None,
            move || {
                let uid = acc.uid.clone();
                let mut reports = Vec::new();
                let mut first_err = None;
                for schedule_type in [1u32, 2u32] {
                    match crate::game_record::fetch_spiral_abyss(&acc, schedule_type) {
                        Ok(report) => reports.push(report),
                        Err(e) => {
                            if first_err.is_none() {
                                first_err = Some(e);
                            }
                        }
                    }
                    if schedule_type == 1 {
                        std::thread::sleep(Duration::from_millis(200));
                    }
                }
                let res = if reports.is_empty() {
                    Err(first_err
                        .unwrap_or_else(|| AppError::Parse("深境螺旋接口未返回可用的记录".into())))
                } else {
                    Ok(reports)
                };
                let _ = tx.send(TaskEvent::AbyssLoaded { epoch, uid, res });
                waker.wake();
            },
        );
    }

    pub fn start_fetch_role_combat(&self, waker: Waker, acc: crate::hoyolab::HoyolabAccount) {
        let (tx, epoch) = (self.tx.clone(), self.account_epoch());
        self.spawn_tracked(
            TaskKind::Other,
            "查询幻想真境剧诗记录",
            None,
            move || {
                let _ = tx.send(TaskEvent::RoleCombatLoaded(
                    epoch,
                    crate::game_record::fetch_role_combat(&acc),
                ));
                waker.wake();
            },
        );
    }

    pub fn start_fetch_hard_challenge(&self, waker: Waker, acc: crate::hoyolab::HoyolabAccount) {
        let (tx, epoch) = (self.tx.clone(), self.account_epoch());
        self.spawn_tracked(
            TaskKind::Other,
            "查询幽境危战记录",
            None,
            move || {
                let _ = tx.send(TaskEvent::HardChallengeLoaded(
                    epoch,
                    crate::game_record::fetch_hard_challenge(&acc),
                ));
                waker.wake();
            },
        );
    }

    pub fn start_fetch_ledger(
        &self,
        waker: Waker,
        acc: crate::hoyolab::HoyolabAccount,
        month: u32,
        quiet: bool,
    ) {
        let (tx, epoch) = (self.tx.clone(), self.account_epoch());
        self.spawn_tracked(TaskKind::Other, "查询旅行者札记", None, move || {
            let res = crate::game_record::fetch_ledger_month(&acc, month);
            let _ = tx.send(TaskEvent::LedgerLoaded { epoch, res, quiet });
            waker.wake();
        });
    }

    pub fn start_fetch_calendar(
        &self,
        waker: Waker,
        acc: crate::hoyolab::HoyolabAccount,
        quiet: bool,
    ) {
        let (tx, epoch) = (self.tx.clone(), self.account_epoch());
        self.spawn_tracked(TaskKind::Other, "查询活动日历", None, move || {
            let res = crate::game_record::fetch_act_calendar_data(&acc);
            let _ = tx.send(TaskEvent::CalendarLoaded { epoch, res, quiet });
            waker.wake();
        });
    }

    pub fn start_fetch_demo_endgame(&self, waker: Waker) {
        let (tx, epoch) = (self.tx.clone(), self.account_epoch());
        std::thread::spawn(move || {
            let _ = tx.send(TaskEvent::DemoEndgameLoaded {
                epoch,
                abyss: crate::game_record::demo_abyss_history(),
                combat: crate::game_record::demo_role_combat(),
                hard: crate::game_record::demo_hard_challenge(),
                ledger: crate::game_record::demo_ledger(),
                calendar: crate::game_record::demo_act_calendar(),
            });
            waker.wake();
        });
    }

    pub fn start_fetch_characters(&self, waker: Waker, acc: crate::hoyolab::HoyolabAccount) {
        let (tx, epoch) = (self.tx.clone(), self.account_epoch());
        self.spawn_tracked(TaskKind::Other, "加载角色面板", None, move || {
            let res = (|| -> AppResult<(Vec<crate::account::CharacterSummary>, Vec<crate::account::CharacterDetail>)> {
                let list = crate::account::fetch_character_list(&acc)?;
                let ids: Vec<u32> = list.iter().map(|c| c.id).filter(|&id| id > 0).collect();
                let mut details = Vec::new();
                for chunk in ids.chunks(8) {
                    match crate::account::fetch_character_details(&acc, chunk) {
                        Ok(mut part) => details.append(&mut part),
                        Err(e) if details.is_empty() => return Err(e),
                        Err(_) => break,
                    }
                    std::thread::sleep(Duration::from_millis(350));
                }
                if details.is_empty() {
                    return Err(AppError::Parse("角色详情返回为空（请确认米游社角色展柜已设为公开）".into()));
                }
                Ok((list, details))
            })();
            let _ = tx.send(TaskEvent::CharactersLoaded(epoch, res));
            waker.wake();
        });
    }

    pub fn start_fetch_demo_characters(&self, waker: Waker) {
        let (tx, epoch) = (self.tx.clone(), self.account_epoch());
        std::thread::spawn(move || {
            let _ = tx.send(TaskEvent::CharactersLoaded(
                epoch,
                Ok((
                    crate::account::demo_characters(),
                    crate::account::demo_character_details(),
                )),
            ));
            waker.wake();
        });
    }

    pub fn start_fetch_player_index(
        &self,
        waker: Waker,
        acc: crate::hoyolab::HoyolabAccount,
        quiet: bool,
    ) {
        let (tx, epoch) = (self.tx.clone(), self.account_epoch());
        self.spawn_tracked(TaskKind::Other, "加载账号概览", None, move || {
            let res = crate::account::fetch_player_index(&acc);
            let _ = tx.send(TaskEvent::PlayerProfileLoaded { epoch, res, quiet });
            waker.wake();
        });
    }

    pub fn start_fetch_demo_player_index(&self, waker: Waker) {
        let (tx, epoch) = (self.tx.clone(), self.account_epoch());
        std::thread::spawn(move || {
            let _ = tx.send(TaskEvent::PlayerProfileLoaded {
                epoch,
                res: Ok(crate::account::demo_profile()),
                quiet: false,
            });
            waker.wake();
        });
    }

    pub fn start_create_qr(&self, waker: Waker, is_oversea: bool, generation: u64) {
        let tx = self.tx.clone();
        self.spawn_tracked(TaskKind::Other, "创建登录二维码", None, move || {
            let res = crate::qrcode_login::create_qr_session(is_oversea);
            let _ = tx.send(TaskEvent::QrCreated(generation, res));
            waker.wake();
        });
    }

    pub fn start_poll_qr(
        &self,
        waker: Waker,
        session: crate::qrcode_login::QrSession,
        generation: u64,
    ) {
        let tx = self.tx.clone();
        std::thread::spawn(move || {
            let res = crate::qrcode_login::poll_qr_session(&session);
            let _ = tx.send(TaskEvent::QrPolled(generation, res));
            waker.wake();
        });
    }

    /// 扫码确认后，在后台拉取绑定角色与玩家概览（避免阻塞 UI 主线程）。
    pub fn start_qr_finalize(
        &self,
        waker: Waker,
        generation: u64,
        cookie: String,
        is_oversea: bool,
        fallback_uid: String,
    ) {
        let tx = self.tx.clone();
        self.spawn_tracked(TaskKind::Other, "完成扫码登录", None, move || {
            let mut uid = if is_valid_game_uid(&fallback_uid) {
                fallback_uid.trim().to_string()
            } else {
                String::new()
            };
            let roles = crate::qrcode_login::fetch_bound_roles_with_timeout(&cookie, is_oversea, 8)
                .unwrap_or_default();
            if !roles.is_empty() {
                if let Some(existing) = roles.iter().find(|r| r.game_uid == uid) {
                    uid = existing.game_uid.clone();
                } else {
                    uid = roles[0].game_uid.clone();
                }
            }
            let profile = if is_valid_game_uid(&uid) {
                let acc = crate::hoyolab::HoyolabAccount::new(&uid, &cookie).map(|mut acc| {
                    acc.is_oversea = is_oversea;
                    acc.timeout_secs = 8;
                    acc
                });
                let queried = acc
                    .as_ref()
                    .map_err(|e| e.clone())
                    .and_then(|acc| crate::account::fetch_player_index(acc));
                resolve_login_profile_inner(queried, &roles, &uid, acc.as_ref().ok())
            } else {
                Err(AppError::InvalidInput("未能自动获取游戏 UID".into()))
            };
            let _ = tx.send(TaskEvent::QrFinalizeDone {
                generation,
                uid,
                cookie,
                roles,
                profile,
            });
            waker.wake();
        });
    }

    /// 手动 Cookie 登录：在后台一次性拉取绑定角色列表（若用户未填 UID 则自动选择首个角色），再查询玩家概览。
    pub fn start_cookie_roles_then_check(
        &self,
        waker: Waker,
        attempt: u64,
        uid: String,
        cookie: String,
    ) {
        let tx = self.tx.clone();
        self.spawn_tracked(TaskKind::Other, "校验 Cookie 并登录", None, move || {
            let guess_oversea = if crate::models::is_oversea_uid(uid.trim())
                && matches!(uid.trim().as_bytes().iter().nth_back(8), Some(b'6'..=b'9'))
            {
                true
            } else {
                false
            };
            let roles =
                crate::qrcode_login::fetch_bound_roles_with_timeout(&cookie, guess_oversea, 8)
                    .unwrap_or_default();
            let is_oversea = if guess_oversea {
                true
            } else {
                roles
                    .first()
                    .map(|r| r.region.starts_with("os_"))
                    .unwrap_or(false)
            };
            let uid_clean = uid.trim().to_string();
            let mut uid_final = String::new();
            if is_valid_game_uid(&uid_clean)
                && (roles.is_empty() || roles.iter().any(|r| r.game_uid == uid_clean))
            {
                uid_final = uid_clean;
            } else if let Some(first) = roles.first() {
                uid_final = first.game_uid.clone();
            }

            let has_token = crate::qrcode_login::cookie_has_session_token(&cookie);
            let profile = if is_valid_game_uid(&uid_final) {
                let acc =
                    crate::hoyolab::HoyolabAccount::new(&uid_final, &cookie).map(|mut acc| {
                        acc.is_oversea = is_oversea;
                        acc.timeout_secs = 8;
                        acc
                    });
                let queried = acc
                    .as_ref()
                    .map_err(|e| e.clone())
                    .and_then(|acc| crate::account::fetch_player_index(acc));
                resolve_login_profile_inner(queried, &roles, &uid_final, acc.as_ref().ok())
            } else {
                Err(AppError::InvalidInput(
                    "未能查询到该 Cookie 绑定的原神角色，且未填写有效 UID。请确认 Cookie 来自米游社（bbs.mihoyo.com）或手动填写 UID。"
                        .into(),
                ))
            };

            let warning = if !has_token {
                Some(
                    "当前 Cookie 缺少 cookie_token / cookie_token_v2，仅 stoken 无法访问部分米游社接口。"
                        .into(),
                )
            } else if profile
                .as_ref()
                .map(|p| p.stats_unavailable)
                .unwrap_or(false)
            {
                Some(
                    "战绩概览统计接口暂不可用（风控限制），已加载昵称与等级完成登录；成就/探索统计暂缺，可稍后刷新。"
                        .into(),
                )
            } else if profile.is_err() && !uid_final.is_empty() {
                profile.as_ref().err().map(|e| format!("{e}"))
            } else {
                None
            };

            let _ = tx.send(TaskEvent::CookieLoginChecked {
                attempt,
                cookie,
                uid: uid_final,
                roles,
                profile,
                warning,
            });
            waker.wake();
        });
    }

    /// 「刷新 Cookie」：用账号 Cookie 中的 stoken 换取新的 cookie_token（失败时返回原因文本）。
    pub fn start_refresh_cookie(&self, waker: Waker, id: String, cookie: String, is_oversea: bool) {
        let tx = self.tx.clone();
        self.spawn_tracked(TaskKind::Other, "刷新账号 Cookie", None, move || {
            let result = crate::qrcode_login::refresh_cookie_token(&cookie, is_oversea);
            let _ = tx.send(TaskEvent::CookieRefreshed { id, result });
            waker.wake();
        });
    }

    /// 拉取账号绑定的游戏角色（失败时返回空列表，调用方不再重试）。
    pub fn start_fetch_roles(&self, waker: Waker, id: String, cookie: String, is_oversea: bool) {
        let tx = self.tx.clone();
        self.spawn_tracked(TaskKind::Other, "查询绑定角色", None, move || {
            let roles = crate::qrcode_login::fetch_bound_roles_with_timeout(&cookie, is_oversea, 8)
                .unwrap_or_default();
            let _ = tx.send(TaskEvent::RolesFetched { id, roles });
            waker.wake();
        });
    }

    /// 独立查询账号的米游社社区头像（不依赖玩家概览是否被 5003 风控）。
    pub fn start_fetch_account_avatar(
        &self,
        waker: Waker,
        id: String,
        cookie: String,
        is_oversea: bool,
    ) {
        let tx = self.tx.clone();
        self.spawn_tracked(TaskKind::Other, "加载米游社头像", None, move || {
            let res = (|| -> AppResult<String> {
                let placeholder = if is_oversea { "800000001" } else { "100000001" };
                let mut acc = crate::hoyolab::HoyolabAccount::new(placeholder, cookie)?;
                acc.is_oversea = is_oversea;
                acc.timeout_secs = 10;
                let url = crate::account::fetch_bbs_avatar_url(&acc)?;
                let url = url.trim().to_string();
                if url.is_empty() {
                    return Err(AppError::Parse("米游社用户信息未返回头像".into()));
                }
                Ok(url)
            })();
            let _ = tx.send(TaskEvent::AccountAvatarLoaded { id, res });
            waker.wake();
        });
    }

    /// 查询账号下各游戏角色的名片头像；单个角色失败不影响其它角色。
    pub fn start_fetch_role_avatars(
        &self,
        waker: Waker,
        id: String,
        cookie: String,
        roles: Vec<(String, bool)>,
    ) {
        let tx = self.tx.clone();
        self.spawn_tracked(TaskKind::Other, "加载角色头像", None, move || {
            let mut avatars = Vec::new();
            for (uid, is_oversea) in roles {
                let res = crate::hoyolab::HoyolabAccount::new(&uid, &cookie)
                    .map(|mut acc| {
                        acc.is_oversea = is_oversea || crate::models::is_oversea_uid(&uid);
                        acc.timeout_secs = 8;
                        acc
                    })
                    .and_then(|acc| crate::account::fetch_role_avatar_url(&acc));
                if let Ok(url) = res {
                    let url = url.trim().to_string();
                    if !url.is_empty() {
                        avatars.push((uid, url));
                    }
                }
            }
            let _ = tx.send(TaskEvent::RoleAvatarsLoaded { id, avatars });
            waker.wake();
        });
    }

    pub fn start_query_sign_in(
        &self,
        waker: Waker,
        acc: crate::hoyolab::HoyolabAccount,
        quiet: bool,
    ) {
        let (tx, epoch) = (self.tx.clone(), self.account_epoch());
        self.spawn_tracked(TaskKind::Other, "查询签到状态", None, move || {
            let res = crate::signin::query_sign_in(&acc);
            let _ = tx.send(TaskEvent::SignInQueried { epoch, res, quiet });
            waker.wake();
        });
    }

    pub fn start_perform_sign_in(
        &self,
        waker: Waker,
        acc: crate::hoyolab::HoyolabAccount,
        auto: bool,
    ) {
        let (tx, epoch) = (self.tx.clone(), self.account_epoch());
        let label = if auto {
            "自动每日签到"
        } else {
            "执行每日签到"
        };
        self.spawn_tracked(TaskKind::Other, label, None, move || {
            let _ = tx.send(TaskEvent::SignInPerformed {
                epoch,
                res: crate::signin::perform_sign_in(&acc),
                auto,
            });
            waker.wake();
        });
    }

    pub fn start_fetch_announcements(&self, waker: Waker, region: String, is_oversea: bool) {
        let tx = self.tx.clone();
        self.spawn_tracked(TaskKind::Other, "加载游戏公告", None, move || {
            let _ = tx.send(TaskEvent::AnnouncementsLoaded(
                crate::announcement::fetch_announcements(&region, is_oversea),
            ));
            waker.wake();
        });
    }

    pub fn start_fetch_ann_content(
        &self,
        waker: Waker,
        ann_id: i64,
        region: String,
        is_oversea: bool,
    ) {
        let tx = self.tx.clone();
        self.spawn_tracked(TaskKind::Other, "加载公告详情", None, move || {
            let res = crate::announcement::fetch_announcement_html(ann_id, &region, is_oversea)
                .map(|html| (ann_id, crate::announcement::html_to_text(&html)));
            let _ = tx.send(TaskEvent::AnnContentLoaded(res));
            waker.wake();
        });
    }

    pub fn start_fetch_livestream_codes(&self, waker: Waker) {
        let tx = self.tx.clone();
        self.spawn_tracked(
            TaskKind::Other,
            "加载前瞻直播兑换码",
            None,
            move || {
                let _ = tx.send(TaskEvent::LivestreamCodesLoaded(
                    crate::announcement::fetch_livestream_codes(),
                ));
                waker.wake();
            },
        );
    }

    pub fn start_fetch_rates(&self, waker: Waker, mode: crate::community::RateKind, last: bool) {
        let tx = self.tx.clone();
        self.spawn_tracked(
            TaskKind::Other,
            "加载角色使用率统计",
            None,
            move || {
                let _ = tx.send(TaskEvent::RatesLoaded(
                    crate::community::fetch_avatar_rates(mode, last),
                ));
                waker.wake();
            },
        );
    }

    pub fn start_fetch_overview(&self, waker: Waker, last: bool) {
        let tx = self.tx.clone();
        self.spawn_tracked(
            TaskKind::Other,
            "加载深渊概览统计",
            None,
            move || {
                let _ = tx.send(TaskEvent::OverviewLoaded(
                    crate::community::fetch_abyss_overview(last),
                ));
                waker.wake();
            },
        );
    }

    pub fn start_inject_game(
        &self,
        waker: Waker,
        launch_cfg: LaunchConfig,
        unlocker_cfg: UnlockerOptions,
        hoyolab_cookie: String,
        automation: AutomationConfig,
    ) {
        self.launch_and_inject(
            waker,
            launch_cfg,
            unlocker_cfg,
            false,
            hoyolab_cookie,
            automation,
        );
    }

    pub fn start_attach_inject(
        &self,
        waker: Waker,
        launch_cfg: LaunchConfig,
        unlocker_cfg: UnlockerOptions,
    ) {
        self.launch_and_inject(
            waker,
            launch_cfg,
            unlocker_cfg,
            true,
            String::new(),
            AutomationConfig::default(),
        );
    }

    fn launch_and_inject(
        &self,
        waker: Waker,
        mut launch_cfg: LaunchConfig,
        unlocker_cfg: UnlockerOptions,
        attach_running: bool,
        hoyolab_cookie: String,
        automation: AutomationConfig,
    ) {
        let tx = self.tx.clone();
        let holder = Arc::clone(&self.injection_session);
        self.auto_inject_shared
            .manual_inject_busy
            .store(true, Ordering::Release);
        let shared = Arc::clone(&self.auto_inject_shared);
        let label = if attach_running {
            "附加注入到游戏进程"
        } else {
            "启动游戏并注入"
        };
        self.spawn_tracked(TaskKind::Other, label, None, move || {
            let res = (|| {
                if !attach_running {
                    crate::launcher::prepare_launch_config(&mut launch_cfg, &hoyolab_cookie)?;
                }
                if let Ok(mut guard) = holder.lock() {
                    if let Some(old) = guard.take() {
                        old.stop();
                    }
                }
                InjectionSession::start(launch_cfg, unlocker_cfg, attach_running, None)
            })();
            shared.manual_inject_busy.store(false, Ordering::Release);
            match res {
                Ok(session) => {
                    let pid = session.process_id();
                    let msg = format!("已注入游戏进程 PID {pid}，共享内存配置下发已启动");
                    if let Ok(mut guard) = holder.lock() {
                        *guard = Some(session);
                    }
                    let _ = tx.send(TaskEvent::InjectionStarted(Ok(msg)));
                    // 附加到已运行的游戏不触发联动（与原版 Resume 流程不含该处理器一致）；
                    // 先入队注入事件再派生联动线程，保证 UI 提示顺序固定
                    if !attach_running {
                        spawn_automation(&tx, &waker, pid, &automation);
                    }
                }
                Err(e) => {
                    let _ = tx.send(TaskEvent::InjectionStarted(Err(e)));
                }
            }
            waker.wake();
        });
    }

    pub fn stop_injection(&self) {
        if let Ok(mut guard) = self.injection_session.lock() {
            if let Some(session) = guard.take() {
                // 用户手动停止后，本次该游戏进程不再被自动注入拉回（除非游戏重启或重新开启自动注入开关）
                self.auto_inject_shared.mark_handled(session.process_id());
                session.stop();
            }
        }
    }

    /// 供测试放置一个不触碰进程或共享内存的会话占位，验证会话生命周期与停止逻辑。
    #[doc(hidden)]
    pub fn set_current_session_for_test(&self, pid: u32) {
        if let Ok(mut guard) = self.injection_session.lock() {
            *guard = Some(InjectionSession::in_memory_stub_for_test(pid));
        }
    }

    pub fn current_injection_status(&self) -> Option<InjectionStatus> {
        self.injection_session
            .lock()
            .ok()
            .and_then(|g| g.as_ref().map(|s| s.snapshot()))
    }

    pub fn sync_unlocker_options(&self, f: impl FnOnce(&mut UnlockerOptions)) {
        if let Ok(guard) = self.injection_session.lock() {
            if let Some(s) = guard.as_ref() {
                s.update_config(f);
            }
        }
    }

    pub fn start_yae_achievement_capture(&self, waker: Waker) {
        let tx = self.tx.clone();
        self.spawn_tracked(
            TaskKind::Other,
            "等待 Yae 成就抓包",
            None,
            move || {
                let res = (|| -> AppResult<String> {
                    let handle =
                        crate::yae::start_yae_session(crate::yae::YaeSessionConfig::default())?;
                    let deadline = std::time::Instant::now() + Duration::from_secs(90);
                    while std::time::Instant::now() < deadline {
                        if let Some(r) = handle.try_result() {
                            let out = r?;
                            if out.achievements.is_empty() {
                                return Err(AppError::Parse(
                                    "已收到 Yae 会话结束，但未解析到有效成就包".into(),
                                ));
                            }
                            let uiaf = crate::yae::parser::build_uiaf_json(&out.achievements);
                            let out_path = crate::storage::default_data_dir()
                                .join("yae_achievement_export.json");
                            if let Some(parent) = out_path.parent() {
                                std::fs::create_dir_all(parent)?;
                            }
                            std::fs::write(&out_path, &uiaf)?;
                            return Ok(format!(
                                "捕获 {} 条成就，已导出至 {}",
                                out.achievements.len(),
                                out_path.display()
                            ));
                        }
                        std::thread::sleep(Duration::from_millis(500));
                    }
                    handle.cancel();
                    Err(AppError::InvalidInput(
                        "90 秒内未收到 Yae 客户端连接（需管理员权限，并配合游戏端 Yae 注入模块）"
                            .into(),
                    ))
                })();
                let _ = tx.send(TaskEvent::YaeCaptureDone(res));
                waker.wake();
            },
        );
    }

    /// 后台检查应用更新（manual=true 时无更新也弹提示；false 为静默检查，有更新才提示）。
    pub fn start_check_update(&self, waker: Waker, manual: bool) {
        let tx = self.tx.clone();
        self.spawn_tracked(TaskKind::Other, "检查应用更新", None, move || {
            let result = crate::updater::check_for_update(
                crate::updater::DEFAULT_UPDATE_ENDPOINT,
                crate::updater::UPDATER_PUBKEY,
                crate::VERSION,
            );
            let _ = tx.send(TaskEvent::UpdateCheckDone { manual, result });
            waker.wake();
        });
    }

    /// 后台下载并安装更新（内部用 minisign 公钥验签；验签失败不会执行安装）。
    pub fn start_install_update(&self, waker: Waker, target_version: String) {
        let tx = self.tx.clone();
        self.spawn_tracked(TaskKind::Other, "下载应用更新", None, move || {
            // 用于节流：仅在百分比整数变化时发送一次进度，避免每块回调刷爆 UI 消息队列
            let tx2 = tx.clone();
            let waker2 = waker.clone();
            let last_pct = std::sync::Arc::new(std::sync::atomic::AtomicI64::new(-1));
            let last_pct_c = std::sync::Arc::clone(&last_pct);
            let res = crate::updater::download_and_install_update(
                crate::updater::DEFAULT_UPDATE_ENDPOINT,
                crate::updater::UPDATER_PUBKEY,
                crate::VERSION,
                &target_version,
                move |downloaded, total| {
                    let pct: i64 = match total {
                        Some(t) if t > 0 => (downloaded * 100 / t) as i64,
                        _ => -1,
                    };
                    if pct != last_pct_c.load(std::sync::atomic::Ordering::Relaxed) {
                        last_pct_c.store(pct, std::sync::atomic::Ordering::Relaxed);
                        let _ = tx2.send(TaskEvent::UpdateDownloadProgress(downloaded, total));
                        waker2.wake();
                    }
                },
            );
            // 注意：若安装成功启动安装器，updater 内部会 std::process::exit(0) 直接退出本进程。
            // 走到这里说明下载/验签/启动安装器失败了。
            if let Err(e) = res {
                let _ = tx.send(TaskEvent::UpdateInstallFailed(e.to_string()));
                waker.wake();
            }
        });
    }
}

/// 开启「自动化任务」时在独立线程等待游戏主窗口并拉起 BetterGI（可能等待数十秒，不能阻塞启动线程），
/// 结果通过 `AutomationDone` 回报 UI。
fn spawn_automation(
    tx: &mpsc::Sender<TaskEvent>,
    waker: &Waker,
    pid: u32,
    automation: &AutomationConfig,
) {
    if !automation.enabled {
        return;
    }
    let (tx, waker, cfg) = (tx.clone(), waker.clone(), automation.clone());
    std::thread::spawn(move || {
        let outcome = crate::launcher::automation::run(pid, &cfg);
        let _ = tx.send(TaskEvent::AutomationDone(outcome));
        waker.wake();
    });
}

#[cfg(test)]
mod task_registry_tests {
    use super::*;

    #[test]
    fn tracked_task_registers_and_removes_on_finish() {
        let bridge = TaskBridge::new();
        let (started_tx, started_rx) = mpsc::channel();
        let (release_tx, release_rx) = mpsc::channel::<()>();
        bridge.spawn_tracked(TaskKind::Other, "测试任务", None, move || {
            let _ = started_tx.send(());
            let _ = release_rx.recv();
        });
        started_rx.recv().unwrap();
        let tasks = bridge.active_tasks();
        assert_eq!(tasks.len(), 1);
        assert_eq!(tasks[0].label, "测试任务");
        assert!(!tasks[0].cancellable);
        release_tx.send(()).unwrap();
        let deadline = Instant::now() + Duration::from_secs(2);
        while !bridge.active_tasks().is_empty() && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(10));
        }
        assert!(bridge.active_tasks().is_empty());
    }

    #[test]
    fn cancellable_task_marks_cancelling() {
        let bridge = TaskBridge::new();
        let id = bridge.register_test_task("可取消任务", true);
        let tasks = bridge.active_tasks();
        assert_eq!(tasks.len(), 1);
        assert!(tasks[0].cancellable);
        assert!(!tasks[0].cancelling);
        assert!(bridge.cancel_task(id));
        assert!(bridge.active_tasks()[0].cancelling);
        bridge.remove_test_task(id);
        assert!(bridge.active_tasks().is_empty());

        let other = bridge.register_test_task("不可取消任务", false);
        assert!(!bridge.cancel_task(other));
        bridge.remove_test_task(other);
    }

    fn test_gacha_item(id: i64, query_type: u32) -> GachaItem {
        GachaItem {
            id,
            uid: "123456789".into(),
            gacha_type: query_type,
            query_type,
            item_id: 0,
            name: "冷刃".into(),
            item_type: "武器".into(),
            quality: crate::models::Quality::Three,
            time: chrono::DateTime::parse_from_rfc3339("2026-12-01T10:00:00+08:00").unwrap(),
            is_up_override: None,
        }
    }

    #[test]
    fn cancelled_full_fetch_does_not_prune_local_history() {
        let db = Database::in_memory().unwrap();
        db.upsert_items(&[test_gacha_item(1, 302)]).unwrap();

        // 中途取消导致结果不完整：只 UPSERT，不删除本地旧记录
        TaskBridge::persist_fetched_items(&db, &[test_gacha_item(2, 302)], Some(302), false, true)
            .unwrap();
        assert_eq!(db.load_items(Some("123456789")).unwrap().len(), 2);

        // 增量更新同样不删除旧记录
        TaskBridge::persist_fetched_items(&db, &[test_gacha_item(3, 302)], Some(302), true, false)
            .unwrap();
        assert_eq!(db.load_items(Some("123456789")).unwrap().len(), 3);

        // 未取消的全量拉取才替换该卡池
        TaskBridge::persist_fetched_items(&db, &[test_gacha_item(4, 302)], Some(302), false, false)
            .unwrap();
        let ids: Vec<i64> = db
            .load_items(Some("123456789"))
            .unwrap()
            .iter()
            .map(|i| i.id)
            .collect();
        assert_eq!(ids, vec![4]);
    }
}
