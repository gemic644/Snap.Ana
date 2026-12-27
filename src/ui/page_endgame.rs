//! 终局玩法数据页：深境螺旋、幻想真境剧诗、幽境危战、旅行者的札记、活动日历。

use cpui::{Color, IconName, Sizing, TableColumn, Ui};

use super::{scroll_gutter, HutaoApp};
use crate::game_record::avatar_name_fallback;

impl HutaoApp {
    pub fn render_endgame(&mut self, ui: &mut Ui<'_>) {
        let mut query_current = false;
        let mut load_demo = false;

        ui.column().fill().p(16).gap(12).children(|ui| {
            // ── 顶部工具栏：分期详情 / 本期统计 + 上传数据 / 历史图表与 AI 分析 / 刷新数据 ──
            ui.card().w_fill().children(|ui| {
                ui.flow().w_fill().items_center().gap(8).children(|ui| {
                    if self.endgame_tab <= 2 {
                        ui.tabs(
                            &mut self.endgame_view_tab,
                            &[(0usize, "分期详情"), (1usize, "本期统计")],
                        )
                        .line();
                    }
                    for (i, label) in [
                        (3usize, "旅行者的札记"),
                        (4usize, "活动日历"),
                        (5usize, "社区使用率"),
                    ] {
                        let selected = self.endgame_tab == i;
                        let btn = ui.button(label).small();
                        let btn = if selected { btn.primary() } else { btn.ghost() };
                        if btn.clicked() {
                            self.endgame_tab = i;
                        }
                    }
                    if self.game_record_loading {
                        super::assets::loading_spinner(ui, 18.0);
                    }
                    if self.endgame_tab <= 1
                        && ui
                            .button("上传数据")
                            .outline()
                            .small()
                            .icon(IconName::Upload)
                            .clicked()
                    {
                        ui.toast("上传战绩需要登录胡桃云服务").warning();
                    }
                    if ui
                        .button("历史图表与 AI 分析")
                        .outline()
                        .small()
                        .icon(IconName::Diagram)
                        .clicked()
                    {
                        ui.toast("当前版本未接入历史图表与 AI 分析服务").warning();
                    }
                    if ui
                        .button("刷新数据")
                        .outline()
                        .small()
                        .icon(IconName::Refresh)
                        .disabled(self.game_record_loading)
                        .clicked()
                    {
                        query_current = true;
                    }
                    if ui
                        .button("载入演示数据")
                        .ghost()
                        .small()
                        .icon(IconName::Sparkle)
                        .disabled(self.game_record_loading)
                        .clicked()
                    {
                        load_demo = true;
                    }
                });
            });

            match self.endgame_tab {
                3 => {
                    scroll_gutter(ui).w_fill().h_fill().gap(12).children(|ui| {
                        render_ledger(self, ui);
                    });
                }
                4 => {
                    scroll_gutter(ui).w_fill().h_fill().gap(12).children(|ui| {
                        render_calendar(self, ui);
                    });
                }
                5 => {
                    scroll_gutter(ui).w_fill().h_fill().gap(12).children(|ui| {
                        render_community_rates(self, ui);
                    });
                }
                tab => {
                    // ── 左侧分期列表 + 右侧详情（各自独立滚动）─────────────────────
                    ui.row().w_fill().h_fill().gap(12).children(|ui| {
                        ui.column().w(280).h_fill().children(|ui| {
                            scroll_gutter(ui).w_fill().h_fill().gap(4).children(|ui| {
                                if tab == 0 {
                                    render_abyss_schedule_list(self, ui);
                                } else {
                                    render_current_period_card(self, ui, tab);
                                }
                            });
                        });

                        ui.column()
                            .w(Sizing::Grow(1.0))
                            .min_w(0)
                            .h_fill()
                            .children(|ui| {
                                scroll_gutter(ui).w_fill().h_fill().gap(12).children(|ui| {
                                    if self.endgame_view_tab == 1 {
                                        render_endgame_summary(self, ui, tab);
                                    } else {
                                        match tab {
                                            0 => render_abyss(self, ui),
                                            1 => render_combat(self, ui),
                                            _ => render_hard_challenge(self, ui),
                                        }
                                    }
                                });
                            });
                    });
                }
            }
        });

        if load_demo {
            self.bridge.start_fetch_demo_endgame(ui.waker());
            ui.toast("正在载入终局玩法演示数据...").primary();
        }
        if query_current && !self.offline_blocked(ui) {
            let tab = self.endgame_tab;
            let month = self.ledger_month.clamp(1, 12) as u32;
            match self.build_hoyolab_account() {
                Ok(acc) => {
                    self.game_record_loading = true;
                    match tab {
                        0 => self.bridge.start_fetch_abyss(ui.waker(), acc),
                        1 => self.bridge.start_fetch_role_combat(ui.waker(), acc),
                        2 => self.bridge.start_fetch_hard_challenge(ui.waker(), acc),
                        3 => self
                            .bridge
                            .start_fetch_ledger(ui.waker(), acc, month, false),
                        _ => self.bridge.start_fetch_calendar(ui.waker(), acc, false),
                    }
                }
                Err(msg) => {
                    ui.toast("请先设置账号凭据")
                        .description(msg)
                        .warning()
                        .duration(std::time::Duration::from_secs(6));
                }
            }
        }
    }
}

