//! 反馈中心页（原版 2.0.2.0 页面复刻）：
//! 左侧「搜索问题与建议」搜索框 + 空态；右侧「胡桃 2.0.2.0」设备信息卡、「常用链接」、「功能指南」。

use cpui::{IconName, Ui};

use super::{HutaoApp, NavKey};

const FEEDBACK_FAQ: &[(&str, &str)] = &[
    (
        "祈愿 authkey 提示过期（-100/-101）",
        "回到游戏内重新打开一次「祈愿 → 历史记录」页面，再回工具点击“从游戏缓存提取”。",
    ),
    (
        "实时便笺 / 深渊返回 1034",
        "米游社风控验证码拦截。请在浏览器登录米游社，打开个人主页过一次滑块验证码后重试。",
    ),
    (
        "实时便笺提示 Cookie 无效",
        "确认 Cookie 含有 cookie_token_v2（或 cookie_token）与 account_id；建议点击左下角头像使用米游社扫码登录自动获取。",
    ),
    (
        "注入解锁失败 / 权限不足",
        "请在「游戏注入解锁」页点击“以管理员身份重启本工具”；并确认游戏主程序路径指向 YuanShen.exe。",
    ),
    (
        "DLL 长时间未进入运行状态",
        "游戏大版本更新后特征码可能变动，可在设置中关闭注入或等待解锁器适配更新。",
    ),
    (
        "帧率解锁没有生效",
        "确认已开启「启用自定义目标帧率」、目标帧率大于 60，并以管理员身份挂起启动注入游戏。",
    ),
];

const FEATURE_GUIDE: &[(&str, &str)] = &[
    ("公告", "活动公告、游戏公告与前瞻直播兑换码"),
    ("启动游戏", "Unity 启动参数、预设与游戏时长统计"),
    ("祈愿记录", "祈愿历史抓取、统计与 UIGF 互导"),
    ("成就管理", "UIAF 成就档案与完成度统计"),
    ("实时便笺", "原粹树脂、每日委托与洞天宝钱"),
    ("我的角色", "角色面板、武器、圣遗物与评分"),
    ("深境螺旋", "深渊战绩与出场统计"),
    ("幻想真境剧诗", "剧诗轮次与奖章"),
    ("养成计划", "角色/天赋/武器突破材料计算"),
    ("角色资料", "角色图鉴与攻略"),
    ("武器资料", "武器图鉴"),
    ("怪物资料", "怪物抗性与掉落"),
    ("设置", "外观主题、主页卡片与本地数据档案"),
];

fn compute_device_id() -> String {
    use std::hash::{Hash, Hasher};
    let mut base = String::new();
    for var in ["COMPUTERNAME", "USERNAME", "PROCESSOR_IDENTIFIER"] {
        if let Ok(v) = std::env::var(var) {
            base.push_str(&v);
            base.push('|');
        }
    }
    let mut out = String::with_capacity(32);
    for seed in 0u64..4 {
        let mut h = std::collections::hash_map::DefaultHasher::new();
        seed.hash(&mut h);
        base.hash(&mut h);
        let v = h.finish();
        out.push_str(&format!("{:08X}", (v as u32) ^ ((v >> 32) as u32)));
    }
    out
}

fn info_row(ui: &mut Ui<'_>, label: &str, value: &str) {
    ui.row().w_fill().items_center().py(4).children(|ui| {
        ui.text(label).text_sm().muted();
        ui.spacer();
        ui.text(value).text_sm().font_medium();
    });
}

