//! 启动游戏页（胡桃 2.0.2.0 `LaunchGamePage` 三标签布局）：
//! 顶栏「游戏选项 / 自定义启动 / 注入选项」+ 右侧启动预设与常用操作工具栏；
//! 「游戏选项」为版本卡、服务器、登录与启动参数展开面板；
//! 「自定义启动」为用户自定义程序与延时启动列表；
//! 「注入选项」为「注入」总开关 + 三列热开关/参数网格。

use std::path::PathBuf;

use cpui::{Color, FileDialog, IconName, Sizing, Style, Ui};

use super::{scroll_gutter, Page, SnapAnaApp};
use crate::injector;
use crate::launcher::version::{infer_installed_version, RemoteVersionState};
use crate::launcher::{
    build_arguments, detect_common_game_paths, format_preview, open_official_launcher,
    resolve_game_executable, LaunchSchemeKind, COMBINE_HOTKEYS, PLATFORM_TYPES,
};

const SWITCH_DISCLAIMER: &str = "本软件及注入功能属于《米哈游用户协议》第十条第二款规定的“插件、外挂或非经合法授权的第三方工具/服务”，您需要自行承担因使用内容而引起的所有风险，本软件无法且不会对您因前述风险而导致的任何损失或损害承担责任。\n出于安全因素考虑，我们有权不经向您特别通知而对软件及相关功能进行更新，或者对软件的部分功能效果进行改变或限制。";

const FPS_TEACHING_TIP: &str = "若在启用此功能后帧率无法超过 60/显示器帧率 但其他功能正常，那么这一定不是软件 BUG，不要向我们反馈。请自行检查 游戏设置/显卡驱动设置/显示器设置 中是否未关闭（包括但不限于）垂直同步，最大帧率限制，智能插帧等功能。若使用过远程控制软件（ToDesk、向日葵、Parsec 等）或虚拟显示适配器，也请一并排查——此类软件常自带帧率或垂直同步类限制，容易被忽略。";

#[derive(Debug, Default)]
struct LaunchActions {
    launch_game: bool,
    inject_launch: bool,
    inject_attach: bool,
    kill_game: bool,
    open_screenshots: bool,
    pick_game_exe: bool,
    pick_custom_program: bool,
    pick_bettergi: bool,
    pick_delayed_for: Option<usize>,
    add_delayed: bool,
    remove_delayed: Option<usize>,
    delayed_dirty: bool,
    launch_custom: bool,
    launch_delayed: bool,
    convert_server: bool,
    create_game_shortcut: bool,
    clear_readonly: bool,
    save_preset: bool,
    delete_preset: bool,
    apply_preset: Option<usize>,
    apply_preset_now: bool,
    copy_args: bool,
}

/// 带「标题 + 副标题」的设置行，右侧放置控件。与原版 `SettingsCard` 对齐。
fn settings_row<R>(
    ui: &mut Ui<'_>,
    title: &str,
    desc: &str,
    control: impl FnOnce(&mut Ui<'_>) -> R,
) -> R {
    let (out, _) = ui
        .flow()
        .w_fill()
        .items_center()
        .gap(12)
        .py(8)
        .children_with_response(|ui| {
            ui.column()
                .w(Sizing::Grow(1.0))
                .min_w(0)
                .gap(3)
                .children(|ui| {
                    ui.text(title).font_medium().w_fill();
                    if !desc.is_empty() {
                        ui.text(desc).text_sm().muted().w_fill();
                    }
                });
            control(ui)
        });
    out
}

/// 开关行右侧的「轨道 + 开/关文字」开关，无障碍名称设为标题，便于键盘与辅助工具识别。
fn labeled_switch(
    ui: &mut Ui<'_>,
    value: &mut bool,
    title: &str,
    on_text: &str,
    off_text: &str,
    tooltip: &str,
) -> bool {
    let label = if *value { on_text } else { off_text };
    let mut sw = ui.switch(value, label).aria_label(title);
    if !tooltip.is_empty() {
        sw = sw.tooltip(tooltip);
    }
    sw.changed()
}

fn grid_toggle_changed(
    ui: &mut Ui<'_>,
    value: &mut bool,
    title: &str,
    on_text: &str,
    off_text: &str,
    tooltip: &str,
    info_tip: &str,
) -> bool {
    let mut changed = false;
    ui.column()
        .w_fill()
        .gap(6)
        .py(3)
        .items_start()
        .children(|ui| {
            ui.row().items_center().gap(6).children(|ui| {
                ui.text(title).font_medium();
                if !info_tip.is_empty() {
                    let accent = ui.theme().accent;
                    ui.icon(IconName::Info)
                        .size(14)
                        .text_color(accent)
                        .tooltip(info_tip);
                }
            });
            changed = labeled_switch(ui, value, title, on_text, off_text, tooltip);
        });
    changed
}

/// 原版 `NumberBox`（`SpinButtonPlacementMode="Inline"`）外观：外框输入框内右侧上下小箭头步进。
/// 草稿字符串存放在 `drafts`（按字段名索引），保证连续输入多个字符不会被每帧重置。
fn inline_number_box<N: cpui::Num>(
    ui: &mut Ui<'_>,
    value: &mut N,
    range: std::ops::RangeInclusive<N>,
    step: N,
    decimals: usize,
    aria: &str,
    tooltip: &str,
    drafts: &mut std::collections::HashMap<String, String>,
) -> bool {
    let lo = *range.start();
    let hi = *range.end();
    let step_f = step.to_f64();
    let formatted = format_number(*value, decimals);
    let mut text = drafts
        .get(aria)
        .cloned()
        .unwrap_or_else(|| formatted.clone());

    let mut step_delta = 0.0;
    let mut step_clicked = false;
    let mut focused = false;
    let border_c = ui.theme().border;
    let bg = ui.theme().surface;
    let ring_c = ui.theme().ring;

    ui.container(
        Style::row()
            .w_fill()
            .h(48.0)
            .bg(bg)
            .border(1, border_c)
            .rounded(6)
            .items_center()
            .px(10)
            .gap(4),
    )
    .focus_within(|st| st.ring(2, ring_c))
    .children(|ui| {
        let mut inp = ui
            .text_input(&mut text)
            .unframed()
            .w_fill()
            .aria_label(aria);
        if !tooltip.is_empty() {
            inp = inp.tooltip(tooltip);
        }
        let resp = inp.response();
        focused = resp.focused();
        if focused {
            if ui.key_pressed_on(&resp, cpui::Key::Up) {
                step_delta = step_f;
                step_clicked = true;
            } else if ui.key_pressed_on(&resp, cpui::Key::Down) {
                step_delta = -step_f;
                step_clicked = true;
            }
        }

        ui.column().w(24.0).gap(0).children(|ui| {
            if ui
                .button("")
                .ghost()
                .small()
                .icon(IconName::ChevronUp)
                .icon_only()
                .w(24.0)
                .tooltip("增加数值")
                .aria_label(format!("增加 {aria}"))
                .clicked()
            {
                step_delta = step_f;
                step_clicked = true;
            }
            if ui
                .button("")
                .ghost()
                .small()
                .icon(IconName::ChevronDown)
                .icon_only()
                .w(24.0)
                .tooltip("减少数值")
                .aria_label(format!("减少 {aria}"))
                .clicked()
            {
                step_delta = -step_f;
                step_clicked = true;
            }
        });
    });

    if step_clicked {
        let next = (value.to_f64() + step_delta).clamp(lo.to_f64(), hi.to_f64());
        let next_v = N::from_f64(next);
        let changed = next_v != *value;
        *value = next_v;
        drafts.insert(aria.to_string(), format_number(next_v, decimals));
        return changed;
    }

    if !focused {
        // 未聚焦时始终以模型值为准（失焦格式化、外部重置同步）
        drafts.insert(aria.to_string(), formatted);
        return false;
    }

    if let Ok(parsed) = text.trim().parse::<f64>() {
        let clamped = parsed.clamp(lo.to_f64(), hi.to_f64());
        let v = N::from_f64(clamped);
        if v != *value {
            *value = v;
            drafts.insert(aria.to_string(), text);
            return true;
        }
    }
    drafts.insert(aria.to_string(), text);
    false
}

fn format_number<N: cpui::Num>(v: N, decimals: usize) -> String {
    if decimals == 0 {
        format!("{:.0}", v.to_f64())
    } else {
        format!("{:.*}", decimals, v.to_f64())
    }
}

/// 三列网格中的数值输入单元（标题在上，右侧内嵌上下箭头的输入框在下）。
fn grid_number<N: cpui::Num>(
    ui: &mut Ui<'_>,
    value: &mut N,
    title: &str,
    range: std::ops::RangeInclusive<N>,
    step: N,
    decimals: usize,
    enabled: bool,
    tooltip: &str,
    drafts: &mut std::collections::HashMap<String, String>,
) -> bool {
    let mut changed = false;
    ui.column()
        .w_fill()
        .gap(4)
        .py(4)
        .items_start()
        .children(|ui| {
            ui.text(title).font_medium();
            // 三列网格单列宽度随窗口变化（最小约 250px），步进框必须跟随网格列宽而非写死 380
            ui.container(Style::row().w_fill().max_w(380.0))
                .disabled(!enabled)
                .children(|ui| {
                    changed =
                        inline_number_box(ui, value, range, step, decimals, title, tooltip, drafts);
                });
        });
    changed
}

/// 三列网格中的下拉选择单元（标题在上，下拉框在下）。
fn grid_select<V: PartialEq + Clone>(
    ui: &mut Ui<'_>,
    value: &mut V,
    options: &[(V, &str)],
    title: &str,
    tooltip: &str,
) -> bool {
    let mut changed = false;
    ui.column()
        .w_fill()
        .gap(6)
        .py(3)
        .items_start()
        .children(|ui| {
            ui.text(title).font_medium();
            ui.container(Style::row().w(160.0)).children(|ui| {
                changed = ui
                    .select(value, options)
                    .w_fill()
                    .aria_label(title)
                    .tooltip(tooltip)
                    .changed();
            });
        });
    changed
}

/// 分隔线（宽度撑满，1px 边框色）。
fn divider(ui: &mut Ui<'_>) {
    ui.container(Style::default().w_fill().h(1.0).bg(ui.theme().border))
        .children(|_| {});
}

/// 版本卡下方的操作项（对应原版 `AppBarButton`：图标在上、文字在下）。
/// 整块区域可点击；真正的按钮提供键盘焦点、无障碍名称与禁用状态，禁用时仍可聚焦。
/// 禁用的按钮自身不响应悬停，因此在整块区域上挂 tooltip，让鼠标用户也能看到不可用的原因。
/// 返回是否被点击。
fn package_action(
    ui: &mut Ui<'_>,
    label: &str,
    icon: IconName,
    enabled: bool,
    loading: bool,
    tooltip: &str,
) -> bool {
    let muted = ui.theme().muted_foreground;
    let (clicked, area) = ui
        .column()
        .items_center()
        .gap(2)
        .children_with_response(|ui| {
            let clicked = ui
                .button("")
                .ghost()
                .icon(icon)
                .icon_only()
                .aria_label(label)
                .tooltip(tooltip)
                .loading(loading)
                .disabled(!enabled)
                .focusable_when_disabled(true)
                .clicked();
            if enabled {
                ui.text(label).text_sm();
            } else {
                ui.text(label).text_sm().text_color(muted);
            }
            clicked
        });
    if !enabled {
        ui.tooltip(&area, tooltip);
    }
    enabled && (clicked || area.clicked())
}

/// 按钮不可用时 tooltip 给出的原因；`none` 是已取到远程版本但没有可用项时的说明。
fn unavailable_reason(state: &RemoteVersionState, none: &str) -> String {
    match state {
        RemoteVersionState::Loading => "正在获取最新版本".to_string(),
        RemoteVersionState::Loaded(_) => none.to_string(),
        RemoteVersionState::Unknown | RemoteVersionState::Failed(_) => {
            "未获取到最新版本，点击「刷新版本」重试".to_string()
        }
    }
}

/// 打开官方启动器并提示用户在启动器内完成对应操作（修复 / 更新 / 预下载由启动器执行）。
fn open_launcher_for(ui: &mut Ui<'_>, scheme: LaunchSchemeKind, hint: &str) {
    match open_official_launcher(scheme) {
        Ok(()) => {
            ui.toast("已打开官方启动器").description(hint).success();
        }
        Err(e) => {
            ui.toast("打开官方启动器失败")
                .description(e.to_string())
                .warning();
        }
    }
}

fn open_explorer_folder(path: &std::path::Path) -> Result<(), String> {
    std::fs::create_dir_all(path).map_err(|e| format!("无法创建目录 {}：{e}", path.display()))?;
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        std::process::Command::new("explorer")
            .arg(path)
            .creation_flags(0x0800_0000)
            .spawn()
            .map_err(|e| format!("打开文件夹失败：{e}"))?;
        Ok(())
    }
    #[cfg(not(windows))]
    {
        let _ = path;
        Err("仅 Windows 支持打开资源管理器".into())
    }
}

