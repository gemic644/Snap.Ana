//! 背包物品页（原版 2.0.2.0 页面布局复刻）：
//! 第一行搜索框（名称/类型/品质...）+ 排序方式；
//! 第二行分类标签（武器/圣遗物/养成道具/食物/材料/小道具/任务/贵重道具）+ 存档与同步工具；
//! 内容区为库存表格（无库存时为空态）。

use cpui::{Color, IconName, TableColumn, Ui};

use crate::interchange::{export_uiif_from_inventory, import_uiif, save_material_counts};
use crate::metadata::MetadataStore;

use super::HutaoApp;

const BACKPACK_TABS: [&str; 8] = [
    "武器",
    "圣遗物",
    "养成道具",
    "食物",
    "材料",
    "小道具",
    "任务",
    "贵重道具",
];

fn material_in_tab(meta: &crate::metadata::MaterialMeta, tab: usize) -> bool {
    let ty = meta.type_text.as_str();
    let cat = meta.category.as_str();
    match tab {
        0 | 1 => false,
        2 => {
            cat == "AVATAR_MATERIAL"
                || cat == "WEAPON_MATERIAL"
                || ty.contains("培养")
                || ty.contains("突破")
                || ty.contains("天赋")
                || ty.contains("精炼")
        }
        3 => cat == "FOOD" || ty.contains("食材") || ty.contains("料理") || ty.contains("食物"),
        4 => {
            cat == "MATERIAL"
                || ty.contains("素材")
                || ty.contains("材料")
                || ty.contains("特产")
                || ty.contains("矿石")
        }
        5 => cat == "GADGET" || ty.contains("道具"),
        6 => cat == "QUEST" || ty.contains("任务"),
        _ => cat == "PRECIOUS" || ty.contains("贵重"),
    }
}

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

        ui.scroll().fill().p(16).gap(12).children(|ui| {
            // ── 第一行：搜索 + 排序方式 ────────────────────────────
            ui.card().w_fill().children(|ui| {
                ui.row().w_fill().items_center().gap(12).children(|ui| {
                    ui.text_input(&mut self.backpack_search)
                        .placeholder("名称/类型/品质...")
                        .w_fill()
                        .clearable()
                        .icon(IconName::Search);
                    if ui.button("排序方式").outline().small().icon(IconName::Sort).clicked() {
                        self.backpack_sort_desc = !self.backpack_sort_desc;
                    }
                });
            });

            // ── 第二行：分类标签 + 存档工具 ────────────────────────
            ui.card().w_fill().children(|ui| {
                ui.row().w_fill().items_center().gap(6).children(|ui| {
                    for (i, name) in BACKPACK_TABS.iter().enumerate() {
                        let selected = self.backpack_tab == i;
                        let btn = ui.button(*name).small();
                        let btn = if selected { btn.primary() } else { btn.ghost() };
                        if btn.clicked() {
                            self.backpack_tab = i;
                        }
                    }
                    ui.spacer();
                    ui.row().gap(6).children(|ui| {
                        if ui.button("导入 UIIF").outline().small().icon(IconName::Upload).clicked() {
                            ui.show_file_dialog(
                                "uiif-import-file",
                                cpui::FileDialog::open_file().filter("UIIF JSON", &["json"]),
                            );
                        }
                        if ui.button("导出 UIIF").outline().small().icon(IconName::Download).clicked() {
                            ui.show_file_dialog(
                                "uiif-export-file",
                                cpui::FileDialog::save_file().file_name("inventory_export.json"),
                            );
                        }
                        if ui.button("创建存档").outline().small().icon(IconName::Plus).clicked() {
                            self.backpack_archive_name.clear();
                            ui.open_dialog("backpack-create-archive");
                        }
                        if ui.button("删除存档").outline().small().icon(IconName::Trash).clicked() {
                            ui.toast("当前版本库存为全局共享，无需删除存档").warning();
                        }
                        if ui.button("通过 Embedded Yae 同步").outline().small().icon(IconName::Sync).clicked() {
                            ui.toast("需要原版 Yae 注入客户端支持").warning();
                        }
                        if ui.button("评分配置").outline().small().icon(IconName::Settings).clicked() {
                            ui.toast("圣遗物评分配置位于「我的角色」页").primary();
                        }
                    });
                });
            });

            if !self.backpack_summary_note.is_empty() {
                ui.alert(self.backpack_summary_note.clone()).title("库存状态").primary();
            }

            let owned: Vec<(u32, u32)> = self
                .with_db_conn(|conn| crate::cultivation::get_owned_counts(conn))
                .unwrap_or_default()
                .into_iter()
                .filter(|(_, c)| *c > 0)
                .collect();

            if owned.is_empty() {
                ui.card().w_fill().children(|ui| {
                    ui.column().w_fill().items_center().gap(10).py(24).children(|ui| {
                        let muted = ui.theme().muted_foreground;
                        ui.icon(IconName::Archive).size(56).text_color(muted);
                        ui.text("尚未导入背包库存").font_semibold();
                        ui.text("点击「导入 UIIF」导入真实背包清单；也可以点击下方按钮载入演示库存。")
                            .text_sm()
                            .muted();
                        if ui.button("载入演示库存").outline().small().icon(IconName::Sparkle).clicked() {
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
                });
            } else {
                let meta = MetadataStore::get();
                let q = self.backpack_search.trim().to_lowercase();
                let rf = self.backpack_rarity_filter;
                let tab = self.backpack_tab;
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
                        let ok_tab = m.map(|m| material_in_tab(m, tab)).unwrap_or(tab == 4);
                        let ok_q = if q.is_empty() {
                            true
                        } else {
                            meta.item_name_by_id(*id).to_lowercase().contains(&q)
                                || id.to_string().contains(&q)
                                || m.map(|m| m.type_text.to_lowercase().contains(&q)).unwrap_or(false)
                        };
                        ok_r && ok_tab && ok_q
                    })
                    .cloned()
                    .collect();
                // 按稀有度排序（默认降序、ID 升序；点击「排序方式」切换为升序）
                filtered.sort_by_key(|(id, _)| {
                    let r = meta.material_by_id(*id).map(|m| m.rarity).unwrap_or(1);
                    if self.backpack_sort_desc {
                        (u32::MAX - r, *id)
                    } else {
                        (r, *id)
                    }
                });

                if filtered.is_empty() {
                    ui.card().w_fill().children(|ui| {
                        ui.column().w_fill().items_center().gap(10).py(24).children(|ui| {
                            let muted = ui.theme().muted_foreground;
                            ui.icon(IconName::Archive).size(56).text_color(muted);
                            ui.text(format!("「{}」分类下暂无物品", BACKPACK_TABS[tab])).font_semibold();
                            ui.text("切换分类或清空搜索条件后再试。").text_sm().muted();
                        });
                    });
                } else {
                    let total_qty: i64 = filtered.iter().map(|(_, c)| *c as i64).sum();
                    ui.text(format_args!("当前展示 {} 种材料（总计 {} 件）", filtered.len(), total_qty))
                        .text_sm()
                        .muted();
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
                }
            }
        });

        // ── 对话框：设置背包存档的名称 ─────────────────────────────
        if ui.is_dialog_open("backpack-create-archive") {
            let mut close = false;
            let mut ok = false;
            ui.dialog("backpack-create-archive")
                .title("设置背包存档的名称")
                .children(|ui| {
                    ui.column().w(380).gap(10).children(|ui| {
                        ui.text_input(&mut self.backpack_archive_name)
                            .placeholder("请输入背包存档的名称")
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
                let name = self.backpack_archive_name.trim().to_string();
                if name.is_empty() {
                    ui.toast("请输入背包存档的名称").warning();
                } else {
                    self.backpack_summary_note =
                        format!("已创建背包存档「{name}」（当前版本库存为全局共享）");
                    close = true;
                    ui.toast("背包存档已创建").success();
                }
            }
            if close || ui.dialog_dismissed("backpack-create-archive") {
                ui.close_dialog("backpack-create-archive");
            }
        }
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
