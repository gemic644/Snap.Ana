//! 反馈中心的非 UI 核心逻辑：客户端信息收集、诊断报告生成、Issue 预填 URL 构造（含长度预算）与完整附件导出。
//! 与 `ui::page_feedback` 分离以便单元测试覆盖，并保证所有输出统一脱敏。

use std::path::{Path, PathBuf};

use crate::config::AppSettings;
use crate::logger;

pub const ISSUES_NEW_URL: &str = "https://github.com/gemic644/Snap.Ana/issues/new";
pub const ISSUES_LIST_URL: &str = "https://github.com/gemic644/Snap.Ana/issues";
pub const RELEASES_URL: &str = "https://github.com/gemic644/Snap.Ana/releases";
pub const REPO_URL: &str = "https://github.com/gemic644/Snap.Ana";

/// 一键提交 Issue 的预填 URL 总长度预算（字符数）。
/// 浏览器地址栏上限远高于此，但 GitHub 前置反向代理通常拒绝超过 8KB~16KB 的请求头（414），
/// 预填 URL 控制在 ~7.2KB 以内可稳定打开，超出部分的日志通过剪贴板完整报告与磁盘附件补齐。
pub const MAX_ISSUE_URL_LEN: usize = 7200;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FeedbackCategory {
    Bug,
    Feature,
    Question,
}

impl FeedbackCategory {
    pub fn label(self) -> &'static str {
        match self {
            Self::Bug => "问题反馈 (Bug)",
            Self::Feature => "功能建议 (Feature)",
            Self::Question => "使用咨询 (Question)",
        }
    }

    pub fn title_prefix(self) -> &'static str {
        match self {
            Self::Bug => "[Bug] ",
            Self::Feature => "[Feature] ",
            Self::Question => "[Question] ",
        }
    }

    pub fn issue_label(self) -> &'static str {
        match self {
            Self::Bug => "bug",
            Self::Feature => "enhancement",
            Self::Question => "question",
        }
    }
}

#[derive(Debug, Clone)]
pub struct ClientInfo {
    pub version: String,
    pub exe_path: String,
    pub os_version: String,
    pub os_arch: String,
    pub cpu_name: String,
    pub cpu_cores: usize,
    pub memory_summary: String,
    pub elevated: bool,
    pub proxy: String,
    pub server_region: String,
    pub launch_scheme: String,
    pub device_id: String,
    pub timezone_offset: String,
}

pub fn compute_device_id() -> String {
    use std::hash::{Hash, Hasher};
    let mut base = String::new();
    for var in ["COMPUTERNAME", "USERNAME", "PROCESSOR_IDENTIFIER"] {
        if let Ok(v) = std::env::var(var) {
            base.push_str(&v);
            base.push('|');
        }
    }
    let mut out = String::with_capacity(32);
    for seed in 0u64..4 {
        let mut h = std::collections::hash_map::DefaultHasher::new();
        seed.hash(&mut h);
        base.hash(&mut h);
        let v = h.finish();
        out.push_str(&format!("{:08X}", (v as u32) ^ ((v >> 32) as u32)));
    }
    out
}

pub fn server_region_text(uid_input: &str) -> String {
    let uid = uid_input.trim();
    if uid.is_empty() {
        return "未设置 UID（未定）".into();
    }
    let server =
        crate::models::server_region(uid).unwrap_or(if crate::models::is_oversea_uid(uid) {
            "os_asia"
        } else {
            "cn_gf01"
        });
    if crate::models::is_oversea_uid(uid) {
        format!("国际服 ({server})")
    } else {
        format!("国服 ({server})")
    }
}