/// 深境螺旋左侧期数列表：列出截至当前期的每一期，点击即可查看本地已缓存的记录。
fn render_abyss_schedule_list(app: &mut HutaoApp, ui: &mut Ui<'_>) {
    if app.abyss_schedules.is_empty() {
        app.abyss_schedules = crate::game_record::current_spiral_abyss_schedules();
    }
    // 兼容外部直接写入 abyss_report 的场景（例如测试 / 演示），把该期补进本地缓存。
    if let Some(report) = app.abyss_report.as_ref() {
        if report.schedule_id > 0 && !app.abyss_records.contains_key(&report.schedule_id) {
            let schedule_id = report.schedule_id;
            let report = report.clone();
            app.abyss_records.insert(schedule_id, report);
        }
    }
    if app.abyss_selected_schedule == 0 {
        app.abyss_selected_schedule = crate::game_record::current_spiral_abyss_schedule_id();
        app.abyss_report = app.abyss_records.get(&app.abyss_selected_schedule).cloned();
    }

    let current_id = crate::game_record::current_spiral_abyss_schedule_id();
    let schedules = app.abyss_schedules.clone();
    let border_c = ui.theme().border;
    let accent = ui.theme().accent;
    for schedule in schedules.iter().rev() {
        let id = schedule.schedule_id;
        let selected = app.abyss_selected_schedule == id;
        let bg = if selected {
            ui.theme().muted
        } else {
            ui.theme().surface
        };
        let border = if selected { accent } else { border_c };
        let total_star = app.abyss_records.get(&id).map(|r| r.total_star);
        let (_, resp) = ui
            .container(
                cpui::Style::column()
                    .w_fill()
                    .p(10)
                    .gap(2)
                    .rounded(6)
                    .bg(bg)
                    .border(1, border),
            )
            .children_with_response(|ui| {
                ui.row()
                    .w_fill()
                    .justify_between()
                    .items_center()
                    .gap(6)
                    .children(|ui| {
                        ui.row().gap(6).items_center().children(|ui| {
                            ui.text(format_args!("第 {id} 期"))
                                .text_sm()
                                .font_semibold();
                            if id == current_id {
                                ui.text("本期").text_size(10.0).text_color(accent);
                            }
                        });
                        match total_star {
                            Some(star) => ui
                                .text(format_args!("总星 {star}/36"))
                                .text_size(11.0)
                                .muted(),
                            None => ui.text("未缓存").text_size(11.0).muted(),
                        };
                    });
                ui.text(format_args!(
                    "{} ~ {}",
                    schedule.start_time, schedule.end_time
                ))
                .text_size(11.0)
                .muted()
                .truncate();
            });
        if resp.clicked() {
            app.select_abyss_schedule(id);
        }
    }
}

