use cpui::{Color, FileDialog, Font, IconName, Rect, Sizing, TableColumn, Ui};

use super::page_home::fmt_f1;
use super::{GachaTab, HutaoApp};
use crate::gacha::{predict_pulls, GachaQuery};
use crate::models::{GachaItem, Quality, QUERY_TYPES};

impl HutaoApp {
    pub fn render_gacha(&mut self, ui: &mut Ui<'_>) {
        let mut do_import_dialog = false;
        let mut do_export_dialog = false;
        let mut do_csv_dialog = false;
        let mut do_extract_url = false;
        let mut do_start_fetch: Option<bool> = None; // Some(lazy)
        let mut do_cancel_fetch = false;

        // 处理文件对话框返回
        if let Some(paths) = ui.file_dialog_result("uigf-import") {
            if let Some(p) = paths.first().cloned() {
                let db_path = crate::storage::default_db_path();
                self.bridge.start_uigf_import(ui.waker(), p, db_path);
                ui.toast("正在后台导入 UIGF 文件...").primary();
            }
        }
        if let Some(paths) = ui.file_dialog_result("uigf-export") {
            if let Some(p) = paths.first().cloned() {
                let items = self.items.clone();
                self.bridge.start_uigf_export(ui.waker(), items, p, false);
            }
        }
        if let Some(paths) = ui.file_dialog_result("csv-export") {
            if let Some(p) = paths.first().cloned() {
                let items = self.items.clone();
                self.bridge.start_uigf_export(ui.waker(), items, p, true);
            }
        }

        ui.column().w_fill().h_fill().p(20).gap(12).children(|ui| {
            // 第一行：UID 选择 + 导入导出工具条
            ui.card().w_fill().py(10).children(|ui| {
                ui.row().w_fill().justify_between().items_center().gap(12).children(|ui| {
                    ui.row().gap(8).items_center().children(|ui| {
                        ui.text("UID 档案").text_sm().font_semibold();
                        let mut options: Vec<(Option<String>, String)> = vec![(None, "全部 UID 汇总".to_string())];
                        for a in &self.archives {
                            options.push((Some(a.uid.clone()), format!("{} ({} 条)", a.uid, a.item_count)));
                        }
                        let cur = self.uid_filter.clone();
                        if ui.select(&mut self.uid_filter, &options).w(220).changed() {
                            if self.uid_filter != cur {
                                self.reload_archives_and_items();
                            }
                        }
                    });

                    ui.row().gap(8).children(|ui| {
                        if ui.button("导入 UIGF").outline().small().icon(IconName::Upload).clicked() {
                            do_import_dialog = true;
                        }
                        if ui.button("导出 UIGF v4").outline().small().icon(IconName::Download).clicked() {
                            do_export_dialog = true;
                        }
                        if ui.button("导出 CSV").ghost().small().icon(IconName::FileText).clicked() {
                            do_csv_dialog = true;
                        }
                        if ui.button("演示数据").ghost().small().icon(IconName::Sparkle).clicked() {
                            self.load_demo_gacha(ui);
                        }
                    });
                });
            });

            // 第二行：祈愿抓取折叠面板
            ui.collapsible("在线抓取祈愿记录（从游戏缓存提取或粘贴链接）").children(|ui| {
                let border_c = ui.theme().border;
                ui.column().w_fill().p(12).gap(10).rounded(8).border(1, border_c).children(|ui| {
                    ui.row().w_fill().gap(8).items_center().children(|ui| {
                        ui.text_input(&mut self.gacha_url_input)
                            .placeholder("粘贴祈愿历史记录 URL（含 authkey），或点击右侧“从游戏缓存提取”自动获取")
                            .w_fill()
                            .mono()
                            .disabled(self.fetch_in_flight);
                        if ui.button("从游戏缓存提取").outline().disabled(self.fetch_in_flight).clicked() {
                            do_extract_url = true;
                        }
                        ui.key("parse-paste", |ui| {
                            if ui.button("粘贴剪贴板").ghost().disabled(self.fetch_in_flight).clicked() {
                                if let Some(text) = ui.clipboard_text() {
                                    self.gacha_url_input = text;
                                }
                            }
                        });
                    });

                    ui.row().w_fill().justify_between().items_center().children(|ui| {
                        ui.row().gap(10).items_center().children(|ui| {
                            let type_opts: Vec<(usize, String)> = std::iter::once((0usize, "全部 5 类卡池".to_string()))
                                .chain(QUERY_TYPES.iter().enumerate().map(|(i, &c)| {
                                    (i + 1, crate::models::GachaType::from_code(c).map(|t| t.label()).unwrap_or("").to_string())
                                }))
                                .collect();
                            ui.select(&mut self.fetch_type_choice, &type_opts).w(190).disabled(self.fetch_in_flight);
                            if ui.button("增量更新").primary().disabled(self.fetch_in_flight).icon(IconName::Refresh).clicked() {
                                do_start_fetch = Some(true);
                            }
                            if ui.button("全量重新拉取").outline().disabled(self.fetch_in_flight).clicked() {
                                do_start_fetch = Some(false);
                            }
                            if self.fetch_in_flight && ui.button("取消").danger().clicked() {
                                do_cancel_fetch = true;
                            }
                        });
                        ui.text("速度限制约 1s/页，保护账号安全").text_sm().muted();
                    });

                    if let Some(p) = &self.fetch_progress {
                        ui.row().w_fill().gap(8).items_center().children(|ui| {
                            ui.spinner();
                            ui.text(&p.message).text_sm();
                        });
                        let pct = ((p.total_new_items % 200) as f64) / 200.0;
                        ui.progress(pct.max(0.05)).w_fill();
                    }
                });
            });

            // 标签页切换
            ui.tabs(&mut self.gacha_tab, &[
                (GachaTab::Overview, "概率与保底统计"),
                (GachaTab::FiveStars, "五星出金记录"),
                (GachaTab::History, "全部抽卡明细"),
            ]);

            match self.gacha_tab {
                GachaTab::Overview => self.render_gacha_overview(ui),
                GachaTab::FiveStars => self.render_five_stars(ui),
                GachaTab::History => self.render_history_table(ui),
            }
        });

        // 文件对话框触发
        if do_import_dialog {
            ui.show_file_dialog(
                "uigf-import",
                FileDialog::open_file()
                    .filter("UIGF JSON", &["json"])
                    .title("选择 UIGF 格式祈愿记录 JSON"),
            );
        }
        if do_export_dialog {
            if self.items.is_empty() {
                ui.toast("当前没有可导出的记录").warning();
            } else {
                ui.show_file_dialog(
                    "uigf-export",
                    FileDialog::save_file()
                        .file_name("uigf_export.json")
                        .filter("JSON", &["json"])
                        .title("导出 UIGF v4 文件"),
                );
            }
        }
        if do_csv_dialog {
            if self.items.is_empty() {
                ui.toast("当前没有可导出的记录").warning();
            } else {
                ui.show_file_dialog(
                    "csv-export",
                    FileDialog::save_file()
                        .file_name("gacha_history.csv")
                        .filter("CSV", &["csv"])
                        .title("导出 CSV 表格"),
                );
            }
        }
        if do_extract_url {
            let exe = self.settings.launch.game_exe_path.clone();
            if exe.trim().is_empty() {
                ui.toast("请先在“游戏启动”页设置游戏主程序路径").warning();
            } else {
                self.bridge.start_extract_url(ui.waker(), exe);
                ui.toast("正在扫描游戏 webCaches 缓存...").primary();
            }
        }
        if let Some(lazy) = do_start_fetch {
            self.start_fetch_gacha(ui, lazy);
        }
        if do_cancel_fetch {
            self.cancel.cancel();
            self.fetch_in_flight = false;
            self.fetch_progress = None;
            ui.toast("正在取消抓取...").warning();
        }
    }

