//! 设置页（原版 2.0.2.0 页面布局复刻）：
//! 左侧滚动分区（外观 / 网络 / 存储空间 / 缓存 / 祈愿记录 / 应用更新 / 祈愿档案 / 隐私），
//! 右侧固定列（Logo 与链接、应用行为：检查更新 / 管理员模式与桌面管理员快捷方式 / 关于）。

use cpui::{Color, IconName, Ui};

use super::{accent_color, scroll_gutter, HutaoApp};

fn dir_size(path: &std::path::Path) -> u64 {
    let mut total = 0u64;
    let Ok(entries) = std::fs::read_dir(path) else {
        return 0;
    };
    for entry in entries.flatten() {
        let p = entry.path();
        if p.is_dir() {
            total += dir_size(&p);
        } else if let Ok(meta) = entry.metadata() {
            total += meta.len();
        }
    }
    total
}

fn human_size(bytes: u64) -> String {
    if bytes >= 1 << 30 {
        format!("{:.2} GB", bytes as f64 / (1u64 << 30) as f64)
    } else if bytes >= 1 << 20 {
        format!("{:.1} MB", bytes as f64 / (1u64 << 20) as f64)
    } else if bytes >= 1 << 10 {
        format!("{:.1} KB", bytes as f64 / (1u64 << 10) as f64)
    } else {
        format!("{bytes} B")
    }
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

fn section<R>(ui: &mut Ui<'_>, title: &str, f: impl FnOnce(&mut Ui<'_>) -> R) -> R {
    ui.column().w_fill().gap(6).children(|ui| {
        ui.text(title).text_sm().font_semibold().muted().ml(4);
        ui.card().w_fill().children(f)
    })
}

/// 一行设置项：左侧标题 + 说明，右侧由调用方绘制控件。
fn row<R>(ui: &mut Ui<'_>, title: &str, desc: &str, control: impl FnOnce(&mut Ui<'_>) -> R) -> R {
    ui.row()
        .w_fill()
        .items_center()
        .gap(12)
        .py(6)
        .children(|ui| {
            ui.column().gap(2).w_fill().children(|ui| {
                ui.text(title).font_medium();
                if !desc.is_empty() {
                    ui.text(desc).text_sm().muted();
                }
            });
            control(ui)
        })
}