impl SnapAnaApp {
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

    /// 本地安装版本：config.ini 与 ScriptVersion 一致（或其一缺失）时取值，否则为 `None`。
    pub fn installed_version(&self) -> Option<String> {
        let exe = resolve_game_executable(
            &self.settings.launch.game_exe_path,
            self.settings.launch.scheme,
        )
        .ok()?;
        let info = crate::launcher::read_local_game_info(&exe);
        infer_installed_version(info.1.as_deref(), info.2.as_deref())
    }

    /// 首次进入游戏选项（或切换服务器后）自动查询一次远程版本；离线模式与云·原神不查询。
    fn ensure_remote_versions(&mut self, ui: &mut Ui<'_>) {
        let scheme = self.settings.launch.scheme;
        if self.remote_versions_scheme != Some(scheme) {
            self.remote_versions_scheme = Some(scheme);
            self.remote_versions = RemoteVersionState::Unknown;
        }
        if self.offline_mode
            || scheme.game_id().is_none()
            || self.remote_versions != RemoteVersionState::Unknown
        {
            return;
        }
        self.remote_versions = RemoteVersionState::Loading;
        self.bridge
            .start_fetch_remote_versions(ui.waker(), scheme, false);
    }

    /// 「刷新版本」：重新查询启动器接口中的最新版本（本地版本每帧从游戏目录读取）。
    fn refresh_versions(&mut self, ui: &mut Ui<'_>) {
        let scheme = self.settings.launch.scheme;
        if self.offline_mode {
            ui.toast("离线模式下不会请求网络").warning();
        } else if scheme.game_id().is_none() {
            ui.toast("云·原神没有本地游戏版本信息").warning();
        } else {
            self.remote_versions = RemoteVersionState::Loading;
            self.bridge
                .start_fetch_remote_versions(ui.waker(), scheme, true);
        }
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
        if let Some(paths) = ui.file_dialog_result("pick-game-dir") {
            if let Some(dir) = paths.first() {
                let preferred = match self.settings.launch.scheme {
                    crate::launcher::LaunchSchemeKind::CnOfficial => "YuanShen.exe",
                    _ => "GenshinImpact.exe",
                };
                let joined = if !dir.join(preferred).is_file() && dir.join("YuanShen.exe").is_file()
                {
                    dir.join("YuanShen.exe")
                } else {
                    dir.join(preferred)
                };
                self.settings.launch.game_exe_path = joined.display().to_string();
                self.save_settings();
            }
        }
        if let Some(paths) = ui.file_dialog_result("pick-custom-program") {
            if let Some(p) = paths.first() {
                self.settings.launch.custom_program_path = p.display().to_string();
                self.save_settings();
            }
        }
        if let Some(paths) = ui.file_dialog_result("pick-bettergi") {
            if let Some(p) = paths.first() {
                self.settings.automation.bettergi_path = p.display().to_string();
                self.save_settings();
                ui.toast("BetterGI 路径已保存").success();
            }
        }
        if let Some(idx) = self.delayed_pick_index {
            if let Some(paths) = ui.file_dialog_result("pick-delayed-program") {
                if let Some(p) = paths.first() {
                    if let Some(entry) = self.launch_delayed.entries.get_mut(idx) {
                        entry.path = p.display().to_string();
                        if entry.name.trim().is_empty() {
                            entry.name = p
                                .file_stem()
                                .map(|s| s.to_string_lossy().into_owned())
                                .unwrap_or_default();
                        }
                    }
                    let cfg = self.launch_delayed.clone();
                    let _ = self
                        .db
                        .with_conn(|c| crate::launcher::extras::save_delayed_config(c, &cfg));
                }
            }
            self.delayed_pick_index = None;
        }

        let mut act = LaunchActions::default();
        let tab_options = [
            (0usize, "游戏选项"),
            (1usize, "自定义启动"),
            (2usize, "注入选项"),
        ];

        ui.column().w_fill().h_fill().children(|ui| {
            // ── 顶部标签栏 + 右侧工具栏（对应原版 Pivot + RightHeader） ──
            // 外层 px(16).pt(12) 留出与侧边栏和下方内容区一致的外边距（卡片自身的 px/py 是内边距，不能防止外框贴边）
            ui.container(Style::default().w_fill().px(16).pt(12).pb(4))
                .children(|ui| {
                    ui.card().w_fill().px(16).py(8).children(|ui| {
                        // 使用 flow 自适应折行，避免固定宽度在窗口变窄或系统文本放大时裁切标签与按钮
                        ui.flow().w_fill().items_center().gap(10).children(|ui| {
                            ui.tabs(&mut self.launch_tab, &tab_options).line();
                            let mut preset_idx = self.selected_preset_index.unwrap_or(usize::MAX);
                            let opts: Vec<(usize, String)> =
                                std::iter::once((usize::MAX, "启动预设".to_string()))
                                    .chain(
                                        self.launch_presets
                                            .iter()
                                            .enumerate()
                                            .map(|(i, p)| (i, p.name.clone())),
                                    )
                                    .collect();
                            if ui
                                .select(&mut preset_idx, &opts)
                                .w(160)
                                .aria_label("启动预设")
                                .changed()
                            {
                                if preset_idx != usize::MAX {
                                    act.apply_preset = Some(preset_idx);
                                }
                            }
                            if ui
                                .button("")
                                .outline()
                                .small()
                                .icon(IconName::Settings)
                                .icon_only()
                                .aria_label("管理启动预设与命令行")
                                .tooltip("管理启动预设与命令行")
                                .clicked()
                            {
                                ui.open_dialog("launch-presets-manager");
                            }
                            ui.vertical_separator();
                            if ui
                                .button("打开截图文件夹")
                                .ghost()
                                .small()
                                .icon(IconName::FolderOpen)
                                .clicked()
                            {
                                act.open_screenshots = true;
                            }
                            if ui
                                .button("选择游戏路径")
                                .ghost()
                                .small()
                                .icon(IconName::Folder)
                                .clicked()
                            {
                                act.pick_game_exe = true;
                            }
                            if ui
                                .button("结束进程")
                                .ghost()
                                .small()
                                .icon(IconName::Stop)
                                .disabled(!self.game_running)
                                .clicked()
                            {
                                act.kill_game = true;
                            }
                            ui.vertical_separator();
                            if ui
                                .button("启动游戏")
                                .primary()
                                .small()
                                .icon(IconName::Play)
                                .disabled(self.game_running)
                                .clicked()
                            {
                                act.launch_game = true;
                            }
                        });
                    });
                });

            match self.launch_tab {
                0 => self.render_game_options(ui, &mut act),
                1 => self.render_custom_start(ui, &mut act),
                _ => self.render_injection_options(ui, &mut act),
            }
        });

        self.handle_launch_dialogs_and_actions(ui, act);
    }

