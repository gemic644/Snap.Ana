use cpui::{Color, TableColumn, Ui};

use crate::interchange::{export_uiif_from_inventory, import_uiif, save_material_counts};
use crate::metadata::MetadataStore;

use super::HutaoApp;

impl HutaoApp {
    pub fn render_backpack(&mut self, ui: &mut Ui<'_>) {
        // 处理文件对话框返回
        if let Some(paths) = ui.file_dialog_result("uiif-import-file") {
            if let Some(p) = paths.first().cloned() {
                match std::fs::read(&p) {
                    Ok(bytes) => match self.with_db_conn(|conn| import_uiif(conn, &bytes)) {
                        Ok(summary) => {
                            self.backpack_summary_note = format!(
                                    "UIIF 导入成功：{} 种材料、{} 件武器、{} 件圣遗物（来源：{}）。材料库存已写入本地并可用于养成缺口计算。",
                                    summary.material_kinds,
                                    summary.weapons,
                                    summary.relics,
                                    summary.source_app
                                );
                            ui.toast("背包库存已更新")
                                .description(&self.backpack_summary_note)
                                .success();
                        }
                        Err(e) => {
                            ui.toast("UIIF 导入失败")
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

        if let Some(paths) = ui.file_dialog_result("uiif-export-file") {
            if let Some(p) = paths.first().cloned() {
                let res = self
                    .with_db_conn(|conn| export_uiif_from_inventory(conn))
                    .and_then(|json| {
                        std::fs::write(&p, json).map_err(crate::error::AppError::from)
                    });
                match res {
                    Ok(_) => ui
                        .toast("UIIF 导出成功")
                        .description(p.display().to_string())
                        .success(),
                    Err(e) => ui
                        .toast("UIIF 导出失败")
                        .description(e.to_string())
                        .danger(),
                };
            }
        }

        ui.column().w_fill().h_fill().p(20).gap(12).children(|ui| {
            ui.card().w_fill().py(10).children(|ui| {
                ui.row().w_fill().justify_between().items_center().gap(10).children(|ui| {
                    ui.row().gap(8).children(|ui| {
                        if ui.button("导入背包 UIIF").primary().small().icon(cpui::IconName::Upload).clicked() {
                            ui.show_file_dialog(
                                "uiif-import-file",
                                cpui::FileDialog::open_file().filter("UIIF JSON", &["json"]),
                            );
                        }
                        if ui.button("导出库存 UIIF").outline().small().icon(cpui::IconName::Download).clicked() {
                            ui.show_file_dialog(
                                "uiif-export-file",
                                cpui::FileDialog::save_file().file_name("inventory_export.json"),
                            );
                        }
                        if ui.button("载入演示库存").ghost().small().icon(cpui::IconName::Sparkle).clicked() {
                            let demo = demo_inventory();
                            let res = self.with_db_conn(|conn| save_material_counts(conn, &demo));
                            if res.is_ok() {
                                self.backpack_summary_note = format!(
                                    "已写入 {} 种常见演示材料库存。养成计算器会自动扣减这些库存并计算剩余缺口。",
                                    demo.len()
                                );
                                ui.toast("已载入演示背包库存").success();
                            } else {
                                ui.toast("写入演示库存失败").danger();
                            }
                        }
                    });

                    ui.row().gap(10).items_center().children(|ui| {
                        ui.text_input(&mut self.backpack_search)
                            .placeholder("搜索材料名称...")
                            .w(220)
                            .small()
                            .clearable()
                            .icon(cpui::IconName::Search);
                        ui.select(
                            &mut self.backpack_rarity_filter,
                            &[
                                (0usize, "全部稀有度"),
                                (1, "3 星及以上"),
                                (2, "4 星及以上"),
                                (3, "仅 5 星"),
                            ],
                        )
                        .w(140);
                    });
                });
                ui.text("支持 UIAF / UIIF 生态标准文件：你可以先用支持原版格式导出的工具导出 UIIF，再在这里导入用于养成材料缺口精算。")
                    .text_sm().muted().mt(6);
            });

            if !self.backpack_summary_note.is_empty() {
                ui.column().w_fill().children(|ui| {
                    ui.alert(self.backpack_summary_note.clone()).title("库存状态").primary();
                });
            }

            let owned: Vec<(u32, u32)> = self
                .with_db_conn(|conn| crate::cultivation::get_owned_counts(conn))
                .unwrap_or_default()
                .into_iter()
                .filter(|(_, c)| *c > 0)
                .collect();

            if owned.is_empty() {
                ui.empty("尚未导入背包库存")
                    .icon(cpui::IconName::Archive)
                    .description("点击右上角“导入背包 UIIF”导入真实背包清单，或点击“载入演示库存”查看效果");
                return;
            }

            let meta = MetadataStore::get();
            let q = self.backpack_search.trim().to_lowercase();
            let rf = self.backpack_rarity_filter;
            let mut filtered: Vec<(u32, u32)> = owned
                .iter()
                .filter(|(id, _)| {
                    let m = meta.material_by_id(*id);
                    let rarity = m.map(|m| m.rarity).unwrap_or(1);
                    let ok_r = match rf {
                        1 => rarity >= 3,
                        2 => rarity >= 4,
                        3 => rarity >= 5,
                        _ => true,
                    };
                    let ok_q = if q.is_empty() {
                        true
                    } else {
                        meta.item_name_by_id(*id).to_lowercase().contains(&q)
                            || id.to_string().contains(&q)
                    };
                    ok_r && ok_q
                })
                .cloned()
                .collect();
            // 按稀有度降序、ID 升序
            filtered.sort_by_key(|(id, _)| {
                let r = meta.material_by_id(*id).map(|m| m.rarity).unwrap_or(1);
                (u32::MAX - r, *id)
            });

            let total_qty: i64 = filtered.iter().map(|(_, c)| *c as i64).sum();
            ui.row().w_fill().justify_between().children(|ui| {
                ui.text(format_args!("当前展示 {} 种材料（总计 {} 件）", filtered.len(), total_qty)).text_sm().muted();
                ui.text("小提示：库存数量会自动被「养成计算」页引用用于扣除缺口").text_sm().muted();
            });

            let columns = [
                TableColumn::new("ID").w(100),
                TableColumn::new("材料名称").w(240),
                TableColumn::new("稀有度").w(90),
                TableColumn::new("库存数量").w(120),
                TableColumn::new("分类").w(160),
                TableColumn::new("说明").w_fill(),
            ];
            ui.table(&columns, filtered.len()).h_fill().show(|row, i| {
                let (id, count) = filtered[i];
                row.text(format_args!("{id}")).mono().muted();
                row.text(meta.item_name_by_id(id)).font_semibold();
                let rarity = meta.material_by_id(id).map(|m| m.rarity).unwrap_or(1);
                row.cell(|ui| {
                    let col = match rarity {
                        5 => Color::hex(0xd97706),
                        4 => Color::hex(0x7c3aed),
                        3 => Color::hex(0x2563eb),
                        _ => Color::hex(0x16a34a),
                    };
                    ui.text(format!("{rarity}★")).text_color(col).font_semibold();
                });
                row.text(format_args!("{count}")).font_semibold();
                row.text(meta.material_by_id(id).map(|m| m.type_text.as_str()).unwrap_or("材料")).muted();
                let desc: String = meta
                    .material_by_id(id)
                    .map(|m| m.description.chars().take(40).collect())
                    .unwrap_or_default();
                row.text(desc).muted().truncate();
            });
        });
    }
}

fn demo_inventory() -> Vec<(u32, u32)> {
    let mut out: Vec<(u32, u32)> = vec![
        (202, 6_500_000), // 摩拉
        (104003, 420),    // 大英雄的经验
        (104013, 780),    // 精锻用魔矿
        (104319, 8),      // 智识之冕
    ];
    for id in [
        104111, 104112, 104113, 104114, 104301, 104302, 104303, 100029, 113016, 112038,
    ] {
        out.push((id, 45));
    }
    out
}
