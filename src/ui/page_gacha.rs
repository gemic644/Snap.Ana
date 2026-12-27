//! 祈愿记录页（原版 2.0.2.0 页面布局复刻）：
//! 顶栏 UID 下拉 + 标签「总览 / 历史 / 角色 / 武器 / 计时 / 全球祈愿统计」+ 刷新 / 颂愿 / 演示数据 / …；
//! 在线抓取默认通过当前登录账号（SToken → genAuthKey）直接获取授权，失败时回退游戏缓存，
//! 手动链接输入仅作为可选回退；总览为三列卡池汇总卡；历史为卡池列表 + 物品网格；
//! 角色/武器为分组物品网格；计时为四列「距离上次 UP 已有 N 天」；全球祈愿统计为未接入状态。

use std::collections::HashMap;

use cpui::{Color, FileDialog, Font, IconName, Sizing, Ui};

use super::page_home::fmt_f1;
use super::{scroll_gutter, GachaTab, HutaoApp};
use crate::gacha::GachaQuery;
use crate::metadata::MetadataStore;
use crate::models::{GachaItem, Quality, QUERY_TYPES};

fn item_icon_url(item_id: u32, name: &str) -> String {
    let meta = MetadataStore::get();
    if let Some(a) = meta.avatar_by_id(item_id) {
        if let Some(url) = meta.avatar_icon_url(item_id) {
            if !url.is_empty() {
                return url;
            }
        }
        if !a.icon_url.is_empty() {
            return a.icon_url.clone();
        }
    }
    if let Some(w) = meta.weapon_by_id(item_id) {
        return w.icon_url();
    }
    // 历史数据 / 导入数据 / 演示数据的 item_id 可能为 0 或缺失，退回按名称匹配元数据
    if let Some(a) = meta.avatar_by_name(name) {
        if let Some(url) = meta.avatar_icon_url(a.id) {
            if !url.is_empty() {
                return url;
            }
        }
        if !a.icon_url.is_empty() {
            return a.icon_url.clone();
        }
    }
    if let Some(w) = meta.weapon_by_name(name) {
        return w.icon_url();
    }
    String::new()
}

fn is_character(it: &GachaItem) -> bool {
    !it.is_weapon()
}

/// 顶栏「导入 / 导出」操作能否在当前宽度下与 UID 下拉、标签栏等排在同一行；
/// 放得下就直接平铺按钮，放不下才折叠进「…」菜单。
fn toolbar_actions_fit(ui: &mut Ui<'_>) -> bool {
    let available = ui.available_width();
    let t = ui.theme();
    let fonts = ui.font_system();
    let small_px = t.spacing * 1.25;
    let small_font = Font::ui(t.font_size_sm);
    let text_w = |label: &str, font: Font| fonts.measure(font, label).ceil();
    let plain_btn = |label: &str| text_w(label, small_font) + small_px * 2.0;
    let icon_size = t.font_size_sm + 2.0;
    let icon_gap = t.spacing * 0.75;
    let icon_btn = |label: &str| plain_btn(label) + icon_size + icon_gap;
    let tab_font = Font::ui(t.font_size);
    let tab_px = t.spacing * 1.5;
    let tabs = ["总览", "历史", "角色", "武器", "计时", "全球祈愿统计"]
        .iter()
        .map(|label| text_w(label, tab_font) + tab_px * 2.0)
        .sum::<f32>()
        + 4.0 * 5.0;
    let actions = ["导入 UIGF", "导出 UIGF v4", "导出 CSV"]
        .iter()
        .map(|label| plain_btn(label))
        .sum::<f32>()
        + 10.0 * 2.0;
    // 元素：UID 下拉(160) + 标签栏 + 刷新 + 颂愿 + 3 个操作按钮，共 6 个 10px 间隙
    let needed = 160.0 + tabs + icon_btn("刷新") + icon_btn("颂愿") + actions + 10.0 * 6.0;
    needed <= available
}

