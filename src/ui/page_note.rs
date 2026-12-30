use cpui::{Color, IconName, Ui};

use super::page_home::kv_row;
use super::{resin_color, scroll_gutter, SnapAnaApp};
use crate::dailynote::{format_duration, DailyNote};

impl SnapAnaApp {
    pub fn render_note(&mut self, ui: &mut Ui<'_>) {
        let mut refresh_clicked = false;
        let mut add_clicked = false;
        let mut demo_clicked = false;

        scroll_gutter(ui).fill().p(16).gap(12).children(|ui| {
            // ── 顶部工具栏（原版 2.0.2.0：右对齐）─────────────────
            ui.card().w_fill().children(|ui| {
                ui.row().w_fill().justify_end().items_center().gap(8).children(|ui| {
                    if ui.button("立即刷新").outline().small().icon(IconName::Refresh)
                        .disabled(self.note_loading)
                        .clicked()
                    {
                        refresh_clicked = true;
                    }
                    if ui.button("验证当前用户与角色").outline().small().icon(IconName::Checklist)
                        .disabled(self.note_loading)
                        .clicked()
                    {
                        refresh_clicked = true;
                    }
                    if ui.button("添加实时便笺").outline().small().icon(IconName::Plus)
                        .disabled(self.note_loading)
                        .clicked()
                    {
                        add_clicked = true;
                    }
                    if ui.button("更新磁贴").outline().small().icon(IconName::Pin).clicked() {
                        ui.toast("当前版本未启用 Windows 磁贴更新").warning();
                    }
                    if ui.button("清除磁贴").outline().small().icon(IconName::Close).clicked() {
                        ui.toast("当前版本未启用 Windows 磁贴").warning();
                    }
                    if ui.button("通知设置").outline().small().icon(IconName::Settings).clicked() {
                        ui.open_dialog("note-settings");
                    }
                });
            });

            // ── 便笺内容 / 空态 ─────────────────────────────────
            if let Some(note) = self.note.clone() {
                render_note_cards(ui, &note);
            } else {
                ui.card().w_fill().children(|ui| {
                    ui.column().w_fill().items_center().gap(10).py(24).children(|ui| {
                        let muted = ui.theme().muted_foreground;
                        ui.icon(IconName::Clock).size(56).text_color(muted);
                        ui.text("还没有实时便笺数据").font_semibold();
                        ui.text("点击右上角「立即刷新」或「添加实时便笺」获取当前账号的实时便笺；也可先点击左下角头像完成米游社登录。")
                            .text_sm()
                            .muted();
                        if ui.button("演示数据").outline().small().clicked() {
                            demo_clicked = true;
                        }
                    });
                });
            }
        });

        // ── 对话框：通知设置 ──────────────────────────────────────
        if ui.is_dialog_open("note-settings") {
            let mut close = false;
            let mut open_login = false;
            ui.dialog("note-settings").title("通知设置").children(|ui| {
                ui.column().w_fill().min_w(0).gap(10).children(|ui| {
                    ui.text("自动定时刷新").font_medium();
                    if ui.switch(&mut self.settings.auto_refresh_note, "按固定间隔自动刷新实时便笺").changed() {
                        self.save_settings();
                    }
                    if self.settings.auto_refresh_note {
                        let mut secs = self.settings.auto_refresh_note_secs as i64;
                        ui.row().w_fill().gap(8).items_center().children(|ui| {
                            ui.text("刷新间隔（秒）").text_sm().muted();
                            if ui.number_input(&mut secs, 60..=3600).step(30).w(130).changed() {
                                self.settings.auto_refresh_note_secs = secs as u64;
                                self.save_settings();
                            }
                        });
                    }
                    ui.separator();
                    ui.text("当前账号").font_medium();
                    ui.text(format!(
                        "UID：{}　Cookie：{}",
                        if self.settings.uid_input.trim().is_empty() { "未设置" } else { self.settings.uid_input.trim() },
                        if self.settings.cookie.trim().is_empty() { "未填写" } else { "已填写" }
                    ))
                    .text_sm()
                    .muted();
                    ui.text("国服查询如遇到 1034 返回码，会自动打开浏览器完成米游社 Geetest 安全验证并重试；也可在「设置 → 网络 → 无感验证接口」配置自有验证接口。")
                        .text_sm()
                        .muted();
                    ui.row().w_fill().justify_between().mt(6).children(|ui| {
                        if ui.button("打开米游社登录").outline().clicked() {
                            open_login = true;
                        }
                        if ui.button("关闭").primary().clicked() {
                            close = true;
                        }
                    });
                });
            });
            if open_login {
                close = true;
                ui.open_dialog("hoyolab-login");
            }
            if close || ui.dialog_dismissed("note-settings") {
                ui.close_dialog("note-settings");
            }
        }

        if refresh_clicked {
            self.trigger_note_refresh(ui);
        }
        if add_clicked {
            if self.settings.uid_input.trim().is_empty() || self.settings.cookie.trim().is_empty() {
                ui.toast("请先点击左下角头像完成米游社登录或填写 Cookie")
                    .warning();
            } else {
                self.trigger_note_refresh(ui);
            }
        }
        if demo_clicked {
            self.load_demo_note(ui);
        }
    }
}