pub fn collect_client_info(settings: &AppSettings, device_id: &str) -> ClientInfo {
    let exe_path = std::env::current_exe()
        .map(|p| p.display().to_string())
        .unwrap_or_else(|_| "未知".into());
    let cpu_name = std::env::var("PROCESSOR_IDENTIFIER")
        .unwrap_or_else(|_| std::env::consts::ARCH.to_string());
    let cpu_cores = std::thread::available_parallelism()
        .map(|n| n.get())
        .unwrap_or(1);
    let offset = chrono::Local::now().offset().local_minus_utc() / 3600;

    ClientInfo {
        version: crate::VERSION.to_string(),
        exe_path,
        os_version: os_version_string(),
        os_arch: format!("{} ({} 位)", std::env::consts::ARCH, usize::BITS),
        cpu_name,
        cpu_cores,
        memory_summary: memory_summary(),
        elevated: crate::injector::is_process_elevated(),
        proxy: system_proxy_summary(),
        server_region: server_region_text(&settings.uid_input),
        launch_scheme: settings.launch.scheme.label().to_string(),
        device_id: device_id.to_string(),
        timezone_offset: format!("UTC{:+03}:00", offset),
    }
}

impl ClientInfo {
    pub fn markdown(&self) -> String {
        format!(
            "| 项目 | 值 |\n| --- | --- |\n\
             | 应用版本 | Snap.Ana v{} |\n\
             | 程序路径 | {} |\n\
             | 操作系统 | {} |\n\
             | 系统架构 | {} |\n\
             | 处理器 | {} ({} 逻辑核心) |\n\
             | 物理内存 | {} |\n\
             | 管理员权限 | {} |\n\
             | 时区 | {} |\n\
             | 当前代理 | {} |\n\
             | 账号服务器 | {} |\n\
             | 启动方案 | {} |\n\
             | 设备 ID | `{}` |",
            self.version,
            self.exe_path,
            self.os_version,
            self.os_arch,
            self.cpu_name,
            self.cpu_cores,
            self.memory_summary,
            if self.elevated {
                "已获取（管理员）"
            } else {
                "普通权限"
            },
            self.timezone_offset,
            self.proxy,
            self.server_region,
            self.launch_scheme,
            self.device_id,
        )
    }
}

/// 环境诊断报告（不含全量日志，长度紧凑，可用于在线诊断卡与文本导出）。
pub fn build_diagnostic_report(
    settings: &AppSettings,
    items_count: usize,
    info: &ClientInfo,
) -> String {
    let db_path = crate::storage::default_db_path();
    let local_now = chrono::Local::now().format("%Y-%m-%d %H:%M:%S");
    let game_exe = if settings.launch.game_exe_path.is_empty() {
        "未设置".to_string()
    } else {
        settings.launch.game_exe_path.clone()
    };
    let game_exists = crate::launcher::resolve_game_executable(
        &settings.launch.game_exe_path,
        settings.launch.scheme,
    )
    .is_ok();
    let unlocker_dll = match crate::injector::resolve_unlocker_dll(&settings.unlocker.dll_path) {
        Ok(p) => format!("就绪（{}）", p.display()),
        Err(e) => format!("未就绪（{e}）"),
    };
    let raw = format!(
        "Snap.Ana 诊断报告\n\
         时间: {local_now} ({})\n\
         版本: {}\n\
         操作系统: {} {}\n\
         处理器: {} ({} 核) | 内存: {}\n\
         管理员权限: {}\n\
         当前代理: {}\n\
         账号服务器: {} | 启动方案: {}\n\
         本地数据库: {} (存在: {})\n\
         祈愿记录总数: {}\n\
         游戏路径: {} (有效: {}，当前运行中: {})\n\
         解锁器 DLL: {} | 注入开关: {} | 目标帧率: {}\n\
         Cookie 是否已填: {} (记住 Cookie: {})\n\
         当前 UID: {}\n\
         渲染后端: CPUI 纯 CPU 即时模式渲染（未使用 Webview2）",
        info.timezone_offset,
        crate::VERSION,
        info.os_version,
        info.os_arch,
        info.cpu_name,
        info.cpu_cores,
        info.memory_summary,
        if info.elevated { "是" } else { "否" },
        info.proxy,
        info.server_region,
        info.launch_scheme,
        db_path.display(),
        db_path.exists(),
        items_count,
        game_exe,
        game_exists,
        crate::launcher::is_game_running(),
        unlocker_dll,
        if settings.unlocker.enabled {
            "开启"
        } else {
            "关闭"
        },
        settings.unlocker.target_fps,
        !settings.cookie.trim().is_empty(),
        settings.remember_cookie,
        if settings.uid_input.is_empty() {
            "未设置"
        } else {
            &settings.uid_input
        },
    );
    logger::redact_with_secrets(&raw, &settings.cookies_for_redaction())
}

