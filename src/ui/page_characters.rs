//! 我的角色页（原版 2.0.2.0 页面布局复刻）：
//! 顶栏（列表/网格切换、排序、属性推荐、筛选角色、导出文本、…）；
//! 左侧角色列表（头像 + 名字 + Lv.，底部「共 N 位角色」）；
//! 右侧深色角色详情卡（头像、名字、星级、等级、角色总分、武器、天赋/圣遗物槽位）、
//! 「角色属性」折叠卡、主属性推荐四卡、圣遗物评分卡。

use cpui::{Color, IconName, Sizing, Style, Ui};

use super::{scroll_gutter, SnapAnaApp};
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

fn stars(n: u32) -> String {
    "★".repeat(n as usize)
}

impl SnapAnaApp {
    pub fn render_characters(&mut self, ui: &mut Ui<'_>) {
        let mut fetch_clicked = false;
        let mut demo_clicked = false;

        // ── 顶栏 ──────────────────────────────────────────────────
        // 外层 px(16).pt(12) 留出与侧边栏和下方内容区一致的外边距（参考启动游戏页）
        ui.container(Style::default().w_fill().px(16).pt(12).pb(4))
            .children(|ui| {
                ui.card().w_fill().children(|ui| {
                    ui.flow().w_fill().items_center().gap(8).children(|ui| {
                        // 列表 / 网格切换（当前实现为列表）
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
                        let mut sort_idx = 0usize;
                        ui.select(
                            &mut sort_idx,
                            &[(0usize, "默认顺序"), (1, "等级降序"), (2, "稀有度降序")],
                        )
                        .w(140);
                        let mut attr_idx = 0usize;
                        ui.select(&mut attr_idx, &[(0usize, "米游社推荐属性")])
                            .w(160);
                        let muted_fg = ui.theme().muted_foreground;
                        ui.icon(IconName::Info).size(16).text_color(muted_fg);
                        ui.text_input(&mut self.char_search)
                            .placeholder("筛选角色")
                            .w_fill()
                            .clearable()
                            .icon(IconName::Search);
                        if self.char_loading {
                            super::assets::loading_spinner(ui, 18.0);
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
                        if ui
                            .button("导出文本到剪贴板")
                            .outline()
                            .small()
                            .icon(IconName::Copy)
                            .clicked()
                        {
                            if let Some(d) = self.current_char_detail() {
                                let mut text = format!(
                                    "{} Lv.{} {}★\n武器：{} Lv.{} 精炼{}\n圣遗物：{}\n",
                                    d.name,
                                    d.level,
                                    d.rarity,
                                    d.weapon_name,
                                    d.weapon_level,
                                    d.weapon_affix_level,
                                    d.relic_set_name
                                );
                                for r in &d.relics {
                                    text.push_str(&format!(
                                        "{} {} {} +{}\n",
                                        slot_label(r.pos),
                                        r.name,
                                        r.main_prop_name,
                                        r.main_prop_value
                                    ));
                                }
                                ui.copy_text(text);
                                ui.toast("角色面板文本已复制到剪贴板").success();
                            } else {
                                ui.toast("请先加载角色数据").warning();
                            }
                        }
                        if ui.button("…").ghost().small().tooltip("更多操作").clicked() {
                            ui.open_dialog("char-score-tool");
                        }
                    });
                });
            });

        // ── 主体：左侧角色列表 + 右侧详情 ──────────────────────────
        ui.row().w_fill().h_fill().px(16).pt(14).pb(20).gap(12).children(|ui| {
            ui.column().w(240).h_fill().gap(6).children(|ui| {
                scroll_gutter(ui).w_fill().h_fill().gap(4).children(|ui| {
                    let search = self.char_search.trim().to_string();
                    let total = self.char_details.len();
                    let mut shown = 0usize;
                    for i in 0..total {
                        let name = self.char_details[i].name.clone();
                        if !search.is_empty() && !name.contains(&search) {
                            continue;
                        }
                        shown += 1;
                        let selected = self.selected_char_index == i;
                        let level = self.char_details[i].level;
                        let id = self.char_details[i].id;
                        let accent_c = ui.theme().accent;
                        let bg = if selected { ui.theme().muted } else { ui.theme().surface };
                        ui.key(i, |ui| {
                            let clicked = ui
                                .container(cpui::Style::row().w_fill().p(6).gap(8).rounded(6).bg(bg))
                                .children_with_response(|ui| {
                                    let icon_url = crate::metadata::MetadataStore::get()
                                        .avatar_icon_url(id)
                                        .unwrap_or_default();
                                    ui.column().w(36).h(36).center().rounded(18).children(|ui| {
                                        if let Some(bmp) = crate::ui::load_icon_cached(ui, &icon_url) {
                                            ui.image(&bmp).size(34.0, 34.0);
                                        } else {
                                            ui.text(name.chars().next().unwrap_or('角').to_string()).text_sm();
                                        }
                                    });
                                    ui.column().gap(1).w_fill().children(|ui| {
                                        ui.text(&name).text_sm().font_medium().truncate();
                                        ui.text(format_args!("Lv. {level}")).text_size(11.0).muted();
                                    });
                                    if selected {
                                        ui.icon(IconName::ChevronRight).size(12).text_color(accent_c);
                                    }
                                })
                                .1;
                            if clicked.clicked() {
                                self.selected_char_index = i;
                            }
                        });
                    }
                    if shown == 0 {
                        ui.text("暂无匹配角色").text_sm().muted();
                    }
                });
                ui.text(format_args!("共 {} 位角色", self.char_details.len()))
                    .text_sm()
                    .muted();
            });

            ui.column().w(Sizing::Grow(1.0)).min_w(0).h_fill().children(|ui| {
                let detail = self.current_char_detail();
                match detail {
                    None => {
                        ui.card().w_fill().children(|ui| {
                            ui.column().w_fill().items_center().gap(10).py(24).children(|ui| {
                                let muted = ui.theme().muted_foreground;
                                ui.icon(IconName::User).size(56).text_color(muted);
                                ui.text("尚未加载角色面板").font_semibold();
                                ui.text("点击「拉取我的角色」从米游社同步展示柜中的角色与圣遗物，或点击「演示角色」。")
                                    .text_sm()
                                    .muted();
                            });
                        });
                    }
                    Some(d) => {
                        let cfg = active_score_config(self.reliquary_score_preset);
                        scroll_gutter(ui).w_fill().h_fill().gap(10).children(|ui| {
                            // ── 深色角色详情卡 ──────────────────────
                            let dark = Color::hex(0x3f3f46);
                            let white = Color::hex(0xffffff);
                            let light = Color::hex(0xd4d4d8);
                            ui.column().w_fill().p(16).gap(10).rounded(8).bg(dark).children(|ui| {
                                ui.row().w_fill().gap(14).items_start().children(|ui| {
                                    let icon_url = crate::metadata::MetadataStore::get()
                                        .avatar_icon_url(d.id)
                                        .unwrap_or_default();
                                    ui.column().w(64).h(64).center().rounded(8).bg(Color::hex(0x52525b)).children(|ui| {
                                        if let Some(bmp) = crate::ui::load_icon_cached(ui, &icon_url) {
                                            ui.image(&bmp).size(60.0, 60.0);
                                        } else {
                                            ui.text(d.name.chars().next().unwrap_or('角').to_string()).text_size(26.0).font_bold().text_color(white);
                                        }
                                    });
                                    ui.column().gap(3).w_fill().children(|ui| {
                                        ui.text(&d.name).text_size(18.0).font_semibold().text_color(white);
                                        ui.text(stars(d.rarity)).text_sm().text_color(Color::hex(0xfbbf24));
                                        ui.text(format_args!("Lv. {}", d.level)).text_sm().text_color(light);
                                        ui.text(format_args!("角色总分: {:.1} 分", self.char_total_score(&d, &cfg)))
                                            .text_sm()
                                            .font_semibold()
                                            .text_color(Color::hex(0xfbbf24));
                                    });
                                    ui.column().gap(4).items_end().children(|ui| {
                                        ui.text(format_args!("{} {}", d.weapon_name, stars(d.weapon_rarity)))
                                            .text_sm()
                                            .text_color(white);
                                        ui.text(format_args!("Lv. {} · 精炼 {}", d.weapon_level, d.weapon_affix_level))
                                            .text_sm()
                                            .text_color(light);
                                        ui.text(format_args!("圣遗物：{}", d.relic_set_name))
                                            .text_sm()
                                            .text_color(light);
                                    });
                                });
                                ui.row().w_fill().gap(8).children(|ui| {
                                    for pos in 1..=5 {
                                        let relic = d.relics.iter().find(|r| r.pos == pos);
                                        ui.column().w_fill().p(8).gap(2).rounded(6).bg(Color::hex(0x52525b)).children(|ui| {
                                            ui.text(slot_label(pos)).text_size(11.0).text_color(light);
                                            if let Some(r) = relic {
                                                ui.text(format_args!("Lv. {}", r.level)).text_sm().text_color(white);
                                                ui.text(format_args!("{} {}", r.main_prop_name, r.main_prop_value))
                                                    .text_size(11.0)
                                                    .text_color(light)
                                                    .truncate();
                                            } else {
                                                ui.icon(IconName::Lock).size(14).text_color(light);
                                            }
                                        });
                                    }
                                });
                            });

                            // ── 角色属性折叠卡 ──────────────────────
                            ui.collapsible("角色属性").children(|ui| {
                                if d.properties.is_empty() {
                                    ui.text("暂无面板属性返回").muted().text_sm();
                                } else {
                                    ui.grid(200.0).w_fill().gap(8).children(|ui| {
                                        for p in &d.properties {
                                            let m_bg = ui.theme().muted;
                                            ui.row().w_fill().justify_between().py(4).px(6).rounded(4).bg(m_bg).children(|ui| {
                                                ui.text(&p.name).text_sm().muted();
                                                ui.text(&p.value).text_sm().font_semibold();
                                            });
                                        }
                                    });
                                }
                            });

                            // ── 主属性推荐四卡 ──────────────────────
                            ui.row().w_fill().gap(10).children(|ui| {
                                for (title, value) in [
                                    ("时之沙主属性推荐", "攻击力"),
                                    ("空之杯主属性推荐", "元素伤害加成"),
                                    ("理之冠主属性推荐", "暴击伤害"),
                                    ("追加属性推荐", "暴击率 暴击伤害 攻击力"),
                                ] {
                                    let surf = ui.theme().surface;
                                    let brd = ui.theme().border;
                                    ui.column().p(10).gap(8).rounded(8).bg(surf).border(1, brd)
                                        .w(Sizing::Grow(1.0)).children(|ui| {
                                            ui.text(title).text_size(11.0).muted();
                                            ui.text(value).text_sm().font_semibold();
                                        });
                                }
                            });

                            // ── 圣遗物评分卡（3 列）─────────────────
                            if d.relics.is_empty() {
                                ui.text("未穿戴圣遗物或未公开圣遗物数据").text_sm().muted();
                            } else {
                                ui.grid(300.0).w_fill().gap(10).items_start().children(|ui| {
                                    for r in &d.relics {
                                        let subs: Vec<(String, String)> = r
                                            .sub_stats
                                            .iter()
                                            .map(|s| (s.name.clone(), s.value.clone()))
                                            .collect();
                                        let score = score_with_weights(&subs, &cfg);
                                        let brd = ui.theme().border;
                                        let surf = ui.theme().surface;
                                        ui.column().w_fill().p(10).gap(6).rounded(8).bg(surf).border(1, brd).children(|ui| {
                                            ui.row().w_fill().justify_between().items_center().children(|ui| {
                                                ui.column().gap(1).children(|ui| {
                                                    ui.text(&r.name).font_semibold().truncate();
                                                    ui.text(&d.relic_set_name).text_size(11.0).muted();
                                                });
                                                ui.text(format_args!("{score:.1} 分"))
                                                    .text_sm()
                                                    .font_semibold()
                                                    .text_color(Color::hex(0xd97706));
                                            });
                                            ui.separator();
                                            ui.row().w_fill().justify_between().children(|ui| {
                                                ui.text(&r.main_prop_name).text_sm().font_medium();
                                                ui.text(&r.main_prop_value).text_sm().font_semibold();
                                            });
                                            for s in &r.sub_stats {
                                                ui.row().w_fill().justify_between().children(|ui| {
                                                    ui.text(&s.name).text_sm().muted();
                                                    ui.text(&s.value).text_sm();
                                                });
                                            }
                                            ui.text(format_args!("强化等级 +{}", r.level)).text_size(11.0).muted();
                                        });
                                    }
                                });
                            }
                        });
                    }
                }
            });
        });

        // ── 对话框：圣遗物评分工具 ─────────────────────────────────
        if ui.is_dialog_open("char-score-tool") {
            let mut close = false;
            ui.dialog("char-score-tool").title("圣遗物评分工具").children(|ui| {
                // 跟随对话框面板内容宽度，避免 640 固定列在 512 面板内被横向裁掉
                ui.column().w_fill().min_w(0).gap(10).children(|ui| {
                    ui.flow().w_fill().items_center().gap(8).children(|ui| {
                        ui.text("评分权重预设").text_sm().muted();
                        ui.select(&mut self.reliquary_score_preset, &[
                            (0usize, "默认权重（攻充精 0.2）"),
                            (1, "纯双爆权重"),
                            (2, "生命倍率（生命 0.6 / 充能 0.4）"),
                            (3, "精通流（精通 1.0）"),
                            (4, "防御倍率（防御 0.6）"),
                        ]).w(240);
                    });
                    let cfg = active_score_config(self.reliquary_score_preset);
                    ui.text("输入最多 4 条副词条，格式：属性名 + 空格 + 数值（如 “暴击率 3.9%” 或 “元素精通 19”）。")
                        .text_sm().muted().w_fill();
                    for (idx, slot) in self.custom_score_subs.iter_mut().enumerate() {
                        ui.row().w_fill().gap(8).items_center().children(|ui| {
                            ui.text(format_args!("#{}", idx + 1)).text_sm().muted().w(24);
                            ui.text_input(slot).placeholder("例如：暴击伤害 7.8%").w_fill().clearable();
                        });
                    }
                    let pairs: Vec<(String, String)> = self.custom_score_subs.iter().filter_map(|s| parse_sub_line(s)).collect();
                    let total = score_with_weights(&pairs, &cfg);
                    let rank = score_rank(total);
                    ui.flow().w_fill().justify_between().items_center().gap(6).mt(4).children(|ui| {
                        ui.text(format_args!("加权综合得分：{total:.2}（{rank}）")).font_semibold();
                        ui.text("暴击率 × 2.0 ｜ 暴击伤害 × 1.0 ｜ 攻击/生命/防御% × 1.33 ｜ 精通 × 0.33 ｜ 充能 × 1.1979")
                            .text_size(11.0).muted();
                    });
                    ui.row().w_fill().justify_end().children(|ui| {
                        if ui.button("关闭").outline().clicked() {
                            close = true;
                        }
                    });
                });
            });
            if close || ui.dialog_dismissed("char-score-tool") {
                ui.close_dialog("char-score-tool");
            }
        }

        if demo_clicked {
            self.bridge.start_fetch_demo_characters(ui.waker());
        }
        if fetch_clicked {
            if !self.offline_blocked(ui) {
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

    fn current_char_detail(&self) -> Option<crate::account::CharacterDetail> {
        self.char_details
            .get(self.selected_char_index)
            .cloned()
            .or_else(|| self.char_details.first().cloned())
    }

    fn char_total_score(
        &self,
        d: &crate::account::CharacterDetail,
        cfg: &ReliquaryScoreConfig,
    ) -> f64 {
        d.relics
            .iter()
            .map(|r| {
                let subs: Vec<(String, String)> = r
                    .sub_stats
                    .iter()
                    .map(|s| (s.name.clone(), s.value.clone()))
                    .collect();
                score_with_weights(&subs, cfg)
            })
            .sum()
    }
}
