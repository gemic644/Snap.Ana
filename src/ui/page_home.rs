use cpui::{Color, IconName, Ui};

use super::{resin_color, HutaoApp, Page};
use crate::gacha::predict_pulls;

impl HutaoApp {
    pub fn render_home(&mut self, ui: &mut Ui<'_>) {
        ui.scroll().fill().p(20).gap(16).children(|ui| {
            // 顶部横幅
            let accent = ui.theme().accent;
            ui.row()
                .w_fill()
                .p(22)
                .gap(20)
                .rounded(12)
                .bg_gradient(cpui::Gradient::linear(
                    20.0,
                    Color::hex(0xc23b2b),
                    Color::hex(0xe8804d),
                ))
                .items_center()
                .children(|ui| {
                    ui.column().w(64).h(64).center().rounded(16).bg(Color::hex(0xffffff).alpha(0.2)).children(|ui| {
                        ui.text("桃").text_size(32.0).font_bold().text_color(Color::hex(0xffffff));
                    });
                    ui.column().w_fill().gap(6).children(|ui| {
                        ui.text("胡桃工具箱 · Snap Hutao Remastered").text_size(22.0).font_bold().text_color(Color::hex(0xffffff));
                        ui.text("Rust + CPUI 原生重写  ·  本地 SQLite 存储  ·  零 GPU 依赖  ·  可选注入解锁（默认关闭）")
                            .text_color(Color::hex(0xfff3ec).alpha(0.92))
                            .text_size(13.0);
                    });
                    if ui.button("启动游戏").icon(IconName::Rocket).large().clicked() {
                        self.page = Page::Launch;
                    }
                });
            let _ = accent;

            // 三张核心状态卡
            ui.grid(300.0).w_fill().gap(14).children(|ui| {
                self.home_resin_card(ui);
                self.home_gacha_card(ui);
                self.home_launch_card(ui);
            });

            // 下半区：各卡池保底条 + 最近五星 + 安全说明
            ui.row().w_fill().gap(14).items_start().children(|ui| {
                ui.column().w_fill().gap(14).children(|ui| {
                    ui.card().w_fill().children(|ui| {
                        ui.row().w_fill().justify_between().items_center().children(|ui| {
                            ui.heading("各卡池当前保底进度");
                            if ui.button("查看祈愿详情 →").link().clicked() {
                                self.page = Page::Gacha;
                            }
                        });
                        if self.items.is_empty() {
                            ui.empty("暂无祈愿数据")
                                .icon(IconName::Star)
                                .description("前往“祈愿记录”导入 UIGF 文件或从游戏抓取，也可载入演示数据体验界面");
                        } else {
                            for idx in [0usize, 1, 2, 3] {
                                if let Some(s) = self.summaries.get(idx) {
                                    let frac = (s.pity_five as f64 / s.hard_pity_five as f64).clamp(0.0, 1.0);
                                    ui.column().w_fill().gap(4).mt(6).children(|ui| {
                                        ui.row().w_fill().justify_between().children(|ui| {
                                            ui.text(s.name).font_medium();
                                            ui.text(format!(
                                                "已垫 {} / {} 抽  ·  共 {} 抽  ·  出金均 {} 抽",
                                                s.pity_five,
                                                s.hard_pity_five,
                                                s.total_pulls,
                                                fmt_f1(s.avg_five_pull)
                                            ))
                                            .text_sm()
                                            .muted();
                                        });
                                        ui.progress(frac).w_fill();
                                    });
                                }
                            }
                        }
                    });
                });

                ui.column().w(360).gap(14).children(|ui| {
                    ui.card().w_fill().children(|ui| {
                        ui.heading("最近五星记录");
                        let recent: Vec<_> = self
                            .summaries
                            .first()
                            .map(|s| s.five_stars.iter().rev().take(5).cloned().collect::<Vec<_>>())
                            .unwrap_or_default();
                        if recent.is_empty() {
                            ui.text("暂无五星记录（展示来自角色活动祈愿）").muted().text_sm();
                        } else {
                            for rec in recent {
                                let accent_c = ui.theme().accent;
                                            ui.row().w_fill().justify_between().items_center().py(3).children(|ui| {
                                    ui.column().gap(1).children(|ui| {
                                        ui.row().gap(6).children(|ui| {
                                            ui.badge("5★").warning();
                                            ui.text(rec.name).font_medium();
                                        });
                                        ui.text(&rec.time_label).text_sm().muted();
                                    });
                                    ui.column().items_end().gap(2).children(|ui| {
                                        ui.text(format_args!("{} 抽", rec.pull)).font_semibold().text_color(accent_c);
                                        ui.badge(if rec.is_up { "UP" } else { "常驻/歪" })
                                            .tone(if rec.is_up { cpui::Tone::Success } else { cpui::Tone::Neutral });
                                    });
                                });
                            }
                        }
                    });
                    ui.card().w_fill().children(|ui| {
                        ui.row().gap(8).items_center().children(|ui| {
                            ui.icon(IconName::ShieldCheck).size(18).text_color(Color::hex(0x16a34a));
                            ui.heading("账号安全与隐私");
                        });
                        ui.text("· 默认只拼接官方 Unity 启动参数；解锁帧率/FOV 为独立可选模块，需主动开启并自负风险。")
                            .text_sm().muted();
                        ui.text("· Cookie 与祈愿链接仅保存在本机，只有显式勾选“记住 Cookie”才写入磁盘。")
                            .text_sm().muted();
                        ui.text("· 开源 MIT 许可，非米哈游官方产品。").text_sm().muted();
                    });
                });
            });
        });
    }

