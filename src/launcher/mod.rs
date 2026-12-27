pub mod automation;
pub mod extras;
pub mod shortcut;
pub mod version;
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

    /// 米哈游启动器 ID（与原版 `LaunchScheme.LauncherId` 一致）；云·原神没有本地启动器。
    pub fn launcher_id(self) -> Option<&'static str> {
        match self {
            Self::CnOfficial => Some("jGHBHlcOq1"),
            Self::CnBilibili => Some("umfgRO5gh5"),
            Self::OverseaOfficial => Some("VYTpXlbWo8"),
            Self::Cloud => None,
        }
    }

    /// 启动器内的游戏 ID（与原版 `LaunchScheme.GameId` 一致）。
    pub fn game_id(self) -> Option<&'static str> {
        match self {
            Self::CnOfficial => Some("1Z8W5NHUQb"),
            Self::CnBilibili => Some("T2S0Gz4Dr2"),
            Self::OverseaOfficial => Some("gopR6Cufr3"),
            Self::Cloud => None,
        }
    }

    /// 启动器接口根地址（国服 / 国际服）。
    pub fn hyp_api_root(self) -> Option<&'static str> {
        match self {
            Self::CnOfficial | Self::CnBilibili => Some("https://hyp-api.mihoyo.com"),
            Self::OverseaOfficial => Some("https://sg-hyp-api.hoyoverse.com"),
            Self::Cloud => None,
        }
    }

    /// 启动器识别本游戏用的 `biz` 标识（官方桌面快捷方式参数 `--game=<biz>`）。
    pub fn game_biz(self) -> Option<&'static str> {
        match self {
            Self::CnOfficial | Self::CnBilibili => Some("hk4e_cn"),
            Self::OverseaOfficial => Some("hk4e_global"),
            Self::Cloud => None,
        }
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

/// 启动米哈游启动器（HoYoPlay / 米哈游启动器）并打开当前服务器的游戏页。
///
/// 启动器注册的协议名带地区与渠道后缀（如 `HYP-cn`、`HYP-cn-1-1`），写死协议名会在未注册的机器上
/// 触发系统「找不到协议」弹窗；深度链接的 URL 格式又随启动器版本变化。因此这里读取注册表里该协议
/// 实际指向的启动器程序，用官方桌面快捷方式同样的 `--game=<biz>` 参数启动（仅当协议属于当前渠道时）。
pub fn open_official_launcher(scheme: LaunchSchemeKind) -> AppResult<()> {
    let biz = match scheme.game_biz() {
        Some(biz) => biz,
        // 云·原神没有本地启动器，沿用原有行为打开云游戏网页
        None => return open_url("https://ys.mihoyo.com/cloud/"),
    };
    #[cfg(windows)]
    {
        let (exe, channel_matched) = registered_launcher_executable(scheme).ok_or_else(|| {
            AppError::InvalidInput(
                "未找到已注册的米哈游启动器协议，请先安装并启动一次官方启动器".into(),
            )
        })?;
        use std::os::windows::process::CommandExt;
        let mut cmd = Command::new(&exe);
        // 只有协议确实属于当前渠道时才定位到游戏页；否则只打开启动器首页，
        // 避免向别的渠道启动器传入它不认识的游戏
        if channel_matched {
            cmd.arg(format!("--game={biz}"));
        }
        if let Some(dir) = exe.parent() {
            cmd.current_dir(dir);
        }
        cmd.creation_flags(0x0800_0000)
            .spawn()
            .map_err(|e| AppError::Io(format!("打开启动器失败：{e}")))?;
        Ok(())
    }
    #[cfg(not(windows))]
    {
        let _ = biz;
        Err(AppError::InvalidInput("启动器仅支持 Windows 平台".into()))
    }
}

/// 从协议处理命令（形如 `"D:\...\launcher.exe" "--url=%1"`）中取出程序路径。
#[cfg(windows)]
fn parse_handler_executable(command: &str) -> Option<PathBuf> {
    let command = command.trim();
    let path = match command.strip_prefix('"') {
        Some(rest) => &rest[..rest.find('"')?],
        None => command.split_whitespace().next()?,
    };
    (!path.is_empty()).then(|| PathBuf::from(path))
}

