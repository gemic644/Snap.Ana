//! 资料百科页（原版 2.0.2.0 页面布局复刻）：
//! 角色资料 / 武器资料 / 怪物资料三个入口（由侧边栏切换），
//! 统一为「布局切换 + 搜索 + 左侧列表 + 右侧详情」结构。

use cpui::{Color, IconName, Sizing, Ui};

use crate::metadata::{element_color_hex, MetadataStore};

use super::HutaoApp;

fn birthday_label(mmdd: &str) -> String {
    if mmdd.len() == 4 {
        if let (Ok(m), Ok(d)) = (mmdd[..2].parse::<u32>(), mmdd[2..].parse::<u32>()) {
            return format!("{m} 月 {d} 日");
        }
    }
    "—".to_string()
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

fn info_tile(ui: &mut Ui<'_>, label: &str, value: &str) {
    let muted_bg = ui.theme().muted;
    ui.column()
        .p(10)
        .gap(4)
        .rounded(8)
        .bg(muted_bg)
        .children(|ui| {
            ui.text(label).text_size(11.0).muted();
            ui.text(value).font_semibold();
        });
}

impl HutaoApp {
    pub fn render_wiki(&mut self, ui: &mut Ui<'_>) {
        match self.wiki_tab {
            1 => self.render_weapon_wiki(ui),
            4 => self.render_monster_wiki(ui),
            _ => self.render_avatar_wiki(ui),
        }
    }

    fn wiki_toolbar(&mut self, ui: &mut Ui<'_>, placeholder: &str) -> bool {
        let mut add_to_cultivation = false;
        ui.card().w_fill().children(|ui| {
            ui.row().w_fill().items_center().gap(8).children(|ui| {
                if ui
                    .button("")
                    .ghost()
                    .small()
                    .icon(IconName::List)
                    .tooltip("列表视图")
                    .clicked()
                {}
                if ui
                    .button("")
                    .ghost()
                    .small()
                    .icon(IconName::Table)
                    .tooltip("网格视图")
                    .clicked()
                {
                    ui.toast("当前版本使用列表视图").primary();
                }
                ui.text_input(&mut self.wiki_search)
                    .placeholder(placeholder)
                    .w_fill()
                    .clearable()
                    .icon(IconName::Search);
                if self.wiki_tab == 0
                    && ui
                        .button("添加到养成计划")
                        .outline()
                        .small()
                        .icon(IconName::Flask)
                        .clicked()
                {
                    add_to_cultivation = true;
                }
            });
        });
        add_to_cultivation
    }

    // ── 角色资料 ──────────────────────────────────────────────────
    fn render_avatar_wiki(&mut self, ui: &mut Ui<'_>) {
        let meta = MetadataStore::get();
        let add = self.wiki_toolbar(ui, "筛选角色");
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
            ui.card().w_fill().children(|ui| {
                ui.empty("没有匹配的角色").icon(IconName::User);
            });
            return;
        }
        if self.wiki_selected_index >= filtered.len() {
            self.wiki_selected_index = 0;
        }
        let selected = filtered[self.wiki_selected_index];
        if add {
            self.cult_target_id = selected.id;
            self.cult_target_name = selected.name.clone();
            self.cult_kind = 0;
            self.cult_dirty = true;
            self.page = super::Page::Cultivation;
        }

        ui.row().w_fill().h_fill().gap(12).children(|ui| {
            // 左侧角色列表
            ui.column().w(260).h_fill().children(|ui| {
                ui.scroll().w_fill().h_fill().gap(2).children(|ui| {
                    for (idx, a) in filtered.iter().enumerate() {
                        let is_sel = idx == self.wiki_selected_index;
                        let bg = if is_sel { ui.theme().muted } else { ui.theme().surface };
                        let accent_c = ui.theme().accent;
                        let (_, resp) = ui
                            .container(cpui::Style::row().w_fill().px(10).py(7).gap(8).items_center().rounded(6).bg(bg))
                            .children_with_response(|ui| {
                                if is_sel {
                                    ui.text("▍").text_sm().text_color(accent_c);
                                }
                                ui.text(&a.name).text_sm().font_medium().truncate();
                                ui.spacer();
                                let muted = ui.theme().muted_foreground;
                                ui.text(format_args!("{}★", a.rarity)).text_size(11.0).text_color(muted);
                            });
                        if resp.clicked() {
                            self.wiki_selected_index = idx;
                        }
                    }
                });
            });

            // 右侧角色详情
            ui.column().w(Sizing::Grow(1.0)).min_w(0).h_fill().children(|ui| {
                ui.scroll().w_fill().h_fill().gap(10).children(|ui| {
                    let elem_color = Color::hex(element_color_hex(&selected.element));
                    ui.card().w_fill().children(|ui| {
                        ui.row().w_fill().gap(12).items_start().children(|ui| {
                            let muted_bg = ui.theme().muted;
                            ui.column().w(110).h(110).center().rounded(8).bg(muted_bg).children(|ui| {
                                let url = meta.avatar_icon_url(selected.id).unwrap_or_default();
                                if let Some(bmp) = crate::ui::load_icon_cached(ui, &url) {
                                    ui.image(&bmp).size(104.0, 104.0);
                                } else {
                                    ui.text(selected.name.chars().next().unwrap_or('角').to_string()).text_size(32.0).font_bold();
                                }
                            });
                            ui.column().gap(4).w_fill().children(|ui| {
                                ui.row().gap(8).items_center().children(|ui| {
                                    ui.badge(&selected.element).tone(cpui::Tone::Accent);
                                    ui.badge(&selected.weapon_type);
                                });
                                ui.row().gap(8).items_baseline().children(|ui| {
                                    ui.text(&selected.name).text_size(22.0).font_bold();
                                    ui.text(&selected.title).text_sm().muted();
                                });
                                ui.text(format_args!("{} · {} · {}", selected.region, selected.element, selected.weapon_type))
                                    .text_sm()
                                    .muted();
                            });
                        });
                        ui.grid(200.0).w_fill().gap(8).mt(8).children(|ui| {
                            info_tile(ui, "生日", &birthday_label(&selected.birthday_mmdd));
                            info_tile(ui, "所属", &selected.region);
                            info_tile(ui, "汉语 CV", "—");
                            info_tile(ui, "日语 CV", "—");
                        });
                        // 突破材料（取最高阶段的前 4 项）
                        let mut mats: Vec<String> = Vec::new();
                        for stage in (1..=6).rev() {
                            if let Some(list) = selected.costs.get(&format!("ascend{stage}")) {
                                for c in list {
                                    if !mats.contains(&c.name) && mats.len() < 4 {
                                        mats.push(c.name.clone());
                                    }
                                }
                                if mats.len() >= 4 {
                                    break;
                                }
                            }
                        }
                        if !mats.is_empty() {
                            ui.grid(220.0).w_fill().gap(8).mt(8).children(|ui| {
                                for name in &mats {
                                    info_tile(ui, "突破材料", name);
                                }
                            });
                        }
                        ui.row().w_fill().gap(8).mt(8).children(|ui| {
                            if ui.button("米游社角色攻略").outline().small().icon(IconName::ExternalLink).clicked() {
                                let _ = crate::launcher::open_url(&format!(
                                    "https://bbs.mihoyo.com/ys/obc/?bbs_presentation_style=no_header&keyword={}",
                                    selected.name
                                ));
                            }
                            if ui.button("哔哩哔哩 Wiki 角色攻略").outline().small().icon(IconName::ExternalLink).clicked() {
                                let _ = crate::launcher::open_url(&format!(
                                    "https://wiki.biligame.com/ys/{}",
                                    selected.name
                                ));
                            }
                        });
                    });

                    ui.card().w_fill().children(|ui| {
                        ui.text("基础属性").font_semibold();
                        kv(ui, "等级", "Lv. 90");
                        kv(ui, "基础生命值", "—");
                        kv(ui, "基础攻击力", "—");
                        kv(ui, "基础防御力", "—");
                        kv(ui, "突破加成属性", &selected.substat);
                        let _ = elem_color;
                    });

                    ui.card().w_fill().children(|ui| {
                        ui.text("角色突破材料（阶段 20 / 40 / 50 / 60 / 70 / 80 突破）").font_semibold();
                        for stage in 1..=6 {
                            if let Some(list) = selected.costs.get(&format!("ascend{stage}")) {
                                if list.is_empty() {
                                    continue;
                                }
                                let label = match stage {
                                    1 => "突破 1（20 级）",
                                    2 => "突破 2（40 级）",
                                    3 => "突破 3（50 级）",
                                    4 => "突破 4（60 级）",
                                    5 => "突破 5（70 级）",
                                    _ => "突破 6（80 级）",
                                };
                                let m_bg = ui.theme().muted;
                                ui.column().w_fill().gap(3).p(8).rounded(6).bg(m_bg).mt(4).children(|ui| {
                                    ui.text(label).text_sm().font_medium();
                                    ui.flow().w_fill().gap_x(10).gap_y(2).children(|ui| {
                                        for c in list {
                                            ui.text(format_args!("{} ×{}", c.name, c.count)).text_sm().muted();
                                        }
                                    });
                                });
                            }
                        }
                    });
                });
            });
        });
    }

    // ── 武器资料 ──────────────────────────────────────────────────
    fn render_weapon_wiki(&mut self, ui: &mut Ui<'_>) {
        let meta = MetadataStore::get();
        let _ = self.wiki_toolbar(ui, "筛选武器");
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
            ui.card().w_fill().children(|ui| {
                ui.empty("没有匹配的武器").icon(IconName::Zap);
            });
            return;
        }
        if self.wiki_selected_index >= filtered.len() {
            self.wiki_selected_index = 0;
        }
        let selected = filtered[self.wiki_selected_index];

        ui.row().w_fill().h_fill().gap(12).children(|ui| {
            ui.column().w(260).h_fill().children(|ui| {
                ui.scroll().w_fill().h_fill().gap(2).children(|ui| {
                    for (idx, w) in filtered.iter().enumerate() {
                        let is_sel = idx == self.wiki_selected_index;
                        let bg = if is_sel {
                            ui.theme().muted
                        } else {
                            ui.theme().surface
                        };
                        let accent_c = ui.theme().accent;
                        let (_, resp) = ui
                            .container(
                                cpui::Style::row()
                                    .w_fill()
                                    .px(10)
                                    .py(7)
                                    .gap(8)
                                    .items_center()
                                    .rounded(6)
                                    .bg(bg),
                            )
                            .children_with_response(|ui| {
                                if is_sel {
                                    ui.text("▍").text_sm().text_color(accent_c);
                                }
                                ui.text(&w.name).text_sm().font_medium().truncate();
                                ui.spacer();
                                let muted = ui.theme().muted_foreground;
                                ui.text(format_args!("{}★", w.rarity))
                                    .text_size(11.0)
                                    .text_color(muted);
                            });
                        if resp.clicked() {
                            self.wiki_selected_index = idx;
                        }
                    }
                });
            });

            ui.column()
                .w(Sizing::Grow(1.0))
                .min_w(0)
                .h_fill()
                .children(|ui| {
                    ui.scroll().w_fill().h_fill().gap(10).children(|ui| {
                        ui.card().w_fill().children(|ui| {
                            ui.row().w_fill().gap(12).items_start().children(|ui| {
                                let url = selected.icon_url();
                                for label in ["突破前", "突破后"] {
                                    ui.column().w(120).gap(4).items_center().children(|ui| {
                                        let muted_bg = ui.theme().muted;
                                        ui.column()
                                            .w(110)
                                            .h(110)
                                            .center()
                                            .rounded(8)
                                            .bg(muted_bg)
                                            .children(|ui| {
                                                if let Some(bmp) =
                                                    crate::ui::load_icon_cached(ui, &url)
                                                {
                                                    ui.image(&bmp).size(104.0, 104.0);
                                                }
                                            });
                                        ui.text(label).text_size(11.0).muted();
                                    });
                                }
                                ui.column().gap(4).w_fill().children(|ui| {
                                    ui.row().gap(8).items_center().children(|ui| {
                                        ui.text(&selected.name).text_size(20.0).font_bold();
                                        ui.text(format_args!("{}★", selected.rarity))
                                            .text_sm()
                                            .text_color(Color::hex(0xd97706));
                                    });
                                    ui.text(format_args!(
                                        "{} · {}",
                                        selected.weapon_type, selected.effect_name
                                    ))
                                    .text_sm()
                                    .muted();
                                    ui.text(&selected.r1_desc).text_sm().mt(4);
                                    ui.text(format_args!("精炼 5 阶：{}", selected.r5_desc))
                                        .text_sm()
                                        .muted()
                                        .mt(4);
                                });
                            });
                        });

                        ui.card().w_fill().children(|ui| {
                            kv(ui, "等级", "Lv. 90");
                            kv(ui, "基础攻击力", &format!("{:.1}", selected.base_atk));
                            kv(ui, "副词条", &selected.main_stat);
                        });

                        ui.card().w_fill().children(|ui| {
                            ui.text("养成材料").font_semibold();
                            for stage in 1..=6 {
                                if let Some(list) = selected.costs.get(&format!("ascend{stage}")) {
                                    let m_bg = ui.theme().muted;
                                    ui.column()
                                        .w_fill()
                                        .gap(3)
                                        .p(8)
                                        .rounded(6)
                                        .bg(m_bg)
                                        .mt(4)
                                        .children(|ui| {
                                            ui.text(format_args!("突破 {stage}"))
                                                .text_sm()
                                                .font_medium();
                                            ui.flow().w_fill().gap_x(10).gap_y(2).children(|ui| {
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
        });
    }

    // ── 怪物资料 ──────────────────────────────────────────────────
    fn render_monster_wiki(&mut self, ui: &mut Ui<'_>) {
        let meta = MetadataStore::get();
        let _ = self.wiki_toolbar(ui, "筛选怪物");
        let q = self.wiki_search.trim().to_lowercase();
        let filtered: Vec<&'static crate::metadata::EnemyMeta> = meta
            .enemies()
            .iter()
            .filter(|e| {
                q.is_empty()
                    || e.name.to_lowercase().contains(&q)
                    || e.category.to_lowercase().contains(&q)
                    || e.desc.to_lowercase().contains(&q)
            })
            .collect();
        if filtered.is_empty() {
            ui.card().w_fill().children(|ui| {
                ui.empty("没有匹配的怪物").icon(IconName::Bug);
            });
            return;
        }
        if self.wiki_selected_index >= filtered.len() {
            self.wiki_selected_index = 0;
        }
        let selected = filtered[self.wiki_selected_index];

        ui.row().w_fill().h_fill().gap(12).children(|ui| {
            ui.column().w(260).h_fill().children(|ui| {
                ui.scroll().w_fill().h_fill().gap(2).children(|ui| {
                    for (idx, e) in filtered.iter().enumerate() {
                        let is_sel = idx == self.wiki_selected_index;
                        let bg = if is_sel {
                            ui.theme().muted
                        } else {
                            ui.theme().surface
                        };
                        let accent_c = ui.theme().accent;
                        let (_, resp) = ui
                            .container(
                                cpui::Style::row()
                                    .w_fill()
                                    .px(10)
                                    .py(7)
                                    .gap(8)
                                    .items_center()
                                    .rounded(6)
                                    .bg(bg),
                            )
                            .children_with_response(|ui| {
                                if is_sel {
                                    ui.text("▍").text_sm().text_color(accent_c);
                                }
                                ui.text(&e.name).text_sm().font_medium().truncate();
                            });
                        if resp.clicked() {
                            self.wiki_selected_index = idx;
                        }
                    }
                });
            });

            ui.column()
                .w(Sizing::Grow(1.0))
                .min_w(0)
                .h_fill()
                .children(|ui| {
                    ui.scroll().w_fill().h_fill().gap(10).children(|ui| {
                        ui.card().w_fill().children(|ui| {
                            ui.row().w_fill().gap(8).items_center().children(|ui| {
                                ui.text(&selected.name).text_size(20.0).font_bold();
                                ui.badge(&selected.category);
                            });
                            ui.text(&selected.desc).text_sm().muted().mt(6);
                        });

                        ui.card().w_fill().children(|ui| {
                            ui.row().w_fill().items_center().gap(12).children(|ui| {
                                ui.text("等级").text_sm().muted();
                                ui.slider(&mut self.wiki_monster_level, 1..=110).w_fill();
                                ui.text(format_args!("Lv. {}", self.wiki_monster_level))
                                    .text_sm()
                                    .font_semibold()
                                    .w(70);
                            });
                            kv(
                                ui,
                                "基础生命值",
                                &format!("{:.1}（基准）", selected.hp_base),
                            );
                            kv(
                                ui,
                                "基础攻击力",
                                &format!("{:.1}（基准）", selected.atk_base),
                            );
                            kv(ui, "基础防御力", "—");
                        });

                        ui.card().w_fill().children(|ui| {
                            ui.text("元素抗性").font_semibold();
                            ui.grid(220.0).w_fill().gap(8).mt(4).children(|ui| {
                                for (key, label) in [
                                    ("pyro", "火元素抗性"),
                                    ("hydro", "水元素抗性"),
                                    ("dendro", "草元素抗性"),
                                    ("electro", "雷元素抗性"),
                                    ("anemo", "风元素抗性"),
                                    ("cryo", "冰元素抗性"),
                                    ("geo", "岩元素抗性"),
                                    ("physical", "物理抗性"),
                                ] {
                                    let v = selected.resist.get(key).copied().unwrap_or(0.0);
                                    let m_bg = ui.theme().muted;
                                    ui.row()
                                        .w_fill()
                                        .justify_between()
                                        .p(8)
                                        .rounded(6)
                                        .bg(m_bg)
                                        .children(|ui| {
                                            ui.text(label).text_sm().muted();
                                            ui.text(format_args!("{v:.1}%"))
                                                .text_sm()
                                                .font_semibold();
                                        });
                                }
                            });
                        });

                        ui.card().w_fill().children(|ui| {
                            ui.text("掉落物品").font_semibold();
                            ui.text("暂未收录该怪物的掉落物品数据")
                                .text_sm()
                                .muted()
                                .mt(4);
                        });
                    });
                });
        });
    }
}