    fn start_fetch_gacha(&mut self, ui: &mut Ui<'_>, lazy: bool) {
        match GachaQuery::parse(&self.gacha_url_input) {
            Ok(query) => {
                let only_type = if self.fetch_type_choice == 0 {
                    None
                } else {
                    QUERY_TYPES.get(self.fetch_type_choice - 1).copied()
                };
                self.cancel = crate::background::CancelFlag::default();
                self.fetch_in_flight = true;
                self.fetch_progress = None;
                self.bridge.start_fetch(
                    ui.waker(),
                    query,
                    only_type,
                    lazy,
                    std::sync::Arc::clone(&self.db),
                    self.cancel.clone(),
                );
            }
            Err(e) => {
                ui.toast("链接无效")
                    .description(e.to_string())
                    .danger()
                    .duration(std::time::Duration::from_secs(6));
            }
        }
    }

    fn render_gacha_overview(&mut self, ui: &mut Ui<'_>) {
        if self.items.is_empty() {
            ui.empty("当前筛选范围暂无祈愿记录")
                .icon(IconName::Star)
                .description("在上方导入 UIGF 文件、在线抓取，或点击“演示数据”查看统计效果");
            return;
        }

        ui.column().w_fill().h_fill().gap(12).children(|ui| {
            // 7 类卡池汇总卡网格
            ui.grid(250.0).w_fill().gap(10).children(|ui| {
                for (idx, s) in self.summaries.iter().enumerate() {
                    let selected = self.selected_summary == idx;
                    let border_c = if selected {
                        ui.theme().accent
                    } else {
                        ui.theme().border
                    };
                    let clicked = ui
                        .container(
                            cpui::Style::column()
                                .w_fill()
                                .p(12)
                                .gap(6)
                                .rounded(10)
                                .bg(ui.theme().surface)
                                .border(if selected { 2 } else { 1 }, border_c),
                        )
                        .children_with_response(|ui| {
                            ui.row()
                                .w_fill()
                                .justify_between()
                                .items_center()
                                .children(|ui| {
                                    ui.text(s.name).font_semibold().truncate();
                                    ui.text(format_args!("{}", s.total_pulls)).text_sm().muted();
                                });
                            ui.row()
                                .w_fill()
                                .justify_between()
                                .items_end()
                                .children(|ui| {
                                    ui.column().gap(2).children(|ui| {
                                        ui.text("已垫抽").text_sm().muted();
                                        ui.row().gap(2).items_baseline().children(|ui| {
                                            let accent_c = ui.theme().accent;
                                            ui.text(format_args!("{}", s.pity_five))
                                                .text_size(24.0)
                                                .font_bold()
                                                .text_color(accent_c);
                                            ui.text(format_args!("/ {}", s.hard_pity_five))
                                                .text_sm()
                                                .muted();
                                        });
                                    });
                                    ui.column().items_end().gap(2).children(|ui| {
                                        ui.text("平均出金").text_sm().muted();
                                        ui.text(format!("{} 抽", fmt_f1(s.avg_five_pull)))
                                            .font_semibold();
                                    });
                                });
                            ui.row().w_fill().justify_between().children(|ui| {
                                ui.text(format_args!(
                                    "5★ {}  ·  4★ {}",
                                    s.total_five, s.total_four
                                ))
                                .text_sm()
                                .muted();
                                ui.text(format_args!("UP率 {:.0}%", s.up_percent))
                                    .text_sm()
                                    .muted();
                            });
                        })
                        .1;
                    // 点击卡片切换下方详情
                    if clicked.pressed() && clicked.released() {
                        self.selected_summary = idx;
                    }
                }
            });

            // 下方：选中卡池详情 + 画布 + 出金预测
            let Some(s) = self.summaries.get(self.selected_summary).cloned() else {
                return;
            };
            ui.row()
                .w_fill()
                .h_fill()
                .gap(12)
                .items_start()
                .children(|ui| {
                    // 左：详情指标 + 抽数柱状图
                    ui.column()
                        .w(cpui::Sizing::Grow(1.0))
                        .min_w(0)
                        .gap(10)
                        .children(|ui| {
                            ui.card().w_fill().children(|ui| {
                                ui.row()
                                    .w_fill()
                                    .justify_between()
                                    .items_center()
                                    .children(|ui| {
                                        ui.heading(format_args!("{} · 出金抽数分布", s.name));
                                        ui.row().gap(12).children(|ui| {
                                            ui.row().gap(4).items_center().children(|ui| {
                                                ui.icon(IconName::Bookmark)
                                                    .size(10)
                                                    .text_color(Color::hex(0x22c55e));
                                                ui.text("UP").text_sm().muted();
                                            });
                                            ui.row().gap(4).items_center().children(|ui| {
                                                ui.icon(IconName::Bookmark)
                                                    .size(10)
                                                    .text_color(Color::hex(0xef4444));
                                                ui.text("非UP").text_sm().muted();
                                            });
                                        });
                                    });
                                if s.five_stars.is_empty() {
                                    ui.column().w_fill().py(24).children(|ui| {
                                        ui.text("暂无五星出货记录，每次出金后会在此绘制抽数柱状图")
                                            .muted()
                                            .text_sm();
                                    });
                                } else {
                                    let points: Vec<(i32, bool)> =
                                        s.five_stars.iter().map(|f| (f.pull, f.is_up)).collect();
                                    let total_five = points.len();
                                    let pity_col = ui.theme().accent;
                                    let muted_col = ui.theme().muted_foreground;
                                    let max_draw = 40usize.min(total_five);
                                    ui.canvas(Sizing::FILL, 150.0).paint(move |p| {
                                        let (w, h) = p.size();
                                        let pad_b = 24.0;
                                        let plot_h = h - pad_b - 8.0;
                                        // 网格线：0 / 30 / 60 / 90 抽
                                        for mark in [0.0_f32, 30.0, 60.0, 90.0] {
                                            let y = pad_b + plot_h - (mark / 90.0) * plot_h;
                                            p.line((0.0, y), (w, y), 1.0, muted_col.alpha(0.2));
                                            p.text(
                                                Font::ui(10.0),
                                                (0.0, y - 12.0),
                                                format!("{mark:.0}"),
                                                muted_col,
                                            );
                                        }
                                        let start = total_five - max_draw;
                                        let bar_slot = (w - 34.0) / max_draw as f32;
                                        let bar_w = (bar_slot * 0.68).min(28.0);
                                        for (i, &(pull, is_up)) in
                                            points.iter().skip(start).enumerate()
                                        {
                                            let bh = (pull as f32 / 90.0).clamp(0.02, 1.0) * plot_h;
                                            let x = 34.0
                                                + i as f32 * bar_slot
                                                + (bar_slot - bar_w) / 2.0;
                                            let y = pad_b + plot_h - bh;
                                            let col = if is_up {
                                                Color::hex(0x22c55e)
                                            } else {
                                                Color::hex(0xef4444)
                                            };
                                            p.rounded(Rect::new(x, y, bar_w, bh), 3.0, col);
                                            if bar_w >= 14.0 {
                                                p.text(
                                                    Font::ui(10.0),
                                                    (x, y - 12.0),
                                                    format!("{pull}"),
                                                    pity_col,
                                                );
                                            }
                                        }
                                    });
                                    ui.text(format_args!(
                                        "显示最近 {max_draw} 个五星（共 {} 个五星）",
                                        s.total_five
                                    ))
                                    .text_sm()
                                    .muted();
                                }
                            });

                            // 四星/三星比率条
                            ui.card().w_fill().py(10).children(|ui| {
                                ui.row().w_fill().justify_between().children(|ui| {
                                    ui.text(format_args!(
                                        "5★：{} ({:.2}%)",
                                        s.total_five, s.five_percent
                                    ))
                                    .text_sm();
                                    ui.text(format_args!(
                                        "4★：{} ({:.2}%)",
                                        s.total_four, s.four_percent
                                    ))
                                    .text_sm();
                                    ui.text(format_args!(
                                        "3★：{} ({:.2}%)",
                                        s.total_three, s.three_percent
                                    ))
                                    .text_sm();
                                    ui.text(format_args!(
                                        "统计区间：{} ~ {}",
                                        s.from_label, s.to_label
                                    ))
                                    .text_sm()
                                    .muted();
                                });
                            });
                        });

                    // 右：出金预测与保底指标
                    ui.column()
                        .w(cpui::Sizing::Grow(0.48))
                        .min_w(0)
                        .gap(10)
                        .children(|ui| {
                            let pred = predict_pulls(s.pity_five, s.query_type);
                            ui.card().w_fill().children(|ui| {
                                ui.heading("出金预测（软保底模型）");
                                ui.row()
                                    .w_fill()
                                    .justify_between()
                                    .items_end()
                                    .mt(6)
                                    .children(|ui| {
                                        ui.column().gap(2).children(|ui| {
                                            ui.text("下一抽出金概率").text_sm().muted();
                                            let accent_c = ui.theme().accent;
                                            ui.text(format_args!(
                                                "{:.2}%",
                                                pred.next_five_prob * 100.0
                                            ))
                                            .text_size(26.0)
                                            .font_bold()
                                            .text_color(accent_c);
                                        });
                                        ui.column().items_end().gap(2).children(|ui| {
                                            ui.text("最可能在").text_sm().muted();
                                            ui.text(format_args!(
                                                "{} 抽",
                                                pred.most_likely_pulls_left
                                            ))
                                            .text_size(20.0)
                                            .font_semibold();
                                        });
                                    });
                                ui.separator();
                                stat_kv(
                                    ui,
                                    "中位数剩余抽数（50% 概率出金）",
                                    &format!("{} 抽", pred.median_pulls_left),
                                );
                                stat_kv(
                                    ui,
                                    "未来 10 抽内出金概率",
                                    &format!("{:.1}%", pred.within_ten_prob * 100.0),
                                );
                                stat_kv(
                                    ui,
                                    "距离硬保底最多还剩",
                                    &format!("{} 抽", s.hard_pity_remaining()),
                                );
                                stat_kv(
                                    ui,
                                    "距进入软保底区间",
                                    &format!("{} 抽", s.soft_pity_remaining()),
                                );
                                ui.text("基于公示基础概率与软保底递增模型的条件概率估计，仅供参考")
                                    .text_sm()
                                    .muted()
                                    .mt(4);
                            });

                            ui.card().w_fill().children(|ui| {
                                ui.heading("卡池统计指标");
                                stat_kv(
                                    ui,
                                    "四星当前垫抽 / 保底",
                                    &format!("{} / {}", s.pity_four, s.hard_pity_four),
                                );
                                stat_kv(
                                    ui,
                                    "最欧 / 最非出金",
                                    &format!("{} / {} 抽", s.min_five_pull, s.max_five_pull),
                                );
                                stat_kv(
                                    ui,
                                    "平均每个五星抽数",
                                    &format!("{} 抽", fmt_f1(s.avg_five_pull)),
                                );
                                stat_kv(
                                    ui,
                                    "平均每个 UP 抽数",
                                    &format!("{} 抽", fmt_f1(s.avg_up_five_pull)),
                                );
                                stat_kv(ui, "五星中 UP 占比", &format!("{:.1}%", s.up_percent));
                                if s.lose_streak > 0 {
                                    ui.badge(format_args!(
                                        "当前已连歪 {} 次 · 下一次大概率为大保底",
                                        s.lose_streak
                                    ))
                                    .warning()
                                    .mt(6);
                                }
                            });
                        });
                });
        });
    }