    // ════════════════════════════════════════════════════════════════════
    // 标签 0：游戏选项
    // ════════════════════════════════════════════════════════════════════
    fn render_game_options(&mut self, ui: &mut Ui<'_>, act: &mut LaunchActions) {
        let mut version_info: (
            Option<String>,
            Option<String>,
            Option<String>,
            Option<u32>,
            Option<u32>,
        ) = (None, None, None, None, None);
        if let Ok(exe) = resolve_game_executable(
            &self.settings.launch.game_exe_path,
            self.settings.launch.scheme,
        ) {
            version_info = crate::launcher::read_local_game_info(&exe);
        }
        self.ensure_remote_versions(ui);

        let scheme = self.settings.launch.scheme;
        let local = infer_installed_version(version_info.1.as_deref(), version_info.2.as_deref());
        let remote = self.remote_versions.loaded();
        let update_available = remote.is_some_and(|v| v.has_update(local.as_deref()));
        let predownload_available = remote.is_some_and(|v| v.has_predownload(local.as_deref()));
        let loading = self.remote_versions == RemoteVersionState::Loading;
        let (latest_text, latest_tip) = match &self.remote_versions {
            RemoteVersionState::Unknown => ("最新版本: 未获取".to_string(), None),
            RemoteVersionState::Loading => ("最新版本: 获取中…".to_string(), None),
            RemoteVersionState::Loaded(v) => (
                format!("最新版本: {}", v.latest.as_deref().unwrap_or("未知")),
                None,
            ),
            RemoteVersionState::Failed(e) => ("最新版本: 获取失败".to_string(), Some(e.clone())),
        };
        let update_tip = if update_available {
            format!(
                "打开官方启动器，更新到 {}",
                remote
                    .and_then(|v| v.latest.as_deref())
                    .unwrap_or("最新版本")
            )
        } else {
            unavailable_reason(&self.remote_versions, "没有可用的游戏更新")
        };
        let predownload_tip = if predownload_available {
            format!(
                "{} 版本预下载已开启，点击打开官方启动器",
                remote
                    .and_then(|v| v.predownload.as_deref())
                    .unwrap_or_default()
            )
        } else {
            unavailable_reason(&self.remote_versions, "暂无预下载")
        };

        scroll_gutter(ui).fill().px(16).pt(14).pb(20).gap(12).children(|ui| {
            // ── 第一行：本地版本卡 + 服务器 / 登录 / 快捷方式 ──
            ui.row().w_fill().items_start().gap(14).children(|ui| {
                ui.card()
                    .w(Sizing::Grow(1.0))
                    .min_w(260.0)
                    .max_w(360.0)
                    .gap(10)
                    .children(|ui| {
                    ui.row().gap(12).items_center().children(|ui| {
                        if let Some(bmp) = super::assets::bitmap("game:icon") {
                            ui.image(&bmp).size(44.0, 44.0);
                        }
                        ui.column().gap(2).w_fill().children(|ui| {
                            ui.text(format!("本地版本: {}", local.as_deref().unwrap_or("未知")));
                            match latest_tip {
                                Some(tip) => {
                                    ui.text(latest_text).text_sm().muted().tooltip(tip);
                                }
                                None => {
                                    ui.text(latest_text).text_sm().muted();
                                }
                            }
                            let cfg_v = version_info.1.as_deref().unwrap_or("未知");
                            let sc_v = version_info.2.as_deref().unwrap_or("未知");
                            ui.row().items_center().gap(4).children(|ui| {
                                ui.text(format!("安装配置版本: {cfg_v} · 游戏脚本版本: {sc_v}"))
                                    .text_sm()
                                    .muted()
                                    .line_clamp(1);
                            });
                        });
                        if ui
                            .button("")
                            .link()
                            .icon(IconName::ExternalLink)
                            .icon_only()
                            .tooltip("打开官方启动器")
                            .aria_label("打开官方启动器")
                            .clicked()
                        {
                            open_launcher_for(ui, scheme, "可在启动器内更新、修复或预下载游戏");
                        }
                    });
                    ui.row().w_fill().justify_between().items_center().pt(4).children(|ui| {
                        if package_action(
                            ui,
                            "刷新版本",
                            IconName::Refresh,
                            !loading,
                            loading,
                            "重新读取本地版本并查询最新版本",
                        ) {
                            self.refresh_versions(ui);
                        }
                        if package_action(
                            ui,
                            "修复游戏",
                            IconName::Wrench,
                            !loading,
                            false,
                            "打开官方启动器，在游戏设置中校验并修复游戏文件",
                        ) {
                            open_launcher_for(ui, scheme, "请在启动器内打开游戏设置并点击「修复游戏」");
                        }
                        if package_action(
                            ui,
                            "更新游戏",
                            IconName::UploadLine,
                            update_available,
                            false,
                            &update_tip,
                        ) {
                            open_launcher_for(ui, scheme, "请在启动器内更新游戏");
                        }
                        if package_action(
                            ui,
                            "预下载",
                            IconName::DownloadLine,
                            predownload_available,
                            false,
                            &predownload_tip,
                        ) {
                            open_launcher_for(ui, scheme, "请在启动器内开始预下载");
                        }
                    });
                });

                ui.column().w(Sizing::Grow(1.0)).min_w(0).gap(10).children(|ui| {
                    ui.card().w_fill().py(6).children(|ui| {
                        settings_row(ui, "服务器", "切换游戏服务器（国服 / 渠道服 / 国际服）", |ui| {
                            ui.row().gap(8).items_center().children(|ui| {
                                if ui.button("转换").outline().clicked() {
                                    act.convert_server = true;
                                }
                                let mut target = match self.settings.launch.scheme {
                                    crate::launcher::LaunchSchemeKind::CnBilibili => 1usize,
                                    crate::launcher::LaunchSchemeKind::OverseaOfficial => 2usize,
                                    _ => 0usize,
                                };
                                let opts = [
                                    (0usize, "官方服 | Official | Official"),
                                    (1usize, "渠道服 | Bili | Default"),
                                    (2usize, "国际服 | Official | Official"),
                                ];
                                if ui.select(&mut target, &opts).w(245).aria_label("目标服务器").changed() {
                                    self.settings.launch.scheme = match target {
                                        1 => crate::launcher::LaunchSchemeKind::CnBilibili,
                                        2 => crate::launcher::LaunchSchemeKind::OverseaOfficial,
                                        _ => crate::launcher::LaunchSchemeKind::CnOfficial,
                                    };
                                    self.save_settings();
                                }
                            });
                        });
                    });

                    ui.card().w_fill().py(6).children(|ui| {
                        let mut login_val = self.settings.launch.hoyolab_login_enabled;
                        let changed = settings_row(ui, "使用 米游社 / HoYoLAB 用户登录", "使用当前选中的 米游社 / HoYoLAB 用户登录，需要启用「启动参数」", |ui| {
                            labeled_switch(ui, &mut login_val, "使用 米游社 / HoYoLAB 用户登录", "开", "关", "启动时通过 stoken 获取 login_auth_ticket")
                        });
                        if changed {
                            self.settings.launch.hoyolab_login_enabled = login_val;
                            if login_val {
                                self.settings.launch.arguments_enabled = true;
                            }
                            self.save_settings();
                        }
                        divider(ui);
                        let has_cred = !self.settings.cookie.trim().is_empty() || !self.settings.uid_input.trim().is_empty();
                        settings_row(ui, "检测账号", "在游戏内切换账号，网络环境发生变化后需要重新手动检测", |ui| {
                            if ui.button("检测").outline().small().disabled(!has_cred).clicked() {
                                ui.open_dialog("launch-detect-account");
                            }
                        });
                    });

                    ui.card().w_fill().py(6).children(|ui| {
                        settings_row(ui, "Windows HDR", "充分利用支持高动态范围的显示器获得更亮、更生动、更精细的画面", |ui| {
                            let mut hdr_val = self.settings.launch.windows_hdr_enabled;
                            let changed = labeled_switch(ui, &mut hdr_val, "Windows HDR", "开", "关", "写入原神 Windows HDR 注册表项");
                            if changed {
                                self.settings.launch.windows_hdr_enabled = hdr_val;
                                self.save_settings();
                                let r = crate::launcher::apply_windows_hdr(self.settings.launch.scheme, hdr_val);
                                match r {
                                    Ok(()) => { ui.toast(if hdr_val { "已开启 Windows HDR（重启游戏生效）" } else { "已关闭 Windows HDR（重启游戏生效）" }).success(); }
                                    Err(e) => { ui.toast("写入 Windows HDR 设置失败").description(e.to_string()).warning(); }
                                }
                            }
                        });
                    });
                });
            });

            // ── 第二组：自动化任务、时长统计与本地工具卡 ──
            ui.card().w_fill().gap(0).py(4).children(|ui| {
                // 「自动化任务」：开关 + 展开项「BetterGI 路径」（对齐原版「联动」区第一行）
                ui.row().w_fill().items_center().gap(10).py(6).children(|ui| {
                    let mf = ui.theme().muted_foreground;
                    ui.icon(IconName::Keyboard).size(18).text_color(mf);
                    ui.column().w(Sizing::Grow(1.0)).min_w(0).gap(2).children(|ui| {
                        ui.text("自动化任务").font_medium();
                        ui.text("在游戏启动后尝试启动并使用 BetterGI 进行自动化任务")
                            .text_sm()
                            .muted();
                    });
                    let mut enabled = self.settings.automation.enabled;
                    if labeled_switch(ui, &mut enabled, "自动化任务", "开", "关", "") {
                        self.settings.automation.enabled = enabled;
                        self.save_settings();
                    }
                    let icon = if self.launch_automation_expanded {
                        IconName::ChevronUp
                    } else {
                        IconName::ChevronDown
                    };
                    if ui
                        .button("")
                        .ghost()
                        .small()
                        .icon(icon)
                        .icon_only()
                        .tooltip("展开或收起自动化任务")
                        .aria_label("展开或收起自动化任务")
                        .clicked()
                    {
                        self.launch_automation_expanded = !self.launch_automation_expanded;
                    }
                });
                if self.launch_automation_expanded {
                    divider(ui);
                    // 原版 SettingsExpanderHelper.IsItemsEnabled：总开关关闭时展开项不可用
                    ui.container(Style::default().w_fill())
                        .disabled(!self.settings.automation.enabled)
                        .children(|ui| {
                            ui.row()
                                .w_fill()
                                .items_center()
                                .gap(12)
                                .px(14)
                                .py(10)
                                .children(|ui| {
                                    let mf = ui.theme().muted_foreground;
                                    ui.icon(IconName::Folder).size(18).text_color(mf);
                                    ui.column()
                                        .w(Sizing::Grow(1.0))
                                        .min_w(0)
                                        .gap(3)
                                        .children(|ui| {
                                            ui.text("BetterGI 路径").font_medium();
                                            ui.text("手动指定 BetterGI 可执行文件路径，留空则使用默认 URI 协议启动")
                                                .text_sm()
                                                .muted();
                                        });
                                    ui.text_input(&mut self.settings.automation.bettergi_path)
                                        .w(320)
                                        .mono()
                                        .aria_label("BetterGI 路径")
                                        .changed()
                                        .then(|| self.save_settings());
                                    if ui
                                        .button("")
                                        .outline()
                                        .icon(IconName::FileOpen)
                                        .icon_only()
                                        .tooltip("选择 BetterGI 可执行文件")
                                        .aria_label("选择 BetterGI 可执行文件")
                                        .clicked()
                                    {
                                        act.pick_bettergi = true;
                                    }
                                });
                        });
                }
                divider(ui);
                ui.row().w_fill().items_center().gap(10).py(6).children(|ui| {
                    let mf = ui.theme().muted_foreground;
                    ui.icon(IconName::Clock).size(18).text_color(mf);
                    let total_h = self.playtime_stats.0 / 3600;
                    let total_m = (self.playtime_stats.0 % 3600) / 60;
                    ui.column().w_fill().gap(2).children(|ui| {
                        ui.text("时长统计").font_medium();
                        ui.text(format!(
                            "本地记录游戏时长：{total_h} 小时 {total_m} 分钟（共 {} 次会话）",
                            self.playtime_stats.1
                        ))
                        .text_sm()
                        .muted();
                    });
                    if let Some(secs) = self.playtime_tracker.current_session_secs() {
                        let ac = ui.theme().accent;
                        ui.text(format!(
                            "本次会话：{}",
                            crate::launcher::extras::PlaytimeTracker::format_hms(secs)
                        ))
                        .text_sm()
                        .text_color(ac);
                    }
                });
                divider(ui);
                let muted_bg = ui.theme().muted;
    let (_, shortcut_resp) = ui.row().w_fill().items_center().gap(12).px(14).py(10).hover(|st| st.bg(muted_bg)).children_with_response(|ui| {
                    let mf = ui.theme().muted_foreground;
                    ui.icon(IconName::ArrowUpRight).size(18).text_color(mf);
                    ui.column().w(Sizing::Grow(1.0)).min_w(0).gap(3).children(|ui| {
                        ui.text("在桌面上创建游戏启动快捷方式").font_medium();
                        ui.text("创建以管理员权限启动 Ana 并自动启动游戏的快捷方式（应用当前启动参数与注入配置）").text_sm().muted();
                    });
                    ui.icon(IconName::ChevronRight).size(14).text_color(mf);
                });
                if shortcut_resp.clicked() {
                    act.create_game_shortcut = true;
                }
                divider(ui);
                let (_, readonly_resp) = ui.row().w_fill().items_center().gap(12).px(14).py(10).hover(|st| st.bg(muted_bg)).children_with_response(|ui| {
                    let mf = ui.theme().muted_foreground;
                    ui.icon(IconName::ShieldCheck).size(18).text_color(mf);
                    ui.column().w(Sizing::Grow(1.0)).min_w(0).gap(3).children(|ui| {
                        ui.text("清除游戏目录只读属性").font_medium();
                        ui.text("清除游戏安装目录与文件的只读标志，避免官方启动器写入异常").text_sm().muted();
                    });
                    ui.icon(IconName::ChevronRight).size(14).text_color(mf);
                });
                if readonly_resp.clicked() {
                    act.clear_readonly = true;
                }
            });

            // ── 第三组：启动参数展开面板（对应原版 SettingsExpander「启动参数」） ──
            self.render_arguments_expander(ui, act);
        });
    }

