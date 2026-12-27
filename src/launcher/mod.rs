pub mod automation;
pub mod extras;
pub mod shortcut;
use std::path::{Path, PathBuf};
use std::process::{Child, Command};

use serde::{Deserialize, Serialize};

use crate::error::{AppError, AppResult};

/// 原神平台类型（`-platform_type`），与原版 `PlatformType` 枚举名称一致。
pub const PLATFORM_TYPES: [(u32, &str); 8] = [
    (3, "PC"),
    (2, "ANDROID"),
    (1, "IOS"),
    (6, "CLOUD_ANDROID"),
    (7, "CLOUD_IOS"),
    (12, "CLOUD_PC"),
    (16, "CLOUD_WEB_IOS"),
    (17, "CLOUD_WEB_PC"),
];

/// 合成台快捷键下拉选项（Windows 虚拟键码，`0` 表示 None 不绑定）。
pub const COMBINE_HOTKEYS: &[(i32, &str)] = &[
    (0, "None"),
    (8, "Backspace"),
    (9, "Tab"),
    (13, "Enter"),
    (16, "Shift"),
    (17, "Ctrl"),
    (18, "Alt"),
    (20, "Caps Lock"),
    (32, "Space"),
    (33, "PageUp"),
    (34, "PageDown"),
    (35, "End"),
    (36, "Home"),
    (37, "Left"),
    (38, "Up"),
    (39, "Right"),
    (40, "Down"),
    (45, "Insert"),
    (46, "Delete"),
    (48, "0"),
    (49, "1"),
    (50, "2"),
    (51, "3"),
    (52, "4"),
    (53, "5"),
    (54, "6"),
    (55, "7"),
    (56, "8"),
    (57, "9"),
    (65, "A"),
    (66, "B"),
    (67, "C"),
    (68, "D"),
    (69, "E"),
    (70, "F"),
    (71, "G"),
    (72, "H"),
    (73, "I"),
    (74, "J"),
    (75, "K"),
    (76, "L"),
    (77, "M"),
    (78, "N"),
    (79, "O"),
    (80, "P"),
    (81, "Q"),
    (82, "R"),
    (83, "S"),
    (84, "T"),
    (85, "U"),
    (86, "V"),
    (87, "W"),
    (88, "X"),
    (89, "Y"),
    (90, "Z"),
    (96, "Num 0"),
    (97, "Num 1"),
    (98, "Num 2"),
    (99, "Num 3"),
    (100, "Num 4"),
    (101, "Num 5"),
    (102, "Num 6"),
    (103, "Num 7"),
    (104, "Num 8"),
    (105, "Num 9"),
    (112, "F1"),
    (113, "F2"),
    (114, "F3"),
    (115, "F4"),
    (116, "F5"),
    (117, "F6"),
    (118, "F7"),
    (119, "F8"),
    (120, "F9"),
    (121, "F10"),
    (122, "F11"),
    (123, "F12"),
    (192, "`"),
    (186, ";"),
    (187, "="),
    (188, ","),
    (189, "-"),
    (190, "."),
    (191, "/"),
    (219, "["),
    (220, "\\"),
    (221, "]"),
    (222, "'"),
];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum LaunchSchemeKind {
    CnOfficial,
    CnBilibili,
    OverseaOfficial,
    Cloud,
}

