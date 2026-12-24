//! 我的角色页：角色列表、武器与圣遗物面板、圣遗物评分（权重预设实时切换）、手动评分器与武器图鉴。

use cpui::{Color, IconName, Sizing, Ui};

use super::HutaoApp;
use crate::reliquary_score::{score_rank, score_with_weights, ReliquaryScoreConfig};

fn active_score_config(preset: usize) -> ReliquaryScoreConfig {
    match preset {
        1 => ReliquaryScoreConfig::preset("纯双爆"),
        2 => ReliquaryScoreConfig::preset("生命倍率"),
        3 => ReliquaryScoreConfig::preset("精通流"),
        4 => ReliquaryScoreConfig::preset("防御倍率"),
        _ => ReliquaryScoreConfig::default(),
    }
}

/// 解析形如 `"暴击率 3.9%"` 或 `"元素充能效率 11.0%"` 的一行输入。
fn parse_sub_line(line: &str) -> Option<(String, String)> {
    let trimmed = line.trim();
    if trimmed.is_empty() {
        return None;
    }
    let start = trimmed.find(|c: char| c.is_ascii_digit() || c == '.' || c == '-' || c == '+')?;
    let name = trimmed[..start].trim().to_string();
    let val = trimmed[start..].trim().to_string();
    if name.is_empty() || val.is_empty() {
        None
    } else {
        Some((name, val))
    }
}

fn slot_label(pos: i32) -> &'static str {
    match pos {
        1 => "生之花",
        2 => "死之羽",
        3 => "时之沙",
        4 => "空之杯",
        5 => "理之冠",
        _ => "圣遗物",
    }
}

impl HutaoApp {
    pub fn render_characters(&mut self, ui: &mut Ui<'_>) {
        let mut fetch_clicked = false;
        let mut demo_clicked = false;

        ui.column().w_fill().h_fill().p(20).gap(12).children(|ui| {
            ui.card().w_fill().py(10).children(|ui| {
                ui.row()
                    .w_fill()
                    .justify_between()
                    .items_center()
                    .children(|ui| {
                        ui.tabs(
                            &mut self.char_detail_tab,
                            &[
                                (0usize, "角色面板与圣遗物"),
                                (1, "圣遗物评分工具"),
                                (2, "武器图鉴"),
                            ],
                        );
                        ui.row().gap(8).items_center().children(|ui| {
                            if self.char_loading {
                                ui.spinner();
                            }
                            if ui
                                .button("拉取我的角色")
                                .primary()
                                .small()
                                .icon(IconName::Refresh)
                                .disabled(self.char_loading)
                                .clicked()
                            {
                                fetch_clicked = true;
                            }
                            if ui
                                .button("演示角色")
                                .outline()
                                .small()
                                .icon(IconName::Sparkle)
                                .disabled(self.char_loading)
                                .clicked()
                            {
                                demo_clicked = true;
                            }
                        });
                    });
            });

            match self.char_detail_tab {
                0 => render_char_panel(self, ui),
                1 => render_score_calculator(self, ui),
                _ => render_weapon_wiki(self, ui),
            }
        });

        if demo_clicked {
            self.bridge.start_fetch_demo_characters(ui.waker());
        }
        if fetch_clicked {
            match self.build_hoyolab_account() {
                Ok(acc) => {
                    self.char_loading = true;
                    self.bridge.start_fetch_characters(ui.waker(), acc);
                    ui.toast("正在后台拉取角色列表与面板详情...").primary();
                }
                Err(msg) => {
                    ui.toast("请先设置账号凭据").description(msg).warning();
                }
            }
        }
    }
}