/// 生成的待提交材料：包含浏览器预填 URL、完整 Markdown 报告（供剪贴板/文件）与已写入磁盘的附件路径。
#[derive(Debug, Clone)]
pub struct PreparedIssue {
    pub title: String,
    pub issue_url: String,
    pub full_markdown: String,
    /// 预填 URL 中是否已包含全部日志（false 表示超出 URL 预算，完整内容在剪贴板与附件文件中）
    pub prefill_has_all_logs: bool,
    pub report_file: PathBuf,
    pub log_file: PathBuf,
}

/// 生成完整 Markdown 报告（含全部磁盘与内存日志），并写盘 `.md` 与 `.log` 附件到指定目录。
/// `all_logs` 由调用方传入（一般为 `logger::read_all_logs()`），此处负责统一脱敏，保持函数无全局状态依赖。
#[allow(clippy::too_many_arguments)]
pub fn prepare_issue(
    out_dir: &Path,
    settings: &AppSettings,
    items_count: usize,
    info: &ClientInfo,
    category: FeedbackCategory,
    summary: &str,
    description: &str,
    steps: &str,
    all_logs: &str,
) -> std::io::Result<PreparedIssue> {
    let secrets = settings.cookies_for_redaction();
    let ts = chrono::Local::now().format("%Y%m%d-%H%M%S%3f");
    std::fs::create_dir_all(out_dir)?;

    let diag = build_diagnostic_report(settings, items_count, info);
    let full_logs = logger::redact_with_secrets(all_logs, &secrets);
    let full_logs_clean = if full_logs.trim().is_empty() {
        "（当前会话暂无日志记录）".to_string()
    } else {
        full_logs
    };

    let summary_clean = logger::redact_with_secrets(summary.trim(), &secrets);
    let desc_clean = logger::redact_with_secrets(description.trim(), &secrets);
    let steps_clean = logger::redact_with_secrets(steps.trim(), &secrets);

    let title = {
        let s = if summary_clean.is_empty() {
            "（请在网页中补充一句话标题）".to_string()
        } else {
            summary_clean.replace('\n', " ")
        };
        format!("{}{}", category.title_prefix(), s)
    };

    // 完整 Markdown 报告（用于剪贴板与 .md 附件上传）
    let mut full_md = String::new();
    full_md.push_str(&format!("### 问题类型\n{}\n\n", category.label()));
    full_md.push_str(&format!(
        "### 问题概述\n{}\n\n",
        if summary_clean.is_empty() {
            "（未填写）"
        } else {
            &summary_clean
        }
    ));
    full_md.push_str(&format!(
        "### 详细描述与期望行为\n{}\n\n",
        if desc_clean.is_empty() {
            "（未填写）"
        } else {
            &desc_clean
        }
    ));
    full_md.push_str(&format!(
        "### 复现步骤\n{}\n\n",
        if steps_clean.is_empty() {
            "（未填写）"
        } else {
            &steps_clean
        }
    ));
    full_md.push_str("### 客户端信息\n");
    full_md.push_str(&info.markdown());
    full_md.push_str("\n\n### 环境诊断报告\n```text\n");
    full_md.push_str(&diag);
    full_md.push_str("\n```\n\n### 完整运行日志（已自动脱敏 Cookie / authkey / token）\n```log\n");
    full_md.push_str(&full_logs_clean);
    if !full_md.ends_with('\n') {
        full_md.push('\n');
    }
    full_md.push_str("```\n");
    full_md = logger::redact_with_secrets(&full_md, &secrets);

    // 计算在 URL 预算内能容纳多少预填正文。
    // 注意：Markdown 表格符号 `|` 与中文 UTF-8 百分号编码（1 汉字=9 字符）开销很大，
    // 因此预填 URL 正文使用紧凑行式环境信息（完整 Markdown 表格保留在剪贴板与 .md 附件中），把预算留给日志。
    let tail_notice = "\n\n---\n> 本正文由 Snap.Ana「一键提交 Issue」生成。若含全部日志的完整报告已复制到剪贴板，可在本页 Ctrl+V 粘贴替换；也可将自动生成的 `.log` / `.md` 文件直接拖入本页作为附件上传。\n";
    let compact_info = format!(
        "- 版本：Snap.Ana v{} | 系统：{} {}\n\
         - CPU：{}（{} 核）| 内存：{}\n\
         - 管理员权限：{} | 当前代理：{} | 区服：{} | 启动方案：{}\n\
         - UID：{} | 设备 ID：`{}`",
        info.version,
        info.os_version,
        info.os_arch,
        info.cpu_name,
        info.cpu_cores,
        info.memory_summary,
        if info.elevated { "是" } else { "否" },
        info.proxy,
        info.server_region,
        info.launch_scheme,
        if settings.uid_input.is_empty() {
            "未设置"
        } else {
            settings.uid_input.trim()
        },
        info.device_id,
    );

    let label = category.issue_label();
    let base_url_len = ISSUES_NEW_URL.len()
        + "?title=".len()
        + percent_encode(&title).len()
        + "&labels=".len()
        + percent_encode(label).len()
        + "&body=".len();
    // 预留 120 字符余量给浏览器/启动器对特殊字符的潜在再编码
    let body_encoded_budget = MAX_ISSUE_URL_LEN.saturating_sub(base_url_len + 120);

    let log_lines: Vec<&str> = full_logs_clean.lines().collect();
    // 逐级收缩正文头部（完整版 → 精简描述版），始终把剩余预算留给最新日志
    let heads = [
        format!(
            "### 问题类型\n{}\n\n### 问题概述\n{}\n\n### 详细描述\n{}\n\n### 复现步骤\n{}\n\n### 客户端信息\n{}\n\n### 环境诊断\n```text\n{}\n```\n\n### 运行日志\n```log\n",
            category.label(),
            non_empty(&summary_clean),
            non_empty(&desc_clean),
            non_empty(&steps_clean),
            compact_info,
            diag,
        ),
        format!(
            "### 问题概述\n{}\n\n### 详细描述\n{}\n\n### 客户端信息\n{}\n\n### 运行日志\n```log\n",
            summary_clean.chars().take(60).collect::<String>(),
            desc_clean.chars().take(200).collect::<String>(),
            compact_info,
        ),
    ];

    let mut chosen_body = String::new();
    let mut has_all_logs = false;
    for head in &heads {
        let (log_section, all_ok) =
            fit_logs_into_budget(head, &log_lines, tail_notice, body_encoded_budget);
        let candidate = format!("{head}{log_section}```{tail_notice}");
        has_all_logs = all_ok;
        chosen_body = candidate;
        if percent_encode(&chosen_body).len() <= body_encoded_budget {
            break;
        }
    }

    let mut issue_url = build_issue_url_with_label(&title, label, &chosen_body);
    if issue_url.len() > MAX_ISSUE_URL_LEN {
        // 最后兜底：按 UTF-8 字符边界截断未编码正文，保证 URL 总长度严格在预算内
        let mut kept = String::new();
        for ch in chosen_body.chars() {
            let candidate = format!("{kept}{ch}");
            if build_issue_url_with_label(&title, label, &candidate).len() > MAX_ISSUE_URL_LEN {
                break;
            }
            kept.push(ch);
        }
        issue_url = build_issue_url_with_label(&title, label, &kept);
    }

    let report_file = out_dir.join(format!("snap-ana-issue-{ts}.md"));
    let log_file = out_dir.join(format!("snap-ana-logs-{ts}.log"));
    std::fs::write(&report_file, &full_md)?;
    std::fs::write(&log_file, &full_logs_clean)?;

    Ok(PreparedIssue {
        title,
        issue_url,
        full_markdown: full_md,
        prefill_has_all_logs: has_all_logs,
        report_file,
        log_file,
    })
}