/// 剧诗 / 危战左侧的当期卡片（保持不变）。
fn render_current_period_card(app: &mut HutaoApp, ui: &mut Ui<'_>, tab: usize) {
    let (range, page_name) = match tab {
        1 => (
            app.combat_report
                .as_ref()
                .map(|r| format!("最高回合 {} · 奖章 {}", r.max_round, r.total_medal)),
            "幻想真境剧诗",
        ),
        _ => (
            app.hard_challenge_report
                .as_ref()
                .map(|r| format!("第 {} 期", r.schedule_id)),
            "幽境危战",
        ),
    };
    let border_c = ui.theme().border;
    let bg = ui.theme().muted;
    ui.container(
        cpui::Style::column()
            .w_fill()
            .p(10)
            .gap(2)
            .rounded(6)
            .bg(bg)
            .border(1, border_c),
    )
    .children(|ui| {
        ui.text(format!("本期{page_name}"))
            .text_sm()
            .font_semibold();
        ui.text(range.unwrap_or_else(|| "尚未查询".into()))
            .text_size(11.0)
            .muted();
    });
}

fn render_endgame_summary(app: &mut HutaoApp, ui: &mut Ui<'_>, tab: usize) {
    match tab {
        0 => {
            let Some(r) = app.abyss_report.clone() else {
                ui.card().w_fill().children(|ui| {
                    ui.empty("暂无本期统计").icon(IconName::Layers);
                });
                return;
            };
            let schedule_id = if r.schedule_id > 0 {
                r.schedule_id
            } else {
                app.abyss_selected_schedule
            };
            ui.card().w_fill().children(|ui| {
                ui.text(format!("深境螺旋 {} 期 · 本期统计", schedule_id))
                    .font_semibold();
                ui.grid(210.0).w_fill().gap(10).mt(8).children(|ui| {
                    stat_box(
                        ui,
                        "总星数",
                        &format!("{} / 36", r.total_star),
                        r.total_star >= 36,
                    );
                    stat_box(
                        ui,
                        "最深通关",
                        &format!("第 {} 层", r.max_floor),
                        r.max_floor >= 12,
                    );
                    stat_box(ui, "战斗次数", &format!("{}", r.total_battle_times), false);
                    stat_box(ui, "获胜次数", &format!("{}", r.total_win_times), true);
                    let rate = if r.total_battle_times > 0 {
                        r.total_win_times as f64 * 100.0 / r.total_battle_times as f64
                    } else {
                        0.0
                    };
                    stat_box(ui, "胜率", &format!("{rate:.0}%"), false);
                });
                ui.text(format!("统计周期：{} ~ {}", r.start_time, r.end_time))
                    .text_sm()
                    .muted()
                    .mt(6);
            });
        }
        1 => {
            let Some(r) = app.combat_report.clone() else {
                ui.card().w_fill().children(|ui| {
                    ui.empty("暂无本期统计").icon(IconName::PlaySquare);
                });
                return;
            };
            ui.card().w_fill().children(|ui| {
                ui.text("幻想真境剧诗 · 本期统计").font_semibold();
                ui.grid(210.0).w_fill().gap(10).mt(8).children(|ui| {
                    stat_box(
                        ui,
                        "通关幕数",
                        &format!("{} / {}", r.finished_round, r.max_round),
                        r.finished_round >= r.max_round && r.max_round > 0,
                    );
                    stat_box(ui, "参演角色", &format!("{}", r.heros_count), false);
                    stat_box(ui, "获得奖章", &format!("{}", r.total_medal), true);
                });
                if !r.summary_text.is_empty() {
                    ui.text(&r.summary_text).text_sm().muted().mt(6);
                }
            });
        }
        _ => {
            let Some(r) = app.hard_challenge_report.clone() else {
                ui.card().w_fill().children(|ui| {
                    ui.empty("暂无本期统计").icon(IconName::ShieldCheck);
                });
                return;
            };
            ui.card().w_fill().children(|ui| {
                ui.text(format!("幽境危战 第 {} 期 · 本期统计", r.schedule_id))
                    .font_semibold();
                if !r.summary.is_empty() {
                    ui.text(&r.summary).text_sm().muted().mt(6);
                }
                ui.grid(210.0).w_fill().gap(10).mt(8).children(|ui| {
                    for d in &r.difficulties {
                        let t = if d.best_time_ms > 0 {
                            format!("{:.1} 秒", d.best_time_ms as f64 / 1000.0)
                        } else {
                            "—".into()
                        };
                        stat_box(ui, &d.difficulty_name, &t, d.passed);
                    }
                });
            });
        }
    }
}

