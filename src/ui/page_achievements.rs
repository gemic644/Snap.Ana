use cpui::{Color, TableColumn, Ui};

use crate::interchange::{
    delete_achievement_archive, export_uiaf, import_uiaf, list_achievement_archives,
    merge_achievement_items, save_achievement_archive, AchievementArchive, AchievementRecord,
};
use crate::metadata::MetadataStore;

use super::HutaoApp;

impl HutaoApp {
    pub fn render_achievements(&mut self, ui: &mut Ui<'_>) {
        // 文件对话框结果处理
        if let Some(paths) = ui.file_dialog_result("uiaf-import-file") {
            if let Some(p) = paths.first().cloned() {
                match std::fs::read(&p) {
                    Ok(bytes) => match import_uiaf(&bytes) {
                        Ok((items, source_app)) => {
                            let target_name = if self.achievement_archive_sel.trim().is_empty() {
                                "默认成就档案".to_string()
                            } else {
                                self.achievement_archive_sel.clone()
                            };
                            self.achievement_archive_sel = target_name.clone();
                            let existing = self
                                .achievement_archives
                                .iter()
                                .find(|a| a.name == target_name)
                                .map(|a| a.items.clone())
                                .unwrap_or_default();
                            let merged = merge_achievement_items(&existing, &items);
                            let archive = AchievementArchive {
                                name: target_name.clone(),
                                items: merged.clone(),
                                updated_at: chrono::Utc::now()
                                    .format("%Y-%m-%d %H:%M:%S")
                                    .to_string(),
                            };
                            match self.with_db_conn(|conn| save_achievement_archive(conn, &archive))
                            {
                                Ok(_) => {
                                    self.achievement_archives = self
                                        .with_db_conn(|conn| list_achievement_archives(conn))
                                        .unwrap_or_default();
                                    self.achievement_note = format!(
                                        "已从 {source_app} 导入 {} 条 UIAF 记录，合并后档案“{target_name}”共 {} 条",
                                        items.len(),
                                        merged.len()
                                    );
                                    ui.toast("UIAF 导入成功")
                                        .description(&self.achievement_note)
                                        .success();
                                }
                                Err(e) => {
                                    ui.toast("保存档案失败").description(e.to_string()).danger();
                                }
                            }
                        }
                        Err(e) => {
                            ui.toast("UIAF 解析失败")
                                .description(e.to_string())
                                .danger();
                        }
                    },
                    Err(e) => {
                        ui.toast("文件读取失败").description(e.to_string()).danger();
                    }
                }
            }
        }

        if let Some(paths) = ui.file_dialog_result("uiaf-export-file") {
            if let Some(p) = paths.first().cloned() {
                let cur_items = self.current_achievement_items();
                let json = export_uiaf(&cur_items);
                match std::fs::write(&p, json) {
                    Ok(_) => {
                        ui.toast("已导出 UIAF v1.1 文件")
                            .description(p.display().to_string())
                            .success();
                    }
                    Err(e) => {
                        ui.toast("导出失败").description(e.to_string()).danger();
                    }
                }
            }
        }

        ui.column().w_fill().h_fill().p(20).gap(12).children(|ui| {
            ui.card().w_fill().py(10).children(|ui| {
                ui.row().w_fill().justify_between().items_center().gap(10).children(|ui| {
                    ui.row().gap(8).items_center().children(|ui| {
                        ui.text("档案").text_sm().font_semibold();
                        let mut opts: Vec<(String, String)> = self
                            .achievement_archives
                            .iter()
                            .map(|a| (a.name.clone(), format!("{} ({} 条)", a.name, a.items.len())))
                            .collect();
                        if opts.is_empty() {
                            opts.push(("".to_string(), "暂无档案".to_string()));
                        }
                        ui.select(&mut self.achievement_archive_sel, &opts).w(240);
                        if ui.button("刷新列表").outline().small().clicked() {
                            self.achievement_archives = self
                                .with_db_conn(|conn| list_achievement_archives(conn))
                                .unwrap_or_default();
                        }
                    });

                    ui.row().gap(8).children(|ui| {
                        if ui.button("导入 UIAF").outline().small().icon(cpui::IconName::Upload).clicked() {
                            ui.show_file_dialog(
                                "uiaf-import-file",
                                cpui::FileDialog::open_file().filter("UIAF JSON", &["json"]),
                            );
                        }
                        if ui.button("导出 UIAF").outline().small().icon(cpui::IconName::Download).clicked() {
                            ui.show_file_dialog(
                                "uiaf-export-file",
                                cpui::FileDialog::save_file().file_name("uiaf_export.json"),
                            );
                        }
                        if ui.button("演示成就").ghost().small().icon(cpui::IconName::Sparkle).clicked() {
                            let items = crate::interchange::demo_achievements();
                            let arc = AchievementArchive {
                                name: "演示成就档案".into(),
                                items: items.clone(),
                                updated_at: chrono::Utc::now().format("%Y-%m-%d %H:%M:%S").to_string(),
                            };
                            let saved = self.with_db_conn(|conn| save_achievement_archive(conn, &arc));
                            if saved.is_ok() {
                                self.achievement_archives = self
                                    .with_db_conn(|conn| list_achievement_archives(conn))
                                    .unwrap_or_default();
                                self.achievement_archive_sel = "演示成就档案".into();
                                self.achievement_note = "已载入演示成就档案".into();
                                ui.toast("已载入演示成就").success();
                            } else {
                                ui.toast("写入演示档案失败").danger();
                            }
                        }
                    });
                });

                ui.row().w_fill().justify_between().items_center().mt(6).children(|ui| {
                    ui.row().gap(8).items_center().children(|ui| {
                        ui.text_input(&mut self.achievement_new_name).placeholder("新建档案名称...").w(200).small();
                        if ui.button("新建档案").small().outline().clicked() {
                            let name = self.achievement_new_name.trim().to_string();
                            if name.is_empty() {
                                ui.toast("档案名不能为空").warning();
                            } else {
                                let arc = AchievementArchive {
                                    name: name.clone(),
                                    items: Vec::new(),
                                    updated_at: String::new(),
                                };
                                if self.with_db_conn(|conn| save_achievement_archive(conn, &arc)).is_ok() {
                                    self.achievement_archives = self
                                        .with_db_conn(|conn| list_achievement_archives(conn))
                                        .unwrap_or_default();
                                    self.achievement_archive_sel = name;
                                    self.achievement_new_name.clear();
                                    ui.toast("档案已创建").success();
                                }
                            }
                        }
                        if ui.button("删除当前档案").small().danger().outline().disabled(self.achievement_archive_sel.is_empty()).clicked() {
                            let name = self.achievement_archive_sel.clone();
                            if self.with_db_conn(|conn| delete_achievement_archive(conn, &name)).is_ok() {
                                self.achievement_archives = self
                                    .with_db_conn(|conn| list_achievement_archives(conn))
                                    .unwrap_or_default();
                                self.achievement_archive_sel = self
                                    .achievement_archives
                                    .first()
                                    .map(|a| a.name.clone())
                                    .unwrap_or_default();
                                ui.toast("已删除档案").warning();
                            }
                        }
                    });

                    if ui.button("通过 Yae 抓包提取当前成就").primary().small().icon(cpui::IconName::Zap).clicked() {
                        self.bridge.start_yae_achievement_capture(ui.waker());
                        self.achievement_note = "Yae 监听管道已启动（\\\\.\\pipe\\YaeAchievementPipe）。请在原版支持 Yae 的注入环境下触发成就包发送，收到数据后将自动转换并保存。".into();
                        ui.toast("已开启 Yae 成就监听管道").description("等待注入客户端连接...").primary();
                    }
                });
                ui.text("Yae 说明：需配合原版 Yae 注入模块，在游戏内触发成就包后自动捕获并生成 UIAF；也可直接用“导入 UIAF 文件”。")
                    .text_sm().muted().mt(4);
            });

            if !self.achievement_note.is_empty() {
                ui.column().w_fill().children(|ui| {
                    ui.alert(self.achievement_note.clone()).title("提示").primary();
                });
            }

            let cur_items = self.current_achievement_items();
            let total_cur = cur_items.len();
            let taken = cur_items.iter().filter(|r| r.status == 3).count();
            let ready = cur_items.iter().filter(|r| r.status == 2).count();
            let known_total = MetadataStore::get().achievements().len();

            ui.row().w_fill().gap(12).children(|ui| {
                let accent = ui.theme().accent;
                for (label, val, c_accent) in [
                    ("当前档案成就数", format!("{total_cur}"), false),
                    ("已领取奖励 (status=3)", format!("{taken}"), true),
                    ("已完成待领奖 (status=2)", format!("{ready}"), false),
                    ("内嵌图鉴总收录", format!("{known_total}"), false),
                ] {
                    let surf = ui.theme().surface;
                    let brd = ui.theme().border;
                    ui.column().p(14).gap(4).rounded(10).bg(surf).border(1, brd).w(cpui::Sizing::Grow(1.0)).children(|ui| {
                        ui.text(label).text_sm().muted();
                        let t = ui.text(val).text_size(24.0).font_bold();
                        if c_accent {
                            t.text_color(accent);
                        }
                    });
                }
            });
            let ratio = if total_cur > 0 { (taken as f64 / total_cur as f64).clamp(0.0, 1.0) } else { 0.0 };
            ui.progress(ratio).w_fill();

            ui.row().w_fill().gap(12).items_center().children(|ui| {
                ui.text_input(&mut self.achievement_search)
                    .placeholder("搜索成就名称或成就集名称...")
                    .w(320)
                    .clearable()
                    .icon(cpui::IconName::Search);
                ui.select(
                    &mut self.achievement_status_filter,
                    &[
                        (0usize, "全部状态"),
                        (1, "已领取奖励"),
                        (2, "已完成待领奖"),
                        (3, "未完成"),
                    ],
                )
                .w(170);
            });

            let q = self.achievement_search.trim().to_lowercase();
            let sf = self.achievement_status_filter;
            let filtered: Vec<&AchievementRecord> = cur_items
                .iter()
                .filter(|r| {
                    let ok_s = match sf {
                        1 => r.status == 3,
                        2 => r.status == 2,
                        3 => r.status <= 1,
                        _ => true,
                    };
                    let ok_q = q.is_empty()
                        || r.name.to_lowercase().contains(&q)
                        || r.group_name.to_lowercase().contains(&q);
                    ok_s && ok_q
                })
                .collect();

            if cur_items.is_empty() {
                ui.empty("当前成就档案为空")
                    .icon(cpui::IconName::Award)
                    .description("点击“导入 UIAF”加载文件，或“演示成就”预览完整界面");
            } else {
                ui.text(format_args!("匹配 {} 条记录", filtered.len())).text_sm().muted();
                let columns = [
                    TableColumn::new("ID").w(90),
                    TableColumn::new("成就名称").w_fill(),
                    TableColumn::new("分类").w(200),
                    TableColumn::new("进度").w(80),
                    TableColumn::new("状态").w(130),
                    TableColumn::new("完成时间").w(120),
                ];
                ui.table(&columns, filtered.len()).h_fill().show(|row, i| {
                    let r = filtered[i];
                    row.text(format_args!("{}", r.id)).muted();
                    row.text(&r.name).font_semibold();
                    row.text(&r.group_name).muted();
                    row.text(format_args!("{}", r.current));
                    row.cell(|ui| {
                        match r.status {
                            3 => { ui.badge("已领取").success(); }
                            2 => { ui.badge("待领奖").warning(); }
                            _ => { ui.badge("未完成"); }
                        }
                    });
                    let ts_label = if r.timestamp > 0 {
                        chrono::DateTime::from_timestamp(r.timestamp, 0)
                            .map(|dt| dt.format("%Y-%m-%d").to_string())
                            .unwrap_or_default()
                    } else {
                        "-".into()
                    };
                    row.text(ts_label).muted();
                });
            }
        });
    }

    pub(crate) fn current_achievement_items(&self) -> Vec<AchievementRecord> {
        if let Some(arc) = self
            .achievement_archives
            .iter()
            .find(|a| a.name == self.achievement_archive_sel)
        {
            return arc.items.clone();
        }
        self.achievement_archives
            .first()
            .map(|a| a.items.clone())
            .unwrap_or_default()
    }
}

#[allow(dead_code)]
fn _keep_color(_: Color) {}