impl HutaoApp {
    pub fn render_gacha(&mut self, ui: &mut Ui<'_>) {
        let mut do_import_dialog = false;
        let mut do_export_dialog = false;
        let mut do_csv_dialog = false;
        let mut do_extract_url = false;
        let mut do_start_fetch: Option<bool> = None; // Some(lazy)
        let mut do_cancel_fetch = false;

        // 处理文件对话框返回
        if let Some(paths) = ui.file_dialog_result("uigf-import") {
            if let Some(p) = paths.first().cloned() {
                // 必须写入当前 App 正在使用的数据库（而非硬编码默认路径，否则 --demo 或自定义数据目录下导入后列表为空）
                let db_path = self.db.path.clone();
                self.bridge.start_uigf_import(ui.waker(), p, db_path);
                ui.toast("正在后台导入 UIGF 文件...").primary();
            }
        }
        if let Some(paths) = ui.file_dialog_result("uigf-export") {
            if let Some(p) = paths.first().cloned() {
                let items = self.items.clone();
                self.bridge.start_uigf_export(ui.waker(), items, p, false);
            }
        }
        if let Some(paths) = ui.file_dialog_result("csv-export") {
            if let Some(p) = paths.first().cloned() {
                let items = self.items.clone();
                self.bridge.start_uigf_export(ui.waker(), items, p, true);
            }
        }

        scroll_gutter(ui).fill().p(16).gap(12).children(|ui| {
            // ── 顶栏：UID 下拉 + 标签 + 刷新 / 颂愿 / 导入导出（窄屏收进「…」）────
            ui.card().w_fill().children(|ui| {
                let actions_expanded = toolbar_actions_fit(ui);
                ui.flow().w_fill().items_center().gap(10).children(|ui| {
                    let mut options: Vec<(Option<String>, String)> =
                        vec![(None, "全部 UID".to_string())];
                    for a in &self.archives {
                        options.push((Some(a.uid.clone()), a.uid.clone()));
                    }
                    if options.len() == 1 && !self.settings.uid_input.trim().is_empty() {
                        let u = self.settings.uid_input.trim().to_string();
                        options.push((Some(u.clone()), u));
                    }
                    let cur = self.uid_filter.clone();
                    if ui.select(&mut self.uid_filter, &options).w(160).changed()
                        && self.uid_filter != cur
                    {
                        self.reload_archives_and_items();
                    }
                    ui.tabs(
                        &mut self.gacha_tab,
                        &[
                            (GachaTab::Overview, "总览"),
                            (GachaTab::History, "历史"),
                            (GachaTab::Characters, "角色"),
                            (GachaTab::Weapons, "武器"),
                            (GachaTab::Timer, "计时"),
                            (GachaTab::Global, "全球祈愿统计"),
                        ],
                    )
                    .line();
                    if ui
                        .button("刷新")
                        .outline()
                        .small()
                        .icon(IconName::Refresh)
                        .tooltip("展开 / 收起在线抓取面板")
                        .clicked()
                    {
                        self.gacha_fetch_open = !self.gacha_fetch_open;
                    }
                    if ui
                        .button("颂愿")
                        .outline()
                        .small()
                        .icon(IconName::Star)
                        .clicked()
                    {
                        ui.toast("颂愿（千星奇域）记录同步当前版本未接入").warning();
                    }
                    if actions_expanded {
                        if ui.button("导入 UIGF").outline().small().clicked() {
                            do_import_dialog = true;
                        }
                        if ui.button("导出 UIGF v4").outline().small().clicked() {
                            do_export_dialog = true;
                        }
                        if ui.button("导出 CSV").outline().small().clicked() {
                            do_csv_dialog = true;
                        }
                    } else {
                        let more = ui
                            .button("…")
                            .outline()
                            .small()
                            .tooltip("更多操作")
                            .response();
                        // 弹出菜单的开闭完全由 CPUI popover 自身状态管理（点击触发器自动开关、点击外部/Esc 自动关闭），
                        // 不再叠加手动维护的 gacha_menu_open 布尔值，避免双状态失步导致「第一次点击菜单没反应」。
                        ui.popover(&more).children(|ui| {
                            if ui.menu_item("导入 UIGF").clicked() {
                                do_import_dialog = true;
                                ui.close_popover();
                            }
                            if ui.menu_item("导出 UIGF v4").clicked() {
                                do_export_dialog = true;
                                ui.close_popover();
                            }
                            if ui.menu_item("导出 CSV").clicked() {
                                do_csv_dialog = true;
                                ui.close_popover();
                            }
                        });
                    }
                });
            });

            // ── 在线抓取面板（点击「刷新」或「展开」展开）──────────
            if self.gacha_fetch_open {
                let border_c = ui.theme().border;
                ui.card().w_fill().children(|ui| {
                    ui.column().w_fill().p(4).gap(10).children(|ui| {
                        ui.row().w_fill().items_center().gap(8).children(|ui| {
                            ui.text("在线抓取祈愿记录").font_semibold();
                            ui.text("默认通过当前登录账号直接拉取，无需粘贴链接")
                                .text_sm()
                                .muted();
                            ui.spacer();
                            if ui.button("收起").ghost().small().clicked() {
                                self.gacha_fetch_open = false;
                            }
                        });
                        ui.row()
                            .w_fill()
                            .justify_between()
                            .items_center()
                            .children(|ui| {
                                ui.row().gap(10).items_center().children(|ui| {
                                    let type_opts: Vec<(usize, String)> =
                                        std::iter::once((0usize, "全部 5 类卡池".to_string()))
                                            .chain(QUERY_TYPES.iter().enumerate().map(|(i, &c)| {
                                                (
                                                    i + 1,
                                                    crate::models::GachaType::from_code(c)
                                                        .map(|t| t.label())
                                                        .unwrap_or("")
                                                        .to_string(),
                                                )
                                            }))
                                            .collect();
                                    ui.select(&mut self.fetch_type_choice, &type_opts)
                                        .w(190)
                                        .disabled(self.fetch_in_flight);
                                    if ui
                                        .button("增量更新")
                                        .primary()
                                        .disabled(self.fetch_in_flight)
                                        .icon(IconName::Refresh)
                                        .clicked()
                                    {
                                        do_start_fetch = Some(true);
                                    }
                                    if ui
                                        .button("全量重新拉取")
                                        .outline()
                                        .disabled(self.fetch_in_flight)
                                        .clicked()
                                    {
                                        do_start_fetch = Some(false);
                                    }
                                    if self.fetch_in_flight && ui.button("取消").danger().clicked()
                                    {
                                        do_cancel_fetch = true;
                                    }
                                });
                                ui.text("速度限制约 1s/页，保护账号安全").text_sm().muted();
                            });
                        ui.row().w_fill().gap(8).items_center().children(|ui| {
                            ui.text("手动链接").text_sm().muted();
                            ui.text_input(&mut self.gacha_url_input)
                                .placeholder(
                                    "可选：粘贴祈愿历史记录 URL（留空则自动使用当前账号直接拉取）",
                                )
                                .w_fill()
                                .mono()
                                .disabled(self.fetch_in_flight);
                            if ui
                                .button("从游戏缓存提取")
                                .outline()
                                .disabled(self.fetch_in_flight)
                                .clicked()
                            {
                                do_extract_url = true;
                            }
                            if ui
                                .button("粘贴剪贴板")
                                .ghost()
                                .disabled(self.fetch_in_flight)
                                .clicked()
                            {
                                if let Some(text) = ui.clipboard_text() {
                                    self.gacha_url_input = text;
                                }
                            }
                        });
                        if let Some(p) = &self.fetch_progress {
                            ui.row().w_fill().gap(8).items_center().children(|ui| {
                                super::assets::loading_spinner(ui, 18.0);
                                ui.text(&p.message).text_sm();
                            });
                            let pct = ((p.total_new_items % 200) as f64) / 200.0;
                            ui.progress(pct.max(0.05)).w_fill();
                        }
                        let _ = border_c;
                    });
                });
            } else {
                // 收起后保留折叠条，避免面板彻底消失后找不到重新展开的入口
                ui.card().w_fill().children(|ui| {
                    ui.row().w_fill().items_center().gap(8).children(|ui| {
                        ui.text("在线抓取祈愿记录").font_semibold();
                        ui.text("已收起").text_sm().muted();
                        ui.spacer();
                        if ui.button("展开").ghost().small().clicked() {
                            self.gacha_fetch_open = true;
                        }
                    });
                });
            }

            // ── 标签内容 ──────────────────────────────────────────
            match self.gacha_tab {
                GachaTab::Overview => self.render_gacha_overview(ui),
                GachaTab::History => self.render_gacha_history(ui),
                GachaTab::Characters => self.render_gacha_characters(ui),
                GachaTab::Weapons => self.render_gacha_weapons(ui),
                GachaTab::Timer => self.render_gacha_timer(ui),
                GachaTab::Global => self.render_gacha_global(ui),
            }
        });

        // 文件对话框触发
        if do_import_dialog {
            ui.show_file_dialog(
                "uigf-import",
                FileDialog::open_file()
                    .filter("UIGF JSON", &["json"])
                    .title("选择 UIGF 格式祈愿记录 JSON"),
            );
        }
        if do_export_dialog {
            if self.items.is_empty() {
                ui.toast("当前没有可导出的记录").warning();
            } else {
                ui.show_file_dialog(
                    "uigf-export",
                    FileDialog::save_file()
                        .file_name("uigf_export.json")
                        .filter("JSON", &["json"])
                        .title("导出 UIGF v4 文件"),
                );
            }
        }
        if do_csv_dialog {
            if self.items.is_empty() {
                ui.toast("当前没有可导出的记录").warning();
            } else {
                ui.show_file_dialog(
                    "csv-export",
                    FileDialog::save_file()
                        .file_name("gacha_history.csv")
                        .filter("CSV", &["csv"])
                        .title("导出 CSV 表格"),
                );
            }
        }
        if do_extract_url {
            let exe = self.settings.launch.game_exe_path.clone();
            if exe.trim().is_empty() {
                ui.toast("请先在“游戏启动”页设置游戏主程序路径").warning();
            } else {
                self.bridge.start_extract_url(ui.waker(), exe);
                ui.toast("正在扫描游戏 webCaches 缓存...").primary();
            }
        }
        if let Some(lazy) = do_start_fetch {
            self.start_fetch_gacha(ui, lazy);
        }
        if do_cancel_fetch {
            self.cancel.cancel();
            self.fetch_in_flight = false;
            self.fetch_progress = None;
            ui.toast("正在取消抓取...").warning();
        }
    }

