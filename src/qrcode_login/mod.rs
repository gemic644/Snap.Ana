//! 米哈游通行证扫码登录（HoYoPlay Passport QR Login）。
//!
//! 对齐原版 `HoyoPlayPassportClient` / `PassportClient`：
//! - `createQRLogin` -> 获取扫码 URL 与 ticket，生成二维码 PNG
//! - 轮询 `queryQRLoginStatus`（处理业务码 `-3501` 过期与未知状态）
//! - 扫码确认拿到 stoken 后，通过带 Gen2 DS 签名与 Passport 请求头的 `exchange` 接口换取 `cookie_token`
//! - 组装同时含 `cookie_token_v2` / `cookie_token` 与 `stoken` 的完整 Cookie

use std::io::BufWriter;
use std::time::{Duration, Instant};

use rand::Rng;
use serde_json::Value;

use crate::dailynote::compute_ds_v2;
use crate::error::{AppError, AppResult};
use crate::hoyolab::HoyolabAccount;

/// 二维码本地有效期兜底（服务端通常约 120~180 秒，超时后停止无效轮询）。
const QR_LOCAL_TTL: Duration = Duration::from_secs(150);
const PASSPORT_SALT: &str = "JwYDpKvLj6MrMqqYU6jTKF17KNO2PXoS";
const RETCODE_QR_EXPIRED: i64 = -3501;

#[derive(Debug, Clone)]
pub struct QrSession {
    pub ticket: String,
    pub qr_url: String,
    pub device_id: String,
    pub is_oversea: bool,
    pub png_bytes: Vec<u8>,
    pub created_at: Instant,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum QrStatus {
    Init,
    Scanned,
    Confirmed,
    Expired,
    Cancelled,
    /// 手机端已确认，但换取完整 Cookie 或解析凭据失败。
    Failed,
}

#[derive(Debug, Clone)]
pub struct QrAccount {
    pub aid: String,
    pub mid: String,
    pub account_name: String,
    pub stoken: String,
    pub cookie: String,
    /// 是否已成功兑换到 `cookie_token`（true 表示包含完整 Cookie，false 表示仅 stoken 兜底）。
    pub has_cookie_token: bool,
}

#[derive(Debug, Clone)]
pub struct QrPollResult {
    pub status: QrStatus,
    pub message: String,
    pub account: Option<QrAccount>,
}

fn random_device_id_53() -> String {
    const CHARS: &[u8] = b"abcdefghijklmnopqrstuvwxyz0123456789";
    let mut rng = rand::thread_rng();
    (0..53)
        .map(|_| CHARS[rng.gen_range(0..CHARS.len())] as char)
        .collect()
}

fn random_uuid_v4() -> String {
    let mut b = rand::thread_rng().gen::<[u8; 16]>();
    b[6] = (b[6] & 0x0f) | 0x40;
    b[8] = (b[8] & 0x3f) | 0x80;
    format!(
        "{:02x}{:02x}{:02x}{:02x}-{:02x}{:02x}-{:02x}{:02x}-{:02x}{:02x}-{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}",
        b[0], b[1], b[2], b[3], b[4], b[5], b[6], b[7],
        b[8], b[9], b[10], b[11], b[12], b[13], b[14], b[15]
    )
}

fn http_client() -> AppResult<reqwest::blocking::Client> {
    reqwest::blocking::Client::builder()
        .timeout(Duration::from_secs(12))
        .build()
        .map_err(AppError::from)
}

fn encode_qr_png(text: &str) -> AppResult<Vec<u8>> {
    let code = qrcode::QrCode::new(text.as_bytes())
        .map_err(|e| AppError::InvalidInput(format!("二维码内容编码失败：{e}")))?;
    let modules = code.width();
    let border = 4usize;
    let total_modules = modules + border * 2;
    let scale = (360 / total_modules).max(4);
    let size = total_modules * scale;

    let mut rgba = vec![255u8; size * size * 4];
    for y in 0..modules {
        for x in 0..modules {
            let dark = matches!(code[(x, y)], qrcode::Color::Dark);
            if !dark {
                continue;
            }
            let px0 = (x + border) * scale;
            let py0 = (y + border) * scale;
            for dy in 0..scale {
                for dx in 0..scale {
                    let idx = ((py0 + dy) * size + (px0 + dx)) * 4;
                    rgba[idx] = 18;
                    rgba[idx + 1] = 18;
                    rgba[idx + 2] = 22;
                    rgba[idx + 3] = 255;
                }
            }
        }
    }

    let mut out = Vec::new();
    {
        let mut encoder = png::Encoder::new(BufWriter::new(&mut out), size as u32, size as u32);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        let mut writer = encoder
            .write_header()
            .map_err(|e| AppError::InvalidInput(format!("PNG 头编码失败：{e}")))?;
        writer
            .write_image_data(&rgba)
            .map_err(|e| AppError::InvalidInput(format!("PNG 像素编码失败：{e}")))?;
    }
    Ok(out)
}

fn passport_headers<'a>(
    rb: reqwest::blocking::RequestBuilder,
    device_id: &'a str,
) -> reqwest::blocking::RequestBuilder {
    rb.header("User-Agent", "HYPContainer/1.1.4.133")
        .header("x-rpc-app_id", "ddxf5dufpuyo")
        .header("x-rpc-client_type", "3")
        .header("x-rpc-device_id", device_id)
        .header("Accept", "application/json")
}

