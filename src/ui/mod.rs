mod page_gacha;
mod page_home;
mod page_launch;
mod page_note;
mod page_settings;
pub mod shots;

use std::sync::Arc;
use std::time::{Duration, Instant};

use cpui::{App, AppControl, Color, IconName, Options, Theme, ToastPosition, Ui};

use crate::background::{CancelFlag, TaskBridge, TaskEvent};
use crate::config::{self, AppSettings};
use crate::dailynote::{format_duration, DailyNote};
use crate::gacha::{compute_all_summaries, FetchProgress, WishSummary};
use crate::models::{GachaArchive, GachaItem};
use crate::storage::Database;

pub const ACCENT_HEX: [u32; 6] = [0xe35345, 0xd97706, 0x2563eb, 0x16a34a, 0x7c3aed, 0xdb2777];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Page {
    Home,
    Gacha,
    Launch,
    DailyNote,
    Settings,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GachaTab {
    Overview,
    FiveStars,
    History,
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
    pub fetch_type_choice: usize, // 0 = 全部, 1..=5 = QUERY_TYPES
    pub is_lazy: bool,
    pub fetch_progress: Option<FetchProgress>,
    pub fetch_in_flight: bool,
    pub cancel: CancelFlag,
    pub gacha_search: String,
    pub five_star_filter: usize, // 0 全部, 1 UP, 2 非UP
    pub quality_filter: usize,   // 0 全部, 1 5星, 2 4星, 3 3星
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

    pub bridge: TaskBridge,
}

impl HutaoApp {
    pub fn new(db: Arc<Database>, settings: AppSettings) -> Self {
        let note = config::load_daily_note_cache(&db);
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
            bridge: TaskBridge::new(),
        };
        app.reload_archives_and_items();
        app.game_running = crate::launcher::is_game_running();
        app
    }

    pub fn themes(&self) -> (Theme, Theme) {
        let accent = Color::hex(ACCENT_HEX[self.settings.accent_index % ACCENT_HEX.len()]);
        let tune = |base: Theme| base.with_accent(accent).with_radius(8.0);
        (tune(Theme::light()), tune(Theme::dark()))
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
        let _ = self.settings.save(&self.db);
    }

    fn handle_events(&mut self, ui: &mut Ui<'_>) {
        for ev in self.bridge.drain() {
            match ev {
                TaskEvent::FetchProgress(p) => {
                    self.fetch_progress = Some(p);
                }
                TaskEvent::FetchDone(res) => {
                    self.fetch_in_flight = false;
                    self.fetch_progress = None;
                    match res {
                        Ok((n, loaded)) => {
                            let _ = loaded;
                            self.reload_archives_and_items();
                            ui.toast("祈愿记录更新完成")
                                .description(format!(
                                    "本次获取 {n} 条记录，已同步到本地 SQLite 数据库"
                                ))
                                .success();
                        }
                        Err(crate::error::AppError::Cancelled) => {
                            ui.toast("已取消抓取，本次未写入新记录").warning();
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
                            self.uid_input_sync(&note.uid);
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
                            .description(format!("识别 UIGF v{version}，{uids} 个 UID，共导入 {count} 条记录（重复自动去重）"))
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
                TaskEvent::ItemsRefreshed(_) => {
                    self.reload_archives_and_items();
                }
            }
        }
    }

    fn uid_input_sync(&mut self, uid: &str) {
        if self.settings.uid_input.trim().is_empty() {
            self.settings.uid_input = uid.to_string();
            self.save_settings();
        }
    }

    fn run_periodic(&mut self, ui: &mut Ui<'_>) {
        if self.fetch_in_flight || self.note_loading {
            ui.request_repaint_after(Duration::from_millis(300));
        }
        if self.last_game_check.elapsed() >= Duration::from_secs(8) {
            self.game_running = crate::launcher::is_game_running();
            self.last_game_check = Instant::now();
        }
        if self.settings.auto_refresh_note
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
        } else if self.note.is_some() {
            // 便笺页/首页每秒更新一次倒计时显示（不触发网络）
            ui.request_repaint_after(Duration::from_secs(1));
        }
    }

    fn render_sidebar(&mut self, ui: &mut Ui<'_>) {
        let t = ui.theme();
        ui.column()
            .w(224)
            .h_fill()
            .p(12)
            .gap(4)
            .bg(t.surface)
            .children(|ui| {
                // 品牌区
                ui.row()
                    .w_fill()
                    .px(8)
                    .py(10)
                    .gap(10)
                    .items_center()
                    .children(|ui| {
                        ui.column()
                            .w(36)
                            .h(36)
                            .center()
                            .rounded(10)
                            .bg(Color::hex(0xe35345))
                            .children(|ui| {
                                ui.text("胡")
                                    .text_color(Color::hex(0xffffff))
                                    .font_bold()
                                    .text_size(20.0);
                            });
                        ui.column().gap(0).children(|ui| {
                            ui.text("胡桃工具箱").font_bold().text_size(16.0);
                            ui.text("Rust · CPUI 重写版").muted().text_sm();
                        });
                    });
                ui.separator();

                ui.sidebar_label("主功能");
                ui.sidebar_item(&mut self.page, Page::Home, "总览")
                    .icon(IconName::Home);
                ui.sidebar_item(&mut self.page, Page::Gacha, "祈愿记录")
                    .icon(IconName::Star)
                    .badge(format!("{}", self.items.len()));
                ui.sidebar_item(&mut self.page, Page::Launch, "游戏启动")
                    .icon(IconName::Rocket);
                ui.sidebar_item(&mut self.page, Page::DailyNote, "实时便笺")
                    .icon(IconName::Clock);
                ui.spacer();
                ui.sidebar_label("系统");
                ui.sidebar_item(&mut self.page, Page::Settings, "设置与档案")
                    .icon(IconName::Settings);

                // 底部状态卡
                ui.column()
                    .w_fill()
                    .p(10)
                    .gap(4)
                    .rounded(8)
                    .bg(t.muted)
                    .children(|ui| {
                        ui.row().gap(6).items_center().children(|ui| {
                            ui.icon(if self.game_running {
                                IconName::Success
                            } else {
                                IconName::Circle
                            })
                            .size(14)
                            .text_color(if self.game_running {
                                t.success
                            } else {
                                t.muted_foreground
                            });
                            ui.text(if self.game_running {
                                "游戏运行中"
                            } else {
                                "游戏未运行"
                            })
                            .text_sm();
                        });
                        let uid_label = self.uid_filter.as_deref().unwrap_or("未选择 UID");
                        ui.text(format_args!("当前 UID：{uid_label}"))
                            .text_sm()
                            .muted();
                        if let Some(note) = &self.note {
                            ui.text(format_args!(
                                "树脂：{} / {}",
                                note.resin_now(),
                                note.max_resin
                            ))
                            .text_sm()
                            .text_color(t.accent);
                        }
                    });
            });
    }
}

impl App for HutaoApp {
    fn ui(&mut self, ui: &mut Ui<'_>) {
        if !self.initial_page_done {
            self.initial_page_done = true;
            // 首次启动时默认使用胡桃暖色主题
            let (light, dark) = self.themes();
            ui.set_themes(light, dark);
            ui.set_appearance(if self.settings.appearance_dark {
                cpui::Appearance::Dark
            } else {
                cpui::Appearance::Light
            });
            ui.set_toast_position(ToastPosition::BottomRight);
            ui.set_locale(cpui::Locale::zh_cn());
        } else {
            // 用户切换主题色/深浅色时保持同步（每帧轻量设置，CPUI 内部只在变化时触发重排）
            let (light, dark) = self.themes();
            ui.set_themes(light, dark);
        }

        self.handle_events(ui);
        self.run_periodic(ui);

        let bg = ui.theme().background;
        ui.row().w_fill().h_fill().bg(bg).children(|ui| {
            self.render_sidebar(ui);
            ui.column().w_fill().h_fill().children(|ui| {
                // 顶部页面标题栏
                let (title, subtitle, _icon) = match self.page {
                    Page::Home => ("总览", "账号状态、树脂与祈愿保底一览", IconName::Home),
                    Page::Gacha => (
                        "祈愿记录",
                        "抓取历史祈愿、统计出金概率、UIGF 互导",
                        IconName::Star,
                    ),
                    Page::Launch => (
                        "游戏启动",
                        "Unity 命令行参数配置与一键启动",
                        IconName::Rocket,
                    ),
                    Page::DailyNote => (
                        "实时便笺",
                        "米游社 DS 签名查询原粹树脂、委托、洞天宝钱",
                        IconName::Clock,
                    ),
                    Page::Settings => (
                        "设置与数据档案",
                        "外观主题、多 UID 档案管理与隐私安全",
                        IconName::Settings,
                    ),
                };
                ui.row()
                    .w_fill()
                    .px(24)
                    .py(16)
                    .justify_between()
                    .items_center()
                    .children(|ui| {
                        ui.column().gap(2).children(|ui| {
                            ui.title(title);
                            ui.text(subtitle).muted().text_sm();
                        });
                        ui.row().gap(8).items_center().children(|ui| {
                            if self.fetch_in_flight {
                                ui.spinner();
                                ui.text("祈愿抓取中...").text_sm().muted();
                            }
                            let theme_label = if self.settings.appearance_dark {
                                "切换浅色"
                            } else {
                                "切换深色"
                            };
                            if ui
                                .button(theme_label)
                                .ghost()
                                .icon(IconName::Contrast)
                                .clicked()
                            {
                                self.settings.appearance_dark = !self.settings.appearance_dark;
                                ui.set_appearance(if self.settings.appearance_dark {
                                    cpui::Appearance::Dark
                                } else {
                                    cpui::Appearance::Light
                                });
                                self.save_settings();
                            }
                        });
                    });
                ui.separator();

                match self.page {
                    Page::Home => self.render_home(ui),
                    Page::Gacha => self.render_gacha(ui),
                    Page::Launch => self.render_launch(ui),
                    Page::DailyNote => self.render_note(ui),
                    Page::Settings => self.render_settings(ui),
                }
            });
        });
    }

    fn update(&mut self, app: &mut AppControl<'_>) {
        // 默认行为：最后一个窗口关闭时退出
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

pub fn duration_text(secs: i64) -> String {
    format_duration(secs)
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
    let mut options = Options::new("胡桃工具箱 · Snap Hutao Rust")
        .size(1320, 840)
        .min_size(1080, 680)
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
