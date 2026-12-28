//! 原版「主页」仪表盘 1:1 复刻（对应原版 `AnnouncementPage.xaml` + 7 张 `HomeCard`）。
//!
//! 所有数据都来自真实来源，未登录/无数据时显示明确空态或引导登录，不伪造任何数字：
//! - 欢迎横幅（`GreetingText`：「旅行者，欢迎来到提瓦特大陆！」，右侧“前瞻直播兑换码”“刷新主页”按钮）；
//! - `ActivityCalendarGrid`：来自米游社 `act_calendar` 接口的真实卡池排期与活动倒计时；
//!   未登录/无活动日历时隐藏（与原版 `IsActivityCalendarPresented` 一致）；
//! - 7 张原版 `HomeAdaptiveCardHeight = 204` 卡片，顺序同 `InitializeDashboard()`：
//!   启动游戏 → 保底计数 → 成就统计 → 实时便笺 → 旅行者札记 → 日历 → 签到；
//! - 底部 `GameAnnouncementPivot`：活动公告 / 游戏公告 / 千星奇域。

use chrono::{Datelike, Local, NaiveDate, Weekday};
use cpui::{Color, IconName, Sizing, Ui};

use super::assets::{icon_source, material_icon_url, nav_img, quality_icon, remote_image};
use super::{scroll_gutter, HutaoApp, Page};
use crate::game_record::{ActCalendarData, ActCardPool, ActEntry, ActRewardItem};

/// 原版 `MaterialIds.cs` 的每日轮换表（取每组最高稀有度材料 ID）。
/// 周一/周四：自由、繁荣、浮世、诤言、公平、角逐、月光、慈爱 + 对应武器突破素材
pub const MON_THU_MATERIALS: &[u32] = &[
    104303, 104312, 104322, 104331, 104340, 104349, 104358, 104367, 114004, 114016, 114028, 114040,
    114052, 114064, 114076, 114088,
];
/// 周二/周五：抗争、勤劳、风雅、巧思、正义、焚燔、乐园、坚忍 + 对应武器突破素材
pub const TUE_FRI_MATERIALS: &[u32] = &[
    104306, 104315, 104325, 104334, 104343, 104352, 104361, 104370, 114008, 114020, 114032, 114044,
    114056, 114068, 114080, 114092,
];
/// 周三/周六：诗文、黄金、天光、笃行、秩序、纷争、浪迹、荣光 + 对应武器突破素材
pub const WED_SAT_MATERIALS: &[u32] = &[
    104309, 104318, 104328, 104337, 104346, 104355, 104364, 104373, 114012, 114024, 114036, 114048,
    114060, 114072, 114084, 114096,
];