impl LaunchSchemeKind {
    pub fn label(self) -> &'static str {
        match self {
            Self::CnOfficial => "国服官方 (YuanShen.exe)",
            Self::CnBilibili => "B 服渠道 (GenshinImpact.exe)",
            Self::OverseaOfficial => "国际服 (GenshinImpact.exe)",
            Self::Cloud => "云·原神",
        }
    }

    /// 与原版 `LaunchScheme.DisplayName` 一致的「服务器」下拉显示名。
    pub fn server_label(self) -> &'static str {
        match self {
            Self::CnOfficial => "官方服 | Official | Official",
            Self::CnBilibili => "渠道服 | Bili | Default",
            Self::OverseaOfficial => "国际服 | Official | Official",
            Self::Cloud => "官方服 | Official | Official",
        }
    }

    /// 对应 `config.ini` 中的 `(channel, sub_channel)` 与海外服务器标记（原版 `KnownLaunchSchemes`）。
    pub fn channel_options(self) -> (u32, u32, bool) {
        match self {
            Self::CnOfficial | Self::Cloud => (1, 1, false),
            Self::CnBilibili => (14, 0, false),
            Self::OverseaOfficial => (1, 0, true),
        }
    }

    pub fn is_oversea(self) -> bool {
        matches!(self, Self::OverseaOfficial)
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LaunchConfig {
    pub game_exe_path: String,
    pub scheme: LaunchSchemeKind,
    /// 全屏：`-screen-fullscreen 1/0`
    pub is_fullscreen: bool,
    /// 无边框窗口：`-popupwindow`
    pub is_borderless: bool,
    /// 独占全屏：`-window-mode exclusive`
    pub is_exclusive: bool,
    pub width_enabled: bool,
    pub width: u32,
    pub height_enabled: bool,
    pub height: u32,
    pub monitor_enabled: bool,
    /// 显示器索引（1 起始，对应 Unity `-monitor N`）
    pub monitor: u32,
    pub platform_type_enabled: bool,
    pub platform_type: u32,
    /// 启用自定义参数开关（与原版 `AreCommandLineArgumentsEnabled` 一致）
    pub arguments_enabled: bool,
    /// 额外自定义参数，例如 `"login_auth_ticket=xxxx"` 或自定义 Unity 参数
    pub extra_args: String,
    /// 启动游戏前将 `WINDOWS_HDR_ON_h3132281285` 写为 1（对应原版 `IsWindowsHDREnabled`）
    #[serde(default)]
    pub windows_hdr_enabled: bool,
    /// 使用当前米游社 Cookie 生成 `login_auth_ticket` 免登录进入游戏（对应原版 `UsingHoyolabAccount`）
    #[serde(default)]
    pub hoyolab_login_enabled: bool,
    /// 自定义启动目标程序路径（对应原版 `LaunchAdvancedStartProgramPath`）
    #[serde(default)]
    pub custom_program_path: String,
}

impl Default for LaunchConfig {
    fn default() -> Self {
        Self {
            game_exe_path: String::new(),
            scheme: LaunchSchemeKind::CnOfficial,
            is_fullscreen: true,
            is_borderless: false,
            is_exclusive: false,
            width_enabled: true,
            width: 1920,
            height_enabled: true,
            height: 1080,
            monitor_enabled: true,
            monitor: 1,
            platform_type_enabled: false,
            platform_type: 3,
            arguments_enabled: true,
            extra_args: String::new(),
            windows_hdr_enabled: false,
            hoyolab_login_enabled: false,
            custom_program_path: String::new(),
        }
    }
}

/// 与原版 `GameProcessFactory.CreateForDefault` 完全对齐的命令行参数构造。
pub fn build_arguments(cfg: &LaunchConfig) -> Vec<String> {
    if !cfg.arguments_enabled {
        return split_extra_args(&cfg.extra_args);
    }
    let mut args: Vec<String> = Vec::new();
    if cfg.is_borderless {
        args.push("-popupwindow".into());
    }
    if cfg.is_exclusive {
        args.push("-window-mode".into());
        args.push("exclusive".into());
    }
    args.push("-screen-fullscreen".into());
    args.push(if cfg.is_fullscreen { "1" } else { "0" }.into());
    if cfg.width_enabled {
        args.push("-screen-width".into());
        args.push(cfg.width.to_string());
    }
    if cfg.height_enabled {
        args.push("-screen-height".into());
        args.push(cfg.height.to_string());
    }
    if cfg.monitor_enabled {
        args.push("-monitor".into());
        args.push(cfg.monitor.max(1).to_string());
    }
    if cfg.platform_type_enabled {
        args.push("-platform_type".into());
        args.push(cfg.platform_type.to_string());
    }
    args.extend(split_extra_args(&cfg.extra_args));
    args
}

/// 将参数列表渲染为可复制的命令行预览文本（含 Windows 路径引号转义）。
pub fn format_preview(exe: &str, args: &[String]) -> String {
    let mut parts = vec![quote_windows_arg(exe)];
    parts.extend(args.iter().map(|a| quote_windows_arg(a)));
    parts.join(" ")
}

fn quote_windows_arg(arg: &str) -> String {
    if arg.is_empty() || arg.contains(' ') || arg.contains('\t') || arg.contains('"') {
        format!("\"{}\"", arg.replace('"', "\\\""))
    } else {
        arg.to_string()
    }
}

/// 轻量参数拆分：支持双引号包裹含空格的参数值，不经过 shell。
pub fn split_extra_args(s: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut in_quote = false;
    let mut has_token = false;
    for ch in s.chars() {
        match ch {
            '"' => {
                in_quote = !in_quote;
                has_token = true;
            }
            c if c.is_whitespace() && !in_quote => {
                if has_token {
                    out.push(std::mem::take(&mut cur));
                    has_token = false;
                }
            }
            c => {
                cur.push(c);
                has_token = true;
            }
        }
    }
    if has_token {
        out.push(cur);
    }
    out
}

/// 解析可执行文件路径：支持直接给 `YuanShen.exe`，或给安装根目录自动查找。
pub fn resolve_game_executable(input: &str, scheme: LaunchSchemeKind) -> AppResult<PathBuf> {
    let trimmed = input.trim().trim_matches('"');
    if trimmed.is_empty() {
        return Err(AppError::InvalidInput("请先设置游戏可执行文件路径".into()));
    }
    let p = PathBuf::from(trimmed);
    if p.is_file() {
        return Ok(p);
    }
    if p.is_dir() {
        let names: &[&str] = match scheme {
            LaunchSchemeKind::CnOfficial | LaunchSchemeKind::Cloud => &["YuanShen.exe"],
            LaunchSchemeKind::CnBilibili | LaunchSchemeKind::OverseaOfficial => {
                &["GenshinImpact.exe", "YuanShen.exe"]
            }
        };
        for name in names {
            let candidate = p.join(name);
            if candidate.is_file() {
                return Ok(candidate);
            }
        }
    }
    Err(AppError::InvalidInput(format!(
        "未找到游戏可执行文件：{trimmed}（请指向 YuanShen.exe 或 GenshinImpact.exe）"
    )))
}

pub fn launch_game(cfg: &LaunchConfig) -> AppResult<u32> {
    let exe = resolve_game_executable(&cfg.game_exe_path, cfg.scheme)?;
    launch_executable(&exe, &build_arguments(cfg))
}

/// 启动前准备：按需写入 Windows HDR 注册表、通过 stoken 换取 `login_auth_ticket` 追加到启动参数。
/// 请在后台线程调用（含网络请求与注册表写入）。
pub fn prepare_launch_config(cfg: &mut LaunchConfig, hoyolab_cookie: &str) -> AppResult<()> {
    if cfg.windows_hdr_enabled {
        apply_windows_hdr(cfg.scheme, true)?;
    }
    if cfg.hoyolab_login_enabled && cfg.scheme != LaunchSchemeKind::CnBilibili {
        let ticket =
            crate::hoyolab::create_login_auth_ticket(hoyolab_cookie, cfg.scheme.is_oversea())?;
        cfg.arguments_enabled = true;
        let token = format!("login_auth_ticket={ticket}");
        if !cfg
            .extra_args
            .split_whitespace()
            .any(|t| t.starts_with("login_auth_ticket="))
        {
            if !cfg.extra_args.trim().is_empty() {
                cfg.extra_args.push(' ');
            }
            cfg.extra_args.push_str(&token);
        }
    }
    Ok(())
}

pub fn launch_executable(exe: &Path, args: &[String]) -> AppResult<u32> {
    let cwd = exe.parent().unwrap_or_else(|| Path::new("."));
    let mut cmd = Command::new(exe);
    cmd.args(args).current_dir(cwd);
    // 直接传 argv，不经 shell，杜绝命令注入；不做任何进程内存修改。
    let child: Child = cmd
        .spawn()
        .map_err(|e| AppError::Io(format!("启动 {} 失败：{e}", exe.display())))?;
    Ok(child.id())
}

/// 在后台按各自延迟秒数依次启动延时程序列表（对应原版「启动延迟启动清单中程序」）。
pub fn spawn_delayed_programs(entries: Vec<crate::launcher::extras::DelayedProgram>) {
    for entry in entries {
        if entry.path.trim().is_empty() {
            continue;
        }
        std::thread::spawn(move || {
            if entry.delay_seconds > 0 {
                std::thread::sleep(std::time::Duration::from_secs(u64::from(
                    entry.delay_seconds,
                )));
            }
            let path = PathBuf::from(entry.path.trim());
            if !path.is_file() {
                return;
            }
            let mut cmd = Command::new(&path);
            if let Some(dir) = path.parent() {
                cmd.current_dir(dir);
            }
            let _ = cmd.spawn();
        });
    }
}

/// 启动米哈游启动器（HoYoPlay / 米哈游启动器），通过 URI Scheme。
pub fn open_launcher_scheme(scheme: LaunchSchemeKind) -> AppResult<()> {
    let uri = match scheme {
        LaunchSchemeKind::CnOfficial => "hyp://jGHBHlcOq1/1Z8W5NHUQb",
        LaunchSchemeKind::CnBilibili => "hyp://umfgRO5gh5/T2S0Gz4Dr2",
        LaunchSchemeKind::OverseaOfficial => "hyp://VYTpXlbWo8/gopR6Cufr3",
        LaunchSchemeKind::Cloud => "https://ys.mihoyo.com/cloud/",
    };
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        Command::new("rundll32")
            .args(["url.dll,FileProtocolHandler", uri])
            .creation_flags(0x0800_0000)
            .spawn()
            .map_err(|e| AppError::Io(format!("打开启动器失败：{e}")))?;
        Ok(())
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = uri;
        Err(AppError::InvalidInput(
            "启动器协议仅支持 Windows 平台".into(),
        ))
    }
}

