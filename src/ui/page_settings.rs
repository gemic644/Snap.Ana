use cpui::{Color, IconName, Ui};

use super::{accent_color, HutaoApp};

impl HutaoApp {
    pub fn render_settings(&mut self, ui: &mut Ui<'_>) {
        let mut clear_db_now = false;
        let mut delete_uid_now: Option<String> = None;
        let mut clear_cookie_now = false;
        let mut save_settings_now = false;
        let mut check_clicked = false;
        let mut install_clicked: Option<String> = None;

        ui.scroll().fill().p(20).gap(16).children(|ui| {
            ui.grid(480.0).w_fill().gap(14).items_start().children(|ui| {
                // 外观设置
                ui.card().w_fill().children(|ui| {
                    ui.heading("外观主题");
                    ui.text("CPUI 即时模式渲染，CPU 绘制无需显卡，配色实时生效。").text_sm().muted();
                    let mut appearance_idx = if self.settings.appearance_dark { 0usize } else { 1usize };
                    let opts = [(0usize, "深色模式"), (1usize, "浅色模式")];
                    if ui.select(&mut appearance_idx, &opts).w(180).changed() {
                        self.settings.appearance_dark = appearance_idx == 0;
                        ui.set_appearance(if self.settings.appearance_dark { cpui::Appearance::Dark } else { cpui::Appearance::Light });
                        save_settings_now = true;
                    }
                    ui.text("主题强调色（默认朱砂红）").text_sm().muted().mt(8);
                    let accents = [
                        (0usize, "朱砂红 (胡桃)"),
                        (1usize, "琥珀橙"),
                        (2usize, "晴空蓝"),
                        (3usize, "翡翠绿"),
                        (4usize, "幽夜紫"),
                        (5usize, "蔷薇粉"),
                    ];
                    ui.flow().w_fill().gap(8).mt(4).children(|ui| {
                        for (i, label) in accents {
                            let selected = self.settings.accent_index == i;
                            let c = accent_color(i);
                            let btn = ui.button(label).small().outline();
                            let btn = if selected { btn.primary() } else { btn };
                            let _ = c;
                            if btn.clicked() {
                                self.settings.accent_index = i;
                                save_settings_now = true;
                            }
                        }
                    });
                });

                // 本地数据库与档案管理
                ui.card().w_fill().children(|ui| {
                    ui.heading("祈愿档案与本地数据库");
                    ui.row().w_fill().gap(6).items_center().children(|ui| {
                        let muted_fg = ui.theme().muted_foreground;
                        ui.icon(IconName::Database).size(14).text_color(muted_fg);
                        let shown_path = db_display_path();
                        ui.text(shown_path).text_sm().mono().muted().truncate();
                    });
                    ui.text(format_args!("共 {} 个 UID 档案，本地记录合计 {} 条", self.archives.len(), self.archives.iter().map(|a| a.item_count).sum::<i64>()))
                        .text_sm().muted();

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
            });

            // 隐私与关于
            // 自动更新卡片（cargo-packager + minisign 签名校验）
            ui.card().w_fill().children(|ui| {
                ui.row().w_fill().justify_between().items_center().children(|ui| {
                    ui.heading(format_args!("应用更新（当前版本 v{}）", crate::VERSION));
                    if self.update_checking {
                        ui.spinner();
                    }
                });
                ui.text("使用 cargo-packager NSIS 安装包分发，通过 cargo-packager-updater 与 minisign 签名校验自动更新。更新源：GitHub Releases。").text_sm().muted();

                if ui.switch(&mut self.settings.auto_check_update, "启动时自动检查更新（发现新版本时弹出提示）").changed() {
                    save_settings_now = true;
                }

                ui.row().w_fill().gap(8).items_center().mt(4).children(|ui| {
                    if ui.button("立即检查更新").primary().icon(IconName::Refresh).disabled(self.update_checking || self.update_downloading).clicked() {
                        check_clicked = true;
                    }
                    if let Some(info) = &self.update_info {
                        if !self.update_downloading && ui.button(format_args!("下载并安装 v{}", info.version)).primary().icon(IconName::Download).clicked() {
                            install_clicked = Some(info.version.clone());
                        }
                    }
                });

                if !self.update_status_msg.is_empty() {
                    ui.text(&self.update_status_msg).text_sm().mt(4);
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
                } else if let Some(info) = &self.update_info {
                    if let Some(notes) = &info.notes {
                        if !notes.trim().is_empty() {
                            let m_bg = ui.theme().muted;
                            ui.column().w_fill().p(8).rounded(6).bg(m_bg).children(|ui| {
                                ui.text(notes).text_sm();
                            });
                        }
                    }
                }

                if !self.is_installed_package() {
                    ui.text("提示：当前运行的是直接解压的免安装版，建议先下载一次 NSIS 安装包（一键安装）完成标准安装，后续即可全自动更新。").text_sm().muted();
                }
                if ui.button("下载标准安装包（NSIS 安装器）").link().small().clicked() {
                    let _ = crate::launcher::open_url("https://github.com/gemic644/Snap.Ana/releases/latest");
                }
            });

            ui.grid(480.0).w_fill().gap(14).items_start().children(|ui| {
                ui.card().w_fill().children(|ui| {
                    ui.heading("隐私与凭据清理");
                    ui.text("Cookie 默认只在内存中保留。只有当你勾选“记住 Cookie”时，才会写入本地 cookie.local 文件（位于系统 AppData 目录，不在 Git 仓库中）。")
                        .text_sm().muted();
                    if ui.button("立即清除已保存的 Cookie").outline().danger().icon(IconName::Trash).clicked() {
                        clear_cookie_now = true;
                    }
                });

                ui.card().w_fill().children(|ui| {
                    ui.heading("关于 Snap.Ana");
                    ui.row().gap(8).items_center().children(|ui| {
                        ui.badge(format!("v{}", crate::VERSION)).primary();
                        ui.badge("MIT License").success();
                        ui.badge("Rust + CPUI 0.4");
                    });
                    ui.text("本项目是对 Snap.Hutao.Remastered（胡桃工具箱重制版）的 Rust + CPUI 桌面原生重写，基于原项目的 MIT 许可发布，保留原作者版权声明。").text_sm().muted();
                    ui.text("本版以 CPUI 纯 CPU 渲染，不依赖 .NET、WebView2 或 WinUI 3 运行时；通过 cargo-packager 分发并支持签名自动更新；游戏注入解锁为可选独立模块（默认关闭），包含解锁帧率、自定义 FOV、去雾等 30+ 开关。").text_sm().muted();
                    ui.text("游戏和抽卡数据归米哈游所有；使用第三方工具请自行评估官方用户协议。").text_sm().text_color(Color::hex(0xd97706));
                });
            });
        });

        // 确认弹窗
        if ui
            .alert_dialog("confirm-clear-all-gacha", "确定要清空全部祈愿记录吗？")
            .description(
                "此操作会删除本地 SQLite 中的所有卡池历史记录，且不可恢复。建议先导出 UIGF 备份。",
            )
            .confirm("全部清空")
            .danger()
            .confirmed()
        {
            clear_db_now = true;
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
                    ui.toast("清空失败").description(e.to_string()).danger();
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
                    ui.toast("删除失败").description(e.to_string()).danger();
                }
            }
        }
        if clear_cookie_now {
            self.settings.cookie.clear();
            self.settings.remember_cookie = false;
            self.save_settings();
            ui.toast("已清除内存与本地保存的 Cookie").success();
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
        .map(|f| format!("%LOCALAPPDATA%\\SnapHutaoRust\\{}", f.to_string_lossy()))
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
