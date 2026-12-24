use cpui::{Color, Sizing, TableColumn, Ui};

use crate::metadata::{element_color_hex, MetadataStore};

use super::HutaoApp;

impl HutaoApp {
    pub fn render_wiki(&mut self, ui: &mut Ui<'_>) {
        let meta = MetadataStore::get();

        ui.column().w_fill().h_fill().p(20).gap(12).children(|ui| {
            ui.row()
                .w_fill()
                .justify_between()
                .items_center()
                .gap(12)
                .children(|ui| {
                    ui.tabs(
                        &mut self.wiki_tab,
                        &[
                            (0usize, "角色图鉴"),
                            (1, "武器图鉴"),
                            (2, "圣遗物图鉴"),
                            (3, "材料查询"),
                            (4, "怪物图鉴"),
                        ],
                    );
                    ui.text(format_args!(
                        "离线内嵌数据 · 角色 {} · 武器 {} · 圣遗物套装 {} · 材料 {} · 成就 {}",
                        meta.avatars().len(),
                        meta.weapons().len(),
                        meta.reliquary_sets().len(),
                        meta.materials().len(),
                        meta.achievements().len()
                    ))
                    .text_sm()
                    .muted();
                });

            let placeholder = match self.wiki_tab {
                0 => "搜索角色名 / 称号 / 元素 / 地区 / 武器类型...",
                1 => "搜索武器名 / 类型 / 特效名...",
                2 => "搜索圣遗物套装名 / 套装效果...",
                3 => "搜索材料名 / 分类 / 描述...",
                _ => "搜索怪物名称 / 分类...",
            };
            ui.row().w_fill().gap(10).items_center().children(|ui| {
                ui.text_input(&mut self.wiki_search)
                    .placeholder(placeholder)
                    .w(360)
                    .clearable()
                    .icon(cpui::IconName::Search);
                if ui.button("清空搜索").ghost().small().clicked() {
                    self.wiki_search.clear();
                    self.wiki_selected_index = 0;
                }
            });

            match self.wiki_tab {
                0 => self.render_avatar_wiki_tab(ui),
                1 => self.render_weapon_wiki_tab(ui),
                2 => self.render_artifact_wiki_tab(ui),
                3 => self.render_material_wiki_tab(ui),
                _ => render_enemy_tab(self, ui),
            }
        });
    }