    fn render_five_stars(&mut self, ui: &mut Ui<'_>) {
        let Some(s) = self.summaries.get(self.selected_summary).cloned() else {
            return;
        };
        ui.row()
            .w_fill()
            .justify_between()
            .items_center()
            .children(|ui| {
                ui.row().gap(8).items_center().children(|ui| {
                    ui.text("卡池筛选").text_sm().muted();
                    let opts: Vec<(usize, String)> = self
                        .summaries
                        .iter()
                        .enumerate()
                        .map(|(i, s)| (i, s.name.to_string()))
                        .collect();
                    if ui
                        .select(&mut self.selected_summary, &opts)
                        .w(180)
                        .changed()
                    {
                        self.selected_five_row = None;
                    }
                });
                ui.row().gap(8).items_center().children(|ui| {
                    ui.text("筛选").text_sm().muted();
                    ui.select(
                        &mut self.five_star_filter,
                        &[(0usize, "全部"), (1, "仅 UP"), (2, "仅非 UP")],
                    )
                    .w(110);
                    ui.text("提示：双击行可手动纠正“歪/UP”标记")
                        .text_sm()
                        .muted();
                });
            });

        let filtered: Vec<_> = s
            .five_stars
            .iter()
            .rev()
            .filter(|r| match self.five_star_filter {
                1 => r.is_up,
                2 => !r.is_up,
                _ => true,
            })
            .cloned()
            .collect();

        let columns = [
            TableColumn::new("时间").w(150),
            TableColumn::new("名称").w_fill(),
            TableColumn::new("抽数").w(80),
            TableColumn::new("结果").w(110),
            TableColumn::new("判定方式").w(110),
        ];
        if let Some(row_idx) = ui
            .table(&columns, filtered.len())
            .h_fill()
            .selected(&mut self.selected_five_row)
            .show(|row, i| {
                let rec = &filtered[i];
                row.text(&rec.time_label).muted();
                row.text(&rec.name).font_semibold();
                row.text(format_args!("{}", rec.pull));
                row.cell(|ui| {
                    ui.badge(if rec.is_up {
                        "UP 出货"
                    } else {
                        "歪 / 常驻"
                    })
                    .tone(if rec.is_up {
                        cpui::Tone::Success
                    } else {
                        cpui::Tone::Warning
                    });
                });
                row.text(if rec.is_override {
                    "手动指定"
                } else {
                    "自动推断"
                })
                .muted();
            })
            .activated()
        {
            if let Some(rec) = filtered.get(row_idx) {
                let new_up = !rec.is_up;
                let _ = self.db.set_up_override(rec.item_id_key, Some(new_up));
                self.reload_archives_and_items();
                ui.toast(if new_up {
                    "已标记为 UP 出货"
                } else {
                    "已标记为非 UP（歪/常驻）"
                })
                .success();
            }
        }
    }