impl HutaoApp {
    pub fn render_home(&mut self, ui: &mut Ui<'_>) {
        // 公告（免登录）首次自动拉取
        if !self.offline_mode && !self.home_ann_auto_loaded {
            self.home_ann_auto_loaded = true;
            if self.announcements.is_empty() && !self.ann_loading {
                self.ann_loading = true;
                self.bridge
                    .start_fetch_announcements(ui.waker(), "cn_gf01".into(), false);
            }
        }
        // 登录后自动拉取账号相关的首页真实数据（每个 UID+Cookie 组合一次，静默不弹 toast）
        if !self.offline_mode {
            match self.home_auto_key() {
                Some(key) => {
                    if self.home_auto_loaded_for.as_deref() != Some(key.as_str()) {
                        self.home_auto_loaded_for = Some(key);
                        let _ = self.trigger_home_fetch(ui.waker());
                    }
                }
                None => {
                    self.home_auto_loaded_for = None;
                }
            }
        }
        if self.home_calendar_day_offset.abs() > 7 {
            self.home_calendar_day_offset = 0;
        }

        let bg = ui.theme().background;
        let surface = ui.theme().surface;
        let border_c = ui.theme().border;
        let muted_c = ui.theme().muted;
        let logged_in = self.home_auto_key().is_some();
        let syncing = self.note_loading
            || self.sign_in_loading
            || self.home_calendar_loading
            || self.home_ledger_loading
            || self.home_profile_loading;

        let profile_line = self
            .player_profile
            .as_ref()
            .filter(|_| logged_in || self.offline_mode)
            .map(|p| {
                format!(
                    "{} · {} | Lv.{}",
                    p.nickname,
                    server_display_name(&p.uid),
                    p.level
                )
            });
        let banner_status: String = if let Some(err) = &self.home_auto_error {
            format!("部分数据同步失败：{err}")
        } else if self
            .player_profile
            .as_ref()
            .is_some_and(|p| p.stats_unavailable)
        {
            "战绩接口受米游社风控限制（5003），已显示基础信息；成就/探索统计暂不可用，可稍后重试"
                .into()
        } else if syncing && profile_line.is_none() {
            "正在同步米游社账号数据…".into()
        } else if let Some(line) = profile_line {
            line
        } else if self.offline_mode {
            "离线模式：不会请求网络数据".into()
        } else if !logged_in {
            "尚未绑定米游社账号 · 点击左下角头像登录后自动显示实时数据".into()
        } else {
            String::new()
        };
        let banner_error = self.home_auto_error.is_some()
            || self
                .player_profile
                .as_ref()
                .is_some_and(|p| p.stats_unavailable);

        scroll_gutter(ui).fill().p(16).gap(14).bg(bg).children(|ui| {
            // ── 1. 欢迎横幅（原版 GreetingText） ──
            ui.row()
                .w_fill()
                .h(64)
                .px(16)
                .rounded(8)
                .bg(surface)
                .border(1, border_c)
                .items_center()
                .justify_between()
                .children(|ui| {
                    ui.column().gap(2).min_w(0).children(|ui| {
                        ui.text("旅行者，欢迎来到提瓦特大陆！")
                            .text_size(20.0)
                            .font_semibold();
                        if !banner_status.is_empty() {
                            if banner_error {
                                ui.text(banner_status.clone())
                                    .text_size(11.0)
                                    .text_color(Color::hex(0xc2410c))
                                    .truncate();
                            } else {
                                ui.text(banner_status.clone())
                                    .text_size(11.0)
                                    .muted()
                                    .truncate();
                            }
                        }
                    });
                    ui.row().gap(8).items_center().children(|ui| {
                        if self.game_running {
                            ui.badge("游戏运行中").success();
                        }
                        if ui
                            .button("前瞻直播兑换码")
                            .ghost()
                            .small()
                            .icon(IconName::Star)
                            .clicked()
                        {
                            self.services_tab = 2;
                            self.page = Page::Services;
                            if self.livestream_codes.is_empty() && !self.offline_blocked(ui) {
                                self.bridge.start_fetch_livestream_codes(ui.waker());
                            }
                        }
                        if ui
                            .button("刷新主页")
                            .ghost()
                            .small()
                            .icon(IconName::Refresh)
                            .clicked()
                        {
                            if !self.offline_blocked(ui) {
                                self.ann_loading = true;
                                self.bridge.start_fetch_announcements(
                                    ui.waker(),
                                    "cn_gf01".into(),
                                    false,
                                );
                                if self.home_auto_key().is_some() {
                                    if self.trigger_home_fetch(ui.waker()) {
                                        ui.toast("正在刷新主页数据…").primary();
                                    }
                                } else {
                                    ui.toast("请先绑定米游社账号")
                                        .description(
                                            "点击左下角头像扫码登录，或填入 Cookie 与 UID 后自动加载实时数据",
                                        )
                                        .warning()
                                        .duration(std::time::Duration::from_secs(8));
                                }
                            }
                        }
                    });
                });

            // ── 2. 活动日历区：来自真实 act_calendar 接口（无数据时隐藏，与原版一致） ──
            if let Some(cal) = self.act_calendar.clone() {
                if !cal.pools.is_empty() || !cal.acts.is_empty() {
                    self.render_activity_calendar_section(ui, &cal, surface, border_c, muted_c);
                }
            } else if logged_in && self.home_calendar_loading {
                ui.row()
                    .w_fill()
                    .h(96)
                    .rounded(8)
                    .bg(surface)
                    .border(1, border_c)
                    .center()
                    .gap(8)
                    .children(|ui| {
                        super::assets::loading_spinner(ui, 18.0);
                        ui.text("正在加载当期祈愿与活动日历...")
                            .muted()
                            .text_sm();
                    });
            }

            // ── 3. 7 张原版 HomeCards（204px 高） ──
            ui.grid(290.0)
                .w_fill()
                .gap(12)
                .items_start()
                .children(|ui| {
                    self.home_card_launch(ui, surface, border_c, muted_c, logged_in);
                    self.home_card_pity(ui, surface, border_c, muted_c);
                    self.home_card_achievement(ui, surface, border_c);
                    self.home_card_daily_note(ui, surface, border_c, muted_c, logged_in);
                    self.home_card_travelers_diary(ui, surface, border_c, muted_c, logged_in);
                    self.home_card_calendar(ui, surface, border_c, muted_c);
                    self.home_card_signin(ui, surface, border_c, muted_c, logged_in);
                });

            // ── 4. 底部公告 Pivot ──
            ui.column().w_fill().gap(10).children(|ui| {
                ui.row().w_fill().gap(4).items_center().children(|ui| {
                    for (idx, label) in [
                        (0usize, "活动公告"),
                        (1usize, "游戏公告"),
                        (2usize, "千星奇域"),
                    ] {
                        let active = self.home_ann_tab == idx;
                        if ui
                            .button(label)
                            .ghost()
                            .when(active, |b| b.primary())
                            .small()
                            .clicked()
                        {
                            self.home_ann_tab = idx;
                            if self.announcements.is_empty() && !self.offline_blocked(ui) {
                                self.ann_loading = true;
                                self.bridge.start_fetch_announcements(
                                    ui.waker(),
                                    "cn_gf01".into(),
                                    false,
                                );
                            }
                        }
                    }
                    ui.spacer();
                    if ui.button("查看全部公告 →").link().small().clicked() {
                        self.services_tab = 1;
                        self.page = Page::Services;
                    }
                });

                if self.offline_mode && self.announcements.is_empty() {
                    ui.column()
                        .w_fill()
                        .p(20)
                        .rounded(8)
                        .bg(surface)
                        .border(1, border_c)
                        .children(|ui| {
                            ui.text("离线模式：公告区未发起网络请求（点击右上角「离线模式 · 重新连接」恢复联网后拉取）")
                                .muted()
                                .text_sm();
                        });
                } else if self.ann_loading && self.announcements.is_empty() {
                    ui.row().w_fill().p(24).center().gap(8).children(|ui| {
                        super::assets::loading_spinner(ui, 18.0);
                        ui.text("正在拉取游戏公告...").muted();
                    });
                } else if self.announcements.is_empty() {
                    ui.column().w_fill().p(12).children(|ui| {
                        ui.text("暂无公告内容（点击上方“刷新主页”联网拉取）")
                            .muted()
                            .text_sm();
                    });
                } else {
                    // 官方公告 type_id：1=活动公告，2=游戏公告，26=千星奇域（按原版分组顺序显示）
                    let filtered: Vec<crate::announcement::AnnouncementItem> = self
                        .announcements
                        .iter()
                        .filter(|a| match self.home_ann_tab {
                            0 => a.type_id == 1 || a.type_label == "活动公告",
                            1 => a.type_id == 2 || a.type_label == "游戏公告",
                            _ => a.type_id == 26 || a.type_label.contains("千星"),
                        })
                        .take(6)
                        .cloned()
                        .collect();
                    if filtered.is_empty() {
                        ui.column().w_fill().p(12).children(|ui| {
                            ui.text("该分类暂无公告").muted().text_sm();
                        });
                    } else {
                        ui.grid(300.0).w_fill().gap(12).children(|ui| {
                            for ann in &filtered {
                                let ann_id = ann.id;
                                let title = ann.title.clone();
                                let subtitle = ann.subtitle.clone();
                                let time = format!("{} 至 {}", ann.start_time, ann.end_time);
                                let banner_url = ann.banner.clone();
                                let card = ui
                                    .container(
                                        cpui::Style::column()
                                            .w_fill()
                                            .h(196)
                                            .rounded(8)
                                            .bg(surface)
                                            .border(1, border_c)
                                            .overflow_hidden(),
                                    )
                                    .children_with_response(|ui| {
                                        ui.column()
                                            .w_fill()
                                            .h(140)
                                            .bg(Color::hex(0xeae4de))
                                            .children(|ui| {
                                                remote_image(ui, &banner_url, 320.0, 140.0, 0xeae4de);
                                            });
                                        ui.column().w_fill().h(56).p(6).gap(2).children(|ui| {
                                            ui.text(if subtitle.is_empty() {
                                                &title
                                            } else {
                                                &subtitle
                                            })
                                            .text_sm()
                                            .font_medium()
                                            .truncate();
                                            ui.text(time)
                                                .text_size(11.0)
                                                .muted()
                                                .truncate();
                                        });
                                    })
                                    .1;
                                if card.clicked() {
                                    self.services_tab = 1;
                                    self.selected_ann_id = ann_id;
                                    self.selected_ann_index = Some(0);
                                    if self.offline_blocked(ui) {
                                        self.selected_ann_content =
                                            format!("{} — {}\n\n离线模式下不加载公告正文", title, subtitle);
                                    } else {
                                        self.selected_ann_content =
                                            format!("{} — {}\n\n正在加载公告正文...", title, subtitle);
                                        self.bridge.start_fetch_ann_content(
                                            ui.waker(),
                                            ann_id,
                                            "cn_gf01".into(),
                                            false,
                                        );
                                    }
                                    self.page = Page::Services;
                                }
                            }
                        });
                    }
                }
            });
        });
    }