fn fit_logs_into_budget(
    head_md: &str,
    lines: &[&str],
    tail_notice: &str,
    budget: usize,
) -> (String, bool) {
    let all_text = lines.join("\n");
    if percent_encode(&format!("{head_md}{all_text}```\n{tail_notice}")).len() <= budget {
        return (format!("{all_text}\n"), true);
    }
    // 最新日志放在末尾最重要，因此从后往前取行，直到接近预算（预留 1.5KB 给省略提示）
    let reserve = 1500usize.min(budget / 4);
    let mut chosen: Vec<&str> = Vec::new();
    let mut used = percent_encode(head_md).len() + 120;
    for line in lines.iter().rev() {
        let encoded_len = percent_encode(line).len() + 3; // \n 编码开销
        if used + encoded_len + reserve > budget {
            break;
        }
        used += encoded_len;
        chosen.push(line);
    }
    chosen.reverse();
    let omitted = lines.len().saturating_sub(chosen.len());
    let mut out = String::new();
    if omitted > 0 {
        out.push_str(&format!(
            "...（受浏览器 URL 长度限制，省略了前 {omitted} 行早期日志；完整日志请粘贴剪贴板或拖入附件文件）...\n"
        ));
    }
    out.push_str(&chosen.join("\n"));
    if !chosen.is_empty() {
        out.push('\n');
    }
    (out, omitted == 0)
}

