use cpui::{Color, FileDialog, IconName, Ui};

use super::HutaoApp;
use crate::launcher::{
    build_arguments, detect_common_game_paths, format_preview, open_launcher_scheme,
    resolve_game_executable, LaunchSchemeKind, PLATFORM_TYPES,
};

impl HutaoApp {
    fn refresh_presets_once(&mut self) {
        if !self.presets_initialized {
            self.presets_initialized = true;
            self.refresh_presets_now();
        }
    }

    fn refresh_presets_now(&mut self) {
        self.launch_presets = self
            .with_db_conn(crate::launcher::extras::list_presets)
            .unwrap_or_default();
    }

    pub fn render_launch(&mut self, ui: &mut Ui<'_>) {
        self.refresh_presets_once();

        if self.settings.launch.game_exe_path.trim().is_empty() {
            let detected = detect_common_game_paths();
            if let Some(first) = detected.first() {
                self.settings.launch.game_exe_path = first.display().to_string();
                self.save_settings();
            }
        }

        // 文件对话框结果处理（必须在闭包外统一处理 self 写回）
        if let Some(paths) = ui.file_dialog_result("pick-game-exe") {
            if let Some(p) = paths.first() {
                self.settings.launch.game_exe_path = p.display().to_string();
                self.save_settings();
            }
        }

        let scheme_options = [
            (
                LaunchSchemeKind::CnOfficial,
                LaunchSchemeKind::CnOfficial.label(),
            ),
            (
                LaunchSchemeKind::CnBilibili,
                LaunchSchemeKind::CnBilibili.label(),
            ),
            (
                LaunchSchemeKind::OverseaOfficial,
                LaunchSchemeKind::OverseaOfficial.label(),
            ),
            (LaunchSchemeKind::Cloud, LaunchSchemeKind::Cloud.label()),
        ];

        let mut launch_now = false;
        let mut open_official_launcher = false;
        let mut pick_exe = false;
        let mut pick_folder = false;
        let mut apply_preset: Option<(u32, u32, bool, bool)> = None;
        let mut save_clicked = false;
        let mut copy_args = false;

        ui.column().w_fill().h_fill().p(20).children(|ui| {
            ui.row().w_fill().gap(14).items_start().children(|ui| {
                // 左列：路径与显示参数
                ui.column().w(cpui::Sizing::Grow(1.0)).min_w(0).gap(14).children(|ui| {
                    ui.card().w_fill().children(|ui| {
                        ui.row().w_fill().justify_between().items_center().children(|ui| {
                            ui.heading("游戏路径与渠道");
                            ui.badge(if self.game_running { "游戏进程运行中" } else { "游戏未运行" })
                                .tone(if self.game_running { cpui::Tone::Success } else { cpui::Tone::Neutral });
                        });
                        ui.row().w_fill().gap(8).items_center().mt(6).children(|ui| {
                            ui.text_input(&mut self.settings.launch.game_exe_path)
                                .placeholder("选择或输入 YuanShen.exe / GenshinImpact.exe 路径")
                                .w_fill()
                                .mono();
                            if ui.button("浏览").outline().clicked() {
                                pick_exe = true;
                            }
                            if ui.button("目录").outline().clicked() {
                                pick_folder = true;
                            }
                        });
                        ui.row().w_fill().justify_between().items_center().mt(8).children(|ui| {
                            ui.text("渠道方案（仅标识）").text_sm().muted();
                            ui.select(&mut self.settings.launch.scheme, &scheme_options).w(260);
                            if ui.button("通过官方启动器打开").link().small().icon(IconName::ExternalLink).clicked() {
                                open_official_launcher = true;
                            }
                        });
                        self.refresh_presets_once();

        if self.settings.launch.game_exe_path.trim().is_empty() {
                            ui.text("未自动检测到游戏路径，请点击“浏览”手动选择游戏安装目录下的主程序。")
                                .text_sm().text_color(Color::hex(0xd97706)).mt(4);
                        }
                    });

                    ui.card().w_fill().children(|ui| {
                        ui.row().w_fill().justify_between().items_center().children(|ui| {
                            ui.heading("显示与窗口");
                            ui.text("官方 Unity 命令行参数").text_sm().muted();
                        });
                        ui.switch(&mut self.settings.launch.arguments_enabled, "启用启动参数配置").mt(6);

                        ui.flow().gap_x(12).gap_y(8).mt(8).w_fill().children(|ui| {
                            let dis = !self.settings.launch.arguments_enabled;
                            ui.checkbox(&mut self.settings.launch.is_fullscreen, "全屏模式 (-screen-fullscreen)").disabled(dis);
                            ui.checkbox(&mut self.settings.launch.is_borderless, "无边框窗口 (-popupwindow)").disabled(dis);
                            ui.checkbox(&mut self.settings.launch.is_exclusive, "独占全屏 (-window-mode exclusive)").disabled(dis);
                        });

                        let dis = !self.settings.launch.arguments_enabled;
                        ui.row().w_fill().gap(16).mt(8).items_center().children(|ui| {
                            ui.checkbox(&mut self.settings.launch.width_enabled, "宽度").disabled(dis);
                            ui.number_input(&mut self.settings.launch.width, 320..=16384)
                                .step(160)
                                .w(130)
                                .disabled(dis || !self.settings.launch.width_enabled);
                            ui.checkbox(&mut self.settings.launch.height_enabled, "高度").disabled(dis);
                            ui.number_input(&mut self.settings.launch.height, 200..=16384)
                                .step(90)
                                .w(130)
                                .disabled(dis || !self.settings.launch.height_enabled);
                        });

                        ui.row().w_fill().gap(16).mt(8).items_center().children(|ui| {
                            ui.checkbox(&mut self.settings.launch.monitor_enabled, "显示器 (-monitor)").disabled(dis);
                            ui.number_input(&mut self.settings.launch.monitor, 1..=16)
                                .w(100)
                                .disabled(dis || !self.settings.launch.monitor_enabled);
                            ui.checkbox(&mut self.settings.launch.platform_type_enabled, "-platform_type").disabled(dis);
                            let plat_opts: Vec<(u32, &str)> = PLATFORM_TYPES.to_vec();
                            ui.select(&mut self.settings.launch.platform_type, &plat_opts)
                                .w(170)
                                .disabled(dis || !self.settings.launch.platform_type_enabled);
                        });

                        ui.row().w_fill().justify_end().mt(6).children(|ui| {
                    if ui.button("解锁帧率 / 改 FOV / 去雾 注入参数 →").link().small().icon(IconName::Zap).clicked() {
                        self.page = crate::ui::Page::Unlocker;
                    }
                });

                ui.text("常用分辨率预设：").text_sm().muted().mt(10);
                        ui.flow().w_fill().gap(8).children(|ui| {
                            for (label, w, h, fs, bl) in [
                                ("1280×720 窗口", 1280u32, 720u32, false, true),
                                ("1920×1080 窗口", 1920, 1080, false, false),
                                ("1920×1080 无边框", 1920, 1080, false, true),
                                ("2560×1440 无边框", 2560, 1440, false, true),
                                ("3840×2160 全屏", 3840, 2160, true, false),
                            ] {
                                if ui.button(label).outline().small().disabled(dis).clicked() {
                                    apply_preset = Some((w, h, fs, bl));
                                }
                            }
                        });
                    });
                });

                // 右列：参数预览与启动
                ui.column().w(cpui::Sizing::Grow(0.62)).min_w(0).gap(14).children(|ui| {
                    // 启动参数预设与时长统计
                    ui.card().w_fill().children(|ui| {
                        ui.heading("启动参数预设");
                        let opts: Vec<(usize, String)> = std::iter::once((usize::MAX, "选择已保存的预设...".to_string()))
                            .chain(self.launch_presets.iter().enumerate().map(|(i, p)| (i, p.name.clone())))
                            .collect();
                        let mut cur = self.selected_preset_index.unwrap_or(usize::MAX);
                        ui.row().w_fill().gap(6).items_center().children(|ui| {
                            ui.select(&mut cur, &opts).w_fill();
                            if ui.button("应用").small().primary().clicked() {
                                if cur != usize::MAX {
                                    if let Some((cfg_clone, name_clone)) = self.launch_presets.get(cur).map(|p| (p.config.clone(), p.name.clone())) {
                                        self.settings.launch = cfg_clone;
                                        self.selected_preset_index = Some(cur);
                                        self.save_settings();
                                        ui.toast("已应用启动预设").description(name_clone).success();
                                    }
                                }
                            }
                        });
                        self.selected_preset_index = if cur == usize::MAX { None } else { Some(cur) };
                        ui.row().w_fill().gap(6).mt(6).items_center().children(|ui| {
                            ui.text_input(&mut self.new_preset_name).placeholder("新预设名称，如：1080p 无边框").w_fill();
                            if ui.button("保存预设").small().outline().clicked() {
                                let name = self.new_preset_name.trim().to_string();
                                if !name.is_empty() {
                                    let cfg = self.settings.launch.clone();
                                    let _ = self.with_db_conn(|c| crate::launcher::extras::save_preset(c, &name, &cfg));
                                    self.refresh_presets_now();
                                    self.new_preset_name.clear();
                                    ui.toast("预设已保存").success();
                                }
                            }
                            if ui.button("删除选中").small().danger().outline().clicked() {
                                if let Some(i) = self.selected_preset_index {
                                    let id_opt = self.launch_presets.get(i).map(|p| p.id);
                                    if let Some(id) = id_opt {
                                        let _ = self.with_db_conn(|c| crate::launcher::extras::delete_preset(c, id));
                                        self.refresh_presets_now();
                                        self.selected_preset_index = None;
                                    }
                                }
                            }
                        });

                        ui.separator();
                        let total_h = self.playtime_stats.0 / 3600;
                        let total_m = (self.playtime_stats.0 % 3600) / 60;
                        ui.text(format!("本地记录游戏时长：{total_h} 小时 {total_m} 分钟（共 {} 次会话）", self.playtime_stats.1))
                            .text_sm().muted();
                        if let Some(cur) = self.playtime_tracker.current_session_secs() {
                            let ac = ui.theme().accent;
                            ui.text(format!("当前游戏会话已运行：{}", crate::launcher::extras::PlaytimeTracker::format_hms(cur))).text_sm().text_color(ac);
                        }
                        ui.row().w_fill().gap(8).items_center().mt(6).children(|ui| {
                            if ui.button("清除游戏目录只读属性").ghost().small().clicked() {
                                if let Ok(exe) = crate::launcher::resolve_game_executable(&self.settings.launch.game_exe_path, self.settings.launch.scheme) {
                                    if let Some(game_dir) = exe.parent() {
                                        match crate::launcher::extras::clear_readonly_attributes(game_dir.to_path_buf()) {
                                            Ok((d, f)) => { ui.toast("只读属性清理完成").description(format!("已处理 {d} 个目录、{f} 个文件")).success(); }
                                            Err(e) => { ui.toast("清理失败").description(e).danger(); }
                                        }
                                    }
                                } else {
                                    ui.toast("请先设置正确的游戏路径").warning();
                                }
                            }
                        });
                    });

                    ui.card().w_fill().children(|ui| {
                        ui.heading("附加参数");
                        ui.text("按空格分隔，支持双引号包裹含空格的 token（不经 shell 解析）。").text_sm().muted();
                        ui.textarea(&mut self.settings.launch.extra_args)
                            .placeholder("例如：-force-d3d11\n或 login_auth_ticket=...")
                            .w_fill()
                            .multiline(3)
                            .mono()
                            .disabled(!self.settings.launch.arguments_enabled);
                        ui.row().w_fill().gap(8).children(|ui| {
                            if ui.button("保存配置").outline().small().clicked() {
                                save_clicked = true;
                            }
                            if ui.button("复制启动参数").ghost().small().icon(IconName::Copy).clicked() {
                                copy_args = true;
                            }
                        });
                    });

                    ui.card().w_fill().children(|ui| {
                        ui.heading("命令行预览");
                        let args = build_arguments(&self.settings.launch);
                        let preview = format_preview(&self.settings.launch.game_exe_path, &args);
                        let muted_bg = ui.theme().muted;
                        ui.column().p(10).rounded(6).bg(muted_bg).w_fill().children(|ui| {
                            ui.text(preview).mono().text_sm().selectable().w_fill();
                        });
                        ui.text(format_args!("共 {} 个参数 token", args.len())).text_sm().muted();

                        ui.separator();
                        if ui.button(if self.game_running { "游戏正在运行 · 再次启动" } else { "立即启动游戏" })
                            .primary()
                            .large()
                            .w_fill()
                            .icon(IconName::Rocket)
                            .clicked()
                        {
                            launch_now = true;
                        }

                        // 启动参数安全提示
                        ui.alert(
                            "本 Rust 重写版仅使用官方 Unity 启动参数，不实现原版的内存注入解锁帧率、改 FOV 等功能，避免反作弊封号风险。",
                        )
                        .title("安全模式")
                        .success();
                    });
                });
            });
        });

        if pick_exe {
            ui.show_file_dialog(
                "pick-game-exe",
                FileDialog::open_file()
                    .filter("游戏主程序", &["exe"])
                    .title("选择原神游戏主程序"),
            );
        }
        if pick_folder {
            ui.show_file_dialog(
                "pick-game-dir",
                FileDialog::open_folder().title("选择游戏安装目录"),
            );
        }
        if let Some(paths) = ui.file_dialog_result("pick-game-dir") {
            if let Some(dir) = paths.first() {
                let joined;
                let preferred = match self.settings.launch.scheme {
                    LaunchSchemeKind::CnOfficial => "YuanShen.exe",
                    _ => "GenshinImpact.exe",
                };
                if !dir.join(preferred).is_file() && dir.join("YuanShen.exe").is_file() {
                    joined = dir.join("YuanShen.exe");
                } else {
                    joined = dir.join(preferred);
                }
                self.settings.launch.game_exe_path = joined.display().to_string();
                self.save_settings();
            }
        }
        if let Some((w, h, fs, bl)) = apply_preset {
            self.settings.launch.width = w;
            self.settings.launch.height = h;
            self.settings.launch.width_enabled = true;
            self.settings.launch.height_enabled = true;
            self.settings.launch.is_fullscreen = fs;
            self.settings.launch.is_borderless = bl;
            self.save_settings();
        }
        if open_official_launcher {
            if let Err(e) = open_launcher_scheme(self.settings.launch.scheme) {
                ui.toast("打开官方启动器失败")
                    .description(e.to_string())
                    .warning();
            }
        }
        if save_clicked {
            self.save_settings();
            ui.toast("启动配置已保存").success();
        }
        if copy_args {
            let args = build_arguments(&self.settings.launch);
            ui.copy_text(format_preview(&self.settings.launch.game_exe_path, &args));
            ui.toast("已复制完整启动命令到剪贴板").success();
        }
        if launch_now {
            self.try_launch_game(ui);
        }
    }

    pub fn try_launch_game(&mut self, ui: &mut Ui<'_>) {
        match resolve_game_executable(
            &self.settings.launch.game_exe_path,
            self.settings.launch.scheme,
        ) {
            Ok(exe) => {
                self.settings.launch.game_exe_path = exe.display().to_string();
                self.save_settings();
                let cfg = self.settings.launch.clone();
                self.bridge.start_launch(ui.waker(), cfg);
            }
            Err(e) => {
                ui.toast("无法启动游戏")
                    .description(e.to_string())
                    .warning()
                    .duration(std::time::Duration::from_secs(6));
            }
        }
    }
}