    /// 渲染原版 `ActivityCalendarGrid`（左列卡池排期 + 右侧活动倒计时网格），数据来自 `act_calendar` 接口。
    fn render_activity_calendar_section(
        &mut self,
        ui: &mut Ui<'_>,
        cal: &ActCalendarData,
        surface: Color,
        border_c: Color,
        muted_c: Color,
    ) {
        let now = chrono::Utc::now().timestamp();
        ui.row()
            .w_fill()
            .h(356)
            .p(8)
            .gap(10)
            .rounded(8)
            .bg(surface)
            .border(1, border_c)
            .items_start()
            .children(|ui| {
                ui.column()
                    .w(Sizing::Grow(0.44))
                    .min_w(300)
                    .h_fill()
                    .gap(8)
                    .children(|ui| {
                        for pool in cal.pools.iter().take(3) {
                            render_card_pool(ui, pool, cal, surface, border_c);
                        }
                    });

                ui.column()
                    .w(Sizing::Grow(0.56))
                    .min_w(0)
                    .h_fill()
                    .children(|ui| {
                        let acts: Vec<&ActEntry> = cal
                            .acts
                            .iter()
                            .filter(|a| a.start_timestamp > 0 && a.end_timestamp > 0)
                            .take(6)
                            .collect();
                        ui.grid(290.0).w_fill().gap(8).children(|ui| {
                            for act in acts {
                                let target_tab = act_target_endgame_tab(&act.act_type);
                                let resp = ui
                                    .container(
                                        cpui::Style::column()
                                            .w_fill()
                                            .h(106)
                                            .rounded(6)
                                            .bg(muted_c)
                                            .border(1, border_c)
                                            .p(8)
                                            .gap(4),
                                    )
                                    .children_with_response(|ui| {
                                        ui.row().w_fill().items_center().gap(6).children(|ui| {
                                            ui.column().w_fill().min_w(0).gap(3).children(|ui| {
                                                ui.text(&act.name)
                                                    .font_medium()
                                                    .text_sm()
                                                    .truncate();
                                                ui.text(act_countdown_text(act, cal, now))
                                                    .text_size(12.0)
                                                    .muted()
                                                    .truncate();
                                            });
                                            if let Some(reward) = act.rewards.first() {
                                                let icon_url = resolve_reward_icon_url(reward);
                                                ui.column().w(44).gap(1).items_center().children(
                                                    |ui| {
                                                        let bmp = if icon_url.is_empty() {
                                                            None
                                                        } else {
                                                            crate::ui::load_icon_cached(
                                                                ui, &icon_url,
                                                            )
                                                        };
                                                        ui.column()
                                                            .w(32)
                                                            .h(32)
                                                            .center()
                                                            .rounded(5)
                                                            .bg(Color::hex(0x7a6354))
                                                            .children(|ui| {
                                                                if let Some(b) = bmp {
                                                                    ui.image(&b).size(28, 28);
                                                                } else {
                                                                    nav_img(
                                                                        ui,
                                                                        "nav:primogem",
                                                                        22.0,
                                                                    );
                                                                }
                                                            });
                                                        if reward.num > 0 {
                                                            ui.text(format_args!("{}", reward.num))
                                                                .text_size(10.0)
                                                                .muted();
                                                        }
                                                    },
                                                );
                                            } else {
                                                ui.column()
                                                    .w(32)
                                                    .h(32)
                                                    .center()
                                                    .rounded(5)
                                                    .bg(Color::hex(0x7a6354))
                                                    .children(|ui| {
                                                        nav_img(ui, "nav:primogem", 22.0);
                                                    });
                                            }
                                            ui.column().w(86).items_center().children(|ui| {
                                                ui.text(act_status_text(act, now))
                                                    .text_sm()
                                                    .text_align(cpui::Align::Center);
                                            });
                                        });
                                        ui.separator();
                                        ui.text(act_range_text(act))
                                            .text_size(11.0)
                                            .muted()
                                            .w_fill()
                                            .text_align(cpui::Align::Center)
                                            .truncate();
                                    })
                                    .1;
                                if resp.clicked() {
                                    self.endgame_tab = target_tab;
                                    self.page = Page::Endgame;
                                }
                            }
                        });
                    });
            });
    }

    fn home_card_launch(
        &mut self,
        ui: &mut Ui<'_>,
        surface: Color,
        border_c: Color,
        muted_c: Color,
        logged_in: bool,
    ) {
        let mut do_launch = false;
        // 未登录（无 UID/Cookie）时不展示缓存资料；离线/演示模式保留已载入的演示档案
        let profile = self
            .player_profile
            .as_ref()
            .filter(|p| !p.nickname.is_empty() && (logged_in || self.offline_mode));
        let show_profile = profile.is_some();
        let loading = self.home_profile_loading;
        let account_avatar = self
            .active_account()
            .map(|a| a.avatar_url)
            .unwrap_or_default();
        let (nickname, desc, avatar_url, game_avatar_url) = match profile {
            Some(p) => (
                p.nickname.clone(),
                format!("{} | Lv.{}", server_display_name(&p.uid), p.level),
                if p.avatar_url.trim().is_empty() {
                    account_avatar.clone()
                } else {
                    p.avatar_url.clone()
                },
                p.game_avatar_url.clone(),
            ),
            None if logged_in && loading => (
                "正在获取角色信息…".to_string(),
                "同步中".to_string(),
                account_avatar.clone(),
                String::new(),
            ),
            None if logged_in => (
                "暂无角色信息".to_string(),
                "点击刷新主页重试".to_string(),
                account_avatar.clone(),
                String::new(),
            ),
            None => (
                "未登录米游社账号".to_string(),
                "点击左下角头像完成米游社登录".to_string(),
                String::new(),
                String::new(),
            ),
        };
        let card = ui
            .container(
                cpui::Style::column()
                    .w_fill()
                    .h(204)
                    .rounded(8)
                    .bg(surface)
                    .border(1, border_c),
            )
            .children_with_response(|ui| {
                ui.row()
                    .w_fill()
                    .h(44)
                    .px(12)
                    .gap(8)
                    .items_center()
                    .children(|ui| {
                        ui.icon(IconName::Play).size(20);
                        ui.text("启动游戏").font_medium();
                    });
                ui.row()
                    .w_fill()
                    .px(12)
                    .py(6)
                    .gap(10)
                    .items_center()
                    .rounded(6)
                    .bg(muted_c)
                    .children(|ui| {
                        super::assets::user_avatar(
                            ui,
                            &avatar_url,
                            &game_avatar_url,
                            show_profile,
                            self.offline_mode,
                        );
                        ui.column().w_fill().min_w(0).gap(2).children(|ui| {
                            ui.text(nickname).font_medium().text_sm().truncate();
                            ui.text(desc).text_sm().muted().truncate();
                        });
                    });
                ui.column().w_fill().h_fill().p(10).pt(6).children(|ui| {
                    let label = if self.game_running {
                        "游戏运行中"
                    } else {
                        "启动游戏"
                    };
                    if ui
                        .button(label)
                        .outline()
                        .large()
                        .w_fill()
                        .disabled(self.game_running)
                        .clicked()
                    {
                        do_launch = true;
                    }
                });
            })
            .1;
        if card.clicked() && !do_launch {
            self.page = Page::Launch;
        }
        if do_launch {
            if self.should_inject_on_launch() {
                self.launch_with_injection(ui);
            } else {
                self.try_launch_game(ui);
            }
        }
    }