fn create_url(is_oversea: bool) -> &'static str {
    if is_oversea {
        "https://sg-public-api.hoyoverse.com/account/ma-passport/api/createQRLogin"
    } else {
        "https://passport-api.mihoyo.com/account/ma-cn-passport/app/createQRLogin"
    }
}

fn query_url(is_oversea: bool) -> &'static str {
    if is_oversea {
        "https://sg-public-api.hoyoverse.com/account/ma-passport/api/queryQRLoginStatus"
    } else {
        "https://passport-api.mihoyo.com/account/ma-cn-passport/app/queryQRLoginStatus"
    }
}

pub fn create_qr_session(is_oversea: bool) -> AppResult<QrSession> {
    let client = http_client()?;
    let device_id = random_device_id_53();
    let rb = passport_headers(client.post(create_url(is_oversea)), &device_id)
        .header("Content-Type", "application/json")
        .body("{}");
    let resp = rb.send()?;
    let json: Value = resp.json()?;
    let retcode = json.get("retcode").and_then(|v| v.as_i64()).unwrap_or(-999);
    if retcode != 0 {
        let msg = json
            .get("message")
            .and_then(|m| m.as_str())
            .unwrap_or("未知错误");
        return Err(AppError::Api {
            code: retcode as i32,
            msg: msg.to_string(),
        });
    }
    let data = &json["data"];
    let url = data
        .get("url")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    let ticket = data
        .get("ticket")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    if url.is_empty() || ticket.is_empty() {
        return Err(AppError::InvalidInput(
            "创建扫码登录失败：服务器未返回 url 或 ticket".into(),
        ));
    }
    let png_bytes = encode_qr_png(&url)?;
    Ok(QrSession {
        ticket,
        qr_url: url,
        device_id,
        is_oversea,
        png_bytes,
        created_at: Instant::now(),
    })
}

/// 与上游 `PassportTokenExchange.SerializeBody` 一致：
/// 字段顺序固定，且不转义非 ASCII、把 `< > & = '` 转成小写 `\u00xx` 后再签名。
fn serialize_exchange_body(stoken: &str, mid: &str) -> String {
    // 手工按上游固定字段顺序构造（dst_token_type, src_token, mid），确保序列化字节与签名内容严格一致。
    let mut out = String::with_capacity(stoken.len() + mid.len() + 64);
    out.push_str("{\"dst_token_type\":4,\"src_token\":{\"token\":\"");
    for ch in stoken.chars() {
        push_json_escaped(&mut out, ch);
    }
    out.push_str("\",\"token_type\":1},\"mid\":\"");
    for ch in mid.chars() {
        push_json_escaped(&mut out, ch);
    }
    out.push_str("\"}");
    out
}

fn push_json_escaped(out: &mut String, ch: char) {
    match ch {
        '"' => out.push_str("\\\""),
        '\\' => out.push_str("\\\\"),
        '\n' => out.push_str("\\n"),
        '\r' => out.push_str("\\r"),
        '\t' => out.push_str("\\t"),
        '\u{08}' => out.push_str("\\b"),
        '\u{0c}' => out.push_str("\\f"),
        '<' => out.push_str("\\u003c"),
        '>' => out.push_str("\\u003e"),
        '&' => out.push_str("\\u0026"),
        '=' => out.push_str("\\u003d"),
        '\'' => out.push_str("\\u0027"),
        c if (c as u32) < 0x20 => {
            out.push_str(&format!("\\u{:04x}", c as u32));
        }
        c => out.push(c),
    }
}