fn render_abyss(app: &mut HutaoApp, ui: &mut Ui<'_>) {
    let selected_id = app.abyss_selected_schedule;
    let Some(report) = app.abyss_report.clone() else {
        let schedule = app
            .abyss_schedules
            .iter()
            .find(|s| s.schedule_id == selected_id)
            .cloned()
            .unwrap_or_else(|| crate::game_record::spiral_abyss_schedule(selected_id));
        ui.card().w_fill().children(|ui| {
            ui.column()
                .w_fill()
                .items_center()
                .gap(8)
                .py(28)
                .children(|ui| {
                    let muted = ui.theme().muted_foreground;
                    ui.icon(IconName::Layers).size(44).text_color(muted);
                    ui.heading(format!("第 {} 期暂无深渊记录", selected_id));
                    ui.text(format!("{} ~ {}", schedule.start_time, schedule.end_time))
                        .text_sm()
                        .muted();
                    let current_id = crate::game_record::current_spiral_abyss_schedule_id();
                    let hint = if selected_id == current_id
                        || selected_id.saturating_add(1) == current_id
                    {
                        "米游社战绩接口仅提供当期与上期数据；点击上方「刷新数据」即可同时同步这两期并保存在本地。"
                    } else {
                        "米游社战绩接口仅提供当期与上期数据；该期暂无本地缓存，每次刷新时会自动归档当时的当期与上期记录。"
                    };
                    ui.text(hint).text_sm().muted();
                });
        });
        return;
    };
    let schedule_id = if report.schedule_id > 0 {
        report.schedule_id
    } else {
        selected_id
    };

    ui.card().w_fill().children(|ui| {
        ui.row()
            .w_fill()
            .justify_between()
            .items_center()
            .children(|ui| {
                ui.heading(format_args!("深境螺旋 {} 期", schedule_id));
                ui.badge(format_args!("总星数 {} / 36", report.total_star))
                    .primary();
            });
        ui.grid(210.0).w_fill().gap(10).mt(8).children(|ui| {
            stat_box(
                ui,
                "最深通关",
                &format!("第 {} 层", report.max_floor),
                report.max_floor >= 12,
            );
            stat_box(
                ui,
                "战斗次数",
                &format!("{}", report.total_battle_times),
                false,
            );
            stat_box(ui, "获胜次数", &format!("{}", report.total_win_times), true);
            stat_box(
                ui,
                "胜率",
                &format!(
                    "{:.0}%",
                    if report.total_battle_times > 0 {
                        report.total_win_times as f64 * 100.0 / report.total_battle_times as f64
                    } else {
                        0.0
                    }
                ),
                false,
            );
        });
        ui.text(format_args!(
            "统计周期：{} ~ {}",
            report.start_time, report.end_time
        ))
        .text_sm()
        .muted()
        .mt(6);
    });

    ui.grid(280.0).w_fill().gap(12).children(|ui| {
        for floor in &report.floors {
            let frac = if floor.max_star > 0 {
                floor.star as f64 / floor.max_star as f64
            } else {
                0.0
            };
            ui.card().w_fill().children(|ui| {
                ui.row()
                    .w_fill()
                    .justify_between()
                    .items_center()
                    .children(|ui| {
                        ui.text(format_args!("第 {} 层", floor.index))
                            .font_bold()
                            .text_size(17.0);
                        ui.badge(format_args!("{} / {} ★", floor.star, floor.max_star))
                            .warning();
                    });
                ui.progress(frac).w_fill();
                for lv in &floor.levels {
                    ui.separator();
                    ui.row()
                        .w_fill()
                        .justify_between()
                        .items_center()
                        .children(|ui| {
                            ui.text(format_args!("第 {} 间", lv.index))
                                .text_sm()
                                .font_semibold();
                            ui.text(format_args!("{}★", lv.star))
                                .text_sm()
                                .text_color(Color::hex(0xd97706));
                        });
                    for (team_idx, team) in lv.teams.iter().enumerate() {
                        let label = if team_idx % 2 == 0 {
                            "上半"
                        } else {
                            "下半"
                        };
                        ui.column().w_fill().gap(3).mt(2).children(|ui| {
                            ui.text(label).text_size(11.0).muted();
                            ui.flow()
                                .w_fill()
                                .gap_x(8)
                                .gap_y(4)
                                .items_center()
                                .children(|ui| {
                                    if team.is_empty() {
                                        ui.text("-").text_sm().muted();
                                    } else {
                                        for &id in team {
                                            let name = avatar_name_fallback(id);
                                            ui.row().gap(4).items_center().children(|ui| {
                                                abyss_avatar_icon(ui, id, 24.0);
                                                ui.text(name).text_size(11.0);
                                            });
                                        }
                                    }
                                });
                        });
                    }
                }
            });
        }
    });

    ui.card().w_fill().children(|ui| {
        ui.heading("出战与伤害纪录排行");
        if report.ranks.is_empty() {
            ui.text("暂无排行记录").muted().text_sm();
        } else {
            let columns = [
                TableColumn::new("榜单类别").w(150),
                TableColumn::new("角色").w_fill(),
                TableColumn::new("数值 / 次数").w(160),
            ];
            ui.table(&columns, report.ranks.len())
                .h(240)
                .row_height(36.0)
                .show(|row, i| {
                    let r = &report.ranks[i];
                    row.text(&r.label);
                    row.cell(|ui| {
                        ui.row().gap(8).items_center().children(|ui| {
                            abyss_avatar_icon(ui, r.avatar_id, 26.0);
                            ui.text(avatar_name_fallback(r.avatar_id)).font_semibold();
                        });
                    });
                    row.text(format_args!("{}", r.value));
                });
        }
    });
}

