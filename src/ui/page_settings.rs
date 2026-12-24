use cpui::{Color, IconName, Ui};

use super::{accent_color, HutaoApp};

impl HutaoApp {
    pub fn render_settings(&mut self, ui: &mut Ui<'_>) {
        let mut clear_db_now = false;
        let mut delete_uid_now: Option<String> = None;
        let mut clear_cookie_now = false;
        let mut save_settings_now = false;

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
                    ui.text("主题强调色（胡桃朱砂红为默认）").text_sm().muted().mt(8);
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
                    ui.heading("关于 Snap.Hutao.Rust");
                    ui.row().gap(8).items_center().children(|ui| {
                        ui.badge(format!("v{}", crate::VERSION)).primary();
                        ui.badge("MIT License").success();
                        ui.badge("Rust + CPUI 0.4");
                    });
                    ui.text("本项目是对 Snap.Hutao.Remastered（胡桃工具箱重制版）的 Rust + CPUI 桌面原生重写，基于原项目的 MIT 许可发布，保留原作者版权声明。").text_sm().muted();
                    ui.text("与原版的差异：不内置原版的高风险内存注入（解锁帧率/改 FOV/去除迷雾），不依赖 .NET、WebView2 或 WinUI 3 运行时。").text_sm().muted();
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
