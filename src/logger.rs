//! 轻量运行日志：同时写入内存环形缓冲与磁盘滚动日志文件，供反馈中心诊断、预览与 Issue 提交复用。
//! 所有写入路径（内存与文件）在入库前统一执行敏感信息脱敏。

use std::collections::VecDeque;
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, OnceLock};

const MEM_CAPACITY: usize = 1500;
const MAX_LOG_FILE_BYTES: u64 = 5 * 1024 * 1024;
const KEEP_LOG_FILES: usize = 5;
/// 单个日志文件在汇总导出时最多读取尾部字节数，避免极端情况下撑爆内存与 Issue 附件
const EXPORT_TAIL_BYTES: usize = 512 * 1024;

static LOGGER: OnceLock<Logger> = OnceLock::new();
static PANIC_HOOK_INSTALLED: AtomicBool = AtomicBool::new(false);

struct Logger {
    dir: Mutex<Option<PathBuf>>,
    mem: Mutex<VecDeque<String>>,
}

fn global() -> &'static Logger {
    LOGGER.get_or_init(|| Logger {
        dir: Mutex::new(None),
        mem: Mutex::new(VecDeque::new()),
    })
}

pub fn logs_dir() -> PathBuf {
    crate::storage::default_data_dir().join("logs")
}

impl Logger {
    fn record(&self, level: &str, msg: &str) {
        let clean = redact(msg);
        let ts = chrono::Local::now().format("%Y-%m-%d %H:%M:%S%.3f");
        let line = format!("[{ts}] [{level}] {clean}");
        if let Ok(mut mem) = self.mem.lock() {
            if mem.len() >= MEM_CAPACITY {
                mem.pop_front();
            }
            mem.push_back(line.clone());
        }
        if let Ok(guard) = self.dir.lock() {
            if let Some(dir) = guard.as_ref() {
                let _ = write_log_line(dir, &line);
            }
        }
    }

    fn recent(&self, max: usize) -> Vec<String> {
        self.mem
            .lock()
            .map(|mem| {
                let skip = mem.len().saturating_sub(max);
                mem.iter().skip(skip).cloned().collect()
            })
            .unwrap_or_default()
    }
}

/// 初始化日志目录（`logs/`），启用磁盘落盘并安装 panic 捕获钩子。重复调用幂等。
pub fn init() {
    let dir = logs_dir();
    init_with_dir(Some(dir));
    install_panic_hook();
    log_info(&format!(
        "Snap.Ana v{} 启动，PID={}，数据目录={}",
        crate::VERSION,
        std::process::id(),
        crate::storage::default_data_dir().display()
    ));
}

/// 配置日志输出目录；传 `None` 仅记录到内存（测试与 `--shots` 使用）。
/// 切换日志目录上下文时同时清空内存环形缓冲，避免上一目录的内存日志混入新上下文报告。
pub fn init_with_dir(dir: Option<PathBuf>) {
    if let Some(d) = &dir {
        let _ = fs::create_dir_all(d);
        prune_old_logs(d, KEEP_LOG_FILES);
    }
    if let Ok(mut guard) = global().dir.lock() {
        if *guard != dir {
            if let Ok(mut mem) = global().mem.lock() {
                mem.clear();
            }
            *guard = dir;
        } else if dir.is_none() {
            if let Ok(mut mem) = global().mem.lock() {
                mem.clear();
            }
        }
    }
}

fn install_panic_hook() {
    if PANIC_HOOK_INSTALLED.swap(true, Ordering::SeqCst) {
        return;
    }
    let prev = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let location = info
            .location()
            .map(|l| format!("{}:{}:{}", l.file(), l.line(), l.column()))
            .unwrap_or_else(|| "未知位置".into());
        let payload = info
            .payload()
            .downcast_ref::<&str>()
            .map(|s| (*s).to_string())
            .or_else(|| info.payload().downcast_ref::<String>().cloned())
            .unwrap_or_else(|| "未知 panic 载荷".into());
        global().record("PANIC", &format!("程序异常崩溃 @ {location}: {payload}"));
        prev(info);
    }));
}

fn write_log_line(dir: &Path, line: &str) -> std::io::Result<()> {
    fs::create_dir_all(dir)?;
    let today = chrono::Local::now().format("%Y-%m-%d").to_string();
    prune_if_oversized(dir, &today);
    let path = dir.join(format!("snap-ana-{today}.log"));
    let mut f = OpenOptions::new().create(true).append(true).open(path)?;
    writeln!(f, "{line}")
}

