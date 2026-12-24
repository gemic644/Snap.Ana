pub mod extras;
use std::path::{Path, PathBuf};
use std::process::{Child, Command};

use serde::{Deserialize, Serialize};

use crate::error::{AppError, AppResult};

/// 原神平台类型（`-platform_type`），与原版 `PlatformType` 枚举一致。
pub const PLATFORM_TYPES: [(u32, &str); 7] = [
    (3, "PC (3)"),
    (2, "安卓 (2)"),
    (1, "iOS (1)"),
    (12, "云·PC (12)"),
    (16, "云·Web iOS (16)"),
    (17, "云·Web PC (17)"),
    (20, "云·Web 触屏 (20)"),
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
        Command::new("rundll32")
            .args(["url.dll,FileProtocolHandler", uri])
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

/// 判断本地是否有正在运行的原神进程（仅查询名称，不打开句柄、不读写内存）。
pub fn is_game_running() -> bool {
    #[cfg(target_os = "windows")]
    {
        if let Ok(out) = Command::new("tasklist")
            .args(["/FI", "IMAGENAME eq YuanShen.exe", "/NH", "/FO", "CSV"])
            .output()
        {
            let s = String::from_utf8_lossy(&out.stdout).to_lowercase();
            if s.contains("yuanshen.exe") {
                return true;
            }
        }
        if let Ok(out) = Command::new("tasklist")
            .args(["/FI", "IMAGENAME eq GenshinImpact.exe", "/NH", "/FO", "CSV"])
            .output()
        {
            let s = String::from_utf8_lossy(&out.stdout).to_lowercase();
            if s.contains("genshinimpact.exe") {
                return true;
            }
        }
        false
    }
    #[cfg(not(target_os = "windows"))]
    {
        false
    }
}

/// 使用系统默认浏览器打开 URL。
pub fn open_url(url: &str) -> AppResult<()> {
    #[cfg(target_os = "windows")]
    {
        Command::new("rundll32")
            .args(["url.dll,FileProtocolHandler", url])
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
