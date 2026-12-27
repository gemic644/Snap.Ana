//! 米游社 Geetest 人机验证（GameRecord 1034 与每日签到共用）。
//!
//! 对齐 Snap.Hutao.Remastered 的处理方式：
//! - 优先请求用户配置的“无感验证”HTTP 接口（URL 模板 `{0}`=gt、`{1}`=challenge）；
//! - 未配置或失败时，启动本地回环 HTTP 服务并打开系统默认浏览器，
//!   在页面内加载官方 GeeTest V3 脚本，用户完成后把 validate 回传给本地服务；
//! - 拿到 validate 后由调用方提交 `verifyVerification` 换 `x-rpc-challenge` 并重试原请求。

use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::error::{AppError, AppResult};

/// 浏览器内完成验证的最长等待时间（超时后按验证失败返回，不阻塞其他请求）。
const BROWSER_VERIFY_TIMEOUT: Duration = Duration::from_secs(180);
/// 同一账号完成一次验证后的信任窗口：窗口内并发请求遇到 1034 先直接重试一次，
/// 避免首页并行刷新等多个请求同时弹出多个验证页面。
const RECENT_VERIFY_WINDOW: Duration = Duration::from_secs(90);

static CUSTOM_URL: Mutex<String> = Mutex::new(String::new());
static VERIFY_LOCK: Mutex<()> = Mutex::new(());
static LAST_VERIFIED: Mutex<Option<(String, Instant)>> = Mutex::new(None);

/// 自定义“无感验证”接口返回的验证结果（字段与原版 `GeetestData` 对齐）。
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct GeetestData {
    #[serde(default)]
    pub gt: String,
    #[serde(default)]
    pub challenge: String,
    #[serde(default)]
    pub validate: String,
    #[serde(rename = "type", default)]
    pub kind: String,
}

/// 可替换的 Geetest 求解器（测试可注入本地模拟结果，避免真正打开浏览器）。
pub trait GeetestSolver: Send + Sync {
    fn solve(&self, gt: &str, challenge: &str, is_oversea: bool) -> AppResult<GeetestData>;
}

/// `HoyolabAccount` 内部持有的求解器句柄；手写 `Debug` 避免 trait object 约束扩散。
#[derive(Clone, Default)]
pub struct SolverHandle(Option<Arc<dyn GeetestSolver>>);

impl SolverHandle {
    pub fn new(solver: Arc<dyn GeetestSolver>) -> Self {
        Self(Some(solver))
    }

    pub fn get(&self) -> Option<&Arc<dyn GeetestSolver>> {
        self.0.as_ref()
    }
}

impl std::fmt::Debug for SolverHandle {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SolverHandle")
            .field("overridden", &self.0.is_some())
            .finish()
    }
}

/// 设置全局“无感验证”接口 URL 模板（设置页保存时同步调用）。
pub fn set_custom_url(url: impl Into<String>) {
    let mut slot = CUSTOM_URL.lock().unwrap_or_else(|e| e.into_inner());
    *slot = url.into().trim().to_string();
}

/// 读取全局“无感验证”接口 URL 模板。
pub fn custom_url() -> String {
    CUSTOM_URL.lock().map(|s| s.clone()).unwrap_or_default()
}

/// 账号标识（Cookie 的 MD5），用于最近验证记录，避免把明文 Cookie 放进全局状态。
pub fn account_key(cookie: &str) -> String {
    use md5::{Digest, Md5};
    format!("{:x}", Md5::digest(cookie.as_bytes()))
}

/// 串行化完整验证流程（createVerification → 浏览器/接口 → verifyVerification），
/// 防止并发 1034 同时打开多个浏览器验证页。
pub fn with_verify_lock<T>(f: impl FnOnce() -> AppResult<T>) -> AppResult<T> {
    let _guard = VERIFY_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    f()
}

/// 该账号是否刚完成过一次验证（信任窗口内）。
pub fn was_recently_verified(key: &str) -> bool {
    let guard = LAST_VERIFIED.lock().unwrap_or_else(|e| e.into_inner());
    guard
        .as_ref()
        .is_some_and(|(k, at)| k == key && at.elapsed() < RECENT_VERIFY_WINDOW)
}

