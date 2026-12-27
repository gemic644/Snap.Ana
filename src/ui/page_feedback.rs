//! 反馈中心页：常见问题检索与功能导航（对齐 Snap.Ana 当前功能范围）、客户端环境诊断、
//! 一键提交 GitHub Issue（自动携带客户端信息与全部已脱敏运行日志）。

use cpui::{IconName, Ui};

use crate::feedback::{self, FeedbackCategory};
use crate::logger;

use super::{HutaoApp, NavKey};

const REPO_ISSUES: &str = feedback::ISSUES_LIST_URL;

const FEEDBACK_FAQ: &[(&str, &str)] = &[
    (
        "祈愿 authkey 提示过期（-100 / -101）",
        "回到游戏内重新打开一次「祈愿 → 历史记录」页面，再回工具点击「从游戏缓存提取」或「开始抓取」。也可直接在输入框粘贴最新祈愿链接。",
    ),
    (
        "实时便笺 / 深渊 / 危战返回 1034",
        "米游社风控验证码拦截。触发后程序会自动打开浏览器加载本地验证页，完成滑块验证后自动重试原请求；也可在「设置 → 网络 → 无感验证接口」配置自有验证服务。频繁自动刷新间隔过短也容易触发 1034。",
    ),
    (
        "实时便笺提示 Cookie 无效或已过期",
        "确认 Cookie 含有 cookie_token_v2（或 cookie_token）与 account_id。推荐点击左下角头像使用「米游社扫码登录」，自动完成 stoken → cookie_token 兑换。",
    ),
    (
        "扫码登录未获取到完整 Cookie 或二维码过期",
        "若仅拿到 stoken，会提示未获取完整 Cookie：可刷新二维码重扫（确认手机端已点「确认登录」），或切到「手动填写 Cookie」粘贴完整凭据。",
    ),
    (
        "注入解锁失败 / 提示权限不足 / 拒绝访问",
        "注入需要管理员权限。请在「启动游戏 → 注入选项」标签点击「以管理员身份重启」，并确认游戏路径指向 YuanShen.exe 或 GenshinImpact.exe。",
    ),
    (
        "注入成功但帧率解锁或 FOV 没有生效",
        "确认已在「启动游戏 → 注入选项」开启「注入」总开关与「帧率热开关」（目标帧率 > 60）/「调整视野」，并确认游戏内关闭垂直同步；再点击右上角「启动游戏」或底部「挂起启动并注入」。注意千星奇域场景内置防干扰保护会自动恢复部分参数。",
    ),
    (
        "DLL 未进入运行状态 / 特征码扫描失败",
        "游戏大版本更新后内存偏移与特征码可能变化。可在下方「提交反馈」附带日志（日志中已记录具体失败项），或前往 GitHub Releases 查看适配更新。",
    ),
    (
        "成就 / 背包通过 Yae 抓不到数据",
        "本工具内置 Yae 命名管道服务端（\\\\.\\pipe\\YaeAchievementPipe），但游戏内仍需运行兼容的 Yae 抓包组件才会推送数据。不使用抓包时，可直接导入第三方工具导出的 UIAF v1.1 / UIIF v1.0 文件，功能完全一致。",
    ),
    (
        "插件目录中的插件未显示或无法加载",
        "本版插件系统面向原生 Rust 动态库插件（目录内需含 manifest.json / plugin.toml 及对应 .dll，导出 C ABI info/invoke）。依赖 .NET + WinUI 3 的旧式 XAML 插件无法直接加载。",
    ),
    (
        "自动更新失败或便携版更新后位置变化",
        "更新包托管在 GitHub Releases 并强制校验 minisign 签名，网络受限或签名不符会拒绝安装。便携版通过应用内更新后会安装到 %LOCALAPPDATA%\\Snap.Ana 并重启。",
    ),
    (
        "我的角色为空或圣遗物无法评分",
        "请先在米游社「我的 → 角色展柜」中开启公开展示并放入角色，确认左下角已登录对应 UID 的账号后，在「我的角色」页手动点击刷新。评分也可使用页面内「圣遗物评分工具」手动录入。",
    ),
    (
        "本地数据与日志保存在哪里",
        "数据库位于 %LOCALAPPDATA%\\SnapAna\\gacha.sqlite（祈愿、背包、成就、养成计划、设置）；运行日志位于同目录 logs\\ 下（按天滚动，自动脱敏 Cookie 与 token）。可用 UIGF / UIAF / UIIF 导出备份。",
    ),
];