    fn home_resin_card(&mut self, ui: &mut Ui<'_>) {
        ui.card().w_fill().h_fill().children(|ui| {
            ui.row()
                .w_fill()
                .justify_between()
                .items_center()
                .children(|ui| {
                    ui.heading("实时便笺");
                    if ui
                        .button("刷新")
                        .small()
                        .ghost()
                        .icon(IconName::Refresh)
                        .clicked()
                    {
                        self.trigger_note_refresh(ui);
                    }
                });
            if let Some(note) = self.note.clone() {
                let cur = note.resin_now();
                let frac = note.resin_fraction();
                let col = resin_color(frac, cur >= note.max_resin);
                ui.text(format_args!("{cur} / {}", note.max_resin))
                    .text_size(28.0)
                    .font_bold()
                    .text_color(col);
                ui.progress(frac).w_fill();
                ui.row().w_fill().justify_between().children(|ui| {
                    ui.text(note.resin_full_eta_label()).text_sm().muted();
                    ui.text(format!("UID {}", note.uid)).text_sm().muted();
                });
                ui.separator();
                kv_row(
                    ui,
                    "每日委托",
                    &format!(
                        "{}/{} · {}",
                        note.finished_task_num,
                        note.total_task_num,
                        note.task_status_label()
                    ),
                );
                kv_row(
                    ui,
                    "洞天宝钱",
                    &format!("{}/{}", note.home_coin_now(), note.max_home_coin),
                );
                kv_row(
                    ui,
                    "探索派遣",
                    &format!(
                        "已完成 {}/{} 个",
                        note.expeditions_done_count(),
                        note.expeditions.len()
                    ),
                );
                if note.is_demo {
                    ui.text("当前为演示便笺数据")
                        .text_sm()
                        .text_color(Color::hex(0xd97706));
                }
            } else {
                ui.text("尚未获取实时便笺").muted();
                ui.text("填入 UID 与米游社 Cookie 后可查询实时树脂；也可点下方体验演示数据。")
                    .text_sm()
                    .muted();
                if ui.button("体验演示便笺").outline().small().clicked() {
                    self.load_demo_note(ui);
                }
                if ui.button("前往便笺设置").link().small().clicked() {
                    self.page = Page::DailyNote;
                }
            }
        });
    }

