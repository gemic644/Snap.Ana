//! 反馈中心页（对应原版 `FeedbackPage` 入口）：故障自助排查、导出诊断信息、提交反馈入口说明。

use cpui::{Color, IconName, Ui};

use super::HutaoApp;

impl HutaoApp {
    pub fn render_feedback(&mut self, ui: &mut Ui<'_>) {
        let accent = ui.theme().accent;
        ui.scroll().fill().p(20).gap(16).children(|ui| {
            ui.card().w_fill().children(|ui| {
                ui.row().gap(10).items_center().children(|ui| {
                    super::assets::nav_img(ui, "nav:feedback", 26.0);
                    ui.heading("反馈中心");
                });
                ui.text("遇到功能异常或数据同步失败时，可先运行下方自助诊断定位常见原因；导出诊断报告后可将日志提供给开发者。")
                    .text_sm().muted();
            });

            ui.grid(360.0).w_fill().gap(14).children(|ui| {
                ui.card().w_fill().children(|ui| {
                    ui.heading("一键自助诊断");
                    if ui.button("运行环境诊断").primary().icon(IconName::Search).clicked() {
                        self.run_self_diagnostics();
                    }
                    if ui.button("复制诊断报告到剪贴板").outline().icon(IconName::Copy).clicked() {
                        if self.feedback_report.is_empty() {
                            self.run_self_diagnostics();
                        }
                        ui.copy_text(&self.feedback_report);
                        ui.toast("诊断报告已复制到剪贴板").success();
                    }
                    if ui.button("导出诊断报告 (.txt)").outline().icon(IconName::Save).clicked() {
                        self.feedback_export_requested = true;
                    }
                });

                ui.card().w_fill().children(|ui| {
                    ui.heading("常见问题排查指引");
                    for (t, d) in [
                        ("祈愿 authkey 提示过期（-100/-101）", "回到游戏内重新打开一次「祈愿 → 历史记录」页面，再回工具点击“从游戏缓存提取”。"),
                        ("实时便笺 / 深渊返回 1034", "米游社风控验证码拦截。请在浏览器登录米游社，打开个人主页过一次滑块验证码后重试。"),
                        ("实时便笺提示 Cookie 无效", "确认 Cookie 含有 cookie_token_v2（或 cookie_token）与 account_id；建议使用“胡桃通行证”扫码登录自动获取。"),
                        ("注入解锁失败 / 权限不足", "请在「游戏注入解锁」页点击“以管理员身份重启本工具”；并确认游戏主程序路径指向 YuanShen.exe。"),
                        ("DLL 长时间未进入运行状态", "游戏大版本更新后特征码可能变动，可在设置中关闭注入或等待解锁器适配更新。"),
                    ] {
                        let bc = ui.theme().border;
                        ui.column().w_fill().p(8).rounded(6).border(1, bc).gap(2).mb(6).children(|ui| {
                            ui.text(t).text_sm().font_semibold();
                            ui.text(d).text_sm().muted();
                        });
                    }
                });
            });

            if !self.feedback_report.is_empty() {
                ui.card().w_fill().children(|ui| {
                    ui.heading("诊断报告预览");
                    ui.text(&self.feedback_report).mono().text_sm().selectable();
                });
            }

            ui.card().w_fill().children(|ui| {
                ui.text("提示：本仓库不接受包含他人 Cookie / authkey 等敏感凭据的公开 Issue，提交反馈前请先脱敏。")
                    .text_sm().text_color(accent);
            });
        });
        let _ = Color::hex(0xffffff);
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
            "Snap.Hutao.Rust 诊断报告\n时间: {local_now}\n版本: {}\n管理员权限: {}\n本地数据库: {} (存在: {})\n祈愿记录总数: {}\n游戏路径: {} (有效: {})\n解锁器 DLL: {}\nCookie 是否已填: {} (记住 Cookie: {})\n当前 UID: {}\n系统: Windows x64 / CPUI 0.4 纯 CPU 渲染",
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