    fn start_fetch_gacha(&mut self, ui: &mut Ui<'_>, lazy: bool) {
        if self.offline_blocked(ui) {
            return;
        }
        let only_type = if self.fetch_type_choice == 0 {
            None
        } else {
            QUERY_TYPES.get(self.fetch_type_choice - 1).copied()
        };
        let manual = self.gacha_url_input.trim().to_string();
        if !manual.is_empty() {
            match GachaQuery::parse(&manual) {
                Ok(query) => {
                    self.cancel = crate::background::CancelFlag::default();
                    self.fetch_in_flight = true;
                    self.fetch_progress = None;
                    self.bridge.start_fetch(
                        ui.waker(),
                        query,
                        only_type,
                        lazy,
                        std::sync::Arc::clone(&self.db),
                        self.cancel.clone(),
                    );
                }
                Err(e) => {
                    ui.toast("链接无效")
                        .description(e.to_string())
                        .danger()
                        .duration(std::time::Duration::from_secs(6));
                }
            }
            return;
        }

        let account = if self.settings.cookie.trim().is_empty() {
            None
        } else {
            self.build_hoyolab_account().ok()
        };
        let exe = self.settings.launch.game_exe_path.trim();
        let exe_path = if exe.is_empty() {
            None
        } else {
            Some(std::path::PathBuf::from(exe))
        };
        if account.is_none() && exe_path.is_none() {
            ui.toast("无法直接拉取祈愿记录")
                .description(
                    "请先登录账号，或在“游戏启动”页设置游戏路径后重试；也可以粘贴祈愿链接。",
                )
                .warning()
                .duration(std::time::Duration::from_secs(8));
            return;
        }
        self.cancel = crate::background::CancelFlag::default();
        self.fetch_in_flight = true;
        self.fetch_progress = Some(crate::gacha::FetchProgress {
            message: "正在通过当前账号获取祈愿记录授权...".into(),
            ..Default::default()
        });
        self.bridge.start_fetch_auto(
            ui.waker(),
            account,
            exe_path,
            only_type,
            lazy,
            std::sync::Arc::clone(&self.db),
            self.cancel.clone(),
        );
    }