/// 记录该账号刚刚完成验证。
pub fn mark_verified(key: &str) {
    let mut guard = LAST_VERIFIED.lock().unwrap_or_else(|e| e.into_inner());
    *guard = Some((key.to_string(), Instant::now()));
}

/// 求解一次 Geetest：优先自定义无感验证接口，失败后回退到系统浏览器本地验证页。
pub fn solve_with_custom_or_browser(
    custom_url: &str,
    gt: &str,
    challenge: &str,
    is_oversea: bool,
) -> AppResult<GeetestData> {
    let template = custom_url.trim();
    if !template.is_empty() {
        match solve_via_custom_url(template, gt, challenge) {
            Ok(Some(data)) => return Ok(data),
            Ok(None) => {
                crate::logger::log_warn("自定义无感验证接口未返回有效结果，改用浏览器完成验证")
            }
            Err(e) => crate::logger::log_warn(&format!(
                "自定义无感验证接口请求失败：{e}，改用浏览器完成验证"
            )),
        }
    }
    solve_via_browser(gt, challenge, is_oversea)
}

/// 请求自定义无感验证接口：GET 模板 URL（`{0}`=gt，`{1}`=challenge），
/// 期望返回 `{"code":0,"data":{"gt":"...","challenge":"...","validate":"...","type":"..."}}`。
/// 返回 `Ok(None)` 表示配置无效或接口明确失败，调用方应回退到浏览器验证。
fn solve_via_custom_url(
    template: &str,
    gt: &str,
    challenge: &str,
) -> AppResult<Option<GeetestData>> {
    if !template.contains("{0}") || !template.contains("{1}") {
        return Ok(None);
    }
    let url = template.replace("{0}", gt).replace("{1}", challenge);
    let parsed = url::Url::parse(&url)
        .map_err(|e| AppError::InvalidInput(format!("无感验证接口 URL 无效：{e}")))?;
    // 与 Hutao 一致：禁止把验证接口指向米游社静态资源域名，避免误配置导致死循环。
    if matches!(
        parsed.host_str(),
        Some("webstatic.mihoyo.com") | Some("www.miyoushe.com")
    ) {
        return Ok(None);
    }

    let client = reqwest::blocking::Client::builder()
        .timeout(Duration::from_secs(15))
        .build()?;
    let resp: Value = client.get(parsed).send()?.json()?;
    if resp.get("code").and_then(Value::as_i64) != Some(0) {
        return Ok(None);
    }
    let data = resp.get("data").cloned().unwrap_or(Value::Null);
    let validate = data
        .get("validate")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim()
        .to_string();
    let challenge_out = data
        .get("challenge")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim()
        .to_string();
    if validate.is_empty() || challenge_out.is_empty() {
        return Ok(None);
    }

    Ok(Some(GeetestData {
        gt: data
            .get("gt")
            .and_then(Value::as_str)
            .map(str::to_string)
            .unwrap_or_else(|| gt.to_string()),
        challenge: challenge_out,
        validate,
        kind: data
            .get("type")
            .and_then(Value::as_str)
            .unwrap_or("custom")
            .to_string(),
    }))
}

/// 打开系统默认浏览器加载本地验证页，等待用户完成 GeeTest 并通过本地回环服务回传结果。
pub fn solve_via_browser(gt: &str, challenge: &str, is_oversea: bool) -> AppResult<GeetestData> {
    solve_via_browser_with(gt, challenge, is_oversea, |url| {
        crate::logger::log_info("已打开浏览器进行米游社安全验证（本地回环验证页）");
        crate::launcher::open_url(url)
    })
}