/// 常见安装路径自动探测。
pub fn detect_common_game_paths() -> Vec<PathBuf> {
    let mut found = Vec::new();
    let roots = [
        "C:\\Program Files\\Genshin Impact",
        "C:\\Program Files\\GenshinImpact",
        "D:\\Genshin Impact",
        "D:\\Games\\Genshin Impact",
        "D:\\Program Files\\Genshin Impact",
        "E:\\Genshin Impact",
        "C:\\Program Files\\米哈游",
        "C:\\GenshinImpact",
    ];
    for root in roots {
        for sub in ["Genshin Impact Game", "GenshinImpact", "YuanShen", ""] {
            for exe in ["YuanShen.exe", "GenshinImpact.exe"] {
                let p = PathBuf::from(root).join(sub).join(exe);
                if p.is_file() && !found.contains(&p) {
                    found.push(p);
                }
            }
        }
    }
    found
}

/// 判断本地是否有正在运行的原神进程（Windows 进程快照查询，零外部子进程，杜绝后台弹黑框）。
pub fn is_game_running() -> bool {
    crate::injector::find_game_pid().is_some()
}

/// 从 `config.ini` 与 `Persistent/ScriptVersion` 读取本地游戏版本信息（与原版 `GameInstallationReader` 一致）。
/// 返回 `(game_version, config_version, script_version, channel, sub_channel)`。
pub fn read_local_game_info(
    exe: &Path,
) -> (
    Option<String>,
    Option<String>,
    Option<String>,
    Option<u32>,
    Option<u32>,
) {
    let dir = match exe.parent() {
        Some(d) => d,
        None => return (None, None, None, None, None),
    };
    let is_oversea = exe
        .file_name()
        .map(|n| {
            n.to_string_lossy()
                .eq_ignore_ascii_case("GenshinImpact.exe")
        })
        .unwrap_or(false);

    let mut game_ver = None;
    let mut cfg_ver = None;
    let mut channel = None;
    let mut sub_channel = None;
    if let Ok(text) = std::fs::read_to_string(dir.join("config.ini")) {
        for line in text.lines() {
            let Some((k, v)) = line.split_once('=') else {
                continue;
            };
            let (k, v) = (k.trim(), v.trim());
            if k.eq_ignore_ascii_case("game_version") {
                game_ver = Some(v.to_string());
                cfg_ver = Some(v.to_string());
            } else if k.eq_ignore_ascii_case("channel") {
                channel = v.parse().ok();
            } else if k.eq_ignore_ascii_case("sub_channel") {
                sub_channel = v.parse().ok();
            }
        }
    }

    let data_dir_name = if is_oversea {
        "GenshinImpact_Data"
    } else {
        "YuanShen_Data"
    };
    let script_ver = std::fs::read_to_string(
        dir.join(data_dir_name)
            .join("Persistent")
            .join("ScriptVersion"),
    )
    .ok()
    .map(|s| s.trim().to_string())
    .filter(|s| !s.is_empty());

    (game_ver, cfg_ver, script_ver, channel, sub_channel)
}

