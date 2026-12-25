//! 成就管理页（原版 2.0.2.0 页面布局复刻）：
//! 无存档时居中显示「创建新存档以继续」；有存档时顶部为存档选择 / 导入导出工具栏、
//! 统计进度、搜索与筛选（优先未完成、仅委托成就）以及成就表格。

use cpui::{Color, IconName, TableColumn, Ui};

use crate::interchange::{
    delete_achievement_archive, export_uiaf, import_uiaf, list_achievement_archives,
    merge_achievement_items, save_achievement_archive, AchievementArchive, AchievementRecord,
};
use crate::metadata::MetadataStore;

use super::HutaoApp;

impl HutaoApp {
    fn reload_achievement_archives(&mut self) {
        self.achievement_archives = self
            .with_db_conn(|conn| list_achievement_archives(conn))
            .unwrap_or_default();
    }

    fn create_achievement_archive(&mut self, ui: &mut Ui<'_>, name: &str) {
        let name = name.trim().to_string();
        if name.is_empty() {
            ui.toast("存档名称不能为空").warning();
            return;
        }
        let arc = AchievementArchive {
            name: name.clone(),
            items: Vec::new(),
            updated_at: chrono::Utc::now().format("%Y-%m-%d %H:%M:%S").to_string(),
        };
        if self
            .with_db_conn(|conn| save_achievement_archive(conn, &arc))
            .is_ok()
        {
            self.reload_achievement_archives();
            self.achievement_archive_sel = name;
            self.achievement_new_name.clear();
            ui.toast("存档已创建").success();
        }
    }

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
                                    self.reload_achievement_archives();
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