    // ── 总览：三列卡池汇总卡 ──────────────────────────────────────
    fn render_gacha_overview(&mut self, ui: &mut Ui<'_>) {
        if self.items.is_empty() {
            ui.card().w_fill().children(|ui| {
                ui.column()
                    .w_fill()
                    .items_center()
                    .gap(10)
                    .py(24)
                    .children(|ui| {
                        let muted = ui.theme().muted_foreground;
                        ui.icon(IconName::Star).size(56).text_color(muted);
                        ui.text("当前筛选范围暂无祈愿记录").font_semibold();
                        ui.text(
                            "点击右上角「…」导入 UIGF 文件或载入演示数据，点击「刷新」可在线抓取。",
                        )
                        .text_sm()
                        .muted();
                    });
            });
            return;
        }

        let summaries = self.summaries.clone();
        ui.grid(360.0)
            .w_fill()
            .gap(12)
            .items_start()
            .children(|ui| {
                for s in &summaries {
                    if s.total_pulls == 0 && !matches!(s.query_type, 301 | 302 | 200) {
                        continue;
                    }
                    let border_c = ui.theme().border;
                    let surf = ui.theme().surface;
                    let muted_bg = ui.theme().muted;
                    let stat_mode = self
                        .gacha_stat_mode
                        .get(&s.query_type)
                        .copied()
                        .unwrap_or(0);
                    ui.column()
                        .w_fill()
                        .p(12)
                        .gap(8)
                        .rounded(8)
                        .bg(surf)
                        .border(1, border_c)
                        .children(|ui| {
                            // 标题行
                            ui.row().w_fill().items_center().gap(6).children(|ui| {
                                ui.text(s.name).font_semibold();
                                if s.query_type == 301 {
                                    ui.icon(IconName::Star)
                                        .size(14)
                                        .text_color(Color::hex(0xf59e0b));
                                }
                                ui.spacer();
                                ui.text(format_args!("{} 抽", s.total_pulls))
                                    .text_sm()
                                    .muted();
                            });
                            // 大数字
                            ui.row().items_baseline().gap(4).children(|ui| {
                                ui.text(format_args!("{}", s.total_pulls))
                                    .text_size(32.0)
                                    .font_bold();
                                ui.text("抽").text_sm().muted();
                            });
                            // 距上个五星 / 四星
                            ui.row().w_fill().gap(8).children(|ui| {
                                let c5 = Color::hex(0xea580c);
                                let c4 = Color::hex(0x7c3aed);
                                ui.container(cpui::Style::row().p(6).rounded(6).bg(c5.alpha(0.12)))
                                    .children(|ui| {
                                        ui.text("距上个五星").text_sm().text_color(c5);
                                        ui.spacer();
                                        ui.text(format_args!("{}", s.pity_five))
                                            .text_sm()
                                            .font_semibold()
                                            .text_color(c5);
                                    });
                                ui.container(cpui::Style::row().p(6).rounded(6).bg(c4.alpha(0.12)))
                                    .children(|ui| {
                                        ui.text("距上个四星").text_sm().text_color(c4);
                                        ui.spacer();
                                        ui.text(format_args!("{}", s.pity_four))
                                            .text_sm()
                                            .font_semibold()
                                            .text_color(c4);
                                    });
                            });
                            ui.text(format_args!("{} - {}", s.from_label, s.to_label))
                                .text_size(11.0)
                                .muted();
                            // 统计 / 比例 切换
                            ui.row().w_fill().gap(6).children(|ui| {
                                let b0 = ui.button("统计").small();
                                if (if stat_mode == 0 {
                                    b0.primary()
                                } else {
                                    b0.outline()
                                })
                                .clicked()
                                {
                                    self.gacha_stat_mode.insert(s.query_type, 0);
                                }
                                let b1 = ui.button("比例").small();
                                if (if stat_mode == 1 {
                                    b1.primary()
                                } else {
                                    b1.outline()
                                })
                                .clicked()
                                {
                                    self.gacha_stat_mode.insert(s.query_type, 1);
                                }
                            });
                            // 统计格
                            if stat_mode == 0 {
                                ui.grid(110.0).w_fill().gap(6).children(|ui| {
                                    for (label, val) in [
                                        ("五星平均抽数", format!("{} 抽", fmt_f1(s.avg_five_pull))),
                                        (
                                            "UP 平均抽数",
                                            format!("{} 抽", fmt_f1(s.avg_up_five_pull)),
                                        ),
                                        ("最非", format!("{} 抽", s.max_five_pull)),
                                        ("最欧", format!("{} 抽", s.min_five_pull)),
                                    ] {
                                        ui.column().p(6).gap(2).rounded(6).bg(muted_bg).children(
                                            |ui| {
                                                ui.text(label).text_size(11.0).muted();
                                                ui.text(val).text_sm().font_semibold();
                                            },
                                        );
                                    }
                                });
                            } else {
                                ui.grid(110.0).w_fill().gap(6).children(|ui| {
                                    for (label, val) in [
                                        ("五星概率", format!("{:.2}%", s.five_percent)),
                                        ("四星概率", format!("{:.2}%", s.four_percent)),
                                        ("三星概率", format!("{:.2}%", s.three_percent)),
                                        ("UP 占比", format!("{:.1}%", s.up_percent)),
                                    ] {
                                        ui.column().p(6).gap(2).rounded(6).bg(muted_bg).children(
                                            |ui| {
                                                ui.text(label).text_size(11.0).muted();
                                                ui.text(val).text_sm().font_semibold();
                                            },
                                        );
                                    }
                                });
                            }
                            // 五星物品网格
                            if !s.five_stars.is_empty() {
                                ui.flow().w_fill().gap_x(6).gap_y(6).children(|ui| {
                                    for rec in s.five_stars.iter().rev().take(24) {
                                        ui.column().w(46).gap(2).items_center().children(|ui| {
                                            let url = item_icon_url(rec.item_id, &rec.name);
                                            let muted = ui.theme().muted;
                                            ui.column()
                                                .w(42)
                                                .h(42)
                                                .center()
                                                .rounded(6)
                                                .bg(muted)
                                                .children(|ui| {
                                                    if let Some(bmp) =
                                                        crate::ui::load_icon_cached(ui, &url)
                                                    {
                                                        ui.image(&bmp).size(40.0, 40.0);
                                                    } else {
                                                        ui.text(
                                                            rec.name
                                                                .chars()
                                                                .next()
                                                                .unwrap_or('?')
                                                                .to_string(),
                                                        )
                                                        .text_sm();
                                                    }
                                                });
                                            ui.text(format_args!("{}", rec.pull))
                                                .text_size(10.0)
                                                .muted();
                                        });
                                    }
                                });
                            }
                        });
                }
            });
    }