/// 当前系统显示器数量（用于 `-monitor` 下拉与「识别显示器」）。
pub fn monitor_count() -> u32 {
    #[cfg(windows)]
    {
        unsafe {
            let n = windows_sys::Win32::UI::WindowsAndMessaging::GetSystemMetrics(
                windows_sys::Win32::UI::WindowsAndMessaging::SM_CMONITORS,
            );
            if n > 0 {
                n as u32
            } else {
                1
            }
        }
    }
    #[cfg(not(windows))]
    {
        1
    }
}

/// 原神截图目录：`<游戏目录>/ScreenShot`（对应原版 `GameFileSystemExtension.ScreenShotDirectory`）。
pub fn screenshot_directory(exe: &Path) -> AppResult<PathBuf> {
    let dir = exe
        .parent()
        .ok_or_else(|| AppError::InvalidInput("无法确定游戏安装目录".into()))?;
    Ok(dir.join("ScreenShot"))
}

/// 结束正在运行的原神进程（通过 `OpenProcess(PROCESS_TERMINATE)` + `TerminateProcess`，不弹黑框）。
pub fn kill_game_processes() -> AppResult<u32> {
    #[cfg(windows)]
    {
        use std::time::Duration;
        use windows_sys::Win32::Foundation::CloseHandle;
        use windows_sys::Win32::System::Threading::{
            OpenProcess, TerminateProcess, PROCESS_TERMINATE,
        };
        let mut killed = 0u32;
        // TerminateProcess 异步生效，给进程退出留出时间并限制轮询上限，避免死循环
        for _ in 0..30 {
            let Some(pid) = crate::injector::find_game_pid() else {
                break;
            };
            unsafe {
                let h = OpenProcess(PROCESS_TERMINATE, 0, pid);
                if h.is_null() {
                    return Err(AppError::Io(format!(
                        "结束游戏进程 {pid} 失败（权限不足，请尝试以管理员身份运行本工具）"
                    )));
                }
                let ok = TerminateProcess(h, 1);
                CloseHandle(h);
                if ok == 0 {
                    return Err(AppError::Io(format!("结束游戏进程 {pid} 失败")));
                }
            }
            killed += 1;
            std::thread::sleep(Duration::from_millis(100));
        }
        Ok(killed)
    }
    #[cfg(not(windows))]
    {
        Err(AppError::InvalidInput(
            "结束游戏进程仅支持 Windows 平台".into(),
        ))
    }
}