/// 与 `solve_via_browser` 相同，但允许注入打开浏览器的动作（测试用本地 HTTP 客户端模拟浏览器）。
pub(crate) fn solve_via_browser_with<F>(
    gt: &str,
    challenge: &str,
    is_oversea: bool,
    open: F,
) -> AppResult<GeetestData>
where
    F: FnOnce(&str) -> AppResult<()>,
{
    let listener = TcpListener::bind(("127.0.0.1", 0))
        .map_err(|e| AppError::Network(format!("启动本地验证服务失败：{e}")))?;
    listener.set_nonblocking(true)?;
    let port = listener.local_addr()?.port();
    let token = random_token();
    let url = format!("http://127.0.0.1:{port}/?token={token}");
    open(&url)?;

    let deadline = Instant::now() + BROWSER_VERIFY_TIMEOUT;
    loop {
        if Instant::now() >= deadline {
            return Err(AppError::Api {
                code: 1034,
                msg: "等待安全验证超时，请稍后重试".into(),
            });
        }
        match listener.accept() {
            Ok((stream, _)) => {
                match handle_http_connection(stream, &token, gt, challenge, is_oversea) {
                    Some(Ok(result)) => return Ok(result),
                    Some(Err(e)) => return Err(e),
                    None => {}
                }
            }
            Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                std::thread::sleep(Duration::from_millis(30));
            }
            Err(e) => return Err(e.into()),
        }
    }
}

fn handle_http_connection(
    mut stream: TcpStream,
    token: &str,
    gt: &str,
    challenge: &str,
    is_oversea: bool,
) -> Option<AppResult<GeetestData>> {
    let _ = stream.set_nonblocking(false);
    let _ = stream.set_read_timeout(Some(Duration::from_secs(3)));
    let _ = stream.set_write_timeout(Some(Duration::from_secs(3)));

    let mut buf = Vec::new();
    let mut chunk = [0u8; 2048];
    let header_end = loop {
        if let Some(pos) = find_bytes(&buf, b"\r\n\r\n") {
            break pos + 4;
        }
        if buf.len() > 32 * 1024 {
            return None;
        }
        match stream.read(&mut chunk) {
            Ok(0) | Err(_) => return None,
            Ok(n) => buf.extend_from_slice(&chunk[..n]),
        }
    };

    let head = String::from_utf8_lossy(&buf[..header_end]).into_owned();
    let mut lines = head.split("\r\n");
    let request_line = lines.next().unwrap_or("");
    let mut parts = request_line.split_whitespace();
    let method = parts.next().unwrap_or("");
    let target = parts.next().unwrap_or("");

    let mut content_length = 0usize;
    for line in lines {
        if let Some((key, value)) = line.split_once(':') {
            if key.trim().eq_ignore_ascii_case("content-length") {
                content_length = value.trim().parse().unwrap_or(0);
            }
        }
    }
    if content_length > 16 * 1024 {
        return None;
    }

    let mut body = buf[header_end..].to_vec();
    while body.len() < content_length {
        match stream.read(&mut chunk) {
            Ok(0) | Err(_) => break,
            Ok(n) => body.extend_from_slice(&chunk[..n]),
        }
    }
    body.truncate(content_length);

    let (path, query) = target.split_once('?').unwrap_or((target, ""));
    let token_ok = query
        .split('&')
        .any(|pair| pair.strip_prefix("token=") == Some(token));

    if path == "/" && method == "GET" {
        if !token_ok {
            respond(&mut stream, 403, "text/plain; charset=utf-8", "forbidden");
            return None;
        }
        let html = build_verification_page(token, gt, challenge, is_oversea);
        respond(&mut stream, 200, "text/html; charset=utf-8", &html);
        return None;
    }

    if path == "/result" && method == "POST" {
        if !token_ok {
            respond(
                &mut stream,
                403,
                "application/json; charset=utf-8",
                "{\"ok\":false}",
            );
            return None;
        }
        let parsed: Value = serde_json::from_slice(&body).unwrap_or(Value::Null);
        let result_challenge = parsed
            .get("geetest_challenge")
            .and_then(Value::as_str)
            .unwrap_or("")
            .trim()
            .to_string();
        let validate = parsed
            .get("geetest_validate")
            .and_then(Value::as_str)
            .unwrap_or("")
            .trim()
            .to_string();
        if result_challenge.is_empty() || validate.is_empty() {
            respond(
                &mut stream,
                400,
                "application/json; charset=utf-8",
                "{\"ok\":false}",
            );
            return None;
        }
        respond(
            &mut stream,
            200,
            "application/json; charset=utf-8",
            "{\"ok\":true}",
        );
        return Some(Ok(GeetestData {
            gt: gt.to_string(),
            challenge: result_challenge,
            validate,
            kind: "browser".to_string(),
        }));
    }

    if path == "/cancel" && method == "POST" {
        if !token_ok {
            respond(
                &mut stream,
                403,
                "application/json; charset=utf-8",
                "{\"ok\":false}",
            );
            return None;
        }
        respond(
            &mut stream,
            200,
            "application/json; charset=utf-8",
            "{\"ok\":true}",
        );
        return Some(Err(AppError::Api {
            code: 1034,
            msg: "已取消安全验证".into(),
        }));
    }

    if path == "/favicon.ico" {
        respond(&mut stream, 204, "text/plain; charset=utf-8", "");
        return None;
    }

    respond(&mut stream, 404, "text/plain; charset=utf-8", "not found");
    None
}

