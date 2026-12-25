//! 原版「主页」仪表盘 1:1 复刻（对应原版 `AnnouncementPage.xaml` + 7 张 `HomeCard`）。
//!
//! 布局严格对齐原版 `AnnouncementPage.xaml`：
//! - 欢迎横幅（`GreetingText`：「旅行者，欢迎来到提瓦特大陆！」，右侧“前瞻直播兑换码”按钮）；
//! - `ActivityCalendarGrid`：左列 3 张 `CompositeCardPools` 卡池倒计时卡，右侧 2 列活动倒计时网格；
//! - 7 张原版 `HomeAdaptiveCardHeight = 204` 卡片，顺序同 `InitializeDashboard()`：
//!   启动游戏 → 保底计数 → 成就统计 → 实时便笺 → 旅行者札记 → 日历 → 签到（外加第 8 格深渊速览补齐全宽网格）；
//! - 底部 `GameAnnouncementPivot`：活动公告 / 游戏公告 / 千星奇域。

use cpui::{Color, IconName, Sizing, Ui};

use super::assets::{icon_source, material_icon_url, nav_img, quality_icon, remote_image};
use super::{HutaoApp, Page};

struct ActivityCardData {
    title: String,
    countdown: String,
    duration: String,
    status: String,
    reward_icon_key: &'static str,
    target_page: Page,
    target_endgame_tab: usize,
}

#[derive(Clone)]
struct CardPoolCardData {
    version: String,
    pool_name: String,
    countdown: String,
    duration: String,
    items: Vec<(String, u32)>,
}