/// 在 Windows 注册表中写入原神的 Windows HDR 开关（`WINDOWS_HDR_ON_h3132281285`）。
pub fn apply_windows_hdr(scheme: LaunchSchemeKind, enabled: bool) -> AppResult<()> {
    let subkey = if scheme == LaunchSchemeKind::OverseaOfficial {
        r"Software\miHoYo\Genshin Impact"
    } else {
        r"Software\miHoYo\原神"
    };
    write_registry_dword(subkey, "WINDOWS_HDR_ON_h3132281285", u32::from(enabled))
}

#[cfg(windows)]
fn write_registry_dword(subkey: &str, value_name: &str, value: u32) -> AppResult<()> {
    use windows_sys::Win32::System::Registry::{
        RegCloseKey, RegCreateKeyExW, RegSetValueExW, HKEY, HKEY_CURRENT_USER, KEY_SET_VALUE,
        REG_DWORD, REG_OPTION_NON_VOLATILE,
    };
    let sub_w: Vec<u16> = subkey.encode_utf16().chain(Some(0)).collect();
    let val_w: Vec<u16> = value_name.encode_utf16().chain(Some(0)).collect();
    unsafe {
        let mut hkey: HKEY = std::ptr::null_mut();
        let err = RegCreateKeyExW(
            HKEY_CURRENT_USER,
            sub_w.as_ptr(),
            0,
            std::ptr::null(),
            REG_OPTION_NON_VOLATILE,
            KEY_SET_VALUE,
            std::ptr::null(),
            &mut hkey,
            std::ptr::null_mut(),
        );
        if err != 0 || hkey.is_null() {
            return Err(AppError::Io(format!(
                "打开注册表项 {subkey} 失败（错误码 {err}）"
            )));
        }
        let err = RegSetValueExW(
            hkey,
            val_w.as_ptr(),
            0,
            REG_DWORD,
            value.to_le_bytes().as_ptr(),
            4,
        );
        RegCloseKey(hkey);
        if err != 0 {
            return Err(AppError::Io(format!(
                "写入注册表值 {value_name} 失败（错误码 {err}）"
            )));
        }
        Ok(())
    }
}