    // ── 历史：卡池列表 + 物品网格 ─────────────────────────────────
    fn render_gacha_history(&mut self, ui: &mut Ui<'_>) {
        let summaries = self.summaries.clone();
        let pools: Vec<_> = summaries
            .iter()
            .enumerate()
            .filter(|(_, s)| s.total_pulls > 0)
            .collect();
        if pools.is_empty() {
            ui.card().w_fill().children(|ui| {
                ui.empty("暂无历史祈愿记录").icon(IconName::History);
            });
            return;
        }
        if self.selected_summary >= summaries.len() {
            self.selected_summary = 0;
        }
        let selected = &summaries[self.selected_summary.min(summaries.len() - 1)];

        ui.row().w_fill().gap(12).items_start().children(|ui| {
            // 左侧卡池列表
            ui.column().w(320).gap(4).children(|ui| {
                for (idx, s) in &pools {
                    let is_sel = *idx == self.selected_summary;
                    let bg = if is_sel {
                        ui.theme().muted
                    } else {
                        ui.theme().surface
                    };
                    let accent_c = ui.theme().accent;
                    let (_, resp) = ui
                        .container(
                            cpui::Style::column()
                                .w_fill()
                                .p(10)
                                .gap(4)
                                .rounded(6)
                                .bg(bg),
                        )
                        .children_with_response(|ui| {
                            ui.row().w_fill().items_center().children(|ui| {
                                if is_sel {
                                    ui.text("▍").text_sm().text_color(accent_c);
                                }
                                ui.text(s.name).text_sm().font_semibold();
                                ui.spacer();
                                ui.text(format_args!("{} 抽", s.total_pulls))
                                    .text_sm()
                                    .muted();
                            });
                            ui.text(format_args!("{} - {}", s.from_label, s.to_label))
                                .text_size(11.0)
                                .muted();
                        });
                    if resp.clicked() {
                        self.selected_summary = *idx;
                    }
                }
            });

            // 右侧选中卡池的五星 / 四星物品网格
            ui.column().w(Sizing::Grow(1.0)).min_w(0).children(|ui| {
                ui.card().w_fill().children(|ui| {
                    ui.text(format!("{} · {} 抽", selected.name, selected.total_pulls))
                        .font_semibold();
                    ui.text(format!("{} - {}", selected.from_label, selected.to_label))
                        .text_sm()
                        .muted();
                    for (label, quality) in [("五星", Quality::Five), ("四星", Quality::Four)] {
                        let mut counts: Vec<(u32, String, i64)> = Vec::new();
                        let mut map: HashMap<u32, (String, i64)> = HashMap::new();
                        for it in self.items.iter().filter(|it| {
                            it.query_type == selected.query_type && it.quality == quality
                        }) {
                            let e = map.entry(it.item_id).or_insert((it.name.clone(), 0));
                            e.1 += 1;
                        }
                        counts.extend(map.into_iter().map(|(id, (name, n))| (id, name, n)));
                        counts.sort_by(|a, b| b.2.cmp(&a.2));
                        ui.text(label).font_semibold().mt(8);
                        if counts.is_empty() {
                            ui.text("暂无记录").text_sm().muted();
                        } else {
                            ui.flow().w_fill().gap_x(6).gap_y(6).mt(4).children(|ui| {
                                for (id, name, n) in counts {
                                    ui.column().w(52).gap(2).items_center().children(|ui| {
                                        let url = item_icon_url(id, &name);
                                        let muted = ui.theme().muted;
                                        ui.column()
                                            .w(46)
                                            .h(46)
                                            .center()
                                            .rounded(6)
                                            .bg(muted)
                                            .children(|ui| {
                                                if let Some(bmp) =
                                                    crate::ui::load_icon_cached(ui, &url)
                                                {
                                                    ui.image(&bmp).size(44.0, 44.0);
                                                } else {
                                                    ui.text(
                                                        name.chars()
                                                            .next()
                                                            .unwrap_or('?')
                                                            .to_string(),
                                                    )
                                                    .text_sm();
                                                }
                                            });
                                        ui.text(format_args!("{n}")).text_size(10.0).muted();
                                    });
                                }
                            });
                        }
                    }
                });
            });
        });
    }