/// 角色头像图标（优先 Enka 图标，品质色底框；未加载完成时显示品质色占位与首字）。
fn abyss_avatar_icon(ui: &mut Ui<'_>, avatar_id: u32, size: f32) {
    use crate::metadata::MetadataStore;
    use cpui::IconSource;

    let meta = MetadataStore::get();
    let name = avatar_name_fallback(avatar_id);
    let (rarity, url) = match meta.avatar_by_id(avatar_id) {
        Some(a) => {
            let url = if !a.icon_enka.is_empty() {
                a.icon_enka.clone()
            } else {
                meta.avatar_icon_url(avatar_id).unwrap_or_default()
            };
            (a.rarity, url)
        }
        None => (4, String::new()),
    };
    let bmp = crate::ui::load_icon_cached(ui, &url);
    let (_, resp) = ui.column().w(size).h(size).children_with_response(|ui| {
        if let Some(b) = bmp {
            super::assets::quality_icon(ui, IconSource::Bitmap(b), rarity, size);
        } else {
            let bg = match rarity {
                5 => Color::hex(0xd6a256),
                4 => Color::hex(0x9b82c4),
                3 => Color::hex(0x5b94cc),
                _ => Color::hex(0xc8c8c8),
            };
            ui.column()
                .w(size)
                .h(size)
                .center()
                .rounded(5)
                .bg(bg)
                .children(|ui| {
                    ui.text(name.chars().next().unwrap_or('角').to_string())
                        .text_size((size * 0.45).max(10.0))
                        .font_semibold();
                });
        }
    });
    ui.tooltip(&resp, &name);
}