#[cfg(not(windows))]
fn write_registry_dword(_subkey: &str, _value_name: &str, _value: u32) -> AppResult<()> {
    Err(AppError::InvalidInput(
        "Windows HDR 注册表写入仅支持 Windows".into(),
    ))
}

/// 将游戏 `config.ini` 的 `channel` / `sub_channel` 切换为目标服务器（与原版 `LaunchExecutionChannelOptionsHandler` 一致）。
/// 返回是否发生了修改。
pub fn convert_game_channel(exe: &Path, scheme: LaunchSchemeKind) -> AppResult<bool> {
    let dir = exe
        .parent()
        .ok_or_else(|| AppError::InvalidInput("无法确定游戏安装目录".into()))?;
    let cfg_path = dir.join("config.ini");
    let text = std::fs::read_to_string(&cfg_path)
        .map_err(|e| AppError::Io(format!("读取游戏配置文件 {} 失败：{e}", cfg_path.display())))?;
    let (target_ch, target_sub, _) = scheme.channel_options();

    let mut found_ch = false;
    let mut found_sub = false;
    let mut cur_ch = None;
    let mut cur_sub = None;
    let mut out_lines = Vec::new();
    for line in text.lines() {
        if let Some((k, v)) = line.split_once('=') {
            let key = k.trim();
            if key.eq_ignore_ascii_case("channel") {
                found_ch = true;
                cur_ch = v.trim().parse::<u32>().ok();
                out_lines.push(format!("{key}={target_ch}"));
                continue;
            } else if key.eq_ignore_ascii_case("sub_channel") {
                found_sub = true;
                cur_sub = v.trim().parse::<u32>().ok();
                out_lines.push(format!("{key}={target_sub}"));
                continue;
            }
        }
        out_lines.push(line.to_string());
    }
    if !found_ch || !found_sub {
        return Err(AppError::InvalidInput(
            "config.ini 缺少 channel 或 sub_channel 配置项，无法安全转换".into(),
        ));
    }

    let changed = cur_ch != Some(target_ch) || cur_sub != Some(target_sub);
    if changed {
        let mut body = out_lines.join("\r\n");
        body.push_str("\r\n");
        // 先写备份再覆盖；若覆盖中途失败则从备份恢复原文件
        let bak_path = cfg_path.with_extension("ini.bak");
        std::fs::write(&bak_path, &text)
            .map_err(|e| AppError::Io(format!("备份 config.ini 失败：{e}")))?;
        if let Err(e) = std::fs::write(&cfg_path, body) {
            let _ = std::fs::write(&cfg_path, &text);
            return Err(AppError::Io(format!("写入 config.ini 失败：{e}")));
        }
    }
    Ok(changed)
}

/// 使用系统默认浏览器打开 URL。
pub fn open_url(url: &str) -> AppResult<()> {
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        Command::new("rundll32")
            .args(["url.dll,FileProtocolHandler", url])
            .creation_flags(CREATE_NO_WINDOW)
            .spawn()
            .map_err(|e| AppError::Io(format!("打开浏览器失败：{e}")))?;
        Ok(())
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = url;
        Err(AppError::InvalidInput(
            "当前平台不支持自动打开浏览器".into(),
        ))
    }
}