        // ── 无存档：居中空态 ──────────────────────────────────────
        if self.achievement_archives.is_empty() {
            ui.column().w_fill().h_fill().center().children(|ui| {
                ui.card().w(560).children(|ui| {
                    ui.column()
                        .w_fill()
                        .items_center()
                        .gap(14)
                        .py(24)
                        .children(|ui| {
                            let accent = ui.theme().accent;
                            ui.icon(IconName::Award).size(72).text_color(accent);
                            ui.text("创建新存档以继续").text_size(20.0).font_semibold();
                            if ui.button("创建新存档").primary().w(360).clicked() {
                                self.achievement_new_name.clear();
                                ui.open_dialog("achievement-create");
                            }
                        });
                });
            });
        } else {
            // ── 有存档：工具栏 + 统计 + 搜索 + 表格 ───────────────
            ui.scroll().fill().p(16).gap(12).children(|ui| {
                ui.card().w_fill().children(|ui| {
                    ui.row().w_fill().items_center().gap(8).children(|ui| {
                        let opts: Vec<(String, String)> = self
                            .achievement_archives
                            .iter()
                            .map(|a| (a.name.clone(), format!("{} ({} 条)", a.name, a.items.len())))
                            .collect();
                        ui.select(&mut self.achievement_archive_sel, &opts).w(240);
                        if ui
                            .button("创建新存档")
                            .outline()
                            .small()
                            .icon(IconName::Plus)
                            .clicked()
                        {
                            self.achievement_new_name.clear();
                            ui.open_dialog("achievement-create");
                        }
                        if ui
                            .button("删除当前存档")
                            .outline()
                            .small()
                            .icon(IconName::Trash)
                            .disabled(self.achievement_archive_sel.is_empty())
                            .clicked()
                        {
                            let name = self.achievement_archive_sel.clone();
                            if self
                                .with_db_conn(|conn| delete_achievement_archive(conn, &name))
                                .is_ok()
                            {
                                self.reload_achievement_archives();
                                self.achievement_archive_sel = self
                                    .achievement_archives
                                    .first()
                                    .map(|a| a.name.clone())
                                    .unwrap_or_default();
                                ui.toast("已删除当前存档").warning();
                            }
                        }
                        ui.spacer();
                        if ui
                            .button("导入")
                            .outline()
                            .small()
                            .icon(IconName::Upload)
                            .clicked()
                        {
                            ui.open_dialog("achievement-import");
                        }
                        if ui
                            .button("导出")
                            .outline()
                            .small()
                            .icon(IconName::Download)
                            .clicked()
                        {
                            ui.show_file_dialog(
                                "uiaf-export-file",
                                cpui::FileDialog::save_file().file_name("uiaf_export.json"),
                            );
                        }
                        if ui
                            .button("演示成就")
                            .ghost()
                            .small()
                            .icon(IconName::Sparkle)
                            .clicked()
                        {
                            let items = crate::interchange::demo_achievements();
                            let arc = AchievementArchive {
                                name: "演示成就档案".into(),
                                items: items.clone(),
                                updated_at: chrono::Utc::now()
                                    .format("%Y-%m-%d %H:%M:%S")
                                    .to_string(),
                            };
                            if self
                                .with_db_conn(|conn| save_achievement_archive(conn, &arc))
                                .is_ok()
                            {
                                self.reload_achievement_archives();
                                self.achievement_archive_sel = "演示成就档案".into();
                                self.achievement_note = "已载入演示成就档案".into();
                                ui.toast("已载入演示成就").success();
                            } else {
                                ui.toast("写入演示档案失败").danger();
                            }
                        }
                    });
                });

                if !self.achievement_note.is_empty() {
                    ui.alert(self.achievement_note.clone())
                        .title("提示")
                        .primary();
                }

                let cur_items = self.current_achievement_items();
                let total_cur = cur_items.len();
                let taken = cur_items.iter().filter(|r| r.status == 3).count();
                let ready = cur_items.iter().filter(|r| r.status == 2).count();
                let known_total = MetadataStore::get().achievements().len();

                ui.row().w_fill().gap(12).children(|ui| {
                    let accent = ui.theme().accent;
                    for (label, val, c_accent) in [
                        ("当前存档成就数", format!("{total_cur}"), false),
                        ("已领取奖励", format!("{taken}"), true),
                        ("已完成待领奖", format!("{ready}"), false),
                        ("内嵌图鉴总收录", format!("{known_total}"), false),
                    ] {
                        let surf = ui.theme().surface;
                        let brd = ui.theme().border;
                        ui.column()
                            .p(14)
                            .gap(4)
                            .rounded(10)
                            .bg(surf)
                            .border(1, brd)
                            .w(cpui::Sizing::Grow(1.0))
                            .children(|ui| {
                                ui.text(label).text_sm().muted();
                                let t = ui.text(val).text_size(24.0).font_bold();
                                if c_accent {
                                    t.text_color(accent);
                                }
                            });
                    }
                });
                let ratio = if total_cur > 0 {
                    (taken as f64 / total_cur as f64).clamp(0.0, 1.0)
                } else {
                    0.0
                };
                ui.progress(ratio).w_fill();

                ui.card().w_fill().children(|ui| {
                    ui.row().w_fill().gap(12).items_center().children(|ui| {
                        ui.text_input(&mut self.achievement_search)
                            .placeholder("搜索成就名称，描述，版本或编号")
                            .w_fill()
                            .clearable()
                            .icon(IconName::Search);
                        ui.checkbox(&mut self.achievement_incomplete_first, "优先未完成");
                        ui.checkbox(&mut self.achievement_only_daily, "仅委托成就");
                    });
                });

                let q = self.achievement_search.trim().to_lowercase();
                let sf = self.achievement_status_filter;
                let mut filtered: Vec<&AchievementRecord> = cur_items
                    .iter()
                    .filter(|r| {
                        let ok_s = match sf {
                            1 => r.status == 3,
                            2 => r.status == 2,
                            3 => r.status <= 1,
                            _ => true,
                        };
                        let ok_daily = !self.achievement_only_daily
                            || r.group_name.contains("委托")
                            || r.name.contains("委托");
                        let ok_q = q.is_empty()
                            || r.name.to_lowercase().contains(&q)
                            || r.group_name.to_lowercase().contains(&q)
                            || r.id.to_string().contains(&q);
                        ok_s && ok_daily && ok_q
                    })
                    .collect();
                if self.achievement_incomplete_first {
                    filtered.sort_by_key(|r| if r.status == 3 { 1 } else { 0 });
                }

                if cur_items.is_empty() {
                    ui.empty("当前成就存档为空")
                        .icon(IconName::Award)
                        .description("点击“导入”加载 UIAF 文件，或“演示成就”预览完整界面");
                } else {
                    ui.text(format_args!("匹配 {} 条记录", filtered.len()))
                        .text_sm()
                        .muted();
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
                        row.cell(|ui| match r.status {
                            3 => {
                                ui.badge("已领取").success();
                            }
                            2 => {
                                ui.badge("待领奖").warning();
                            }
                            _ => {
                                ui.badge("未完成");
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

        // ── 对话框：设置成就存档的名称 ─────────────────────────────
        if ui.is_dialog_open("achievement-create") {
            let mut close = false;
            let mut ok = false;
            ui.dialog("achievement-create")
                .title("设置成就存档的名称")
                .children(|ui| {
                    ui.column().w(380).gap(10).children(|ui| {
                        ui.text_input(&mut self.achievement_new_name)
                            .placeholder("在此处输入")
                            .w_fill();
                        ui.row().w_fill().justify_end().gap(8).mt(6).children(|ui| {
                            if ui.button("取消").outline().clicked() {
                                close = true;
                            }
                            if ui.button("确认").primary().clicked() {
                                ok = true;
                            }
                        });
                    });
                });
            if ok {
                let name = self.achievement_new_name.clone();
                self.create_achievement_archive(ui, &name);
                if self.achievement_archive_sel == name.trim() {
                    close = true;
                }
            }
            if close || ui.dialog_dismissed("achievement-create") {
                ui.close_dialog("achievement-create");
            }
        }

        // ── 对话框：为当前存档导入成就 ─────────────────────────────
        if ui.is_dialog_open("achievement-import") {
            let mut close = false;
            let mut do_clipboard = false;
            let mut do_file = false;
            let mut do_yae = false;
            ui.dialog("achievement-import")
                .title("为当前存档导入成就")
                .children(|ui| {
                    ui.column().w(420).gap(10).children(|ui| {
                        ui.row().w_fill().items_center().gap(12).children(|ui| {
                            ui.text("导入模式").text_sm().muted();
                            ui.select(
                                &mut self.achievement_import_mode,
                                &[
                                    (0usize, "贪婪（添加新数据，更新已完成项）"),
                                    (1usize, "懒惰（添加新数据，跳过已完成项）"),
                                    (2usize, "覆盖（删除老数据，添加新的数据）"),
                                ],
                            )
                            .w_fill();
                        });
                        if ui
                            .button("从 UIAF 文件导入")
                            .outline()
                            .w_fill()
                            .icon(IconName::FileJson)
                            .clicked()
                        {
                            do_file = true;
                        }
                        if ui
                            .button("从剪贴板导入")
                            .outline()
                            .w_fill()
                            .icon(IconName::Clipboard)
                            .clicked()
                        {
                            do_clipboard = true;
                        }
                        if ui
                            .button("通过 Embedded Yae 从游戏内导入")
                            .outline()
                            .w_fill()
                            .icon(IconName::Zap)
                            .clicked()
                        {
                            do_yae = true;
                        }
                        ui.row().w_fill().justify_end().mt(4).children(|ui| {
                            if ui.button("关闭").outline().clicked() {
                                close = true;
                            }
                        });
                    });
                });
            if do_file {
                ui.show_file_dialog(
                    "uiaf-import-file",
                    cpui::FileDialog::open_file().filter("UIAF JSON", &["json"]),
                );
                close = true;
            }
            if do_clipboard {
                if let Some(text) = ui.clipboard_text() {
                    match import_uiaf(text.as_bytes()) {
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
                            let merged = match self.achievement_import_mode {
                                2 => items.clone(),
                                1 => {
                                    let mut m = existing.clone();
                                    for it in &items {
                                        if !m.iter().any(|e| e.id == it.id) {
                                            m.push(it.clone());
                                        }
                                    }
                                    m
                                }
                                _ => merge_achievement_items(&existing, &items),
                            };
                            let archive = AchievementArchive {
                                name: target_name.clone(),
                                items: merged.clone(),
                                updated_at: chrono::Utc::now()
                                    .format("%Y-%m-%d %H:%M:%S")
                                    .to_string(),
                            };
                            if self
                                .with_db_conn(|conn| save_achievement_archive(conn, &archive))
                                .is_ok()
                            {
                                self.reload_achievement_archives();
                                ui.toast("剪贴板导入成功")
                                    .description(format!("{source_app} · 共 {} 条", merged.len()))
                                    .success();
                            }
                        }
                        Err(e) => {
                            ui.toast("剪贴板内容不是有效的 UIAF")
                                .description(e.to_string())
                                .warning();
                        }
                    }
                } else {
                    ui.toast("剪贴板为空").warning();
                }
                close = true;
            }
            if do_yae {
                self.bridge.start_yae_achievement_capture(ui.waker());
                self.achievement_note = "Yae 监听管道已启动（\\\\.\\pipe\\YaeAchievementPipe）。请在原版支持 Yae 的注入环境下触发成就包发送，收到数据后将自动转换并保存。".into();
                ui.toast("已开启 Yae 成就监听管道")
                    .description("等待注入客户端连接...")
                    .primary();
                close = true;
            }
            if close || ui.dialog_dismissed("achievement-import") {
                ui.close_dialog("achievement-import");
            }
        }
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