pub fn build_issue_url(title: &str, body: &str) -> String {
    build_issue_url_with_label(title, "bug", body)
}

fn build_issue_url_with_label(title: &str, label: &str, body: &str) -> String {
    format!(
        "{}?title={}&labels={}&body={}",
        ISSUES_NEW_URL,
        percent_encode(title),
        percent_encode(label),
        percent_encode(body)
    )
}

fn non_empty(s: &str) -> &str {
    if s.is_empty() {
        "（未填写）"
    } else {
        s
    }
}

pub fn percent_encode(s: &str) -> String {
    percent_encoding::utf8_percent_encode(s, percent_encoding::NON_ALPHANUMERIC).to_string()
}

fn os_version_string() -> String {
    #[cfg(windows)]
    unsafe {
        #[repr(C)]
        struct OsVersionInfoExW {
            dw_os_version_info_size: u32,
            dw_major_version: u32,
            dw_minor_version: u32,
            dw_build_number: u32,
            dw_platform_id: u32,
            sz_csd_version: [u16; 128],
            w_service_pack_major: u16,
            w_service_pack_minor: u16,
            w_suite_mask: u16,
            w_product_type: u8,
            w_reserved: u8,
        }
        #[link(name = "ntdll")]
        extern "system" {
            fn RtlGetVersion(info: *mut OsVersionInfoExW) -> i32;
        }
        let mut info = OsVersionInfoExW {
            dw_os_version_info_size: std::mem::size_of::<OsVersionInfoExW>() as u32,
            dw_major_version: 0,
            dw_minor_version: 0,
            dw_build_number: 0,
            dw_platform_id: 0,
            sz_csd_version: [0; 128],
            w_service_pack_major: 0,
            w_service_pack_minor: 0,
            w_suite_mask: 0,
            w_product_type: 0,
            w_reserved: 0,
        };
        if RtlGetVersion(&mut info) == 0 {
            let name = if info.dw_major_version == 10 && info.dw_build_number >= 22000 {
                "Windows 11"
            } else if info.dw_major_version == 10 {
                "Windows 10"
            } else {
                "Windows"
            };
            return format!(
                "{} {}.{}.{}",
                name, info.dw_major_version, info.dw_minor_version, info.dw_build_number
            );
        }
    }
    std::env::consts::OS.to_string()
}

