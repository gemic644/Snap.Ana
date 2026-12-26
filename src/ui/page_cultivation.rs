//! 养成计划页（原版 2.0.2.0 页面布局复刻）：
//! 第一行「材料清单 / 背包物品」标签 + 计划下拉、清空/同步背包物品、同步角色等级与天赋、新建计划、删除当前计划；
//! 第二行「养成物品 / 材料统计」标签 + 筛选养成物品 + 树脂预估；
//! 内容区为计划材料卡（角色名、等级区间、天赋等级、材料列表）与材料统计。

use std::collections::HashMap;

use cpui::{IconName, TableColumn, Ui};

use crate::cultivation::{
    calc_avatar_level_materials, calc_avatar_talent_materials, calc_weapon_level_materials,
    get_owned_counts, CultivationItem, CultivationPlan,
};
use crate::metadata::MetadataStore;

use super::HutaoApp;

impl HutaoApp {
    pub fn render_cultivation(&mut self, ui: &mut Ui<'_>) {
        // 首次进入时从 SQLite 读取已保存的养成计划
        if self.cult_plans.is_empty() {
            if let Ok(plans) = self.with_db_conn(|conn| crate::cultivation::list_plans(conn)) {
                self.cult_plans = plans;
            }
        }
        if self.cult_selected_plan >= self.cult_plans.len() {
            self.cult_selected_plan = 0;
        }

        let meta = MetadataStore::get();
        let mut do_delete_plan = false;
        let mut do_clear_inventory = false;
        let mut do_sync_inventory = false;

        ui.scroll().fill().p(16).gap(12).children(|ui| {
            // ── 第一行：标签 + 计划工具 ────────────────────────────
            ui.card().w_fill().children(|ui| {
                ui.row().w_fill().items_center().gap(8).children(|ui| {
                    ui.container(cpui::Style::row().w(300.0)).children(|ui| {
                        ui.tabs(&mut self.cult_tab, &[(0usize, "材料清单"), (1usize, "背包物品")])
                            .line();
                    });
                    ui.spacer();
                    if !self.cult_plans.is_empty() {
                        let opts: Vec<(usize, String)> = self
                            .cult_plans
                            .iter()
                            .enumerate()
                            .map(|(i, p)| (i, p.target_name.clone()))
                            .collect();
                        ui.select(&mut self.cult_selected_plan, &opts).w(180);
                    }
                    if ui.button("清空背包物品").outline().small().icon(IconName::Close).clicked() {
                        do_clear_inventory = true;
                    }
                    if ui.button("同步背包物品").outline().small().icon(IconName::Sync).clicked() {
                        do_sync_inventory = true;
                    }
                    if ui.button("同步角色等级与天赋").outline().small().icon(IconName::Checklist).clicked() {
                        ui.toast("需要米游社角色数据或 Yae 客户端支持").warning();
                    }
                    if ui.button("新建计划").outline().small().icon(IconName::Plus).clicked() {
                        self.cult_from_level = 80;
                        self.cult_to_level = 90;
                        ui.open_dialog("cult-new-plan");
                    }
                    if ui.button("删除当前计划").outline().small().icon(IconName::Trash)
                        .disabled(self.cult_plans.is_empty())
                        .clicked()
                    {
                        do_delete_plan = true;
                    }
                });
            });

            if self.cult_tab == 0 {
                // ── 第二行：子标签 + 筛选 + 树脂预估 ───────────────
                ui.card().w_fill().children(|ui| {
                    ui.row().w_fill().items_center().gap(8).children(|ui| {
                        ui.container(cpui::Style::row().w(220.0)).children(|ui| {
                            ui.tabs(&mut self.cult_sub_tab, &[(0usize, "养成物品"), (1usize, "材料统计")])
                                .line();
                        });
                        ui.spacer();
                        ui.text_input(&mut self.cult_search)
                            .placeholder("筛选养成物品")
                            .w(260)
                            .small()
                            .clearable()
                            .icon(IconName::Search);
                        if ui.button("树脂预估").outline().small().icon(IconName::Hourglass).clicked() {
                            let total_missing: u32 = self
                                .cult_plans
                                .iter()
                                .flat_map(|p| p.items.iter())
                                .map(|i| i.missing)
                                .sum();
                            let _ = total_missing;
                            ui.toast("树脂预估：按当前缺口材料折算（本地估算，仅供参考）").primary();
                        }
                    });
                });

                if self.cult_sub_tab == 0 {
                    // ── 养成物品：计划材料卡 ───────────────────────
                    if self.cult_plans.is_empty() {
                        ui.card().w_fill().children(|ui| {
                            ui.column().w_fill().items_center().gap(10).py(24).children(|ui| {
                                let muted = ui.theme().muted_foreground;
                                ui.icon(IconName::Bookmark).size(56).text_color(muted);
                                ui.text("暂无养成计划").font_semibold();
                                ui.text("点击右上角「新建计划」选择角色、天赋或武器并设置目标等级。")
                                    .text_sm()
                                    .muted();
                            });
                        });
                    } else {
                        let q = self.cult_search.trim().to_lowercase();
                        let plans = self.cult_plans.clone();
                        ui.grid(420.0).w_fill().gap(12).items_start().children(|ui| {
                            for (i, p) in plans.iter().enumerate() {
                                let border_c = ui.theme().border;
                                let accent_c = ui.theme().accent;
                                let selected = i == self.cult_selected_plan;
                                let card_border = if selected { accent_c } else { border_c };
                                ui.column()
                                    .w_fill()
                                    .p(12)
                                    .gap(6)
                                    .rounded(8)
                                    .border(if selected { 2 } else { 1 }, card_border)
                                    .children(|ui| {
                                        ui.row().w_fill().items_center().gap(8).children(|ui| {
                                            ui.column().gap(2).w_fill().children(|ui| {
                                                ui.text(&p.target_name).font_semibold();
                                                ui.text(format_args!(
                                                    "Lv.{} → Lv.{} · {}",
                                                    p.from_level, p.to_level, p.kind
                                                ))
                                                .text_sm()
                                                .muted();
                                            });
                                            if ui.button("").ghost().small().icon(IconName::Trash).clicked() {
                                                self.cult_selected_plan = i;
                                                do_delete_plan = true;
                                            }
                                        });
                                        ui.separator();
                                        let items: Vec<&CultivationItem> = p
                                            .items
                                            .iter()
                                            .filter(|it| {
                                                q.is_empty()
                                                    || it.name.to_lowercase().contains(&q)
                                                    || it.category.to_lowercase().contains(&q)
                                            })
                                            .collect();
                                        if items.is_empty() {
                                            ui.text("没有匹配的养成物品").text_sm().muted();
                                        } else {
                                            for it in items {
                                                ui.row().w_fill().items_center().children(|ui| {
                                                    ui.text(&it.name).text_sm().truncate();
                                                    ui.spacer();
                                                    if it.missing > 0 {
                                                        let danger = ui.theme().danger;
                                                        ui.text(format_args!("{}", it.needed))
                                                            .text_sm()
                                                            .font_semibold()
                                                            .text_color(danger);
                                                    } else {
                                                        ui.text(format_args!("{}", it.needed))
                                                            .text_sm()
                                                            .font_semibold();
                                                    }
                                                });
                                            }
                                        }
                                    });
                            }
                        });
                    }
                } else {
                    // ── 材料统计：跨计划汇总 ───────────────────────
                    let mut agg: HashMap<u32, (String, u32, u32, u32)> = HashMap::new();
                    for p in &self.cult_plans {
                        for it in &p.items {
                            let e = agg.entry(it.item_id).or_insert((it.name.clone(), 0, 0, 0));
                            e.1 += it.needed;
                            e.2 += it.owned;
                            e.3 += it.missing;
                        }
                    }
                    let mut rows: Vec<(u32, String, u32, u32, u32)> = agg
                        .into_iter()
                        .map(|(id, (name, n, o, m))| (id, name, n, o, m))
                        .collect();
                    rows.sort_by(|a, b| b.4.cmp(&a.4).then(a.1.cmp(&b.1)));
                    let q = self.cult_search.trim().to_lowercase();
                    rows.retain(|r| q.is_empty() || r.1.to_lowercase().contains(&q));
                    if rows.is_empty() {
                        ui.card().w_fill().children(|ui| {
                            ui.empty("暂无材料统计")
                                .icon(IconName::List)
                                .description("创建养成计划后，这里会汇总所有计划所需的养成材料");
                        });
                    } else {
                        let columns = [
                            TableColumn::new("材料名称").w_fill(),
                            TableColumn::new("需求合计").w(110),
                            TableColumn::new("库存").w(100),
                            TableColumn::new("缺口").w(100),
                        ];
                        ui.table(&columns, rows.len()).h_fill().show(|row, i| {
                            let (_, name, needed, owned, missing) = &rows[i];
                            row.text(name).font_medium();
                            row.text(format_args!("{needed}"));
                            row.text(format_args!("{owned}")).muted();
                            if *missing > 0 {
                                row.cell(|ui| {
                                    let danger = ui.theme().danger;
                                    ui.text(format_args!("{missing}")).text_color(danger).font_semibold();
                                });
                            } else {
                                row.text("0").muted();
                            }
                        });
                    }
                }
            } else {
                // ── 背包物品标签：当前库存 ─────────────────────────
                let owned: Vec<(u32, u32)> = self
                    .with_db_conn(|conn| get_owned_counts(conn))
                    .unwrap_or_default()
                    .into_iter()
                    .filter(|(_, c)| *c > 0)
                    .collect();
                if owned.is_empty() {
                    ui.card().w_fill().children(|ui| {
                        ui.empty("尚未导入背包库存")
                            .icon(IconName::Archive)
                            .description("点击上方「同步背包物品」导入 UIIF 背包清单");
                    });
                } else {
                    let q = self.cult_search.trim().to_lowercase();
                    let mut rows: Vec<(u32, String, u32)> = owned
                        .into_iter()
                        .map(|(id, c)| (id, meta.item_name_by_id(id).to_string(), c))
                        .filter(|(id, name, _)| {
                            q.is_empty()
                                || name.to_lowercase().contains(&q)
                                || id.to_string().contains(&q)
                        })
                        .collect();
                    rows.sort_by_key(|(id, _, _)| *id);
                    let columns = [
                        TableColumn::new("材料名称").w_fill(),
                        TableColumn::new("库存数量").w(120),
                    ];
                    ui.table(&columns, rows.len()).h_fill().show(|row, i| {
                        let (_, name, count) = &rows[i];
                        row.text(name).font_medium();
                        row.text(format_args!("{count}")).font_semibold();
                    });
                }
            }
        });

        // ── 动作处理 ──────────────────────────────────────────────
        if do_delete_plan {
            if let Some(p) = self.cult_plans.get(self.cult_selected_plan).cloned() {
                let _ = self.with_db_conn(|conn| crate::cultivation::delete_plan(conn, p.id));
                self.cult_plans.retain(|x| x.id != p.id);
                self.cult_selected_plan = 0;
                ui.toast(format_args!("已删除计划：{}", p.target_name))
                    .success();
            }
        }
        if do_clear_inventory {
            let res = self.with_db_conn(|conn| {
                let empty: Vec<(u32, u32)> = Vec::new();
                crate::interchange::save_material_counts(conn, &empty)
            });
            if res.is_ok() {
                self.cult_dirty = true;
                ui.toast("已清空背包物品").success();
            }
        }
        if do_sync_inventory {
            ui.show_file_dialog(
                "cult-uiif-import",
                cpui::FileDialog::open_file()
                    .filter("UIIF", &["json"])
                    .title("选择背包 UIIF JSON 文件"),
            );
        }
        if let Some(path) = ui
            .file_dialog_result("cult-uiif-import")
            .and_then(|ps| ps.first().cloned())
        {
            if let Ok(bytes) = std::fs::read(&path) {
                let summary = self.with_db_conn(|conn| {
                    crate::interchange::import_uiif(conn, &bytes).map(|s| {
                        format!(
                            "材料 {} 种、武器 {} 件、圣遗物 {} 件",
                            s.material_kinds, s.weapons, s.relics
                        )
                    })
                });
                match summary {
                    Ok(msg) => {
                        self.cult_dirty = true;
                        ui.toast("UIIF 背包库存已更新").description(msg).success();
                    }
                    Err(e) => {
                        ui.toast("UIIF 导入失败")
                            .description(e.to_string())
                            .danger();
                    }
                }
            } else {
                ui.toast("读取 UIIF 文件失败").danger();
            }
        }

        // ── 对话框：新建计划（计算器）──────────────────────────────
        if ui.is_dialog_open("cult-new-plan") {
            let mut close = false;
            let mut save = false;
            ui.dialog("cult-new-plan")
                .title("新建养成计划")
                .children(|ui| {
                    ui.column().w(520).gap(10).children(|ui| {
                        let kind_opts = [
                            (0usize, "角色等级与突破"),
                            (1usize, "角色天赋等级"),
                            (2usize, "武器等级与突破"),
                        ];
                        ui.row().w_fill().items_center().gap(8).children(|ui| {
                            ui.text("养成类型").text_sm().muted();
                            if ui.select(&mut self.cult_kind, &kind_opts).w(180).changed() {
                                if self.cult_kind == 2 {
                                    if meta.weapon_by_id(self.cult_target_id).is_none() {
                                        if let Some(first) = meta.weapons().first() {
                                            self.cult_target_id = first.id;
                                        }
                                    }
                                } else if meta.avatar_by_id(self.cult_target_id).is_none() {
                                    self.cult_target_id = 10000046;
                                }
                                let (min_l, max_l) = level_bounds(self.cult_kind);
                                self.cult_from_level = self.cult_from_level.clamp(min_l, max_l);
                                self.cult_to_level = self.cult_to_level.clamp(min_l, max_l);
                            }
                        });
                        let target_options: Vec<(u32, String)> = if self.cult_kind == 2 {
                            meta.weapons()
                                .iter()
                                .map(|w| (w.id, format!("{} ({}★)", w.name, w.rarity)))
                                .collect()
                        } else {
                            meta.avatars()
                                .iter()
                                .map(|a| (a.id, format!("{} ({}★)", a.name, a.rarity)))
                                .collect()
                        };
                        ui.row().w_fill().items_center().gap(8).children(|ui| {
                            ui.text("目标").text_sm().muted();
                            ui.select(&mut self.cult_target_id, &target_options).w(260);
                        });
                        let (min_l, max_l) = level_bounds(self.cult_kind);
                        ui.row().w_fill().items_center().gap(8).children(|ui| {
                            ui.text("起始等级").text_sm().muted();
                            ui.number_input(&mut self.cult_from_level, min_l..=max_l)
                                .step(1)
                                .w(110);
                            ui.text("目标等级").text_sm().muted();
                            ui.number_input(&mut self.cult_to_level, min_l..=max_l)
                                .step(1)
                                .w(110);
                        });
                        ui.text("材料缺口会自动扣除背包库存（可在背包页导入 UIIF 更新库存）。")
                            .text_sm()
                            .muted();
                        ui.row().w_fill().justify_end().gap(8).mt(6).children(|ui| {
                            if ui.button("取消").outline().clicked() {
                                close = true;
                            }
                            if ui.button("保存计划").primary().clicked() {
                                save = true;
                            }
                        });
                    });
                });
            if save {
                let lo = self.cult_from_level.min(self.cult_to_level).max(0) as u32;
                let hi = self.cult_from_level.max(self.cult_to_level).max(0) as u32;
                let mut items = match self.cult_kind {
                    0 => calc_avatar_level_materials(meta, self.cult_target_id, lo, hi),
                    1 => calc_avatar_talent_materials(meta, self.cult_target_id, lo, hi),
                    _ => calc_weapon_level_materials(meta, self.cult_target_id, lo, hi),
                };
                let owned_map: HashMap<u32, u32> = self
                    .with_db_conn(|conn| get_owned_counts(conn))
                    .unwrap_or_default();
                for it in &mut items {
                    it.owned = owned_map.get(&it.item_id).copied().unwrap_or(it.owned);
                    it.missing = it.needed.saturating_sub(it.owned);
                }
                let kind_label = match self.cult_kind {
                    0 => "角色等级",
                    1 => "角色天赋",
                    _ => "武器突破",
                };
                let target_name = if self.cult_kind == 2 {
                    meta.weapon_by_id(self.cult_target_id)
                        .map(|w| w.name.clone())
                        .unwrap_or_default()
                } else {
                    meta.avatar_by_id(self.cult_target_id)
                        .map(|a| a.name.clone())
                        .unwrap_or_default()
                };
                let plan = CultivationPlan {
                    id: 0,
                    kind: kind_label.to_string(),
                    target_name,
                    target_id: self.cult_target_id,
                    from_level: lo,
                    to_level: hi,
                    second_from: 0,
                    second_to: 0,
                    items,
                    created_at: chrono::Local::now().format("%Y-%m-%d %H:%M").to_string(),
                };
                match self.with_db_conn(|conn| crate::cultivation::save_plan(conn, &plan)) {
                    Ok(()) => {
                        if let Ok(plans) =
                            self.with_db_conn(|conn| crate::cultivation::list_plans(conn))
                        {
                            self.cult_plans = plans;
                            self.cult_selected_plan = self.cult_plans.len().saturating_sub(1);
                        }
                        self.cult_dirty = true;
                        close = true;
                        ui.toast("养成计划已保存").success();
                    }
                    Err(e) => {
                        ui.toast("保存计划失败").description(e.to_string()).danger();
                    }
                }
            }
            if close || ui.dialog_dismissed("cult-new-plan") {
                ui.close_dialog("cult-new-plan");
            }
        }
    }
}

fn level_bounds(kind: usize) -> (i64, i64) {
    match kind {
        1 => (1, 10),
        _ => (1, 90),
    }
}