const FEATURE_GUIDE: &[(&str, &str)] = &[
    ("主页与公告", "活动日历、官方公告、每日签到与前瞻直播兑换码"),
    (
        "启动游戏",
        "游戏选项、自定义启动参数、预设存档与游戏时长统计",
    ),
    (
        "注入选项",
        "解锁帧率、FOV、去雾等解锁开关（启动游戏页内标签）",
    ),
    (
        "祈愿记录",
        "祈愿历史抓取、7 卡池统计、软保底预测与 UIGF v4 互导",
    ),
    ("成就管理", "UIAF 多档案、导入导出与 Yae 管道自动捕获"),
    ("实时便笺", "原粹树脂倒计时、每日委托、洞天宝钱与探索派遣"),
    ("我的角色", "角色展柜、圣遗物词条评分与手动评分工具"),
    ("背包物品", "UIIF 库存导入导出，与养成材料缺口联动"),
    ("养成计划", "角色、天赋、武器突破材料计算并扣减库存"),
    ("深境螺旋", "当期/上期深渊星级、上下半阵容与出场率统计"),
    ("幻想真境剧诗", "剧诗轮次、角色登场与奖章记录"),
    ("幽境危战", "幽境危战关卡成绩与挑战记录"),
    ("角色资料", "128 名角色图鉴、养成材料与米游社攻略跳转"),
    ("武器资料", "259 把武器图鉴与突破素材查询"),
    ("怪物资料", "353 种怪物元素抗性与基础属性查询"),
    ("插件管理", "本地原生插件扫描、启用/停用与目录管理"),
    ("设置", "主题与强调色、应用更新、祈愿档案与 Cookie 清理"),
];

fn info_row(ui: &mut Ui<'_>, label: &str, value: &str) {
    ui.row()
        .w_fill()
        .items_center()
        .py(4)
        .gap(8)
        .children(|ui| {
            ui.text(label).text_sm().muted();
            ui.spacer();
            ui.text(value.to_string()).text_sm().font_medium();
        });
}

fn open_folder(path: &std::path::Path) {
    let _ = std::fs::create_dir_all(path);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        let _ = std::process::Command::new("explorer")
            .arg(path)
            .creation_flags(0x0800_0000)
            .spawn();
    }
}