    fn home_card_pity(
        &mut self,
        ui: &mut Ui<'_>,
        surface: Color,
        border_c: Color,
        _muted_c: Color,
    ) {
        let uid_text = self.account_uid().or_else(|| self.uid_filter.clone());
        // 按原版卡池代码查找本地祈愿统计：301 角色活动、302 神铸赋形（武器活动）、200 奔行世间（常驻）
        let find = |code: u32, hard_default: i32| -> (i32, i32, i32) {
            self.summaries
                .iter()
                .find(|s| s.query_type == code)
                .map(|s| {
                    (
                        s.pity_five,
                        s.pity_four,
                        if s.hard_pity_five > 0 {
                            s.hard_pity_five
                        } else {
                            hard_default
                        },
                    )
                })
                .unwrap_or((0, 0, hard_default))
        };
        let (c5, c4, ch) = find(301, 90);
        let (w5, w4, wh) = find(302, 80);
        let (n5, n4, nh) = find(200, 90);

        let card = ui
            .container(
                cpui::Style::column()
                    .w_fill()
                    .h(204)
                    .rounded(8)
                    .bg(surface)
                    .border(1, border_c),
            )
            .children_with_response(|ui| {
                ui.row()
                    .w_fill()
                    .h(44)
                    .px(12)
                    .items_center()
                    .justify_between()
                    .children(|ui| {
                        ui.row().gap(8).items_center().children(|ui| {
                            nav_img(ui, "nav:gacha", 22.0);
                            ui.text("保底计数").font_medium();
                        });
                        ui.text(uid_text.unwrap_or_else(|| "未绑定 UID".into()))
                            .text_sm()
                            .muted();
                    });
                ui.row().w_fill().gap(6).px(10).children(|ui| {
                    pity_column(ui, "角色活动", c5, c4, ch);
                    pity_column(ui, "神铸赋形", w5, w4, wh);
                    pity_column(ui, "奔行世间", n5, n4, nh);
                });
                ui.row()
                    .w_fill()
                    .justify_center()
                    .pt(4)
                    .gap(4)
                    .items_center()
                    .children(|ui| {
                        let total_pulls: i32 = self
                            .summaries
                            .iter()
                            .find(|s| s.query_type == 301)
                            .map(|s| s.total_pulls)
                            .unwrap_or(0);
                        if total_pulls == 0 {
                            ui.text("暂无祈愿数据（导入或抓取后自动统计）")
                                .text_size(11.0)
                                .muted();
                        } else {
                            ui.text(format_args!("角色活动池累计 {total_pulls} 抽"))
                                .text_size(11.0)
                                .muted();
                        }
                    });
            })
            .1;
        if card.clicked() {
            self.page = Page::Gacha;
        }
    }

    fn home_card_achievement(&mut self, ui: &mut Ui<'_>, surface: Color, border_c: Color) {
        let stats =
            crate::interchange::compute_achievement_stats(&self.current_achievement_items());
        let card = ui
            .container(
                cpui::Style::column()
                    .w_fill()
                    .h(204)
                    .rounded(8)
                    .bg(surface)
                    .border(1, border_c),
            )
            .children_with_response(|ui| {
                ui.column()
                    .w_fill()
                    .h_fill()
                    .center()
                    .gap(6)
                    .children(|ui| {
                        nav_img(ui, "nav:achievement", 80.0);
                        ui.text("成就管理").font_medium();
                        if stats.reward_taken + stats.finished > 0 {
                            ui.text(format_args!(
                                "已完成 {} 项",
                                stats.finished + stats.reward_taken
                            ))
                            .text_sm()
                            .muted();
                        }
                    });
            })
            .1;
        if card.clicked() {
            self.page = Page::Achievements;
        }
    }

    fn home_card_daily_note(
        &mut self,
        ui: &mut Ui<'_>,
        surface: Color,
        border_c: Color,
        _muted_c: Color,
        logged_in: bool,
    ) {
        let uid = self.account_uid();
        let note_valid = self
            .note
            .clone()
            .filter(|n| uid.as_deref().map(|u| n.uid == u).unwrap_or(true));
        let loading = self.note_loading;
        let card = ui
            .container(
                cpui::Style::column()
                    .w_fill()
                    .h(204)
                    .rounded(8)
                    .bg(surface)
                    .border(1, border_c),
            )
            .children_with_response(|ui| {
                ui.column()
                    .w_fill()
                    .h_fill()
                    .center()
                    .gap(6)
                    .children(|ui| {
                        nav_img(ui, "nav:dailynote", 80.0);
                        ui.text("实时便笺").font_medium();
                        if let Some(n) = &note_valid {
                            ui.text(format_args!("树脂 {} / {}", n.resin_now(), n.max_resin))
                                .text_sm()
                                .muted();
                        } else if loading {
                            ui.row().gap(6).items_center().children(|ui| {
                                super::assets::loading_spinner(ui, 18.0);
                                ui.text("正在获取实时便笺...").text_sm().muted();
                            });
                        } else if logged_in {
                            ui.text("暂无实时便笺数据").text_sm().muted();
                        } else {
                            ui.text("绑定账号后显示").text_sm().muted();
                        }
                    });
            })
            .1;
        if card.clicked() {
            self.page = Page::DailyNote;
        }
    }