    fn render_avatar_wiki_tab(&mut self, ui: &mut Ui<'_>) {
        let meta = MetadataStore::get();
        let q = self.wiki_search.trim().to_lowercase();
        let filtered: Vec<&'static crate::metadata::AvatarMeta> = meta
            .avatars()
            .iter()
            .filter(|a| {
                q.is_empty()
                    || a.name.to_lowercase().contains(&q)
                    || a.title.to_lowercase().contains(&q)
                    || a.element.to_lowercase().contains(&q)
                    || a.region.to_lowercase().contains(&q)
                    || a.weapon_type.to_lowercase().contains(&q)
            })
            .collect();

        if filtered.is_empty() {
            ui.empty("没有匹配的角色").icon(cpui::IconName::User);
            return;
        }
        if self.wiki_selected_index >= filtered.len() {
            self.wiki_selected_index = 0;
        }
        let selected = filtered[self.wiki_selected_index];

        ui.row()
            .w_fill()
            .h_fill()
            .gap(14)
            .items_start()
            .children(|ui| {
                ui.scroll()
                    .w(Sizing::Grow(1.25))
                    .min_w(0)
                    .h_fill()
                    .pr(4)
                    .children(|ui| {
                        ui.column().w_fill().gap(6).children(|ui| {
                            for (idx, a) in filtered.iter().enumerate() {
                                let is_sel = idx == self.wiki_selected_index;
                                let border_c = if is_sel {
                                    ui.theme().accent
                                } else {
                                    ui.theme().border
                                };
                                let accent_c = Color::hex(element_color_hex(&a.element));
                                let (_, resp) = ui
                                    .container(
                                        cpui::Style::row()
                                            .w_fill()
                                            .px(10)
                                            .py(8)
                                            .gap(10)
                                            .items_center()
                                            .rounded(8)
                                            .bg(ui.theme().surface)
                                            .border(if is_sel { 2 } else { 1 }, border_c),
                                    )
                                    .children_with_response(|ui| {
                                        ui.badge(format!("{}★", a.rarity)).tone(if a.rarity >= 5 {
                                            cpui::Tone::Warning
                                        } else {
                                            cpui::Tone::Accent
                                        });
                                        ui.column().w(Sizing::Grow(1.0)).min_w(0).gap(2).children(
                                            |ui| {
                                                ui.text(&a.name).font_semibold();
                                                ui.text(format_args!(
                                                    "{} · {}",
                                                    a.element, a.weapon_type
                                                ))
                                                .text_sm()
                                                .muted();
                                            },
                                        );
                                        ui.text(&a.region).text_sm().text_color(accent_c);
                                    });
                                if resp.clicked() {
                                    self.wiki_selected_index = idx;
                                }
                            }
                        });
                    });

                ui.scroll()
                    .w(Sizing::Grow(1.0))
                    .min_w(0)
                    .h_fill()
                    .children(|ui| {
                        ui.card().w_fill().children(|ui| {
                            ui.row()
                                .w_fill()
                                .justify_between()
                                .items_center()
                                .children(|ui| {
                                    ui.row().gap(10).items_center().children(|ui| {
                                        ui.heading(&selected.name);
                                        ui.text(&selected.title).muted().text_sm();
                                    });
                                    ui.row().gap(6).children(|ui| {
                                        ui.badge(format!("{}★", selected.rarity)).tone(
                                            if selected.rarity >= 5 {
                                                cpui::Tone::Warning
                                            } else {
                                                cpui::Tone::Accent
                                            },
                                        );
                                        ui.badge(format!("ID {}", selected.id));
                                    });
                                });

                            ui.grid(200.0).w_fill().gap(10).mt(8).children(|ui| {
                                info_tile(ui, "元素属性", &selected.element, &selected.element);
                                info_tile(ui, "武器类型", &selected.weapon_type, "");
                                info_tile(ui, "所属地区", &selected.region, "");
                                info_tile(ui, "突破加成属性", &selected.substat, "");
                            });

                            ui.row().w_fill().gap(8).mt(10).children(|ui| {
                                if ui
                                    .button("加入养成计算")
                                    .primary()
                                    .small()
                                    .icon(cpui::IconName::Flask)
                                    .clicked()
                                {
                                    self.cult_target_id = selected.id;
                                    self.cult_target_name = selected.name.clone();
                                    self.cult_kind = 0;
                                    self.cult_dirty = true;
                                    self.page = crate::ui::Page::Cultivation;
                                }
                                if ui.button("养成天赋").outline().small().clicked() {
                                    self.cult_target_id = selected.id;
                                    self.cult_target_name = selected.name.clone();
                                    self.cult_kind = 1;
                                    self.cult_dirty = true;
                                    self.page = crate::ui::Page::Cultivation;
                                }
                            });

                            ui.separator();

                            ui.text("角色突破材料（阶段 20 / 40 / 50 / 60 / 70 / 80 突破）")
                                .font_semibold();
                            for stage in 1..=6 {
                                let key = format!("ascend{stage}");
                                if let Some(list) = selected.costs.get(&key) {
                                    if list.is_empty() {
                                        continue;
                                    }
                                    let muted_bg_w = ui.theme().muted;
                                    ui.column()
                                        .w_fill()
                                        .gap(4)
                                        .p(8)
                                        .rounded(6)
                                        .bg(muted_bg_w)
                                        .children(|ui| {
                                            let label = match stage {
                                                1 => "突破 1（20 级）",
                                                2 => "突破 2（40 级）",
                                                3 => "突破 3（50 级）",
                                                4 => "突破 4（60 级）",
                                                5 => "突破 5（70 级）",
                                                _ => "突破 6（80 级）",
                                            };
                                            ui.text(label).text_sm().font_medium();
                                            ui.flow().w_fill().gap_x(10).gap_y(4).children(|ui| {
                                                for c in list {
                                                    ui.text(format_args!(
                                                        "{} ×{}",
                                                        c.name, c.count
                                                    ))
                                                    .text_sm()
                                                    .muted();
                                                }
                                            });
                                        });
                                }
                            }
                        });
                    });
            });
    }

