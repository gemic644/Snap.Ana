mod icons;
pub use icons::load_icon_cached;
mod assets;
mod page_account;
mod page_achievements;
mod page_backpack;
mod page_characters;
mod page_cultivation;
mod page_endgame;
mod page_feedback;
mod page_gacha;
mod page_home;
mod page_launch;
mod page_note;
mod page_services;
mod page_settings;
mod page_unlocker;
mod page_wiki;
pub mod shots;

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
    CalendarActivity, HardChallengeReport, LedgerReport, RoleCombatReport, SpiralAbyssReport,
};
use crate::injector::{InjectionStatus, UnlockerOptions};
use crate::interchange::AchievementArchive;
use crate::models::{GachaArchive, GachaItem};
use crate::qrcode_login::{QrSession, QrStatus};
use crate::signin::SignInStatus;
use crate::storage::Database;

pub const ACCENT_HEX: [u32; 6] = [0x1f6feb, 0xe35345, 0xd97706, 0x16a34a, 0x7c3aed, 0xdb2777];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Page {
    Home,
    Feedback,
    Gacha,
    Endgame,
    Characters,
    Backpack,
    Achievements,
    Wiki,
    Cultivation,
    DailyNote,
    Services,
    Account,
    Launch,
    Unlocker,
    Plugins,
    Settings,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GachaTab {
    Overview,
    FiveStars,
    History,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NavKey {
    Home,
    Passport,
    Feedback,
    Plugin,
    Launch,
    Gacha,
    Achievements,
    DailyNote,
    Avatars,
    Backpack,
    Cultivation,
    Abyss,
    RoleCombat,
    HardChallenge,
    WikiAvatar,
    WikiWeapon,
    WikiMonster,
    Services,
    Unlocker,
    Settings,
}

impl NavKey {
    fn from_page(page: Page, endgame_tab: usize, wiki_tab: usize) -> Option<Self> {
        match page {
            Page::Home => Some(Self::Home),
            Page::Account => Some(Self::Passport),
            Page::Feedback => Some(Self::Feedback),
            Page::Plugins => Some(Self::Plugin),
            Page::Launch => Some(Self::Launch),
            Page::Gacha => Some(Self::Gacha),
            Page::Achievements => Some(Self::Achievements),
            Page::DailyNote => Some(Self::DailyNote),
            Page::Characters => Some(Self::Avatars),
            Page::Backpack => Some(Self::Backpack),
            Page::Cultivation => Some(Self::Cultivation),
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
            Page::Services | Page::Unlocker => return None,
            Page::Settings => Some(Self::Settings),
        }
    }

    pub fn apply_to(self, app: &mut HutaoApp) {
        match self {
            Self::Home => app.page = Page::Home,
            Self::Passport => app.page = Page::Account,
            Self::Feedback => app.page = Page::Feedback,
            Self::Plugin => app.page = Page::Plugins,
            Self::Launch => app.page = Page::Launch,
            Self::Gacha => app.page = Page::Gacha,
            Self::Achievements => app.page = Page::Achievements,
            Self::DailyNote => app.page = Page::DailyNote,
            Self::Avatars => {
                app.page = Page::Characters;
                app.char_detail_tab = 0;
            }
            Self::Backpack => app.page = Page::Backpack,
            Self::Cultivation => app.page = Page::Cultivation,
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
            Self::Unlocker => app.page = Page::Unlocker,
            Self::Settings => app.page = Page::Settings,
        }
    }
}

pub struct HutaoApp {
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

    // 深渊 / 剧诗 / 危战 / 札记 / 活动日历
    pub endgame_tab: usize,
    pub abyss_report: Option<SpiralAbyssReport>,
    pub abyss_schedule_type: u32,
    pub combat_report: Option<RoleCombatReport>,
    pub hard_challenge_report: Option<HardChallengeReport>,
    pub ledger_report: Option<LedgerReport>,
    pub ledger_month: i64,
    pub calendar_items: Vec<CalendarActivity>,
    pub game_record_loading: bool,

    // 角色面板与评分
    pub char_list: Vec<CharacterSummary>,
    pub char_details: Vec<CharacterDetail>,
    pub selected_char_index: usize,
    pub char_loading: bool,
    pub char_search: String,
    pub char_detail_tab: usize,
    pub reliquary_score_preset: usize,
    pub custom_score_subs: [String; 4],

    // 图鉴与养成
    pub wiki_tab: usize,
    pub wiki_search: String,
    pub wiki_selected_index: usize,
    pub cult_kind: usize,
    pub cult_target_id: u32,
    pub cult_target_name: String,
    pub cult_from_level: i64,
    pub cult_to_level: i64,
    pub cult_items: Vec<crate::cultivation::CultivationItem>,
    pub cult_plans: Vec<crate::cultivation::CultivationPlan>,
    pub cult_dirty: bool,

    // 背包与成就
    pub backpack_search: String,
    pub backpack_rarity_filter: usize,
    pub backpack_summary_note: String,
    pub backpack_sort_by_missing: bool,
    pub achievement_archives: Vec<AchievementArchive>,
    pub achievement_archive_sel: String,
    pub achievement_search: String,
    pub achievement_status_filter: usize,
    pub achievement_new_name: String,
    pub achievement_note: String,

    // 扫码登录与账号
    pub qr_session: Option<QrSession>,
    pub qr_bitmap: Option<cpui::Bitmap>,
    pub qr_status_text: String,
    pub qr_loading: bool,
    pub qr_poll_in_flight: bool,
    pub qr_last_poll: Instant,
    pub player_profile: Option<crate::account::PlayerProfile>,

    // 签到、公告与兑换码
    pub services_tab: usize,
    pub sign_in_status: Option<SignInStatus>,
    pub sign_in_loading: bool,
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
    pub show_user_switcher: bool,
    pub show_bg_tasks_panel: bool,
    pub feedback_report: String,
    pub feedback_export_requested: bool,
    pub launch_count: i64,
    pub theme_needs_reapply: bool,
    pub nav_sel: NavKey,

    // 插件页本地状态
    pub plugin_list: Vec<crate::plugins::PluginInfo>,
    pub plugin_scan_note: String,

    pub bridge: TaskBridge,
}

impl HutaoApp {
    pub fn new(db: Arc<Database>, settings: AppSettings) -> Self {
        let note = config::load_daily_note_cache(&db);
        let unlocker_options = settings.unlocker.clone();
        let initial_playtime = db
            .with_conn(crate::launcher::extras::playtime_stats)
            .unwrap_or((0, 0));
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

            endgame_tab: 0,
            abyss_report: None,
            abyss_schedule_type: 1,
            combat_report: None,
            hard_challenge_report: None,
            ledger_report: None,
            ledger_month: chrono::Local::now()
                .format("%-m")
                .to_string()
                .parse()
                .unwrap_or(12),
            calendar_items: Vec::new(),
            game_record_loading: false,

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
            cult_kind: 0,
            cult_target_id: 10000046,
            cult_target_name: "胡桃".to_string(),
            cult_from_level: 80,
            cult_to_level: 90,
            cult_items: Vec::new(),
            cult_plans: Vec::new(),
            cult_dirty: true,

            backpack_search: String::new(),
            backpack_rarity_filter: 0,
            backpack_summary_note: String::new(),
            backpack_sort_by_missing: false,
            achievement_archives: Vec::new(),
            achievement_archive_sel: String::new(),
            achievement_search: String::new(),
            achievement_status_filter: 0,
            achievement_new_name: String::new(),
            achievement_note: String::new(),

            qr_session: None,
            qr_bitmap: None,
            qr_status_text: String::new(),
            qr_loading: false,
            qr_poll_in_flight: false,
            qr_last_poll: Instant::now(),
            player_profile: None,

            services_tab: 0,
            sign_in_status: None,
            sign_in_loading: false,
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
            community_rates: Vec::new(),
            community_rate_mode: 0,
            community_loading: false,

            home_ann_auto_loaded: false,
            home_calendar_day_offset: 0,
            home_ann_tab: 1,
            sidebar_expanded: true,
            selected_wiki_data_tab: 0,
            endgame_nav_target_tab: None,
            show_user_switcher: false,
            show_bg_tasks_panel: false,
            feedback_report: String::new(),
            feedback_export_requested: false,
            launch_count: 1,
            theme_needs_reapply: false,
            nav_sel: NavKey::Home,

            plugin_list: Vec::new(),
            plugin_scan_note: String::new(),

            bridge: TaskBridge::new(),
        };
        app.reload_archives_and_items();
        app.achievement_archives = app
            .with_db_conn(crate::interchange::list_achievement_archives)
            .unwrap_or_default();
        if let Some(first) = app.achievement_archives.first() {
            app.achievement_archive_sel = first.name.clone();
        }
        app.game_running = crate::launcher::is_game_running();
        app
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

    pub fn save_settings(&mut self) {
        self.settings.unlocker = self.unlocker_options.clone();
        let _ = self.settings.save(&self.db);
    }

    /// 填充全模块演示数据（仅写入当前数据库，演示模式下使用独立临时库）。
    pub fn load_all_demo_data(&mut self) {
        let items = crate::demo::sample_gacha_items("123456789");
        let _ = self.db.upsert_items(&items);
        self.uid_filter = Some("123456789".into());
        self.reload_archives_and_items();
        self.note = Some(crate::demo::sample_daily_note("123456789"));
        self.abyss_report = Some(crate::game_record::demo_abyss());
        self.combat_report = Some(crate::game_record::demo_role_combat());
        self.hard_challenge_report = Some(crate::game_record::demo_hard_challenge());
        self.ledger_report = Some(crate::game_record::demo_ledger());
        self.calendar_items = crate::game_record::demo_calendar();
        self.char_details = crate::account::demo_character_details();
        self.char_list = crate::account::demo_characters();
        self.player_profile = Some(crate::account::demo_profile());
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
        let demo_mats = crate::interchange::demo_material_counts();
        let _ = self.with_db_conn(|c| crate::interchange::save_material_counts(c, &demo_mats));
        self.backpack_summary_note = format!(
            "已载入演示背包库存（{} 种材料）",
            self.with_db_conn(crate::cultivation::get_owned_counts)
                .map(|m| m.len())
                .unwrap_or(0)
        );
        self.community_rates = crate::community::demo_rates();
        self.cult_dirty = true;
        self.plugin_list = crate::plugins::scan_plugins(&crate::plugins::default_plugins_dir());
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
        .map_err(|e| e.to_string())
    }

    fn handle_events(&mut self, ui: &mut Ui<'_>) {
        for ev in self.bridge.drain() {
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
                TaskEvent::NoteFetched(res) => {
                    self.note_loading = false;
                    match res {
                        Ok(note) => {
                            let _ = config::save_daily_note_cache(&self.db, &note);
                            if self.settings.uid_input.trim().is_empty() {
                                self.settings.uid_input = note.uid.clone();
                                self.save_settings();
                            }
                            self.note = Some(note);
                            ui.toast("实时便笺已更新").success();
                        }
                        Err(e) => {
                            ui.toast("实时便笺获取失败")
                                .description(e.to_string())
                                .danger()
                                .duration(Duration::from_secs(10));
                        }
                    }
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

                TaskEvent::AbyssLoaded(res) => {
                    self.game_record_loading = false;
                    match res {
                        Ok(r) => {
                            self.abyss_report = Some(r);
                            ui.toast("深境螺旋记录已更新").success();
                        }
                        Err(e) => {
                            ui.toast("深渊查询失败")
                                .description(e.to_string())
                                .danger()
                                .duration(Duration::from_secs(8));
                        }
                    }
                }
                TaskEvent::RoleCombatLoaded(res) => {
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
                TaskEvent::HardChallengeLoaded(res) => {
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
                TaskEvent::LedgerLoaded(res) => {
                    self.game_record_loading = false;
                    match res {
                        Ok(r) => {
                            self.ledger_report = Some(r);
                            ui.toast("旅行者札记已更新").success();
                        }
                        Err(e) => {
                            ui.toast("札记查询失败")
                                .description(e.to_string())
                                .danger()
                                .duration(Duration::from_secs(8));
                        }
                    }
                }
                TaskEvent::CalendarLoaded(res) => {
                    self.game_record_loading = false;
                    match res {
                        Ok(items) => {
                            self.calendar_items = items;
                            ui.toast("活动日历已更新").success();
                        }
                        Err(e) => {
                            ui.toast("活动日历查询失败")
                                .description(e.to_string())
                                .danger();
                        }
                    }
                }
                TaskEvent::DemoEndgameLoaded {
                    abyss,
                    combat,
                    hard,
                    ledger,
                    calendar,
                } => {
                    self.game_record_loading = false;
                    self.abyss_report = Some(abyss);
                    self.combat_report = Some(combat);
                    self.hard_challenge_report = Some(hard);
                    self.ledger_report = Some(ledger);
                    self.calendar_items = calendar;
                    ui.toast("已载入终局玩法演示数据").success();
                }

                TaskEvent::CharactersLoaded(res) => {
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
                TaskEvent::PlayerProfileLoaded(res) => match res {
                    Ok(p) => {
                        ui.toast(format_args!("账号 {} 信息已加载", p.nickname))
                            .success();
                        self.player_profile = Some(p);
                    }
                    Err(e) => {
                        ui.toast("账号概览查询失败")
                            .description(e.to_string())
                            .danger();
                    }
                },

                TaskEvent::QrCreated(res) => {
                    self.qr_loading = false;
                    match res {
                        Ok(s) => {
                            self.qr_bitmap = cpui::Bitmap::from_png(&s.png_bytes).ok();
                            self.qr_session = Some(s);
                            self.qr_status_text = "请使用米游社 App 扫描二维码".into();
                            self.qr_last_poll = Instant::now();
                            self.qr_poll_in_flight = false;
                        }
                        Err(e) => {
                            self.qr_status_text = format!("获取二维码失败：{e}");
                            ui.toast("扫码登录初始化失败")
                                .description(e.to_string())
                                .danger();
                        }
                    }
                }
                TaskEvent::QrPolled(res) => {
                    self.qr_poll_in_flight = false;
                    match res {
                        Ok(poll) => {
                            self.qr_status_text = match poll.status {
                                QrStatus::Init => "等待扫码...".into(),
                                QrStatus::Scanned => "已扫码，请在手机上点击确认".into(),
                                QrStatus::Confirmed => {
                                    format!("登录成功：{}，Cookie 已填入并保存", poll.message)
                                }
                                QrStatus::Expired => "二维码已过期，请重新生成".into(),
                                QrStatus::Cancelled => "已取消登录".into(),
                            };
                            if poll.status == QrStatus::Confirmed {
                                if let Some(acc) = poll.account {
                                    self.settings.cookie = acc.cookie;
                                    if let Ok(roles) = crate::qrcode_login::fetch_bound_roles(
                                        &self.settings.cookie,
                                        false,
                                    ) {
                                        if let Some(first) = roles.first() {
                                            self.settings.uid_input = first.game_uid.clone();
                                        }
                                    }
                                    self.save_settings();
                                    self.qr_session = None;
                                }
                            }
                        }
                        Err(e) => {
                            self.qr_status_text = format!("轮询失败：{e}");
                        }
                    }
                }

                TaskEvent::SignInQueried(res) => {
                    self.sign_in_loading = false;
                    match res {
                        Ok(s) => {
                            self.sign_in_status = Some(s);
                            ui.toast("签到状态已更新").success();
                        }
                        Err(e) => {
                            ui.toast("签到状态查询失败")
                                .description(e.to_string())
                                .danger();
                        }
                    }
                }
                TaskEvent::SignInPerformed(res) => {
                    self.sign_in_loading = false;
                    match res {
                        Ok((s, msg)) => {
                            self.sign_in_status = Some(s);
                            ui.toast("签到结果").description(msg).success();
                        }
                        Err(e) => {
                            ui.toast("签到未完成")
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
                            if self.selected_ann_id != 0 && self.selected_ann_content.is_empty() {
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
                            if !manual {
                                ui.toast("发现新版本")
                                    .description(self.update_status_msg.clone())
                                    .primary()
                                    .duration(Duration::from_secs(8));
                            }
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
    }

    fn run_periodic(&mut self, ui: &mut Ui<'_>) {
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
                );
            }
        }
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

                if self.sidebar_expanded {
                    ui.sidebar_item(&mut sel, NavKey::Home, "主页")
                        .icon(assets::icon_source("nav:home"));
                    ui.sidebar_item(&mut sel, NavKey::Passport, "胡桃通行证")
                        .icon(assets::icon_source("nav:passport"));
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
                    ui.sidebar_item(&mut sel, NavKey::Backpack, "背包物品")
                        .icon(assets::icon_source("nav:backpack"));
                    ui.sidebar_item(&mut sel, NavKey::Cultivation, "养成计划")
                        .icon(assets::icon_source("nav:cultivation"));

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
                        (NavKey::Passport, "nav:passport", "胡桃通行证"),
                        (NavKey::Launch, "nav:launch", "启动游戏"),
                        (NavKey::Gacha, "nav:gacha", "祈愿记录"),
                        (NavKey::Achievements, "nav:achievement", "成就管理"),
                        (NavKey::DailyNote, "nav:dailynote", "实时便笺"),
                        (NavKey::Avatars, "nav:avatar", "我的角色"),
                        (NavKey::Backpack, "nav:backpack", "背包物品"),
                        (NavKey::Abyss, "nav:abyss", "深境螺旋"),
                    ] {
                        ui.sidebar_item(&mut sel, k, label_s)
                            .icon(assets::icon_source(key_s));
                    }
                }

                ui.spacer();

                // 原版 PaneFooter：当前用户卡片 + 设置入口
                if self.sidebar_expanded {
                    let nickname = self
                        .player_profile
                        .as_ref()
                        .map(|p| p.nickname.clone())
                        .filter(|s| !s.is_empty())
                        .unwrap_or_else(|| "安娜丝塔夏".to_string());
                    let level = self
                        .player_profile
                        .as_ref()
                        .map(|p| p.level)
                        .filter(|l| *l > 0)
                        .unwrap_or(60);
                    let user_card = ui
                        .row()
                        .w_fill()
                        .px(4)
                        .py(6)
                        .gap(8)
                        .items_center()
                        .children_with_response(|ui| {
                            ui.column()
                                .w(32)
                                .h(32)
                                .center()
                                .rounded(16)
                                .bg(Color::hex(0xdab79b))
                                .children(|ui| {
                                    if let Some(b) = assets::bitmap("brand:logo") {
                                        ui.image(&b).size(28, 28);
                                    }
                                });
                            ui.column().w_fill().gap(1).children(|ui| {
                                ui.text(nickname).text_sm().font_medium().truncate();
                                ui.text(format_args!("天空岛 | Lv.{level}"))
                                    .text_size(11.0)
                                    .muted();
                            });
                            ui.text("›").text_sm().muted();
                        })
                        .1;
                    if user_card.clicked() {
                        ui.open_dialog("user-switcher-dialog");
                    }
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

    fn render_plugins_page(&mut self, ui: &mut Ui<'_>) {
        let root = crate::plugins::default_plugins_dir();
        ui.scroll().fill().p(20).gap(14).children(|ui| {
            ui.card().w_fill().children(|ui| {
                ui.row()
                    .w_fill()
                    .justify_between()
                    .items_center()
                    .children(|ui| {
                        ui.heading("原生 Rust 插件管理");
                        if ui
                            .button("重新扫描插件目录")
                            .primary()
                            .icon(IconName::Refresh)
                            .clicked()
                        {
                            self.plugin_list = crate::plugins::scan_plugins(&root);
                            self.plugin_scan_note = format!("已扫描 {}", root.display());
                        }
                    });
                ui.text(format_args!(
                    "插件目录：{}（支持 manifest.json / plugin.toml + 原生 .dll 动态库）",
                    root.display()
                ))
                .text_sm()
                .muted();
                if ui
                    .button("在文件管理器中打开插件目录")
                    .link()
                    .small()
                    .clicked()
                {
                    let _ = std::fs::create_dir_all(&root);
                    #[cfg(windows)]
                    {
                        #[cfg(windows)]
                        {
                            use std::os::windows::process::CommandExt;
                            let _ = std::process::Command::new("explorer")
                                .arg(&root)
                                .creation_flags(0x0800_0000)
                                .spawn();
                        }
                    }
                }
                if !self.plugin_scan_note.is_empty() {
                    ui.text(&self.plugin_scan_note).text_sm().muted();
                }

                if self.plugin_list.is_empty() {
                    ui.empty("尚未发现已安装的插件")
                        .icon(IconName::Modules)
                        .description("将插件文件夹放入上述 plugins 目录后点击“重新扫描插件目录”");
                } else {
                    let plugins_snapshot = self.plugin_list.clone();
                    for p in plugins_snapshot {
                        let enabled = p.enabled;
                        ui.row()
                            .w_fill()
                            .justify_between()
                            .items_center()
                            .py(6)
                            .children(|ui| {
                                ui.column().gap(2).children(|ui| {
                                    ui.row().gap(8).items_center().children(|ui| {
                                        ui.text(&p.manifest.name).font_semibold();
                                        ui.badge(format!("v{}", p.manifest.version));
                                    });
                                    ui.text(format!(
                                        "作者：{} · {}",
                                        p.manifest.author, p.manifest.description
                                    ))
                                    .text_sm()
                                    .muted();
                                });
                                let mut en = enabled;
                                let label = if en { "已启用" } else { "已停用" };
                                if ui.switch(&mut en, label).changed() {
                                    if crate::plugins::set_plugin_enabled(&root, &p.manifest.id, en)
                                        .is_ok()
                                    {
                                        self.plugin_list = crate::plugins::scan_plugins(&root);
                                    }
                                }
                            });
                    }
                }
            });

            ui.card().w_fill().children(|ui| {
                ui.heading("原生插件 ABI 与原版 C# 插件兼容性");
                ui.text(crate::plugins::plugin_abi_help_text())
                    .text_sm()
                    .muted()
                    .selectable();
                if ui
                    .button("在 Python/Rust 中试用示例动态库扫描")
                    .ghost()
                    .small()
                    .clicked()
                {
                    self.plugin_list = crate::plugins::scan_plugins(&root);
                }
            });
        });
    }
}

impl App for HutaoApp {
    fn ui(&mut self, ui: &mut Ui<'_>) {
        let (light, dark) = self.themes();
        if !self.initial_page_done {
            self.initial_page_done = true;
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

                    // 右侧：离线重连 + 后台任务下拉（对应原版 TitleBar.RightHeader 两个 LiquidGlassButton）
                    if ui
                        .button("离线模式 · 重新连接")
                        .outline()
                        .small()
                        .w(164)
                        .icon(IconName::Refresh)
                        .clicked()
                    {
                        self.home_ann_auto_loaded = false;
                        self.ann_loading = true;
                        self.bridge
                            .start_fetch_announcements(ui.waker(), "cn_gf01".into(), false);
                        ui.toast("正在重新连接服务器...").primary();
                    }

                    let bg_task_btn = ui.button("后台任务 ⌄").outline().small().w(100);
                    let resp = bg_task_btn.response();
                    if resp.clicked() {
                        self.show_bg_tasks_panel = !self.show_bg_tasks_panel;
                    }
                    if self.show_bg_tasks_panel {
                        ui.popover(&resp).w(340).children(|ui| {
                            ui.text("后台任务").font_semibold();
                            ui.separator();
                            if self.fetch_in_flight {
                                ui.row().gap(6).items_center().children(|ui| {
                                    ui.spinner();
                                    ui.text(
                                        self.fetch_progress
                                            .as_ref()
                                            .map(|p| p.message.as_str())
                                            .unwrap_or("祈愿记录抓取中..."),
                                    )
                                    .text_sm();
                                });
                            } else {
                                ui.text("当前没有正在运行的抓取任务").text_sm().muted();
                            }
                            if self.note_loading {
                                ui.text("正在更新实时便笺...").text_sm();
                            }
                            if self.ann_loading {
                                ui.text("正在加载游戏公告...").text_sm();
                            }
                            ui.text("本地静态资源元数据已内嵌就绪").text_sm().muted();
                        });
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
                                Page::Backpack => ("背包物品", "UIIF 物品库存导入导出与评分"),
                                Page::Achievements => ("成就管理", "UIAF 成就档案与完成度统计"),
                                Page::Wiki => {
                                    ("资料百科", "角色资料、武器资料、圣遗物与怪物抗性查询")
                                }
                                Page::Cultivation => {
                                    ("养成计划", "角色/天赋/武器突破材料计算与计划管理")
                                }
                                Page::DailyNote => {
                                    ("实时便笺", "原粹树脂倒计时、委托、洞天宝钱与派遣")
                                }
                                Page::Services => {
                                    ("签到与公告", "每日签到、官方公告与前瞻直播兑换码")
                                }
                                Page::Account => ("胡桃通行证", "扫码登录、账号凭据与角色绑定"),
                                Page::Launch => ("启动游戏", "Unity 启动参数、预设与游戏时长统计"),
                                Page::Unlocker => {
                                    ("游戏注入解锁", "解锁帧率、FOV、去雾等画面与功能参数")
                                }
                                Page::Plugins => ("插件管理", "本地插件扫描、启停与插件目录"),
                                Page::Feedback => ("反馈中心", "环境诊断、日志导出与问题排查"),
                                Page::Settings => ("设置", "外观主题、主页卡片与本地数据档案"),
                                Page::Home => ("主页", ""),
                            };
                            if other != Page::Unlocker {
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
                                Page::Backpack => self.render_backpack(ui),
                                Page::Achievements => self.render_achievements(ui),
                                Page::Wiki => self.render_wiki(ui),
                                Page::Cultivation => self.render_cultivation(ui),
                                Page::DailyNote => self.render_note(ui),
                                Page::Services => self.render_services(ui),
                                Page::Account => self.render_account(ui),
                                Page::Launch => self.render_launch(ui),
                                Page::Unlocker => self.render_unlocker(ui),
                                Page::Plugins => self.render_plugins_page(ui),
                                Page::Feedback => self.render_feedback(ui),
                                Page::Settings => self.render_settings(ui),
                                Page::Home => {}
                            }
                        }
                    });
            });

            // 用户档案切换弹窗（原版 UserView 点击弹出角色列表）
            if ui.is_dialog_open("user-switcher-dialog") {
                ui.dialog("user-switcher-dialog")
                    .title("切换游戏角色 / 账号")
                    .children(|ui| {
                        ui.text("选择用于拉取实时便笺、深渊、角色面板的 UID：")
                            .text_sm()
                            .muted();
                        let uids: Vec<String> = {
                            let mut list: Vec<String> =
                                self.archives.iter().map(|a| a.uid.clone()).collect();
                            if !self.settings.uid_input.is_empty()
                                && !list.contains(&self.settings.uid_input)
                            {
                                list.insert(0, self.settings.uid_input.clone());
                            }
                            if list.is_empty() {
                                list.push("123456789".into());
                            }
                            list
                        };
                        for u in uids {
                            if ui.button(&u).w_fill().clicked() {
                                self.settings.uid_input = u.clone();
                                self.uid_filter = Some(u);
                                self.reload_archives_and_items();
                                self.save_settings();
                                self.show_user_switcher = false;
                                ui.close_dialog("user-switcher-dialog");
                            }
                        }
                        if ui
                            .button("前往账号管理（扫码登录）")
                            .primary()
                            .w_fill()
                            .clicked()
                        {
                            self.page = Page::Account;
                            self.show_user_switcher = false;
                            ui.close_dialog("user-switcher-dialog");
                        }
                    });
            }

            // 反馈页导出诊断文件对话框处理
            if self.feedback_export_requested {
                self.feedback_export_requested = false;
                ui.show_file_dialog(
                    "feedback-diag-export",
                    cpui::FileDialog::save_file().file_name("hutao_diagnostic.txt"),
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
            app.quit();
        }
    }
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

pub fn run_desktop(db: Arc<Database>, settings: AppSettings) -> Result<(), cpui::Error> {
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
    let mut options = Options::new("Snap.Ana · 安娜斯塔夏工具箱")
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
    let app = HutaoApp::new(db, settings);
    cpui::run(options, app)
}