fn respond(stream: &mut TcpStream, status: u16, content_type: &str, body: &str) {
    let reason = match status {
        200 => "OK",
        204 => "No Content",
        400 => "Bad Request",
        403 => "Forbidden",
        404 => "Not Found",
        _ => "OK",
    };
    let header = format!(
        "HTTP/1.1 {status} {reason}\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n",
        body.len()
    );
    let _ = stream.write_all(header.as_bytes());
    let _ = stream.write_all(body.as_bytes());
    let _ = stream.flush();
}

fn find_bytes(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    haystack
        .windows(needle.len())
        .position(|window| window == needle)
}

fn random_token() -> String {
    use rand::Rng;
    const CHARS: &[u8] = b"abcdefghijklmnopqrstuvwxyz0123456789";
    let mut rng = rand::thread_rng();
    (0..32)
        .map(|_| CHARS[rng.gen_range(0..CHARS.len())] as char)
        .collect()
}

fn js_string(value: &str) -> String {
    serde_json::to_string(value)
        .unwrap_or_else(|_| "\"\"".to_string())
        .replace('<', "\\u003c")
}

fn build_verification_page(token: &str, gt: &str, challenge: &str, is_oversea: bool) -> String {
    const TEMPLATE: &str = r##"<!doctype html>
<html lang="zh-CN">
<head>
  <meta charset="utf-8">
  <meta name="viewport" content="width=device-width, initial-scale=1">
  <title>米游社安全验证</title>
  <style>
    :root { color-scheme: light dark; }
    body { margin: 0; font-family: system-ui, "Microsoft YaHei", sans-serif; background: #f5f6f8; color: #1f2328; }
    @media (prefers-color-scheme: dark) { body { background: #16181c; color: #e6e8eb; } }
    main { box-sizing: border-box; max-width: 560px; min-height: 100vh; margin: 0 auto; padding: 48px 20px; display: flex; flex-direction: column; align-items: center; text-align: center; }
    h1 { font-size: 22px; margin: 0 0 12px; }
    #status { min-height: 24px; margin: 0 0 20px; font-size: 14px; color: #57606a; }
    #status.ok { color: #1a7f37; font-weight: 600; }
    #status.err { color: #cf222e; font-weight: 600; }
    #geetest-div { display: flex; justify-content: center; min-height: 60px; }
    .actions { display: flex; gap: 10px; }
    .actions button { padding: 6px 14px; border-radius: 6px; border: 1px solid #d0d7de; background: transparent; color: inherit; cursor: pointer; font-size: 13px; }
    .actions button:hover { background: rgba(127, 127, 127, 0.12); }
    .hint { margin-top: 24px; font-size: 12px; color: #6e7781; line-height: 1.6; }
  </style>
</head>
<body>
  <main>
    <h1>米游社安全验证</h1>
    <p id="status">正在加载验证组件…</p>
    <div id="geetest-div"></div>
    <div class="actions">
      <button id="reload-btn" type="button">重新加载</button>
      <button id="cancel-btn" type="button">取消验证</button>
    </div>
    <p class="hint">请按页面提示完成滑块/点选验证。验证成功后会提示“验证成功”，此时可关闭本页面并返回 Snap.Ana，程序会自动继续查询。</p>
  </main>
  <script>
    (function () {
      var token = __TOKEN__;
      var status = document.getElementById("status");
      var completed = false;
      var reloading = false;
      var timer = null;
      function setStatus(text, cls) {
        status.textContent = text;
        status.className = cls || "";
      }
      function fail(text) { setStatus(text, "err"); }
      function stopTimer() {
        if (timer !== null) { clearTimeout(timer); timer = null; }
      }
      function cancel() {
        try { navigator.sendBeacon("/cancel?token=" + encodeURIComponent(token)); } catch (e) {}
      }
      window.addEventListener("pagehide", function () {
        if (!completed && !reloading) { cancel(); }
      });
      document.getElementById("reload-btn").addEventListener("click", function () {
        reloading = true;
        location.reload();
      });
      document.getElementById("cancel-btn").addEventListener("click", function () {
        cancel();
        setStatus("已取消验证，可关闭此页面并返回 Snap.Ana", "err");
      });
      function postResult(result) {
        fetch("/result?token=" + encodeURIComponent(token), {
          method: "POST",
          headers: { "Content-Type": "application/json" },
          body: JSON.stringify(result)
        }).then(function (resp) { return resp.json(); }).then(function (data) {
          if (data && data.ok) {
            completed = true;
            stopTimer();
            setStatus("验证成功，请返回 Snap.Ana（此页面可以关闭）", "ok");
            setTimeout(function () { try { window.close(); } catch (e) {} }, 1500);
          } else {
            fail("提交验证结果失败，请点击重新加载重试");
          }
        }).catch(function () {
          fail("提交验证结果失败，请检查网络后点击重新加载重试");
        });
      }
      timer = setTimeout(function () {
        fail("验证组件加载超时，请检查网络、浏览器拦截设置后点击重新加载");
      }, 20000);

      var loader = document.createElement("script");
      loader.charset = "UTF-8";
      loader.async = true;
      loader.src = "https://static.geetest.com/static/js/gt.0.5.0.js";
      loader.onerror = function () {
        stopTimer();
        fail("验证组件脚本加载失败，请检查网络或浏览器拦截设置后点击重新加载");
      };
      loader.onload = function () {
        if (typeof window.initGeetest !== "function") {
          stopTimer();
          fail("验证组件初始化失败，请点击重新加载重试");
          return;
        }
        try {
          window.initGeetest({
            protocol: "https://",
            https: true,
            gt: __GT__,
            challenge: __CHALLENGE__,
            new_captcha: true,
            offline: false,
            product: "popup",
            api_server: __API_SERVER__,
            lang: "zh-cn",
            onError: function (msg) {
              stopTimer();
              fail("验证组件加载失败：" + (msg || "网络错误") + "，请点击重新加载重试");
            }
          }, function (captcha) {
            captcha.onError(function () {
              stopTimer();
              fail("验证失败，请点击重新加载重试");
            });
            captcha.onReady(function () {
              stopTimer();
              setStatus("请点击下方按钮完成验证", "");
            });
            captcha.onSuccess(function () {
              var result = captcha.getValidate();
              if (!result) { fail("未获取到验证结果，请点击重新加载重试"); return; }
              postResult(result);
            });
            captcha.appendTo("#geetest-div");
          });
        } catch (e) {
          stopTimer();
          fail("验证组件初始化失败，请点击重新加载重试");
        }
      };
      document.head.appendChild(loader);
    })();
  </script>
</body>
</html>
"##;

    TEMPLATE
        .replace("__TOKEN__", &js_string(token))
        .replace("__GT__", &js_string(gt))
        .replace("__CHALLENGE__", &js_string(challenge))
        .replace(
            "__API_SERVER__",
            &js_string(if is_oversea {
                "api-na.geetest.com"
            } else {
                "api.geetest.com"
            }),
        )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn browser_solver_serves_page_and_accepts_result() {
        let handle_slot: Arc<Mutex<Option<std::thread::JoinHandle<()>>>> =
            Arc::new(Mutex::new(None));
        let slot = Arc::clone(&handle_slot);
        let result = solve_via_browser_with("gt-test", "challenge-test", false, |url| {
            let url = url.to_string();
            let handle = std::thread::spawn(move || {
                let page = reqwest::blocking::get(&url).unwrap().text().unwrap();
                assert!(page.contains("gt-test"), "page must embed gt");
                assert!(page.contains("challenge-test"), "page must embed challenge");
                assert!(
                    page.contains("gt.0.5.0.js"),
                    "page must load GeeTest V3 script"
                );

                let (base, query) = url.split_once("/?").unwrap();
                let token = query.strip_prefix("token=").unwrap();
                let resp = reqwest::blocking::Client::new()
                    .post(format!("{base}/result?token={token}"))
                    .json(&serde_json::json!({
                        "geetest_challenge": "verified-challenge",
                        "geetest_validate": "verified-validate",
                        "geetest_seccode": "verified-validate|jordan"
                    }))
                    .send()
                    .unwrap();
                assert!(resp.status().is_success());
            });
            *slot.lock().unwrap() = Some(handle);
            Ok(())
        })
        .unwrap();
        handle_slot.lock().unwrap().take().unwrap().join().unwrap();
        assert_eq!(result.challenge, "verified-challenge");
        assert_eq!(result.validate, "verified-validate");
        assert_eq!(result.kind, "browser");
    }

    #[test]
    fn browser_solver_rejects_wrong_token_then_accepts_valid_one() {
        let handle_slot: Arc<Mutex<Option<std::thread::JoinHandle<()>>>> =
            Arc::new(Mutex::new(None));
        let slot = Arc::clone(&handle_slot);
        let result = solve_via_browser_with("gt", "challenge", false, |url| {
            let url = url.to_string();
            let handle = std::thread::spawn(move || {
                let (base, query) = url.split_once("/?").unwrap();
                let token = query.strip_prefix("token=").unwrap();
                let wrong_page = reqwest::blocking::get(format!("{base}/?token=wrong")).unwrap();
                assert_eq!(wrong_page.status().as_u16(), 403);
                let wrong_post = reqwest::blocking::Client::new()
                    .post(format!("{base}/result?token=wrong"))
                    .json(&serde_json::json!({
                        "geetest_challenge": "c",
                        "geetest_validate": "v"
                    }))
                    .send()
                    .unwrap();
                assert_eq!(wrong_post.status().as_u16(), 403);
                let ok = reqwest::blocking::Client::new()
                    .post(format!("{base}/result?token={token}"))
                    .json(&serde_json::json!({
                        "geetest_challenge": "c",
                        "geetest_validate": "v"
                    }))
                    .send()
                    .unwrap();
                assert!(ok.status().is_success());
            });
            *slot.lock().unwrap() = Some(handle);
            Ok(())
        })
        .unwrap();
        handle_slot.lock().unwrap().take().unwrap().join().unwrap();
        assert_eq!(result.challenge, "c");
        assert_eq!(result.validate, "v");
    }

    #[test]
    fn verification_page_uses_https_protocol_and_handles_errors() {
        let html = build_verification_page("tok", "gt", "challenge", false);
        assert!(
            html.contains("protocol: \"https://\""),
            "GeeTest gt.js 直接拼接 protocol + host，必须带 :// 才能正确访问 api.geetest.com"
        );
        assert!(html.contains("https: true"));
        assert!(html.contains("onError: function"));
        assert!(
            html.contains("20000"),
            "需要页面级超时兜底，避免网络挂起时永久卡在加载中"
        );
        assert!(html.contains("验证组件加载超时"));
        assert!(html.contains("reload-btn"));
        assert!(html.contains("cancel-btn"));
        assert!(html.contains("__TOKEN__") == false && html.contains("__GT__") == false);
    }

    #[test]
    fn browser_solver_cancel_returns_error() {
        let handle_slot: Arc<Mutex<Option<std::thread::JoinHandle<()>>>> =
            Arc::new(Mutex::new(None));
        let slot = Arc::clone(&handle_slot);
        let err = solve_via_browser_with("gt", "challenge", false, |url| {
            let url = url.to_string();
            let handle = std::thread::spawn(move || {
                let (base, query) = url.split_once("/?").unwrap();
                let token = query.strip_prefix("token=").unwrap();
                let resp = reqwest::blocking::Client::new()
                    .post(format!("{base}/cancel?token={token}"))
                    .send()
                    .unwrap();
                assert!(resp.status().is_success());
            });
            *slot.lock().unwrap() = Some(handle);
            Ok(())
        })
        .unwrap_err();
        handle_slot.lock().unwrap().take().unwrap().join().unwrap();
        assert!(err.to_string().contains("取消"), "unexpected error: {err}");
    }
}