fn render_char_panel(app: &mut HutaoApp, ui: &mut Ui<'_>) {
    ui.row().w_fill().h_fill().gap(12).children(|ui| {
        // 左侧角色列表
        ui.column().w(250).h_fill().gap(8).children(|ui| {
            ui.text_input(&mut app.char_search).placeholder("搜索角色名...").w_fill().clearable().icon(IconName::Search);
            ui.text(format_args!("共 {} 名角色", app.char_details.len())).text_sm().muted();
            ui.scroll().w_fill().h_fill().gap(4).children(|ui| {
                let search = app.char_search.trim().to_string();
                let mut shown_idx = 0usize;
                for i in 0..app.char_details.len() {
                    let name = app.char_details[i].name.clone();
                    if !search.is_empty() && !name.contains(&search) {
                        continue;
                    }
                    let selected = app.selected_char_index == i;
                    let bg = if selected { ui.theme().muted } else { ui.theme().surface };
                    let border_c = if selected { ui.theme().accent } else { ui.theme().border };
                    ui.key(i, |ui| {
                        let clicked = ui
                            .container(cpui::Style::row().w_fill().p(8).gap(8).rounded(8).bg(bg).border(1, border_c))
                            .children_with_response(|ui| {
                                ui.column().gap(2).w_fill().children(|ui| {
                                    ui.text(&app.char_details[i].name).font_semibold().truncate();
                                    ui.text(format_args!("Lv.{}  ·  {}★  ·  C{}", app.char_details[i].level, app.char_details[i].rarity, app.char_details[i].constellation))
                                        .text_sm().muted();
                                });
                            })
                            .1;
                        if clicked.clicked() {
                            app.selected_char_index = i;
                        }
                    });
                    shown_idx += 1;
                }
                if shown_idx == 0 {
                    ui.text("暂无匹配角色，点击上方“演示角色”或“拉取我的角色”").text_sm().muted();
                }
            });
        });

        // 右侧角色详情
        ui.column().w(Sizing::Grow(1.0)).min_w(0).h_fill().children(|ui| {
            let detail = app.char_details.get(app.selected_char_index).cloned().or_else(|| app.char_details.first().cloned());
            match detail {
                None => {
                    ui.empty("尚未加载角色面板")
                        .icon(IconName::User)
                        .description("点击“拉取我的角色”从米游社同步你展示柜中的角色与圣遗物，或点击“演示角色”体验完整评分功能");
                }
                Some(d) => {
                    let preset_options = [
                        (0usize, "默认权重（攻充精 0.2）"),
                        (1, "纯双爆权重"),
                        (2, "生命倍率（生命 0.6 / 充能 0.4）"),
                        (3, "精通流（精通 1.0）"),
                        (4, "防御倍率（防御 0.6）"),
                    ];
                    ui.scroll().w_fill().h_fill().gap(12).children(|ui| {
                        // 角色头部卡片
                        ui.card().w_fill().children(|ui| {
                            ui.row().w_fill().justify_between().items_center().children(|ui| {
                                ui.row().gap(14).items_center().children(|ui| {
                                    let icon_url = crate::metadata::MetadataStore::get().avatar_icon_url(d.id).unwrap_or_default();
                                    let m_bg = ui.theme().muted;
                                    ui.column().w(64).h(64).center().rounded(12).bg(m_bg).children(|ui| {
                                        if let Some(bmp) = crate::ui::load_icon_cached(ui, &icon_url) {
                                            ui.image(&bmp).size(60.0, 60.0);
                                        } else {
                                            ui.text(d.name.chars().next().unwrap_or('角').to_string()).text_size(26.0).font_bold();
                                        }
                                    });
                                    ui.column().gap(4).children(|ui| {
                                        ui.row().gap(8).items_center().children(|ui| {
                                            ui.heading(&d.name);
                                            ui.badge(format_args!("{}★", d.rarity)).warning();
                                            ui.badge(format_args!("C{}", d.constellation)).primary();
                                        });
                                        ui.text(format_args!("等级 Lv.{}  ·  突破阶 {}", d.level, d.ascension)).text_sm().muted();
                                    });
                                });
                                ui.row().gap(8).items_center().children(|ui| {
                                    ui.text("评分预设").text_sm().muted();
                                    ui.select(&mut app.reliquary_score_preset, &preset_options).w(270);
                                });
                            });

                            ui.separator();
                            ui.row().w_fill().justify_between().items_center().children(|ui| {
                                ui.row().gap(8).items_center().children(|ui| {
                                    let ac = ui.theme().accent;
                                    ui.icon(IconName::Zap).text_color(ac);
                                    ui.text(format_args!("{}（{}★ · Lv.{} · 精炼 {}）", d.weapon_name, d.weapon_rarity, d.weapon_level, d.weapon_affix_level)).font_semibold();
                                });
                                ui.text(format_args!("圣遗物：{}", d.relic_set_name)).text_sm().muted();
                            });
                        });

                        // 圣遗物五部位
                        ui.heading("圣遗物面板与单件评分");
                        ui.grid(230.0).w_fill().gap(10).children(|ui| {
                            let cfg = active_score_config(app.reliquary_score_preset);
                            for r in &d.relics {
                                let subs: Vec<(String, String)> = r.sub_stats.iter().map(|s| (s.name.clone(), s.value.clone())).collect();
                                let score = score_with_weights(&subs, &cfg);
                                let rank = score_rank(score);
                                ui.card().w_fill().children(|ui| {
                                    ui.row().w_fill().justify_between().items_center().children(|ui| {
                                        ui.text(slot_label(r.pos)).font_semibold();
                                        ui.badge(format_args!("{score:.1} {rank}")).tone(match rank {
                                            "ACE" | "S" => cpui::Tone::Success,
                                            "A" => cpui::Tone::Accent,
                                            _ => cpui::Tone::Neutral,
                                        });
                                    });
                                    ui.text(&r.name).text_sm().muted().truncate();
                                    ui.text(format_args!("{} +{}", r.main_prop_name, r.main_prop_value)).font_semibold().mt(4);
                                    ui.separator();
                                    for s in &r.sub_stats {
                                        ui.row().w_fill().justify_between().children(|ui| {
                                            ui.text(&s.name).text_sm().muted();
                                            ui.text(&s.value).text_sm();
                                        });
                                    }
                                    ui.text(format_args!("强化等级 +{}", r.level)).text_sm().muted();
                                });
                            }
                            if d.relics.is_empty() {
                                ui.text("未穿戴圣遗物或未公开圣遗物数据").text_sm().muted();
                            }
                        });

                        // 面板属性
                        ui.card().w_fill().children(|ui| {
                            ui.heading("面板属性");
                            if d.properties.is_empty() {
                                ui.text("暂无面板属性返回").muted().text_sm();
                            } else {
                                ui.grid(200.0).w_fill().gap(8).children(|ui| {
                                    for p in &d.properties {
                                        let m_bg2 = ui.theme().muted;
                                        ui.row().w_fill().justify_between().py(4).px(6).rounded(4).bg(m_bg2).children(|ui| {
                                            ui.text(&p.name).text_sm().muted();
                                            ui.text(&p.value).text_sm().font_semibold();
                                        });
                                    }
                                });
                            }
                        });
                    });
                }
            }
        });
    });
}