fn render_combat(app: &mut HutaoApp, ui: &mut Ui<'_>) {
    let Some(report) = app.combat_report.clone() else {
        ui.empty("暂无幻想真境剧诗数据")
            .icon(IconName::PlaySquare)
            .description("点击“查询当前标签页”拉取剧诗战绩，或点击“载入演示数据”预览");
        return;
    };

    ui.card().w_fill().children(|ui| {
        ui.row()
            .w_fill()
            .justify_between()
            .items_center()
            .children(|ui| {
                ui.heading("幻想真境剧诗");
                ui.badge(if report.has_data {
                    "已有战绩"
                } else {
                    "尚未参与"
                })
                .tone(if report.has_data {
                    cpui::Tone::Success
                } else {
                    cpui::Tone::Neutral
                });
            });
        ui.grid(210.0).w_fill().gap(10).mt(8).children(|ui| {
            stat_box(
                ui,
                "通关幕数",
                &format!("{} / {}", report.finished_round, report.max_round),
                report.finished_round >= report.max_round && report.max_round > 0,
            );
            stat_box(ui, "参演角色", &format!("{}", report.heros_count), false);
            stat_box(ui, "获得奖章", &format!("{}", report.total_medal), true);
        });
        if !report.summary_text.is_empty() {
            ui.text(&report.summary_text).text_sm().muted().mt(6);
        }
    });

    ui.card().w_fill().children(|ui| {
        ui.heading(format_args!("轮次明细（{} 轮）", report.rounds.len()));
        if report.rounds.is_empty() {
            ui.text("未返回轮次明细（米游社剧诗字段可能随版本变化）")
                .muted()
                .text_sm();
        } else {
            let columns = [
                TableColumn::new("幕数").w(90),
                TableColumn::new("结果").w(90),
                TableColumn::new("星章").w(80),
                TableColumn::new("出场阵容").w_fill(),
            ];
            ui.table(&columns, report.rounds.len())
                .h(400)
                .show(|row, i| {
                    let r = &report.rounds[i];
                    row.text(format_args!("第 {} 幕", r.round_id))
                        .font_semibold();
                    row.cell(|ui| {
                        ui.badge(if r.is_win { "胜利" } else { "失利" })
                            .tone(if r.is_win {
                                cpui::Tone::Success
                            } else {
                                cpui::Tone::Danger
                            });
                    });
                    row.text(format_args!("{}", r.stars));
                    let names: Vec<String> = r
                        .avatars
                        .iter()
                        .map(|&id| avatar_name_fallback(id))
                        .collect();
                    row.text(if names.is_empty() {
                        "-".into()
                    } else {
                        names.join("、")
                    })
                    .muted();
                });
        }
    });
}