    fn render_arguments_expander(&mut self, ui: &mut Ui<'_>, _act: &mut LaunchActions) {
        ui.card().w_fill().p(0).gap(0).children(|ui| {
            ui.flow()
                .w_fill()
                .items_center()
                .gap(12)
                .p(14)
                .children(|ui| {
                    let fg = ui.theme().foreground;
                    ui.icon(IconName::Braces).size(20).text_color(fg);
                    ui.column()
                        .w(Sizing::Grow(1.0))
                        .min_w(0)
                        .gap(3)
                        .children(|ui| {
                            ui.text("启动参数").font_medium();
                            ui.text("在游戏启动时修改其默认行为").text_sm().muted();
                        });
                    let mut enabled = self.settings.launch.arguments_enabled;
                    if labeled_switch(
                        ui,
                        &mut enabled,
                        "启用启动参数配置",
                        "开",
                        "关",
                        "启用后下方启动参数才会生效",
                    ) {
                        self.settings.launch.arguments_enabled = enabled;
                        self.save_settings();
                    }
                    let icon = if self.launch_args_expanded {
                        IconName::ChevronUp
                    } else {
                        IconName::ChevronDown
                    };
                    if ui
                        .button("")
                        .ghost()
                        .small()
                        .icon(icon)
                        .icon_only()
                        .tooltip("展开或收起启动参数")
                        .aria_label("展开或收起启动参数")
                        .clicked()
                    {
                        self.launch_args_expanded = !self.launch_args_expanded;
                    }
                });

            if self.launch_args_expanded {
                divider(ui);
                let dis = !self.settings.launch.arguments_enabled;
                ui.column().w_fill().p(14).pt(6).gap(0).children(|ui| {
                    ui.container(Style::default().w_fill())
                        .disabled(dis)
                        .children(|ui| {
                            // 与原版完全一致：开关轨道的状态即 -screen-fullscreen 1/0 的值
                            let mut exclusive = self.settings.launch.is_exclusive;
                            if settings_row(
                                ui,
                                "-window-mode exclusive",
                                "与游戏内浏览器不兼容，切屏等操作也能使游戏闪退",
                                |ui| {
                                    labeled_switch(
                                        ui,
                                        &mut exclusive,
                                        "-window-mode exclusive",
                                        "开",
                                        "关",
                                        "独占全屏模式",
                                    )
                                },
                            ) {
                                self.settings.launch.is_exclusive = exclusive;
                                self.save_settings();
                            }
                            divider(ui);

                            let mut fullscreen = self.settings.launch.is_fullscreen;
                            if settings_row(
                                ui,
                                "-screen-fullscreen",
                                "覆盖默认的全屏状态",
                                |ui| {
                                    labeled_switch(
                                        ui,
                                        &mut fullscreen,
                                        "-screen-fullscreen",
                                        "开",
                                        "关",
                                        "全屏模式",
                                    )
                                },
                            ) {
                                self.settings.launch.is_fullscreen = fullscreen;
                                self.save_settings();
                            }
                            divider(ui);

                            let mut borderless = self.settings.launch.is_borderless;
                            if settings_row(
                                ui,
                                "-popupwindow",
                                "将窗口创建为弹出窗口，不带框架",
                                |ui| {
                                    labeled_switch(
                                        ui,
                                        &mut borderless,
                                        "-popupwindow",
                                        "开",
                                        "关",
                                        "无边框窗口",
                                    )
                                },
                            ) {
                                self.settings.launch.is_borderless = borderless;
                                self.save_settings();
                            }
                            divider(ui);

                            // -platform_type：下拉框 + 开关
                            ui.row()
                                .w_fill()
                                .items_center()
                                .gap(12)
                                .py(8)
                                .children(|ui| {
                                    ui.column().w(Sizing::Grow(1.0)).min_w(0).gap(3).children(
                                        |ui| {
                                            ui.text("-platform_type").font_medium();
                                            ui.text(
                                                "选择平台类型，不同的类型会影响游戏如何呈现 UI",
                                            )
                                            .text_sm()
                                            .muted();
                                        },
                                    );
                                    ui.row().gap(10).items_center().children(|ui| {
                                        let mut plat = self.settings.launch.platform_type;
                                        let plat_opts: Vec<(u32, &str)> = PLATFORM_TYPES.to_vec();
                                        if ui
                                            .select(&mut plat, &plat_opts)
                                            .w(200)
                                            .aria_label("-platform_type 值")
                                            .disabled(!self.settings.launch.platform_type_enabled)
                                            .changed()
                                        {
                                            self.settings.launch.platform_type = plat;
                                            self.save_settings();
                                        }
                                        let mut on = self.settings.launch.platform_type_enabled;
                                        if labeled_switch(
                                            ui,
                                            &mut on,
                                            "-platform_type",
                                            "开",
                                            "关",
                                            "",
                                        ) {
                                            self.settings.launch.platform_type_enabled = on;
                                            self.save_settings();
                                        }
                                    });
                                });
                            divider(ui);

                            // 分辨率快捷设置（替换旧版的单按钮预设为下拉快捷设置）
                            ui.row()
                                .w_fill()
                                .items_center()
                                .gap(12)
                                .py(8)
                                .children(|ui| {
                                    ui.column().w(Sizing::Grow(1.0)).min_w(0).gap(3).children(
                                        |ui| {
                                            ui.text("分辨率").font_medium();
                                            ui.text(
                                                "快速切换到指定的分辨率，启动游戏以保存当前分辨率",
                                            )
                                            .text_sm()
                                            .muted();
                                        },
                                    );
                                    let presets: [(usize, &str); 6] = [
                                        (usize::MAX, "快捷设置分辨率"),
                                        (0, "1280 × 720"),
                                        (1, "1920 × 1080"),
                                        (2, "2560 × 1440"),
                                        (3, "3840 × 2160"),
                                        (4, "1600 × 900"),
                                    ];
                                    let mut sel = usize::MAX;
                                    if ui
                                        .select(&mut sel, &presets)
                                        .w(210)
                                        .aria_label("快捷设置分辨率")
                                        .changed()
                                    {
                                        let wh = match sel {
                                            0 => Some((1280, 720)),
                                            1 => Some((1920, 1080)),
                                            2 => Some((2560, 1440)),
                                            3 => Some((3840, 2160)),
                                            4 => Some((1600, 900)),
                                            _ => None,
                                        };
                                        if let Some((w, h)) = wh {
                                            self.settings.launch.width = w;
                                            self.settings.launch.height = h;
                                            self.settings.launch.width_enabled = true;
                                            self.settings.launch.height_enabled = true;
                                            self.save_settings();
                                        }
                                    }
                                });
                            divider(ui);

                            // -screen-width
                            ui.row()
                                .w_fill()
                                .items_center()
                                .gap(12)
                                .py(8)
                                .children(|ui| {
                                    ui.column().w(Sizing::Grow(1.0)).min_w(0).gap(3).children(
                                        |ui| {
                                            ui.text("-screen-width").font_medium();
                                            ui.text("覆盖默认屏幕宽度").text_sm().muted();
                                        },
                                    );
                                    ui.row().gap(10).items_center().children(|ui| {
                                        let mut w = self.settings.launch.width;
                                        if ui
                                            .number_input(&mut w, 320..=16384)
                                            .w(200)
                                            .aria_label("-screen-width 值")
                                            .disabled(!self.settings.launch.width_enabled)
                                            .changed()
                                        {
                                            self.settings.launch.width = w;
                                            self.save_settings();
                                        }
                                        let mut on = self.settings.launch.width_enabled;
                                        if labeled_switch(
                                            ui,
                                            &mut on,
                                            "-screen-width",
                                            "开",
                                            "关",
                                            "",
                                        ) {
                                            self.settings.launch.width_enabled = on;
                                            self.save_settings();
                                        }
                                    });
                                });
                            divider(ui);

                            // -screen-height
                            ui.row()
                                .w_fill()
                                .items_center()
                                .gap(12)
                                .py(8)
                                .children(|ui| {
                                    ui.column().w(Sizing::Grow(1.0)).min_w(0).gap(3).children(
                                        |ui| {
                                            ui.text("-screen-height").font_medium();
                                            ui.text("覆盖默认屏幕高度").text_sm().muted();
                                        },
                                    );
                                    ui.row().gap(10).items_center().children(|ui| {
                                        let mut h = self.settings.launch.height;
                                        if ui
                                            .number_input(&mut h, 200..=16384)
                                            .w(200)
                                            .aria_label("-screen-height 值")
                                            .disabled(!self.settings.launch.height_enabled)
                                            .changed()
                                        {
                                            self.settings.launch.height = h;
                                            self.save_settings();
                                        }
                                        let mut on = self.settings.launch.height_enabled;
                                        if labeled_switch(
                                            ui,
                                            &mut on,
                                            "-screen-height",
                                            "开",
                                            "关",
                                            "",
                                        ) {
                                            self.settings.launch.height_enabled = on;
                                            self.save_settings();
                                        }
                                    });
                                });
                            divider(ui);

                            // -monitor：识别显示器按钮 + 下拉框 + 开关
                            ui.row()
                                .w_fill()
                                .items_center()
                                .gap(12)
                                .py(8)
                                .children(|ui| {
                                    ui.column().w(Sizing::Grow(1.0)).min_w(0).gap(3).children(
                                        |ui| {
                                            ui.text("-monitor").font_medium();
                                            ui.text("在指定的显示器上运行").text_sm().muted();
                                        },
                                    );
                                    ui.row().gap(10).items_center().children(|ui| {
                                        if ui.button("识别显示器").outline().clicked() {
                                            ui.open_dialog("identify-monitors");
                                        }
                                        let mcount = crate::launcher::monitor_count().max(4);
                                        let opts: Vec<(u32, String)> = (1..=mcount)
                                            .map(|i| (i, format!("显示器 {i}")))
                                            .collect();
                                        let opts_ref: Vec<(u32, &str)> =
                                            opts.iter().map(|(k, v)| (*k, v.as_str())).collect();
                                        let mut m = self.settings.launch.monitor;
                                        if ui
                                            .select(&mut m, &opts_ref)
                                            .w(170)
                                            .aria_label("-monitor 值")
                                            .disabled(!self.settings.launch.monitor_enabled)
                                            .changed()
                                        {
                                            self.settings.launch.monitor = m;
                                            self.save_settings();
                                        }
                                        let mut on = self.settings.launch.monitor_enabled;
                                        if labeled_switch(ui, &mut on, "-monitor", "开", "关", "")
                                        {
                                            self.settings.launch.monitor_enabled = on;
                                            self.save_settings();
                                        }
                                    });
                                });
                        });
                });

                divider(ui);
                // 附加参数（兼容项目已有功能与 UI 测试）
                ui.column().w_fill().p(14).pt(10).gap(6).children(|ui| {
                    ui.text("附加参数").font_medium();
                    ui.text("按空格分隔，支持双引号包裹含空格的 token（不经 shell 解析）。")
                        .text_sm()
                        .muted();
                    ui.textarea(&mut self.settings.launch.extra_args)
                        .placeholder("例如：-force-d3d11\n或 login_auth_ticket=...")
                        .w_fill()
                        .multiline(2)
                        .mono()
                        .disabled(!self.settings.launch.arguments_enabled)
                        .changed()
                        .then(|| self.save_settings());
                    if ui.button("保存配置").outline().small().clicked() {
                        self.save_settings();
                        ui.toast("启动配置已保存").success();
                    }
                });
            }
        });
    }