    fn render_weapon_wiki_tab(&mut self, ui: &mut Ui<'_>) {
        let meta = MetadataStore::get();
        let q = self.wiki_search.trim().to_lowercase();
        let filtered: Vec<&'static crate::metadata::WeaponMeta> = meta
            .weapons()
            .iter()
            .filter(|w| {
                q.is_empty()
                    || w.name.to_lowercase().contains(&q)
                    || w.weapon_type.to_lowercase().contains(&q)
                    || w.effect_name.to_lowercase().contains(&q)
            })
            .collect();

        if filtered.is_empty() {
            ui.empty("没有匹配的武器").icon(cpui::IconName::Zap);
            return;
        }
        if self.wiki_selected_index >= filtered.len() {
            self.wiki_selected_index = 0;
        }
        let selected = filtered[self.wiki_selected_index];

        ui.row()
            .w_fill()
            .h_fill()
            .gap(14)
            .items_start()
            .children(|ui| {
                ui.scroll()
                    .w(Sizing::Grow(1.1))
                    .min_w(0)
                    .h_fill()
                    .pr(4)
                    .children(|ui| {
                        ui.column().w_fill().gap(6).children(|ui| {
                            for (idx, w) in filtered.iter().enumerate() {
                                let is_sel = idx == self.wiki_selected_index;
                                let border_c = if is_sel {
                                    ui.theme().accent
                                } else {
                                    ui.theme().border
                                };
                                let (_, resp) = ui
                                    .container(
                                        cpui::Style::row()
                                            .w_fill()
                                            .px(10)
                                            .py(8)
                                            .gap(10)
                                            .items_center()
                                            .rounded(8)
                                            .bg(ui.theme().surface)
                                            .border(if is_sel { 2 } else { 1 }, border_c),
                                    )
                                    .children_with_response(|ui| {
                                        ui.badge(format!("{}★", w.rarity)).tone(if w.rarity >= 5 {
                                            cpui::Tone::Warning
                                        } else if w.rarity == 4 {
                                            cpui::Tone::Accent
                                        } else {
                                            cpui::Tone::Neutral
                                        });
                                        ui.column().w(Sizing::Grow(1.0)).min_w(0).gap(2).children(
                                            |ui| {
                                                ui.text(&w.name).font_semibold();
                                                ui.text(format_args!(
                                                    "{} · 基础攻击 {:.0}",
                                                    w.weapon_type, w.base_atk
                                                ))
                                                .text_sm()
                                                .muted();
                                            },
                                        );
                                    });
                                if resp.clicked() {
                                    self.wiki_selected_index = idx;
                                }
                            }
                        });
                    });

                ui.scroll()
                    .w(Sizing::Grow(1.0))
                    .min_w(0)
                    .h_fill()
                    .children(|ui| {
                        ui.card().w_fill().children(|ui| {
                            ui.row()
                                .w_fill()
                                .justify_between()
                                .items_center()
                                .children(|ui| {
                                    ui.heading(&selected.name);
                                    ui.badge(format_args!("{}★", selected.rarity)).warning();
                                });
                            kv(ui, "武器类型", &selected.weapon_type);
                            kv(
                                ui,
                                "基础攻击力（90级白值基准）",
                                &format!("{:.1}", selected.base_atk),
                            );
                            kv(ui, "副词条", &selected.main_stat);
                            kv(ui, "技能特效", &selected.effect_name);

                            ui.separator();
                            ui.text("精炼效果对比").font_semibold();
                            let muted_bg_w = ui.theme().muted;
                            ui.column()
                                .w_fill()
                                .p(8)
                                .rounded(6)
                                .bg(muted_bg_w)
                                .gap(4)
                                .children(|ui| {
                                    ui.text("精炼 1 阶：").text_sm().font_medium();
                                    ui.text(&selected.r1_desc).text_sm();
                                });
                            let muted_bg_w = ui.theme().muted;
                            ui.column()
                                .w_fill()
                                .p(8)
                                .rounded(6)
                                .bg(muted_bg_w)
                                .gap(4)
                                .children(|ui| {
                                    ui.text("精炼 5 阶：").text_sm().font_medium();
                                    ui.text(&selected.r5_desc).text_sm();
                                });

                            ui.separator();
                            ui.text("突破材料").font_semibold();
                            for stage in 1..=6 {
                                let key = format!("ascend{stage}");
                                if let Some(list) = selected.costs.get(&key) {
                                    ui.column().w_fill().gap(3).py(4).children(|ui| {
                                        ui.text(format_args!("突破 {stage}"))
                                            .text_sm()
                                            .font_medium();
                                        ui.flow().w_fill().gap_x(10).gap_y(2).children(|ui| {
                                            for c in list {
                                                ui.text(format_args!("{} ×{}", c.name, c.count))
                                                    .text_sm()
                                                    .muted();
                                            }
                                        });
                                    });
                                }
                            }
                        });
                    });
            });
    }

