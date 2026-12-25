//! 终局玩法数据页：深境螺旋、幻想真境剧诗、幽境危战、旅行者的札记、活动日历。

use cpui::{Color, IconName, TableColumn, Ui};

use super::HutaoApp;
use crate::game_record::avatar_name_fallback;

impl HutaoApp {
    pub fn render_endgame(&mut self, ui: &mut Ui<'_>) {
        let mut query_current = false;
        let mut load_demo = false;

        ui.scroll().fill().p(16).gap(12).children(|ui| {
            // ── 顶部工具栏：分期详情 / 本期统计 + 上传数据 / 历史图表与 AI 分析 / 刷新数据 ──
            ui.card().w_fill().children(|ui| {
                ui.row().w_fill().items_center().gap(8).children(|ui| {
                    if self.endgame_tab <= 2 {
                        ui.container(cpui::Style::row().w(260.0)).children(|ui| {
                            ui.tabs(
                                &mut self.endgame_view_tab,
                                &[(0usize, "分期详情"), (1usize, "本期统计")],
                            )
                            .line();
                        });
                    }
                    ui.spacer();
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
                        ui.spinner();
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
                3 => render_ledger(self, ui),
                4 => render_calendar(self, ui),
                5 => render_community_rates(self, ui),
                tab => {
                    // ── 左侧分期列表 + 右侧详情 ─────────────────────
                    ui.row().w_fill().gap(12).items_start().children(|ui| {
                        ui.column().w(280).gap(4).children(|ui| {
                            let (cur_range, prev_range): (Option<String>, Option<String>) =
                                match tab {
                                    0 => {
                                        let cur = self
                                            .abyss_report
                                            .as_ref()
                                            .map(|r| format!("{} ~ {}", r.start_time, r.end_time));
                                        (cur, None)
                                    }
                                    1 => (
                                        self.combat_report.as_ref().map(|r| {
                                            format!(
                                                "最高回合 {} · 奖章 {}",
                                                r.max_round, r.total_medal
                                            )
                                        }),
                                        None,
                                    ),
                                    _ => (
                                        self.hard_challenge_report
                                            .as_ref()
                                            .map(|r| format!("第 {} 期", r.schedule_id)),
                                        None,
                                    ),
                                };
                            let page_name = match tab {
                                0 => "深境螺旋",
                                1 => "幻想真境剧诗",
                                _ => "幽境危战",
                            };
                            // 当期
                            let cur_sel = tab != 0 || self.abyss_schedule_type == 1;
                            let border_c = ui.theme().border;
                            let bg = if cur_sel {
                                ui.theme().muted
                            } else {
                                ui.theme().surface
                            };
                            let (_, resp) = ui
                                .container(
                                    cpui::Style::column()
                                        .w_fill()
                                        .p(10)
                                        .gap(2)
                                        .rounded(6)
                                        .bg(bg)
                                        .border(1, border_c),
                                )
                                .children_with_response(|ui| {
                                    ui.text(format!("本期{page_name}"))
                                        .text_sm()
                                        .font_semibold();
                                    ui.text(cur_range.clone().unwrap_or_else(|| "尚未查询".into()))
                                        .text_size(11.0)
                                        .muted();
                                });
                            if resp.clicked() && tab == 0 {
                                self.abyss_schedule_type = 1;
                            }
                            // 上期（仅深渊有 API 区分）
                            if tab == 0 {
                                let prev_sel = self.abyss_schedule_type == 2;
                                let bg = if prev_sel {
                                    ui.theme().muted
                                } else {
                                    ui.theme().surface
                                };
                                let (_, resp) = ui
                                    .container(
                                        cpui::Style::column()
                                            .w_fill()
                                            .p(10)
                                            .gap(2)
                                            .rounded(6)
                                            .bg(bg)
                                            .border(1, border_c),
                                    )
                                    .children_with_response(|ui| {
                                        ui.text("上期深境螺旋").text_sm().font_semibold();
                                        ui.text(prev_range.clone().unwrap_or_else(|| {
                                            "切换后点击「刷新数据」查询".into()
                                        }))
                                        .text_size(11.0)
                                        .muted();
                                    });
                                if resp.clicked() {
                                    self.abyss_schedule_type = 2;
                                }
                            }
                        });

                        ui.column()
                            .w(cpui::Sizing::Grow(1.0))
                            .min_w(0)
                            .children(|ui| {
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
                }
            }
        });

        if load_demo {
            self.bridge.start_fetch_demo_endgame(ui.waker());
            ui.toast("正在载入终局玩法演示数据...").primary();
        }
        if query_current {
            let tab = self.endgame_tab;
            let month = self.ledger_month.clamp(1, 12) as u32;
            let abyss_type = self.abyss_schedule_type;
            match self.build_hoyolab_account() {
                Ok(acc) => {
                    self.game_record_loading = true;
                    match tab {
                        0 => self.bridge.start_fetch_abyss(ui.waker(), acc, abyss_type),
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

fn render_endgame_summary(app: &mut HutaoApp, ui: &mut Ui<'_>, tab: usize) {
    match tab {
        0 => {
            let Some(r) = app.abyss_report.clone() else {
                ui.card().w_fill().children(|ui| {
                    ui.empty("暂无本期统计").icon(IconName::Layers);
                });
                return;
            };
            ui.card().w_fill().children(|ui| {
                ui.text(format!("深境螺旋 {} 期 · 本期统计", r.schedule_type))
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
    ui.row().w_fill().gap(10).items_center().children(|ui| {
        ui.text("统计期数：").text_sm().muted();
        ui.select(
            &mut app.abyss_schedule_type,
            &[(1u32, "当期深渊"), (2, "上期深渊")],
        )
        .w(140);
        ui.text("切换期数后点击上方“查询当前标签页”拉取对应期数据")
            .text_sm()
            .muted();
    });

    let Some(report) = app.abyss_report.clone() else {
        ui.empty("暂无深境螺旋数据")
            .icon(IconName::Layers)
            .description("配置 UID 与 Cookie 后点击“查询当前标签页”，或点击“载入演示数据”预览界面");
        return;
    };

    ui.card().w_fill().children(|ui| {
        ui.row()
            .w_fill()
            .justify_between()
            .items_center()
            .children(|ui| {
                ui.heading(format_args!("深境螺旋 {} 期", report.schedule_type));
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
                        let names: Vec<String> =
                            team.iter().map(|&id| avatar_name_fallback(id)).collect();
                        ui.text(format_args!(
                            "{label}：{}",
                            if names.is_empty() {
                                "-".into()
                            } else {
                                names.join(" / ")
                            }
                        ))
                        .text_sm()
                        .muted()
                        .line_clamp(2);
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
                .show(|row, i| {
                    let r = &report.ranks[i];
                    row.text(&r.label);
                    row.text(avatar_name_fallback(r.avatar_id)).font_semibold();
                    row.text(format_args!("{}", r.value));
                });
        }
    });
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
                            app.community_loading = true;
                            let mode = match app.community_rate_mode {
                                1 => crate::community::RateKind::Utilization,
                                2 => crate::community::RateKind::Holding,
                                _ => crate::community::RateKind::Attendance,
                            };
                            app.bridge.start_fetch_rates(ui.waker(), mode, false);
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