impl HutaoApp {
    pub fn render_feedback(&mut self, ui: &mut Ui<'_>) {
        if self.feedback_device_id.is_empty() {
            self.feedback_device_id = compute_device_id();
        }

        ui.row().w_fill().h_fill().p(16).gap(16).children(|ui| {
            // ── 左列：搜索问题与建议 ───────────────────────────────
            ui.column()
                .w(cpui::Sizing::Grow(1.0))
                .min_w(0)
                .h_fill()
                .gap(12)
                .children(|ui| {
                    ui.text_input(&mut self.feedback_search)
                        .placeholder("搜索问题与建议")
                        .w_fill();
                    let query = self.feedback_search.trim().to_lowercase();
                    let matched: Vec<(&str, &str)> = FEEDBACK_FAQ
                        .iter()
                        .filter(|(t, d)| {
                            query.is_empty()
                                || t.to_lowercase().contains(&query)
                                || d.to_lowercase().contains(&query)
                        })
                        .copied()
                        .collect();
                    if query.is_empty() || matched.is_empty() {
                        let muted = ui.theme().muted_foreground;
                        ui.column()
                            .w_fill()
                            .h_fill()
                            .center()
                            .gap(10)
                            .children(|ui| {
                                ui.icon(IconName::Search).size(56).text_color(muted);
                                ui.text("暂无搜索结果").font_semibold();
                            });
                    } else {
                        ui.scroll().fill().gap(8).children(|ui| {
                            for (title, desc) in matched {
                                ui.card().w_fill().children(|ui| {
                                    ui.text(title).font_semibold();
                                    ui.text(desc).text_sm().muted();
                                });
                            }
                        });
                    }
                });

            // ── 右列：信息卡片 ────────────────────────────────────
            ui.column().w(400).h_fill().min_w(0).children(|ui| {
                ui.scroll().fill().gap(12).children(|ui| {
                    // 胡桃 2.0.2.0 / 设备信息
                    ui.card().w_fill().children(|ui| {
                        let accent = ui.theme().accent;
                        let header = ui
                            .row()
                            .w_fill()
                            .items_center()
                            .gap(10)
                            .children_with_response(|ui| {
                                ui.icon(IconName::Package).size(18).text_color(accent);
                                ui.column().gap(0).children(|ui| {
                                    ui.text("胡桃").font_semibold();
                                    ui.text(format!("v{}", crate::VERSION)).text_sm().muted();
                                });
                                ui.spacer();
                                let muted = ui.theme().muted_foreground;
                                ui.icon(if self.feedback_info_open {
                                    IconName::ChevronUp
                                } else {
                                    IconName::ChevronDown
                                })
                                .size(14)
                                .text_color(muted);
                            })
                            .1;
                        if header.clicked() {
                            self.feedback_info_open = !self.feedback_info_open;
                        }
                        if self.feedback_info_open {
                            ui.separator();
                            ui.row().w_fill().items_center().py(4).children(|ui| {
                                ui.text("设备 ID").text_sm().muted();
                                ui.spacer();
                                ui.text(self.feedback_device_id.clone()).text_sm().mono();
                                if ui
                                    .button("复制")
                                    .ghost()
                                    .small()
                                    .icon(IconName::Copy)
                                    .clicked()
                                {
                                    ui.copy_text(self.feedback_device_id.clone());
                                    ui.toast("已复制设备 ID").success();
                                }
                            });
                            info_row(ui, "设备 IP", "胡桃服务维护中");
                            info_row(ui, "当前代理", "无代理");
                            ui.row().w_fill().items_center().py(4).children(|ui| {
                                ui.column().gap(1).children(|ui| {
                                    ui.text("解除 Loopback 限制").text_sm().muted();
                                });
                                ui.spacer();
                                if ui.button("查看详情").link().small().clicked() {
                                    ui.open_dialog("feedback-loopback");
                                }
                            });
                            info_row(ui, "Webview2 运行时", "未使用（CPUI 纯 CPU 渲染）");
                            ui.separator();
                            if ui.button("运行环境诊断").outline().small().clicked() {
                                self.run_self_diagnostics();
                                ui.toast("诊断完成").success();
                            }
                            if ui.button("导出诊断报告 (.txt)").outline().small().clicked() {
                                self.run_self_diagnostics();
                                self.feedback_export_requested = true;
                            }
                        }
                    });

                    // 常用链接
                    ui.card().w_fill().children(|ui| {
                        ui.text("常用链接").font_semibold();
                        ui.text("与我们密切联系").text_sm().muted();
                        let links: [(&str, &str, &str); 2] = [
                            (
                                "GitHub Issues",
                                "我们总是优先处理 GitHub 上的问题",
                                "https://github.com/gemic644/Snap.Ana/issues",
                            ),
                            ("胡桃服务", "胡桃服务可用性监控", "https://api.snaphtao.org"),
                        ];
                        for (title, desc, url) in links {
                            let row = ui
                                .row()
                                .w_fill()
                                .items_center()
                                .py(6)
                                .children_with_response(|ui| {
                                    ui.column().gap(1).w_fill().children(|ui| {
                                        ui.text(title).text_sm().font_medium();
                                        ui.text(desc).text_sm().muted();
                                    });
                                    let muted = ui.theme().muted_foreground;
                                    ui.icon(IconName::ChevronRight).size(14).text_color(muted);
                                })
                                .1;
                            if row.clicked() {
                                let _ = crate::launcher::open_url(url);
                            }
                        }
                    });

                    // 功能指南
                    ui.card().w_fill().children(|ui| {
                        let header = ui
                            .row()
                            .w_fill()
                            .items_center()
                            .children_with_response(|ui| {
                                let accent = ui.theme().accent;
                                ui.icon(IconName::Bookmark).size(16).text_color(accent);
                                ui.text("功能指南").font_semibold();
                                ui.spacer();
                                let muted = ui.theme().muted_foreground;
                                ui.icon(if self.feedback_guide_open {
                                    IconName::ChevronUp
                                } else {
                                    IconName::ChevronDown
                                })
                                .size(14)
                                .text_color(muted);
                            })
                            .1;
                        if header.clicked() {
                            self.feedback_guide_open = !self.feedback_guide_open;
                        }
                        if self.feedback_guide_open {
                            ui.separator();
                            for (label, desc) in FEATURE_GUIDE {
                                let row = ui
                                    .row()
                                    .w_fill()
                                    .items_center()
                                    .py(5)
                                    .children_with_response(|ui| {
                                        ui.column().gap(1).w_fill().children(|ui| {
                                            ui.text(*label).text_sm().font_medium();
                                            ui.text(*desc).text_sm().muted();
                                        });
                                        let muted = ui.theme().muted_foreground;
                                        ui.icon(IconName::ChevronRight).size(14).text_color(muted);
                                    })
                                    .1;
                                if row.clicked() {
                                    let nav = match *label {
                                        "启动游戏" => Some(NavKey::Launch),
                                        "祈愿记录" => Some(NavKey::Gacha),
                                        "成就管理" => Some(NavKey::Achievements),
                                        "实时便笺" => Some(NavKey::DailyNote),
                                        "我的角色" => Some(NavKey::Avatars),
                                        "深境螺旋" => Some(NavKey::Abyss),
                                        "幻想真境剧诗" => Some(NavKey::RoleCombat),
                                        "养成计划" => Some(NavKey::Cultivation),
                                        "角色资料" => Some(NavKey::WikiAvatar),
                                        "武器资料" => Some(NavKey::WikiWeapon),
                                        "怪物资料" => Some(NavKey::WikiMonster),
                                        "设置" => Some(NavKey::Settings),
                                        "公告" => Some(NavKey::Home),
                                        _ => None,
                                    };
                                    if let Some(k) = nav {
                                        k.apply_to(self);
                                    }
                                }
                            }
                        }
                    });
                });
            });
        });

        // 解除 Loopback 限制确认框
        if ui.is_dialog_open("feedback-loopback") {
            let confirmed = ui
                .alert_dialog("feedback-loopback", "是否解除 Loopback 限制")
                .description("解除限制后需要使用其他工具恢复限制")
                .confirm("确认")
                .confirmed();
            if confirmed {
                ui.close_dialog("feedback-loopback");
                ui.toast("当前版本不提供 Loopback 解除功能").warning();
            } else if ui.dialog_dismissed("feedback-loopback") {
                ui.close_dialog("feedback-loopback");
            }
        }
    }

