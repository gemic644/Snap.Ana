use std::collections::HashMap;

use cpui::{TableColumn, Ui};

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

        let meta = MetadataStore::get();
        let kind_opts = [
            (0usize, "角色等级与突破"),
            (1usize, "角色天赋等级"),
            (2usize, "武器等级与突破"),
        ];

        // 目标下拉选项与当前目标名称同步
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

        let prev_kind = self.cult_kind;
        let prev_id = self.cult_target_id;
        let prev_from = self.cult_from_level;
        let prev_to = self.cult_to_level;

        let mut do_save_plan = false;
        let mut load_plan: Option<CultivationPlan> = None;
        let mut delete_plan_id: Option<i64> = None;

        ui.column().w_fill().h_fill().p(20).gap(12).children(|ui| {
            ui.card().w_fill().children(|ui| {
                ui.row().w_fill().justify_between().items_center().gap(12).children(|ui| {
                    ui.heading("养成材料计算器");
                    ui.text("角色突破表精确来自内嵌元数据 · 材料缺口自动扣除背包库存（导入 UIIF 后更新）")
                        .text_sm()
                        .muted();
                });

                ui.row().w_fill().gap(12).items_center().py(6).children(|ui| {
                    ui.text("养成类型").text_sm().muted();
                    if ui.select(&mut self.cult_kind, &kind_opts).w(180).changed() {
                        // 切换类型后默认选一个合法目标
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

                    ui.text("目标").text_sm().muted();
                    ui.select(&mut self.cult_target_id, &target_options).w(230);
                    ui.text(&self.cult_target_name).text_sm().muted();
                });

                let (min_l, max_l) = level_bounds(self.cult_kind);
                ui.row().w_fill().gap(16).items_center().children(|ui| {
                    ui.text("起始等级").text_sm().muted();
                    if ui.number_input(&mut self.cult_from_level, min_l..=max_l).step(1).w(110).changed() {
                        self.cult_dirty = true;
                    }
                    ui.text("目标等级").text_sm().muted();
                    if ui.number_input(&mut self.cult_to_level, min_l..=max_l).step(1).w(110).changed() {
                        self.cult_dirty = true;
                    }
                    if ui.button("重算材料").primary().small().icon(cpui::IconName::Refresh).clicked() {
                        self.cult_dirty = true;
                    }
                    if ui.button("保存养成计划").outline().small().icon(cpui::IconName::Save).clicked() {
                        do_save_plan = true;
                    }
                    if ui.button("从背包库存扣减").outline().small().clicked() {
                        self.cult_dirty = true;
                        ui.toast("已重新按当前背包库存计算缺口（可在背包页导入 UIIF 更新库存）").success();
                    }
                });
            });

            if prev_kind != self.cult_kind
                || prev_id != self.cult_target_id
                || prev_from != self.cult_from_level
                || prev_to != self.cult_to_level
            {
                self.cult_dirty = true;
            }

            // 同步目标名称 & 重算缺口
            if self.cult_kind == 2 {
                if let Some(w) = meta.weapon_by_id(self.cult_target_id) {
                    self.cult_target_name = w.name.clone();
                }
            } else if let Some(a) = meta.avatar_by_id(self.cult_target_id) {
                self.cult_target_name = a.name.clone();
            }

            let (min_l, max_l) = level_bounds(self.cult_kind);
            let lo = (self.cult_from_level.clamp(min_l, max_l) as u32).min(self.cult_to_level.clamp(min_l, max_l) as u32);
            let hi = self.cult_from_level.clamp(min_l, max_l).max(self.cult_to_level.clamp(min_l, max_l)) as u32;

            if self.cult_dirty {
                let mut items = match self.cult_kind {
                    0 => calc_avatar_level_materials(meta, self.cult_target_id, lo, hi),
                    1 => calc_avatar_talent_materials(meta, self.cult_target_id, lo, hi),
                    _ => calc_weapon_level_materials(meta, self.cult_target_id, lo, hi),
                };
                let owned_map: HashMap<u32, u32> = self
                    .with_db_conn(|conn| crate::cultivation::get_owned_counts(conn))
                    .unwrap_or_default();
                for it in &mut items {
                    it.owned = owned_map.get(&it.item_id).copied().unwrap_or(it.owned);
                    it.missing = it.needed.saturating_sub(it.owned);
                }
                self.cult_items = items;
                self.cult_dirty = false;
            }

            let total_needed: u32 = self.cult_items.iter().map(|i| i.needed).sum();
            let total_missing: u32 = self.cult_items.iter().map(|i| i.missing).sum();

            ui.row().w_fill().h_fill().gap(14).items_start().children(|ui| {
                // 左：当前计算结果
                ui.column().w(Sizing::Grow(1.0)).min_w(0).h_fill().gap(10).children(|ui| {
                    ui.row().w_fill().justify_between().items_center().children(|ui| {
                        ui.text(format_args!(
                            "当前预览：{}（{} → {} 级）",
                            self.cult_target_name, lo, hi
                        ))
                        .font_semibold();
                        ui.text(format_args!("需求合计 {} · 缺口合计 {}", total_needed, total_missing))
                            .text_sm()
                            .muted();
                    });
                    let columns = [
                        TableColumn::new("材料名称").w_fill(),
                        TableColumn::new("需求").w(80),
                        TableColumn::new("库存").w(80),
                        TableColumn::new("缺口").w(80),
                        TableColumn::new("类别").w(110),
                    ];
                    ui.table(&columns, self.cult_items.len()).h_fill().show(|row, i| {
                        let it: &CultivationItem = &self.cult_items[i];
                        row.text(&it.name).font_medium();
                        row.text(format_args!("{}", it.needed));
                        row.text(format_args!("{}", it.owned)).muted();
                        if it.missing > 0 {
                            row.cell(|ui| {
                                let danger = ui.theme().danger;
                                ui.text(format_args!("{}", it.missing)).text_color(danger).font_semibold();
                            });
                        } else {
                            row.text("0").muted();
                        }
                        row.text(&it.category).text_sm().muted();
                    });
                });

                // 右：已保存的养成计划
                ui.column().w(Sizing::Grow(0.7)).min_w(0).h_fill().children(|ui| {
                    ui.card().w_fill().h_fill().children(|ui| {
                        ui.row().w_fill().justify_between().items_center().children(|ui| {
                            ui.heading("已保存养成计划");
                            ui.badge(format_args!("{} 项", self.cult_plans.len()));
                        });
                        if self.cult_plans.is_empty() {
                            ui.text("尚未保存计划。设定好目标与起止等级后点击上方“保存养成计划”。")
                                .text_sm()
                                .muted();
                        } else {
                            ui.scroll().w_fill().h_fill().pr(4).children(|ui| {
                                ui.column().w_fill().gap(6).children(|ui| {
                                    for p in self.cult_plans.clone() {
                                        let border_c = ui.theme().border;
                                        ui.column().w_fill().p(10).gap(4).rounded(8).border(1, border_c).children(|ui| {
                                            ui.row().w_fill().justify_between().items_center().children(|ui| {
                                                ui.text(&p.target_name).font_semibold();
                                                ui.row().gap(6).children(|ui| {
                                                    if ui.button("加载").small().outline().clicked() {
                                                        load_plan = Some(p.clone());
                                                    }
                                                    if ui.button("删除").small().danger().clicked() {
                                                        delete_plan_id = Some(p.id);
                                                    }
                                                });
                                            });
                                            ui.text(format_args!(
                                                "{} · {} 级 → {} 级 · 缺 {} 项材料",
                                                p.kind,
                                                p.from_level,
                                                p.to_level,
                                                p.items.iter().filter(|i| i.missing > 0).count()
                                            ))
                                            .text_sm()
                                            .muted();
                                            ui.text(&p.created_at).text_sm().muted();
                                        });
                                    }
                                });
                            });
                        }
                    });
                });
            });
        });

        if do_save_plan {
            let kind_label = match self.cult_kind {
                0 => "角色等级",
                1 => "角色天赋",
                _ => "武器突破",
            };
            let lo = (self.cult_from_level as u32).min(self.cult_to_level as u32);
            let hi = (self.cult_from_level as u32).max(self.cult_to_level as u32);
            let plan = CultivationPlan {
                id: 0,
                kind: kind_label.to_string(),
                target_name: self.cult_target_name.clone(),
                target_id: self.cult_target_id,
                from_level: lo,
                to_level: hi,
                second_from: 0,
                second_to: 0,
                items: self.cult_items.clone(),
                created_at: chrono::Local::now().format("%Y-%m-%d %H:%M").to_string(),
            };
            match self.with_db_conn(|conn| crate::cultivation::save_plan(conn, &plan)) {
                Ok(()) => {
                    if let Ok(plans) =
                        self.with_db_conn(|conn| crate::cultivation::list_plans(conn))
                    {
                        self.cult_plans = plans;
                    }
                    ui.toast("养成计划已保存").success();
                }
                Err(e) => {
                    ui.toast("保存计划失败").description(e.to_string()).danger();
                }
            }
        }

        if let Some(p) = load_plan {
            self.cult_target_id = p.target_id;
            self.cult_target_name = p.target_name.clone();
            self.cult_from_level = p.from_level as i64;
            self.cult_to_level = p.to_level as i64;
            self.cult_kind = match p.kind.as_str() {
                "角色天赋" => 1,
                "武器突破" | "武器等级" => 2,
                _ => 0,
            };
            self.cult_dirty = true;
            ui.toast(format_args!("已加载计划：{}", p.target_name))
                .success();
        }

        if let Some(id) = delete_plan_id {
            let _ = self.with_db_conn(|conn| crate::cultivation::delete_plan(conn, id));
            self.cult_plans.retain(|p| p.id != id);
            ui.toast("已删除该养成计划");
        }

        // 导入背包 UIIF 以更新库存（与背包页共享）
        if ui
            .button("导入背包 UIIF 更新库存")
            .ghost()
            .small()
            .icon(cpui::IconName::Upload)
            .mt(4)
            .clicked()
        {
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

        let _ = get_owned_counts
            as fn(&rusqlite::Connection) -> crate::error::AppResult<HashMap<u32, u32>>;
    }
}

fn level_bounds(kind: usize) -> (i64, i64) {
    match kind {
        1 => (1, 15),
        _ => (1, 90),
    }
}

use cpui::Sizing;