fn render_hard_challenge(app: &mut HutaoApp, ui: &mut Ui<'_>) {
    let Some(report) = app.hard_challenge_report.clone() else {
        ui.empty("暂无幽境危战数据")
            .icon(IconName::Flame)
            .description("点击“查询当前标签页”拉取幽境危战最佳记录，或点击“载入演示数据”预览");
        return;
    };

    ui.card().w_fill().children(|ui| {
        ui.heading("幽境危战");
        ui.text(&report.summary).muted().text_sm();
        if report.difficulties.is_empty() {
            ui.empty("本期暂无挑战记录");
        } else {
            ui.grid(260.0).w_fill().gap(12).mt(8).children(|ui| {
                for d in &report.difficulties {
                    ui.card().w_fill().children(|ui| {
                        ui.row()
                            .w_fill()
                            .justify_between()
                            .items_center()
                            .children(|ui| {
                                ui.text(&d.difficulty_name).font_bold().text_size(16.0);
                                ui.badge(if d.passed { "已通过" } else { "未通关" }).tone(
                                    if d.passed {
                                        cpui::Tone::Success
                                    } else {
                                        cpui::Tone::Danger
                                    },
                                );
                            });
                        ui.text(if d.best_time_ms > 0 {
                            format!("最佳用时 {:.2} 秒", d.best_time_ms as f64 / 1000.0)
                        } else {
                            "最佳用时 -".to_string()
                        })
                        .text_sm()
                        .muted()
                        .mt(4);
                        if !d.challenge_char_ids.is_empty() {
                            let names: Vec<String> = d
                                .challenge_char_ids
                                .iter()
                                .map(|&id| avatar_name_fallback(id))
                                .collect();
                            ui.text(names.join("、")).text_sm().mt(4).line_clamp(2);
                        } else {
                            ui.text("未记录阵容").text_sm().muted();
                        }
                    });
                }
            });
        }
    });
}

fn render_ledger(app: &mut HutaoApp, ui: &mut Ui<'_>) {
    ui.row().w_fill().gap(10).items_center().children(|ui| {
        ui.text("选择月份：").text_sm().muted();
        ui.number_input(&mut app.ledger_month, 1..=12)
            .w(100)
            .step(1);
        ui.text("切换月份后点击上方“查询当前标签页”")
            .text_sm()
            .muted();
    });

    let Some(report) = app.ledger_report.clone() else {
        ui.empty("暂无旅行者的札记数据")
            .icon(IconName::FileText)
            .description("点击查看本月原石与摩拉收入构成，或点击“载入演示数据”预览");
        return;
    };

    ui.grid(300.0).w_fill().gap(12).children(|ui| {
        ui.card().w_fill().children(|ui| {
            ui.text(format_args!("{} 月原石收入", report.month))
                .text_sm()
                .muted();
            ui.text(format_args!("{}", report.current_primogem))
                .text_size(32.0)
                .font_bold()
                .text_color(Color::hex(0x3b82f6));
            ui.text(if report.primogem_rate.is_empty() {
                "较上月 -".to_string()
            } else {
                format!("较上月 {}", report.primogem_rate)
            })
            .text_sm()
            .muted();
        });
        ui.card().w_fill().children(|ui| {
            ui.text(format_args!("{} 月摩拉收入", report.month))
                .text_sm()
                .muted();
            ui.text(format_args!("{}", report.current_mora))
                .text_size(32.0)
                .font_bold()
                .text_color(Color::hex(0xd97706));
            ui.text(if report.mora_rate.is_empty() {
                "较上月 -".to_string()
            } else {
                format!("较上月 {}", report.mora_rate)
            })
            .text_sm()
            .muted();
        });
    });

    ui.card().w_fill().children(|ui| {
        ui.heading("原石收入构成");
        if report.breakdown.is_empty() {
            ui.text("暂无构成明细（米游社可能在月底结算后返回完整构成）")
                .muted()
                .text_sm();
        } else {
            for item in &report.breakdown {
                let ratio = (item.percent / 100.0).clamp(0.0, 1.0);
                ui.row()
                    .w_fill()
                    .justify_between()
                    .items_center()
                    .mt(4)
                    .children(|ui| {
                        ui.text(&item.label).font_medium();
                        ui.text(format_args!("{} ({:.1}%)", item.num, item.percent))
                            .text_sm()
                            .muted();
                    });
                ui.progress(ratio).w_fill();
            }
        }
    });
}