fn render_score_calculator(app: &mut HutaoApp, ui: &mut Ui<'_>) {
    let cfg = active_score_config(app.reliquary_score_preset);
    ui.grid(380.0).w_fill().gap(14).items_start().children(|ui| {
        ui.card().w_fill().children(|ui| {
            ui.heading("圣遗物手动评分器（离线可用）");
            ui.text("输入最多 4 条副词条，格式：属性名 + 空格 + 数值（如 “暴击率 3.9%” 或 “元素精通 19”）。支持词条名见右侧说明。")
                .text_sm().muted();
            for (idx, slot) in app.custom_score_subs.iter_mut().enumerate() {
                ui.row().w_fill().gap(8).items_center().mt(6).children(|ui| {
                    ui.text(format_args!("#{}", idx + 1)).text_sm().muted().w(24);
                    ui.text_input(slot).placeholder("例如：暴击伤害 7.8%").w_fill().clearable();
                });
            }
            ui.text("切换评分权重预设：").text_sm().muted().mt(10);
            ui.select(&mut app.reliquary_score_preset, &[
                (0usize, "默认权重"),
                (1, "纯双爆权重"),
                (2, "生命倍率"),
                (3, "精通流"),
                (4, "防御倍率"),
            ]).w(180);
        });

        ui.card().w_fill().children(|ui| {
            ui.heading("评分结果");
            let pairs: Vec<(String, String)> = app.custom_score_subs.iter().filter_map(|s| parse_sub_line(s)).collect();
            let total = score_with_weights(&pairs, &cfg);
            let crit_only = score_with_weights(&pairs, &ReliquaryScoreConfig::preset("纯双爆"));
            let rank = score_rank(total);
            ui.row().w_fill().justify_between().items_end().mt(8).children(|ui| {
                ui.column().gap(2).children(|ui| {
                    ui.text("加权综合得分").text_sm().muted();
                    let ac = ui.theme().accent; ui.text(format_args!("{total:.2}")).text_size(36.0).font_bold().text_color(ac);
                });
                ui.column().items_end().gap(4).children(|ui| {
                    ui.badge(rank).primary();
                    ui.text(format_args!("纯双暴分：{crit_only:.1}")).text_sm().muted();
                });
            });
            ui.progress((total / 60.0).clamp(0.0, 1.0)).w_fill().mt(8);
            ui.separator();
            ui.heading("评分换算公式（原版系数）");
            let formula_lines = [
                "暴击率 × 2.0  |  暴击伤害 × 1.0",
                "攻击力% × 1.33  |  生命值% × 1.33  |  防御力% × 1.06",
                "元素精通 × 0.33  |  充能效率 × 1.1979",
                "固定攻击/生命/防御默认权重为 0（仅在预设开启时计分）",
                "评级标准：ACE ≥ 50，S ≥ 40，A ≥ 30，B ≥ 20，C ≥ 10",
            ];
            for line in formula_lines {
                ui.text(line).text_sm().muted();
            }
        });
    });
}