/// 校验 exchange 返回结果是否匹配目标 token 类型与账号（aid 兼容字符串或数字）。
fn parse_exchange_token(data: &Value, expected_kind: i64, expected_aid: &str) -> Option<String> {
    let token = data.get("token")?;
    let val = token.get("token").and_then(|v| v.as_str())?.trim();
    if val.is_empty() {
        return None;
    }
    if let Some(kind) = token.get("token_type").and_then(|v| {
        v.as_i64()
            .or_else(|| v.as_str().and_then(|s| s.parse::<i64>().ok()))
    }) {
        if kind != expected_kind {
            return None;
        }
    }
    if let Some(uinfo) = data.get("user_info") {
        let aid_val = uinfo.get("aid").or_else(|| uinfo.get("uid"));
        if let Some(av) = aid_val {
            let returned = av
                .as_str()
                .map(|s| s.to_string())
                .or_else(|| av.as_i64().map(|n| n.to_string()))
                .unwrap_or_default();
            if !returned.is_empty() && returned != expected_aid {
                return None;
            }
        }
    }
    Some(val.to_string())
}

/// 通过 `stoken` 换取 `cookie_token`，返回 `(cookie_token, 错误原因)`。
fn exchange_cookie_token(
    client: &reqwest::blocking::Client,
    session: &QrSession,
    stoken: &str,
    mid: &str,
    aid: &str,
) -> (Option<String>, String) {
    if session.is_oversea {
        // 海外服：getCookieAccountInfoBySToken（POST stoken + uid）
        let cookie = format!("stoken={stoken}; stuid={aid}; mid={mid}");
        let body = serde_json::json!({ "stoken": stoken, "uid": aid });
        let last_err;
        let resp = client
            .post("https://api-account-os.hoyoverse.com/account/auth/api/getCookieAccountInfoBySToken")
            .header("User-Agent", "Mozilla/5.0 (Linux; Android 15) Mobile miHoYoBBSOversea/4.20.0")
            .header("x-rpc-app_version", "4.20.0")
            .header("x-rpc-client_type", "5")
            .header("x-rpc-device_id", &session.device_id)
            .header("Cookie", &cookie)
            .json(&body)
            .send();
        match resp {
            Ok(r) => match r.json::<Value>() {
                Ok(j) => {
                    let code = j.get("retcode").and_then(|v| v.as_i64()).unwrap_or(-999);
                    if code == 0 {
                        if let Some(ct) = j
                            .get("data")
                            .and_then(|d| d.get("cookie_token"))
                            .and_then(|v| v.as_str())
                            .filter(|s| !s.is_empty())
                        {
                            return (Some(ct.to_string()), String::new());
                        }
                        last_err = "接口未返回 cookie_token 字段".into();
                    } else {
                        let msg = j.get("message").and_then(|m| m.as_str()).unwrap_or("");
                        last_err = format!("retcode {code} ({msg})");
                    }
                }
                Err(e) => last_err = format!("响应解析失败：{e}"),
            },
            Err(e) => last_err = format!("网络请求失败：{e}"),
        }
        return (None, last_err);
    }

    // 国服主路径：ma-cn-session/app/exchange（Gen2 DS + Passport 盐 + Android 米游社 App 请求头）
    let last_err: String;
    let url2 = "https://passport-api.mihoyo.com/account/ma-cn-session/app/exchange";
    let body = serialize_exchange_body(stoken, mid);
    let t = chrono::Utc::now().timestamp();
    let r = crate::hoyolab::random_ds_r_chars();
    let ds = compute_ds_v2(PASSPORT_SALT, t, &r, &body, "");
    let resp = client
        .post(url2)
        .header(
            "User-Agent",
            "Mozilla/5.0 (Linux; Android 12) Mobile miHoYoBBS/2.119.0",
        )
        .header("x-rpc-app_id", "bll8iq97cem8")
        .header("x-rpc-app_version", "2.119.0")
        .header("x-rpc-client_type", "2")
        .header("x-rpc-sdk_version", "2.44.0")
        .header("x-rpc-account_version", "2.44.0")
        .header("x-rpc-game_biz", "bbs_cn")
        .header("x-rpc-sys_version", "12")
        .header("x-rpc-lifecycle_id", random_uuid_v4())
        .header("x-rpc-device_id", &session.device_id)
        .header("DS", ds)
        .header("Content-Type", "application/json")
        .body(body)
        .send();
    match resp {
        Ok(r) => match r.json::<Value>() {
            Ok(j) => {
                let code = j.get("retcode").and_then(|v| v.as_i64()).unwrap_or(-999);
                if code == 0 {
                    if let Some(ct) = j.get("data").and_then(|d| parse_exchange_token(d, 4, aid)) {
                        return (Some(ct), String::new());
                    }
                    last_err = "exchange 返回的 token 类型或账号不匹配".into();
                } else {
                    let msg = j.get("message").and_then(|m| m.as_str()).unwrap_or("");
                    last_err = format!("retcode {code} ({msg})");
                }
            }
            Err(e) => last_err = format!("exchange 响应解析失败：{e}"),
        },
        Err(e) => last_err = format!("exchange 网络请求失败：{e}"),
    }

    // 兼容兜底：getCookieAccountInfoBySToken（部分客户端 token 可被该接口接受）
    let cookie = format!("stoken={stoken}; stuid={aid}; mid={mid}");
    if let Ok(resp) = client
        .get("https://passport-api.mihoyo.com/account/auth/api/getCookieAccountInfoBySToken")
        .header(
            "User-Agent",
            "Mozilla/5.0 (Windows NT 10.0; Win64; x64) miHoYoBBS/2.119.0",
        )
        .header("x-rpc-app_version", "2.119.0")
        .header("x-rpc-client_type", "5")
        .header("x-rpc-device_id", &session.device_id)
        .header("Cookie", &cookie)
        .send()
    {
        if let Ok(j) = resp.json::<Value>() {
            if j.get("retcode").and_then(|v| v.as_i64()) == Some(0) {
                if let Some(ct) = j
                    .get("data")
                    .and_then(|d| d.get("cookie_token"))
                    .and_then(|v| v.as_str())
                    .filter(|s| !s.is_empty())
                {
                    return (Some(ct.to_string()), String::new());
                }
            }
        }
    }

    (None, last_err)
}