    // ════════════════════════════════════════════════════════════════════
    // 标签 1：自定义启动
    // ════════════════════════════════════════════════════════════════════
    fn render_custom_start(&mut self, ui: &mut Ui<'_>, act: &mut LaunchActions) {
        scroll_gutter(ui)
            .fill()
            .px(16)
            .pt(14)
            .pb(20)
            .gap(12)
            .children(|ui| {
                ui.card().w_fill().py(8).children(|ui| {
                    ui.column().gap(3).children(|ui| {
                        ui.text("用户自定义程序启动").font_medium();
                        let ac = ui.theme().accent;
                        ui.text("自定义启动选项允许快速启动其他路径的程序")
                            .text_sm()
                            .text_color(ac);
                    });
                });

                ui.card().w_fill().gap(12).children(|ui| {
                    ui.row().gap(10).items_center().children(|ui| {
                        if ui
                            .button("启动自定义程序")
                            .primary()
                            .icon(IconName::Play)
                            .clicked()
                        {
                            act.launch_custom = true;
                        }
                        if ui
                            .button("启动延迟启动清单中程序")
                            .outline()
                            .icon(IconName::Clock)
                            .clicked()
                        {
                            act.launch_delayed = true;
                        }
                    });

                    ui.row()
                        .w_fill()
                        .items_center()
                        .gap(12)
                        .py(4)
                        .children(|ui| {
                            ui.column()
                                .w(Sizing::Grow(1.0))
                                .min_w(0)
                                .gap(4)
                                .children(|ui| {
                                    ui.text("选择启动程序").font_medium();
                                    ui.text("浏览可执行文件（.exe）作为自定义启动目标")
                                        .text_sm()
                                        .muted();
                                    ui.text_input(&mut self.settings.launch.custom_program_path)
                                        .placeholder("选择或输入 .exe 完整路径")
                                        .w_fill()
                                        .mono()
                                        .changed()
                                        .then(|| self.save_settings());
                                });
                            if ui.button("浏览").outline().icon(IconName::Folder).clicked() {
                                act.pick_custom_program = true;
                            }
                        });
                });

                // 延时启动程序列表
                ui.card().w_fill().gap(10).children(|ui| {
                    ui.row()
                        .w_fill()
                        .items_center()
                        .justify_between()
                        .children(|ui| {
                            ui.heading("延时启动程序列表");
                            ui.row().gap(8).children(|ui| {
                                if ui
                                    .button("")
                                    .outline()
                                    .small()
                                    .icon(IconName::Plus)
                                    .icon_only()
                                    .tooltip("添加延时启动程序")
                                    .aria_label("添加延时启动程序")
                                    .clicked()
                                {
                                    act.add_delayed = true;
                                }
                                if ui
                                    .button("")
                                    .outline()
                                    .small()
                                    .icon(IconName::Trash)
                                    .icon_only()
                                    .tooltip("删除最后一项")
                                    .aria_label("删除最后一项")
                                    .disabled(self.launch_delayed.entries.is_empty())
                                    .clicked()
                                {
                                    act.remove_delayed =
                                        self.launch_delayed.entries.len().checked_sub(1);
                                }
                            });
                        });

                    ui.row().w_fill().gap(12).items_center().children(|ui| {
                        ui.text("应用名").font_semibold().w(180.0);
                        ui.text("应用路径").font_semibold().w_fill();
                        ui.text("延迟（秒）").font_semibold().w(100.0);
                        ui.container(Style::row().w(72.0)).children(|_| {});
                    });
                    divider(ui);

                    if self.launch_delayed.entries.is_empty() {
                        ui.container(Style::default().py(8)).children(|ui| {
                            ui.text("暂无延时启动项，点击右上角 + 添加。")
                                .text_sm()
                                .muted();
                        });
                    }

                    for i in 0..self.launch_delayed.entries.len() {
                        ui.row()
                            .w_fill()
                            .gap(12)
                            .items_center()
                            .py(4)
                            .children(|ui| {
                                if let Some(entry) = self.launch_delayed.entries.get_mut(i) {
                                    if ui
                                        .text_input(&mut entry.name)
                                        .w(180)
                                        .aria_label(format!("应用名 {}", i + 1))
                                        .changed()
                                    {
                                        act.delayed_dirty = true;
                                    }
                                    ui.row().w_fill().gap(4).items_center().children(|ui| {
                                        if ui
                                            .text_input(&mut entry.path)
                                            .w_fill()
                                            .mono()
                                            .aria_label(format!("应用路径 {}", i + 1))
                                            .changed()
                                        {
                                            act.delayed_dirty = true;
                                        }
                                        if ui
                                            .button("")
                                            .ghost()
                                            .small()
                                            .icon(IconName::Folder)
                                            .icon_only()
                                            .tooltip("浏览延时程序")
                                            .aria_label(format!("浏览延时程序 {}", i + 1))
                                            .clicked()
                                        {
                                            act.pick_delayed_for = Some(i);
                                        }
                                    });
                                    if ui
                                        .number_input(&mut entry.delay_seconds, 0..=3600)
                                        .w(100)
                                        .aria_label(format!("延迟秒数 {}", i + 1))
                                        .changed()
                                    {
                                        act.delayed_dirty = true;
                                    }
                                    if ui
                                        .button("删除")
                                        .ghost()
                                        .small()
                                        .aria_label(format!("删除第 {} 项", i + 1))
                                        .clicked()
                                    {
                                        act.remove_delayed = Some(i);
                                    }
                                }
                            });
                    }
                });

                // 连带启动
                ui.card().w_fill().gap(0).py(4).children(|ui| {
                    ui.column().gap(3).py(6).children(|ui| {
                        ui.text("连带启动").font_medium();
                        ui.text("设置不同位置的启动是否触发延迟启动")
                            .text_sm()
                            .muted();
                    });
                    divider(ui);
                    let mut c1 = self.launch_delayed.co_start_custom;
                    if settings_row(ui, "启动自定义程序时触发延迟启动", "", |ui| {
                        labeled_switch(ui, &mut c1, "启动自定义程序时触发延迟启动", "开", "关", "")
                    }) {
                        self.launch_delayed.co_start_custom = c1;
                        act.delayed_dirty = true;
                    }
                    divider(ui);
                    let mut c2 = self.launch_delayed.co_start_game;
                    if settings_row(ui, "启动游戏时触发延迟启动", "", |ui| {
                        labeled_switch(ui, &mut c2, "启动游戏时触发延迟启动", "开", "关", "")
                    }) {
                        self.launch_delayed.co_start_game = c2;
                        act.delayed_dirty = true;
                    }
                });
            });
    }

    // ════════════════════════════════════════════════════════════════════
    // 标签 2：注入选项（严格对齐原版三列网格）
    // ════════════════════════════════════════════════════════════════════
    pub fn render_unlocker(&mut self, ui: &mut Ui<'_>) {
        // 直接切到「启动游戏 → 注入选项」标签，保证旧入口渲染一致布局
        self.render_launch_tab_direct(ui, 2);
    }

    fn render_launch_tab_direct(&mut self, ui: &mut Ui<'_>, tab: usize) {
        self.refresh_presets_once();
        self.launch_tab = tab;
        ui.column().w_fill().h_fill().children(|ui| {
            self.render_injection_options(ui, &mut LaunchActions::default());
        });
    }