fn prune_if_oversized(dir: &Path, today: &str) {
    let current = dir.join(format!("snap-ana-{today}.log"));
    let oversized = fs::metadata(&current)
        .map(|m| m.len() > MAX_LOG_FILE_BYTES)
        .unwrap_or(false);
    if oversized {
        for i in (1..KEEP_LOG_FILES).rev() {
            let from = if i == 1 {
                current.clone()
            } else {
                dir.join(format!("snap-ana-{today}.{}.log", i - 1))
            };
            let to = dir.join(format!("snap-ana-{today}.{i}.log"));
            if from.exists() {
                let _ = fs::rename(from, to);
            }
        }
    }
    prune_old_logs(dir, KEEP_LOG_FILES);
}

fn prune_old_logs(dir: &Path, keep: usize) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    let mut files: Vec<(std::time::SystemTime, PathBuf)> = entries
        .flatten()
        .map(|e| e.path())
        .filter(|p| is_log_file(p))
        .filter_map(|p| {
            let modified = fs::metadata(&p).and_then(|m| m.modified()).ok()?;
            Some((modified, p))
        })
        .collect();
    if files.len() <= keep {
        return;
    }
    files.sort_by(|a, b| b.0.cmp(&a.0));
    for (_, path) in files.into_iter().skip(keep) {
        let _ = fs::remove_file(path);
    }
}

fn is_log_file(p: &Path) -> bool {
    p.is_file()
        && p.file_name()
            .and_then(|n| n.to_str())
            .map(|n| n.starts_with("snap-ana-") && n.ends_with(".log"))
            .unwrap_or(false)
}

pub fn log_info(msg: &str) {
    global().record("INFO", msg);
}

pub fn log_warn(msg: &str) {
    global().record("WARN", msg);
}

pub fn log_error(msg: &str) {
    global().record("ERROR", msg);
}

/// 内存环形缓冲中的最近 `max` 条日志（已脱敏）。
pub fn recent_logs(max: usize) -> Vec<String> {
    global().recent(max)
}

/// 汇总指定目录下所有日志文件内容（按修改时间从旧到新，单文件仅取末尾 512KB 防超长）。
fn collect_logs_in_dir(dir: &Path) -> String {
    let mut out = String::new();
    if let Ok(entries) = fs::read_dir(dir) {
        let mut files: Vec<(std::time::SystemTime, PathBuf)> = entries
            .flatten()
            .map(|e| e.path())
            .filter(|p| is_log_file(p))
            .filter_map(|p| {
                let m = fs::metadata(&p).ok()?;
                Some((m.modified().ok()?, p))
            })
            .collect();
        files.sort_by_key(|(t, _)| *t);
        for (_, path) in files {
            if let Ok(raw) = fs::read_to_string(&path) {
                let content = redact(&raw);
                let name = path
                    .file_name()
                    .and_then(|n| n.to_str())
                    .unwrap_or("snap-ana.log");
                out.push_str(&format!("===== {name} =====\n"));
                if content.len() > EXPORT_TAIL_BYTES {
                    let mut start = content.len() - EXPORT_TAIL_BYTES;
                    while !content.is_char_boundary(start) {
                        start += 1;
                    }
                    out.push_str("...（文件前半部分已省略，仅保留末尾 512KB）...\n");
                    out.push_str(&content[start..]);
                } else {
                    out.push_str(&content);
                }
                if !out.ends_with('\n') {
                    out.push('\n');
                }
                out.push('\n');
            }
        }
    }
    out
}

/// 读取磁盘上保留的全部日志文件内容（已脱敏）；当磁盘无日志文件（或未启用落盘）时回退到内存缓冲。
/// `record` 每条日志都会同步写入磁盘与内存，因此磁盘日志即全量日志，不与内存重复拼接。
pub fn read_all_logs() -> String {
    let dir_opt = global().dir.lock().ok().and_then(|g| g.clone());
    let mut out = dir_opt
        .as_ref()
        .map(|d| collect_logs_in_dir(d))
        .unwrap_or_default();
    if out.trim().is_empty() {
        out.clear();
        for l in &global().recent(MEM_CAPACITY) {
            out.push_str(l);
            out.push('\n');
        }
    }
    out
}