    fn render_artifact_wiki_tab(&mut self, ui: &mut Ui<'_>) {
        let meta = MetadataStore::get();
        let q = self.wiki_search.trim().to_lowercase();
        let filtered: Vec<&crate::metadata::ReliquarySetMeta> = meta
            .reliquary_sets()
            .iter()
            .filter(|r| {
                q.is_empty()
                    || r.name.to_lowercase().contains(&q)
                    || r.effect2pc.to_lowercase().contains(&q)
                    || r.effect4pc.to_lowercase().contains(&q)
            })
            .collect();

        ui.scroll().fill().children(|ui| {
            if filtered.is_empty() {
                ui.empty("没有匹配的圣遗物套装")
                    .icon(cpui::IconName::Package);
                return;
            }
            ui.grid(360.0).w_fill().gap(12).children(|ui| {
                for r in &filtered {
                    ui.card().w_fill().h_fill().children(|ui| {
                        ui.row()
                            .w_fill()
                            .justify_between()
                            .items_center()
                            .children(|ui| {
                                ui.heading(&r.name);
                                ui.badge("圣遗物套装").primary();
                            });
                        ui.text(format_args!("生之花：{}（ID {}）", r.flower, r.id))
                            .text_sm()
                            .muted();
                        let muted_bg_w = ui.theme().muted;
                        ui.column()
                            .w_fill()
                            .p(8)
                            .rounded(6)
                            .bg(muted_bg_w)
                            .gap(4)
                            .mt(4)
                            .children(|ui| {
                                ui.text("2 件套效果").text_sm().font_semibold();
                                ui.text(&r.effect2pc).text_sm();
                            });
                        let muted_bg_w = ui.theme().muted;
                        ui.column()
                            .w_fill()
                            .p(8)
                            .rounded(6)
                            .bg(muted_bg_w)
                            .gap(4)
                            .children(|ui| {
                                ui.text("4 件套效果").text_sm().font_semibold();
                                ui.text(&r.effect4pc).text_sm();
                            });
                    });
                }
            });
        });
    }