fn render_note_cards(ui: &mut Ui<'_>, note: &DailyNote) {
    let cur_resin = note.resin_now();
    let frac = note.resin_fraction();
    let col = resin_color(frac, cur_resin >= note.max_resin);

    ui.card().w_fill().children(|ui| {
        ui.row()
            .w_fill()
            .justify_between()
            .items_center()
            .children(|ui| {
                ui.row().gap(10).items_center().children(|ui| {
                    ui.heading(format_args!("UID：{}", note.uid));
                    ui.badge("原神").primary();
                    if note.is_demo {
                        ui.badge("演示数据").warning();
                    } else if note.partial {
                        ui.badge("小组件数据（不含质变仪/派遣倒计时）").primary();
                    }
                });
                ui.text(format_args!(
                    "数据抓取于 {}",
                    note.fetched_at
                        .with_timezone(&chrono::Local)
                        .format("%H:%M:%S")
                ))
                .text_sm()
                .muted();
            });

        ui.grid(260.0).w_fill().gap(14).mt(8).children(|ui| {
            // 树脂卡
            let muted_bg = ui.theme().muted;
            ui.column()
                .p(16)
                .gap(8)
                .rounded(10)
                .bg(muted_bg)
                .children(|ui| {
                    ui.row()
                        .w_fill()
                        .justify_between()
                        .items_center()
                        .children(|ui| {
                            ui.text("原粹树脂").font_semibold();
                            ui.icon(IconName::Zap).text_color(col);
                        });
                    ui.text(format_args!("{cur_resin} / {}", note.max_resin))
                        .text_size(34.0)
                        .font_bold()
                        .text_color(col);
                    ui.progress(frac).w_fill();
                    ui.text(note.resin_full_eta_label()).text_sm().muted();
                    ui.text(format_args!(
                        "距离回满约 {}（每点 8 分钟）",
                        format_duration(note.resin_remaining_seconds())
                    ))
                    .text_sm()
                    .muted();
                });

            // 委托卡
            let task_done =
                note.finished_task_num >= note.total_task_num && note.total_task_num > 0;
            let task_frac = if note.total_task_num > 0 {
                note.finished_task_num as f64 / note.total_task_num as f64
            } else {
                0.0
            };
            let muted_bg = ui.theme().muted;
            ui.column()
                .p(16)
                .gap(8)
                .rounded(10)
                .bg(muted_bg)
                .children(|ui| {
                    ui.row()
                        .w_fill()
                        .justify_between()
                        .items_center()
                        .children(|ui| {
                            ui.text("每日委托").font_semibold();
                            ui.icon(IconName::Checklist)
                                .text_color(Color::hex(0x16a34a));
                        });
                    ui.text(format_args!(
                        "{} / {}",
                        note.finished_task_num, note.total_task_num
                    ))
                    .text_size(34.0)
                    .font_bold();
                    ui.progress(task_frac).w_fill();
                    ui.badge(note.task_status_label()).tone(
                        if note.extra_task_reward_received || task_done {
                            cpui::Tone::Success
                        } else {
                            cpui::Tone::Warning
                        },
                    );
                    ui.text(if task_done {
                        "记得前往凯瑟琳处领取额外奖励"
                    } else {
                        "完成后需手动领取奖励"
                    })
                    .text_sm()
                    .muted();
                });

            // 洞天宝钱
            let hc_frac = if note.max_home_coin > 0 {
                note.home_coin_now() as f64 / note.max_home_coin as f64
            } else {
                0.0
            };
            let muted_bg = ui.theme().muted;
            ui.column()
                .p(16)
                .gap(8)
                .rounded(10)
                .bg(muted_bg)
                .children(|ui| {
                    ui.row()
                        .w_fill()
                        .justify_between()
                        .items_center()
                        .children(|ui| {
                            ui.text("洞天宝钱").font_semibold();
                            ui.icon(IconName::Wallet).text_color(Color::hex(0xd97706));
                        });
                    if note.max_home_coin <= 0 {
                        ui.text("未解锁").text_size(28.0).font_bold();
                    } else {
                        ui.text(format_args!(
                            "{} / {}",
                            note.home_coin_now(),
                            note.max_home_coin
                        ))
                        .text_size(28.0)
                        .font_bold();
                    }
                    ui.progress(hc_frac).w_fill();
                    kv_row(ui, "储备上限", &format!("{}", note.max_home_coin));
                    kv_row(
                        ui,
                        "当前状态",
                        if hc_frac >= 1.0 {
                            "已满 · 请及时领取"
                        } else {
                            "持续积累中"
                        },
                    );
                });

            // 周本与质变仪
            let muted_bg = ui.theme().muted;
            ui.column()
                .p(16)
                .gap(8)
                .rounded(10)
                .bg(muted_bg)
                .children(|ui| {
                    ui.row()
                        .w_fill()
                        .justify_between()
                        .items_center()
                        .children(|ui| {
                            ui.text("周本与质变仪").font_semibold();
                            ui.icon(IconName::Flame).text_color(Color::hex(0xea580c));
                        });
                    let discount_used =
                        (note.resin_discount_limit - note.remain_resin_discount).max(0);
                    kv_row(
                        ui,
                        "树脂减半次数",
                        &format!("{discount_used}/{}", note.resin_discount_limit),
                    );
                    ui.progress(if note.resin_discount_limit > 0 {
                        discount_used as f64 / note.resin_discount_limit as f64
                    } else {
                        0.0
                    })
                    .w_fill();
                    kv_row(ui, "参量质变仪", &note.transformer_label());
                    kv_row(
                        ui,
                        "剩余持有数量",
                        &if note.partial {
                            "-".to_string()
                        } else {
                            format!("{}", note.transformer.obtain_num)
                        },
                    );
                });
        });
    });

    // 派遣详情
    ui.card().w_fill().children(|ui| {
        ui.row()
            .w_fill()
            .justify_between()
            .items_center()
            .children(|ui| {
                ui.heading(format_args!(
                    "探索派遣（{}/{}）",
                    note.current_expedition_num, note.max_expedition_num
                ));
                let exp_hint_color = if note.partial {
                    ui.theme().muted
                } else {
                    Color::hex(0x16a34a)
                };
                ui.text(if note.partial {
                    "状态来自小组件接口".to_string()
                } else {
                    format!("已完成 {} 项", note.expeditions_done_count())
                })
                .text_sm()
                .text_color(exp_hint_color);
            });
        if note.expeditions.is_empty() {
            ui.text("未派遣角色").muted().text_sm();
        } else {
            ui.grid(210.0).w_fill().gap(10).mt(6).children(|ui| {
                for (idx, exp) in note.expeditions.iter().enumerate() {
                    let border_c = ui.theme().border;
                    let accent_c = ui.theme().accent;
                    ui.row()
                        .p(10)
                        .gap(10)
                        .rounded(8)
                        .border(1, border_c)
                        .items_center()
                        .children(|ui| {
                            let done = exp.status.contains("Finished")
                                || exp.status.contains("完成")
                                || (!note.partial && exp.remaining_time <= 0);
                            ui.icon(if done {
                                IconName::Success
                            } else {
                                IconName::Clock
                            })
                            .size(20)
                            .text_color(if done {
                                Color::hex(0x16a34a)
                            } else {
                                accent_c
                            });
                            ui.column().gap(2).children(|ui| {
                                ui.text(format_args!("派遣 #{}", idx + 1))
                                    .text_sm()
                                    .font_medium();
                                ui.text(if done {
                                    "已完成，可收取"
                                } else {
                                    "探索进行中"
                                })
                                .text_sm()
                                .muted();
                            });
                        });
                }
            });
        }
    });
}