    fn render_gacha_item_groups(&mut self, ui: &mut Ui<'_>, character: bool) {
        if self.items.is_empty() {
            ui.card().w_fill().children(|ui| {
                ui.empty("暂无祈愿记录").icon(IconName::Star);
            });
            return;
        }
        let groups: [(Quality, &str); 3] = if character {
            [
                (Quality::Five, "五星"),
                (Quality::Four, "四星"),
                (Quality::Unknown, ""),
            ]
        } else {
            [
                (Quality::Five, "五星"),
                (Quality::Four, "四星"),
                (Quality::Three, "三星"),
            ]
        };
        for (quality, label) in groups {
            if label.is_empty() {
                continue;
            }
            let mut map: HashMap<u32, (String, i64)> = HashMap::new();
            for it in self
                .items
                .iter()
                .filter(|it| is_character(it) == character && it.quality == quality)
            {
                let e = map.entry(it.item_id).or_insert((it.name.clone(), 0));
                e.1 += 1;
            }
            if map.is_empty() {
                continue;
            }
            let mut rows: Vec<(u32, String, i64)> = map
                .into_iter()
                .map(|(id, (name, n))| (id, name, n))
                .collect();
            rows.sort_by(|a, b| b.2.cmp(&a.2));
            ui.card().w_fill().children(|ui| {
                ui.text(label).font_semibold();
                ui.flow().w_fill().gap_x(8).gap_y(8).mt(6).children(|ui| {
                    for (id, name, n) in rows {
                        ui.column().w(64).gap(3).items_center().children(|ui| {
                            let url = item_icon_url(id, &name);
                            let muted = ui.theme().muted;
                            ui.column()
                                .w(56)
                                .h(56)
                                .center()
                                .rounded(8)
                                .bg(muted)
                                .children(|ui| {
                                    if let Some(bmp) = crate::ui::load_icon_cached(ui, &url) {
                                        ui.image(&bmp).size(52.0, 52.0);
                                    } else {
                                        ui.text(name.chars().next().unwrap_or('?').to_string())
                                            .text_sm();
                                    }
                                });
                            ui.text(format_args!("{n}")).text_size(11.0).muted();
                        });
                    }
                });
            });
        }
    }