fn memory_summary() -> String {
    #[cfg(windows)]
    unsafe {
        #[repr(C)]
        struct MemoryStatusEx {
            dw_length: u32,
            dw_memory_load: u32,
            ull_total_phys: u64,
            ull_avail_phys: u64,
            ull_total_page_file: u64,
            ull_avail_page_file: u64,
            ull_total_virtual: u64,
            ull_avail_virtual: u64,
            ull_avail_extended_virtual: u64,
        }
        extern "system" {
            fn GlobalMemoryStatusEx(buf: *mut MemoryStatusEx) -> i32;
        }
        let mut m = MemoryStatusEx {
            dw_length: std::mem::size_of::<MemoryStatusEx>() as u32,
            dw_memory_load: 0,
            ull_total_phys: 0,
            ull_avail_phys: 0,
            ull_total_page_file: 0,
            ull_avail_page_file: 0,
            ull_total_virtual: 0,
            ull_avail_virtual: 0,
            ull_avail_extended_virtual: 0,
        };
        if GlobalMemoryStatusEx(&mut m) != 0 {
            let gib = |b: u64| b as f64 / (1024.0 * 1024.0 * 1024.0);
            return format!(
                "总计 {:.1} GB，可用 {:.1} GB（负载 {}%）",
                gib(m.ull_total_phys),
                gib(m.ull_avail_phys),
                m.dw_memory_load
            );
        }
    }
    "未知".into()
}

fn system_proxy_summary() -> String {
    #[cfg(windows)]
    if let Some(p) = windows_registry_proxy() {
        return logger::redact(&p);
    }
    for var in [
        "HTTPS_PROXY",
        "https_proxy",
        "HTTP_PROXY",
        "http_proxy",
        "ALL_PROXY",
    ] {
        if let Ok(v) = std::env::var(var) {
            if !v.trim().is_empty() {
                return logger::redact(v.trim());
            }
        }
    }
    "无代理（直连）".into()
}