    fn home_card_travelers_diary(
        &mut self,
        ui: &mut Ui<'_>,
        surface: Color,
        border_c: Color,
        muted_c: Color,
        _logged_in: bool,
    ) {
        let uid_text = self.account_uid();
        let report = self.ledger_report.clone();
        let loading = self.home_ledger_loading;
        let (day_p, day_m, mon_p, mon_m) = match &report {
            Some(r) => (
                Some(r.day_primogem),
                Some(r.day_mora),
                Some(r.current_primogem),
                Some(r.current_mora),
            ),
            None => (None, None, None, None),
        };
        let card = ui
            .container(
                cpui::Style::column()
                    .w_fill()
                    .h(204)
                    .rounded(8)
                    .bg(surface)
                    .border(1, border_c),
            )
            .children_with_response(|ui| {
                ui.row()
                    .w_fill()
                    .h(44)
                    .px(12)
                    .items_center()
                    .justify_between()
                    .children(|ui| {
                        ui.row().gap(8).items_center().children(|ui| {
                            nav_img(ui, "nav:diary_logo", 26.0);
                            ui.text("旅行者札记").font_medium();
                        });
                        if let Some(uid) = &uid_text {
                            ui.text(uid).text_sm().muted();
                        }
                    });
                ui.column().w_fill().gap(8).px(12).pt(2).children(|ui| {
                    diary_section(ui, "今日", day_p, day_m, muted_c);
                    diary_section(ui, "本月", mon_p, mon_m, muted_c);
                    if report.is_none() {
                        ui.text(if loading {
                            "正在加载旅行者札记..."
                        } else {
                            "暂无札记数据（绑定账号后自动加载）"
                        })
                        .text_size(11.0)
                        .muted()
                        .w_fill()
                        .text_align(cpui::Align::Center);
                    }
                });
            })
            .1;
        if card.clicked() {
            self.endgame_tab = 3;
            self.page = Page::Endgame;
        }
    }

    fn home_card_calendar(
        &mut self,
        ui: &mut Ui<'_>,
        surface: Color,
        border_c: Color,
        muted_c: Color,
    ) {
        let today = Local::now().date_naive();
        let days_from_monday = today.weekday().num_days_from_monday() as i64;
        let monday = today - chrono::Duration::days(days_from_monday);
        let week_dates: Vec<NaiveDate> =
            (0..7).map(|i| monday + chrono::Duration::days(i)).collect();

        let mut selected_date = today + chrono::Duration::days(self.home_calendar_day_offset);
        if !week_dates.contains(&selected_date) {
            selected_date = today;
            self.home_calendar_day_offset = 0;
        }
        let mut new_selected = selected_date;

        let card = ui
            .container(
                cpui::Style::column()
                    .w_fill()
                    .h(204)
                    .rounded(8)
                    .bg(surface)
                    .border(1, border_c),
            )
            .children_with_response(|ui| {
                ui.row()
                    .w_fill()
                    .h(46)
                    .px(8)
                    .gap(3)
                    .items_center()
                    .children(|ui| {
                        for date in &week_dates {
                            let selected = *date == selected_date;
                            let bg = if selected { muted_c } else { surface };
                            let bc = if selected {
                                Color::hex(0xd8d2e0)
                            } else {
                                surface
                            };
                            let clicked = ui
                                .container(
                                    cpui::Style::column()
                                        .w(Sizing::Grow(1.0))
                                        .h(42)
                                        .rounded(6)
                                        .bg(bg)
                                        .border(1, bc)
                                        .items_center()
                                        .justify_center(),
                                )
                                .children_with_response(|ui| {
                                    ui.text(format_args!("{}", date.day()))
                                        .text_sm()
                                        .font_medium();
                                    ui.text(weekday_cn(date.weekday())).text_size(11.0).muted();
                                })
                                .1;
                            if clicked.clicked() {
                                new_selected = *date;
                            }
                        }
                    });
                ui.column().w_fill().gap(5).px(10).pt(4).children(|ui| {
                    let store = crate::metadata::MetadataStore::get();
                    let avatars =
                        store.avatars_with_birthday(new_selected.month(), new_selected.day());
                    if avatars.is_empty() {
                        ui.row()
                            .w_fill()
                            .h(28)
                            .rounded(6)
                            .bg(muted_c)
                            .center()
                            .children(|ui| {
                                ui.text("当天没有角色过生日").text_sm().muted();
                            });
                    } else {
                        ui.flow().gap(4).h(28).items_center().children(|ui| {
                            for a in avatars.iter().take(4) {
                                ui.badge(format_args!("生日 {}", a.name)).primary();
                            }
                        });
                    }

                    // 原版日历卡下方展示当天可刷取的天赋书与武器突破素材（周日/全开期间显示全部可挑战）
                    let mats = daily_materials(new_selected.weekday());
                    if mats.is_empty() {
                        ui.row()
                            .w_fill()
                            .h(30)
                            .rounded(6)
                            .bg(muted_c)
                            .center()
                            .children(|ui| {
                                ui.text("全部材料副本均可挑战").text_sm().muted();
                            });
                    } else {
                        ui.flow().gap(4).pt(2).children(|ui| {
                            for id in mats {
                                remote_image(ui, &material_icon_url(*id), 24.0, 24.0, 0xe8dcc8);
                            }
                        });
                    }
                });
            })
            .1;
        if new_selected != selected_date {
            self.home_calendar_day_offset = (new_selected - today).num_days();
        }
    }