impl HutaoApp {
    pub fn render_feedback(&mut self, ui: &mut Ui<'_>) {
        if self.feedback_device_id.is_empty() {
            self.feedback_device_id = feedback::compute_device_id();
        }

        ui.row().w_fill().h_fill().p(16).gap(16).children(|ui| {
            // ── 左列：提交 Issue + 常见问题检索 ──────────────────────────
            ui.column()
                .w(cpui::Sizing::Grow(1.0))
                .min_w(0)
                .h_fill()
                .children(|ui| {
                    ui.scroll().fill().gap(12).children(|ui| {
                        self.render_issue_composer(ui);

                        ui.column().w_fill().gap(8).pt(4).children(|ui| {
                            ui.row().w_fill().items_center().children(|ui| {
                                ui.text("常见问题排查").font_semibold();
                                ui.spacer();
                                ui.text("遇到报错可先在此搜索原因与解决办法")
                                    .text_sm()
                                    .muted();
                            });
                            ui.text_input(&mut self.feedback_search)
                                .placeholder("搜索问题关键词，如 authkey、1034、注入、Yae…")
                                .w_fill();
                        });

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
                        if matched.is_empty() {
                            let muted = ui.theme().muted_foreground;
                            ui.card().w_fill().children(|ui| {
                                ui.column()
                                    .w_fill()
                                    .items_center()
                                    .py(24)
                                    .gap(8)
                                    .children(|ui| {
                                        ui.icon(IconName::Search).size(36).text_color(muted);
                                        ui.text("未找到匹配的常见问题").font_semibold();
                                        ui.text("可更换关键词，或直接提交 Issue 并附上完整日志。")
                                            .text_sm()
                                            .muted();
                                        if ui.button("清空搜索").outline().small().clicked() {
                                            self.feedback_search.clear();
                                        }
                                    });
                            });
                        } else {
                            ui.text(if query.is_empty() {
                                format!("共 {} 条常见问题", matched.len())
                            } else {
                                format!("找到 {} 条匹配结果", matched.len())
                            })
                            .text_sm()
                            .muted();
                            for (title, desc) in matched {
                                ui.card().w_fill().children(|ui| {
                                    ui.column().w_fill().gap(4).children(|ui| {
                                        ui.text(title).text_sm().font_semibold();
                                        ui.text(desc).text_sm().muted().w_fill();
                                    });
                                });
                            }
                        }
                    });
                });

            // ── 右列：客户端信息与日志、常用链接、功能指南 ───────────────
            ui.column().w(420).h_fill().min_w(0).children(|ui| {
                ui.scroll().fill().gap(12).children(|ui| {
                    self.render_feedback_client_card(ui);
                    self.render_feedback_log_card(ui);
                    self.render_feedback_links_card(ui);
                    self.render_feedback_guide_card(ui);
                });
            });
        });

        self.render_issue_ready_dialog(ui);
    }

    fn render_issue_composer(&mut self, ui: &mut Ui<'_>) {
        ui.card().w_fill().children(|ui| {
            ui.column().w_fill().gap(8).children(|ui| {
                ui.row().w_fill().items_center().gap(8).children(|ui| {
                    let accent = ui.theme().accent;
                    ui.icon(IconName::Bug).size(18).text_color(accent);
                    ui.text("提交问题与建议").font_semibold();
                    ui.spacer();
                    ui.badge("自动附带全部日志 + 客户端信息");
                });
                ui.text(
                    "一键在 GitHub 新建预填 Issue（需 GitHub 账号登录浏览器）。报告会自动脱敏 Cookie、authkey 与 token。",
                )
                .text_sm()
                .muted()
                .w_fill();

                let cat_opts = [
                    (0usize, FeedbackCategory::Bug.label()),
                    (1usize, FeedbackCategory::Feature.label()),
                    (2usize, FeedbackCategory::Question.label()),
                ];
                ui.row().w_fill().items_center().gap(8).children(|ui| {
                    ui.text("类型").text_sm().muted();
                    ui.select(&mut self.feedback_category, &cat_opts).w(220);
                });

                ui.text_input(&mut self.feedback_summary)
                    .placeholder("一句话标题，例如：挂起注入游戏后帧率仍为 60")
                    .w_fill();
                ui.textarea(&mut self.feedback_desc)
                    .placeholder("问题现象与期望行为：发生了什么？期望结果是什么？")
                    .w_fill()
                    .multiline(3);
                ui.textarea(&mut self.feedback_steps)
                    .placeholder("复现步骤（可选）：1. … 2. … 3. …")
                    .w_fill()
                    .multiline(2);

                ui.row().w_fill().items_center().gap(8).children(|ui| {
                    let submit_btn = ui
                        .button("一键提交 Issue")
                        .primary()
                        .icon(IconName::Send);
                    if submit_btn.clicked() {
                        self.submit_feedback_issue(ui);
                    }
                    if ui
                        .button("仅复制完整报告")
                        .outline()
                        .small()
                        .icon(IconName::Copy)
                        .clicked()
                    {
                        self.refresh_feedback_report();
                        let full_md = self.build_full_report_markdown();
                        ui.copy_text(full_md.clone());
                        ui.toast("完整报告（含全部日志与客户端信息）已复制")
                            .description("可直接粘贴到 GitHub Issue、QQ 群或社区反馈")
                            .success();
                    }
                });

                if !self.feedback_submit_hint.is_empty() {
                    ui.text(&self.feedback_submit_hint).text_sm().muted().w_fill();
                }
            });
        });
    }