    fn render_injection_options(&mut self, ui: &mut Ui<'_>, act: &mut LaunchActions) {
        let mut opt = self.unlocker_options.clone();
        let mut changed = false;
        let elevated = injector::is_process_elevated();
        let island_connected = self
            .unlocker_status
            .as_ref()
            .map(|s| s.running)
            .unwrap_or(self.injection_running);

        // 注入被禁用时禁用下方全部选项（对应原版 ScrollView IsEnabled 绑定）
        let island_on = opt.enabled;
        let mut confirm_fast_skip = false;

        scroll_gutter(ui).fill().px(16).pt(14).pb(20).gap(12).children(|ui| {
            ui.card().w_fill().p(0).gap(0).children(|ui| {
                // ── 顶部「注入」开关头 ──
                ui.row().w_fill().items_center().gap(12).px(16).py(10).children(|ui| {
                    ui.column().w(Sizing::Grow(1.0)).min_w(0).gap(2).children(|ui| {
                        ui.text("注入").font_medium();
                        ui.text("将消息模块注入游戏，以便实现一些高级但危险的功能")
                            .text_sm()
                            .text_color(Color::hex(0xef4444));
                    });
                    let mut enabled = opt.enabled;
                    if labeled_switch(ui, &mut enabled, "注入", "开", "关", "开启后点击「启动游戏」将挂起启动并注入解锁器；也可配合「游戏启动时自动注入」自动注入外部启动的游戏") {
                        opt.enabled = enabled;
                        if !enabled {
                            opt.auto_inject_on_game_start = false;
                            self.bridge.stop_injection();
                            self.injection_running = false;
                        }
                        changed = true;
                    }
                });
                divider(ui);

                // ── 用户协议风险声明横幅 ──
                let banner_bg = Color::hex(0xdc2626).alpha(if ui.theme().surface.r > 0.5 { 0.07 } else { 0.12 });
                ui.container(Style::default().w_fill().bg(banner_bg).px(16).py(10)).children(|ui| {
                    let fg = ui.theme().foreground;
                    ui.text(SWITCH_DISCLAIMER).text_sm().w_fill().text_color(fg);
                });

                if island_connected {
                    divider(ui);
                    let ok_bg = Color::hex(0x16a34a).alpha(0.1);
                    ui.container(Style::default().w_fill().bg(ok_bg).px(16).py(6)).children(|ui| {
                        ui.text("已连接到游戏，更改设置将会动态反映到游戏中")
                            .text_sm()
                            .text_color(Color::hex(0x16a34a));
                    });
                }

                divider(ui);

                // ── 三列热开关与参数网格（Row 0 ~ Row 7，严格对齐截图 4 与原版 Grid.Row/Column） ──
                ui.column().w_fill().px(16).py(10).gap(4).children(|ui| {
                    ui.container(Style::default().w_fill()).disabled(!island_on).children(|ui| {
                        ui.container(Style::grid_cols(3).w_fill().gap_x(28.0).gap_y(8.0)).children(|ui| {
                            // Row 0：视野热开关 | 调整视野 | 移除迷雾
                            changed |= grid_toggle_changed(ui, &mut opt.enable_fov, "视野热开关", "开", "关", "游戏启动后可以实时切换", "");
                            changed |= grid_number(ui, &mut opt.target_fov, "调整视野", 0.0..=100.0, 1.0, 0, island_on && opt.enable_fov, "调整相机视野，默认 45", &mut self.launch_num_drafts);
                            let fog_dis = !opt.enable_fov;
                            ui.container(Style::default()).disabled(fog_dis).children(|ui| {
                                changed |= grid_toggle_changed(ui, &mut opt.disable_fog, "移除迷雾", "移除", "保留", "移除光照渲染中的迷雾", "");
                            });

                            // Row 1：帧率热开关 | 目标帧率 | 反角色虚化
                            changed |= grid_toggle_changed(ui, &mut opt.enable_fps, "帧率热开关", "开", "关", "游戏启动后可以实时切换", FPS_TEACHING_TIP);
                            changed |= grid_number(ui, &mut opt.target_fps, "目标帧率", 1..=2000, 1, 0, island_on && opt.enable_fps, "请在游戏内关闭「垂直同步」选项，需要高性能的显卡以支持更高的帧率。若设置高于显示器刷新率仍无效，请检查显卡驱动或远程桌面/虚拟显示适配器是否开启了垂直同步类限制", &mut self.launch_num_drafts);
                            changed |= grid_toggle_changed(ui, &mut opt.disable_player_perspective, "反角色虚化", "开", "关", "抗透视（镜头拉近不消失）", "");

                            // Row 2：后台限帧 | 后台目标帧率 | （空位）
                            ui.container(Style::default()).disabled(!opt.enable_fps).children(|ui| {
                                changed |= grid_toggle_changed(ui, &mut opt.background_fps_enabled, "后台限帧", "开", "关", "启用帧率热开关后，切到其他应用时使用后台目标帧率，切回游戏时恢复目标帧率。", "");
                            });
                            ui.container(Style::default()).disabled(!opt.background_fps_enabled).children(|ui| {
                                changed |= grid_number(ui, &mut opt.background_target_fps, "后台目标帧率", 1..=2000, 1, 0, island_on && opt.background_fps_enabled, "切到其他应用时使用的后台目标帧率", &mut self.launch_num_drafts);
                            });
                            ui.container(Style::default().h(1.0)).children(|_| {});

                            // Row 3：关闭地图横幅 | 移除队伍配置进度条 | 移除水下马赛克
                            changed |= grid_toggle_changed(ui, &mut opt.hide_quest_banner, "关闭地图横幅", "移除", "保留", "强制移除地图界面左上角的任务提示", "开启后实时隐藏地图左上角的任务提示横幅。");
                            changed |= grid_toggle_changed(ui, &mut opt.remove_open_team_progress, "移除队伍配置进度条", "移除", "保留", "移除打开队伍配置界面时显示的进度条", "");
                            changed |= grid_toggle_changed(ui, &mut opt.disable_dive_mosaic, "移除水下马赛克", "移除", "保留", "移除水下马赛克", "");

                            // Row 4：移除元素爆发镜头特写 | 移除战斗伤害跳字 | 凯瑟琳重定向
                            changed |= grid_toggle_changed(ui, &mut opt.disable_event_camera_move, "移除元素爆发镜头特写", "移除", "保留", "游戏启动后可以实时切换", "");
                            changed |= grid_toggle_changed(ui, &mut opt.disable_show_damage_text, "移除战斗伤害跳字", "移除", "保留", "游戏启动后可以实时切换", "");
                            changed |= grid_toggle_changed(ui, &mut opt.redirect_catherine, "凯瑟琳重定向", "开", "关", "把冒险之证中跳转凯瑟琳的每日委托入口，改为直接打开凯瑟琳的委托奖励确认弹窗", "把冒险之证中跳转凯瑟琳的每日委托入口，改为直接打开凯瑟琳的委托奖励确认弹窗。第一次点击「领取奖励」会先打开冒险派遣页面；第二次点击时，如果委托已完成，则会打开领取奖励界面。");

                            // Row 5：重定向合成 | 合成台快捷键 | 旧版派蒙菜单
                            changed |= grid_toggle_changed(ui, &mut opt.redirect_combine_entry, "重定向合成", "开", "关", "在物品详情中点击可合成数量时直接打开合成页面而不是地图", "在物品详情中点击可合成数量时直接打开合成页面而不是地图");
                            grid_select(ui, &mut opt.combine_hotkey, COMBINE_HOTKEYS, "合成台快捷键", "按下指定的快捷键即可打开合成台，无法在幽境危战使用");
                            if opt.combine_hotkey != self.unlocker_options.combine_hotkey {
                                changed = true;
                            }
                            changed |= grid_toggle_changed(ui, &mut opt.legacy_paimon_menu, "旧版派蒙菜单", "开", "关", "恢复“千星商城”和“人气奇域”在派蒙菜单的位置", "");

                            // Row 6：移除调整时间动画 | 允许在秘境中打开地图 | 使用触摸输入
                            changed |= grid_toggle_changed(ui, &mut opt.clock_page_speed_up, "移除调整时间动画", "移除", "保留", "移除调整时间页面点击确定后时间缓慢变化的动画", "");
                            changed |= grid_toggle_changed(ui, &mut opt.weak_map_check, "允许在秘境中打开地图", "开", "关", "允许在秘境中打开地图", "");
                            changed |= grid_toggle_changed(ui, &mut opt.using_touch_screen, "使用触摸输入", "开", "关", "强制使用触摸输入界面（建议游戏未运行时修改）", "");

                            // Row 7：手柄热切换 | 显示派蒙 | 使用原粹树脂领取奖励
                            changed |= grid_toggle_changed(ui, &mut opt.gamepad_hot_switch, "手柄热切换", "开", "关", "在游戏中随时自动切换键鼠和手柄输入", "");
                            changed |= grid_toggle_changed(ui, &mut opt.display_paimon, "显示派蒙", "开", "关", "在游戏中显示派蒙", "");
                            changed |= grid_toggle_changed(ui, &mut opt.resin_000106_allowed, "使用原粹树脂领取奖励", "开", "关", "允许在领取奖励时使用原粹树脂", "");

                            // Row 8：使用原石领取奖励 | 使用脆弱树脂领取奖励 | 使用须臾树脂领取奖励
                            changed |= grid_toggle_changed(ui, &mut opt.resin_000201_allowed, "使用原石领取奖励", "开", "关", "允许在领取奖励时使用原石", "");
                            changed |= grid_toggle_changed(ui, &mut opt.resin_107009_allowed, "使用脆弱树脂领取奖励", "开", "关", "允许在领取奖励时使用脆弱树脂", "");
                            changed |= grid_toggle_changed(ui, &mut opt.resin_107012_allowed, "使用须臾树脂领取奖励", "开", "关", "允许在领取奖励时使用须臾树脂", "");

                            // Row 9：使用浓缩树脂领取奖励 | 隐藏草地 | 调试模式
                            changed |= grid_toggle_changed(ui, &mut opt.resin_220007_allowed, "使用浓缩树脂领取奖励", "开", "关", "允许在领取奖励时使用浓缩树脂", "");
                            changed |= grid_toggle_changed(ui, &mut opt.hide_grass, "隐藏草地", "开", "关", "在游戏中隐藏草地", "");
                            changed |= grid_toggle_changed(ui, &mut opt.debug_mode, "调试模式", "开", "关", "启用调试模式", "");

                            // Row 10：隐藏玩家信息（项目已支持）
                            changed |= grid_toggle_changed(ui, &mut opt.hide_player_info, "隐藏玩家信息", "开", "关", "隐藏玩家信息（UID 等）", "");
                            let prev_fast_skip = self.unlocker_options.fast_skip_talk;
                            changed |= grid_toggle_changed(ui, &mut opt.fast_skip_talk, "移除对话跳过冷却", "开", "关", "移除对话跳过后的冷却时间", "");
                            if opt.fast_skip_talk && !prev_fast_skip {
                                confirm_fast_skip = true;
                            }
                            ui.container(Style::default().h(1.0)).children(|_| {});
                        });
                    });
                });
            });

            // ── 注入方式与运行状态管理卡（保留原有附加/挂起注入能力） ──
            ui.card().w_fill().gap(8).children(|ui| {
                ui.row().w_fill().justify_between().items_center().children(|ui| {
                    ui.heading("注入方式与运行状态");
                    ui.row().gap(6).items_center().children(|ui| {
                        ui.text("权限：").text_sm().muted();
                        ui.badge(if elevated { "管理员已就绪" } else { "未提权（注入需管理员）" })
                            .tone(if elevated { cpui::Tone::Success } else { cpui::Tone::Warning });
                    });
                });

                let mut auto_inject_val = opt.auto_inject_on_game_start;
                if settings_row(
                    ui,
                    "游戏启动时自动注入",
                    "保持本工具运行后，游戏一启动（含官方启动器、快捷方式等外部启动）即自动注入解锁器，无需手动附加",
                    |ui| {
                        labeled_switch(
                            ui,
                            &mut auto_inject_val,
                            "游戏启动时自动注入",
                            "开",
                            "关",
                            "开启后会自动开启上方「注入」总开关；需保持本工具运行且以管理员权限运行；手动「停止配置同步」后，本次游戏进程不再自动重注",
                        )
                    },
                ) {
                    opt.auto_inject_on_game_start = auto_inject_val;
                    if auto_inject_val {
                        opt.enabled = true;
                        // 重新开启时清除已处理记录，当前已运行的游戏若尚未注入也会自动补注
                        self.bridge.auto_inject_shared().clear_handled();
                    }
                    self.bridge.sync_auto_inject(
                        &self.settings.launch,
                        &opt,
                        Some(ui.waker()),
                    );
                    changed = true;
                }

                ui.row().w_fill().gap(8).items_center().children(|ui| {
                    if ui.button("挂起启动并注入").primary().icon(IconName::Rocket).clicked() {
                        act.inject_launch = true;
                    }
                    if ui.button("注入已运行的游戏").outline().icon(IconName::Zap).clicked() {
                        act.inject_attach = true;
                    }
                    if ui.button("停止配置同步").outline().icon(IconName::Stop).clicked() {
                        self.bridge.stop_injection();
                        self.injection_running = false;
                        ui.toast("已停止配置同步").success();
                    }
                    if !elevated && ui.button("以管理员身份重启").ghost().icon(IconName::ShieldCheck).clicked() {
                        let _ = injector::relaunch_elevated();
                    }
                });

                ui.row().w_fill().gap(8).items_center().children(|ui| {
                    ui.text("解锁器 DLL：").text_sm().muted();
                    if ui.text_input(&mut opt.dll_path).placeholder("留空则自动查找 native/UnlockerIsland.dll").w_fill().mono().changed() {
                        changed = true;
                    }
                    if ui.button("检测").outline().small().clicked() {
                        match injector::resolve_unlocker_dll(&opt.dll_path) {
                            Ok(p) => { ui.toast("找到解锁器 DLL").description(p.display().to_string()).success(); }
                            Err(e) => { ui.toast("未找到 DLL").description(e.to_string()).danger(); }
                        }
                    }
                });

                if let Some(st) = &self.unlocker_status {
                    ui.text(format!(
                        "PID: {}  ·  UID: {}  ·  {}  ·  {}",
                        st.process_id,
                        if st.uid > 0 { st.uid.to_string() } else { "-".into() },
                        st.state_label,
                        st.message
                    ))
                    .text_sm()
                    .muted();
                    if st.running {
                        ui.request_repaint_after(std::time::Duration::from_millis(500));
                    }
                }
            });
        });

        if confirm_fast_skip {
            // 开启「移除对话跳过冷却」前需要用户确认风险；取消则回拨
            opt.fast_skip_talk = false;
            ui.open_dialog("fast-skip-talk-confirm");
        }

        // 五个树脂选项全部关闭时，按原版逻辑弹确认框
        let all_resin_off = !opt.resin_000106_allowed
            && !opt.resin_000201_allowed
            && !opt.resin_107009_allowed
            && !opt.resin_107012_allowed
            && !opt.resin_220007_allowed;
        if all_resin_off && !self.resin_prompt_open {
            self.resin_prompt_open = true;
            ui.open_dialog("resin-all-disabled-confirm");
        }

        self.unlocker_options = opt;
        if changed {
            self.save_unlocker_options();
        }
        self.sync_live_unlocker_config();
    }