    fn home_card_signin(
        &mut self,
        ui: &mut Ui<'_>,
        surface: Color,
        border_c: Color,
        muted_c: Color,
        logged_in: bool,
    ) {
        let today = Local::now();
        let account_uid = self.account_uid();
        // 只采用与当前账号 UID 匹配的签到状态，避免切换账号后残留旧数据
        let status = self
            .sign_in_status
            .as_ref()
            .filter(|s| account_uid.as_deref().map(|u| u == s.uid).unwrap_or(true))
            .cloned();
        let loading = self.sign_in_loading;
        let month_num = status
            .as_ref()
            .and_then(|s| parse_month_number(&s.month))
            .unwrap_or_else(|| today.month());
        let month_cn = month_cn(month_num);
        let title = match &status {
            Some(s) => format!("{month_cn} 累计签到 {} 天", s.total_sign_day),
            None => format!("{month_cn} 累计签到 — 天"),
        };
        let uid_text = account_uid.or_else(|| status.as_ref().map(|s| s.uid.clone()));
        let signed = status.as_ref().map(|s| s.today_is_sign).unwrap_or(false);

        let mut do_sign = false;
        let mut do_resign = false;
        let _card = ui
            .container(
                cpui::Style::column()
                    .w_fill()
                    .h(204)
                    .rounded(8)
                    .bg(surface)
                    .border(1, border_c),
            )
            .children_with_response(|ui| {
                ui.row()
                    .w_fill()
                    .h(44)
                    .px(12)
                    .items_center()
                    .justify_between()
                    .children(|ui| {
                        ui.row().gap(8).items_center().children(|ui| {
                            nav_img(ui, "nav:checkin", 22.0);
                            ui.text(title.clone()).text_sm().font_medium().truncate();
                        });
                        if let Some(uid) = &uid_text {
                            if !uid.is_empty() {
                                ui.text(uid).text_sm().muted();
                            }
                        }
                    });

                if let Some(s) = &status {
                    if !s.awards.is_empty() {
                        let today_day = today.day() as i32;
                        let n = s.awards.len() as i32;
                        let start_day = (today_day - 3).clamp(1, (n - 6).max(1));
                        ui.row().w_fill().gap(4).px(10).py(4).children(|ui| {
                            for offset in 0..7 {
                                let day = start_day + offset;
                                let award = s.awards.iter().find(|a| a.day == day);
                                ui.column()
                                    .w(Sizing::Grow(1.0))
                                    .gap(4)
                                    .items_center()
                                    .children(|ui| {
                                        if let Some(a) = award {
                                            let received = a.received || a.day <= s.total_sign_day;
                                            let opacity = if received { 0.42 } else { 1.0 };
                                            ui.column()
                                                .w(40)
                                                .h(40)
                                                .center()
                                                .rounded(5)
                                                .bg(muted_c)
                                                .opacity(opacity)
                                                .children(|ui| {
                                                    let bmp = if a.icon.starts_with("http") {
                                                        crate::ui::load_icon_cached(ui, &a.icon)
                                                    } else {
                                                        None
                                                    };
                                                    if let Some(b) = bmp {
                                                        ui.image(&b).size(28, 28);
                                                    } else {
                                                        nav_img(ui, award_asset(&a.name), 28.0);
                                                    }
                                                });
                                            ui.text(format_args!("{}", a.day))
                                                .text_size(11.0)
                                                .muted();
                                        } else {
                                            ui.column()
                                                .w(40)
                                                .h(40)
                                                .rounded(5)
                                                .bg(muted_c)
                                                .opacity(0.4)
                                                .children(|_| {});
                                            ui.text(format_args!("{day}")).text_size(11.0).muted();
                                        }
                                    });
                            }
                        });
                    } else {
                        placeholder_awards(ui, today, muted_c);
                    }
                } else if loading {
                    ui.row().w_fill().h(72).center().gap(8).children(|ui| {
                        super::assets::loading_spinner(ui, 18.0);
                        ui.text("正在获取签到状态与奖励...").text_sm().muted();
                    });
                } else {
                    placeholder_awards(ui, today, muted_c);
                    ui.column().w_fill().pt(2).children(|ui| {
                        ui.text(if logged_in {
                            "暂无签到数据（点击刷新主页重试）"
                        } else {
                            "绑定米游社账号后查看本月签到奖励"
                        })
                        .text_size(11.0)
                        .muted()
                        .w_fill()
                        .text_align(cpui::Align::Center);
                    });
                }

                ui.row()
                    .w_fill()
                    .gap(8)
                    .px(12)
                    .pt(6)
                    .items_center()
                    .children(|ui| {
                        if signed {
                            if ui
                                .button("✓  签到")
                                .outline()
                                .w_fill()
                                .disabled(true)
                                .clicked()
                            {
                                do_sign = true;
                            }
                        } else if ui
                            .button("签到")
                            .primary()
                            .w_fill()
                            .disabled(loading)
                            .clicked()
                        {
                            do_sign = true;
                        }
                        if ui.button("补签").outline().w_fill().clicked() {
                            do_resign = true;
                        }
                    });
            })
            .1;

        if do_sign {
            if self.offline_blocked(ui) {
                // 离线模式下不发起签到请求
            } else if self.settings.cookie.trim().is_empty()
                || self.settings.uid_input.trim().is_empty()
            {
                self.page = Page::Services;
                self.services_tab = 0;
                ui.toast("请先点击左下角头像完成米游社登录，或在实时便笺页填写账号凭据")
                    .warning();
            } else if let Ok(acc) = self.build_hoyolab_account() {
                self.sign_in_loading = true;
                self.bridge.start_perform_sign_in(ui.waker(), acc, false);
            }
        }
        if do_resign {
            self.services_tab = 0;
            self.page = Page::Services;
            ui.toast("补签说明")
                .description("补签需消耗补签卡；如遇风控请在米游社网页完成验证后重试。")
                .primary()
                .duration(std::time::Duration::from_secs(6));
        }
        if _card.clicked() && !do_sign && !do_resign {
            self.services_tab = 0;
            self.page = Page::Services;
        }
    }
}

fn render_card_pool(
    ui: &mut Ui<'_>,
    pool: &ActCardPool,
    cal: &ActCalendarData,
    surface: Color,
    border_c: Color,
) {
    let remaining = cal.remaining_seconds(pool.countdown_seconds, pool.end_timestamp);
    let countdown = if remaining > 0 {
        format!("剩余时间：{}", format_countdown(remaining))
    } else {
        "剩余时间：即将结束".into()
    };
    let duration = format!(
        "{} 至 {}",
        format_local_ts(pool.start_timestamp),
        format_local_ts(pool.end_timestamp)
    );
    ui.column()
        .w_fill()
        .h(106)
        .rounded(6)
        .bg(surface)
        .border(1, border_c)
        .children(|ui| {
            ui.row()
                .w_fill()
                .px(8)
                .pt(5)
                .items_center()
                .justify_between()
                .children(|ui| {
                    ui.row().gap(6).items_center().min_w(0).children(|ui| {
                        if !pool.version_name.is_empty() {
                            ui.column()
                                .px(4)
                                .py(1)
                                .rounded(3)
                                .bg(Color::hex(0xcfe5fb))
                                .children(|ui| {
                                    ui.text(&pool.version_name)
                                        .text_size(10.0)
                                        .font_semibold()
                                        .text_color(Color::hex(0x1f4e79));
                                });
                        }
                        ui.text(&pool.pool_name).text_sm().font_medium().truncate();
                    });
                    ui.text(countdown).text_size(11.0).muted().truncate();
                });
            ui.row().w_fill().px(8).py(4).gap(6).children(|ui| {
                for item in &pool.items {
                    let url = resolve_pool_item_icon(item);
                    let bmp = if url.is_empty() {
                        None
                    } else {
                        crate::ui::load_icon_cached(ui, &url)
                    };
                    if let Some(b) = bmp {
                        quality_icon(ui, cpui::IconSource::Bitmap(b), item.rarity, 38.0);
                    } else {
                        quality_icon(ui, icon_source("nav:primogem"), item.rarity, 38.0);
                    }
                }
            });
            ui.column()
                .w_fill()
                .px(6)
                .py(2)
                .border(1, border_c)
                .children(|ui| {
                    ui.text(&duration)
                        .text_size(11.0)
                        .muted()
                        .w_fill()
                        .text_align(cpui::Align::Center)
                        .truncate();
                });
        });
}

