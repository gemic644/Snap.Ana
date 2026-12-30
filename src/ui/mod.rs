mod icons;
pub use icons::load_icon_cached;
mod account_popover;
mod assets;
mod page_achievements;
mod page_characters;
mod page_endgame;
mod page_feedback;
mod page_gacha;
mod page_home;
pub use page_home::{MON_THU_MATERIALS, TUE_FRI_MATERIALS, WED_SAT_MATERIALS};
mod page_launch;
mod page_note;
mod page_services;
mod page_settings;
mod page_wiki;
pub mod shots;

use md5::Digest;
use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, Instant};

use cpui::{App, AppControl, Color, IconName, Options, Theme, ToastPosition, Ui};

use crate::account::{CharacterDetail, CharacterSummary};
use crate::announcement::AnnouncementItem;
use crate::background::{CancelFlag, TaskBridge, TaskEvent};
use crate::config::{self, AppSettings};
use crate::dailynote::DailyNote;
use crate::gacha::{compute_all_summaries, FetchProgress, WishSummary};
use crate::game_record::{
    ActCalendarData, CalendarActivity, HardChallengeReport, LedgerReport, RoleCombatReport,
    SpiralAbyssReport,
};
use crate::injector::{InjectionStatus, UnlockerOptions};
use crate::interchange::AchievementArchive;
use crate::launcher::automation::AutomationOutcome;
use crate::models::{GachaArchive, GachaItem};
use crate::qrcode_login::{QrSession, QrStatus};
use crate::signin::SignInStatus;
use crate::storage::Database;