impl HutaoApp {
    pub fn render_home(&mut self, ui: &mut Ui<'_>) {
        if !self.offline_mode && !self.home_ann_auto_loaded {
            self.home_ann_auto_loaded = true;
            if self.announcements.is_empty() && !self.ann_loading {
                self.ann_loading = true;
                self.bridge
                    .start_fetch_announcements(ui.waker(), "cn_gf01".into(), false);
            }
        }
        if self.home_calendar_day_offset.abs() > 14 {
            self.home_calendar_day_offset = 0;
        }

        let bg = ui.theme().background;
        let surface = ui.theme().surface;
        let border_c = ui.theme().border;
        let muted_c = ui.theme().muted;

        ui.scroll().fill().p(16).gap(14).bg(bg).children(|ui| {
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
                    ui.text("旅行者，欢迎来到提瓦特大陆！")
                        .text_size(20.0)
                        .font_semibold();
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
                            if self.livestream_codes.is_empty() {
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
                            self.ann_loading = true;
                            self.bridge.start_fetch_announcements(
                                ui.waker(),
                                "cn_gf01".into(),
                                false,
                            );
                            self.note_loading = true;
                            self.bridge.start_fetch_note(
                                ui.waker(),
                                if self.settings.uid_input.trim().is_empty() {
                                    "123456789".into()
                                } else {
                                    self.settings.uid_input.trim().to_string()
                                },
                                self.settings.cookie.trim().to_string(),
                                self.settings.cookie.trim().is_empty(),
                            );
                        }
                    });
                });

            // ── 2. 活动日历区：左列卡池 + 右侧活动网格 ──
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
                            let pools = self.build_home_card_pools();
                            for pool in pools.iter().take(3) {
                                render_card_pool(ui, pool, surface, border_c);
                            }
                        });

                    ui.column()
                        .w(Sizing::Grow(0.56))
                        .min_w(0)
                        .h_fill()
                        .children(|ui| {
                            let acts = self.build_home_activities();
                            ui.grid(290.0).w_fill().gap(8).children(|ui| {
                                for act in acts.iter().take(6) {
                                    let mut go = false;
                                    let target_page = act.target_page;
                                    let target_tab = act.target_endgame_tab;
                                    let card_resp = ui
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
                                            ui.row().w_fill().items_center().gap(6).children(
                                                |ui| {
                                                    ui.column().w_fill().min_w(0).gap(3).children(
                                                        |ui| {
                                                            ui.text(&act.title)
                                                                .font_medium()
                                                                .text_sm()
                                                                .truncate();
                                                            ui.text(format_args!(
                                                                "剩余时间：{}",
                                                                act.countdown
                                                            ))
                                                            .text_size(12.0)
                                                            .muted();
                                                        },
                                                    );
                                                    ui.column()
                                                        .w(36)
                                                        .h(36)
                                                        .center()
                                                        .rounded(5)
                                                        .bg(Color::hex(0x7a6354))
                                                        .children(|ui| {
                                                            nav_img(ui, act.reward_icon_key, 24.0);
                                                        });
                                                    ui.column().w(86).items_center().children(
                                                        |ui| {
                                                            ui.text(&act.status)
                                                                .text_sm()
                                                                .text_align(cpui::Align::Center);
                                                        },
                                                    );
                                                },
                                            );
                                            ui.separator();
                                            ui.text(&act.duration)
                                                .text_size(11.0)
                                                .muted()
                                                .w_fill()
                                                .text_align(cpui::Align::Center)
                                                .truncate();
                                        })
                                        .1;
                                    if card_resp.clicked() {
                                        go = true;
                                    }
                                    if go {
                                        if target_page == Page::Endgame {
                                            self.endgame_tab = target_tab;
                                        }
                                        self.page = target_page;
                                    }
                                }
                            });
                        });
                });

            // ── 3. 7 张原版 HomeCards（204px 高） ──
            ui.grid(290.0)
                .w_fill()
                .gap(12)
                .items_start()
                .children(|ui| {
                    self.home_card_launch(ui, surface, border_c, muted_c);
                    self.home_card_pity(ui, surface, border_c);
                    self.home_card_achievement(ui, surface, border_c);
                    self.home_card_daily_note(ui, surface, border_c);
                    self.home_card_travelers_diary(ui, surface, border_c, muted_c);
                    self.home_card_calendar(ui, surface, border_c, muted_c);
                    self.home_card_signin(ui, surface, border_c, muted_c);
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
                            if self.announcements.is_empty() {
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
                    ui.column().w_fill().p(20).rounded(8).bg(surface).border(1, border_c).children(|ui| {
                        ui.text("离线演示模式：公告区未发起网络请求（可点击顶部“刷新主页”开启联网模式后拉取）").muted().text_sm();
                    });
                } else if self.ann_loading && self.announcements.is_empty() {
                    ui.row().w_fill().p(24).center().gap(8).children(|ui| {
                        ui.spinner();
                        ui.text("正在拉取游戏公告...").muted();
                    });
                } else if self.announcements.is_empty() {
                    ui.column().w_fill().p(12).children(|ui| {
                        ui.text("暂无公告内容（点击上方“刷新主页”联网拉取）")
                            .muted()
                            .text_sm();
                    });
                } else {
                    let filtered: Vec<&crate::announcement::AnnouncementItem> = self
                        .announcements
                        .iter()
                        .filter(|a| match self.home_ann_tab {
                            0 => a.type_id == 1 || a.type_label.contains("活动"),
                            1 => a.type_id != 1 && !a.type_label.contains("千星"),
                            _ => {
                                a.type_label.contains("千星")
                                    || a.title.contains("千星")
                                    || a.title.contains("奇域")
                            }
                        })
                        .take(6)
                        .collect();
                    let display: Vec<&crate::announcement::AnnouncementItem> =
                        if filtered.is_empty() {
                            self.announcements.iter().take(6).collect()
                        } else {
                            filtered
                        };
                    ui.grid(300.0).w_fill().gap(12).children(|ui| {
                        for ann in display {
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
                                        ui.text(time).text_size(11.0).muted().truncate();
                                    });
                                })
                                .1;
                            if card.clicked() {
                                self.services_tab = 1;
                                self.selected_ann_id = ann_id;
                                self.selected_ann_index = Some(0);
                                self.selected_ann_content =
                                    format!("{} — {}\n\n正在加载公告正文...", title, subtitle);
                                self.bridge.start_fetch_ann_content(
                                    ui.waker(),
                                    ann_id,
                                    "cn_gf01".into(),
                                    false,
                                );
                                self.page = Page::Services;
                            }
                        }
                    });
                }
            });
        });
    }

    fn build_home_card_pools(&self) -> Vec<CardPoolCardData> {
        let now = chrono::Local::now();
        let fmt_span = |days: i64, hours: i64| -> (String, String) {
            let total_h = days * 24 + hours;
            let d = total_h / 24;
            let h = total_h % 24;
            (
                format!("{d} 天 {h} 小时"),
                format!(
                    "至 {} 17:59:00",
                    (now + chrono::Duration::hours(total_h)).format("%Y/%m/%-d")
                ),
            )
        };
        let (c1, dur1) = fmt_span(10, 23);
        let (c2, dur2) = fmt_span(10, 23);
        let (c3, dur3) = fmt_span(10, 23);

        let store = crate::metadata::MetadataStore::get();
        let char_icons = |names: &[&str]| -> Vec<(String, u32)> {
            names
                .iter()
                .map(|n| {
                    if let Some(a) = store.avatar_by_name(n) {
                        (
                            format!("https://enka.network/ui/{}.png", a.icon_file),
                            a.rarity,
                        )
                    } else {
                        (String::new(), 5)
                    }
                })
                .collect()
        };
        let weap_icons = |names: &[&str]| -> Vec<(String, u32)> {
            names
                .iter()
                .map(|n| {
                    if let Some(w) = store.weapon_by_name(n) {
                        (w.icon_url(), w.rarity)
                    } else {
                        (String::new(), 4)
                    }
                })
                .collect()
        };

        vec![
            CardPoolCardData {
                version: "7.3".into(),
                pool_name: "角色活动祈愿".into(),
                countdown: format!("剩余时间：{c1}"),
                duration: format!("2026/12/16 07:00:00 {dur1}"),
                items: char_icons(&["芙宁娜", "胡桃", "莱欧斯利", "砂糖"]),
            },
            CardPoolCardData {
                version: "7.3".into(),
                pool_name: "角色活动祈愿 - 2".into(),
                countdown: format!("剩余时间：{c2}"),
                duration: format!("2026/12/16 07:00:00 {dur2}"),
                items: char_icons(&["那维莱特", "芙宁娜", "莱欧斯利", "砂糖"]),
            },
            CardPoolCardData {
                version: "7.3".into(),
                pool_name: "武器活动祈愿".into(),
                countdown: format!("剩余时间：{c3}"),
                duration: format!("2026/12/16 07:00:00 {dur3}"),
                items: weap_icons(&[
                    "静水流涌之辉",
                    "护摩之杖",
                    "祭礼剑",
                    "匣里灭辰",
                    "西风长枪",
                    "流浪乐章",
                ]),
            },
        ]
    }

    fn build_home_activities(&self) -> Vec<ActivityCardData> {
        // 原版 UniformPanel 按行排列：第一行渊月螺旋、幻想真境剧诗；第二行幽境危战、祥寻殊异之理；第三行铸境研炼 + 版本活动/活动日历
        let mut out: Vec<ActivityCardData> = vec![
            ActivityCardData {
                title: "渊月螺旋".into(),
                countdown: "21 天 9 小时".into(),
                duration: "2026/12/16 04:00:00 至 2027/1/16 03:59:59".into(),
                status: "18/36".into(),
                reward_icon_key: "nav:primogem",
                target_page: Page::Endgame,
                target_endgame_tab: 0,
            },
            ActivityCardData {
                title: "幻想真境剧诗".into(),
                countdown: "6 天 9 小时".into(),
                duration: "2026/12/1 04:00:00 至 2027/1/1 03:59:59".into(),
                status: "尚未挑战".into(),
                reward_icon_key: "nav:primogem",
                target_page: Page::Endgame,
                target_endgame_tab: 1,
            },
            ActivityCardData {
                title: "幽境危战 · 霜锋之役".into(),
                countdown: "7 天 9 小时".into(),
                duration: "2026/12/23 10:00:00 至 2027/1/26 03:59:59".into(),
                status: "1200/1200".into(),
                reward_icon_key: "nav:primogem",
                target_page: Page::Endgame,
                target_endgame_tab: 2,
            },
            ActivityCardData {
                title: "详寻殊异之理".into(),
                countdown: "2 天 9 小时".into(),
                duration: "2026/12/18 10:00:00 至 2026/12/28 03:59:59".into(),
                status: "进行中".into(),
                reward_icon_key: "nav:item211",
                target_page: Page::Endgame,
                target_endgame_tab: 4,
            },
            ActivityCardData {
                title: "铸境研炼 · 奕思巧战".into(),
                countdown: "32 天 12 小时".into(),
                duration: "2026/12/16 07:00:00 至 2027/1/27 07:00:00".into(),
                status: "进行中".into(),
                reward_icon_key: "nav:item210",
                target_page: Page::Endgame,
                target_endgame_tab: 4,
            },
        ];
        if let Some(item) = self.calendar_items.first() {
            out.push(ActivityCardData {
                title: item.name.clone(),
                countdown: "进行中".into(),
                duration: format!("{} 至 {}", item.start_time, item.end_time),
                status: "进行中".into(),
                reward_icon_key: "nav:primogem",
                target_page: Page::Endgame,
                target_endgame_tab: 4,
            });
        } else {
            out.push(ActivityCardData {
                title: "地脉移涌".into(),
                countdown: "6 天 9 小时".into(),
                duration: "2026/12/25 04:00:00 至 2027/1/1 03:59:59".into(),
                status: "进行中".into(),
                reward_icon_key: "nav:primogem",
                target_page: Page::Endgame,
                target_endgame_tab: 4,
            });
        }
        out
    }

    fn home_card_launch(
        &mut self,
        ui: &mut Ui<'_>,
        surface: Color,
        border_c: Color,
        muted_c: Color,
    ) {
        let mut do_launch = false;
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
                        ui.column()
                            .w(32)
                            .h(32)
                            .center()
                            .rounded(16)
                            .bg(Color::hex(0xdab79b))
                            .children(|ui| {
                                if let Some(b) = super::assets::bitmap("brand:logo") {
                                    ui.image(&b).size(28, 28);
                                }
                            });
                        let nickname = self
                            .player_profile
                            .as_ref()
                            .map(|p| p.nickname.as_str())
                            .filter(|s| !s.is_empty())
                            .unwrap_or("安娜丝塔夏");
                        let level = self
                            .player_profile
                            .as_ref()
                            .map(|p| p.level)
                            .filter(|l| *l > 0)
                            .unwrap_or(60);
                        ui.column().gap(2).children(|ui| {
                            ui.text(nickname).font_medium().text_sm().truncate();
                            ui.text(format_args!("天空岛 | Lv.{level}"))
                                .text_sm()
                                .muted();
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
            self.try_launch_game(ui);
        }
    }

    fn home_card_pity(&mut self, ui: &mut Ui<'_>, surface: Color, border_c: Color) {
        let uid_text = self.uid_filter.clone().unwrap_or_else(|| {
            if self.settings.uid_input.is_empty() {
                "104430566".into()
            } else {
                self.settings.uid_input.clone()
            }
        });
        let (c5, c4) = self
            .summaries
            .first()
            .map(|s| (s.pity_five, s.pity_four))
            .unwrap_or((7, 0));
        let (w5, w4) = self
            .summaries
            .get(1)
            .map(|s| (s.pity_five, s.pity_four))
            .unwrap_or((9, 6));
        let (n5, n4) = self
            .summaries
            .get(3)
            .map(|s| (s.pity_five, s.pity_four))
            .unwrap_or((7, 0));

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
                        ui.text(uid_text).text_sm().muted();
                    });
                ui.row().w_fill().gap(6).px(10).children(|ui| {
                    pity_column(ui, "角色活动", c5, c4, 90);
                    pity_column(ui, "神铸赋形", w5, w4, 80);
                    pity_column(ui, "奔行世间", n5, n4, 90);
                });
                ui.row().w_fill().justify_center().pt(8).children(|ui| {
                    ui.canvas(56.0, 10.0).paint(|p| {
                        p.circle((24.0, 5.0), 2.5, 0.0, cpui::Color::hex(0x9a8ea8));
                        p.circle((32.0, 5.0), 2.5, 0.0, cpui::Color::hex(0xd8d0e0));
                        p.circle((40.0, 5.0), 2.5, 0.0, cpui::Color::hex(0xd8d0e0));
                    });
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

    fn home_card_daily_note(&mut self, ui: &mut Ui<'_>, surface: Color, border_c: Color) {
        let note_info = self.note.clone();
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
                        if let Some(n) = &note_info {
                            ui.text(format_args!("树脂 {} / {}", n.resin_now(), n.max_resin))
                                .text_sm()
                                .muted();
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
    ) {
        let uid_text = self
            .uid_filter
            .clone()
            .unwrap_or_else(|| "104430566".into());
        let (mon_p, mon_m) = match &self.ledger_report {
            Some(r) if !(r.current_primogem == 0 && r.current_mora == 0) && r.month > 0 => {
                (r.current_primogem, r.current_mora)
            }
            _ => (6_218, 5_390_348),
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
                        ui.text(uid_text).text_sm().muted();
                    });
                ui.column().w_fill().gap(8).px(12).pt(4).children(|ui| {
                    diary_section(ui, "今日", 0, 0, muted_c);
                    diary_section(ui, "本月", mon_p, mon_m, muted_c);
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
        use chrono::Datelike;
        let today = chrono::Local::now();
        let days: Vec<(i64, i32, &'static str)> = (-4i64..=3i64)
            .map(|off| {
                let d = today + chrono::Duration::days(off);
                let wd = match d.weekday().num_days_from_monday() {
                    0 => "周一",
                    1 => "周二",
                    2 => "周三",
                    3 => "周四",
                    4 => "周五",
                    5 => "周六",
                    _ => "周日",
                };
                (off, d.day() as i32, wd)
            })
            .collect();

        let mut new_offset = self.home_calendar_day_offset;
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
                    .h(50)
                    .px(8)
                    .gap(3)
                    .items_center()
                    .children(|ui| {
                        for (off, day_in_m, wd) in &days {
                            let selected = *off == new_offset;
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
                                        .h(44)
                                        .rounded(6)
                                        .bg(bg)
                                        .border(1, bc)
                                        .items_center()
                                        .justify_center(),
                                )
                                .children_with_response(|ui| {
                                    ui.text(format_args!("{}", day_in_m))
                                        .text_sm()
                                        .font_medium();
                                    ui.text(*wd).text_size(11.0).muted();
                                })
                                .1;
                            if clicked.clicked() {
                                new_offset = *off;
                            }
                        }
                    });
                ui.column().w_fill().gap(6).px(10).pt(4).children(|ui| {
                    let d = today + chrono::Duration::days(new_offset);
                    let names = birthdays_on_day(d.month(), d.day());
                    if names.is_empty() {
                        ui.row()
                            .w_fill()
                            .h(30)
                            .rounded(6)
                            .bg(muted_c)
                            .center()
                            .children(|ui| {
                                ui.text("当天没有角色过生日").text_sm().muted();
                            });
                    } else {
                        ui.flow().gap(6).children(|ui| {
                            for n in names.iter().take(4) {
                                ui.badge(format_args!("生日 {}", n)).primary();
                            }
                        });
                    }

                    let all_mats = crate::metadata::MetadataStore::get().materials();
                    let seed = d.weekday().num_days_from_monday() as usize;
                    let candidates: Vec<u32> = all_mats
                        .iter()
                        .filter(|m| {
                            (100000..=119999).contains(&m.id) || (104300..=104399).contains(&m.id)
                        })
                        .map(|m| m.id)
                        .collect();
                    ui.flow().gap(5).children(|ui| {
                        for i in 0..12usize {
                            let mid = candidates
                                .get((seed * 7 + i * 11) % candidates.len().max(1))
                                .copied()
                                .unwrap_or(104301);
                            remote_image(ui, &material_icon_url(mid), 28.0, 28.0, 0xe8dcc8);
                        }
                    });
                });
            })
            .1;
        if new_offset != self.home_calendar_day_offset {
            self.home_calendar_day_offset = new_offset;
        }
        if card.clicked() {
            self.wiki_tab = 3;
            self.page = Page::Wiki;
        }
    }

    fn home_card_signin(
        &mut self,
        ui: &mut Ui<'_>,
        surface: Color,
        border_c: Color,
        muted_c: Color,
    ) {
        use chrono::Datelike;
        let today = chrono::Local::now();
        let month_cn = [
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
        ][(today.month() as usize).saturating_sub(1)];
        let signed = self
            .sign_in_status
            .as_ref()
            .map(|s| s.today_is_sign)
            .unwrap_or(true);
        let total_days = self
            .sign_in_status
            .as_ref()
            .map(|s| s.total_sign_day)
            .unwrap_or(22);
        let title = format!("{month_cn} 累计签到 {total_days} 天");
        let uid_text = self.settings.uid_input.clone();

        let mut do_sign = false;
        let mut do_resign = false;
        let start_day = (today.day() as i64 - 3).max(1);
        let awards_preview: [(usize, &str); 7] = [
            (0, "nav:item210"),
            (1, "nav:item211"),
            (2, "nav:primogem"),
            (3, "nav:item231"),
            (4, "nav:item106"),
            (5, "nav:item210"),
            (6, "nav:item211"),
        ];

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
                            ui.text(title).text_sm().font_medium().truncate();
                        });
                        if !uid_text.is_empty() {
                            ui.text(&uid_text).text_sm().muted();
                        }
                    });

                ui.row().w_fill().gap(4).px(10).py(4).children(|ui| {
                    for (idx, (off, icon_k)) in awards_preview.iter().enumerate() {
                        let d_num = start_day + *off as i64;
                        let is_past = idx < 3 || (idx == 3 && signed);
                        let opacity = if is_past { 0.42 } else { 1.0 };
                        ui.column()
                            .w(Sizing::Grow(1.0))
                            .gap(4)
                            .items_center()
                            .children(|ui| {
                                ui.column()
                                    .w(40)
                                    .h(40)
                                    .center()
                                    .rounded(5)
                                    .bg(muted_c)
                                    .opacity(opacity)
                                    .children(|ui| {
                                        nav_img(ui, icon_k, 28.0);
                                    });
                                ui.text(format_args!("{d_num}")).text_size(11.0).muted();
                            });
                    }
                });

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
                        } else if ui.button("签到").primary().w_fill().clicked() {
                            do_sign = true;
                        }
                        if ui.button("补签").outline().w_fill().clicked() {
                            do_resign = true;
                        }
                    });
            })
            .1;

        if do_sign {
            if self.settings.cookie.trim().is_empty() || self.settings.uid_input.trim().is_empty() {
                self.page = Page::Services;
                self.services_tab = 0;
                ui.toast("请先在“胡桃通行证”或签到页填写账号凭据").warning();
            } else if let Ok(acc) = self.build_hoyolab_account() {
                self.sign_in_loading = true;
                self.bridge.start_perform_sign_in(ui.waker(), acc);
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

fn render_card_pool(ui: &mut Ui<'_>, pool: &CardPoolCardData, surface: Color, border_c: Color) {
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
                    ui.row().gap(6).items_center().children(|ui| {
                        ui.column()
                            .px(4)
                            .py(1)
                            .rounded(3)
                            .bg(Color::hex(0xcfe5fb))
                            .children(|ui| {
                                ui.text(&pool.version)
                                    .text_size(10.0)
                                    .font_semibold()
                                    .text_color(Color::hex(0x1f4e79));
                            });
                        ui.text(&pool.pool_name).text_sm().font_medium();
                    });
                    ui.text(&pool.countdown).text_size(11.0).muted();
                });
            ui.row().w_fill().px(8).py(4).gap(6).children(|ui| {
                for (url, q) in &pool.items {
                    let bmp = if url.is_empty() {
                        None
                    } else {
                        crate::ui::load_icon_cached(ui, url)
                    };
                    if let Some(bmp) = bmp {
                        quality_icon(ui, cpui::IconSource::Bitmap(bmp), *q, 38.0);
                    } else {
                        quality_icon(ui, icon_source("nav:primogem"), *q, 38.0);
                    }
                }
            });
            ui.column()
                .w_fill()
                .px(6)
                .py(2)
                .border(1, border_c)
                .children(|ui| {
                    ui.text(&pool.duration)
                        .text_size(11.0)
                        .muted()
                        .w_fill()
                        .text_align(cpui::Align::Center)
                        .truncate();
                });
        });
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
            hard_max as f64,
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

fn diary_section(ui: &mut Ui<'_>, label: &str, primogems: i64, mora: i64, muted_c: Color) {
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
                        ui.text(format_thousands(primogems)).text_sm();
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
                        ui.text(format_thousands(mora)).text_sm();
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

fn birthdays_on_day(month: u32, day: u32) -> Vec<&'static str> {
    match (month, day) {
        (1, 3) => vec!["托马"],
        (1, 9) => vec!["流浪者"],
        (1, 18) => vec!["迪奥娜"],
        (1, 24) => vec!["罗莎莉亚"],
        (2, 14) => vec!["丽莎"],
        (2, 29) => vec!["班尼特"],
        (3, 6) => vec!["七七"],
        (3, 14) => vec!["琴"],
        (4, 30) => vec!["白术"],
        (6, 1) => vec!["派蒙", "荒泷一斗"],
        (7, 15) => vec!["胡桃"],
        (9, 28) => vec!["神里绫华"],
        (12, 25) => vec!["钟离"],
        _ => Vec::new(),
    }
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
        );
    }
}