fn render_weapon_wiki(app: &mut HutaoApp, ui: &mut Ui<'_>) {
    ui.column().w_fill().h_fill().gap(10).children(|ui| {
        ui.row().w_fill().gap(10).items_center().children(|ui| {
            ui.text_input(&mut app.wiki_search)
                .placeholder("搜索武器名称或类型（如 护摩 / 长柄）...")
                .w(380)
                .clearable()
                .icon(IconName::Search);
            ui.text("共收录 259 把武器（离线元数据）").text_sm().muted();
        });

        let search = app.wiki_search.trim().to_string();
        let weapons: Vec<_> = crate::metadata::MetadataStore::get()
            .weapons()
            .iter()
            .filter(|w| {
                search.is_empty() || w.name.contains(&search) || w.weapon_type.contains(&search)
            })
            .take(120)
            .collect();

        ui.text(format_args!(
            "匹配 {} 把武器（最多展示前 120 把）",
            weapons.len()
        ))
        .text_sm()
        .muted();
        ui.scroll().w_fill().h_fill().gap(8).children(|ui| {
            ui.grid(320.0).w_fill().gap(10).children(|ui| {
                for w in &weapons {
                    ui.card().w_fill().children(|ui| {
                        ui.row().w_fill().gap(10).items_center().children(|ui| {
                            let url = w.icon_url();
                            if let Some(bmp) = crate::ui::load_icon_cached(ui, &url) {
                                ui.image(&bmp).size(48.0, 48.0);
                            }
                            ui.column().gap(2).w_fill().children(|ui| {
                                ui.row().w_fill().justify_between().children(|ui| {
                                    ui.text(&w.name).font_semibold().truncate();
                                    ui.text(format_args!("{}★", w.rarity))
                                        .text_sm()
                                        .text_color(Color::hex(0xd97706));
                                });
                                ui.text(format_args!(
                                    "{} · 基础攻击 {:.0} · {}",
                                    w.weapon_type, w.base_atk, w.main_stat
                                ))
                                .text_sm()
                                .muted();
                            });
                        });
                        if !w.effect_name.is_empty() {
                            ui.text(format_args!("【{}】{}", w.effect_name, w.r1_desc))
                                .text_sm()
                                .muted()
                                .line_clamp(3)
                                .mt(4);
                        }
                    });
                }
            });
        });
    });
}