    fn render_feedback_client_card(&mut self, ui: &mut Ui<'_>) {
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
                        ui.text("Snap.Ana").font_semibold();
                        ui.text(format!("安娜丝塔夏工具箱 · v{}", crate::VERSION))
                            .text_sm()
                            .muted();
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
                if self.feedback_client_info.is_none() {
                    self.feedback_client_info = Some(feedback::collect_client_info(
                        &self.settings,
                        &self.feedback_device_id,
                    ));
                }
                let elevated = crate::injector::is_process_elevated();
                ui.row()
                    .w_fill()
                    .items_center()
                    .py(4)
                    .gap(6)
                    .children(|ui| {
                        ui.text("设备 ID").text_sm().muted();
                        ui.spacer();
                        ui.container(
                            cpui::Style::row()
                                .w(cpui::Sizing::Grow(1.0))
                                .max_w(260)
                                .justify_end(),
                        )
                        .children(|ui| {
                            ui.text(self.feedback_device_id.clone())
                                .text_sm()
                                .mono()
                                .w_fill()
                                .truncate();
                        });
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

                let info = self.feedback_client_info.clone().unwrap_or_else(|| {
                    feedback::collect_client_info(&self.settings, &self.feedback_device_id)
                });
                info_row(ui, "系统", &format!("{} {}", info.os_version, info.os_arch));
                info_row(ui, "CPU 核心", &format!("{} 逻辑核心", info.cpu_cores));
                info_row(ui, "物理内存", &info.memory_summary);
                info_row(ui, "当前代理", &info.proxy);
                info_row(
                    ui,
                    "账号服务器",
                    &feedback::server_region_text(&self.settings.uid_input),
                );
                info_row(
                    ui,
                    "管理员权限",
                    if elevated {
                        "已获取"
                    } else {
                        "普通权限"
                    },
                );
                info_row(ui, "Webview2 运行时", "未使用（CPUI 纯 CPU 渲染）");

                if !elevated {
                    ui.row().w_fill().items_center().py(4).children(|ui| {
                        ui.text("注入解锁需要管理员权限").text_sm().muted();
                        ui.spacer();
                        if ui.button("以管理员身份重启").outline().small().clicked() {
                            let _ = match crate::injector::relaunch_elevated() {
                                Ok(_) => ui.toast("已请求以管理员身份启动新进程").success(),
                                Err(e) => ui
                                    .toast("请求管理员权限失败")
                                    .description(e.to_string())
                                    .danger(),
                            };
                        }
                    });
                }

                ui.separator();
                ui.row().w_fill().gap(8).children(|ui| {
                    if ui.button("运行环境诊断").outline().small().clicked() {
                        self.run_self_diagnostics();
                        ui.toast("诊断完成")
                            .description("诊断报告已生成，可点击导出保存")
                            .success();
                    }
                    if ui.button("导出诊断报告 (.txt)").outline().small().clicked() {
                        self.run_self_diagnostics();
                        self.feedback_export_requested = true;
                    }
                });
            }
        });
    }

    fn render_feedback_log_card(&mut self, ui: &mut Ui<'_>) {
        ui.card().w_fill().children(|ui| {
            ui.row().w_fill().items_center().gap(6).children(|ui| {
                let accent = ui.theme().accent;
                ui.icon(IconName::Terminal).size(16).text_color(accent);
                ui.text("运行日志").font_semibold();
                ui.spacer();
                let (files, bytes, _dir) = logger::log_stats();
                ui.text(format!("{} 个日志文件 · {}", files, fmt_size(bytes)))
                    .text_sm()
                    .muted();
            });
            ui.text("日志写入前已自动脱敏；提交 Issue 时会读取全部日志文件。")
                .text_sm()
                .muted();

            let recent = logger::recent_logs(6);
            let muted_bg = ui.theme().muted;
            ui.column()
                .w_fill()
                .p(8)
                .bg(muted_bg)
                .gap(2)
                .children(|ui| {
                    if recent.is_empty() {
                        ui.text("当前会话暂无日志，运行抓取/注入/登录等操作后将在此记录。")
                            .text_sm()
                            .muted();
                    } else {
                        for line in recent {
                            ui.text(line).text_sm().mono().w_fill();
                        }
                    }
                });

            ui.row().w_fill().gap(8).children(|ui| {
                if ui
                    .button("打开日志目录")
                    .outline()
                    .small()
                    .icon(IconName::FolderOpen)
                    .clicked()
                {
                    open_folder(&logger::logs_dir());
                }
                if ui
                    .button("复制全部日志")
                    .outline()
                    .small()
                    .icon(IconName::Copy)
                    .clicked()
                {
                    let all = logger::redact_with_secrets(
                        &logger::read_all_logs(),
                        &self.settings.cookies_for_redaction(),
                    );
                    if all.trim().is_empty() {
                        ui.toast("暂无日志可复制").warning();
                    } else {
                        ui.copy_text(all);
                        ui.toast("全部日志已复制到剪贴板").success();
                    }
                }
            });
        });
    }

    fn render_feedback_links_card(&mut self, ui: &mut Ui<'_>) {
        ui.card().w_fill().children(|ui| {
            ui.text("常用链接").font_semibold();
            ui.text("GitHub 仓库与游戏服务").text_sm().muted();
            let links: [(&str, &str, &str); 4] = [
                (
                    "GitHub Issues",
                    "浏览已有问题、提交建议与跟踪修复进度",
                    REPO_ISSUES,
                ),
                (
                    "GitHub Releases 下载与更新",
                    "下载最新安装包、查看更新日志与解锁器适配说明",
                    feedback::RELEASES_URL,
                ),
                (
                    "米游社通行证（登录 / 过验证码）",
                    "处理 Cookie 过期或 1034 风控滑块验证",
                    "https://user.mihoyo.com/",
                ),
                (
                    "Snap.Ana 项目主页",
                    "功能说明、格式兼容性与安全合规提示",
                    feedback::REPO_URL,
                ),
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
                    if let Err(e) = crate::launcher::open_url(url) {
                        ui.toast("打开链接失败").description(e.to_string()).danger();
                    }
                }
            }
        });
    }

    fn render_feedback_guide_card(&mut self, ui: &mut Ui<'_>) {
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
                        if let Some(nav) = guide_nav_target(label) {
                            nav.apply_to(self);
                        }
                    }
                }
            }
        });
    }

    fn render_issue_ready_dialog(&mut self, ui: &mut Ui<'_>) {
        if !ui.is_dialog_open("feedback-issue-ready") {
            return;
        }
        ui.dialog("feedback-issue-ready")
            .title("Issue 已准备就绪")
            .children(|ui| {
                let Some(p) = self.feedback_last_issue.clone() else {
                    return;
                };
                ui.column().w_fill().gap(10).children(|ui| {
                    ui.text(format!("标题：{}", p.title)).text_sm().font_medium().w_fill();

                    if self.offline_mode {
                        ui.text("当前处于离线模式，未自动打开浏览器。完整报告已复制到剪贴板并保存到本地，请联网后手动提交。")
                            .text_sm()
                            .muted()
                            .w_fill();
                    } else if p.prefill_has_all_logs {
                        ui.text("浏览器已打开预填页面，正文已包含客户端信息、诊断报告与全部日志。")
                            .text_sm()
                            .w_fill();
                    } else {
                        ui.text(
                            "为避免 URL 过长被 GitHub 拒绝：浏览器已预填客户端信息与最新部分日志；包含全部日志的完整报告已复制到剪贴板（可在网页正文 Ctrl+V 粘贴），也可直接拖入下方附件文件。",
                        )
                        .text_sm()
                        .w_fill();
                    }

                    ui.separator();
                    ui.text("完整报告文件（.md）").text_sm().muted();
                    ui.text(p.report_file.display().to_string()).text_sm().mono().w_fill();
                    ui.text("全量日志文件（.log）").text_sm().muted();
                    ui.text(p.log_file.display().to_string()).text_sm().mono().w_fill();

                    ui.separator();
                    ui.flow().w_fill().gap(8).children(|ui| {
                        if ui.button("复制完整报告").primary().small().icon(IconName::Copy).clicked() {
                            ui.copy_text(p.full_markdown.clone());
                            ui.toast("完整报告已复制到剪贴板").success();
                        }
                        if !self.offline_mode
                            && ui.button("重新打开浏览器预填").outline().small().icon(IconName::ExternalLink).clicked()
                        {
                            let _ = crate::launcher::open_url(&p.issue_url);
                        }
                        if ui.button("打开所在目录").outline().small().icon(IconName::FolderOpen).clicked() {
                            if let Some(parent) = p.report_file.parent() {
                                open_folder(parent);
                            }
                        }
                        if ui.button("关闭").ghost().small().clicked() {
                            ui.close_dialog("feedback-issue-ready");
                        }
                    });
                });
            });
        if ui.dialog_dismissed("feedback-issue-ready") {
            ui.close_dialog("feedback-issue-ready");
        }
    }

    pub fn refresh_feedback_report(&mut self) {
        let info = feedback::collect_client_info(&self.settings, &self.feedback_device_id);
        self.feedback_report =
            feedback::build_diagnostic_report(&self.settings, self.items.len(), &info);
        self.feedback_client_info = Some(info);
    }

    pub fn run_self_diagnostics(&mut self) {
        self.refresh_feedback_report();
    }

    fn current_category(&self) -> FeedbackCategory {
        match self.feedback_category {
            1 => FeedbackCategory::Feature,
            2 => FeedbackCategory::Question,
            _ => FeedbackCategory::Bug,
        }
    }

    /// 生成完整 Markdown（客户端信息 + 诊断报告 + 全部已脱敏日志），供手动复制使用。
    pub fn build_full_report_markdown(&self) -> String {
        let info = feedback::collect_client_info(&self.settings, &self.feedback_device_id);
        let diag = feedback::build_diagnostic_report(&self.settings, self.items.len(), &info);
        let secrets = self.settings.cookies_for_redaction();
        let logs = logger::redact_with_secrets(&logger::read_all_logs(), &secrets);
        logger::redact_with_secrets(
            &format!(
                "### 客户端信息\n{}\n\n### 环境诊断报告\n```text\n{}\n```\n\n### 全部运行日志\n```log\n{}\n```\n",
                info.markdown(),
                diag,
                if logs.trim().is_empty() { "（当前暂无日志）" } else { &logs }
            ),
            &secrets,
        )
    }

    fn feedback_out_dir(&self) -> std::path::PathBuf {
        if let Some(dir) = &self.feedback_dir_override {
            return dir.clone();
        }
        crate::storage::default_data_dir().join("feedback")
    }

    pub fn prepare_feedback_issue(&mut self) -> std::io::Result<feedback::PreparedIssue> {
        self.feedback_device_id = if self.feedback_device_id.is_empty() {
            feedback::compute_device_id()
        } else {
            self.feedback_device_id.clone()
        };
        let info = feedback::collect_client_info(&self.settings, &self.feedback_device_id);
        self.feedback_report =
            feedback::build_diagnostic_report(&self.settings, self.items.len(), &info);
        self.feedback_client_info = Some(info.clone());
        let all_logs = logger::read_all_logs();
        feedback::prepare_issue(
            &self.feedback_out_dir(),
            &self.settings,
            self.items.len(),
            &info,
            self.current_category(),
            &self.feedback_summary,
            &self.feedback_desc,
            &self.feedback_steps,
            &all_logs,
        )
    }

    pub fn submit_feedback_issue(&mut self, ui: &mut Ui<'_>) {
        logger::log_info(&format!(
            "用户在反馈中心提交 Issue（类型：{}），附带客户端信息与全量日志",
            self.current_category().label()
        ));
        match self.prepare_feedback_issue() {
            Ok(p) => {
                ui.copy_text(p.full_markdown.clone());
                if self.offline_mode {
                    self.feedback_submit_hint = format!(
                        "离线模式未打开浏览器；完整报告已复制并保存到 {}",
                        p.report_file.display()
                    );
                    ui.toast("离线模式：已生成报告并复制到剪贴板").warning();
                } else {
                    match crate::launcher::open_url(&p.issue_url) {
                        Ok(_) => {
                            self.feedback_submit_hint =
                                "已打开 GitHub 预填页面；完整报告已复制到剪贴板并另存为附件文件。"
                                    .to_string();
                            ui.toast("已打开浏览器预填 Issue，完整报告已复制").success();
                        }
                        Err(e) => {
                            self.feedback_submit_hint = format!(
                                "自动打开浏览器失败（{e}）。完整报告已复制到剪贴板，也可手动访问 GitHub Issues。"
                            );
                            ui.toast("打开浏览器失败，报告已复制")
                                .description(e.to_string())
                                .warning();
                        }
                    }
                }
                self.feedback_last_issue = Some(p);
                ui.open_dialog("feedback-issue-ready");
            }
            Err(e) => {
                logger::log_error(&format!("生成 Issue 报告文件失败：{e}"));
                let fallback = self.build_full_report_markdown();
                ui.copy_text(fallback);
                self.feedback_submit_hint =
                    format!("写入报告附件文件失败（{e}），已将完整报告复制到剪贴板。");
                ui.toast("文件写入失败，已改为复制完整报告到剪贴板")
                    .description(e.to_string())
                    .warning();
            }
        }
    }
}