/// 组装最终 Cookie：同时写入 `*_v2` 与旧版字段（各接口要求不同，如签到需旧版 cookie_token），
/// 若持有 stoken 也一并附上（绑定角色接口、AuthTicket 等会用到）。
fn build_full_cookie(aid: &str, mid: &str, stoken: &str, ct: Option<&str>) -> String {
    let mut parts: Vec<String> = Vec::new();
    if let Some(ct) = ct.filter(|s| !s.is_empty()) {
        parts.push(format!("cookie_token_v2={ct}"));
        parts.push(format!("cookie_token={ct}"));
    }
    parts.push(format!("account_id_v2={aid}"));
    parts.push(format!("account_id={aid}"));
    if !mid.is_empty() {
        parts.push(format!("account_mid_v2={mid}"));
        parts.push(format!("mid={mid}"));
    }
    if !stoken.is_empty() && !aid.is_empty() {
        parts.push(format!("stoken={stoken}"));
        parts.push(format!("stuid={aid}"));
    }
    parts.join("; ")
}

fn json_field_string(v: &Value, key: &str) -> String {
    match v.get(key) {
        Some(Value::String(s)) => s.clone(),
        Some(Value::Number(n)) => n.to_string(),
        _ => String::new(),
    }
}

fn parse_qr_poll_body(session: &QrSession, json: Value) -> AppResult<QrPollResult> {
    let retcode = json.get("retcode").and_then(|v| v.as_i64()).unwrap_or(-999);
    if retcode == RETCODE_QR_EXPIRED || retcode == -106 {
        return Ok(QrPollResult {
            status: QrStatus::Expired,
            message: "二维码已过期，请重新生成".into(),
            account: None,
        });
    }
    if retcode != 0 {
        let msg = json
            .get("message")
            .and_then(|m| m.as_str())
            .unwrap_or("查询失败");
        return Err(AppError::Api {
            code: retcode as i32,
            msg: msg.to_string(),
        });
    }

    let data = &json["data"];
    let status_str = data
        .get("status")
        .and_then(|v| v.as_str())
        .unwrap_or("Init");

    match status_str {
        "Init" => Ok(QrPollResult {
            status: QrStatus::Init,
            message: "请使用米游社 App 扫描二维码".into(),
            account: None,
        }),
        "Scanned" => Ok(QrPollResult {
            status: QrStatus::Scanned,
            message: "已扫码，请在手机上点击“确认登录”".into(),
            account: None,
        }),
        "Expired" => Ok(QrPollResult {
            status: QrStatus::Expired,
            message: "二维码已过期，请重新生成".into(),
            account: None,
        }),
        "Cancelled" => Ok(QrPollResult {
            status: QrStatus::Cancelled,
            message: "已在手机上取消登录".into(),
            account: None,
        }),
        "Confirmed" => {
            let tokens = data
                .get("tokens")
                .and_then(|v| v.as_array())
                .cloned()
                .unwrap_or_default();
            // token_type=1 才是 stoken，不要回退拿其它类型 token 冒充 stoken
            let stoken = tokens
                .iter()
                .find(|t| t.get("token_type").and_then(|v| v.as_i64()) == Some(1))
                .and_then(|t| t.get("token").and_then(|v| v.as_str()))
                .unwrap_or("")
                .to_string();
            let uinfo = &data["user_info"];
            let aid = json_field_string(uinfo, "aid");
            let mid = json_field_string(uinfo, "mid");
            let account_name = json_field_string(uinfo, "account_name");

            if stoken.is_empty() || aid.is_empty() {
                return Ok(QrPollResult {
                    status: QrStatus::Failed,
                    message: "服务器未返回有效的 stoken 或账号 ID，请重新扫码或改用 Cookie 登录"
                        .into(),
                    account: None,
                });
            }

            let client = http_client()?;
            let (ct, err_detail) = exchange_cookie_token(&client, session, &stoken, &mid, &aid);
            let has_ct = ct.is_some();
            let cookie = build_full_cookie(&aid, &mid, &stoken, ct.as_deref());
            let msg = if has_ct {
                "扫码登录成功，已获取完整 Cookie".to_string()
            } else {
                format!(
                    "已获取登录凭据（stoken），但自动兑换 cookie_token 未成功（{err_detail}），部分米游社数据接口可能无法访问"
                )
            };

            Ok(QrPollResult {
                status: if has_ct {
                    QrStatus::Confirmed
                } else {
                    QrStatus::Failed
                },
                message: msg,
                account: Some(QrAccount {
                    aid,
                    mid,
                    account_name,
                    stoken,
                    cookie,
                    has_cookie_token: has_ct,
                }),
            })
        }
        other => Ok(QrPollResult {
            status: QrStatus::Init,
            message: format!("二维码状态：{other}"),
            account: None,
        }),
    }
}