    pub fn run_self_diagnostics(&mut self) {
        let elevated = crate::injector::is_process_elevated();
        let db_path = crate::storage::default_db_path();
        let local_now = chrono::Local::now().format("%Y-%m-%d %H:%M:%S");
        let game_exe = if self.settings.launch.game_exe_path.is_empty() {
            "未设置".to_string()
        } else {
            self.settings.launch.game_exe_path.clone()
        };
        let game_exists = crate::launcher::resolve_game_executable(
            &self.settings.launch.game_exe_path,
            self.settings.launch.scheme,
        )
        .is_ok();
        let unlocker_dll =
            match crate::injector::resolve_unlocker_dll(&self.unlocker_options.dll_path) {
                Ok(p) => format!("就绪（{}）", p.display()),
                Err(e) => format!("未就绪（{e}）"),
            };
        self.feedback_report = format!(
            "Snap.Ana 诊断报告\n时间: {local_now}\n版本: {}\n管理员权限: {}\n本地数据库: {} (存在: {})\n祈愿记录总数: {}\n游戏路径: {} (有效: {})\n解锁器 DLL: {}\nCookie 是否已填: {} (记住 Cookie: {})\n当前 UID: {}\n系统: Windows x64 / CPUI 0.4 纯 CPU 渲染",
            crate::VERSION,
            if elevated { "是" } else { "否" },
            db_path.display(),
            db_path.exists(),
            self.items.len(),
            game_exe,
            game_exists,
            unlocker_dll,
            !self.settings.cookie.trim().is_empty(),
            self.settings.remember_cookie,
            if self.settings.uid_input.is_empty() { "未设置" } else { &self.settings.uid_input },
        );
    }
}