    fn home_gacha_card(&mut self, ui: &mut Ui<'_>) {
        ui.card().w_fill().h_fill().children(|ui| {
            ui.row()
                .w_fill()
                .justify_between()
                .items_center()
                .children(|ui| {
                    ui.heading("角色活动祈愿");
                    ui.badge(format!(
                        "{} 抽",
                        self.summaries.first().map(|s| s.total_pulls).unwrap_or(0)
                    ))
                    .primary();
                });
            let s = self.summaries.first().cloned();
            match s {
                Some(s) if s.total_pulls > 0 => {
                    let pred = predict_pulls(s.pity_five, s.query_type);
                    ui.row()
                        .w_fill()
                        .justify_between()
                        .items_end()
                        .children(|ui| {
                            ui.column().gap(2).children(|ui| {
                                ui.text("当前垫抽").text_sm().muted();
                                ui.text(format_args!("{}", s.pity_five))
                                    .text_size(28.0)
                                    .font_bold();
                            });
                            ui.column().items_end().gap(2).children(|ui| {
                                ui.text("平均出金").text_sm().muted();
                                ui.text(format_args!("{} 抽", fmt_f1(s.avg_five_pull)))
                                    .text_size(20.0)
                                    .font_semibold();
                            });
                        });
                    ui.text(format_args!(
                        "下一抽出金概率 {:.1}%  ·  预计 {} 抽左右出金（{:.0}% 概率）",
                        pred.next_five_prob * 100.0,
                        pred.most_likely_pulls_left,
                        pred.most_likely_prob * 100.0
                    ))
                    .text_sm()
                    .muted();
                    kv_row(ui, "UP 命中率", &format!("{:.1}%", s.up_percent));
                    ui.row().w_fill().gap(8).mt(4).children(|ui| {
                        if ui.button("祈愿记录").primary().small().w_fill().clicked() {
                            self.page = Page::Gacha;
                        }
                        if self.items.is_empty()
                            && ui.button("载入演示").outline().small().clicked()
                        {
                            self.load_demo_gacha(ui);
                        }
                    });
                }
                _ => {
                    ui.text("本地还没有祈愿记录").muted();
                    ui.text("支持 UIGF v2/v3/v4 导入，或从游戏 webCaches / 祈愿链接在线抓取。")
                        .text_sm()
                        .muted();
                    if ui.button("载入演示数据体验").primary().small().clicked() {
                        self.load_demo_gacha(ui);
                    }
                    if ui.button("去导入 / 抓取").link().small().clicked() {
                        self.page = Page::Gacha;
                    }
                }
            }
        });
    }

    fn home_launch_card(&mut self, ui: &mut Ui<'_>) {
        ui.card().w_fill().h_fill().children(|ui| {
            ui.row()
                .w_fill()
                .justify_between()
                .items_center()
                .children(|ui| {
                    ui.heading("快速启动");
                    ui.badge(if self.game_running {
                        "运行中"
                    } else {
                        "未运行"
                    })
                    .tone(if self.game_running {
                        cpui::Tone::Success
                    } else {
                        cpui::Tone::Neutral
                    });
                });
            ui.text(if self.settings.launch.game_exe_path.is_empty() {
                "尚未配置游戏路径"
            } else {
                self.settings.launch.game_exe_path.as_str()
            })
            .text_sm()
            .mono()
            .muted()
            .truncate();
            let args_preview = crate::launcher::format_preview(
                "",
                &crate::launcher::build_arguments(&self.settings.launch),
            );
            ui.text(args_preview.trim().to_string())
                .text_sm()
                .muted()
                .line_clamp(2);

            let w = self.settings.launch.width;
            let h = self.settings.launch.height;
            ui.row().w_fill().gap(8).items_center().children(|ui| {
                ui.checkbox(&mut self.settings.launch.is_fullscreen, "全屏");
                ui.text(format_args!("{w}×{h}")).text_sm().muted();
            });
            let mut borderless = self.settings.launch.is_borderless;
            ui.row().gap(8).items_center().children(|ui| {
                ui.checkbox(&mut borderless, "无边框窗口");
            });
            self.settings.launch.is_borderless = borderless;

            if ui
                .button("立即启动游戏")
                .primary()
                .w_fill()
                .icon(IconName::Play)
                .clicked()
            {
                self.try_launch_game(ui);
            }
            if ui.button("调整启动参数").link().small().clicked() {
                self.page = Page::Launch;
            }
        });
    }

    pub fn load_demo_gacha(&mut self, ui: &mut Ui<'_>) {
        let uid = if self.settings.uid_input.trim().is_empty() {
            "123456789"
        } else {
            self.settings.uid_input.trim()
        };
        let items = crate::demo::sample_gacha_items(uid);
        match self.db.upsert_items(&items) {
            Ok(_) => {
                self.uid_filter = Some(uid.to_string());
                self.reload_archives_and_items();
                ui.toast("已载入演示祈愿数据")
                    .description(format!(
                        "写入 {} 条模拟记录（可随时在设置页清空）",
                        items.len()
                    ))
                    .success();
            }
            Err(e) => {
                ui.toast("载入失败").description(e.to_string()).danger();
            }
        }
    }

    pub fn load_demo_note(&mut self, ui: &mut Ui<'_>) {
        let uid = if self.settings.uid_input.trim().is_empty() {
            "123456789"
        } else {
            self.settings.uid_input.trim()
        };
        let note = crate::demo::sample_daily_note(uid);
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