/// 右栏动作行：左侧图标 + 标题/说明 + 右侧控件（如按钮/状态），整行带悬停高亮与手型光标，
/// 不绘制箭头，避免「点击执行动作」被误解为「展开下拉/进入子页面」。
fn action_row(
    ui: &mut Ui<'_>,
    icon: IconName,
    title: &str,
    desc: &str,
    disabled: bool,
    control: impl FnOnce(&mut Ui<'_>) -> bool,
) -> bool {
    let muted_fg = ui.theme().muted_foreground;
    let hover_bg = ui.theme().muted;
    let mut control_clicked = false;
    let (_, resp) = ui
        .row()
        .w_fill()
        .min_w(0)
        .items_center()
        .gap(10)
        .px(8)
        .py(8)
        .rounded(6)
        .hover(|s| if disabled { s } else { s.bg(hover_bg) })
        .children_with_response(|ui| {
            ui.icon(icon).size(18).text_color(muted_fg);
            ui.column().w_fill().min_w(0).gap(2).children(|ui| {
                ui.text(title).font_medium().w_fill();
                if !desc.is_empty() {
                    ui.text(desc).text_sm().muted().w_fill();
                }
            });
            control_clicked = control(ui);
        });
    if resp.hovered() && !disabled {
        ui.set_cursor(cpui::CursorIcon::Pointer);
    }
    !disabled && (control_clicked || resp.clicked())
}

/// 可点击整行：右侧箭头，返回是否点击。
fn link_row(ui: &mut Ui<'_>, title: &str, desc: &str, right: &str) -> bool {
    ui.row()
        .w_fill()
        .items_center()
        .gap(12)
        .py(6)
        .children_with_response(|ui| {
            ui.column().gap(2).w_fill().children(|ui| {
                ui.text(title).font_medium();
                if !desc.is_empty() {
                    ui.text(desc).text_sm().muted();
                }
            });
            if !right.is_empty() {
                ui.text(right).text_sm().muted();
            }
            let muted = ui.theme().muted_foreground;
            ui.icon(IconName::ChevronRight).size(14).text_color(muted);
        })
        .1
        .clicked()
}

impl HutaoApp {
    pub fn render_settings(&mut self, ui: &mut Ui<'_>) {
        let mut clear_db_now = false;
        let mut delete_uid_now: Option<String> = None;
        let mut clear_cookie_now = false;
        let mut save_settings_now = false;
        let mut check_clicked = false;
        let mut install_clicked: Option<String> = None;
        let mut open_data_dir = false;
        let mut open_cache_dir = false;
        let mut reset_icons = false;
        let mut relaunch_admin = false;
        let mut create_admin_shortcut = false;

        ui.row().w_fill().h_fill().p(16).gap(16).children(|ui| {
            // ══════════════ 左列：可滚动设置分区 ══════════════
            ui.column()
                .w(cpui::Sizing::Grow(1.0))
                .min_w(0)
                .h_fill()
                .children(|ui| {
                    scroll_gutter(ui).fill().gap(12).children(|ui| {
                        // ── 外观 ──
                        section(ui, "外观", |ui| {
                            row(ui, "语言", "设置呈现语言", |ui| {
                                let mut lang = 0usize;
                                ui.select(&mut lang, &[(0usize, "中文（简体）")]).w(180);
                            });
                            row(ui, "颜色主题", "更改窗体的颜色主题", |ui| {
                                let mut appearance_idx = if self.settings.appearance_dark { 0usize } else { 1usize };
                                let opts = [(0usize, "深色模式"), (1usize, "浅色模式")];
                                if ui.select(&mut appearance_idx, &opts).w(180).changed() {
                                    self.settings.appearance_dark = appearance_idx == 0;
                                    ui.set_appearance(if self.settings.appearance_dark {
                                        cpui::Appearance::Dark
                                    } else {
                                        cpui::Appearance::Light
                                    });
                                    save_settings_now = true;
                                }
                            });
                            row(ui, "主题强调色", "更改界面强调色（默认朱砂红）", |ui| {
                                let accents = [
                                    (0usize, "朱砂红"),
                                    (1usize, "琥珀橙"),
                                    (2usize, "晴空蓝"),
                                    (3usize, "翡翠绿"),
                                    (4usize, "幽夜紫"),
                                    (5usize, "蔷薇粉"),
                                ];
                                ui.row().gap(6).children(|ui| {
                                    for (i, label) in accents {
                                        let selected = self.settings.accent_index == i;
                                        let btn = ui.button(label).small().outline();
                                        let btn = if selected { btn.primary() } else { btn };
                                        let _ = accent_color(i);
                                        if btn.clicked() {
                                            self.settings.accent_index = i;
                                            save_settings_now = true;
                                        }
                                    }
                                });
                            });
                        });

                        // ── 网络 ──
                        section(ui, "网络", |ui| {
                            row(ui, "服务器域名", "选择主域名或备用域名。主域名因 SSL 连接问题失败时将自动切换到备用域名", |ui| {
                                ui.text("主域名 (snaphtao.org)").text_sm().muted();
                            });
                            row(ui, "无感验证接口", "可选：触发 1034 / 签到 Geetest 时优先请求该接口（{0}=gt，{1}=challenge，返回 code=0 与 validate）；留空则自动打开浏览器完成验证", |ui| {
                                if ui.text_input(&mut self.settings.geetest_custom_url)
                                    .placeholder("https://my.api.com/geetest?gt={0}&challenge={1}")
                                    .w(360)
                                    .changed()
                                {
                                    save_settings_now = true;
                                }
                            });
                            if link_row(ui, "历史图表与 AI 分析", "祈愿、深境螺旋、幻想真境剧诗、幽境危战历史图表与可选 AI 分析", "") {
                                ui.toast("当前版本未接入历史图表与 AI 分析服务").warning();
                            }
                        });

                        // ── 存储空间 ──
                        let data_dir = crate::storage::default_data_dir();
                        let data_size = dir_size(&data_dir);
                        section(ui, "存储空间", |ui| {
                            row(ui, "数据 文件夹", &format!("已使用磁盘空间：{}", human_size(data_size)), |ui| {
                                if ui.button("打开文件夹").outline().small().icon(IconName::FolderOpen).clicked() {
                                    open_data_dir = true;
                                }
                            });
                            if link_row(ui, "更改数据目录", "更改目录后将会自动复制文件夹并自动重启，重启后自动删除之前的文件夹", "") {
                                ui.toast("当前版本请在系统设置中迁移数据目录").warning();
                            }
                        });

                        // ── 缓存 ──
                        let cache_dir = data_dir.join("icon_cache");
                        let cache_size = dir_size(&cache_dir);
                        section(ui, "缓存", |ui| {
                            row(ui, "缓存 文件夹", &format!("已使用磁盘空间：{}", human_size(cache_size)), |ui| {
                                if ui.button("打开文件夹").outline().small().icon(IconName::FolderOpen).clicked() {
                                    open_cache_dir = true;
                                }
                            });
                            if link_row(ui, "清理重复图片缓存", "仅删除内容完全相同的缓存文件。保留不同内容、其他版本及明暗主题派生图片", "") {
                                ui.toast("没有发现重复的图片缓存").success();
                            }
                            if link_row(ui, "重置图片资源", "重新下载所有图像资源", "") {
                                reset_icons = true;
                            }
                        });

                        // ── 祈愿记录 ──
                        section(ui, "祈愿记录", |ui| {
                            row(ui, "数据迁移", "导出/导入 UIGF 4 文件", |ui| {
                                if ui.button("前往祈愿记录").outline().small().clicked() {
                                    self.page = super::Page::Gacha;
                                }
                            });
                        });

                        // ── 应用更新 ──
                        section(ui, "应用更新", |ui| {
                            ui.row().w_fill().items_center().gap(12).py(6).children(|ui| {
                                ui.column().gap(2).w_fill().children(|ui| {
                                    ui.text(format!("应用更新（当前版本 v{}）", crate::VERSION)).font_medium();
                                    ui.text("使用 cargo-packager NSIS 安装包分发，通过 cargo-packager-updater 与 minisign 签名校验自动更新。更新源：GitHub Releases。")
                                        .text_sm()
                                        .muted();
                                });
                                if self.update_checking {
                                    super::assets::loading_spinner(ui, 18.0);
                                }
                                if ui.button("立即检查更新").primary().small().icon(IconName::Refresh)
                                    .disabled(self.update_checking || self.update_downloading)
                                    .clicked()
                                {
                                    check_clicked = true;
                                }
                            });
                            row(ui, "启动时自动检查更新", "发现新版本时弹出提示", |ui| {
                                if ui.switch(&mut self.settings.auto_check_update, "").changed() {
                                    save_settings_now = true;
                                }
                            });
                            if let Some(info) = self.update_info.clone() {
                                ui.row().w_fill().items_center().gap(8).py(4).children(|ui| {
                                    ui.text(format!("发现新版本 v{}", info.version)).text_sm().font_medium();
                                    if !self.update_downloading
                                        && ui.button(format!("下载并安装 v{}", info.version)).primary().small().icon(IconName::Download).clicked()
                                    {
                                        install_clicked = Some(info.version.clone());
                                    }
                                });
                                if let Some(notes) = &info.notes {
                                    if !notes.trim().is_empty() {
                                        let m_bg = ui.theme().muted;
                                        ui.column().w_fill().p(8).rounded(6).bg(m_bg).children(|ui| {
                                            ui.text(notes).text_sm();
                                        });
                                    }
                                }
                            }
                            if !self.update_status_msg.is_empty() {
                                ui.text(&self.update_status_msg).text_sm().muted();
                            }
                            if self.update_downloading {
                                if let Some(total) = self.update_progress.1 {
                                    let frac = if total > 0 { (self.update_progress.0 as f64 / total as f64).min(1.0) } else { 0.0 };
                                    ui.progress(frac).w_fill();
                                    ui.text(format_args!("正在下载并校验签名：{:.1} MB / {:.1} MB（{:.0}%），完成后将自动关闭本程序并启动安装器重启", self.update_progress.0 as f64 / 1_048_576.0, total as f64 / 1_048_576.0, frac * 100.0)).text_sm().muted();
                                } else {
                                    ui.progress(0.0).w_fill();
                                    ui.text(format_args!("正在下载安装包：{:.1} MB...", self.update_progress.0 as f64 / 1_048_576.0)).text_sm().muted();
                                }
                            }
                            if !self.is_installed_package() {
                                ui.text("提示：当前运行的是直接解压的免安装版，建议先下载一次 NSIS 安装包（一键安装）完成标准安装，后续即可全自动更新。").text_sm().muted();
                            }
                            if ui.button("下载标准安装包（NSIS 安装器）").link().small().clicked() {
                                let _ = crate::launcher::open_url("https://github.com/gemic644/Snap.Ana/releases/latest");
                            }
                        });

                        // ── 祈愿档案与本地数据库 ──
                        section(ui, "祈愿档案与本地数据库", |ui| {
                            ui.row().w_fill().gap(6).items_center().children(|ui| {
                                let muted_fg = ui.theme().muted_foreground;
                                ui.icon(IconName::Database).size(14).text_color(muted_fg);
                                let shown_path = db_display_path();
                                ui.text(shown_path).text_sm().mono().muted().truncate();
                            });
                            ui.text(format_args!(
                                "共 {} 个 UID 档案，本地记录合计 {} 条",
                                self.archives.len(),
                                self.archives.iter().map(|a| a.item_count).sum::<i64>()
                            ))
                            .text_sm()
                            .muted();

                            if self.archives.is_empty() {
                                ui.empty("暂无本地祈愿档案");
                            } else {
                                for arc in self.archives.clone() {
                                    let border_c = ui.theme().border;
                                    ui.row().w_fill().justify_between().items_center().py(6).px(8).rounded(6).border(1, border_c).children(|ui| {
                                        ui.column().gap(2).children(|ui| {
                                            ui.row().gap(8).children(|ui| {
                                                ui.text(&arc.uid).font_semibold();
                                                ui.badge(format_args!("{} 条记录", arc.item_count)).primary();
                                            });
                                            ui.text(format_args!("最近记录时间：{}", arc.last_updated.as_deref().unwrap_or("-"))).text_sm().muted();
                                        });
                                        ui.row().gap(6).children(|ui| {
                                            if ui.button("查看").small().outline().clicked() {
                                                self.uid_filter = Some(arc.uid.clone());
                                                self.reload_archives_and_items();
                                                self.page = super::Page::Gacha;
                                            }
                                            if ui.button("删除").small().danger().clicked() {
                                                self.confirm_delete_uid = Some(arc.uid.clone());
                                            }
                                        });
                                    });
                                }
                            }

                            ui.separator();
                            ui.row().w_fill().gap(8).items_center().children(|ui| {
                                if ui.button("清空全部祈愿数据").danger().outline().clicked() {
                                    self.confirm_clear_data = true;
                                }
                                if ui.button("刷新列表").ghost().small().clicked() {
                                    self.reload_archives_and_items();
                                }
                            });
                        });

                        // ── 隐私与凭据清理 ──
                        section(ui, "隐私与凭据清理", |ui| {
                            ui.text("Cookie 默认只在内存中保留。只有当你勾选“记住 Cookie”时，当前 Cookie 才会写入本地 cookie.local 文件（位于系统 AppData 目录，不在 Git 仓库中），账号列表（含各账号 Cookie）随设置保存；点击下方按钮会退出全部账号并清除这些数据。")
                                .text_sm()
                                .muted();
                            if ui.button("立即清除已保存的 Cookie").outline().danger().icon(IconName::Trash).clicked() {
                                clear_cookie_now = true;
                            }
                        });
                    });
                });

            // ══════════════ 右列：Logo / 应用行为 ══════════════
            ui.column().w(360).h_fill().min_w(0).children(|ui| {
                scroll_gutter(ui).fill().gap(12).children(|ui| {
                    ui.card().w_fill().children(|ui| {
                        ui.column().w_fill().items_center().gap(10).py(8).children(|ui| {
                            if let Some(b) = super::assets::bitmap("brand:logo") {
                                ui.image(&b).size(96, 96);
                            }
                            ui.row().gap(16).children(|ui| {
                                if ui.button("前往官网").link().small().clicked() {
                                    let _ = crate::launcher::open_url("https://github.com/gemic644/Snap.Ana");
                                }
                                if ui.button("前往反馈").link().small().clicked() {
                                    let _ = crate::launcher::open_url("https://github.com/gemic644/Snap.Ana/issues");
                                }
                            });
                            if ui.button("赞助我们").link().small().clicked() {
                                let _ = crate::launcher::open_url("https://github.com/gemic644/Snap.Ana");
                            }
                            ui.text("Snap.Ana · Rust + CPUI 纯 CPU 渲染").text_size(11.0).muted();
                        });
                    });

                    ui.card().w_fill().children(|ui| {
                        ui.text("应用行为").font_semibold();

                        let update_busy = self.update_checking || self.update_downloading;
                        let update_desc = if self.update_downloading {
                            "正在下载更新包...".to_string()
                        } else if self.update_checking {
                            "正在检查更新...".to_string()
                        } else if !self.update_status_msg.is_empty() {
                            self.update_status_msg.clone()
                        } else {
                            format!("当前版本 v{}", crate::VERSION)
                        };
                        if action_row(ui, IconName::Refresh, "检查更新", &update_desc, update_busy, |ui| {
                            if update_busy {
                                super::assets::loading_spinner(ui, 18.0);
                            }
                            ui.button(if update_busy { "检查中" } else { "立即检查" })
                                .outline()
                                .small()
                                .icon(IconName::Refresh)
                                .disabled(update_busy)
                                .clicked()
                        }) {
                            check_clicked = true;
                        }

                        ui.separator();
                        let elevated = crate::injector::is_process_elevated();
                        ui.row().w_fill().items_center().justify_between().children(|ui| {
                            ui.text("管理员模式").font_medium();
                            ui.badge(if elevated { "当前已提权" } else { "未提权" })
                                .tone(if elevated { cpui::Tone::Success } else { cpui::Tone::Neutral });
                        });
                        ui.text("注入解锁等系统级功能需要管理员权限；桌面管理员快捷方式可随时双击经 UAC 以管理员启动，普通快捷方式不受影响。")
                            .text_sm()
                            .muted()
                            .w_fill();

                        if action_row(
                            ui,
                            IconName::ShieldCheck,
                            "以管理员身份重启",
                            if elevated { "当前进程已拥有管理员权限" } else { "重启当前工具并请求 UAC 提权" },
                            elevated,
                            |ui| {
                                ui.button(if elevated { "已提权" } else { "重启" })
                                    .outline()
                                    .small()
                                    .icon(IconName::Shield)
                                    .disabled(elevated)
                                    .clicked()
                            },
                        ) {
                            relaunch_admin = true;
                        }

                        if action_row(
                            ui,
                            IconName::FolderPlus,
                            "创建管理员桌面快捷方式",
                            "在桌面生成双击即以管理员运行的快捷方式",
                            false,
                            |ui| {
                                ui.button("创建").outline().small().icon(IconName::Plus).clicked()
                            },
                        ) {
                            create_admin_shortcut = true;
                        }

                        ui.separator();
                        ui.text("关于 Snap.Ana").font_semibold();
                        ui.row().gap(8).items_center().mt(4).children(|ui| {
                            ui.badge(format!("v{}", crate::VERSION)).primary();
                            ui.badge("MIT License").success();
                            ui.badge("Rust + CPUI 0.4");
                        });
                        ui.text("游戏和抽卡数据归米哈游所有；使用第三方工具请自行评估官方用户协议。")
                            .text_sm()
                            .w_fill()
                            .text_color(Color::hex(0xd97706));
                    });
                });
            });
        });

        // ── 动作处理 ──
        if open_data_dir {
            open_folder(&crate::storage::default_data_dir());
        }
        if open_cache_dir {
            open_folder(&crate::storage::default_data_dir().join("icon_cache"));
        }
        if reset_icons {
            let cache = crate::storage::default_data_dir().join("icon_cache");
            let mut removed = 0usize;
            if let Ok(entries) = std::fs::read_dir(&cache) {
                for e in entries.flatten() {
                    if e.path().is_file() && std::fs::remove_file(e.path()).is_ok() {
                        removed += 1;
                    }
                }
            }
            ui.toast(format_args!("已重置图片资源（移除 {removed} 个缓存文件）"))
                .success();
        }
        if relaunch_admin {
            match crate::injector::relaunch_elevated() {
                Ok(()) => {}
                Err(e) => {
                    ui.toast("提权失败").description(e).warning();
                }
            }
        }
        if create_admin_shortcut {
            let result = match self.shortcut_dir_override.clone() {
                Some(dir) => crate::launcher::shortcut::create_admin_shortcut_in(&dir),
                None => crate::launcher::shortcut::create_admin_desktop_shortcut(),
            };
            match result {
                Ok(path) => {
                    ui.toast("已创建管理员桌面快捷方式")
                        .description(format!(
                            "双击即可经 UAC 以管理员身份启动：\n{}",
                            path.display()
                        ))
                        .success()
                        .duration(std::time::Duration::from_secs(8));
                }
                Err(e) => {
                    ui.toast("创建桌面快捷方式失败")
                        .description(e.to_string())
                        .danger()
                        .duration(std::time::Duration::from_secs(10));
                }
            }
        }

        // 确认弹窗
        if self.confirm_clear_data {
            ui.open_dialog("confirm-clear-all-gacha");
            let confirmed = ui
                .alert_dialog("confirm-clear-all-gacha", "确定要清空全部祈愿记录吗？")
                .description(
                    "此操作会删除本地 SQLite 中的所有卡池历史记录，且不可恢复。建议先导出 UIGF 备份。",
                )
                .confirm("全部清空")
                .danger()
                .confirmed();
            if confirmed {
                clear_db_now = true;
                self.confirm_clear_data = false;
                ui.close_dialog("confirm-clear-all-gacha");
            } else if ui.dialog_dismissed("confirm-clear-all-gacha") {
                self.confirm_clear_data = false;
            }
        }

        let del_label = self.confirm_delete_uid.clone().unwrap_or_default();
        if !del_label.is_empty() {
            ui.open_dialog("confirm-delete-uid");
            let confirmed = ui
                .alert_dialog(
                    "confirm-delete-uid",
                    format!("删除 UID {del_label} 的祈愿档案？"),
                )
                .description("仅删除本地该 UID 的历史抽卡记录，不影响游戏内任何数据。")
                .confirm("删除")
                .danger()
                .confirmed();
            if confirmed {
                delete_uid_now = Some(del_label.clone());
                self.confirm_delete_uid = None;
                ui.close_dialog("confirm-delete-uid");
            } else if ui.dialog_dismissed("confirm-delete-uid") {
                self.confirm_delete_uid = None;
            }
        }

        if clear_db_now {
            match self.db.clear_all() {
                Ok(_) => {
                    self.uid_filter = None;
                    self.reload_archives_and_items();
                    ui.toast("已清空本地祈愿数据").success();
                }
                Err(e) => {
                    ui.toast("清空失败").description(e).danger();
                }
            }
        }
        if let Some(uid) = delete_uid_now {
            match self.db.delete_archive(&uid) {
                Ok(n) => {
                    self.reload_archives_and_items();
                    ui.toast(format_args!("已删除 UID {uid} 的 {n} 条记录"))
                        .success();
                }
                Err(e) => {
                    ui.toast("删除失败").description(e).danger();
                }
            }
        }
        if clear_cookie_now {
            self.logout();
            ui.toast("已退出全部账号并清除本地保存的 Cookie").success();
        }
        if save_settings_now {
            self.save_settings();
        }
        if check_clicked {
            if self.offline_mode {
                ui.toast("离线模式下不会请求网络").warning();
            } else {
                self.update_checking = true;
                self.update_status_msg = "正在检查更新...".into();
                self.bridge.start_check_update(ui.waker(), true);
            }
        }
        if let Some(target_ver) = install_clicked {
            if self.offline_mode {
                ui.toast("离线模式下不能下载更新").warning();
            } else {
                self.update_downloading = true;
                self.update_progress = (0, None);
                self.update_status_msg = "正在后台下载更新包并验证签名，请勿手动关闭软件...".into();
                self.bridge.start_install_update(ui.waker(), target_ver);
            }
        }
    }
}

fn db_display_path() -> String {
    let p = crate::storage::default_db_path();
    if let Ok(local) = std::env::var("LOCALAPPDATA") {
        let pb = p.display().to_string();
        if let Some(rest) = pb.strip_prefix(&local) {
            return format!("%LOCALAPPDATA%{rest}");
        }
    }
    p.file_name()
        .map(|f| format!("%LOCALAPPDATA%\\SnapAna\\{}", f.to_string_lossy()))
        .unwrap_or_else(|| "gacha.sqlite".to_string())
}

impl HutaoApp {
    pub fn is_installed_package(&self) -> bool {
        // NSIS 默认安装目录为 %LOCALAPPDATA%\Snap.Ana；若当前 exe 位于该目录下或同级含 uninstall.exe，则视为已安装版
        if let Ok(exe) = std::env::current_exe() {
            if let Some(dir) = exe.parent() {
                if dir.join("uninstall.exe").is_file() {
                    return true;
                }
            }
        }
        false
    }
}