fn render_calendar(app: &mut HutaoApp, ui: &mut Ui<'_>) {
    if app.calendar_items.is_empty() {
        ui.empty("暂无活动日历数据")
            .icon(IconName::Calendar)
            .description("点击“查询当前标签页”从米游社拉取活动日历，或点击“载入演示数据”预览");
        return;
    }

    ui.card().w_fill().children(|ui| {
        ui.heading(format_args!(
            "当前及近期游戏活动（{} 项）",
            app.calendar_items.len()
        ));
        let columns = [
            TableColumn::new("活动名称").w_fill(),
            TableColumn::new("类型").w(130),
            TableColumn::new("开始时间").w(130),
            TableColumn::new("结束时间").w(130),
        ];
        ui.table(&columns, app.calendar_items.len())
            .h(360)
            .show(|row, i| {
                let a = &app.calendar_items[i];
                row.text(&a.name).font_semibold();
                row.text(&a.activity_type).muted();
                row.text(&a.start_time).muted();
                row.text(&a.end_time).muted();
            });
    });
}

fn stat_box(ui: &mut Ui<'_>, label: &str, value: &str, accent_value: bool) {
    let muted_bg = ui.theme().muted;
    let accent = ui.theme().accent;
    ui.column()
        .p(12)
        .gap(4)
        .rounded(8)
        .bg(muted_bg)
        .children(|ui| {
            ui.text(label).text_sm().muted();
            let txt = ui.text(value).font_bold().text_size(24.0);
            if accent_value {
                txt.text_color(accent);
            }
        });
}

fn render_community_rates(app: &mut HutaoApp, ui: &mut Ui<'_>) {
    ui.column().w_fill().gap(12).children(|ui| {
        ui.card().w_fill().children(|ui| {
            ui.row()
                .w_fill()
                .justify_between()
                .items_center()
                .gap(12)
                .children(|ui| {
                    ui.text("HOMA 社区深渊角色使用率统计（胡桃工具箱公开接口，无需 Cookie）")
                        .font_semibold();
                    ui.row().gap(8).items_center().children(|ui| {
                        ui.select(
                            &mut app.community_rate_mode,
                            &[(0usize, "出场率"), (1, "使用率"), (2, "持有率")],
                        )
                        .w(110);
                        if ui
                            .button("拉取社区数据")
                            .primary()
                            .small()
                            .icon(IconName::Refresh)
                            .disabled(app.community_loading)
                            .clicked()
                        {
                            if !app.offline_blocked(ui) {
                                app.community_loading = true;
                                let mode = match app.community_rate_mode {
                                    1 => crate::community::RateKind::Utilization,
                                    2 => crate::community::RateKind::Holding,
                                    _ => crate::community::RateKind::Attendance,
                                };
                                app.bridge.start_fetch_rates(ui.waker(), mode, false);
                            }
                        }
                        if ui.button("演示数据").outline().small().clicked() {
                            app.community_rates = crate::community::demo_rates();
                        }
                    });
                });
        });
        if app.community_rates.is_empty() {
            ui.empty("尚未加载社区使用率")
                .icon(IconName::Diagram)
                .description("点击右上角“拉取社区数据”获取真实社区统计，或点击“演示数据”预览");
        } else {
            let cols = [
                TableColumn::new("排名").w(60),
                TableColumn::new("角色").w_fill(),
                TableColumn::new("层数").w(80),
                TableColumn::new("比率").w(120),
            ];
            ui.table(&cols, app.community_rates.len())
                .h(380)
                .show(|row, i| {
                    let item = &app.community_rates[i];
                    row.text(format_args!("#{}", i + 1)).muted();
                    row.text(&item.name).font_semibold();
                    row.text(format_args!("{} 层", item.floor)).muted();
                    let pct = if item.rate <= 1.0 {
                        item.rate * 100.0
                    } else {
                        item.rate
                    };
                    row.cell(|ui| {
                        ui.row().gap(8).items_center().children(|ui| {
                            ui.progress((pct / 100.0).min(1.0)).w(90);
                            ui.text(format_args!("{pct:.1}%")).text_sm();
                        });
                    });
                });
        }
    });
}