pub fn poll_qr_session(session: &QrSession) -> AppResult<QrPollResult> {
    if session.created_at.elapsed() > QR_LOCAL_TTL {
        return Ok(QrPollResult {
            status: QrStatus::Expired,
            message: "二维码已过期，请重新生成".into(),
            account: None,
        });
    }
    let client = http_client()?;
    let rb = passport_headers(
        client.post(query_url(session.is_oversea)),
        &session.device_id,
    )
    .header("Content-Type", "application/json")
    .json(&serde_json::json!({ "ticket": session.ticket }));
    let resp = rb.send()?;
    let json: Value = resp.json()?;
    parse_qr_poll_body(session, json)
}

/// 判断 Cookie 是否至少具备可调通游戏接口的 `cookie_token`（或海外 `ltoken`）。
pub fn cookie_has_session_token(cookie: &str) -> bool {
    crate::hoyolab::has_cookie_token(cookie)
        || crate::hoyolab::parse_cookie_kv(cookie)
            .get("ltoken")
            .is_some_and(|v| !v.trim().is_empty())
}

pub fn fetch_bound_roles(
    cookie: &str,
    is_oversea: bool,
) -> AppResult<Vec<crate::hoyolab::GameRole>> {
    fetch_bound_roles_with_timeout(cookie, is_oversea, 25)
}