fn guide_nav_target(label: &str) -> Option<NavKey> {
    match label {
        "主页与公告" => Some(NavKey::Home),
        "启动游戏" => Some(NavKey::Launch),
        "注入选项" => Some(NavKey::Unlocker),
        "祈愿记录" => Some(NavKey::Gacha),
        "成就管理" => Some(NavKey::Achievements),
        "实时便笺" => Some(NavKey::DailyNote),
        "我的角色" => Some(NavKey::Avatars),
        "背包物品" => Some(NavKey::Backpack),
        "养成计划" => Some(NavKey::Cultivation),
        "深境螺旋" => Some(NavKey::Abyss),
        "幻想真境剧诗" => Some(NavKey::RoleCombat),
        "幽境危战" => Some(NavKey::HardChallenge),
        "角色资料" => Some(NavKey::WikiAvatar),
        "武器资料" => Some(NavKey::WikiWeapon),
        "怪物资料" => Some(NavKey::WikiMonster),
        "插件管理" => Some(NavKey::Plugin),
        "设置" => Some(NavKey::Settings),
        _ => None,
    }
}

fn fmt_size(bytes: u64) -> String {
    if bytes >= 1 << 20 {
        format!("{:.1} MB", bytes as f64 / (1u64 << 20) as f64)
    } else if bytes >= 1 << 10 {
        format!("{:.1} KB", bytes as f64 / (1u64 << 10) as f64)
    } else {
        format!("{bytes} B")
    }
}