    fn handle_preset_ops(&mut self, ui: &mut Ui<'_>, save: bool, delete: bool, apply: bool) {
        if save {
            let name = self.new_preset_name.trim().to_string();
            if name.is_empty() {
                ui.toast("请输入预设名称").warning();
            } else {
                let cfg = self.settings.launch.clone();
                let _ = self.with_db_conn(|c| crate::launcher::extras::save_preset(c, &name, &cfg));
                self.refresh_presets_now();
                self.new_preset_name.clear();
                ui.toast("预设已保存").success();
            }
        }
        if delete {
            if let Some(i) = self.selected_preset_index {
                if let Some(id) = self.launch_presets.get(i).map(|p| p.id) {
                    let _ = self.with_db_conn(|c| crate::launcher::extras::delete_preset(c, id));
                    self.refresh_presets_now();
                    self.selected_preset_index = None;
                    ui.toast("已删除选中预设").success();
                }
            }
        }
        if apply {
            if let Some(cur) = self.selected_preset_index {
                if let Some(p) = self.launch_presets.get(cur) {
                    let cfg = p.config.clone();
                    let name = p.name.clone();
                    self.settings.launch = cfg;
                    self.save_settings();
                    ui.toast("已应用启动预设").description(name).success();
                }
            }
        }
    }