pub fn fetch_bound_roles_with_timeout(
    cookie: &str,
    is_oversea: bool,
    timeout_secs: u64,
) -> AppResult<Vec<crate::hoyolab::GameRole>> {
    let placeholder_uid = if is_oversea { "800000001" } else { "100000001" };
    let mut acc = HoyolabAccount::new(placeholder_uid, cookie)?;
    acc.is_oversea = is_oversea;
    acc.timeout_secs = timeout_secs;
    acc.get_game_roles()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn qr_png_encoding_produces_valid_png() {
        let png = encode_qr_png("https://user.mihoyo.com/qr?ticket=ABCDEF123456").unwrap();
        assert_eq!(&png[..4], &[0x89, b'P', b'N', b'G']);
        assert!(png.len() > 300);
    }

    #[test]
    fn exchange_body_matches_upstream_contract_vector() {
        // 上游 PassportV2ContractTest.ExchangeSerializesTheExactBodyUsedForSigning 测试向量
        let body = serialize_exchange_body("test-token=", "test-mid");
        assert_eq!(
            body,
            "{\"dst_token_type\":4,\"src_token\":{\"token\":\"test-token\\u003d\",\"token_type\":1},\"mid\":\"test-mid\"}"
        );
        let special = serialize_exchange_body("a'b<c>&\"d\\e", "m");
        assert_eq!(
            special,
            "{\"dst_token_type\":4,\"src_token\":{\"token\":\"a\\u0027b\\u003cc\\u003e\\u0026\\\"d\\\\e\",\"token_type\":1},\"mid\":\"m\"}"
        );
    }

    #[test]
    fn exchange_result_accepts_numeric_and_string_aid_and_rejects_mismatch() {
        let ok_num: Value = serde_json::from_str(
            r#"{"token":{"token":"ct-1","token_type":4},"user_info":{"aid":101}}"#,
        )
        .unwrap();
        assert_eq!(
            parse_exchange_token(&ok_num, 4, "101"),
            Some("ct-1".to_string())
        );

        let ok_str: Value = serde_json::from_str(
            r#"{"token":{"token":"ct-2","token_type":"4"},"user_info":{"aid":"101"}}"#,
        )
        .unwrap();
        assert_eq!(
            parse_exchange_token(&ok_str, 4, "101"),
            Some("ct-2".to_string())
        );

        let wrong_kind: Value =
            serde_json::from_str(r#"{"token":{"token":"ct","token_type":2}}"#).unwrap();
        assert!(parse_exchange_token(&wrong_kind, 4, "101").is_none());

        let wrong_aid: Value = serde_json::from_str(
            r#"{"token":{"token":"ct","token_type":4},"user_info":{"aid":102}}"#,
        )
        .unwrap();
        assert!(parse_exchange_token(&wrong_aid, 4, "101").is_none());

        let empty: Value =
            serde_json::from_str(r#"{"token":{"token":"","token_type":4}}"#).unwrap();
        assert!(parse_exchange_token(&empty, 4, "101").is_none());
    }

    #[test]
    fn qr_poll_expired_retcode_maps_to_expired_status() {
        let session = QrSession {
            ticket: "t".into(),
            qr_url: "u".into(),
            device_id: "d".into(),
            is_oversea: false,
            png_bytes: vec![],
            created_at: Instant::now(),
        };
        let json: Value =
            serde_json::from_str(r#"{"retcode":-3501,"message":"二维码过期"}"#).unwrap();
        let poll = parse_qr_poll_body(&session, json).unwrap();
        assert_eq!(poll.status, QrStatus::Expired);

        let local_expired = QrSession {
            created_at: Instant::now() - Duration::from_secs(200),
            ..session.clone()
        };
        assert_eq!(
            poll_qr_session(&local_expired).unwrap().status,
            QrStatus::Expired
        );
    }

    #[test]
    fn confirmed_poll_builds_complete_cookie_with_v1_and_v2_fields() {
        let full = build_full_cookie("101", "mid_x", "st-1", Some("ct-1"));
        assert!(crate::hoyolab::has_cookie_token(&full));
        assert!(cookie_has_session_token(&full));
        assert!(crate::hoyolab::build_stoken_cookie(&full).is_some());

        // 仅有 stoken 时不应被当作完整 Cookie
        let st_only = build_full_cookie("101", "mid_x", "st-1", None);
        assert!(!crate::hoyolab::has_cookie_token(&st_only));
        assert!(!cookie_has_session_token(&st_only));
    }
}