    fn render_material_wiki_tab(&mut self, ui: &mut Ui<'_>) {
        let meta = MetadataStore::get();
        let q = self.wiki_search.trim().to_lowercase();
        let filtered: Vec<&crate::metadata::MaterialMeta> = meta
            .materials()
            .iter()
            .filter(|m| {
                q.is_empty()
                    || m.name.to_lowercase().contains(&q)
                    || m.category.to_lowercase().contains(&q)
                    || m.type_text.to_lowercase().contains(&q)
                    || m.description.to_lowercase().contains(&q)
            })
            .collect();

        ui.text(format_args!(
            "匹配 {} / {} 种材料",
            filtered.len(),
            meta.materials().len()
        ))
        .text_sm()
        .muted();

        let columns = [
            TableColumn::new("ID").w(85),
            TableColumn::new("名称").w(190),
            TableColumn::new("星级").w(65),
            TableColumn::new("分类").w(140),
            TableColumn::new("说明").w_fill(),
        ];
        ui.table(&columns, filtered.len()).h_fill().show(|row, i| {
            let m = filtered[i];
            row.text(format_args!("{}", m.id)).muted().mono();
            row.text(&m.name).font_medium();
            row.text(format_args!("{}★", m.rarity));
            row.text(&m.type_text).muted();
            row.text(&m.description).muted().truncate();
        });
    }
}

fn info_tile(ui: &mut Ui<'_>, label: &str, value: &str, element_hint: &str) {
    let muted_bg = ui.theme().muted;
    let value_color = if element_hint.is_empty() {
        ui.theme().foreground
    } else {
        Color::hex(element_color_hex(element_hint))
    };
    ui.column()
        .p(10)
        .gap(4)
        .rounded(8)
        .bg(muted_bg)
        .children(|ui| {
            ui.text(label).text_sm().muted();
            ui.text(value).font_semibold().text_color(value_color);
        });
}

fn kv(ui: &mut Ui<'_>, k: &str, v: &str) {
    ui.row()
        .w_fill()
        .justify_between()
        .py(2)
        .gap(12)
        .children(|ui| {
            ui.text(k).text_sm().muted();
            ui.text(v).text_sm().font_medium();
        });
}

fn render_enemy_tab(app: &mut HutaoApp, ui: &mut Ui<'_>) {
    let meta = MetadataStore::get();
    let q = app.wiki_search.trim().to_lowercase();
    let filtered: Vec<&crate::metadata::EnemyMeta> = meta
        .enemies()
        .iter()
        .filter(|e| {
            q.is_empty()
                || e.name.to_lowercase().contains(&q)
                || e.category.to_lowercase().contains(&q)
                || e.desc.to_lowercase().contains(&q)
        })
        .collect();

    ui.row()
        .w_fill()
        .justify_between()
        .items_center()
        .children(|ui| {
            ui.text_input(&mut app.wiki_search)
                .placeholder("搜索怪物名称 / 分类 / 描述...")
                .w(340)
                .clearable();
            ui.text(format_args!(
                "匹配 {} 种怪物（共收录 {} 种）",
                filtered.len(),
                meta.enemies().len()
            ))
            .text_sm()
            .muted();
        });

    let columns = [
        TableColumn::new("名称").w_fill(),
        TableColumn::new("分类").w(110),
        TableColumn::new("基础生命").w(100),
        TableColumn::new("基础攻击").w(90),
        TableColumn::new("抗性（物/火/水/雷/冰/风/岩/草）").w(340),
    ];
    ui.table(&columns, filtered.len()).h_fill().show(|row, i| {
        let e = filtered[i];
        row.text(&e.name).font_semibold();
        row.text(&e.category).muted();
        row.text(format_args!("{:.0}", e.hp_base));
        row.text(format_args!("{:.0}", e.atk_base));
        let keys = [
            "physical", "pyro", "hydro", "electro", "cryo", "anemo", "geo", "dendro",
        ];
        let rtxt: String = keys
            .iter()
            .map(|k| format!("{:.0}", e.resist.get(*k).copied().unwrap_or(0.0)))
            .collect::<Vec<_>>()
            .join(" / ");
        row.text(rtxt).text_sm();
    });
}