pub const ACCENT_HEX: [u32; 6] = [0xe35345, 0xd97706, 0x1f6feb, 0x16a34a, 0x7c3aed, 0xdb2777];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Page {
    Home,
    Feedback,
    Gacha,
    Endgame,
    Characters,
    Achievements,
    Wiki,
    DailyNote,
    Services,
    Launch,
    Unlocker,
    Plugins,
    Settings,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum QrStage {
    /// 尚未生成二维码（或已重置）
    #[default]
    Idle,
    /// 正在向服务器申请二维码
    Creating,
    /// 等待扫码 / 已扫码待确认
    Waiting,
    /// 已确认，正在兑换与后台初始化账号数据
    Finalizing,
    /// 登录成功（已写入 settings）
    Succeeded,
    /// 二维码过期或手机端取消（可一键刷新）
    Expired,
    /// 失败或部分成功（需用户处理）
    Failed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GachaTab {
    Overview,
    History,
    Characters,
    Weapons,
    Timer,
    Global,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NavKey {
    Home,
    Feedback,
    Plugin,
    Launch,
    Gacha,
    Achievements,
    DailyNote,
    Avatars,
    Abyss,
    RoleCombat,
    HardChallenge,
    WikiAvatar,
    WikiWeapon,
    WikiMonster,
    Services,
    Unlocker,
    Settings,
    /// 当前页不在侧边栏项中（如签到公告页）：不高亮任何侧边栏项，且保证点击任一项都能触发跳转
    Other,
}

impl NavKey {
    fn from_page(page: Page, endgame_tab: usize, wiki_tab: usize) -> Option<Self> {
        match page {
            Page::Home => Some(Self::Home),
            Page::Feedback => Some(Self::Feedback),
            Page::Plugins => Some(Self::Plugin),
            Page::Launch => Some(Self::Launch),
            Page::Gacha => Some(Self::Gacha),
            Page::Achievements => Some(Self::Achievements),
            Page::DailyNote => Some(Self::DailyNote),
            Page::Characters => Some(Self::Avatars),
            Page::Endgame => Some(match endgame_tab {
                1 => Self::RoleCombat,
                2 => Self::HardChallenge,
                _ => Self::Abyss,
            }),
            Page::Wiki => Some(match wiki_tab {
                1 => Self::WikiWeapon,
                4 => Self::WikiMonster,
                _ => Self::WikiAvatar,
            }),
            Page::Unlocker => Some(Self::Launch),
            Page::Services => return Some(Self::Other),
            Page::Settings => Some(Self::Settings),
        }
    }

    pub fn apply_to(self, app: &mut SnapAnaApp) {
        match self {
            Self::Home => app.page = Page::Home,
            Self::Feedback => app.page = Page::Feedback,
            Self::Plugin => app.page = Page::Plugins,
            Self::Launch => {
                app.page = Page::Launch;
                app.launch_tab = 0;
            }
            Self::Gacha => app.page = Page::Gacha,
            Self::Achievements => app.page = Page::Achievements,
            Self::DailyNote => app.page = Page::DailyNote,
            Self::Avatars => {
                app.page = Page::Characters;
                app.char_detail_tab = 0;
            }
            Self::Abyss => {
                app.page = Page::Endgame;
                app.endgame_tab = 0;
            }
            Self::RoleCombat => {
                app.page = Page::Endgame;
                app.endgame_tab = 1;
            }
            Self::HardChallenge => {
                app.page = Page::Endgame;
                app.endgame_tab = 2;
            }
            Self::WikiAvatar => {
                app.page = Page::Wiki;
                app.wiki_tab = 0;
            }
            Self::WikiWeapon => {
                app.page = Page::Wiki;
                app.wiki_tab = 1;
            }
            Self::WikiMonster => {
                app.page = Page::Wiki;
                app.wiki_tab = 4;
            }
            Self::Services => {
                app.page = Page::Services;
                app.services_tab = 0;
            }
            Self::Unlocker => {
                app.page = Page::Launch;
                app.launch_tab = 2;
            }
            Self::Settings => app.page = Page::Settings,
            Self::Other => {}
        }
    }
}

pub struct SnapAnaApp {
    pub db: Arc<Database>,
    pub settings: AppSettings,
    pub page: Page,
    pub gacha_tab: GachaTab,

    // 祈愿数据
    pub uid_filter: Option<String>,
    pub archives: Vec<GachaArchive>,
    pub items: Vec<GachaItem>,
    pub summaries: Vec<WishSummary>,
    pub selected_summary: usize,
    pub gacha_url_input: String,
    pub fetch_type_choice: usize,
    pub is_lazy: bool,
    pub fetch_progress: Option<FetchProgress>,
    pub fetch_in_flight: bool,
    pub cancel: CancelFlag,
    pub gacha_search: String,
    /// 各卡池（按 query_type）的「统计 / 比例」切换状态，独立保存。
    pub gacha_stat_mode: HashMap<u32, usize>,
    pub gacha_fetch_open: bool,
    pub gacha_menu_open: bool,
    pub five_star_filter: usize,
    pub quality_filter: usize,
    pub selected_five_row: Option<usize>,

    // 实时便笺
    pub note: Option<DailyNote>,
    pub note_loading: bool,
    pub show_cookie: bool,
    pub last_note_auto_fetch: Instant,
    pub game_running: bool,
    pub last_game_check: Instant,
    pub confirm_clear_data: bool,
    pub confirm_delete_uid: Option<String>,
    pub initial_page_done: bool,
    /// 离线模式：开启后不自动发起任何外部网络请求（单元测试使用，避免依赖外网导致 settle 超时）
    pub offline_mode: bool,

    // 自动更新状态
    pub update_checking: bool,
    pub update_info: Option<crate::updater::AvailableUpdate>,
    pub update_status_msg: String,
    pub update_downloading: bool,
    pub update_progress: (u64, Option<u64>),
    pub startup_update_checked: bool,
    /// 测试注入：非空时管理员桌面快捷方式创建到该目录而非系统桌面
    pub shortcut_dir_override: Option<std::path::PathBuf>,
    /// 以 `--launch-game` 启动时，在首帧后自动按当前配置启动游戏（开启注入时自动注入）
    pub pending_launch_game: bool,

    // 深渊 / 剧诗 / 危战 / 札记 / 活动日历
    pub endgame_tab: usize,
    pub endgame_view_tab: usize,
    pub abyss_report: Option<SpiralAbyssReport>,
    /// 截至当前期的全部深境螺旋排期（期号升序），左侧期数列表据此展示。
    pub abyss_schedules: Vec<crate::game_record::SpiralAbyssSchedule>,
    /// 当前账号已缓存的往期深渊记录（期号 -> 记录），来源：本地 SQLite + 本次刷新。
    pub abyss_records: std::collections::BTreeMap<u32, SpiralAbyssReport>,
    /// 左侧列表当前选中的期号。
    pub abyss_selected_schedule: u32,
    pub combat_report: Option<RoleCombatReport>,
    pub hard_challenge_report: Option<HardChallengeReport>,
    pub ledger_report: Option<LedgerReport>,
    pub ledger_month: i64,
    pub calendar_items: Vec<CalendarActivity>,
    pub act_calendar: Option<ActCalendarData>,
    pub game_record_loading: bool,
    pub home_calendar_loading: bool,
    pub home_ledger_loading: bool,
    pub home_profile_loading: bool,
    pub home_auto_loaded_for: Option<String>,
    pub home_auto_error: Option<String>,

    // 角色面板与评分
    pub char_list: Vec<CharacterSummary>,
    pub char_details: Vec<CharacterDetail>,
    pub selected_char_index: usize,
    pub char_loading: bool,
    pub char_search: String,
    pub char_detail_tab: usize,
    pub reliquary_score_preset: usize,
    pub custom_score_subs: [String; 4],

    // 图鉴
    pub wiki_tab: usize,
    pub wiki_search: String,
    pub wiki_selected_index: usize,
    pub wiki_monster_level: i64,

    // 成就
    pub achievement_archives: Vec<AchievementArchive>,
    pub achievement_archive_sel: String,
    pub achievement_search: String,
    pub achievement_status_filter: usize,
    pub achievement_new_name: String,
    pub achievement_note: String,
    pub achievement_incomplete_first: bool,
    pub achievement_only_daily: bool,
    pub achievement_import_mode: usize,

    // 扫码登录与账号
    pub login_tab: usize,
    pub qr_session: Option<QrSession>,
    pub qr_bitmap: Option<cpui::Bitmap>,
    pub qr_status_text: String,
    pub qr_loading: bool,
    pub qr_poll_in_flight: bool,
    pub qr_last_poll: Instant,
    pub qr_stage: QrStage,
    pub qr_generation: u64,
    pub qr_poll_failures: u8,
    pub qr_account_name: String,
    pub cookie_login_loading: bool,
    pub login_attempt_id: u64,
    pub manual_cookie_input: String,
    pub manual_uid_input: String,
    pub manual_hint: String,
    pub login_uid_options: Vec<crate::hoyolab::GameRole>,
    pub login_dialog_was_open: bool,
    pub login_manual_dirty: bool,
    /// 从账号弹出层请求打开登录对话框时指定的页签（0 扫码 / 1 手动填写）。
    pub login_request_tab: Option<usize>,
    /// 当前账号批次号：与后台任务事件携带的批次号一致的结果才会被采纳。
    pub account_epoch: u64,
    /// 正在后台刷新 Cookie 的账号 id（`None` 表示没有刷新在进行）。
    pub cookie_refreshing: Option<String>,
    /// 最近一次发起绑定角色补查的账号 id（同一账号连续打开弹出层不重复补查）。
    pub roles_fetch_started: Option<String>,
    /// 最近一次独立发起社区头像补拉的账号 id（失败后同一次登录内不重复请求）。
    pub avatar_fetch_started: Option<String>,
    /// 最近一次发起角色名片头像补拉的账号 id。
    pub role_avatars_fetch_started: Option<String>,
    pub player_profile: Option<crate::account::PlayerProfile>,

    // 签到、公告与兑换码
    pub services_tab: usize,
    pub sign_in_status: Option<SignInStatus>,
    pub sign_in_loading: bool,
    /// 最近一次自动签到尝试：(本地日期 YYYY-MM-DD, UID)，同一账号每天只自动尝试一次
    pub auto_sign_in_attempted: Option<(String, String)>,
    pub announcements: Vec<AnnouncementItem>,
    pub ann_loading: bool,
    pub selected_ann_id: i64,
    pub selected_ann_index: Option<usize>,
    pub selected_ann_content: String,
    pub livestream_codes: Vec<String>,

    // 注入解锁器
    pub unlocker_options: UnlockerOptions,
    pub unlocker_status: Option<InjectionStatus>,
    pub injection_running: bool,
    pub injection_status_text: String,

    // 启动预设与游戏时长统计
    pub presets_initialized: bool,
    pub launch_presets: Vec<crate::launcher::extras::LaunchPreset>,
    pub selected_preset_index: Option<usize>,
    pub new_preset_name: String,
    pub playtime_stats: (u64, u32),
    pub playtime_tracker: crate::launcher::extras::PlaytimeTracker,
    pub playtime_live_secs: u64,
    pub playtime_poll_tick: Instant,
    /// 启动游戏页内标签：0 = 游戏选项，1 = 自定义启动，2 = 注入选项
    pub launch_tab: usize,
    pub launch_args_expanded: bool,
    /// 「自动化任务」展开项（BetterGI 路径）是否展开，默认收起
    pub launch_automation_expanded: bool,
    pub launch_num_drafts: std::collections::HashMap<String, String>,
    pub resin_prompt_open: bool,
    pub launch_delayed: crate::launcher::extras::LaunchDelayedConfig,
    pub delayed_pick_index: Option<usize>,
    /// 游戏远程版本（最新 / 预下载）的获取状态；仅对 `remote_versions_scheme` 指向的服务器有效。
    pub remote_versions: crate::launcher::version::RemoteVersionState,
    pub remote_versions_scheme: Option<crate::launcher::LaunchSchemeKind>,

    // 深渊社区使用率 (HOMA)
    pub community_rates: Vec<crate::community::AvatarRateItem>,
    pub community_rate_mode: usize,
    pub community_loading: bool,

    // 主页仪表盘点播状态与窗口壳状态
    pub home_ann_auto_loaded: bool,
    pub home_calendar_day_offset: i64,
    pub home_ann_tab: usize,
    pub sidebar_expanded: bool,
    pub selected_wiki_data_tab: usize,
    pub endgame_nav_target_tab: Option<usize>,
    pub feedback_report: String,
    pub feedback_export_requested: bool,
    // 反馈中心：FAQ 搜索、客户端信息折叠、功能指南折叠与 Issue 提交表单
    pub feedback_search: String,
    pub feedback_device_id: String,
    pub feedback_info_open: bool,
    pub feedback_guide_open: bool,
    pub feedback_category: usize,
    pub feedback_summary: String,
    pub feedback_desc: String,
    pub feedback_steps: String,
    pub feedback_client_info: Option<crate::feedback::ClientInfo>,
    pub feedback_last_issue: Option<crate::feedback::PreparedIssue>,
    pub feedback_submit_hint: String,
    /// 测试注入：非空时 Issue 报告与日志附件写到该目录而非默认数据目录
    pub feedback_dir_override: Option<std::path::PathBuf>,
    pub launch_count: i64,
    pub theme_needs_reapply: bool,
    pub nav_sel: NavKey,

    // 插件页与插件运行时状态
    pub plugin_list: Vec<crate::plugins::PluginInfo>,
    pub plugin_scan_note: String,
    pub plugin_runtime: crate::plugins::PluginRuntime,
    pub plugin_setting_drafts: HashMap<(String, String), String>,
    pub plugin_debug_inputs: HashMap<String, String>,
    pub plugin_expanded: std::collections::HashSet<String>,

    pub bridge: TaskBridge,
}

impl SnapAnaApp {
    pub fn new(db: Arc<Database>, settings: AppSettings) -> Self {
        crate::geetest::set_custom_url(settings.geetest_custom_url.clone());
        let mut note = config::load_daily_note_cache(&db);
        if let Some(n) = &note {
            let uid = settings.uid_input.trim();
            if !uid.is_empty() && n.uid != uid {
                note = None;
            }
        }
        let unlocker_options = settings.unlocker.clone();
        let plugin_runtime = crate::plugins::PluginRuntime::new(
            crate::plugins::default_plugins_dir(),
            crate::storage::default_data_dir().join("plugin-data"),
        );
        let initial_plugins = plugin_runtime.scan();
        let initial_manual_cookie = settings.cookie.clone();
        let initial_manual_uid = settings.uid_input.clone();
        let initial_playtime = db
            .with_conn(crate::launcher::extras::playtime_stats)
            .unwrap_or((0, 0));
        let initial_delayed_cfg = db
            .with_conn(crate::launcher::extras::load_delayed_config)
            .unwrap_or_default();
        let mut app = Self {
            db,
            settings,
            page: Page::Home,
            gacha_tab: GachaTab::Overview,
            uid_filter: None,
            archives: Vec::new(),
            items: Vec::new(),
            summaries: Vec::new(),
            selected_summary: 0,
            gacha_url_input: String::new(),
            fetch_type_choice: 0,
            is_lazy: true,
            fetch_progress: None,
            fetch_in_flight: false,
            cancel: CancelFlag::default(),
            gacha_search: String::new(),
            gacha_stat_mode: HashMap::new(),
            gacha_fetch_open: false,
            gacha_menu_open: false,
            five_star_filter: 0,
            quality_filter: 0,
            selected_five_row: None,
            note,
            note_loading: false,
            show_cookie: false,
            last_note_auto_fetch: Instant::now(),
            game_running: false,
            last_game_check: Instant::now() - Duration::from_secs(10),
            confirm_clear_data: false,
            confirm_delete_uid: None,
            initial_page_done: false,
            offline_mode: false,
            update_checking: false,
            update_info: None,
            update_status_msg: String::new(),
            update_downloading: false,
            update_progress: (0, None),
            startup_update_checked: false,
            shortcut_dir_override: None,
            pending_launch_game: false,

            endgame_tab: 0,
            endgame_view_tab: 0,
            abyss_report: None,
            abyss_schedules: crate::game_record::current_spiral_abyss_schedules(),
            abyss_records: std::collections::BTreeMap::new(),
            abyss_selected_schedule: 0,
            combat_report: None,
            hard_challenge_report: None,
            ledger_report: None,
            ledger_month: chrono::Local::now()
                .format("%-m")
                .to_string()
                .parse()
                .unwrap_or(12),
            calendar_items: Vec::new(),
            act_calendar: None,
            game_record_loading: false,
            home_calendar_loading: false,
            home_ledger_loading: false,
            home_profile_loading: false,
            home_auto_loaded_for: None,
            home_auto_error: None,

            char_list: Vec::new(),
            char_details: Vec::new(),
            selected_char_index: 0,
            char_loading: false,
            char_search: String::new(),
            char_detail_tab: 0,
            reliquary_score_preset: 0,
            custom_score_subs: [
                "暴击伤害 7.8%".into(),
                "暴击率 3.9%".into(),
                "攻击力% 5.8%".into(),
                "元素充能效率 5.5%".into(),
            ],

            wiki_tab: 0,
            wiki_search: String::new(),
            wiki_selected_index: 0,
            wiki_monster_level: 110,
            achievement_archives: Vec::new(),
            achievement_archive_sel: String::new(),
            achievement_search: String::new(),
            achievement_status_filter: 0,
            achievement_new_name: String::new(),
            achievement_note: String::new(),
            achievement_incomplete_first: false,
            achievement_only_daily: false,
            achievement_import_mode: 0,

            login_tab: 0,
            qr_session: None,
            qr_bitmap: None,
            qr_status_text: String::new(),
            qr_loading: false,
            qr_poll_in_flight: false,
            qr_last_poll: Instant::now(),
            qr_stage: QrStage::Idle,
            qr_generation: 0,
            qr_poll_failures: 0,
            qr_account_name: String::new(),
            cookie_login_loading: false,
            login_attempt_id: 0,
            manual_cookie_input: initial_manual_cookie,
            manual_uid_input: initial_manual_uid,
            manual_hint: String::new(),
            login_uid_options: Vec::new(),
            login_dialog_was_open: false,
            login_manual_dirty: false,
            login_request_tab: None,
            account_epoch: 0,
            cookie_refreshing: None,
            roles_fetch_started: None,
            avatar_fetch_started: None,
            role_avatars_fetch_started: None,
            player_profile: None,

            services_tab: 0,
            sign_in_status: None,
            sign_in_loading: false,
            auto_sign_in_attempted: None,
            announcements: Vec::new(),
            ann_loading: false,
            selected_ann_id: 0,
            selected_ann_index: None,
            selected_ann_content: String::new(),
            livestream_codes: Vec::new(),

            unlocker_options,
            unlocker_status: None,
            injection_running: false,
            injection_status_text: String::new(),

            presets_initialized: false,
            launch_presets: Vec::new(),
            selected_preset_index: None,
            new_preset_name: String::new(),
            playtime_stats: initial_playtime,
            playtime_tracker: crate::launcher::extras::PlaytimeTracker::default(),
            playtime_live_secs: 0,
            playtime_poll_tick: Instant::now(),
            launch_tab: 0,
            launch_args_expanded: true,
            launch_automation_expanded: false,
            launch_num_drafts: std::collections::HashMap::new(),
            resin_prompt_open: false,
            launch_delayed: initial_delayed_cfg,
            delayed_pick_index: None,
            remote_versions: crate::launcher::version::RemoteVersionState::default(),
            remote_versions_scheme: None,
            community_rates: Vec::new(),
            community_rate_mode: 0,
            community_loading: false,

            home_ann_auto_loaded: false,
            home_calendar_day_offset: 0,
            home_ann_tab: 0,
            sidebar_expanded: true,
            selected_wiki_data_tab: 0,
            endgame_nav_target_tab: None,
            feedback_report: String::new(),
            feedback_export_requested: false,
            feedback_search: String::new(),
            feedback_device_id: String::new(),
            feedback_info_open: true,
            feedback_guide_open: true,
            feedback_category: 0,
            feedback_summary: String::new(),
            feedback_desc: String::new(),
            feedback_steps: String::new(),
            feedback_client_info: None,
            feedback_last_issue: None,
            feedback_submit_hint: String::new(),
            feedback_dir_override: None,
            launch_count: 1,
            theme_needs_reapply: false,
            nav_sel: NavKey::Home,

            plugin_list: initial_plugins,
            plugin_scan_note: String::new(),
            plugin_runtime,
            plugin_setting_drafts: HashMap::new(),
            plugin_debug_inputs: HashMap::new(),
            plugin_expanded: std::collections::HashSet::new(),

            bridge: TaskBridge::new(),
        };
        app.reload_archives_and_items();
        app.achievement_archives = app
            .with_db_conn(crate::interchange::list_achievement_archives)
            .unwrap_or_default();
        if let Some(first) = app.achievement_archives.first() {
            app.achievement_archive_sel = first.name.clone();
        }
        // 旧版本只有一份凭据：启动时把当前凭据并入账号列表，保证弹出层与登录状态一致
        app.remember_active_credential();
        app.reload_abyss_cache();
        app.game_running = crate::launcher::is_game_running();
        app
    }

    /// 将一批深渊记录写入内存缓存并更新当前选中期（优先选本次拉取到的当期，否则选最新一期）。
    fn apply_abyss_reports(&mut self, reports: Vec<SpiralAbyssReport>) {
        // 刷新时同时拉取当期（schedule_type=1）与上期（2），优先用接口标记的当期期号，
        // 避免系统时间与游戏排期出现偏差时误选成上期。
        let fetched_current = reports
            .iter()
            .find(|r| r.schedule_type == 1 && r.schedule_id > 0)
            .map(|r| r.schedule_id);
        for r in reports {
            if r.schedule_id > 0 {
                self.abyss_records.insert(r.schedule_id, r);
            }
        }
        let current =
            fetched_current.unwrap_or_else(crate::game_record::current_spiral_abyss_schedule_id);
        let selected = if self.abyss_records.contains_key(&current) {
            current
        } else {
            self.abyss_records
                .keys()
                .next_back()
                .copied()
                .unwrap_or(current)
        };
        self.select_abyss_schedule(selected);
    }

    /// 切换当前查看的深渊期数（只读本地缓存，不触发请求）。
    pub(crate) fn select_abyss_schedule(&mut self, schedule_id: u32) {
        if self.abyss_schedules.is_empty() {
            self.abyss_schedules = crate::game_record::current_spiral_abyss_schedules();
        }
        if self
            .abyss_schedules
            .iter()
            .all(|s| s.schedule_id != schedule_id)
        {
            self.abyss_schedules
                .push(crate::game_record::spiral_abyss_schedule(schedule_id));
            self.abyss_schedules.sort_by_key(|s| s.schedule_id);
        }
        self.abyss_selected_schedule = schedule_id;
        self.abyss_report = self.abyss_records.get(&schedule_id).cloned();
    }

    /// 从本地数据库载入当前 UID 的往期深渊缓存（启动 / 切换账号时调用）。
    pub(crate) fn reload_abyss_cache(&mut self) {
        self.abyss_records.clear();
        let uid = self.settings.uid_input.trim().to_string();
        if !uid.is_empty() {
            if let Ok(reports) = self.db.load_spiral_abyss_reports(&uid) {
                for r in reports {
                    if r.schedule_id > 0 {
                        self.abyss_records.insert(r.schedule_id, r);
                    }
                }
            }
        }
        let current = crate::game_record::current_spiral_abyss_schedule_id();
        let selected = self
            .abyss_records
            .keys()
            .next_back()
            .copied()
            .unwrap_or(current);
        self.select_abyss_schedule(selected);
    }

    pub fn themes(&self) -> (Theme, Theme) {
        let accent = Color::hex(ACCENT_HEX[self.settings.accent_index % ACCENT_HEX.len()]);
        let tune = |base: Theme| base.with_accent(accent).with_radius(8.0);
        let mut lt = tune(Theme::light());
        lt.background = Color::hex(0xf6f6f6);
        lt.surface = Color::hex(0xffffff);
        lt.muted = Color::hex(0xf1f2f4);
        lt.border = Color::hex(0xe6e7eb);
        (lt, tune(Theme::dark()))
    }

    pub fn reload_archives_and_items(&mut self) {
        self.archives = self.db.list_archives().unwrap_or_default();
        if self.uid_filter.is_none() {
            if let Some(first) = self.archives.first() {
                self.uid_filter = Some(first.uid.clone());
            }
        }
        let valid_uid = self
            .uid_filter
            .as_ref()
            .filter(|u| self.archives.iter().any(|a| &a.uid == *u))
            .cloned();
        self.uid_filter = valid_uid;
        self.items = self
            .db
            .load_items(self.uid_filter.as_deref())
            .unwrap_or_default();
        self.summaries = compute_all_summaries(&self.items);
        if self.selected_summary >= self.summaries.len() {
            self.selected_summary = 0;
        }
    }

    /// 当前用于首页账号卡片的 UID（优先设置中的账号 UID，其次本地祈愿档案 UID）。
    pub fn account_uid(&self) -> Option<String> {
        let uid = self.settings.uid_input.trim();
        if !uid.is_empty() {
            Some(uid.to_string())
        } else {
            self.uid_filter.clone().filter(|u| !u.trim().is_empty())
        }
    }

    /// 首页账号数据自动加载键：UID + Cookie 摘要（任一变化时重新拉取）。
    pub fn home_auto_key(&self) -> Option<String> {
        let uid = self.settings.uid_input.trim();
        let cookie = self.settings.cookie.trim();
        if uid.is_empty() || cookie.is_empty() {
            None
        } else {
            Some(format!("{uid}:{:x}", md5::Md5::digest(cookie.as_bytes())))
        }
    }

    /// 触发首页真实数据后台刷新（便笺 / 活动日历 / 札记 / 签到 / 玩家概览），全部静默执行不弹 toast。
    /// 返回 true 表示已发起请求；false 表示未满足账号凭据条件或处于离线模式。
    pub fn trigger_home_fetch(&mut self, waker: cpui::Waker) -> bool {
        if self.offline_mode {
            return false;
        }
        let Ok(acc) = self.build_hoyolab_account() else {
            return false;
        };
        let uid = self.settings.uid_input.trim().to_string();
        let cookie = self.settings.cookie.trim().to_string();
        if uid.is_empty() || cookie.is_empty() {
            return false;
        }
        let month = if (1..=12).contains(&self.ledger_month) {
            self.ledger_month as u32
        } else {
            chrono::Local::now()
                .format("%-m")
                .to_string()
                .parse()
                .unwrap_or(12)
        };
        self.note_loading = true;
        self.sign_in_loading = true;
        self.home_calendar_loading = true;
        self.home_ledger_loading = true;
        self.home_profile_loading = true;
        self.game_record_loading = true;
        self.home_auto_error = None;
        self.bridge
            .start_fetch_note(waker.clone(), uid, cookie, false, true);
        self.bridge
            .start_fetch_calendar(waker.clone(), acc.clone(), true);
        self.bridge
            .start_fetch_ledger(waker.clone(), acc.clone(), month, true);
        self.bridge
            .start_query_sign_in(waker.clone(), acc.clone(), true);
        self.bridge.start_fetch_player_index(waker, acc, true);
        true
    }

    fn record_home_auto_error(&mut self, e: &crate::error::AppError) {
        if self.home_auto_error.is_none() {
            self.home_auto_error = Some(e.to_string());
        }
    }

    /// 离线模式下拦截会发起网络请求的用户操作，并给出统一提示。
    pub fn offline_blocked(&self, ui: &mut Ui<'_>) -> bool {
        if self.offline_mode {
            ui.toast("离线模式下不会请求网络").warning();
            true
        } else {
            false
        }
    }

    /// 进入离线模式：停止后续网络请求，并取消仍在分页抓取的祈愿任务。
    pub fn enter_offline_mode(&mut self) {
        if self.offline_mode {
            return;
        }
        self.offline_mode = true;
        if self.fetch_in_flight {
            self.cancel.cancel();
            self.fetch_in_flight = false;
            self.fetch_progress = None;
        }
    }

    /// 重置联网状态标记，使主页公告、账号数据与更新检查在退出离线后重新自动加载。
    pub fn prepare_reconnect(&mut self) {
        self.offline_mode = false;
        self.home_auto_error = None;
        self.home_ann_auto_loaded = false;
        self.home_auto_loaded_for = None;
        self.startup_update_checked = false;
        self.last_note_auto_fetch = Instant::now();
    }

    /// 退出离线模式并重新连接：重新拉取公告、首页账号数据，并恢复启动更新检查。
    pub fn reconnect_after_offline(&mut self, waker: cpui::Waker) {
        self.prepare_reconnect();
        self.ann_loading = true;
        self.bridge
            .start_fetch_announcements(waker.clone(), "cn_gf01".into(), false);
        if let Some(key) = self.home_auto_key() {
            self.home_auto_loaded_for = Some(key);
            if !self.trigger_home_fetch(waker) {
                self.home_auto_loaded_for = None;
            }
        }
    }

    pub fn save_settings(&mut self) {
        self.settings.unlocker = self.unlocker_options.clone();
        crate::geetest::set_custom_url(self.settings.geetest_custom_url.clone());
        let _ = self.settings.save(&self.db);
    }

    /// 填充全模块演示数据（仅写入当前数据库，演示模式下使用独立临时库）。
    pub fn load_all_demo_data(&mut self) {
        let items = crate::demo::sample_gacha_items("123456789");
        let _ = self.db.upsert_items(&items);
        self.uid_filter = Some("123456789".into());
        self.reload_archives_and_items();
        self.note = Some(crate::demo::sample_daily_note("123456789"));
        let abyss_history = crate::game_record::demo_abyss_history();
        self.apply_abyss_reports(abyss_history);
        self.combat_report = Some(crate::game_record::demo_role_combat());
        self.hard_challenge_report = Some(crate::game_record::demo_hard_challenge());
        self.ledger_report = Some(crate::game_record::demo_ledger());
        self.calendar_items = crate::game_record::demo_calendar();
        self.act_calendar = Some(crate::game_record::demo_act_calendar());
        self.char_details = crate::account::demo_character_details();
        self.char_list = crate::account::demo_characters();
        self.player_profile = Some(crate::account::demo_profile());
        self.home_auto_loaded_for = None;
        self.sign_in_status = Some(crate::signin::demo_sign_in());
        self.announcements = crate::announcement::demo_announcements();
        if let Some(first) = self.announcements.first() {
            self.selected_ann_id = first.id;
            self.selected_ann_content = format!("{}\n\n{}", first.title, first.subtitle);
        }
        let demo_ach = crate::interchange::demo_achievements();
        let _ = self.with_db_conn(|c| {
            crate::interchange::save_achievement_archive(
                c,
                &crate::interchange::AchievementArchive {
                    name: "演示成就".into(),
                    items: demo_ach,
                    updated_at: "2026-12-25 00:00:00".into(),
                },
            )
        });
        self.achievement_archives = self
            .with_db_conn(crate::interchange::list_achievement_archives)
            .unwrap_or_default();
        self.achievement_archive_sel = "演示成就".into();
        self.community_rates = crate::community::demo_rates();
        self.plugin_list = self.plugin_runtime.scan();
    }

    pub fn save_unlocker_options(&mut self) {
        self.settings.unlocker = self.unlocker_options.clone();
        let _ = self.settings.save(&self.db);
    }

    pub fn sync_live_unlocker_config(&self) {
        let opts = self.unlocker_options.clone();
        self.bridge.sync_unlocker_options(move |slot| {
            *slot = opts;
        });
    }

    pub fn with_db_conn<R>(
        &self,
        f: impl FnOnce(&rusqlite::Connection) -> crate::error::AppResult<R>,
    ) -> crate::error::AppResult<R> {
        self.db.with_conn(f)
    }

    pub fn build_hoyolab_account(&self) -> Result<crate::hoyolab::HoyolabAccount, String> {
        crate::hoyolab::HoyolabAccount::new(
            self.settings.uid_input.trim(),
            self.settings.cookie.trim(),
        )
        .map(|acc| acc.with_geetest_custom_url(self.settings.geetest_custom_url.clone()))
        .map_err(|e| e.to_string())
    }

    fn handle_events(&mut self, ui: &mut Ui<'_>) {
        for ev in self.bridge.drain() {
            log_task_event(&ev);
            match ev {
                TaskEvent::FetchProgress(p) => self.fetch_progress = Some(p),
                TaskEvent::FetchDone(res) => {
                    self.fetch_in_flight = false;
                    self.fetch_progress = None;
                    match res {
                        Ok((n, _)) => {
                            self.reload_archives_and_items();
                            ui.toast("祈愿记录更新完成")
                                .description(format!("本次获取 {n} 条记录，已同步到本地 SQLite"))
                                .success();
                        }
                        Err(crate::error::AppError::Cancelled) => {
                            ui.toast("抓取已取消").warning();
                        }
                        Err(e) => {
                            ui.toast("抓取失败")
                                .description(e.to_string())
                                .danger()
                                .duration(Duration::from_secs(10));
                        }
                    }
                }
                TaskEvent::UrlExtracted(res) => match res {
                    Ok(url) => {
                        self.gacha_url_input = url;
                        ui.toast("已从游戏缓存提取祈愿链接").success();
                    }
                    Err(e) => {
                        ui.toast("提取链接失败")
                            .description(e.to_string())
                            .danger()
                            .duration(Duration::from_secs(8));
                    }
                },
                TaskEvent::NoteFetched { epoch, res, quiet } => {
                    if epoch != self.account_epoch {
                        continue;
                    }
                    self.note_loading = false;
                    match res {
                        Ok(note) => {
                            let _ = config::save_daily_note_cache(&self.db, &note);
                            if self.settings.uid_input.trim().is_empty() {
                                self.settings.uid_input = note.uid.clone();
                                self.remember_active_credential();
                                self.save_settings();
                            }
                            self.note = Some(note);
                            if !quiet {
                                ui.toast("实时便笺已更新").success();
                            }
                        }
                        Err(e) => {
                            if quiet {
                                self.record_home_auto_error(&e);
                            } else {
                                ui.toast("实时便笺获取失败")
                                    .description(e.to_string())
                                    .danger()
                                    .duration(Duration::from_secs(10));
                            }
                        }
                    }
                }
                TaskEvent::AutoInjectFailed(msg) => {
                    ui.toast("自动注入未完成")
                        .description(msg)
                        .warning()
                        .duration(Duration::from_secs(12));
                }
                TaskEvent::GameLaunched(res) => match res {
                    Ok(pid) => {
                        ui.toast("游戏已启动")
                            .description(format!("进程 PID: {pid}"))
                            .success();
                        self.game_running = true;
                        self.last_game_check = Instant::now();
                    }
                    Err(e) => {
                        ui.toast("启动失败")
                            .description(e.to_string())
                            .danger()
                            .duration(Duration::from_secs(8));
                    }
                },
                TaskEvent::AutomationDone(outcome) => match outcome {
                    AutomationOutcome::Started => {
                        ui.toast("BetterGI 已启动").primary();
                    }
                    AutomationOutcome::ProtocolNotRegistered => {
                        ui.toast("启动协议尚未注册，请确保 BetterGI 已安装并至少运行一次")
                            .warning();
                    }
                    AutomationOutcome::NoMainWindow => {
                        ui.toast("启动 BetterGI 时遇到问题：未找到游戏主窗口")
                            .danger();
                    }
                    AutomationOutcome::LaunchFailed(e) => {
                        ui.toast("启动 BetterGI 失败").description(e).danger();
                    }
                },
                TaskEvent::UigfImported(res) => match res {
                    Ok((count, version, uids)) => {
                        self.reload_archives_and_items();
                        ui.toast("UIGF 导入成功")
                            .description(format!(
                                "识别 UIGF v{version}，{uids} 个 UID，共导入 {count} 条记录"
                            ))
                            .success()
                            .duration(Duration::from_secs(6));
                    }
                    Err(e) => {
                        ui.toast("UIGF 导入失败")
                            .description(e.to_string())
                            .danger()
                            .duration(Duration::from_secs(10));
                    }
                },
                TaskEvent::UigfExported(res) => match res {
                    Ok(n) => {
                        ui.toast("导出成功")
                            .description(format!("已写出 {n} 条记录"))
                            .success();
                    }
                    Err(e) => {
                        ui.toast("导出失败").description(e.to_string()).danger();
                    }
                },

                TaskEvent::AbyssLoaded { epoch, uid, res } => {
                    if epoch != self.account_epoch {
                        continue;
                    }
                    self.game_record_loading = false;
                    match res {
                        Ok(reports) => {
                            let count = reports.len();
                            for r in &reports {
                                if r.schedule_id > 0 {
                                    if let Err(e) = self.db.save_spiral_abyss_report(&uid, r) {
                                        crate::logger::log_warn(&format!(
                                            "缓存第 {} 期深境螺旋记录失败：{e}",
                                            r.schedule_id
                                        ));
                                    }
                                }
                            }
                            self.apply_abyss_reports(reports);
                            ui.toast("深境螺旋记录已更新")
                                .description(format!("已同步 {count} 期（当期与上期）"))
                                .success();
                        }
                        Err(e) => {
                            ui.toast("深渊查询失败")
                                .description(e.to_string())
                                .danger()
                                .duration(Duration::from_secs(8));
                        }
                    }
                }
                TaskEvent::RoleCombatLoaded(epoch, res) => {
                    if epoch != self.account_epoch {
                        continue;
                    }
                    self.game_record_loading = false;
                    match res {
                        Ok(r) => {
                            self.combat_report = Some(r);
                            ui.toast("幻想真境剧诗记录已更新").success();
                        }
                        Err(e) => {
                            ui.toast("剧诗查询失败")
                                .description(e.to_string())
                                .danger()
                                .duration(Duration::from_secs(8));
                        }
                    }
                }
                TaskEvent::HardChallengeLoaded(epoch, res) => {
                    if epoch != self.account_epoch {
                        continue;
                    }
                    self.game_record_loading = false;
                    match res {
                        Ok(r) => {
                            self.hard_challenge_report = Some(r);
                            ui.toast("幽境危战记录已更新").success();
                        }
                        Err(e) => {
                            ui.toast("危战查询失败")
                                .description(e.to_string())
                                .danger()
                                .duration(Duration::from_secs(8));
                        }
                    }
                }
                TaskEvent::LedgerLoaded { epoch, res, quiet } => {
                    if epoch != self.account_epoch {
                        continue;
                    }
                    self.game_record_loading = false;
                    self.home_ledger_loading = false;
                    match res {
                        Ok(r) => {
                            self.ledger_report = Some(r);
                            if !quiet {
                                ui.toast("旅行者札记已更新").success();
                            }
                        }
                        Err(e) => {
                            if quiet {
                                self.record_home_auto_error(&e);
                            } else {
                                ui.toast("札记查询失败")
                                    .description(e.to_string())
                                    .danger()
                                    .duration(Duration::from_secs(8));
                            }
                        }
                    }
                }
                TaskEvent::CalendarLoaded { epoch, res, quiet } => {
                    if epoch != self.account_epoch {
                        continue;
                    }
                    self.game_record_loading = false;
                    self.home_calendar_loading = false;
                    match res {
                        Ok(data) => {
                            self.calendar_items = data.to_activities();
                            self.act_calendar = Some(data);
                            if !quiet {
                                ui.toast("活动日历已更新").success();
                            }
                        }
                        Err(e) => {
                            if quiet {
                                self.record_home_auto_error(&e);
                            } else {
                                ui.toast("活动日历查询失败")
                                    .description(e.to_string())
                                    .danger();
                            }
                        }
                    }
                }
                TaskEvent::DemoEndgameLoaded {
                    epoch,
                    abyss,
                    combat,
                    hard,
                    ledger,
                    calendar,
                } => {
                    if epoch != self.account_epoch {
                        continue;
                    }
                    self.game_record_loading = false;
                    self.apply_abyss_reports(abyss);
                    self.combat_report = Some(combat);
                    self.hard_challenge_report = Some(hard);
                    self.ledger_report = Some(ledger);
                    self.calendar_items = calendar.to_activities();
                    self.act_calendar = Some(calendar);
                    ui.toast("已载入终局玩法演示数据").success();
                }

                TaskEvent::CharactersLoaded(epoch, res) => {
                    if epoch != self.account_epoch {
                        continue;
                    }
                    self.char_loading = false;
                    match res {
                        Ok((list, details)) => {
                            self.char_list = list;
                            self.char_details = details;
                            self.selected_char_index = 0;
                            let cnt = self.char_details.len();
                            ui.toast("角色面板与圣遗物已加载")
                                .description(format!("已载入 {cnt} 个角色详情"))
                                .success();
                        }
                        Err(e) => {
                            ui.toast("角色数据查询失败")
                                .description(e.to_string())
                                .danger()
                                .duration(Duration::from_secs(8));
                        }
                    }
                }
                TaskEvent::PlayerProfileLoaded { epoch, res, quiet } => {
                    if epoch != self.account_epoch {
                        continue;
                    }
                    self.home_profile_loading = false;
                    match res {
                        Ok(p) => {
                            if !quiet {
                                if p.stats_unavailable {
                                    ui.toast(format_args!("账号 {} 基础信息已加载", p.nickname))
                                        .description(
                                            "米游社战绩接口返回 5003 风控限制，成就/探索统计暂缺；昵称与等级已正常载入。",
                                        )
                                        .warning();
                                } else {
                                    ui.toast(format_args!("账号 {} 信息已加载", p.nickname))
                                        .success();
                                }
                            }
                            self.sync_active_account_avatar(&p.avatar_url, &p.game_avatar_url);
                            self.player_profile = Some(p);
                            self.ensure_active_account_avatar(ui);
                        }
                        Err(e) => {
                            if quiet {
                                self.record_home_auto_error(&e);
                            } else {
                                ui.toast("账号概览查询失败")
                                    .description(e.to_string())
                                    .danger();
                            }
                        }
                    }
                }

                TaskEvent::QrCreated(gen, res) => {
                    if gen != self.qr_generation {
                        continue;
                    }
                    self.qr_loading = false;
                    match res {
                        Ok(s) => {
                            self.qr_bitmap = cpui::Bitmap::from_png(&s.png_bytes).ok();
                            self.qr_session = Some(s);
                            self.qr_stage = QrStage::Waiting;
                            self.qr_status_text = "请使用米游社 App 扫描二维码".into();
                            self.qr_last_poll = Instant::now();
                            self.qr_poll_in_flight = false;
                            self.qr_poll_failures = 0;
                        }
                        Err(e) => {
                            self.qr_stage = QrStage::Failed;
                            self.qr_session = None;
                            self.qr_bitmap = None;
                            self.qr_status_text = format!("获取二维码失败：{e}");
                            ui.toast("扫码登录初始化失败")
                                .description(e.to_string())
                                .danger();
                        }
                    }
                }
                TaskEvent::QrPolled(gen, res) => {
                    if gen != self.qr_generation {
                        continue;
                    }
                    self.qr_poll_in_flight = false;
                    if self.qr_stage != QrStage::Waiting {
                        continue;
                    }
                    match res {
                        Ok(poll) => match poll.status {
                            QrStatus::Init => {
                                self.qr_poll_failures = 0;
                                if !self.qr_status_text.contains("已扫码") {
                                    self.qr_status_text = poll.message;
                                }
                            }
                            QrStatus::Scanned => {
                                self.qr_poll_failures = 0;
                                self.qr_status_text = "已扫码，请在手机上点击「确认登录」".into();
                            }
                            QrStatus::Expired | QrStatus::Cancelled => {
                                self.qr_stage = QrStage::Expired;
                                self.qr_session = None;
                                self.qr_status_text = match poll.status {
                                    QrStatus::Cancelled => {
                                        "已在手机上取消登录，点击二维码或右侧按钮重新生成".into()
                                    }
                                    _ => "二维码已过期，点击二维码或右侧按钮刷新".into(),
                                };
                            }
                            QrStatus::Confirmed | QrStatus::Failed => {
                                let is_oversea =
                                    self.qr_session.as_ref().map_or(false, |s| s.is_oversea);
                                if let Some(acc) = poll.account {
                                    // 留空表示未取到昵称：不覆盖账号列表里已有的昵称
                                    self.qr_account_name = acc.account_name.trim().to_string();
                                    self.qr_session = None;
                                    if acc.has_cookie_token {
                                        self.qr_stage = QrStage::Finalizing;
                                        self.qr_status_text =
                                            "扫码确认成功，正在同步绑定角色与玩家信息…".into();
                                        // 换账号时保留旧账号凭据，并清掉旧账号的 UID 与界面数据；
                                        // 同一账号重新登录则保留 UID，绑定角色查询失败时可回退
                                        let previous = self.stash_active_credential();
                                        let new_id = crate::accounts::account_key(&acc.cookie);
                                        let same_account =
                                            previous.as_deref() == Some(new_id.as_str());
                                        self.manual_cookie_input = acc.cookie.clone();
                                        self.settings.cookie = acc.cookie.clone();
                                        self.adopt_active_credential(previous, same_account);
                                        self.save_settings();
                                        self.bridge.start_qr_finalize(
                                            ui.waker(),
                                            self.qr_generation,
                                            acc.cookie,
                                            is_oversea,
                                            self.settings.uid_input.clone(),
                                        );
                                    } else {
                                        // 仅拿到 stoken，未兑换到 cookie_token：明确告警，不伪装成成功
                                        self.qr_stage = QrStage::Failed;
                                        self.qr_status_text = poll.message.clone();
                                        self.manual_cookie_input = acc.cookie;
                                        ui.toast("未获取到完整 Cookie")
                                            .description(poll.message)
                                            .warning()
                                            .duration(Duration::from_secs(8));
                                    }
                                } else {
                                    self.qr_stage = QrStage::Failed;
                                    self.qr_status_text = poll.message;
                                }
                            }
                        },
                        Err(e) => {
                            // 网络抖动不中断二维码，连续失败 4 次才暂停轮询并提示
                            self.qr_poll_failures = self.qr_poll_failures.saturating_add(1);
                            if self.qr_poll_failures >= 4 {
                                self.qr_stage = QrStage::Failed;
                                self.qr_session = None;
                                self.qr_status_text =
                                    format!("网络连接异常，已暂停扫码状态检查：{e}");
                            }
                        }
                    }
                }
                TaskEvent::QrFinalizeDone {
                    generation,
                    uid,
                    cookie,
                    roles,
                    profile,
                } => {
                    if generation != self.qr_generation || self.qr_stage != QrStage::Finalizing {
                        continue;
                    }
                    if !roles.is_empty() {
                        self.login_uid_options = roles.clone();
                    }
                    if !uid.is_empty() {
                        self.settings.uid_input = uid.clone();
                        self.manual_uid_input = uid.clone();
                    }
                    self.manual_cookie_input = cookie.clone();
                    self.settings.cookie = cookie;
                    self.login_manual_dirty = false;
                    self.remember_active_credential();
                    let account_name = self.qr_account_name.clone();
                    self.set_active_account_details(&account_name, roles);

                    match profile {
                        Ok(p) => {
                            self.sync_active_account_avatar(&p.avatar_url, &p.game_avatar_url);
                            self.player_profile = Some(p.clone());
                            self.ensure_active_account_avatar(ui);
                            self.qr_stage = QrStage::Succeeded;
                            self.qr_status_text = if p.stats_unavailable {
                                format!(
                                    "凭据已获取并填入（{}，UID {uid}）。米游社战绩接口返回 5003 风控限制，成就/探索统计暂缺，昵称与等级已载入；可在浏览器/App 过验证并直连网络后重试。",
                                    p.nickname
                                )
                            } else {
                                format!(
                                    "登录成功！已填入 {} 的账号凭据{}。",
                                    p.nickname,
                                    if self.settings.remember_cookie {
                                        "并保存到本机"
                                    } else {
                                        "（仅本次运行有效，未勾选本机保存）"
                                    }
                                )
                            };
                            self.home_auto_loaded_for = None;
                            self.home_auto_error = None;
                            self.save_settings();
                            self.finish_login_and_close_dialog(ui);
                            ui.toast(format_args!("欢迎，{}", p.nickname)).success();
                        }
                        Err(e) => {
                            self.save_settings();
                            self.qr_stage = if uid.is_empty() {
                                QrStage::Failed
                            } else {
                                QrStage::Succeeded
                            };
                            self.qr_status_text = if uid.is_empty() {
                                format!(
                                    "已取得 Cookie，但自动获取游戏 UID 失败（{e}）。请在「手动填写」中填入 UID 后点击「登录并保存」。"
                                )
                            } else {
                                format!(
                                    "凭据已获取并填入（UID {uid}），但玩家概览查询失败：{e}。可稍后在概览区重试。"
                                )
                            };
                            if !uid.is_empty() {
                                self.home_auto_loaded_for = None;
                                self.home_auto_error = None;
                                // 凭据与 UID 已验证并写入：同样视为登录成功，关闭弹窗并独立补拉头像
                                self.ensure_active_account_avatar(ui);
                                self.finish_login_and_close_dialog(ui);
                            }
                            if uid.is_empty() {
                                self.login_tab = 1;
                                self.manual_hint = self.qr_status_text.clone();
                            }
                            ui.toast("账号初始化未完全成功")
                                .description(self.qr_status_text.clone())
                                .warning()
                                .duration(Duration::from_secs(8));
                        }
                    }
                }
                TaskEvent::CookieLoginChecked {
                    attempt,
                    cookie,
                    uid,
                    roles,
                    profile,
                    warning,
                } => {
                    if attempt != self.login_attempt_id {
                        continue;
                    }
                    self.cookie_login_loading = false;
                    let has_session_token = crate::qrcode_login::cookie_has_session_token(&cookie);
                    let cookie_accepted = profile.is_ok() || has_session_token;

                    if cookie_accepted {
                        // 换账号时保留旧账号凭据，并清掉旧账号的 UID 与界面数据；同一账号重新登录则保留 UID
                        let typed_uid = self.manual_uid_input.trim().to_string();
                        let previous = self.stash_active_credential();
                        let new_id = crate::accounts::account_key(&cookie);
                        let same_account = previous.as_deref() == Some(new_id.as_str());
                        self.settings.cookie = cookie.clone();
                        self.adopt_active_credential(previous, same_account);
                        if !uid.is_empty() {
                            self.settings.uid_input = uid.clone();
                            self.manual_uid_input = uid.clone();
                        } else if !typed_uid.is_empty() {
                            // 未解析出 UID：保留用户手填的草稿以便重试
                            self.manual_uid_input = typed_uid;
                        }
                        if !roles.is_empty() {
                            self.login_uid_options = roles.clone();
                        }
                        self.remember_active_credential();
                        self.set_active_account_details("", roles);
                        self.login_manual_dirty = false;
                        self.home_auto_loaded_for = None;
                        self.home_auto_error = None;
                        self.save_settings();
                    } else {
                        // 校验失败：不覆盖当前已生效的 settings.cookie（不打断正在使用的账号）
                        self.manual_uid_input = self.settings.uid_input.clone();
                    }

                    match profile {
                        Ok(p) => {
                            self.sync_active_account_avatar(&p.avatar_url, &p.game_avatar_url);
                            self.player_profile = Some(p.clone());
                            self.ensure_active_account_avatar(ui);
                            self.finish_login_and_close_dialog(ui);
                            if let Some(w) = warning {
                                self.manual_hint = format!(
                                    "账号 {}（UID {}）已登录，但提示：{}",
                                    p.nickname, p.uid, w
                                );
                                ui.toast("凭据已保存，部分数据查询受限")
                                    .description(w)
                                    .warning()
                                    .duration(Duration::from_secs(8));
                            } else if p.stats_unavailable {
                                self.manual_hint = format!(
                                    "已登录 {}（UID {}），已加载昵称与等级。米游社战绩接口返回 5003 风控限制，成就/探索统计暂缺；可稍后在浏览器/App 过验证并直连网络后重试。",
                                    p.nickname, p.uid
                                );
                                ui.toast(format_args!("基础资料已加载：{}", p.nickname))
                                    .warning();
                            } else {
                                self.manual_hint = format!(
                                    "登录成功！已加载 {}（UID {}）的账号数据。",
                                    p.nickname, p.uid
                                );
                                ui.toast(format_args!("登录成功：{}", p.nickname)).success();
                            }
                        }
                        Err(e) => {
                            if cookie_accepted {
                                self.manual_hint = format!(
                                    "Cookie 已保存，但暂未加载到玩家档案（{e}）。若为角色展柜未公开或刚登录权限延迟，可稍后点「刷新资料」。"
                                );
                                if !self.settings.cookie.trim().is_empty() {
                                    self.home_auto_loaded_for = None;
                                    self.home_auto_error = None;
                                    self.ensure_active_account_avatar(ui);
                                    self.finish_login_and_close_dialog(ui);
                                }
                                ui.toast("Cookie 已保存，档案暂未加载")
                                    .description(e.to_string())
                                    .warning()
                                    .duration(Duration::from_secs(8));
                            } else {
                                self.manual_hint =
                                    format!("Cookie 校验未通过，已保留原登录状态：{e}");
                                ui.toast("Cookie 校验未通过")
                                    .description(e.to_string())
                                    .danger()
                                    .duration(Duration::from_secs(8));
                            }
                        }
                    }
                }

                TaskEvent::CookieRefreshed { id, result } => {
                    // 发起刷新的账号已不是当前账号（期间切换 / 移除过）：丢弃结果
                    if self.cookie_refreshing.as_deref() != Some(id.as_str()) {
                        continue;
                    }
                    self.cookie_refreshing = None;
                    match result {
                        Ok(cookie) => {
                            // 旧 Cookie 发出的请求结果作废
                            self.invalidate_account_data();
                            self.settings.cookie = cookie;
                            self.remember_active_credential();
                            if !self.login_manual_dirty {
                                self.manual_cookie_input = self.settings.cookie.clone();
                            }
                            self.home_auto_loaded_for = None;
                            self.save_settings();
                            ui.toast("刷新 CookieToken 成功").success();
                        }
                        Err(e) => {
                            ui.toast("刷新 CookieToken 失败")
                                .description(e)
                                .warning()
                                .duration(Duration::from_secs(8));
                        }
                    }
                }

                TaskEvent::RolesFetched { id, roles } => {
                    // 只补全当前账号；切换 / 移除账号后迟到的结果作废
                    if roles.is_empty()
                        || self.active_account().map(|a| a.id).as_deref() != Some(id.as_str())
                    {
                        continue;
                    }
                    self.login_uid_options = roles.clone();
                    self.remember_active_credential();
                    self.set_active_account_details("", roles);
                    self.save_settings();
                }

                TaskEvent::AccountAvatarLoaded { id, res } => match res {
                    Ok(url) => {
                        let is_active =
                            self.active_account().map(|a| a.id).as_deref() == Some(id.as_str());
                        let mut changed = false;
                        if let Some(a) = self.settings.accounts.iter_mut().find(|a| a.id == id) {
                            if !url.trim().is_empty() && a.avatar_url != url {
                                a.avatar_url = url.clone();
                                changed = true;
                            }
                        }
                        if is_active {
                            if let Some(p) = self.player_profile.as_mut() {
                                if p.avatar_url.trim().is_empty() {
                                    p.avatar_url = url.clone();
                                }
                            }
                        }
                        if changed {
                            self.save_settings();
                        }
                    }
                    Err(e) => {
                        crate::logger::log_warn(&format!("账号 {id} 社区头像查询失败：{e}"));
                    }
                },

                TaskEvent::RoleAvatarsLoaded { id, avatars } => {
                    if avatars.is_empty() {
                        continue;
                    }
                    let mut changed = false;
                    if let Some(a) = self.settings.accounts.iter_mut().find(|a| a.id == id) {
                        for (uid, url) in avatars {
                            if let Some(role) = a.roles.iter_mut().find(|r| r.game_uid == uid) {
                                if !url.trim().is_empty() && role.avatar_url != url {
                                    role.avatar_url = url;
                                    changed = true;
                                }
                            }
                        }
                    }
                    if changed {
                        self.save_settings();
                    }
                }

                TaskEvent::SignInQueried { epoch, res, quiet } => {
                    if epoch != self.account_epoch {
                        continue;
                    }
                    self.sign_in_loading = false;
                    match res {
                        Ok(s) => {
                            self.sign_in_status = Some(s);
                            if !quiet {
                                ui.toast("签到状态已更新").success();
                            }
                        }
                        Err(e) => {
                            if quiet {
                                self.record_home_auto_error(&e);
                            } else {
                                ui.toast("签到状态查询失败")
                                    .description(e.to_string())
                                    .danger();
                            }
                        }
                    }
                }
                TaskEvent::SignInPerformed { epoch, res, auto } => {
                    if epoch != self.account_epoch {
                        continue;
                    }
                    self.sign_in_loading = false;
                    match res {
                        Ok((s, msg)) => {
                            self.sign_in_status = Some(s);
                            if auto {
                                // 自动签到当日已领时静默，避免每次启动都弹提示
                                if !msg.contains("无需重复") {
                                    ui.toast("自动签到").description(msg).success();
                                }
                            } else {
                                ui.toast("签到结果").description(msg).success();
                            }
                        }
                        Err(e) => {
                            let title = if auto {
                                "自动签到未完成"
                            } else {
                                "签到未完成"
                            };
                            ui.toast(title)
                                .description(e.to_string())
                                .warning()
                                .duration(Duration::from_secs(10));
                        }
                    }
                }
                TaskEvent::AnnouncementsLoaded(res) => {
                    self.ann_loading = false;
                    match res {
                        Ok(items) => {
                            if let Some(first) = items.first() {
                                if self.selected_ann_id == 0 {
                                    self.selected_ann_id = first.id;
                                    self.selected_ann_index = Some(0);
                                }
                            }
                            self.announcements = items;
                            if !self.offline_mode
                                && self.selected_ann_id != 0
                                && self.selected_ann_content.is_empty()
                            {
                                self.bridge.start_fetch_ann_content(
                                    ui.waker(),
                                    self.selected_ann_id,
                                    "cn_gf01".into(),
                                    false,
                                );
                            }
                            ui.toast("官方公告列表已刷新").success();
                        }
                        Err(e) => {
                            ui.toast("公告拉取失败").description(e.to_string()).danger();
                        }
                    }
                }
                TaskEvent::AnnContentLoaded(res) => match res {
                    Ok((id, text)) => {
                        if id == self.selected_ann_id {
                            self.selected_ann_content = text;
                        }
                    }
                    Err(e) => {
                        self.selected_ann_content = format!("公告正文加载失败：{e}");
                    }
                },
                TaskEvent::LivestreamCodesLoaded(res) => match res {
                    Ok(codes) => {
                        self.livestream_codes = codes;
                        if self.livestream_codes.is_empty() {
                            ui.toast("当前暂无进行中的前瞻直播兑换码").warning();
                        }
                    }
                    Err(e) => {
                        ui.toast("直播码查询失败")
                            .description(e.to_string())
                            .warning();
                    }
                },

                TaskEvent::RatesLoaded(res) => {
                    self.community_loading = false;
                    match res {
                        Ok(items) => {
                            self.community_rates = items;
                            ui.toast("社区使用率数据已更新").success();
                        }
                        Err(e) => {
                            ui.toast("社区统计查询失败")
                                .description(e.to_string())
                                .warning();
                        }
                    }
                }
                TaskEvent::OverviewLoaded(_) => {}

                TaskEvent::RemoteVersionsLoaded {
                    scheme,
                    manual,
                    res,
                } => {
                    if scheme == self.settings.launch.scheme {
                        match res {
                            Ok(v) => {
                                let local = self.installed_version();
                                let latest = v.latest.clone().unwrap_or_else(|| "未知".into());
                                self.remote_versions =
                                    crate::launcher::version::RemoteVersionState::Loaded(v);
                                if manual {
                                    ui.toast("已刷新版本信息")
                                        .description(format!(
                                            "本地 {} · 最新 {latest}",
                                            local.as_deref().unwrap_or("未知")
                                        ))
                                        .success();
                                }
                            }
                            Err(e) => {
                                self.remote_versions =
                                    crate::launcher::version::RemoteVersionState::Failed(
                                        e.to_string(),
                                    );
                                if manual {
                                    ui.toast("获取远程版本失败")
                                        .description(e.to_string())
                                        .warning();
                                }
                            }
                        }
                    }
                    // 服务器已切换时结果属于旧服务器，丢弃（界面状态由新请求接管）
                }

                TaskEvent::InjectionStarted(res) => match res {
                    Ok(msg) => {
                        self.injection_running = true;
                        self.injection_status_text = msg;
                        ui.toast("游戏注入成功")
                            .description(&self.injection_status_text)
                            .success();
                    }
                    Err(e) => {
                        self.injection_running = false;
                        self.injection_status_text = format!("注入失败：{e}");
                        ui.toast("注入失败")
                            .description(e.to_string())
                            .danger()
                            .duration(Duration::from_secs(12));
                    }
                },
                TaskEvent::UpdateCheckDone { manual, result } => {
                    self.update_checking = false;
                    match result {
                        Ok(Some(info)) => {
                            self.update_status_msg = format!(
                                "发现新版本 v{}（当前 v{}）",
                                info.version, info.current_version
                            );
                            self.update_info = Some(info);
                            ui.toast("发现新版本")
                                .description(self.update_status_msg.clone())
                                .primary()
                                .duration(Duration::from_secs(8));
                        }
                        Ok(None) => {
                            self.update_info = None;
                            self.update_status_msg = "当前已是最新版本".into();
                            if manual {
                                ui.toast("已是最新版本")
                                    .description(format!("当前版本 v{}", crate::VERSION))
                                    .success();
                            }
                        }
                        Err(e) => {
                            self.update_status_msg = format!("检查更新失败：{e}");
                            if manual {
                                ui.toast("检查更新失败")
                                    .description(e.to_string())
                                    .warning()
                                    .duration(Duration::from_secs(8));
                            }
                        }
                    }
                }
                TaskEvent::UpdateDownloadProgress(downloaded, total) => {
                    self.update_progress = (downloaded, total);
                }
                TaskEvent::UpdateInstallFailed(msg) => {
                    self.update_downloading = false;
                    self.update_status_msg = format!("更新未完成：{msg}");
                    ui.toast("自动更新未完成")
                        .description(msg)
                        .danger()
                        .duration(Duration::from_secs(10));
                }
                TaskEvent::YaeCaptureDone(res) => match res {
                    Ok(msg) => {
                        self.achievement_note = msg.clone();
                        ui.toast("Yae 抓包完成")
                            .description(msg)
                            .success()
                            .duration(Duration::from_secs(8));
                    }
                    Err(e) => {
                        self.achievement_note = format!("Yae 抓包未完成：{e}");
                        ui.toast("Yae 抓包未完成")
                            .description(e.to_string())
                            .warning()
                            .duration(Duration::from_secs(10));
                    }
                },
            }
        }

        let plugin_events = self.plugin_runtime.drain_events();
        if !plugin_events.is_empty() {
            let mut state_changed = false;
            for ev in plugin_events {
                match ev {
                    crate::plugins::PluginEvent::StateChanged { .. } => state_changed = true,
                    crate::plugins::PluginEvent::Toast {
                        title,
                        description,
                        kind,
                    } => show_plugin_toast(ui, title, description, &kind),
                }
            }
            if state_changed {
                self.plugin_runtime.overlay(&mut self.plugin_list);
            }
        }
    }

    /// 启动时/每天自动签到：开关开启且已登录联网时，同一账号每天自动尝试一次。
    pub fn maybe_auto_sign_in(&mut self, ui: &mut Ui<'_>) {
        if !self.settings.auto_sign_in || self.offline_mode {
            return;
        }
        let uid = self.settings.uid_input.trim().to_string();
        if uid.is_empty() || self.settings.cookie.trim().is_empty() {
            return;
        }
        // 应用常驻跨天时也保持周期性刷新，次日能自动触发
        ui.request_repaint_after(Duration::from_secs(60));
        if self.sign_in_loading {
            return;
        }
        let today = chrono::Local::now().format("%Y-%m-%d").to_string();
        if self.auto_sign_in_attempted.as_ref() == Some(&(today.clone(), uid.clone())) {
            return;
        }
        let Ok(acc) = self.build_hoyolab_account() else {
            return;
        };
        self.auto_sign_in_attempted = Some((today, uid));
        self.sign_in_loading = true;
        self.bridge.start_perform_sign_in(ui.waker(), acc, true);
    }

    fn run_periodic(&mut self, ui: &mut Ui<'_>) {
        self.plugin_runtime.update_context(
            self.offline_mode,
            self.game_running,
            self.settings.uid_input.trim(),
            self.settings.launch.game_exe_path.trim(),
        );
        if self.plugin_runtime.has_busy() {
            ui.request_repaint_after(Duration::from_millis(250));
        }
        // 自动注入监控由独立后台线程驱动（窗口最小化时 UI 帧不渲染也能工作），这里同步最新配置并确保线程已启动
        self.bridge.sync_auto_inject(
            &self.settings.launch,
            &self.unlocker_options,
            Some(ui.waker()),
        );
        if !self.offline_mode && !self.startup_update_checked {
            self.startup_update_checked = true;
            if self.settings.auto_check_update {
                self.update_checking = true;
                self.bridge.start_check_update(ui.waker(), false);
            }
        }
        if self.update_downloading {
            ui.request_repaint_after(Duration::from_millis(250));
        }
        if self.fetch_in_flight
            || self.note_loading
            || self.game_record_loading
            || self.char_loading
            || self.sign_in_loading
            || self.home_calendar_loading
            || self.home_ledger_loading
            || self.home_profile_loading
        {
            ui.request_repaint_after(Duration::from_millis(300));
        }
        if self.bridge.current_injection_status().is_some() {
            self.unlocker_status = self.bridge.current_injection_status();
            ui.request_repaint_after(Duration::from_millis(600));
        }
        if self.last_game_check.elapsed() >= Duration::from_secs(5) {
            self.game_running = crate::launcher::is_game_running();
            self.last_game_check = Instant::now();
            if let Some(secs) = self.playtime_tracker.on_running_change(self.game_running) {
                let _ = self
                    .db
                    .with_conn(|c| crate::launcher::extras::record_playtime_session(c, secs));
                self.playtime_stats = self
                    .db
                    .with_conn(crate::launcher::extras::playtime_stats)
                    .unwrap_or((0, 0));
            }
        }
        if self.playtime_tracker.current_session_secs().is_some() {
            self.playtime_live_secs = self.playtime_tracker.current_session_secs().unwrap_or(0);
            ui.request_repaint_after(Duration::from_secs(1));
        }
        if !self.offline_mode
            && self.settings.auto_refresh_note
            && !self.note_loading
            && !self.settings.cookie.trim().is_empty()
            && !self.settings.uid_input.trim().is_empty()
        {
            ui.request_repaint_after(Duration::from_secs(5));
            if self.last_note_auto_fetch.elapsed()
                >= Duration::from_secs(self.settings.auto_refresh_note_secs.max(60))
            {
                self.last_note_auto_fetch = Instant::now();
                self.note_loading = true;
                self.bridge.start_fetch_note(
                    ui.waker(),
                    self.settings.uid_input.trim().to_string(),
                    self.settings.cookie.trim().to_string(),
                    false,
                    true,
                );
            }
        }
        self.maybe_auto_sign_in(ui);
    }

    fn render_sidebar(&mut self, ui: &mut Ui<'_>) {
        // 同步导航高亮与实际当前页面一致（卡片内部点击跳转时侧边栏高亮跟随更新）
        if let Some(k) = NavKey::from_page(self.page, self.endgame_tab, self.wiki_tab) {
            self.nav_sel = k;
        }

        let surface = ui.theme().surface;
        let border_c = ui.theme().border;
        let w = if self.sidebar_expanded { 206.0 } else { 56.0 };

        ui.column()
            .w(w)
            .h_fill()
            .p(8)
            .gap(2)
            .bg(surface)
            .border(1, border_c)
            .children(|ui| {
                // 将 sidebar_item 的 V 临时绑定到局部 nav_sel，点击后再应用回 self.page/endgame_tab/wiki_tab
                let mut sel = self.nav_sel;

                // 导航项区域可纵向滚动并占满剩余高度；底部用户卡片与「设置」固定在窗口内，
                // 避免窗口变矮或系统文本放大时底部入口被推出可视区域。
                scroll_gutter(ui).w_fill().h_fill().gap(2).children(|ui| {
                    if self.sidebar_expanded {
                        ui.sidebar_item(&mut sel, NavKey::Home, "主页")
                            .icon(assets::icon_source("nav:home"));
                        ui.sidebar_item(&mut sel, NavKey::Feedback, "反馈中心")
                            .icon(assets::icon_source("nav:feedback"));
                        ui.sidebar_item(&mut sel, NavKey::Plugin, "插件管理")
                            .icon(assets::icon_source("nav:plugin"));

                        ui.sidebar_label("工具");
                        ui.sidebar_item(&mut sel, NavKey::Launch, "启动游戏")
                            .icon(assets::icon_source("nav:launch"));
                        ui.sidebar_item(&mut sel, NavKey::Gacha, "祈愿记录")
                            .icon(assets::icon_source("nav:gacha"));
                        ui.sidebar_item(&mut sel, NavKey::Achievements, "成就管理")
                            .icon(assets::icon_source("nav:achievement"));
                        ui.sidebar_item(&mut sel, NavKey::DailyNote, "实时便笺")
                            .icon(assets::icon_source("nav:dailynote"));
                        ui.sidebar_item(&mut sel, NavKey::Avatars, "我的角色")
                            .icon(assets::icon_source("nav:avatar"));

                        ui.sidebar_label("周期");
                        ui.sidebar_item(&mut sel, NavKey::Abyss, "深境螺旋")
                            .icon(assets::icon_source("nav:abyss"));
                        ui.sidebar_item(&mut sel, NavKey::RoleCombat, "幻想真境剧诗")
                            .icon(assets::icon_source("nav:role_combat"));
                        ui.sidebar_item(&mut sel, NavKey::HardChallenge, "幽境危战")
                            .icon(assets::icon_source("nav:hard_challenge"));

                        ui.sidebar_label("数据");
                        ui.sidebar_item(&mut sel, NavKey::WikiAvatar, "角色资料")
                            .icon(assets::icon_source("nav:wiki_avatar"));
                        ui.sidebar_item(&mut sel, NavKey::WikiWeapon, "武器资料")
                            .icon(assets::icon_source("nav:wiki_weapon"));
                        ui.sidebar_item(&mut sel, NavKey::WikiMonster, "怪物资料")
                            .icon(assets::icon_source("nav:wiki_monster"));
                    } else {
                        for (k, key_s, label_s) in [
                            (NavKey::Home, "nav:home", "主页"),
                            (NavKey::Launch, "nav:launch", "启动游戏"),
                            (NavKey::Gacha, "nav:gacha", "祈愿记录"),
                            (NavKey::Achievements, "nav:achievement", "成就管理"),
                            (NavKey::DailyNote, "nav:dailynote", "实时便笺"),
                            (NavKey::Avatars, "nav:avatar", "我的角色"),
                            (NavKey::Abyss, "nav:abyss", "深境螺旋"),
                        ] {
                            ui.sidebar_item(&mut sel, k, label_s)
                                .icon(assets::icon_source(key_s));
                        }
                    }
                });

                // 原版 PaneFooter：当前用户卡片 + 设置入口
                if self.sidebar_expanded {
                    let has_credentials = self.home_auto_key().is_some();
                    // 未登录（无 UID/Cookie）时不展示缓存资料；离线/演示模式保留已载入的演示档案
                    let profile = self.player_profile.as_ref().filter(|p| {
                        !p.nickname.is_empty() && (has_credentials || self.offline_mode)
                    });
                    let show_profile = profile.is_some();
                    // 扫码已确认或手动登录校验中：凭据已写入、UID 与资料尚未就绪
                    let login_busy =
                        self.qr_stage == QrStage::Finalizing || self.cookie_login_loading;
                    // 玩家概览尚未返回或未带社区头像时，用账号列表里已缓存的米游社头像兜底
                    let account_avatar = self
                        .active_account()
                        .map(|a| a.avatar_url)
                        .unwrap_or_default();
                    let (nickname, subtitle, avatar_url, game_avatar_url) = match profile {
                        Some(p) => (
                            p.nickname.clone(),
                            format!(
                                "{} | Lv.{}",
                                page_home::server_display_name(&p.uid),
                                p.level
                            ),
                            if p.avatar_url.trim().is_empty() {
                                account_avatar.clone()
                            } else {
                                p.avatar_url.clone()
                            },
                            p.game_avatar_url.clone(),
                        ),
                        None if login_busy => (
                            "正在登录…".to_string(),
                            "同步中".to_string(),
                            account_avatar.clone(),
                            String::new(),
                        ),
                        None if has_credentials => {
                            if self.home_profile_loading {
                                (
                                    "正在加载…".to_string(),
                                    "同步中".to_string(),
                                    account_avatar.clone(),
                                    String::new(),
                                )
                            } else {
                                (
                                    "已登录".to_string(),
                                    "点击查看账号信息".to_string(),
                                    account_avatar.clone(),
                                    String::new(),
                                )
                            }
                        }
                        None => (
                            "未登录".to_string(),
                            "点击登录米游社".to_string(),
                            String::new(),
                            String::new(),
                        ),
                    };
                    let user_card = ui
                        .row()
                        .w_fill()
                        .px(4)
                        .py(6)
                        .gap(8)
                        .items_center()
                        .children_with_response(|ui| {
                            assets::user_avatar(
                                ui,
                                &avatar_url,
                                &game_avatar_url,
                                show_profile,
                                self.offline_mode,
                            );
                            ui.column().w_fill().min_w(0).gap(1).children(|ui| {
                                ui.text(nickname)
                                    .text_sm()
                                    .font_medium()
                                    .w_fill()
                                    .truncate();
                                ui.text(subtitle)
                                    .text_size(11.0)
                                    .muted()
                                    .w_fill()
                                    .truncate();
                            });
                            ui.text("›").text_sm().muted();
                        })
                        .1;
                    // 点击头像打开账号弹出层：登录方式、角色与用户列表、刷新 Cookie
                    self.render_account_popover(ui, &user_card);
                }

                ui.sidebar_item(
                    &mut sel,
                    NavKey::Settings,
                    if self.sidebar_expanded { "设置" } else { " " },
                )
                .icon(IconName::Settings);
                if sel != self.nav_sel {
                    sel.apply_to(self);
                }
            });
        let _ = IconName::Settings;
    }

    pub fn refresh_plugins_from_disk(&mut self) {
        self.plugin_list = self.plugin_runtime.scan();
    }

    /// 正常桌面模式启动时恢复所有已启用插件（后台执行，不阻塞首屏）。
    pub fn start_enabled_plugins(&self) {
        self.plugin_runtime.reconcile(&self.plugin_list);
    }

    fn render_plugins_page(&mut self, ui: &mut Ui<'_>) {
        let root = crate::plugins::default_plugins_dir();
        let mut do_install = false;
        let mut do_refresh = false;
        let mut do_open_dir = false;
        let mut show_abi_help = false;
        let mut open_docs_url = false;

        let mut toggle_plugin: Option<(crate::plugins::PluginInfo, bool)> = None;
        let mut restart_plugin: Option<crate::plugins::PluginInfo> = None;
        let mut expand_plugin: Option<String> = None;
        let mut run_command: Option<(crate::plugins::PluginInfo, String)> = None;
        let mut send_raw: Option<(crate::plugins::PluginInfo, String)> = None;
        let mut open_data_dir: Option<std::path::PathBuf> = None;
        let mut setting_values: Vec<(crate::plugins::PluginInfo, String, serde_json::Value)> =
            Vec::new();
        let mut setting_texts: Vec<(
            crate::plugins::PluginInfo,
            crate::plugins::PluginSetting,
            String,
        )> = Vec::new();

        let expanded_set = self.plugin_expanded.clone();
        let plugin_setting_drafts = &mut self.plugin_setting_drafts;
        let plugin_debug_inputs = &mut self.plugin_debug_inputs;
        let plugins_snapshot = self.plugin_list.clone();

        scroll_gutter(ui).fill().p(16).gap(14).children(|ui| {
            // 工具栏
            ui.card().w_fill().children(|ui| {
                ui.row().w_fill().items_center().gap(8).children(|ui| {
                    if ui
                        .button("安装插件")
                        .primary()
                        .icon(IconName::Plus)
                        .clicked()
                    {
                        do_install = true;
                    }
                    if ui
                        .button("刷新")
                        .outline()
                        .icon(IconName::Refresh)
                        .clicked()
                    {
                        do_refresh = true;
                    }
                    if ui
                        .button("打开插件目录")
                        .outline()
                        .icon(IconName::FolderOpen)
                        .clicked()
                    {
                        do_open_dir = true;
                    }
                    if ui
                        .button("开发指南与接口")
                        .outline()
                        .icon(IconName::Info)
                        .clicked()
                    {
                        show_abi_help = true;
                    }
                });
                let running_count = plugins_snapshot.iter().filter(|p| p.running).count();
                let mut summary = format!(
                    "共 {} 个插件 · 运行中 {running_count} 个",
                    plugins_snapshot.len()
                );
                if !self.plugin_scan_note.is_empty() {
                    summary.push_str(&format!(" · {}", self.plugin_scan_note));
                }
                ui.text(summary).text_sm().muted().w_fill();
            });

            if plugins_snapshot.is_empty() {
                ui.card().w_fill().children(|ui| {
                    ui.empty("暂无插件").icon(IconName::Modules).description(
                        "点击“安装插件”选择插件文件夹；启用后插件会在后台自动加载运行",
                    );
                });
            }

            for p in plugins_snapshot.iter() {
                let id = p.manifest.id.clone();
                let is_expanded = expanded_set.contains(&id);
                let manifest = &p.manifest;
                let settings_cfg = self.plugin_runtime.get_config(p);
                let plugin_data_dir = self.plugin_runtime.plugin_data_dir(&id);

                ui.card().w_fill().children(|ui| {
                    ui.row()
                        .w_fill()
                        .justify_between()
                        .items_center()
                        .children(|ui| {
                            ui.column().gap(4).w_fill().children(|ui| {
                                ui.row().gap(8).items_center().children(|ui| {
                                    ui.text(&manifest.name).font_semibold();
                                    ui.badge(format!("v{}", manifest.version));
                                    if p.running {
                                        ui.badge("运行中");
                                    } else if p.busy {
                                        ui.badge("处理中…");
                                    } else if p.enabled {
                                        ui.badge("已启用 · 未运行");
                                    } else {
                                        ui.badge("已停用");
                                    }
                                    if !p.has_manifest {
                                        ui.badge("自动识别");
                                    }
                                });
                                let mut meta = Vec::new();
                                if !manifest.author.is_empty() {
                                    meta.push(format!("作者：{}", manifest.author));
                                }
                                if !manifest.description.is_empty() {
                                    meta.push(manifest.description.clone());
                                }
                                if !meta.is_empty() {
                                    ui.text(meta.join(" · ")).text_sm().muted().w_fill();
                                }
                                ui.text(format!("状态：{}", p.status_message))
                                    .text_sm()
                                    .muted()
                                    .w_fill();
                                if !p.last_error.is_empty() {
                                    ui.badge("最近错误");
                                    ui.text(&p.last_error).text_sm().w_fill();
                                }
                            });

                            ui.column().gap(6).children(|ui| {
                                let mut en = p.enabled;
                                if ui
                                    .switch(&mut en, format!("启用 {}", manifest.name))
                                    .changed()
                                {
                                    toggle_plugin = Some((p.clone(), en));
                                }
                                ui.row().gap(6).children(|ui| {
                                    if p.enabled
                                        && ui
                                            .button(if p.running {
                                                "重启插件"
                                            } else {
                                                "重试启动"
                                            })
                                            .small()
                                            .outline()
                                            .disabled(p.busy)
                                            .clicked()
                                    {
                                        restart_plugin = Some(p.clone());
                                    }
                                    if ui
                                        .button(if is_expanded {
                                            "收起详情"
                                        } else {
                                            "详情与命令"
                                        })
                                        .small()
                                        .outline()
                                        .clicked()
                                    {
                                        expand_plugin = Some(id.clone());
                                    }
                                });
                            });
                        });

                    if is_expanded {
                        ui.column().gap(8).mt(10).w_fill().children(|ui| {
                            if let Some(lib) = &p.library_path {
                                ui.text(format!("入口库：{}", lib.display()))
                                    .text_sm()
                                    .mono()
                                    .muted()
                                    .w_fill();
                            } else {
                                ui.text("入口动态库不可用，请检查 manifest.entry 或目录内 DLL")
                                    .text_sm()
                                    .w_fill();
                            }

                            let perms = manifest.effective_permissions();
                            ui.text(format!(
                                "宿主权限：{}",
                                if perms.is_empty() {
                                    "无".into()
                                } else {
                                    perms.join(", ")
                                }
                            ))
                            .text_sm()
                            .muted()
                            .w_fill();

                            // 命令贡献点按钮
                            if !manifest.contributes.commands.is_empty() {
                                ui.text("插件命令").font_medium();
                                ui.row().gap(8).w_fill().children(|ui| {
                                    for cmd in &manifest.contributes.commands {
                                        let label = if cmd.title.is_empty() {
                                            cmd.id.clone()
                                        } else {
                                            cmd.title.clone()
                                        };
                                        let mut btn = ui
                                            .button(label)
                                            .outline()
                                            .small()
                                            .disabled(!p.enabled || p.library_path.is_none());
                                        if !cmd.description.is_empty() {
                                            btn = btn.tooltip(&cmd.description);
                                        }
                                        if btn.clicked() {
                                            run_command = Some((p.clone(), cmd.id.clone()));
                                        }
                                    }
                                });
                            }

                            // 声明式设置表单
                            if !manifest.contributes.settings.is_empty() {
                                ui.text("插件设置（自动保存并通知插件）")
                                    .font_medium()
                                    .mt(4);
                                for field in &manifest.contributes.settings {
                                    let label = if field.label.is_empty() {
                                        field.key.clone()
                                    } else {
                                        field.label.clone()
                                    };
                                    let cur_val = settings_cfg.get(&field.key);
                                    ui.row().items_center().gap(12).w_fill().children(|ui| {
                                        ui.column().gap(2).w(260).children(|ui| {
                                            ui.text(&label).text_sm();
                                            if !field.description.is_empty() {
                                                ui.text(&field.description).text_size(11.0).muted();
                                            }
                                        });
                                        match field.kind.as_str() {
                                            "boolean" => {
                                                let mut on = cur_val
                                                    .and_then(serde_json::Value::as_bool)
                                                    .unwrap_or(false);
                                                if ui
                                                    .switch(&mut on, format!("设置开关 {label}"))
                                                    .changed()
                                                {
                                                    setting_values.push((
                                                        p.clone(),
                                                        field.key.clone(),
                                                        serde_json::Value::Bool(on),
                                                    ));
                                                }
                                            }
                                            "select" => {
                                                let default_str = field
                                                    .options
                                                    .first()
                                                    .cloned()
                                                    .unwrap_or_default();
                                                let mut cur = cur_val
                                                    .and_then(serde_json::Value::as_str)
                                                    .unwrap_or(&default_str)
                                                    .to_string();
                                                let options: Vec<(String, String)> = field
                                                    .options
                                                    .iter()
                                                    .map(|s| (s.clone(), s.clone()))
                                                    .collect();
                                                if !options.is_empty()
                                                    && ui
                                                        .select(&mut cur, &options)
                                                        .small()
                                                        .w(240)
                                                        .changed()
                                                {
                                                    setting_values.push((
                                                        p.clone(),
                                                        field.key.clone(),
                                                        serde_json::Value::String(cur),
                                                    ));
                                                }
                                            }
                                            _ => {
                                                let draft_key = (id.clone(), field.key.clone());
                                                let initial = cur_val
                                                    .map(|v| match v {
                                                        serde_json::Value::String(s) => s.clone(),
                                                        other => other.to_string(),
                                                    })
                                                    .unwrap_or_default();
                                                let draft = plugin_setting_drafts
                                                    .entry(draft_key)
                                                    .or_insert(initial);
                                                let resp = ui
                                                    .text_input(draft)
                                                    .small()
                                                    .w(240)
                                                    .placeholder("按 Enter 或失焦保存")
                                                    .response();
                                                if resp.submitted() || resp.lost_focus() {
                                                    setting_texts.push((
                                                        p.clone(),
                                                        field.clone(),
                                                        draft.clone(),
                                                    ));
                                                }
                                            }
                                        }
                                    });
                                }
                            }

                            // 最近输出与最近日志
                            if !p.last_result.is_empty() {
                                ui.text("最近输出").font_medium().mt(4);
                                ui.text(&p.last_result).text_sm().mono().w_fill();
                            }
                            if !p.recent_logs.is_empty() {
                                ui.text("插件最近日志").font_medium().mt(4);
                                let joined = p.recent_logs.join("\n");
                                ui.text(joined).text_sm().mono().muted().w_fill();
                            }

                            // 开发者直接调用 invoke 的调试框
                            ui.text("开发调试 · invoke 原始 JSON 请求")
                                .font_medium()
                                .mt(4);
                            ui.row().gap(8).w_fill().items_center().children(|ui| {
                                let input =
                                    plugin_debug_inputs.entry(id.clone()).or_insert_with(|| {
                                        "{\"type\":\"command\",\"command\":\"ping\"}".to_string()
                                    });
                                let raw_text = input.clone();
                                ui.text_input(input).mono().small().w_fill();
                                if ui
                                    .button("发送 invoke")
                                    .primary()
                                    .small()
                                    .disabled(!p.enabled)
                                    .clicked()
                                {
                                    send_raw = Some((p.clone(), raw_text));
                                }
                            });

                            ui.row().gap(8).items_center().children(|ui| {
                                if ui.button("打开插件数据目录").outline().small().clicked()
                                {
                                    open_data_dir = Some(plugin_data_dir.clone());
                                }
                                ui.text("config.json 与 kv.json 保存在这里")
                                    .text_sm()
                                    .muted();
                            });
                        });
                    }
                });
            }
        });

        // ABI 说明弹窗（每次帧渲染声明，仅在 open_dialog 后可见）
        ui.dialog("plugin-abi-help")
            .title("Snap.Ana 原生插件接口速览")
            .children(|ui| {
                ui.text(crate::plugins::plugin_abi_help_text())
                    .text_sm()
                    .w_fill();
                ui.row().gap(8).mt(10).children(|ui| {
                    if ui.button("打开完整开发文档").primary().clicked() {
                        open_docs_url = true;
                    }
                    if ui.button("关闭").outline().clicked() {
                        ui.close_dialog("plugin-abi-help");
                    }
                });
            });

        // 处理交互动作（离开 UI 闭包后安全修改 self 与启动后台任务）
        if let Some(id) = expand_plugin {
            if !self.plugin_expanded.insert(id.clone()) {
                self.plugin_expanded.remove(&id);
            }
        }
        if show_abi_help {
            ui.open_dialog("plugin-abi-help");
        }
        if open_docs_url {
            let url = "https://github.com/gemic644/Snap.Ana/blob/main/docs/PLUGIN_DEVELOPMENT.md";
            if let Err(e) = crate::launcher::open_url(url) {
                ui.toast("打开文档失败").description(e).warning();
            }
        }
        if do_install {
            ui.show_file_dialog(
                "plugin-install-dir",
                cpui::FileDialog::open_folder().title("选择插件文件夹"),
            );
        }
        if let Some(paths) = ui.file_dialog_result("plugin-install-dir") {
            if let Some(src) = paths.first() {
                match crate::plugins::install_plugin_dir(src, &root) {
                    Ok(name) => {
                        self.refresh_plugins_from_disk();
                        self.plugin_runtime.reconcile(&self.plugin_list);
                        ui.toast(format_args!("插件「{name}」安装成功"))
                            .description("已启用的插件将自动加载运行")
                            .success();
                    }
                    Err(e) => {
                        ui.toast("安装插件失败").description(e).danger();
                    }
                }
            }
        }
        if do_refresh {
            let _ = std::fs::create_dir_all(&root);
            self.refresh_plugins_from_disk();
            self.plugin_runtime.reconcile(&self.plugin_list);
            self.plugin_scan_note = format!("已扫描 {}", root.display());
        }
        if do_open_dir {
            open_plugin_folder(&root);
        }
        if let Some(dir) = open_data_dir {
            open_plugin_folder(&dir);
        }
        if let Some((p, enabled)) = toggle_plugin {
            match self.plugin_runtime.set_plugin_enabled(&p, enabled) {
                Ok(()) => {
                    self.refresh_plugins_from_disk();
                    ui.toast(if enabled {
                        format!("正在启动插件「{}」…", p.manifest.name)
                    } else {
                        format!("正在停止插件「{}」…", p.manifest.name)
                    })
                    .primary();
                }
                Err(e) => {
                    self.refresh_plugins_from_disk();
                    ui.toast("切换插件状态失败").description(e).danger();
                }
            }
        }
        if let Some(p) = restart_plugin {
            match self.plugin_runtime.restart_plugin(&p) {
                Ok(()) => {
                    self.refresh_plugins_from_disk();
                    ui.toast(format!("正在重启插件「{}」…", p.manifest.name))
                        .primary();
                }
                Err(e) => {
                    ui.toast("重启插件失败").description(e).danger();
                }
            }
        }
        for (p, key, value) in setting_values {
            if let Err(e) = self.plugin_runtime.set_config_value(&p, &key, value) {
                ui.toast("保存插件设置失败").description(e).warning();
            }
        }
        for (p, field, raw_text) in setting_texts {
            let parsed = if field.kind == "number" {
                let trimmed = raw_text.trim();
                if let Ok(n) = trimmed.parse::<i64>() {
                    Ok(serde_json::json!(n))
                } else if let Some(n) = trimmed
                    .parse::<f64>()
                    .ok()
                    .and_then(serde_json::Number::from_f64)
                {
                    Ok(serde_json::Value::Number(n))
                } else {
                    Err(format!("「{trimmed}」不是有效数字"))
                }
            } else {
                Ok(serde_json::Value::String(raw_text))
            };
            match parsed {
                Ok(value) => {
                    if let Err(e) = self.plugin_runtime.set_config_value(&p, &field.key, value) {
                        ui.toast("保存插件设置失败").description(e).warning();
                    } else {
                        self.plugin_setting_drafts
                            .remove(&(p.manifest.id.clone(), field.key.clone()));
                    }
                }
                Err(msg) => {
                    ui.toast("设置格式无效").description(msg).warning();
                }
            }
        }
        if let Some((p, cmd_id)) = run_command {
            if let Err(e) = self
                .plugin_runtime
                .invoke_command(&p, &cmd_id, serde_json::json!({}))
            {
                ui.toast("无法运行插件命令").description(e).warning();
            }
        }
        if let Some((p, raw)) = send_raw {
            if let Err(e) = self.plugin_runtime.invoke_raw(&p, &raw) {
                ui.toast("无法发送 invoke 请求").description(e).warning();
            }
        }
    }

    /// 发起新的扫码会话：递增 generation 使旧轮询/创建结果自动失效，避免竞态覆盖。
    pub fn start_qr_session(&mut self, waker: cpui::Waker, is_oversea: bool) {
        self.qr_generation = self.qr_generation.wrapping_add(1);
        self.login_attempt_id = self.login_attempt_id.wrapping_add(1);
        self.cookie_login_loading = false;
        self.qr_session = None;
        self.qr_bitmap = None;
        self.qr_loading = true;
        self.qr_poll_in_flight = false;
        self.qr_poll_failures = 0;
        self.qr_account_name.clear();
        self.qr_stage = QrStage::Creating;
        self.qr_status_text = "正在向米游社服务器申请二维码…".into();
        self.qr_last_poll = Instant::now();
        self.bridge
            .start_create_qr(waker, is_oversea, self.qr_generation);
    }

    /// 停止二维码轮询并使尚未返回的扫码请求失效。
    /// 注意：处于 Finalizing 时若已确认扫码，由 `keep_finalize` 决定是否保留收尾任务。
    pub fn stop_qr_session(&mut self) {
        self.qr_generation = self.qr_generation.wrapping_add(1);
        self.qr_session = None;
        self.qr_bitmap = None;
        self.qr_loading = false;
        self.qr_poll_in_flight = false;
    }

    fn stop_qr_polling_only(&mut self) {
        self.qr_session = None;
        self.qr_loading = false;
        self.qr_poll_in_flight = false;
    }

    /// 移除当前账号。返回 `true` 表示已退出全部账号，`false` 表示仍有其它账号并已切换过去。
    fn clear_login_credentials(&mut self) -> bool {
        self.remove_active_account()
    }

    fn apply_manual_credentials(&mut self, remember: bool) {
        self.manual_cookie_input = self.manual_cookie_input.trim().to_string();
        let previous = self.stash_active_credential();
        self.settings.cookie = self.manual_cookie_input.clone();
        self.settings.remember_cookie = remember;
        let changed = self.adopt_active_credential(previous, true);
        self.settings.uid_input = self.manual_uid_input.trim().to_string();
        if changed {
            self.login_uid_options.clear();
        }
        self.remember_active_credential();
        self.save_settings();
        self.home_auto_loaded_for = None;
        self.home_auto_error = None;
    }

    /// 登录成功（凭据已写入 / 账号已就绪）后自动关闭登录弹窗并停止扫码相关状态。
    fn finish_login_and_close_dialog(&mut self, ui: &mut Ui<'_>) {
        // 递增 generation 使任何迟到的二维码创建/轮询结果失效
        self.stop_qr_session();
        self.login_request_tab = None;
        if ui.is_dialog_open("hoyolab-login") {
            ui.close_dialog("hoyolab-login");
        }
        self.login_dialog_was_open = false;
    }

    /// 左下角头像点击弹出的「米游社登录」对话框（CPUI 弹窗内容宽约 448px，内部全部使用 w_fill 自适应）。
    fn render_hoyolab_login_dialog(&mut self, ui: &mut Ui<'_>) {
        if !ui.is_dialog_open("hoyolab-login") {
            self.login_request_tab = None;
            if self.login_dialog_was_open {
                self.login_dialog_was_open = false;
                // 关闭弹窗即停止扫码轮询；已确认登录的后台收尾（Finalizing）允许继续完成
                if self.qr_stage == QrStage::Waiting || self.qr_stage == QrStage::Creating {
                    self.stop_qr_session();
                    self.qr_stage = QrStage::Idle;
                    self.qr_status_text.clear();
                }
            }
            return;
        }

        if !self.login_dialog_was_open {
            self.login_dialog_was_open = true;
            if !self.login_manual_dirty {
                self.manual_cookie_input = self.settings.cookie.clone();
                self.manual_uid_input = self.settings.uid_input.clone();
            }
            // 从账号弹出层指定了页签（扫码 / 手动填写）时按请求打开；否则未登录默认展示扫码页
            let requested = self.login_request_tab.take();
            match requested {
                Some(tab) => self.login_tab = tab,
                None if self.settings.cookie.trim().is_empty() => self.login_tab = 0,
                None => {}
            }
            // 未登录默认扫码页自动出码；已登录时只有明确点了「扫码登录」才出码（避免误开旧账号的二维码）
            let want_qr = self.login_tab == 0
                && (requested == Some(0) || self.settings.cookie.trim().is_empty());
            // 已有进行中的会话（正在生成 / 等待扫码 / 登录收尾）不重复申请
            let qr_busy = matches!(
                self.qr_stage,
                QrStage::Creating | QrStage::Waiting | QrStage::Finalizing
            );
            if want_qr && !qr_busy {
                if self.offline_mode {
                    self.qr_stage = QrStage::Idle;
                    self.qr_status_text = "当前处于离线模式，不会请求网络二维码。可切换到「手动填写 Cookie」查看演示。".into();
                } else {
                    self.start_qr_session(ui.waker(), false);
                }
            } else if !want_qr
                && !self.settings.cookie.trim().is_empty()
                && self.player_profile.is_none()
                && !self.offline_mode
            {
                if let Ok(acc) = self.build_hoyolab_account() {
                    self.home_profile_loading = true;
                    self.bridge.start_fetch_player_index(ui.waker(), acc, true);
                }
            }
        }

        let mut do_create_qr = false;
        let mut do_start_poll = false;
        let mut do_fetch_profile = false;
        let mut do_demo_profile = false;
        let mut do_manual_login = false;
        let mut do_clear = false;
        let mut close = false;
        let mut switch_to_manual_for_stoken = false;

        if !self.offline_mode && self.qr_stage == QrStage::Waiting && self.qr_session.is_some() {
            ui.request_repaint_after(Duration::from_millis(1000));
            if self.qr_last_poll.elapsed() >= Duration::from_millis(2000)
                && !self.qr_poll_in_flight
                && !self.qr_loading
            {
                do_start_poll = true;
            }
        }

        let theme = ui.theme();
        let border_c = theme.border;
        let muted_bg = theme.muted;
        let fg_muted = theme.muted_foreground;
        let success_c = theme.success;
        let warn_c = theme.warning;
        let danger_c = theme.danger;
        let accent_c = theme.accent;
        let manual_busy = self.cookie_login_loading || self.qr_stage == QrStage::Finalizing;

        // 登录弹窗立即显示/关闭，不走 CPUI 默认 0.2s 半透明淡入+上移动画：
        // 该动画期间透明度 < 1，会导致每一帧全屏软件重绘（叠加 40px 阴影与遮罩），在桌面上表现为弹出卡顿。
        // with_theme 仅作用于该弹窗子树，不改变配色，也不影响其它弹窗的动画。
        let instant_dialog_theme = theme.with_motion_effect(cpui::MotionEffect::Popup, false);
        ui.with_theme(instant_dialog_theme, |ui| {
            ui.dialog("hoyolab-login")
                .title("米游社登录")
                .children(|ui| {
                    ui.column().w_fill().gap(12).children(|ui| {
                        ui.column().w_fill().gap(6).children(|ui| {
                            ui.tabs(
                                &mut self.login_tab,
                                &[(0usize, "扫码登录"), (1usize, "手动填写 Cookie")],
                            )
                            .line();
                            ui.text(match self.login_tab {
                                0 => "使用米游社 App 扫码并确认，自动获取完整 Cookie 与绑定 UID。",
                                _ => "粘贴米游社网页 Cookie，支持自动识别账号并带出绑定角色。",
                            })
                            .text_sm()
                            .muted()
                            .w_fill();
                        });

                        if self.login_tab == 0 {
                            self.render_login_qr_tab(
                                ui,
                                border_c,
                                fg_muted,
                                success_c,
                                warn_c,
                                danger_c,
                                accent_c,
                                &mut do_create_qr,
                                &mut switch_to_manual_for_stoken,
                                &mut do_fetch_profile,
                                &mut do_clear,
                            );
                        } else {
                            self.render_login_manual_tab(
                                ui,
                                muted_bg,
                                fg_muted,
                                danger_c,
                                &mut do_manual_login,
                                &mut do_fetch_profile,
                                &mut do_demo_profile,
                                &mut do_clear,
                            );
                        }

                        ui.separator();

                        // 本机保存开关放在底部公共区，扫码与手动两种方式都生效
                        ui.row()
                            .w_fill()
                            .justify_between()
                            .items_center()
                            .children(|ui| {
                                if ui
                                    .switch(
                                        &mut self.settings.remember_cookie,
                                        "在本机记住登录（重启后免登）",
                                    )
                                    .changed()
                                {
                                    self.apply_manual_credentials(self.settings.remember_cookie);
                                }
                            });

                        ui.row()
                            .w_fill()
                            .justify_between()
                            .items_center()
                            .children(|ui| {
                                if !self.settings.cookie.trim().is_empty() && self.login_tab == 0 {
                                    ui.text(format!(
                                        "当前已登录：UID {}",
                                        if self.settings.uid_input.trim().is_empty() {
                                            "待同步"
                                        } else {
                                            self.settings.uid_input.trim()
                                        }
                                    ))
                                    .text_sm()
                                    .muted();
                                } else {
                                    ui.text("Cookie 属于敏感凭据，请勿分享给他人")
                                        .text_size(11.0)
                                        .muted();
                                }
                                ui.row().gap(8).children(|ui| {
                                    if self.login_tab == 1 {
                                        if ui
                                            .button(if self.cookie_login_loading {
                                                "校验中…"
                                            } else {
                                                "登录并保存"
                                            })
                                            .primary()
                                            .icon(IconName::Check)
                                            .disabled(
                                                self.manual_cookie_input.trim().is_empty()
                                                    || manual_busy,
                                            )
                                            .clicked()
                                        {
                                            do_manual_login = true;
                                        }
                                    }
                                    if ui.button("完成").outline().clicked() {
                                        close = true;
                                    }
                                });
                            });
                    });
                });
        });

        if close || ui.dialog_dismissed("hoyolab-login") {
            ui.close_dialog("hoyolab-login");
            if self.qr_stage == QrStage::Waiting || self.qr_stage == QrStage::Creating {
                self.stop_qr_session();
                self.qr_stage = QrStage::Idle;
            }
            self.login_dialog_was_open = false;
        }

        if switch_to_manual_for_stoken {
            self.login_tab = 1;
            self.manual_hint = self.qr_status_text.clone();
        }
        if do_create_qr {
            if self.offline_mode {
                ui.toast("离线模式下无法请求二维码，请切换到手动填写 Cookie")
                    .warning();
                self.login_tab = 1;
            } else {
                self.start_qr_session(ui.waker(), false);
            }
        }
        if do_start_poll {
            if let Some(session) = self.qr_session.clone() {
                self.qr_poll_in_flight = true;
                self.qr_last_poll = Instant::now();
                self.bridge
                    .start_poll_qr(ui.waker(), session, self.qr_generation);
            }
        }
        if do_manual_login {
            self.manual_hint.clear();
            let cookie = self.manual_cookie_input.trim().to_string();
            let map = crate::hoyolab::parse_cookie_kv(&cookie);
            if cookie.is_empty() {
                self.manual_hint = "请先粘贴米游社 Cookie。".into();
            } else if map.is_empty() || !map.keys().any(|k| k.contains("token")) {
                self.manual_hint =
                    "未识别到有效 Cookie 字段（应包含 cookie_token_v2、cookie_token 或 stoken 等 key=value）。"
                        .into();
            }
            if !self.manual_hint.is_empty() {
                ui.toast("Cookie 格式不正确")
                    .description(self.manual_hint.clone())
                    .warning();
            } else {
                self.stop_qr_polling_only();
                self.save_settings();
                self.cookie_login_loading = true;
                self.login_attempt_id = self.login_attempt_id.wrapping_add(1);
                let attempt = self.login_attempt_id;
                let uid_c = self.manual_uid_input.trim().to_string();
                self.bridge
                    .start_cookie_roles_then_check(ui.waker(), attempt, uid_c, cookie);
            }
        }
        if do_fetch_profile {
            let (uid_use, cookie_use) = if self.login_tab == 1 {
                (
                    self.manual_uid_input.trim().to_string(),
                    self.manual_cookie_input.trim().to_string(),
                )
            } else {
                (
                    self.settings.uid_input.trim().to_string(),
                    self.settings.cookie.trim().to_string(),
                )
            };
            match crate::hoyolab::HoyolabAccount::new(&uid_use, &cookie_use) {
                Ok(acc) => {
                    self.home_profile_loading = true;
                    self.bridge.start_fetch_player_index(ui.waker(), acc, false);
                    ui.toast("正在查询玩家概览…").primary();
                }
                Err(e) => {
                    self.manual_hint = format!("请完善凭据：{e}");
                    ui.toast("无法查询概览").description(e).warning();
                }
            }
        }
        if do_demo_profile {
            self.bridge.start_fetch_demo_player_index(ui.waker());
        }
        if do_clear {
            if self.clear_login_credentials() {
                ui.toast("已退出登录并清除 Cookie").success();
            } else {
                ui.toast("已移除当前账号，已切换到其它账号").success();
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn render_login_qr_tab(
        &mut self,
        ui: &mut Ui<'_>,
        border_c: Color,
        fg_muted: Color,
        success_c: Color,
        warn_c: Color,
        danger_c: Color,
        accent_c: Color,
        do_create_qr: &mut bool,
        switch_to_manual: &mut bool,
        do_fetch_profile: &mut bool,
        do_clear: &mut bool,
    ) {
        ui.column().w_fill().gap(10).children(|ui| {
            let status_color = match self.qr_stage {
                QrStage::Succeeded => success_c,
                QrStage::Expired => warn_c,
                QrStage::Failed => danger_c,
                QrStage::Creating | QrStage::Finalizing | QrStage::Waiting => accent_c,
                QrStage::Idle => fg_muted,
            };

            let mut qr_card_clicked = false;
            ui.row().w_fill().gap(14).items_start().children(|ui| {
                let qr_refreshable = matches!(self.qr_stage, QrStage::Expired | QrStage::Failed);
                let card_hint = match self.qr_stage {
                    QrStage::Expired => "二维码已过期\n点击刷新二维码",
                    QrStage::Succeeded => "登录成功",
                    QrStage::Failed => "生成失败\n点击重新生成",
                    _ => "点击下方按钮\n生成二维码",
                };
                qr_card_clicked = ui
                    .column()
                    .w(196)
                    .h(196)
                    .p(10)
                    .rounded(10)
                    .bg(Color::hex(0xffffff))
                    .border(1, border_c)
                    .center()
                    .children_with_response(|ui| {
                        let bmp = if self.qr_stage == QrStage::Succeeded {
                            None
                        } else {
                            self.qr_bitmap.clone()
                        };
                        if let Some(bmp) = &bmp {
                            ui.image(bmp).size(172, 172).alt("登录二维码");
                        } else if self.qr_loading {
                            // 不用 ui.spinner()：CPUI spinner 每帧置 repaint=true 强制满帧率重绘整个窗口，
                            // 网络等待二维码期间会造成持续卡顿。静态图标 + 文字提示足够，请求完成后 waker 会唤醒刷新。
                            ui.column().gap(8).items_center().children(|ui| {
                                ui.icon(IconName::Refresh).size(28).text_color(accent_c);
                                ui.text("正在获取…")
                                    .text_size(12.0)
                                    .text_color(Color::hex(0x555555))
                                    .w_fill();
                            });
                        } else {
                            ui.text(card_hint)
                                .text_sm()
                                .text_color(if qr_refreshable {
                                    accent_c
                                } else {
                                    Color::hex(0x555555)
                                })
                                .w_fill();
                        }
                    })
                    .1
                    .clicked();

                ui.column().w_fill().gap(8).children(|ui| {
                    let (badge_text, badge_tone) = match self.qr_stage {
                        QrStage::Idle => ("待开始", cpui::Tone::Neutral),
                        QrStage::Creating => ("正在生成", cpui::Tone::Accent),
                        QrStage::Waiting if self.qr_status_text.contains("已扫码") => {
                            ("已扫码待确认", cpui::Tone::Accent)
                        }
                        QrStage::Waiting => ("等待扫码", cpui::Tone::Accent),
                        QrStage::Finalizing => ("正在登录", cpui::Tone::Accent),
                        QrStage::Succeeded => ("已登录", cpui::Tone::Success),
                        QrStage::Expired => ("已失效", cpui::Tone::Warning),
                        QrStage::Failed => ("需处理", cpui::Tone::Danger),
                    };
                    ui.row()
                        .w_fill()
                        .justify_between()
                        .items_center()
                        .children(|ui| {
                            ui.text("扫码状态").text_sm().font_medium();
                            ui.badge(badge_text).tone(badge_tone);
                        });

                    if !self.qr_status_text.is_empty() {
                        ui.text(&self.qr_status_text)
                            .text_sm()
                            .font_medium()
                            .text_color(status_color)
                            .line_clamp(4)
                            .w_fill();
                    }

                    let primary_label = match self.qr_stage {
                        QrStage::Creating => "正在生成二维码…",
                        QrStage::Expired => "刷新二维码",
                        QrStage::Failed => "重新生成二维码",
                        QrStage::Waiting => "刷新二维码",
                        QrStage::Succeeded | QrStage::Finalizing => "重新扫码（切换账号）",
                        QrStage::Idle => "获取扫码登录二维码",
                    };
                    if ui
                        .button(primary_label)
                        .primary()
                        .small()
                        .icon(IconName::Refresh)
                        .disabled(self.qr_loading)
                        .w_fill()
                        .clicked()
                    {
                        *do_create_qr = true;
                    }

                    match self.qr_stage {
                        QrStage::Idle => {
                            ui.text("二维码约 2 分钟内有效，过期后自动停止轮询。")
                                .text_size(11.0)
                                .text_color(fg_muted)
                                .w_fill();
                        }
                        QrStage::Waiting if !self.qr_status_text.contains("已扫码") => {
                            ui.text("请打开手机上的「米游社」App → 右上角扫一扫。")
                                .text_size(11.0)
                                .text_color(fg_muted)
                                .w_fill();
                        }
                        QrStage::Failed | QrStage::Expired => {
                            if ui
                                .button("改用手动填写 Cookie")
                                .outline()
                                .small()
                                .w_fill()
                                .clicked()
                            {
                                *switch_to_manual = true;
                            }
                        }
                        _ => {}
                    }
                });
            });

            if qr_card_clicked
                && matches!(
                    self.qr_stage,
                    QrStage::Expired | QrStage::Failed | QrStage::Idle
                )
            {
                *do_create_qr = true;
            }

            self.render_active_credential_block(ui, border_c, fg_muted, do_fetch_profile, do_clear);
        });
    }

    fn render_login_manual_tab(
        &mut self,
        ui: &mut Ui<'_>,
        muted_bg: Color,
        fg_muted: Color,
        danger_c: Color,
        do_manual_login: &mut bool,
        do_fetch_profile: &mut bool,
        do_demo_profile: &mut bool,
        do_clear: &mut bool,
    ) {
        ui.column().w_fill().gap(8).children(|ui| {
            ui.row().w_fill().justify_between().items_center().children(|ui| {
                ui.text("米游社 Cookie").text_sm().font_semibold();
                ui.row().gap(8).children(|ui| {
                    if ui
                        .button("粘贴")
                        .outline()
                        .small()
                        .icon(IconName::Clipboard)
                        .tooltip("从剪贴板粘贴 Cookie")
                        .clicked()
                    {
                        if let Some(text) = ui.clipboard_text() {
                            self.manual_cookie_input = text.trim().trim_matches('"').to_string();
                            self.login_manual_dirty = true;
                            self.manual_hint.clear();
                        } else {
                            ui.toast("剪贴板中没有文本").warning();
                        }
                    }
                    if ui
                        .button("获取方法")
                        .link()
                        .small()
                        .icon(IconName::ExternalLink)
                        .tooltip("打开米游社通行证网页，登录后按 F12 在 Network 中复制请求 Cookie")
                        .clicked()
                    {
                        let _ = crate::launcher::open_url("https://user.mihoyo.com/");
                    }
                });
            });

            let input_resp = ui
                .text_input(&mut self.manual_cookie_input)
                .placeholder("粘贴 Cookie：cookie_token_v2=...; account_mid_v2=...; account_id_v2=...")
                .password()
                .revealable()
                .w_fill()
                .response();
            if input_resp.changed() {
                self.login_manual_dirty = true;
                self.manual_hint.clear();
            }
            if input_resp.submitted() && !self.manual_cookie_input.trim().is_empty() {
                *do_manual_login = true;
            }

            ui.row().w_fill().gap(8).items_center().children(|ui| {
                ui.text("UID").text_sm().muted();
                if self.login_uid_options.is_empty() {
                    ui.text_input(&mut self.manual_uid_input)
                        .placeholder("可留空，自动获取绑定角色")
                        .mono()
                        .w_fill();
                } else {
                    let mut opts: Vec<(String, String)> = self
                        .login_uid_options
                        .iter()
                        .map(|r| {
                            (
                                r.game_uid.clone(),
                                format!("{}（{} · Lv.{}）", r.game_uid, r.nickname, r.level),
                            )
                        })
                        .collect();
                    let cur_uid = self.manual_uid_input.trim().to_string();
                    if !cur_uid.is_empty() && !opts.iter().any(|(v, _)| v == &cur_uid) {
                        opts.insert(0, (cur_uid.clone(), format!("{cur_uid}（手动填写）")));
                    }
                    let mut sel = cur_uid;
                    if ui.select(&mut sel, &opts).w_fill().changed() {
                        self.manual_uid_input = sel.clone();
                        self.settings.uid_input = sel;
                        self.remember_active_credential();
                        self.home_auto_loaded_for = None;
                        self.save_settings();
                        *do_fetch_profile = true;
                    }
                }
            });
            ui.text("提示：UID 可留空，登录时会自动查询账号绑定的原神角色并回填；多个角色可在上方下拉切换。")
                .text_size(11.0)
                .muted()
                .w_fill();

            if !self.manual_hint.is_empty() {
                let is_err = self.manual_hint.starts_with("校验未通过")
                    || self.manual_hint.starts_with("未识别到")
                    || self.manual_hint.starts_with("请先")
                    || self.manual_hint.starts_with("已清除");
                let hint_c = if is_err { danger_c } else { fg_muted };
                ui.row().w_fill().p(8).rounded(6).bg(muted_bg).children(|ui| {
                    ui.text(&self.manual_hint).text_sm().text_color(hint_c).w_fill();
                });
            }

            ui.row().w_fill().justify_end().gap(8).children(|ui| {
                if ui
                    .button("演示预览")
                    .outline()
                    .small()
                    .tooltip("加载内置演示数据预览界面，不请求真实账号")
                    .clicked()
                {
                    *do_demo_profile = true;
                }
                if ui.button("查询概览").outline().small().icon(IconName::Refresh).clicked() {
                    *do_fetch_profile = true;
                }
            });

            self.render_active_credential_block(ui, muted_bg, fg_muted, do_fetch_profile, do_clear);
        });
    }

    fn render_active_credential_block(
        &mut self,
        ui: &mut Ui<'_>,
        border_c: Color,
        fg_muted: Color,
        do_fetch_profile: &mut bool,
        do_clear: &mut bool,
    ) {
        let has_cookie = !self.settings.cookie.trim().is_empty();
        let summary: Option<String> = self.player_profile.as_ref().map(|p| {
            if p.stats_unavailable {
                format!(
                    "{} · UID {} · 冒险等阶 {} · 成就统计暂缺（5003 风控）",
                    p.nickname, p.uid, p.level
                )
            } else {
                format!(
                    "{} · UID {} · 冒险等阶 {} · 成就 {}",
                    p.nickname, p.uid, p.level, p.achievement_count
                )
            }
        });
        let cred_line = if has_cookie {
            let save_note = if self.settings.remember_cookie {
                "已保存到本机"
            } else {
                "仅保存在内存"
            };
            format!(
                "UID {} · {save_note}",
                if self.settings.uid_input.trim().is_empty() {
                    "待同步"
                } else {
                    self.settings.uid_input.trim()
                }
            )
        } else {
            "尚未登录米游社账号".to_string()
        };

        ui.column()
            .w_fill()
            .p(10)
            .rounded(8)
            .border(1, border_c)
            .gap(6)
            .children(|ui| {
                ui.row()
                    .w_fill()
                    .justify_between()
                    .items_center()
                    .children(|ui| {
                        ui.text("当前账号").text_sm().font_semibold();
                        if has_cookie {
                            ui.badge(if self.settings.remember_cookie {
                                "已保存到本机"
                            } else {
                                "仅内存"
                            })
                            .tone(if self.settings.remember_cookie {
                                cpui::Tone::Success
                            } else {
                                cpui::Tone::Neutral
                            });
                        } else {
                            ui.badge("未登录").tone(cpui::Tone::Neutral);
                        }
                    });

                ui.text(cred_line)
                    .text_size(11.0)
                    .text_color(fg_muted)
                    .w_fill();
                if let Some(s) = summary {
                    ui.text(s).text_sm().w_fill();
                } else {
                    ui.text("登录成功后将自动加载昵称、冒险等阶与成就等玩家档案信息。")
                        .text_sm()
                        .muted()
                        .w_fill();
                }

                if has_cookie {
                    ui.row().w_fill().justify_end().gap(6).children(|ui| {
                        if ui
                            .button("复制 Cookie")
                            .ghost()
                            .small()
                            .tooltip("复制当前已生效的 Cookie 到剪贴板")
                            .clicked()
                        {
                            ui.copy_text(self.settings.cookie.trim());
                            ui.toast("已复制当前 Cookie").success();
                        }
                        if ui
                            .button(if self.home_profile_loading {
                                "查询中…"
                            } else {
                                "刷新资料"
                            })
                            .outline()
                            .small()
                            .icon(IconName::Refresh)
                            .disabled(self.home_profile_loading)
                            .clicked()
                        {
                            *do_fetch_profile = true;
                        }
                        if ui
                            .button("退出登录")
                            .outline()
                            .small()
                            .icon(IconName::LogOut)
                            .clicked()
                        {
                            *do_clear = true;
                        }
                    });
                }
            });
    }
}

impl App for SnapAnaApp {
    fn ui(&mut self, ui: &mut Ui<'_>) {
        let (light, dark) = self.themes();
        if !self.initial_page_done {
            self.initial_page_done = true;
            self.plugin_runtime.set_waker(ui.waker());
            ui.set_themes(light.clone(), dark.clone());
            ui.set_appearance(if self.settings.appearance_dark {
                cpui::Appearance::Dark
            } else {
                cpui::Appearance::Light
            });
            ui.set_toast_position(ToastPosition::BottomRight);
            ui.set_locale(cpui::Locale::zh_cn());
        } else if self.theme_needs_reapply {
            self.theme_needs_reapply = false;
            ui.set_appearance(if self.settings.appearance_dark {
                cpui::Appearance::Dark
            } else {
                cpui::Appearance::Light
            });
        }
        // 同步强调色主题（在 CPUI 0.4 中 set_themes 幂等）
        ui.set_themes(light, dark);

        icons::set_offline(self.offline_mode);
        self.handle_events(ui);
        self.run_periodic(ui);
        self.trigger_pending_launch_game(ui);

        let bg = ui.theme().background;
        let surface = ui.theme().surface;
        let border_c = ui.theme().border;

        ui.column().w_fill().h_fill().bg(bg).children(|ui| {
            // ═══════════════════════════════════════════════
            // 44px 原版标题栏（对应原版 MainView.xaml 的 TitleBar：高 44）
            // ═══════════════════════════════════════════════
            let elevated = crate::injector::is_process_elevated();
            let version_title = if elevated {
                format!("Snap.Ana {} [管理员]", crate::VERSION)
            } else {
                format!("Snap.Ana {}", crate::VERSION)
            };
            let maximized = ui.window_maximized();

            ui.row()
                .w_fill()
                .h(44)
                .px(8)
                .gap(8)
                .items_center()
                .bg(surface)
                .drag_window()
                .children(|ui| {
                    if ui
                        .button("≡")
                        .ghost()
                        .small()
                        .w(32)
                        .tooltip("展开 / 收起导航栏")
                        .clicked()
                    {
                        self.sidebar_expanded = !self.sidebar_expanded;
                    }
                    if let Some(b) = assets::bitmap("brand:logo") {
                        ui.image(&b).size(20, 20);
                    }
                    ui.text(version_title.clone()).font_semibold();
                    ui.spacer();

                    // 右侧：离线切换/重连 + 后台任务下拉（对应原版 TitleBar.RightHeader 两个 LiquidGlassButton）
                    let offline = self.offline_mode;
                    let offline_label = if offline {
                        "离线模式 · 重新连接"
                    } else {
                        "在线 · 切换离线"
                    };
                    let offline_tip = if offline {
                        "当前处于离线模式，点击重新连接并恢复网络请求"
                    } else {
                        "当前在线，点击进入离线模式（不再发起网络请求）"
                    };
                    let offline_icon = if offline {
                        IconName::Refresh
                    } else {
                        IconName::Globe
                    };
                    if ui
                        .button(offline_label)
                        .outline()
                        .small()
                        .w(164)
                        .icon(offline_icon)
                        .tooltip(offline_tip)
                        .clicked()
                    {
                        if self.offline_mode {
                            self.reconnect_after_offline(ui.waker());
                            ui.toast("已退出离线模式，正在重新连接服务器...").primary();
                        } else {
                            self.enter_offline_mode();
                            ui.toast("已进入离线模式：不再发起网络请求").warning();
                        }
                    }

                    let bg_task_btn = ui.button("后台任务 ⌄").outline().small().w(100);
                    let resp = bg_task_btn.response();
                    // 与祈愿页「更多」菜单一致：完全交由 CPUI popover 管理开关、点击外部与 Esc 关闭，
                    // 不叠加手动布尔值，避免双状态失步导致第一次点击弹不出或关闭后再点无反应。
                    let active_tasks = self.bridge.active_tasks();
                    let mut cancel_task_id: Option<u64> = None;
                    ui.popover(&resp).w(340).children(|ui| {
                        ui.row()
                            .w_fill()
                            .justify_between()
                            .items_center()
                            .children(|ui| {
                                ui.text("后台任务").font_semibold();
                                if !active_tasks.is_empty() {
                                    ui.text(format!("{} 项运行中", active_tasks.len()))
                                        .text_sm()
                                        .muted();
                                }
                            });
                        ui.separator();
                        if active_tasks.is_empty() {
                            ui.text("当前没有正在运行的后台任务")
                                .text_sm()
                                .muted()
                                .w_fill();
                        } else {
                            for task in &active_tasks {
                                ui.row().w_fill().gap(8).items_center().children(|ui| {
                                    ui.spinner();
                                    ui.column().w_fill().min_w(0).gap(2).children(|ui| {
                                        ui.text(&task.label).text_sm().w_fill();
                                        if task.kind == crate::background::TaskKind::GachaFetch {
                                            if let Some(p) = &self.fetch_progress {
                                                ui.text(&p.message)
                                                    .text_size(11.0)
                                                    .muted()
                                                    .truncate()
                                                    .w_fill();
                                            }
                                        } else if task.label == "下载应用更新"
                                            && self.update_downloading
                                        {
                                            let (done, total) = self.update_progress;
                                            let detail = match total {
                                                Some(t) if t > 0 => {
                                                    format!(
                                                        "已下载 {:.1} / {:.1} MB（{}%）",
                                                        done as f64 / 1_048_576.0,
                                                        t as f64 / 1_048_576.0,
                                                        done * 100 / t
                                                    )
                                                }
                                                _ => format!(
                                                    "已下载 {:.1} MB",
                                                    done as f64 / 1_048_576.0
                                                ),
                                            };
                                            ui.text(detail).text_size(11.0).muted().w_fill();
                                        }
                                    });
                                    if task.cancelling {
                                        ui.text("正在取消...").text_size(11.0).muted();
                                    } else if task.cancellable
                                        && ui.button("取消").small().outline().clicked()
                                    {
                                        cancel_task_id = Some(task.id);
                                    }
                                });
                            }
                        }
                        ui.text("本地静态资源元数据已内嵌就绪")
                            .text_sm()
                            .muted()
                            .w_fill();
                    });
                    if let Some(id) = cancel_task_id {
                        if self.bridge.cancel_task(id) {
                            if self.fetch_in_flight {
                                self.cancel.cancel();
                                self.fetch_in_flight = false;
                                self.fetch_progress = None;
                            }
                            ui.toast("正在取消后台任务...").warning();
                        }
                    }

                    ui.row()
                        .w(126)
                        .gap(4)
                        .items_center()
                        .justify_end()
                        .children(|ui| {
                            if ui
                                .button("—")
                                .ghost()
                                .small()
                                .w(38)
                                .tooltip("最小化")
                                .clicked()
                            {
                                ui.minimize_window();
                            }
                            if ui
                                .button(if maximized { "❐" } else { "▢" })
                                .ghost()
                                .small()
                                .w(38)
                                .tooltip(if maximized {
                                    "向下还原"
                                } else {
                                    "最大化"
                                })
                                .maximize_button()
                                .clicked()
                            {
                                ui.set_window_maximized(!maximized);
                            }
                            if ui
                                .button("✕")
                                .ghost()
                                .small()
                                .w(38)
                                .tooltip("关闭")
                                .clicked()
                            {
                                ui.close_window();
                            }
                        });
                });
            ui.column().w_fill().h(1).bg(border_c).children(|_| {});

            // ═══════════════════════════════════════════════
            // 主体：205px 侧边栏 + 内容 Frame（对应原版 NavigationView）
            // ═══════════════════════════════════════════════
            ui.row().w_fill().h_fill().children(|ui| {
                self.render_sidebar(ui);

                ui.column()
                    .w_fill()
                    .h_fill()
                    .children(|ui| match self.page {
                        Page::Home => self.render_home(ui),
                        other => {
                            let (title, subtitle) = match other {
                                Page::Gacha => {
                                    ("祈愿记录", "抓取历史祈愿、统计出金概率、UIGF 互导")
                                }
                                Page::Endgame => (
                                    "深境螺旋 / 剧诗 / 危战",
                                    "深渊、幻想真境剧诗、幽境危战、旅行者的札记与活动日历",
                                ),
                                Page::Characters => ("我的角色", "角色面板、武器、圣遗物与评分"),
                                Page::Achievements => ("成就管理", "UIAF 成就档案与完成度统计"),
                                Page::Wiki => {
                                    ("资料百科", "角色资料、武器资料、圣遗物与怪物抗性查询")
                                }
                                Page::DailyNote => {
                                    ("实时便笺", "原粹树脂倒计时、委托、洞天宝钱与派遣")
                                }
                                Page::Services => {
                                    ("签到与公告", "每日签到、官方公告与前瞻直播兑换码")
                                }
                                Page::Launch | Page::Unlocker => {
                                    ("启动游戏", "Unity 启动参数、预设与游戏时长统计")
                                }
                                Page::Plugins => ("插件管理", "原生插件自动运行、命令与设置"),
                                Page::Feedback => ("反馈中心", "环境诊断、日志导出与问题排查"),
                                Page::Settings => ("设置", "外观主题、主页卡片与本地数据档案"),
                                Page::Home => ("主页", ""),
                            };
                            let show_page_header = matches!(other, Page::Services);
                            if show_page_header {
                                ui.row()
                                    .w_fill()
                                    .px(20)
                                    .py(10)
                                    .items_center()
                                    .justify_between()
                                    .children(|ui| {
                                        ui.heading(title);
                                        ui.text(subtitle).text_sm().muted();
                                    });
                            }
                            match other {
                                Page::Gacha => self.render_gacha(ui),
                                Page::Endgame => self.render_endgame(ui),
                                Page::Characters => self.render_characters(ui),
                                Page::Achievements => self.render_achievements(ui),
                                Page::Wiki => self.render_wiki(ui),
                                Page::DailyNote => self.render_note(ui),
                                Page::Services => self.render_services(ui),
                                Page::Launch => self.render_launch(ui),
                                Page::Unlocker => {
                                    // 兼容旧入口：注入解锁页已并入「启动游戏 → 注入选项」标签
                                    self.page = Page::Launch;
                                    self.launch_tab = 2;
                                    self.render_launch(ui);
                                }
                                Page::Plugins => self.render_plugins_page(ui),
                                Page::Feedback => self.render_feedback(ui),
                                Page::Settings => self.render_settings(ui),
                                Page::Home => {}
                            }
                        }
                    });
            });

            // 左下角头像点击弹出的米游社登录对话框（扫码登录 / Cookie 凭据 / 玩家概览）
            self.render_hoyolab_login_dialog(ui);

            // 反馈页导出诊断文件对话框处理
            if self.feedback_export_requested {
                self.feedback_export_requested = false;
                ui.show_file_dialog(
                    "feedback-diag-export",
                    cpui::FileDialog::save_file().file_name("snap_ana_diagnostic.txt"),
                );
            }
            if let Some(paths) = ui.file_dialog_result("feedback-diag-export") {
                if let Some(p) = paths.first() {
                    let _ = std::fs::write(p, &self.feedback_report);
                    ui.toast("诊断报告已导出").success();
                }
            }
        });
    }

    fn update(&mut self, app: &mut AppControl<'_>) {
        if app.windows().is_empty() {
            self.plugin_runtime.shutdown();
            app.quit();
        }
    }
}

/// 在后台事件统一出口集中记录错误与关键状态，避免在每个业务函数中重复埋点。
fn log_task_event(ev: &TaskEvent) {
    use crate::logger as log;
    macro_rules! check {
        ($res:expr, $label:expr) => {
            match $res {
                Ok(_) => {}
                Err(e) if matches!(e, crate::error::AppError::Cancelled) => {
                    log::log_warn(&format!("{}已取消", $label))
                }
                Err(e) => log::log_error(&format!("{}失败：{e}", $label)),
            }
        };
    }
    match ev {
        TaskEvent::FetchDone(r) => check!(r, "祈愿记录抓取"),
        TaskEvent::UrlExtracted(r) => match r {
            Ok(_) => log::log_info("已从游戏缓存提取祈愿链接"),
            Err(e) => log::log_error(&format!("提取祈愿链接失败：{e}")),
        },
        TaskEvent::NoteFetched { res, .. } => check!(res, "实时便笺获取"),
        TaskEvent::GameLaunched(r) => match r {
            Ok(pid) => log::log_info(&format!("游戏已启动，PID={pid}")),
            Err(e) => log::log_error(&format!("启动游戏失败：{e}")),
        },
        TaskEvent::AutomationDone(r) => match r {
            AutomationOutcome::Started => log::log_info("BetterGI 已启动"),
            AutomationOutcome::ProtocolNotRegistered => {
                log::log_warn("BetterGI 未启动：指定的路径无效或协议尚未注册")
            }
            AutomationOutcome::NoMainWindow => log::log_error("BetterGI 未启动：未找到游戏主窗口"),
            AutomationOutcome::LaunchFailed(e) => {
                log::log_error(&format!("BetterGI 启动失败：{e}"))
            }
        },
        TaskEvent::UigfImported(r) => match r {
            Ok((count, ver, uids)) => log::log_info(&format!(
                "UIGF 导入成功：v{ver}，{uids} 个 UID，{count} 条记录"
            )),
            Err(e) => log::log_error(&format!("UIGF 导入失败：{e}")),
        },
        TaskEvent::UigfExported(r) => match r {
            Ok(n) => log::log_info(&format!("UIGF 导出成功：{n} 条记录")),
            Err(e) => log::log_error(&format!("UIGF 导出失败：{e}")),
        },
        TaskEvent::AbyssLoaded { res, .. } => check!(res, "深境螺旋查询"),
        TaskEvent::RoleCombatLoaded(_, r) => check!(r, "幻想真境剧诗查询"),
        TaskEvent::HardChallengeLoaded(_, r) => check!(r, "幽境危战查询"),
        TaskEvent::LedgerLoaded { res, .. } => check!(res, "旅行者的札记查询"),
        TaskEvent::CalendarLoaded { res, .. } => check!(res, "活动日历查询"),
        TaskEvent::CharactersLoaded(_, r) => check!(r, "角色详情查询"),
        TaskEvent::PlayerProfileLoaded { res, .. } => check!(res, "玩家概览查询"),
        TaskEvent::QrCreated(_, r) => check!(r, "扫码登录二维码创建"),
        TaskEvent::QrPolled(_, r) => check!(r, "扫码状态轮询"),
        TaskEvent::QrFinalizeDone { profile, .. } => check!(profile, "扫码登录后账号初始化"),
        TaskEvent::CookieLoginChecked { profile, .. } => {
            if let Err(e) = profile {
                log::log_warn(&format!("Cookie 登录校验未完全通过：{e}"));
            } else {
                log::log_info("Cookie 登录校验成功");
            }
        }
        TaskEvent::CookieRefreshed { result, .. } => match result {
            Ok(_) => log::log_info("刷新 CookieToken 成功"),
            Err(e) => log::log_warn(&format!("刷新 CookieToken 失败：{e}")),
        },
        TaskEvent::RolesFetched { roles, .. } => {
            if roles.is_empty() {
                log::log_warn("绑定角色补查未返回角色");
            } else {
                log::log_info(&format!("绑定角色补查成功：{} 个角色", roles.len()));
            }
        }
        TaskEvent::AccountAvatarLoaded { res, .. } => check!(res, "账号社区头像查询"),
        TaskEvent::RoleAvatarsLoaded { avatars, .. } => {
            log::log_info(&format!("角色名片头像查询完成：{} 个", avatars.len()));
        }
        TaskEvent::SignInQueried { res, .. } => check!(res, "签到状态查询"),
        TaskEvent::SignInPerformed { res, .. } => check!(res, "每日签到"),
        TaskEvent::AnnouncementsLoaded(r) => check!(r, "官方公告拉取"),
        TaskEvent::AnnContentLoaded(r) => check!(r, "公告正文加载"),
        TaskEvent::LivestreamCodesLoaded(r) => check!(r, "前瞻直播兑换码查询"),
        TaskEvent::RatesLoaded(r) => check!(r, "社区出场率查询"),
        TaskEvent::OverviewLoaded(r) => check!(r, "深渊概览查询"),
        TaskEvent::RemoteVersionsLoaded { res, .. } => check!(res, "游戏远程版本查询"),
        TaskEvent::InjectionStarted(r) => match r {
            Ok(msg) => log::log_info(&format!("注入解锁启动：{msg}")),
            Err(e) => log::log_error(&format!("注入解锁失败：{e}")),
        },
        TaskEvent::AutoInjectFailed(msg) => {
            log::log_warn(&format!("自动注入未完成：{msg}"));
        }
        TaskEvent::YaeCaptureDone(r) => check!(r, "Yae 抓包"),
        TaskEvent::UpdateCheckDone { result, .. } => check!(result, "自动更新检查"),
        TaskEvent::UpdateInstallFailed(msg) => log::log_error(&format!("自动更新安装失败：{msg}")),
        TaskEvent::DemoEndgameLoaded { .. }
        | TaskEvent::FetchProgress(_)
        | TaskEvent::UpdateDownloadProgress(_, _) => {}
    }
}

/// 带滚动条预留空间的滚动区域，避免滚动条遮挡内容。
pub(crate) fn scroll_gutter<'u, 'a>(ui: &'u mut Ui<'a>) -> cpui::Container<'u, 'a> {
    ui.scroll().scrollbar_gutter()
}

pub fn accent_color(index: usize) -> Color {
    Color::hex(ACCENT_HEX[index % ACCENT_HEX.len()])
}

pub fn resin_color(fraction: f64, full: bool) -> Color {
    if full {
        return Color::hex(0x16a34a);
    }
    if fraction >= 0.9 {
        return Color::hex(0xea580c);
    }
    Color::hex(0xd97706)
}

pub fn run_desktop(
    db: Arc<Database>,
    settings: AppSettings,
    auto_launch_game: bool,
    start_enabled_plugins: bool,
) -> Result<(), cpui::Error> {
    let (light, dark) = {
        let accent = Color::hex(ACCENT_HEX[settings.accent_index % ACCENT_HEX.len()]);
        (
            Theme::light().with_accent(accent).with_radius(8.0),
            Theme::dark().with_accent(accent).with_radius(8.0),
        )
    };
    let appearance = if settings.appearance_dark {
        cpui::Appearance::Dark
    } else {
        cpui::Appearance::Light
    };
    let icon = cpui::Bitmap::from_png(include_bytes!("../../assets/icon.png")).ok();
    let mut options = Options::new("Snap.Ana · 安娜丝塔夏工具箱")
        .size(1600, 956)
        .min_size(1240, 780)
        .decorations(false)
        .centered()
        .themes(light, dark)
        .appearance(appearance)
        .locale(cpui::Locale::zh_cn());
    if let Some(icon) = icon {
        options = options.icon(icon);
    }
    let mut app = SnapAnaApp::new(db, settings);
    app.pending_launch_game = auto_launch_game;
    if start_enabled_plugins {
        app.start_enabled_plugins();
    }
    cpui::run(options, app)
}

fn show_plugin_toast(ui: &mut Ui<'_>, title: String, description: String, kind: &str) {
    let desc = description.clone();
    let mut t = ui.toast(title);
    if !desc.is_empty() {
        t = t.description(desc);
    }
    match kind {
        "success" => {
            t.success();
        }
        "warning" => {
            t.warning();
        }
        "error" => {
            t.danger().duration(Duration::from_secs(8));
        }
        _ => {
            t.primary();
        }
    }
}

fn open_plugin_folder(path: &std::path::Path) {
    let _ = std::fs::create_dir_all(path);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        let _ = std::process::Command::new("explorer")
            .arg(path)
            .creation_flags(CREATE_NO_WINDOW)
            .spawn();
    }
    #[cfg(target_os = "macos")]
    {
        let _ = std::process::Command::new("open").arg(path).spawn();
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        let _ = std::process::Command::new("xdg-open").arg(path).spawn();
    }
}