/// 优先用本地元数据的 Enka 图标（部分武器米游社旧 CDN 已 404），其次使用接口返回的 icon 字段。
fn resolve_pool_item_icon(item: &crate::game_record::CardPoolItemView) -> String {
    if item.id != 0 {
        let store = crate::metadata::MetadataStore::get();
        if let Some(a) = store.avatar_by_id(item.id) {
            if !a.icon_file.is_empty() {
                return format!("https://enka.network/ui/{}.png", a.icon_file);
            }
        }
        if let Some(w) = store.weapon_by_id(item.id) {
            if !w.icon_file.is_empty() {
                return format!("https://enka.network/ui/{}.png", w.icon_file);
            }
        }
    }
    item.icon.clone()
}

fn resolve_reward_icon_url(reward: &ActRewardItem) -> String {
    reward.icon.clone()
}

/// 剩余秒数格式化为原版倒计时文案：「X 天 Y 小时」或「X 小时」。
fn format_countdown(secs: i64) -> String {
    let secs = secs.max(0);
    let days = secs / 86_400;
    let hours = (secs % 86_400) / 3_600;
    if days > 0 {
        format!("{days} 天 {hours} 小时")
    } else {
        format!("{hours} 小时")
    }
}

fn format_local_ts(ts: i64) -> String {
    if ts <= 0 {
        return "未知".into();
    }
    chrono::DateTime::from_timestamp(ts, 0)
        .map(|d| {
            d.with_timezone(&Local)
                .format("%Y/%-m/%-d %H:%M:%S")
                .to_string()
        })
        .unwrap_or_else(|| "未知".into())
}

fn act_range_text(act: &ActEntry) -> String {
    format!(
        "{} 至 {}",
        format_local_ts(act.start_timestamp),
        format_local_ts(act.end_timestamp)
    )
}

fn act_countdown_text(act: &ActEntry, cal: &ActCalendarData, now: i64) -> String {
    let t = act.act_type.to_lowercase();
    if t.contains("hardchallenge") && act.detail.sub_end_timestamp > now {
        let remaining = act.detail.sub_end_timestamp - now;
        return format!("紊乱爆发期剩余时间：{}", format_countdown(remaining));
    }
    let remaining = cal.remaining_seconds(act.countdown_seconds, act.end_timestamp);
    if remaining > 0 {
        format!("剩余时间：{}", format_countdown(remaining))
    } else {
        "即将结束".into()
    }
}

fn act_status_text(act: &ActEntry, now: i64) -> String {
    if act.status == 1 {
        return "未开启".into();
    }
    let t = act.act_type.to_lowercase();
    if t.contains("tower") {
        if act.detail.has_detail && !act.detail.is_unlock {
            return "尚未解锁".into();
        }
        if act.detail.max_star > 0 {
            return format!("{}/{}", act.detail.total_star, act.detail.max_star);
        }
    } else if t.contains("rolecombat") {
        if act.detail.has_detail && !act.detail.is_unlock {
            return "尚未解锁".into();
        }
        if act.detail.has_detail {
            return if act.detail.max_round_id <= 0 {
                "尚未挑战".into()
            } else {
                format!("第 {} 幕", act.detail.max_round_id)
            };
        }
    } else if t.contains("hardchallenge") {
        if act.detail.has_detail && !act.detail.is_unlock {
            return "尚未解锁".into();
        }
        if act.detail.sub_y > 0 {
            return format!("{}/{}", act.detail.sub_x, act.detail.sub_y);
        }
    } else if t.contains("explore") && act.detail.has_detail {
        return format!("{}%", act.detail.explore_percent);
    } else if t.contains("double") && act.detail.has_detail && act.detail.total > 0 {
        return format!("{}/{}", act.detail.left, act.detail.total);
    }
    let _ = now;
    match act.status {
        2 => "进行中".into(),
        _ => "进行中".into(),
    }
}

fn act_target_endgame_tab(act_type: &str) -> usize {
    let t = act_type.to_lowercase();
    if t.contains("tower") {
        0
    } else if t.contains("rolecombat") {
        1
    } else if t.contains("hardchallenge") {
        2
    } else {
        4
    }
}

fn pity_column(ui: &mut Ui<'_>, title: &str, five: i32, four: i32, hard_max: i32) {
    ui.column().w(Sizing::Grow(1.0)).gap(6).children(|ui| {
        ui.text(title)
            .text_sm()
            .font_medium()
            .w_fill()
            .text_align(cpui::Align::Center);
        // 原版 CardProgressBar：背景叠加半透明进度色块 + 文本覆盖
        stacked_progress_pill(
            ui,
            "五星",
            five,
            hard_max.max(1) as f64,
            Color::hex(0xf3e6cf),
            Color::hex(0xe8c386),
            Color::hex(0xb07624),
        );
        stacked_progress_pill(
            ui,
            "四星",
            four,
            10.0,
            Color::hex(0xf0e6fa),
            Color::hex(0xd4bff0),
            Color::hex(0x7d4db2),
        );
    });
}

fn stacked_progress_pill(
    ui: &mut Ui<'_>,
    label: &str,
    value: i32,
    max: f64,
    bg: Color,
    fill: Color,
    fg: Color,
) {
    let frac = (value as f64 / max).clamp(0.0, 1.0);
    // 用叠放容器实现左侧按比例填充的进度底色
    ui.stack().w_fill().h(40).rounded(5).bg(bg).children(|ui| {
        let bar_w_pct = frac;
        ui.row().w_fill().h_fill().items_center().children(|ui| {
            if bar_w_pct > 0.005 {
                ui.container(
                    cpui::Style::default()
                        .w(Sizing::Percent(bar_w_pct as f32))
                        .h_fill()
                        .bg(fill)
                        .rounded(4),
                )
                .children(|_| {});
            }
        });
        ui.row()
            .w_fill()
            .h_fill()
            .items_center()
            .px(8)
            .justify_between()
            .children(|ui| {
                ui.text(label).text_size(12.0).text_color(fg);
                ui.text(format_args!("{value}"))
                    .text_size(12.0)
                    .text_color(fg);
            });
    });
}