#[cfg(windows)]
fn windows_registry_proxy() -> Option<String> {
    unsafe {
        use std::ffi::c_void;
        #[link(name = "advapi32")]
        extern "system" {
            fn RegOpenKeyExW(
                hkey: *mut c_void,
                sub_key: *const u16,
                options: u32,
                access: u32,
                result: *mut *mut c_void,
            ) -> i32;
            fn RegQueryValueExW(
                hkey: *mut c_void,
                value_name: *const u16,
                reserved: *mut u32,
                type_: *mut u32,
                data: *mut u8,
                size: *mut u32,
            ) -> i32;
            fn RegCloseKey(hkey: *mut c_void) -> i32;
        }
        fn wide(s: &str) -> Vec<u16> {
            s.encode_utf16().chain(std::iter::once(0)).collect()
        }
        const HKEY_CURRENT_USER: usize = 0x8000_0000;
        const KEY_READ: u32 = 0x20019;
        let mut key: *mut c_void = std::ptr::null_mut();
        if RegOpenKeyExW(
            HKEY_CURRENT_USER as *mut c_void,
            wide("Software\\Microsoft\\Windows\\CurrentVersion\\Internet Settings").as_ptr(),
            0,
            KEY_READ,
            &mut key,
        ) != 0
        {
            return None;
        }
        let mut enable: u32 = 0;
        let mut size = 4u32;
        let enable_ok = RegQueryValueExW(
            key,
            wide("ProxyEnable").as_ptr(),
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            &mut enable as *mut u32 as *mut u8,
            &mut size,
        ) == 0;

        let mut server = [0u16; 512];
        let mut server_bytes = (server.len() * 2) as u32;
        let server_ok = RegQueryValueExW(
            key,
            wide("ProxyServer").as_ptr(),
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            server.as_mut_ptr() as *mut u8,
            &mut server_bytes,
        ) == 0;
        RegCloseKey(key);

        if !enable_ok || enable == 0 {
            return None;
        }
        if server_ok {
            let len = server.iter().position(|&c| c == 0).unwrap_or(server.len());
            let s = String::from_utf16_lossy(&server[..len]);
            if !s.trim().is_empty() {
                return Some(format!("系统代理已启用 ({s})"));
            }
        }
        Some("系统代理已启用（未读取到地址，可能为 PAC 脚本）".into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    #[test]
    fn server_region_detects_cn_and_oversea() {
        assert!(server_region_text("123456789").contains("国服"));
        assert!(server_region_text("812345678").contains("国际服"));
        assert!(server_region_text("").contains("未设置"));
    }

    #[test]
    fn client_info_markdown_contains_key_fields() {
        let settings = AppSettings::default();
        let info = collect_client_info(&settings, "ABCDEF0123456789");
        let md = info.markdown();
        assert!(md.contains(crate::VERSION));
        assert!(md.contains("CPUI") || md.contains("程序路径"));
        assert!(md.contains("ABCDEF0123456789"));
        assert!(md.contains("当前代理"));
    }

    #[test]
    fn diagnostic_report_keeps_existing_contract_and_hides_cookie() {
        let mut settings = AppSettings::default();
        settings.cookie = "cookie_token_v2=VERY_SECRET_COOKIE_123".into();
        settings.remember_cookie = true;
        let info = collect_client_info(&settings, "DEVICE1234");
        let report = build_diagnostic_report(&settings, 42, &info);
        assert!(report.contains("Snap.Ana 诊断报告"));
        assert!(report.contains(crate::VERSION));
        assert!(report.contains("解锁器 DLL:"));
        assert!(!report.contains("VERY_SECRET_COOKIE_123"));
        assert!(report.contains("CPUI"));
    }

    #[test]
    fn prepare_issue_keeps_prefill_url_within_budget_and_writes_full_files() {
        let tmp = tempfile::tempdir().unwrap();
        // 构造大量日志以触发 URL 长度截断分支（纯函数传参，不依赖全局日志单例）
        let mut all_logs: String = (0..800)
            .map(|i| format!("[2026-12-26 12:00:{:02}] [INFO] filler line number {i} with padding xxxxxxxxxxxxxxxx\n", i % 60))
            .collect();
        all_logs.push_str("recent_tail_marker ERROR failed with cookie_token=leakme123456\n");

        let mut settings = AppSettings::default();
        settings.cookie = "my_live_session_cookie_secret_999".into();
        let info = collect_client_info(&settings, "DEV123");
        let prepared = prepare_issue(
            tmp.path(),
            &settings,
            100,
            &info,
            FeedbackCategory::Bug,
            "祈愿抓取失败 title=测试",
            "点击抓取后提示 403，且包含 my_live_session_cookie_secret_999",
            "1. 打开祈愿记录\n2. 点击提取",
            &all_logs,
        )
        .unwrap();

        assert!(
            prepared.issue_url.len() <= MAX_ISSUE_URL_LEN,
            "URL 长度 {} 超预算",
            prepared.issue_url.len()
        );
        assert!(prepared.issue_url.starts_with(ISSUES_NEW_URL));
        assert!(prepared.issue_url.contains("labels=bug"));
        assert!(!prepared.prefill_has_all_logs, "长日志应触发预算截断标记");

        assert!(prepared.report_file.exists());
        assert!(prepared.log_file.exists());
        let md = std::fs::read_to_string(&prepared.report_file).unwrap();
        assert!(md.contains("recent_tail_marker"));
        assert!(
            md.contains("filler line number 0 "),
            "完整报告应保留全部日志"
        );
        assert!(
            !md.contains("my_live_session_cookie_secret_999"),
            "完整报告不得泄露 Cookie"
        );
        assert!(
            !md.contains("leakme123456"),
            "完整报告不得泄露 cookie_token 参数"
        );

        // 校验预填 URL 参数可被正确解码
        let query = prepared.issue_url.split_once('?').unwrap().1;
        let mut got_title = false;
        for pair in query.split('&') {
            let (k, v) = pair.split_once('=').unwrap();
            let decoded = percent_encoding::percent_decode_str(v)
                .decode_utf8_lossy()
                .into_owned();
            if k == "title" {
                got_title = true;
                assert!(decoded.starts_with("[Bug] "));
                assert!(decoded.contains("祈愿抓取失败"));
            }
        }
        assert!(got_title);
    }

    #[test]
    fn percent_encode_handles_unicode_and_special_chars() {
        let enc = percent_encode("a b&c=中文");
        assert!(!enc.contains(' '));
        assert!(!enc.contains('&'));
        assert_eq!(
            percent_encoding::percent_decode_str(&enc)
                .decode_utf8()
                .unwrap(),
            "a b&c=中文"
        );
        let _ = Path::new(".");
    }
}
