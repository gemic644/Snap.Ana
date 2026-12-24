//! 游戏注入与解锁器页面：解锁帧率、修改 FOV、去雾、抗透视等 30+ 项功能开关。
//! 与原版 `GameIslandInterop` 对齐：挂起启动游戏 -> 注入 UnlockerIsland DLL -> 恢复主线程
//! -> 通过共享内存 `4F3E8543-40F7-4808-82DC-21E48A6037A7` 实时下发配置并回读 DLL 状态。

use std::time::Duration;

use cpui::{Color, IconName, Ui};

use super::HutaoApp;
use crate::injector;

impl HutaoApp {
    pub fn render_unlocker(&mut self, ui: &mut Ui<'_>) {
        let mut changed = false;
        let elevated = injector::is_process_elevated();

        let mut top_inject = false;
        let mut top_attach = false;
        ui.column().w_fill().px(20).pt(12).gap(10).children(|ui| {
            ui.row()
                .w_fill()
                .gap(8)
                .items_center()
                .justify_between()
                .children(|ui| {
                    ui.row().gap(8).items_center().children(|ui| {
                        if ui
                            .button("挂起启动并注入游戏")
                            .primary()
                            .icon(IconName::Rocket)
                            .clicked()
                        {
                            top_inject = true;
                        }
                        if ui
                            .button("注入已运行的游戏")
                            .outline()
                            .icon(IconName::Zap)
                            .clicked()
                        {
                            top_attach = true;
                        }
                        if ui.button("停止同步").ghost().small().clicked() {
                            self.bridge.stop_injection();
                            self.injection_running = false;
                            self.injection_status_text = "已停止共享内存配置同步".into();
                        }
                    });
                    if let Some(st) = &self.unlocker_status {
                        ui.badge(if st.state == crate::injector::IslandState::Started {
                            format!("注入器运行中 · UID {}", st.uid)
                        } else {
                            format!("状态：{}", st.state_label)
                        })
                        .primary();
                    }
                });
        });
        if top_inject || top_attach {
            if self.settings.launch.game_exe_path.trim().is_empty() {
                ui.toast("请先在“游戏启动”页设置游戏可执行文件路径")
                    .warning();
            } else {
                self.unlocker_options.enabled = true;
                self.save_unlocker_options();
                self.injection_status_text = if top_inject {
                    "正在挂起启动并注入..."
                } else {
                    "正在附加注入..."
                }
                .into();
                if top_inject {
                    self.bridge.start_inject_game(
                        ui.waker(),
                        self.settings.launch.clone(),
                        self.unlocker_options.clone(),
                    );
                } else {
                    self.bridge.start_attach_inject(
                        ui.waker(),
                        self.settings.launch.clone(),
                        self.unlocker_options.clone(),
                    );
                }
            }
        }

        ui.scroll().fill().p(20).pt(4).gap(14).children(|ui| {
            // 风险警告
            ui.alert("修改游戏客户端函数 Hook（解锁帧率、改 FOV 等）会写入目标进程内存，可能违反用户协议并触发反作弊封号。请自行评估并承担风险。")
                .title("风险提示")
                .danger();

            // 权限与运行状态栏
            ui.card().w_fill().py(12).children(|ui| {
                ui.row().w_fill().justify_between().items_center().children(|ui| {
                    ui.row().gap(10).items_center().children(|ui| {
                        ui.text("权限状态：").font_semibold().text_sm();
                        ui.badge(if elevated { "管理员权限已就绪" } else { "未提权（注入游戏需管理员权限）" })
                            .tone(if elevated { cpui::Tone::Success } else { cpui::Tone::Warning });
                    });
                    if !elevated && ui.button("以管理员身份重启本工具").outline().small().icon(IconName::ShieldCheck).clicked() {
                        let _ = injector::relaunch_elevated();
                    }
                });

                ui.row().w_fill().gap(8).items_center().mt(6).children(|ui| {
                    ui.text("解锁器 DLL 路径：").text_sm().muted();
                    changed |= ui.text_input(&mut self.unlocker_options.dll_path)
                        .placeholder("留空则自动查找 native/UnlockerIsland.dll")
                        .w_fill()
                        .mono()
                        .changed();
                    if ui.button("检测 DLL").outline().small().clicked() {
                        match injector::resolve_unlocker_dll(&self.unlocker_options.dll_path) {
                            Ok(p) => { ui.toast("找到解锁器 DLL").description(p.display().to_string()).success(); }
                            Err(e) => { ui.toast("未找到 DLL").description(e.to_string()).danger(); }
                        }
                    }
                    if ui.button("恢复默认路径").ghost().small().clicked() {
                        self.unlocker_options.dll_path.clear();
                        changed = true;
                    }
                });
            });

            // 四组开关卡片
            ui.grid(320.0).w_fill().gap(14).items_start().children(|ui| {
                // 卡 1：帧率解锁
                ui.card().w_fill().children(|ui| {
                    ui.row().w_fill().justify_between().items_center().children(|ui| {
                        ui.heading("帧率解锁");
                        ui.badge("Unlock FPS").primary();
                    });
                    changed |= ui.switch(&mut self.unlocker_options.enable_fps, "启用自定义目标帧率").changed();
                    ui.row().w_fill().gap(10).items_center().children(|ui| {
                        ui.text("目标帧率").text_sm().muted();
                        changed |= ui.number_input(&mut self.unlocker_options.target_fps, 15..=2000).step(10).w(110).changed();
                        ui.slider(&mut self.unlocker_options.target_fps, 30..=500).changed();
                    });
                    ui.text("角色界面锁帧已 Hook GetFrameCount，滑块和自定义帧率直接生效。").text_sm().muted();

                    ui.separator();
                    changed |= ui.switch(&mut self.unlocker_options.background_fps_enabled, "后台降帧（切到其它窗口时省电）").changed();
                    ui.row().w_fill().gap(10).items_center().children(|ui| {
                        ui.text("后台目标帧率").text_sm().muted();
                        changed |= ui.number_input(&mut self.unlocker_options.background_target_fps, 1..=240).step(5).w(110).changed();
                    });
                });

                // 卡 2：FOV 与画面
                ui.card().w_fill().children(|ui| {
                    ui.row().w_fill().justify_between().items_center().children(|ui| {
                        ui.heading("视野与画面渲染");
                        ui.badge("FOV & Graphics").primary();
                    });
                    changed |= ui.switch(&mut self.unlocker_options.enable_fov, "自定义视野 (FOV)").changed();
                    ui.row().w_fill().gap(10).items_center().children(|ui| {
                        ui.text(format_args!("FOV: {:.1}", self.unlocker_options.target_fov)).text_sm().muted().w(110);
                        changed |= ui.slider(&mut self.unlocker_options.target_fov, 30.0_f32..=170.0_f32).step(1.0).changed();
                    });
                    changed |= ui.switch(&mut self.unlocker_options.disable_player_perspective, "抗透视（镜头拉近不消失）").changed();
                    changed |= ui.switch(&mut self.unlocker_options.disable_fog, "去除环境雾气 (DisableFog)").changed();
                    changed |= ui.switch(&mut self.unlocker_options.disable_dive_mosaic, "去除水下潜泳马赛克").changed();
                    changed |= ui.switch(&mut self.unlocker_options.hide_grass, "隐藏部分草地渲染（除草）").changed();
                });

                // 卡 3：界面与交互
                ui.card().w_fill().children(|ui| {
                    ui.row().w_fill().justify_between().items_center().children(|ui| {
                        ui.heading("界面与交互优化");
                        ui.badge("UI & QoL").primary();
                    });
                    changed |= ui.switch(&mut self.unlocker_options.remove_open_team_progress, "移除多人队伍准备进度限制（快速进队）").changed();
                    changed |= ui.switch(&mut self.unlocker_options.hide_quest_banner, "隐藏地图任务横幅提示").changed();
                    changed |= ui.switch(&mut self.unlocker_options.disable_event_camera_move, "禁用剧情事件强制镜头移动").changed();
                    changed |= ui.switch(&mut self.unlocker_options.disable_show_damage_text, "关闭伤害数字显示（美化/截图）").changed();
                    changed |= ui.switch(&mut self.unlocker_options.fast_skip_talk, "快速跳过对话冷却").changed();
                    changed |= ui.switch(&mut self.unlocker_options.display_paimon, "常驻显示派蒙跟随").changed();
                    changed |= ui.switch(&mut self.unlocker_options.legacy_paimon_menu, "恢复旧版派蒙菜单样式").changed();
                });

                // 卡 4：高级扩展
                ui.card().w_fill().children(|ui| {
                    ui.row().w_fill().justify_between().items_center().children(|ui| {
                        ui.heading("输入与高级功能");
                        ui.badge("Advanced").primary();
                    });
                    changed |= ui.switch(&mut self.unlocker_options.using_touch_screen, "强制启用触屏 UI 界面模式").changed();
                    changed |= ui.switch(&mut self.unlocker_options.gamepad_hot_switch, "手柄与键鼠输入无缝热切换").changed();
                    changed |= ui.switch(&mut self.unlocker_options.redirect_combine_entry, "地图合成图标重定向到合成台").changed();
                    changed |= ui.switch(&mut self.unlocker_options.redirect_catherine, "冒险之证重定向打开凯瑟琳对话").changed();
                    changed |= ui.switch(&mut self.unlocker_options.weak_map_check, "弱地图开启条件检查").changed();
                    changed |= ui.switch(&mut self.unlocker_options.clock_page_speed_up, "游戏内时钟调整界面加速").changed();
                    ui.row().w_fill().gap(8).items_center().mt(4).children(|ui| {
                        ui.text("合成台快捷键 VK 码").text_sm().muted();
                        changed |= ui.number_input(&mut self.unlocker_options.combine_hotkey, 0..=255).w(100).changed();
                    });
                    changed |= ui.switch(&mut self.unlocker_options.debug_mode, "开启 DLL 调试控制台（诊断输出）").changed();
                });
            });

            // 启动与注入控制卡
            let muted_bg = ui.theme().muted;
            ui.card().w_fill().children(|ui| {
                ui.heading("启动与注入控制");
                ui.text("注入模式使用原版 GameIslandInterop 机制：以 CREATE_SUSPENDED 挂起创建游戏进程，注入 UnlockerIsland.dll，通过命名共享内存实时同步以上配置，再恢复主线程。").text_sm().muted();

                if !self.unlocker_options.dll_path.trim().is_empty() {
                    if let Ok(p) = injector::resolve_unlocker_dll(&self.unlocker_options.dll_path) {
                        ui.column().p(8).rounded(6).bg(muted_bg).children(|ui| {
                            ui.text(format!("DLL: {}", p.display())).text_sm().mono();
                        });
                    }
                }

                let mut do_inject = false;
                let mut do_attach = false;
                let mut do_stop = false;
                ui.row().w_fill().gap(10).mt(8).items_center().children(|ui| {
                    if ui.button("挂起启动并注入游戏").primary().large().icon(IconName::Rocket).clicked() {
                        do_inject = true;
                    }
                    if ui.button("注入已运行的游戏进程").outline().large().icon(IconName::Zap).clicked() {
                        do_attach = true;
                    }
                    if ui.button("停止配置同步").danger().outline().clicked() {
                        do_stop = true;
                    }
                    if ui.button("打开游戏路径设置").link().small().clicked() {
                        self.page = super::Page::Launch;
                    }
                });

                if let Some(st) = &self.unlocker_status {
                    let state_c = if st.state == injector::IslandState::Started {
                        Color::hex(0x16a34a)
                    } else if st.state == injector::IslandState::Error {
                        Color::hex(0xdc2626)
                    } else {
                        ui.theme().accent
                    };
                    let border_c = ui.theme().border;
                    ui.column().w_fill().p(12).gap(4).rounded(8).border(1, border_c).mt(8).children(|ui| {
                        ui.row().w_fill().justify_between().items_center().children(|ui| {
                            ui.row().gap(10).items_center().children(|ui| {
                                ui.badge(if st.running { "运行中" } else { "未运行" }).tone(if st.running { cpui::Tone::Success } else { cpui::Tone::Neutral });
                                ui.text(&st.state_label).font_semibold().text_color(state_c);
                            });
                            ui.text(format_args!("进程 PID: {}  ·  游戏内 UID: {}", st.process_id, if st.uid > 0 { st.uid.to_string() } else { "-".into() })).text_sm().muted();
                        });
                        ui.text(&st.message).text_sm().muted();
                        ui.text(format_args!("共享内存 ABI 尺寸校验：{}/320 字节", st.size)).text_sm().muted();
                    });
                    if st.running {
                        ui.request_repaint_after(Duration::from_millis(500));
                    }
                } else if !self.injection_status_text.is_empty() {
                    ui.text(&self.injection_status_text).text_sm().muted().mt(6);
                }

                if do_inject {
                    if self.settings.launch.game_exe_path.trim().is_empty() {
                        ui.toast("请先在“游戏启动”页设置游戏可执行文件路径").warning();
                    } else {
                        self.unlocker_options.enabled = true;
                        self.save_unlocker_options();
                        self.injection_status_text = "正在挂起启动游戏并注入 DLL...".into();
                        self.bridge.start_inject_game(ui.waker(), self.settings.launch.clone(), self.unlocker_options.clone());
                        ui.toast("正在启动游戏并注入 UnlockerIsland...").primary();
                    }
                }
                if do_attach {
                    self.unlocker_options.enabled = true;
                    self.save_unlocker_options();
                    self.injection_status_text = "正在向运行中的游戏进程附加注入...".into();
                    self.bridge.start_attach_inject(ui.waker(), self.settings.launch.clone(), self.unlocker_options.clone());
                    ui.toast("正在附加注入到游戏进程...").primary();
                }
                if do_stop {
                    self.bridge.stop_injection();
                    self.injection_running = false;
                    self.injection_status_text = "已停止共享内存配置同步".into();
                    ui.toast("已停止配置同步").success();
                }
            });
        });

        if changed {
            self.save_unlocker_options();
        }
        self.sync_live_unlocker_config();
    }
}