/// 读取注册表中启动器协议（`HYP-*`，带 `URL Protocol` 标记）的处理程序路径。
/// `HYP-<地区>` 是通用协议，`HYP-<地区>-<渠道>-<子渠道>` 指向对应渠道的启动器实例；
/// 优先取与当前服务器渠道一致的那个，都没有时退回任意一个已注册协议。
/// 返回值第二个元素表示协议是否属于当前渠道。
#[cfg(windows)]
fn registered_launcher_executable(scheme: LaunchSchemeKind) -> Option<(PathBuf, bool)> {
    use windows_sys::Win32::System::Registry::{
        RegCloseKey, RegEnumKeyExW, RegOpenKeyExW, RegQueryValueExW, HKEY, HKEY_CURRENT_USER,
        HKEY_LOCAL_MACHINE, KEY_ENUMERATE_SUB_KEYS, KEY_QUERY_VALUE, REG_SZ,
    };

    /// 读取字符串值；`name` 为空指针时读取默认值。值不存在或不是 `REG_SZ` 时返回 `None`，
    /// 空值返回空字符串（`URL Protocol` 标记按惯例就是空值）。
    fn read_string(hkey: HKEY, name: *const u16) -> Option<String> {
        let mut ty: u32 = 0;
        let mut len: u32 = 0;
        // 第一次调用只取类型与长度（lpdata 为空指针）
        let err = unsafe {
            RegQueryValueExW(
                hkey,
                name,
                std::ptr::null(),
                &mut ty,
                std::ptr::null_mut(),
                &mut len,
            )
        };
        if err != 0 || ty != REG_SZ {
            return None;
        }
        let mut buf = vec![0u16; (len as usize / 2) + 1];
        let err = unsafe {
            RegQueryValueExW(
                hkey,
                name,
                std::ptr::null(),
                &mut ty,
                buf.as_mut_ptr().cast(),
                &mut len,
            )
        };
        if err != 0 {
            return None;
        }
        let end = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
        Some(String::from_utf16_lossy(&buf[..end]))
    }

    fn open(parent: HKEY, path: &str, access: u32) -> Option<HKEY> {
        let path_w: Vec<u16> = path.encode_utf16().chain(Some(0)).collect();
        let mut key: HKEY = std::ptr::null_mut();
        let err = unsafe { RegOpenKeyExW(parent, path_w.as_ptr(), 0, access, &mut key) };
        (err == 0 && !key.is_null()).then_some(key)
    }

    let (channel, sub_channel, _) = scheme.channel_options();
    let suffix = format!("-{channel}-{sub_channel}");
    let marker: Vec<u16> = "URL Protocol".encode_utf16().chain(Some(0)).collect();
    let mut fallback: Option<(PathBuf, bool)> = None;
    for root in [HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE] {
        let Some(classes) = open(root, "Software\\Classes", KEY_ENUMERATE_SUB_KEYS) else {
            continue;
        };
        let mut index = 0u32;
        loop {
            let mut name_buf = [0u16; 256];
            let mut name_len = name_buf.len() as u32;
            let err = unsafe {
                RegEnumKeyExW(
                    classes,
                    index,
                    name_buf.as_mut_ptr(),
                    &mut name_len,
                    std::ptr::null(),
                    std::ptr::null_mut(),
                    std::ptr::null_mut(),
                    std::ptr::null_mut(),
                )
            };
            if err != 0 {
                break;
            }
            index += 1;
            let name = String::from_utf16_lossy(&name_buf[..name_len as usize]);
            let lower = name.to_ascii_lowercase();
            // 协议名由启动器决定（地区与渠道后缀可变），这里只按前缀识别
            if !lower.starts_with("hyp-") {
                continue;
            }
            let Some(protocol) = open(classes, &name, KEY_QUERY_VALUE) else {
                continue;
            };
            let is_protocol = read_string(protocol, marker.as_ptr()).is_some();
            unsafe { RegCloseKey(protocol) };
            if !is_protocol {
                continue;
            }
            let Some(handler) = open(
                classes,
                &format!("{name}\\shell\\open\\command"),
                KEY_QUERY_VALUE,
            ) else {
                continue;
            };
            let command = read_string(handler, std::ptr::null());
            unsafe { RegCloseKey(handler) };
            let Some(exe) = command.as_deref().and_then(parse_handler_executable) else {
                continue;
            };
            if !exe.is_file() {
                continue;
            }
            if lower.ends_with(&suffix) {
                unsafe { RegCloseKey(classes) };
                return Some((exe, true));
            }
            fallback.get_or_insert((exe, false));
        }
        unsafe { RegCloseKey(classes) };
    }
    fallback
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;

    #[test]
    fn handler_command_yields_launcher_path() {
        let quoted = r#""D:\Game\mhy\miHoYo Launcher\launcher.exe" "--url=%1""#;
        assert_eq!(
            parse_handler_executable(quoted),
            Some(PathBuf::from(r"D:\Game\mhy\miHoYo Launcher\launcher.exe"))
        );
        assert_eq!(
            parse_handler_executable(r#"C:\HYP\launcher.exe --url=%1"#),
            Some(PathBuf::from(r"C:\HYP\launcher.exe"))
        );
        assert_eq!(parse_handler_executable(r#""unterminated"#), None);
        assert_eq!(parse_handler_executable("   "), None);
    }

    /// 不依赖本机是否安装启动器：没装时返回 `None`，装了时必须指向真实存在的启动器程序。
    #[test]
    fn registered_launcher_executable_is_absent_or_points_to_a_file() {
        for scheme in [
            LaunchSchemeKind::CnOfficial,
            LaunchSchemeKind::CnBilibili,
            LaunchSchemeKind::OverseaOfficial,
        ] {
            if let Some((exe, _)) = registered_launcher_executable(scheme) {
                assert!(exe.is_file(), "{exe:?} 必须存在");
                assert!(
                    exe.file_name()
                        .is_some_and(|n| n.eq_ignore_ascii_case("launcher.exe")),
                    "协议处理程序应为启动器主程序：{exe:?}"
                );
            }
        }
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