/// 统计日志目录与当前内存中的日志概况（用于反馈中心界面展示）。
pub fn log_stats() -> (usize, u64, PathBuf) {
    let dir = logs_dir();
    let mut count = 0usize;
    let mut bytes = 0u64;
    if let Ok(entries) = fs::read_dir(&dir) {
        for p in entries
            .flatten()
            .map(|e| e.path())
            .filter(|p| is_log_file(p))
        {
            count += 1;
            bytes += fs::metadata(&p).map(|m| m.len()).unwrap_or(0);
        }
    }
    (count, bytes, dir)
}

/// 把完整日志导出为一个独立 `.log` 文件，供用户作为 Issue 附件上传。
pub fn export_combined_log(dest: &Path) -> std::io::Result<()> {
    if let Some(parent) = dest.parent() {
        fs::create_dir_all(parent)?;
    }
    fs::write(dest, redact(&read_all_logs()))
}

fn is_value_delimiter(c: char) -> bool {
    matches!(
        c,
        '&' | ';' | ' ' | '\n' | '\r' | '\t' | '"' | '\'' | ',' | ')' | '（' | '）' | '】' | '}'
    )
}

/// 敏感信息脱敏：Cookie、authkey、stoken、ticket、密码等键值与 Cookie 请求头统一替换为 `<已脱敏>`，
/// 并支持额外传入精确密文（如当前会话 Cookie 原文）做整体替换。
pub fn redact_with_secrets(input: &str, extra_secrets: &[&str]) -> String {
    let mut s = input.to_string();
    for secret in extra_secrets {
        let trimmed = secret.trim();
        if trimmed.len() >= 12 {
            s = s.replace(trimmed, "<已脱敏>");
        }
    }
    const SENSITIVE_KEYS: &[&str] = &[
        "cookie_token",
        "cookie_token_v2",
        "cookie_token_v1",
        "stoken",
        "stoken_v1",
        "stoken_v2",
        "ltoken",
        "ltoken_v1",
        "authkey",
        "auth_key",
        "login_auth_ticket",
        "login_ticket",
        "auth_ticket",
        "password",
        "passwd",
    ];
    for key in SENSITIVE_KEYS {
        s = redact_key_value(&s, key);
    }
    s = redact_cookie_header(&s);
    s
}

pub fn redact(input: &str) -> String {
    redact_with_secrets(input, &[])
}

fn redact_key_value(text: &str, key: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let lower = text.to_lowercase();
    let key_l = key.to_lowercase();
    let mut pos = 0;
    while let Some(rel) = lower[pos..].find(&key_l) {
        let start = pos + rel;
        let after_key = start + key.len();
        let mut cursor = after_key;
        // 键名后允许出现闭合引号（如 JSON 的 `"stoken":`）与空白，随后必须是 `=` 或 `:` 才视为键值赋值
        while cursor < text.len() {
            let ch = text[cursor..].chars().next().unwrap();
            if ch.is_whitespace() || ch == '"' || ch == '\'' {
                cursor += ch.len_utf8();
            } else {
                break;
            }
        }
        if cursor < text.len()
            && (text.as_bytes()[cursor] == b'=' || text.as_bytes()[cursor] == b':')
        {
            // 原样保留键名与分隔符 `=` / `:`（及其间引号空白）
            cursor += 1;
            out.push_str(&text[pos..cursor]);
            // 保留 `=`/`:` 后的空白与至多一个开引号
            let mut open_quote: Option<char> = None;
            while cursor < text.len() {
                let ch = text[cursor..].chars().next().unwrap();
                if ch.is_whitespace() {
                    out.push(ch);
                    cursor += ch.len_utf8();
                } else if open_quote.is_none() && (ch == '"' || ch == '\'') {
                    open_quote = Some(ch);
                    out.push(ch);
                    cursor += ch.len_utf8();
                } else {
                    break;
                }
            }
            out.push_str("<已脱敏>");
            while cursor < text.len() {
                let ch = text[cursor..].chars().next().unwrap();
                if let Some(q) = open_quote {
                    // 引号包裹的值：遇到对应闭引号或换行即结束
                    if ch == q || ch == '\n' || ch == '\r' {
                        break;
                    }
                } else if is_value_delimiter(ch) {
                    // 未加引号的值：遇到 `&`、`;`、空白等分隔符即结束，保留后续参数
                    break;
                }
                cursor += ch.len_utf8();
            }
            pos = cursor;
        } else {
            out.push_str(&text[pos..after_key]);
            pos = after_key;
        }
    }
    if pos < text.len() {
        out.push_str(&text[pos..]);
    }
    out
}