    fn render_gacha_characters(&mut self, ui: &mut Ui<'_>) {
        self.render_gacha_item_groups(ui, true);
    }

    fn render_gacha_weapons(&mut self, ui: &mut Ui<'_>) {
        self.render_gacha_item_groups(ui, false);
    }

    // ── 计时：四列「距离上次 UP 已有 N 天」────────────────────────
    fn render_gacha_timer(&mut self, ui: &mut Ui<'_>) {
        if self.items.is_empty() {
            ui.card().w_fill().children(|ui| {
                ui.empty("暂无祈愿记录").icon(IconName::Clock);
            });
            return;
        }
        // 收集每个物品的最后一次出现时间
        let mut last: HashMap<u32, (String, bool, Quality, chrono::DateTime<chrono::Utc>)> =
            HashMap::new();
        for it in &self.items {
            if it.quality != Quality::Five && it.quality != Quality::Four {
                continue;
            }
            let t = it.time.with_timezone(&chrono::Utc);
            let e = last.entry(it.item_id).or_insert((
                it.name.clone(),
                is_character(it),
                it.quality,
                t,
            ));
            if t > e.3 {
                e.3 = t;
            }
        }
        let now = chrono::Utc::now();
        let columns: [(&str, bool, Quality); 4] = [
            ("五星角色", true, Quality::Five),
            ("四星角色", true, Quality::Four),
            ("五星武器", false, Quality::Five),
            ("四星武器", false, Quality::Four),
        ];
        ui.grid(340.0)
            .w_fill()
            .gap(12)
            .items_start()
            .children(|ui| {
                for (title, character, quality) in columns {
                    let mut rows: Vec<(u32, String, i64, String)> = last
                        .iter()
                        .filter(|(_, (_, ch, q, _))| *ch == character && *q == quality)
                        .map(|(id, (name, _, _, t))| {
                            let days = (now - *t).num_days().max(0);
                            (*id, name.clone(), days, t.format("%Y.%m.%d").to_string())
                        })
                        .collect();
                    rows.sort_by(|a, b| b.2.cmp(&a.2));
                    let border_c = ui.theme().border;
                    let surf = ui.theme().surface;
                    ui.column()
                        .w_fill()
                        .p(10)
                        .gap(6)
                        .rounded(8)
                        .bg(surf)
                        .border(1, border_c)
                        .children(|ui| {
                            ui.text(title).font_semibold();
                            if rows.is_empty() {
                                ui.text("暂无记录").text_sm().muted();
                            }
                            for (id, name, days, date) in rows.into_iter().take(15) {
                                let muted = ui.theme().muted;
                                ui.row()
                                    .w_fill()
                                    .items_center()
                                    .gap(8)
                                    .py(3)
                                    .children(|ui| {
                                        let url = item_icon_url(id, &name);
                                        ui.column()
                                            .w(40)
                                            .h(40)
                                            .center()
                                            .rounded(6)
                                            .bg(muted)
                                            .children(|ui| {
                                                if let Some(bmp) =
                                                    crate::ui::load_icon_cached(ui, &url)
                                                {
                                                    ui.image(&bmp).size(38.0, 38.0);
                                                }
                                            });
                                        ui.column().gap(1).w_fill().children(|ui| {
                                            ui.text(&name).text_sm().font_medium().truncate();
                                            ui.text(format_args!("距离上次 UP 已有 {days} 天"))
                                                .text_size(11.0);
                                            ui.text(format_args!("上次 UP 时间: {date}"))
                                                .text_size(11.0)
                                                .muted();
                                        });
                                    });
                            }
                        });
                }
            });
    }