    fn render_history_table(&mut self, ui: &mut Ui<'_>) {
        ui.row()
            .w_fill()
            .justify_between()
            .items_center()
            .children(|ui| {
                ui.text_input(&mut self.gacha_search)
                    .placeholder("搜索物品名称...")
                    .w(260)
                    .clearable()
                    .icon(IconName::Search);
                ui.row().gap(12).items_center().children(|ui| {
                    ui.select(
                        &mut self.quality_filter,
                        &[(0usize, "全部星级"), (1, "5 星"), (2, "4 星"), (3, "3 星")],
                    )
                    .w(120);
                    ui.text(format_args!(
                        "筛选后展示，本地共 {} 条记录",
                        self.items.len()
                    ))
                    .text_sm()
                    .muted();
                });
            });

        let search = self.gacha_search.trim().to_lowercase();
        let qfilter = self.quality_filter;
        let indices: Vec<usize> = self
            .items
            .iter()
            .enumerate()
            .rev()
            .filter(|(_, it)| {
                let ok_q = match qfilter {
                    1 => it.quality == Quality::Five,
                    2 => it.quality == Quality::Four,
                    3 => it.quality == Quality::Three,
                    _ => true,
                };
                let ok_s = search.is_empty() || it.name.to_lowercase().contains(&search);
                ok_q && ok_s
            })
            .map(|(i, _)| i)
            .collect();

        ui.text(format_args!(
            "匹配 {} 条记录（倒序显示最新记录）",
            indices.len()
        ))
        .text_sm()
        .muted();
        let items = &self.items;
        let columns = [
            TableColumn::new("时间").w(150),
            TableColumn::new("名称").w_fill(),
            TableColumn::new("类别").w(70),
            TableColumn::new("星级").w(70),
            TableColumn::new("卡池").w(140),
        ];
        ui.table(&columns, indices.len()).h_fill().show(|row, i| {
            let it: &GachaItem = &items[indices[i]];
            row.text(it.time.format("%Y-%m-%d %H:%M:%S").to_string())
                .muted();
            row.text(&it.name);
            row.text(if it.is_weapon() { "武器" } else { "角色" });
            row.cell(|ui| {
                let col = match it.quality {
                    Quality::Five => Color::hex(0xd97706),
                    Quality::Four => Color::hex(0x7c3aed),
                    _ => Color::hex(0x2563eb),
                };
                ui.text(it.quality.label()).text_color(col).font_semibold();
            });
            row.text(it.query_type_label()).muted();
        });
    }
}

trait QueryLabelExt {
    fn query_type_label(&self) -> &'static str;
}

impl QueryLabelExt for GachaItem {
    fn query_type_label(&self) -> &'static str {
        crate::models::GachaType::from_uigf_query(self.query_type).label()
    }
}

fn stat_kv(ui: &mut Ui<'_>, k: &str, v: &str) {
    ui.row().w_fill().justify_between().py(3).children(|ui| {
        ui.text(k).text_sm().muted();
        ui.text(v).text_sm().font_semibold();
    });
}