fn redact_cookie_header(text: &str) -> String {
    let lower = text.to_lowercase();
    let prefixes = ["\"cookie\": \"", "cookie: ", "cookie="];
    let mut out = String::with_capacity(text.len());
    let mut pos = 0;
    while pos < text.len() {
        let rest = &lower[pos..];
        let next = prefixes
            .iter()
            .filter_map(|p| rest.find(p).map(|rel| (pos + rel, *p)))
            .min_by_key(|(idx, _)| *idx);
        let Some((idx, prefix)) = next else {
            break;
        };
        out.push_str(&text[pos..idx]);
        out.push_str(&text[idx..idx + prefix.len()]);
        let mut cursor = idx + prefix.len();
        while cursor < text.len() {
            let ch = text[cursor..].chars().next().unwrap();
            if ch == '\n' || ch == '\r' || ch == '"' {
                break;
            }
            cursor += ch.len_utf8();
        }
        out.push_str("<已脱敏>");
        pos = cursor;
    }
    if pos < text.len() {
        out.push_str(&text[pos..]);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn redacts_cookie_authkey_stoken_and_exact_secret() {
        let raw = "url=https://api.mihoyo.com/x?authkey=SECRETPART123&sign=abc Cookie: cookie_token_v2=tok_secret; account_id=12345678 stoken=ST_SEC extra=MY_FULL_COOKIE_VALUE_123";
        let r = redact_with_secrets(raw, &["MY_FULL_COOKIE_VALUE_123"]);
        assert!(!r.contains("SECRETPART123"), "{r}");
        assert!(!r.contains("tok_secret"), "{r}");
        assert!(!r.contains("ST_SEC"), "{r}");
        assert!(!r.contains("MY_FULL_COOKIE_VALUE_123"), "{r}");
        assert!(r.contains("<已脱敏>"), "{r}");
        assert!(r.contains("sign=abc"), "非敏感参数应保留: {r}");
    }

    #[test]
    fn redacts_multiple_cookie_headers_regardless_of_prefix_order() {
        let raw = r#"header "cookie": "cookie_token_v2=EARLY_SECRET; ltoken=LTSECRET" then Cookie: stoken=LATE_SECRET"#;
        let r = redact(raw);
        assert!(!r.contains("EARLY_SECRET"), "{r}");
        assert!(!r.contains("LTSECRET"), "{r}");
        assert!(!r.contains("LATE_SECRET"), "{r}");
        assert!(
            r.contains("then Cookie:"),
            "两处之间的非敏感文本应保留: {r}"
        );
    }

    #[test]
    fn redacts_json_style_fields_and_login_ticket() {
        let raw = r#"{"cookie_token_v2":"abc.def.ghi","stoken":"st_secret_value","login_auth_ticket":"LTK_SECRET"}"#;
        let r = redact(raw);
        assert!(!r.contains("abc.def.ghi"), "{r}");
        assert!(!r.contains("st_secret_value"), "{r}");
        assert!(!r.contains("LTK_SECRET"), "{r}");
    }

    #[test]
    fn mem_buffer_and_disk_collection_work_without_polluting_global_dir() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path();
        write_log_line(dir, &format!("[t] [INFO] 磁盘行 cookie_token=secret_disk")).unwrap();
        write_log_line(dir, &format!("[t] [ERROR] 第二行 authkey=secret_ak")).unwrap();
        let collected = collect_logs_in_dir(dir);
        assert!(collected.contains("磁盘行"));
        assert!(collected.contains("第二行"));
        assert!(!collected.contains("secret_disk"));
        assert!(!collected.contains("secret_ak"));

        let unique = "mem_unique_marker_9f27_cookie_token=abc_secret";
        log_info(unique);
        let recent = recent_logs(10);
        assert!(recent.iter().any(|l| l.contains("mem_unique_marker_9f27")));
        assert!(!recent.iter().any(|l| l.contains("abc_secret")));
    }

    #[test]
    fn export_combined_log_writes_file() {
        log_warn("export_test_marker_info");
        let tmp = tempfile::tempdir().unwrap();
        let out_file = tmp.path().join("sub").join("combined.log");
        export_combined_log(&out_file).unwrap();
        let content = fs::read_to_string(&out_file).unwrap();
        assert!(content.contains("export_test_marker_info"));
    }
}