fn diary_section(
    ui: &mut Ui<'_>,
    label: &str,
    primogems: Option<i64>,
    mora: Option<i64>,
    muted_c: Color,
) {
    ui.column()
        .w_fill()
        .p(8)
        .gap(4)
        .rounded(6)
        .bg(muted_c)
        .children(|ui| {
            ui.text(label).text_size(11.0).muted();
            ui.row()
                .w_fill()
                .justify_between()
                .items_center()
                .children(|ui| {
                    ui.row().gap(4).items_center().children(|ui| {
                        nav_img(ui, "nav:primogem", 18.0);
                        match primogems {
                            Some(v) => {
                                ui.text(format_thousands(v)).text_sm();
                            }
                            None => {
                                ui.text("—").text_sm().muted();
                            }
                        }
                    });
                    ui.row().gap(4).items_center().children(|ui| {
                        ui.column()
                            .w(18)
                            .h(18)
                            .center()
                            .rounded(9)
                            .bg(Color::hex(0xe8c567))
                            .children(|ui| {
                                ui.text("摩")
                                    .text_size(10.0)
                                    .text_color(Color::hex(0x6b4c0f));
                            });
                        match mora {
                            Some(v) => {
                                ui.text(format_thousands(v)).text_sm();
                            }
                            None => {
                                ui.text("—").text_sm().muted();
                            }
                        }
                    });
                });
        });
}

fn format_thousands(n: i64) -> String {
    let s = n.to_string();
    let mut out = String::new();
    let chars: Vec<char> = s.chars().collect();
    for (i, c) in chars.iter().enumerate() {
        if i > 0 && (chars.len() - i) % 3 == 0 {
            out.push(',');
        }
        out.push(*c);
    }
    out
}

fn daily_materials(weekday: Weekday) -> &'static [u32] {
    match weekday {
        Weekday::Mon | Weekday::Thu => MON_THU_MATERIALS,
        Weekday::Tue | Weekday::Fri => TUE_FRI_MATERIALS,
        Weekday::Wed | Weekday::Sat => WED_SAT_MATERIALS,
        Weekday::Sun => &[],
    }
}

fn weekday_cn(weekday: Weekday) -> &'static str {
    match weekday {
        Weekday::Mon => "周一",
        Weekday::Tue => "周二",
        Weekday::Wed => "周三",
        Weekday::Thu => "周四",
        Weekday::Fri => "周五",
        Weekday::Sat => "周六",
        Weekday::Sun => "周日",
    }
}

fn month_cn(month: u32) -> &'static str {
    [
        "一月",
        "二月",
        "三月",
        "四月",
        "五月",
        "六月",
        "七月",
        "八月",
        "九月",
        "十月",
        "十一月",
        "十二月",
    ][(month.clamp(1, 12) - 1) as usize]
}

fn parse_month_number(raw: &str) -> Option<u32> {
    let part = raw.rsplit('-').next().unwrap_or(raw);
    let digits: String = part.chars().filter(|c| c.is_ascii_digit()).collect();
    if digits.is_empty() {
        return None;
    }
    digits.parse::<u32>().ok().filter(|m| (1..=12).contains(m))
}

pub(super) fn server_display_name(uid: &str) -> &'static str {
    match uid.trim().chars().next() {
        Some('5') => "世界树",
        Some('6') => "美服",
        Some('7') => "欧服",
        Some('8') => "亚服",
        Some('9') => "港澳台服",
        _ => "天空岛",
    }
}

fn award_asset(name: &str) -> &'static str {
    if name.contains("原石") {
        "nav:primogem"
    } else if name.contains("摩拉") {
        "nav:item231"
    } else if name.contains("经验") {
        "nav:item210"
    } else if name.contains("矿") {
        "nav:item211"
    } else if name.contains("树脂") || name.contains("之缘") {
        "nav:item106"
    } else {
        "nav:checkin"
    }
}

fn placeholder_awards(ui: &mut Ui<'_>, today: chrono::DateTime<Local>, muted_c: Color) {
    let today_day = today.day() as i32;
    let start_day = (today_day - 3).clamp(1, 25);
    ui.row().w_fill().gap(4).px(10).py(4).children(|ui| {
        for offset in 0..7 {
            let day = start_day + offset;
            ui.column()
                .w(Sizing::Grow(1.0))
                .gap(4)
                .items_center()
                .children(|ui| {
                    ui.column()
                        .w(40)
                        .h(40)
                        .rounded(5)
                        .bg(muted_c)
                        .opacity(0.5)
                        .children(|_| {});
                    ui.text(format_args!("{day}")).text_size(11.0).muted();
                });
        }
    });
}

pub fn kv_row(ui: &mut Ui<'_>, label: &str, value: &str) {
    ui.row().w_fill().justify_between().py(2).children(|ui| {
        ui.text(label).muted().text_sm();
        ui.text(value).text_sm().font_medium();
    });
}

pub fn fmt_f1(v: f64) -> String {
    if v <= 0.0 {
        "-".to_string()
    } else {
        format!("{v:.1}")
    }
}

impl HutaoApp {
    pub fn load_demo_gacha(&mut self, ui: &mut Ui<'_>) {
        let uid = if self.settings.uid_input.trim().is_empty() {
            "123456789".to_string()
        } else {
            self.settings.uid_input.trim().to_string()
        };
        let items = crate::demo::sample_gacha_items(&uid);
        match self.db.upsert_items(&items) {
            Ok(_) => {
                self.uid_filter = Some(uid);
                self.reload_archives_and_items();
                ui.toast("已载入演示祈愿数据").success();
            }
            Err(e) => {
                ui.toast("载入失败").description(e.to_string()).danger();
            }
        }
    }

    pub fn load_demo_note(&mut self, ui: &mut Ui<'_>) {
        let uid = if self.settings.uid_input.trim().is_empty() {
            "123456789".to_string()
        } else {
            self.settings.uid_input.trim().to_string()
        };
        let note = crate::demo::sample_daily_note(&uid);
        let _ = crate::config::save_daily_note_cache(&self.db, &note);
        self.note = Some(note);
        ui.toast("已载入演示实时便笺").success();
    }

    pub fn trigger_note_refresh(&mut self, ui: &mut Ui<'_>) {
        if self.note_loading {
            return;
        }
        let uid = if !self.settings.uid_input.trim().is_empty() {
            self.settings.uid_input.trim().to_string()
        } else {
            self.note
                .as_ref()
                .map(|n| n.uid.clone())
                .unwrap_or_default()
        };
        if uid.is_empty() {
            ui.toast("请先填写 UID").warning();
            return;
        }
        let is_demo =
            self.settings.cookie.trim().is_empty() && self.note.as_ref().is_some_and(|n| n.is_demo);
        self.note_loading = true;
        self.last_note_auto_fetch = std::time::Instant::now();
        self.bridge.start_fetch_note(
            ui.waker(),
            uid,
            self.settings.cookie.trim().to_string(),
            is_demo,
            false,
        );
    }
}