    // ── 全球祈愿统计 ──────────────────────────────────────────────
    fn render_gacha_global(&mut self, ui: &mut Ui<'_>) {
        ui.card().w_fill().children(|ui| {
            ui.column()
                .w_fill()
                .items_center()
                .gap(10)
                .py(48)
                .children(|ui| {
                    let muted = ui.theme().muted_foreground;
                    ui.icon(IconName::Globe).size(56).text_color(muted);
                    ui.text("全球祈愿统计").font_semibold();
                    ui.text("全球统计与武器/角色分布当前版本未接入。")
                        .text_sm()
                        .muted();
                });
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn item_icon_url_resolves_by_id_and_falls_back_to_name() {
        // 正常 item_id：角色 / 武器都走 enka CDN
        assert_eq!(
            item_icon_url(10000046, "胡桃"),
            "https://enka.network/ui/UI_AvatarIcon_Hutao.png"
        );
        assert_eq!(
            item_icon_url(13501, "护摩之杖"),
            "https://enka.network/ui/UI_EquipIcon_Pole_Homa.png"
        );
        // 演示 / 导入 / 历史数据的 item_id 可能为 0，按名称兜底解析图标
        assert_eq!(
            item_icon_url(0, "胡桃"),
            "https://enka.network/ui/UI_AvatarIcon_Hutao.png"
        );
        assert_eq!(
            item_icon_url(0, "护摩之杖"),
            "https://enka.network/ui/UI_EquipIcon_Pole_Homa.png"
        );
        assert_eq!(item_icon_url(0, "不存在的物品"), "");
    }
}