    fn handle_launch_dialogs_and_actions(&mut self, ui: &mut Ui<'_>, act: LaunchActions) {
        // ── 文件选择器 ──
        if act.pick_game_exe {
            ui.show_file_dialog(
                "pick-game-exe",
                FileDialog::open_file()
                    .filter("游戏主程序", &["exe"])
                    .title("选择原神游戏主程序"),
            );
        }
        if act.pick_custom_program {
            ui.show_file_dialog(
                "pick-custom-program",
                FileDialog::open_file()
                    .filter("可执行程序", &["exe"])
                    .title("选择自定义启动程序"),
            );
        }
        if act.pick_bettergi {
            ui.show_file_dialog(
                "pick-bettergi",
                FileDialog::open_file()
                    .filter("可执行程序", &["exe"])
                    .title("选择 BetterGI 可执行文件"),
            );
        }
        if let Some(i) = act.pick_delayed_for {
            self.delayed_pick_index = Some(i);
            ui.show_file_dialog(
                "pick-delayed-program",
                FileDialog::open_file()
                    .filter("可执行程序", &["exe"])
                    .title("选择延时启动程序"),
            );
        }

        if let Some(idx) = act.apply_preset {
            self.selected_preset_index = Some(idx);
        }
        self.handle_preset_ops(ui, act.save_preset, act.delete_preset, act.apply_preset_now);

        // ── 预设管理与命令行预览弹窗（齿轮按钮打开） ──
        if ui.is_dialog_open("launch-presets-manager") {
            let mut close = false;
            let mut save_clicked = false;
            let mut delete_clicked = false;
            let mut apply_clicked = false;
            let mut copy_clicked = false;
            let mut preset_selected: Option<usize> = None;
            let mut preset_rows: Vec<String> =
                self.launch_presets.iter().map(|p| p.name.clone()).collect();
            ui.dialog("launch-presets-manager")
                .title("启动参数预设与命令行")
                .children(|ui| {
                    // 面板自身宽度固定 512 逻辑像素，内层必须用 w_fill 跟随面板可用宽度，不能写死 520
                    ui.column().w_fill().min_w(0).gap(10).children(|ui| {
                        ui.text("已保存的预设").font_medium();
                        if self.launch_presets.is_empty() {
                            ui.text("暂无已保存的预设。在下方输入名称并点击「保存预设」。")
                                .text_sm()
                                .muted()
                                .w_fill();
                        } else {
                            let opts: Vec<(usize, String)> = self
                                .launch_presets
                                .iter()
                                .enumerate()
                                .map(|(i, p)| (i, p.name.clone()))
                                .collect();
                            let mut cur = self.selected_preset_index.unwrap_or(usize::MAX);
                            ui.flow().w_fill().gap(8).items_center().children(|ui| {
                                ui.select(&mut cur, &opts).w_fill().aria_label("已保存预设");
                                if cur < self.launch_presets.len() {
                                    preset_selected = Some(cur);
                                }
                                if ui.button("应用").small().primary().clicked() {
                                    apply_clicked = true;
                                }
                                if ui.button("删除选中").small().danger().outline().clicked() {
                                    delete_clicked = true;
                                }
                            });
                            let sel = preset_selected.or(self.selected_preset_index).unwrap_or(0);
                            if sel < preset_rows.len() {
                                let name = preset_rows.remove(sel);
                                preset_rows.insert(sel, name);
                            }
                            preset_selected = preset_selected.or(Some(sel));
                        }
                        ui.flow().w_fill().gap(8).items_center().children(|ui| {
                            ui.text_input(&mut self.new_preset_name)
                                .placeholder("新预设名称，如：1080p 无边框")
                                .w_fill();
                            if ui.button("保存预设").small().outline().clicked() {
                                save_clicked = true;
                            }
                        });
                        divider(ui);
                        ui.flow()
                            .w_fill()
                            .justify_between()
                            .items_center()
                            .gap(8)
                            .children(|ui| {
                                ui.text("命令行预览").font_medium();
                                if ui
                                    .button("复制启动参数")
                                    .small()
                                    .outline()
                                    .icon(IconName::Copy)
                                    .clicked()
                                {
                                    copy_clicked = true;
                                }
                            });
                        let args = build_arguments(&self.settings.launch);
                        let preview = format_preview(&self.settings.launch.game_exe_path, &args);
                        let muted_bg = ui.theme().muted;
                        ui.column()
                            .p(10)
                            .rounded(6)
                            .bg(muted_bg)
                            .w_fill()
                            .children(|ui| {
                                ui.text(preview).mono().text_sm().selectable().w_fill();
                            });
                        ui.row().w_fill().justify_end().children(|ui| {
                            if ui.button("完成").primary().clicked() {
                                close = true;
                            }
                        });
                    });
                });
            if let Some(i) = preset_selected {
                self.selected_preset_index = Some(i);
            }
            self.handle_preset_ops(ui, save_clicked, false, apply_clicked);
            if delete_clicked {
                self.handle_preset_ops(ui, false, true, false);
            }
            if copy_clicked {
                let args = build_arguments(&self.settings.launch);
                ui.copy_text(format_preview(&self.settings.launch.game_exe_path, &args));
                ui.toast("已复制完整启动命令到剪贴板").success();
            }
            if close || ui.dialog_dismissed("launch-presets-manager") {
                ui.close_dialog("launch-presets-manager");
            }
        }

        // ── 对话框 ──
        if ui.is_dialog_open("identify-monitors") {
            let mut close = false;
            ui.dialog("identify-monitors")
                .title("显示器编号")
                .children(|ui| {
                    ui.column().w_fill().min_w(0).gap(8).children(|ui| {
                        let n = crate::launcher::monitor_count();
                        ui.text(format!(
                            "当前系统共检测到 {n} 台显示器。Unity -monitor 参数从 1 开始编号："
                        ))
                        .text_sm();
                        for i in 1..=n.max(1) {
                            ui.text(format!(
                                "{i} 号显示器{}",
                                if i == 1 { "（主显示器）" } else { "" }
                            ));
                        }
                        if ui.button("关闭").primary().clicked() {
                            close = true;
                        }
                    });
                });
            if close || ui.dialog_dismissed("identify-monitors") {
                ui.close_dialog("identify-monitors");
            }
        }

        if ui.is_dialog_open("launch-detect-account") {
            let mut close = false;
            ui.dialog("launch-detect-account")
                .title("检测账号")
                .children(|ui| {
                    ui.column().w_fill().min_w(0).gap(10).children(|ui| {
                        ui.text("正在读取本机已登录的游戏账号与注册表信息…").text_sm().muted();
                        let scheme = self.settings.launch.scheme;
                        ui.text(format!(
                            "当前目标服务器：{}",
                            scheme.server_label()
                        ));
                        ui.text("提示：通过「使用 米游社 / HoYoLAB 用户登录」可在启动时自动换取登录票据并免登入进入游戏。")
                            .text_sm()
                            .muted()
                            .w_fill();
                        if ui.button("关闭").primary().clicked() {
                            close = true;
                        }
                    });
                });
            if close || ui.dialog_dismissed("launch-detect-account") {
                ui.close_dialog("launch-detect-account");
            }
        }

        // 「移除对话跳过冷却」风险确认（对齐原版 FastSkipTalkToggleSwitch_Toggled）
        if ui.is_dialog_open("fast-skip-talk-confirm") {
            let mut confirm = false;
            let mut cancel = false;
            ui.dialog("fast-skip-talk-confirm")
                .title("移除对话跳过冷却")
                .children(|ui| {
                    ui.column().w_fill().min_w(0).gap(10).children(|ui| {
                        ui.alert("这个功能极易导致封号 谨慎使用").danger();
                        ui.flow()
                            .w_fill()
                            .justify_end()
                            .gap(8)
                            .mt(4)
                            .children(|ui| {
                                if ui.button("取消").outline().clicked() {
                                    cancel = true;
                                }
                                if ui.button("我知道我在做什么！").danger().clicked() {
                                    confirm = true;
                                }
                            });
                    });
                });
            if confirm {
                self.unlocker_options.fast_skip_talk = true;
                self.save_unlocker_options();
                self.sync_live_unlocker_config();
                ui.close_dialog("fast-skip-talk-confirm");
            } else if cancel || ui.dialog_dismissed("fast-skip-talk-confirm") {
                self.unlocker_options.fast_skip_talk = false;
                self.save_unlocker_options();
                ui.close_dialog("fast-skip-talk-confirm");
            }
        }

        // 树脂选项全关确认（对齐原版 ResinListItemToggle_Toggled）
        if ui.is_dialog_open("resin-all-disabled-confirm") {
            let mut confirm = false;
            let mut cancel = false;
            ui.dialog("resin-all-disabled-confirm")
                .title("树脂物品选项已全部关闭")
                .children(|ui| {
                    ui.column().w_fill().min_w(0).gap(10).children(|ui| {
                        ui.text("关闭全部树脂物品选项后，将无法在秘境中领取奖励。是否确认关闭？")
                            .w_fill();
                        ui.flow()
                            .w_fill()
                            .justify_end()
                            .gap(8)
                            .mt(4)
                            .children(|ui| {
                                if ui.button("取消").outline().clicked() {
                                    cancel = true;
                                }
                                if ui.button("确认关闭").danger().clicked() {
                                    confirm = true;
                                }
                            });
                    });
                });
            if confirm {
                self.resin_prompt_open = false;
                ui.close_dialog("resin-all-disabled-confirm");
            } else if cancel || ui.dialog_dismissed("resin-all-disabled-confirm") {
                self.unlocker_options.resin_000106_allowed = true;
                self.save_unlocker_options();
                self.resin_prompt_open = false;
                ui.close_dialog("resin-all-disabled-confirm");
            }
        }

        // ── 其它动作 ──
        if act.delayed_dirty || act.add_delayed || act.remove_delayed.is_some() {
            if act.add_delayed {
                self.launch_delayed
                    .entries
                    .push(crate::launcher::extras::DelayedProgram {
                        name: "新程序".into(),
                        path: String::new(),
                        delay_seconds: 3,
                    });
            }
            if let Some(i) = act.remove_delayed {
                if i < self.launch_delayed.entries.len() {
                    self.launch_delayed.entries.remove(i);
                }
            }
            let cfg = self.launch_delayed.clone();
            if let Err(e) = self
                .db
                .with_conn(|c| crate::launcher::extras::save_delayed_config(c, &cfg))
            {
                ui.toast("保存延时启动列表失败")
                    .description(e.to_string())
                    .danger();
            }
        }

        if act.pick_game_exe {
            // 已在上方打开
        }
        if act.open_screenshots {
            match resolve_game_executable(
                &self.settings.launch.game_exe_path,
                self.settings.launch.scheme,
            ) {
                Ok(exe) => match crate::launcher::screenshot_directory(&exe) {
                    Ok(dir) => {
                        if let Err(e) = open_explorer_folder(&dir) {
                            ui.toast("打开截图文件夹失败").description(e).warning();
                        }
                    }
                    Err(e) => {
                        ui.toast("无法定位截图目录")
                            .description(e.to_string())
                            .warning();
                    }
                },
                Err(e) => {
                    ui.toast("请先选择正确的游戏路径")
                        .description(e.to_string())
                        .warning();
                }
            }
        }
        if act.kill_game {
            match crate::launcher::kill_game_processes() {
                Ok(0) => {
                    ui.toast("未检测到正在运行的游戏进程").warning();
                }
                Ok(n) => {
                    self.game_running = crate::launcher::is_game_running();
                    ui.toast("已结束游戏进程")
                        .description(format!("共结束 {n} 个进程"))
                        .success();
                }
                Err(e) => {
                    ui.toast("结束游戏进程失败")
                        .description(e.to_string())
                        .danger();
                }
            }
        }
        if act.convert_server {
            match resolve_game_executable(
                &self.settings.launch.game_exe_path,
                self.settings.launch.scheme,
            ) {
                Ok(exe) => {
                    match crate::launcher::convert_game_channel(&exe, self.settings.launch.scheme) {
                        Ok(true) => {
                            self.save_settings();
                            let label = self.settings.launch.scheme.server_label();
                            ui.toast("服务器转换完成")
                                .description(format!("已修改 config.ini 为 {label}"))
                                .success();
                        }
                        Ok(false) => {
                            ui.toast("config.ini 已是目标服务器配置，无需修改")
                                .success();
                        }
                        Err(e) => {
                            ui.toast("服务器转换失败")
                                .description(e.to_string())
                                .warning();
                        }
                    }
                }
                Err(e) => {
                    ui.toast("请先选择正确的游戏路径")
                        .description(e.to_string())
                        .warning();
                }
            }
        }
        if act.clear_readonly {
            if let Ok(exe) = resolve_game_executable(
                &self.settings.launch.game_exe_path,
                self.settings.launch.scheme,
            ) {
                if let Some(game_dir) = exe.parent() {
                    match crate::launcher::extras::clear_readonly_attributes(game_dir.to_path_buf())
                    {
                        Ok((d, f)) => {
                            ui.toast("只读属性清理完成")
                                .description(format!("已处理 {d} 个目录、{f} 个文件"))
                                .success();
                        }
                        Err(e) => {
                            ui.toast("清理失败").description(e).danger();
                        }
                    }
                }
            } else {
                ui.toast("请先设置正确的游戏路径").warning();
            }
        }
        if act.create_game_shortcut {
            match resolve_game_executable(
                &self.settings.launch.game_exe_path,
                self.settings.launch.scheme,
            ) {
                Ok(_) => match crate::launcher::shortcut::create_game_desktop_shortcut() {
                    Ok(p) => {
                        ui.toast("已创建游戏启动快捷方式")
                            .description(format!(
                                "双击将以管理员身份启动 Ana 并自动启动游戏：\n{}",
                                p.display()
                            ))
                            .success();
                    }
                    Err(e) => {
                        ui.toast("创建快捷方式失败")
                            .description(e.to_string())
                            .danger();
                    }
                },
                Err(e) => {
                    ui.toast("无法创建游戏快捷方式")
                        .description(e.to_string())
                        .warning();
                }
            }
        }
        if act.copy_args {
            let args = build_arguments(&self.settings.launch);
            ui.copy_text(format_preview(&self.settings.launch.game_exe_path, &args));
            ui.toast("已复制完整启动命令到剪贴板").success();
        }

        // ── 自定义启动 ──
        if act.launch_custom {
            let p = PathBuf::from(self.settings.launch.custom_program_path.trim());
            if p.is_file() {
                self.save_settings();
                let cwd_ok = crate::launcher::launch_executable(&p, &[]);
                match cwd_ok {
                    Ok(pid) => {
                        ui.toast("已启动自定义程序")
                            .description(format!("PID: {pid}"))
                            .success();
                        if self.launch_delayed.co_start_custom {
                            crate::launcher::spawn_delayed_programs(
                                self.launch_delayed.entries.clone(),
                            );
                        }
                    }
                    Err(e) => {
                        ui.toast("启动自定义程序失败")
                            .description(e.to_string())
                            .danger();
                    }
                }
            } else {
                ui.toast("自定义启动程序路径无效或未设置").warning();
            }
        }
        if act.launch_delayed {
            let entries = self.launch_delayed.entries.clone();
            if entries.iter().all(|e| e.path.trim().is_empty()) {
                ui.toast("延时启动程序列表为空").warning();
            } else {
                crate::launcher::spawn_delayed_programs(entries);
                ui.toast("已按计划延时启动清单中的程序").success();
            }
        }

        // ── 启动与注入 ──
        if act.inject_attach {
            if self.settings.launch.game_exe_path.trim().is_empty() {
                ui.toast("请先设置游戏可执行文件路径").warning();
            } else {
                self.unlocker_options.enabled = true;
                self.save_unlocker_options();
                self.injection_status_text = "正在附加注入到游戏进程...".into();
                self.bridge.start_attach_inject(
                    ui.waker(),
                    self.settings.launch.clone(),
                    self.unlocker_options.clone(),
                );
                ui.toast("正在附加注入到游戏进程...").primary();
            }
        }
        if act.inject_launch {
            self.launch_with_injection(ui);
        } else if act.launch_game {
            // 与胡桃原版一致：「注入」总开关开启时，启动游戏即挂起启动并注入 UnlockerIsland
            if self.should_inject_on_launch() {
                self.launch_with_injection(ui);
            } else {
                self.try_launch_game(ui);
            }
        }

        // 确保侧边栏高亮跟随当前页
        if self.page == Page::Unlocker {
            self.page = Page::Launch;
        }
    }

    /// 处理桌面快捷方式 `--launch-game` 的自动启动请求（仅在首帧触发一次）。
    pub fn trigger_pending_launch_game(&mut self, ui: &mut Ui<'_>) {
        if !self.pending_launch_game {
            return;
        }
        self.pending_launch_game = false;
        self.page = Page::Launch;
        if self.game_running {
            ui.toast("游戏已在运行").warning();
            return;
        }
        if self.should_inject_on_launch() {
            self.launch_with_injection(ui);
        } else {
            self.try_launch_game(ui);
        }
    }

    /// 「启动游戏」是否走挂起启动并注入流程（与胡桃原版 `IsIslandEnabled` 分支一致）。
    pub fn should_inject_on_launch(&self) -> bool {
        self.unlocker_options.enabled
    }

    pub fn launch_with_injection(&mut self, ui: &mut Ui<'_>) {
        if self.settings.launch.game_exe_path.trim().is_empty() {
            ui.toast("请先设置游戏可执行文件路径").warning();
            return;
        }
        self.unlocker_options.enabled = true;
        self.save_unlocker_options();
        self.save_settings();
        self.injection_status_text = "正在挂起启动游戏并注入 DLL...".into();
        self.bridge.start_inject_game(
            ui.waker(),
            self.settings.launch.clone(),
            self.unlocker_options.clone(),
            self.settings.cookie.clone(),
            self.settings.automation.clone(),
        );
        ui.toast("正在启动游戏并注入 UnlockerIsland...").primary();
    }

    pub fn try_launch_game(&mut self, ui: &mut Ui<'_>) {
        match resolve_game_executable(
            &self.settings.launch.game_exe_path,
            self.settings.launch.scheme,
        ) {
            Ok(exe) => {
                self.settings.launch.game_exe_path = exe.display().to_string();
                self.save_settings();
                if self.launch_delayed.co_start_game {
                    crate::launcher::spawn_delayed_programs(self.launch_delayed.entries.clone());
                }
                let cfg = self.settings.launch.clone();
                self.bridge.start_launch(
                    ui.waker(),
                    cfg,
                    self.settings.cookie.clone(),
                    self.settings.automation.clone(),
                );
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
