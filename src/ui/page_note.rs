use cpui::{Color, IconName, Ui};

use super::page_home::kv_row;
use super::{resin_color, HutaoApp};
use crate::dailynote::{format_duration, DailyNote};

impl HutaoApp {
    pub fn render_note(&mut self, ui: &mut Ui<'_>) {
        let mut import_cookie_file = false;

        let mut uid_input = self.settings.uid_input.clone();
        let mut cookie_input = self.settings.cookie.clone();
        let remember_cookie = self.settings.remember_cookie;
        let auto_refresh = self.settings.auto_refresh_note;
        let mut auto_secs = self.settings.auto_refresh_note_secs as i64;
        let mut refresh_clicked = false;
        let mut save_clicked = false;
        let mut demo_clicked = false;

        ui.row().w_fill().h_fill().children(|ui| {
            // 左侧：凭据与设置面板
            ui.column().w(380).h_fill().p(20).gap(12).children(|ui| {
                ui.card().w_fill().children(|ui| {
                    ui.heading("账号凭据");
                    ui.text("UID（游戏角色 ID）").text_sm().muted();
                    ui.text_input(&mut uid_input).placeholder("例如 123456789").w_fill();

                    ui.row().w_fill().justify_between().items_center().mt(6).children(|ui| {
                        ui.text("米游社 Cookie").text_sm().muted();
                        if ui.button("查看 / 隐藏").link().small().clicked() {
                            self.show_cookie = !self.show_cookie;
                        }
                    });
                    let input = ui.text_input(&mut cookie_input).placeholder("粘贴完整 Cookie（含 cookie_token_v2 / account_id）").w_fill();
                    if self.show_cookie {
                        input.revealable();
                    } else {
                        input.password().revealable();
                    }
                    if ui.button("从 cookie.txt 文件导入").ghost().small().icon(IconName::FolderOpen).clicked() {
                        import_cookie_file = true;
                    }
                    ui.text("Cookie 仅用于向米游社官方接口发起签名请求；请勿分享给他人或提交到任何公开渠道。")
                        .text_sm().muted();

                    let mut rem = remember_cookie;
                    if ui.switch(&mut rem, "在本机记住 Cookie（明文保存在本地数据目录）").changed() {
                        self.settings.remember_cookie = rem;
                        self.save_settings();
                    }

                    if ui.button("保存凭据设置").outline().w_fill().clicked() {
                        save_clicked = true;
                    }

                    ui.row().w_fill().gap(8).children(|ui| {
                        if ui.button(if self.note_loading { "查询中..." } else { "查询实时便笺" })
                            .primary()
                            .w_fill()
                            .icon(IconName::Refresh)
                            .disabled(self.note_loading)
                            .clicked()
                        {
                            refresh_clicked = true;
                        }
                        if ui.button("演示数据").outline().disabled(self.note_loading).clicked() {
                            demo_clicked = true;
                        }
                    });
                    let mut ar = auto_refresh;
                    if ui.switch(&mut ar, "自动定时刷新").changed() {
                        self.settings.auto_refresh_note = ar;
                        self.save_settings();
                    }
                    if self.settings.auto_refresh_note {
                        ui.row().w_fill().gap(8).items_center().children(|ui| {
                            ui.text("刷新间隔(秒)").text_sm().muted();
                            if ui.number_input(&mut auto_secs, 60..=3600).step(30).w(130).changed() {
                                self.settings.auto_refresh_note_secs = auto_secs as u64;
                                self.save_settings();
                            }
                        });
                    }
                });
                ui.alert("国服查询如遇到 1034 返回码，属于米游社风控验证码拦截；可在浏览器登录米游社并刷新一次个人主页后重试。")
                    .title("接口说明")
                    .warning();
            });

            // 右侧：便笺展示
            ui.scroll().w(cpui::Sizing::Grow(1.0)).min_w(0).h_fill().p(20).gap(16).children(|ui| {
                if let Some(note) = self.note.clone() {
                    render_note_cards(ui, &note);
                } else {
                    ui.empty("还没有实时便笺数据")
                        .icon(IconName::Clock)
                        .description("在左侧填入 UID 与 Cookie 点击“查询实时便笺”，或点击“演示数据”预览效果");
                }
            });
        });

        if import_cookie_file {
            ui.show_file_dialog(
                "note-cookie-file",
                cpui::FileDialog::open_file()
                    .filter("Text", &["txt"])
                    .title("选择保存 Cookie 的文本文件"),
            );
        }
        if let Some(paths) = ui.file_dialog_result("note-cookie-file") {
            if let Some(first) = paths.first() {
                match std::fs::read_to_string(first) {
                    Ok(text) => {
                        self.settings.cookie = text.trim().to_string();
                        ui.toast("Cookie 已从文件读入（未保存磁盘除非勾选记住）")
                            .success();
                    }
                    Err(e) => {
                        ui.toast("读取失败").description(e.to_string()).danger();
                    }
                }
            }
        }

        self.settings.uid_input = uid_input;
        self.settings.cookie = cookie_input;
        if save_clicked {
            self.save_settings();
            ui.toast("设置已保存").success();
        }
        if refresh_clicked {
            // 先把左侧输入框的值同步到 self.settings 再发起查询
            self.trigger_note_refresh(ui);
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
                        &format!("{}", note.transformer.obtain_num),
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
                ui.text(format_args!("已完成 {} 项", note.expeditions_done_count()))
                    .text_sm()
                    .text_color(Color::hex(0x16a34a));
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
                            let done = exp.remaining_time <= 0 || exp.status.contains("Finished");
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
