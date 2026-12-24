//! 米哈游通行证扫码登录（HoYoPlay Passport QR Login）。
//!
//! 复刻原版 `HoyoPlayPassportClient.CreateQrLoginAsync` / `QueryQrLoginStatusAsync`：
//! - `createQRLogin` -> 获取扫码 URL 与 ticket，生成二维码 PNG
//! - 轮询 `queryQRLoginStatus` -> 扫码确认后拿到 stoken -> 换取 cookie_token 组成完整 Cookie

use std::io::BufWriter;
use std::time::Duration;

use rand::Rng;
use serde_json::Value;

use crate::error::{AppError, AppResult};
use crate::hoyolab::HoyolabAccount;

#[derive(Debug, Clone)]
pub struct QrSession {
    pub ticket: String,
    pub qr_url: String,
    pub device_id: String,
    pub is_oversea: bool,
    pub png_bytes: Vec<u8>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum QrStatus {
    Init,
    Scanned,
    Confirmed,
    Expired,
    Cancelled,
}

#[derive(Debug, Clone)]
pub struct QrAccount {
    pub aid: String,
    pub mid: String,
    pub account_name: String,
    pub stoken: String,
    pub cookie: String,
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

fn http_client() -> AppResult<reqwest::blocking::Client> {
    reqwest::blocking::Client::builder()
        .timeout(Duration::from_secs(15))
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
    })
}

fn exchange_cookie_token(
    session: &QrSession,
    stoken: &str,
    mid: &str,
    aid: &str,
) -> Option<String> {
    let client = http_client().ok()?;

    // 方式 1：getCookieAccountInfoBySToken
    let url1 = if session.is_oversea {
        "https://api-account-os.hoyoverse.com/account/auth/api/getCookieAccountInfoBySToken"
    } else {
        "https://passport-api.mihoyo.com/account/auth/api/getCookieAccountInfoBySToken"
    };
    let cookie1 = format!("stoken={stoken}; mid={mid}; account_id={aid}; stuid={aid}");
    if let Ok(resp) = client
        .get(url1)
        .header(
            "User-Agent",
            "Mozilla/5.0 (Windows NT 10.0; Win64; x64) miHoYoBBS/2.119.0",
        )
        .header("x-rpc-device_id", &session.device_id)
        .header("x-rpc-app_version", "2.119.0")
        .header("Cookie", &cookie1)
        .send()
    {
        if let Ok(j) = resp.json::<Value>() {
            if j.get("retcode").and_then(|v| v.as_i64()) == Some(0) {
                if let Some(ct) = j
                    .get("data")
                    .and_then(|d| d.get("cookie_token"))
                    .and_then(|v| v.as_str())
                {
                    if !ct.is_empty() {
                        return Some(ct.to_string());
                    }
                }
            }
        }
    }

    // 方式 2：ma-cn-session/app/exchange
    let url2 = if session.is_oversea {
        "https://passport-api.hoyoverse.com/account/ma-verifier/api/exchange"
    } else {
        "https://passport-api.mihoyo.com/account/ma-cn-session/app/exchange"
    };
    let body = serde_json::json!({
        "dst_token_type": 4,
        "src_token": { "token": stoken, "token_type": 1 },
        "mid": mid,
    });
    if let Ok(resp) = client
        .post(url2)
        .header(
            "User-Agent",
            "Mozilla/5.0 (Windows NT 10.0; Win64; x64) miHoYoBBS/2.119.0",
        )
        .header("x-rpc-device_id", &session.device_id)
        .header("x-rpc-app_version", "2.119.0")
        .json(&body)
        .send()
    {
        if let Ok(j) = resp.json::<Value>() {
            if j.get("retcode").and_then(|v| v.as_i64()) == Some(0) {
                if let Some(ct) = j
                    .get("data")
                    .and_then(|d| d.get("token"))
                    .and_then(|t| t.get("token"))
                    .and_then(|v| v.as_str())
                {
                    if !ct.is_empty() {
                        return Some(ct.to_string());
                    }
                }
            }
        }
    }
    None
}

pub fn poll_qr_session(session: &QrSession) -> AppResult<QrPollResult> {
    let client = http_client()?;
    let rb = passport_headers(
        client.post(query_url(session.is_oversea)),
        &session.device_id,
    )
    .header("Content-Type", "application/json")
    .json(&serde_json::json!({ "ticket": session.ticket }));
    let resp = rb.send()?;
    let json: Value = resp.json()?;
    let retcode = json.get("retcode").and_then(|v| v.as_i64()).unwrap_or(-999);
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
    let status = match status_str {
        "Init" => QrStatus::Init,
        "Scanned" => QrStatus::Scanned,
        "Confirmed" => QrStatus::Confirmed,
        "Expired" => QrStatus::Expired,
        "Cancelled" => QrStatus::Cancelled,
        _ => QrStatus::Init,
    };

    match status {
        QrStatus::Init => Ok(QrPollResult {
            status,
            message: "请使用米游社 App 扫描二维码".into(),
            account: None,
        }),
        QrStatus::Scanned => Ok(QrPollResult {
            status,
            message: "已扫码，请在手机上点击“确认登录”".into(),
            account: None,
        }),
        QrStatus::Expired => Ok(QrPollResult {
            status,
            message: "二维码已过期，请重新生成".into(),
            account: None,
        }),
        QrStatus::Cancelled => Ok(QrPollResult {
            status,
            message: "已在手机上取消登录".into(),
            account: None,
        }),
        QrStatus::Confirmed => {
            let tokens = data
                .get("tokens")
                .and_then(|v| v.as_array())
                .cloned()
                .unwrap_or_default();
            let mut stoken = String::new();
            for t in &tokens {
                let tt = t.get("token_type").and_then(|v| v.as_i64()).unwrap_or(0);
                let val = t.get("token").and_then(|v| v.as_str()).unwrap_or("");
                if tt == 1 && !val.is_empty() {
                    stoken = val.to_string();
                    break;
                }
                if stoken.is_empty() && !val.is_empty() {
                    stoken = val.to_string();
                }
            }
            let uinfo = &data["user_info"];
            let aid = uinfo
                .get("aid")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string();
            let mid = uinfo
                .get("mid")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string();
            let account_name = uinfo
                .get("account_name")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string();

            let ct = if !stoken.is_empty() {
                exchange_cookie_token(session, &stoken, &mid, &aid)
            } else {
                None
            };

            let cookie = match (&ct, !stoken.is_empty()) {
                (Some(ct), _) => format!(
                    "cookie_token_v2={ct}; account_id_v2={aid}; account_mid_v2={mid}; cookie_token={ct}; account_id={aid}; mid={mid}"
                ),
                (None, true) => format!("stoken={stoken}; account_id={aid}; mid={mid}"),
                (None, false) => return Err(AppError::InvalidInput("登录确认但未收到有效 token，请重试".into())),
            };

            let msg = if ct.is_some() {
                "扫码登录成功，已获取完整 Cookie".to_string()
            } else {
                "已获取 stoken 但换取 cookie_token 失败（部分接口仍需在米游社 App 内激活），当前使用 stoken 组合 Cookie".to_string()
            };

            Ok(QrPollResult {
                status,
                message: msg,
                account: Some(QrAccount {
                    aid,
                    mid,
                    account_name,
                    stoken,
                    cookie,
                }),
            })
        }
    }
}

pub fn fetch_bound_roles(
    cookie: &str,
    is_oversea: bool,
) -> AppResult<Vec<crate::hoyolab::GameRole>> {
    let placeholder_uid = if is_oversea { "800000001" } else { "100000001" };
    let mut acc = HoyolabAccount::new(placeholder_uid, cookie)?;
    acc.is_oversea = is_oversea;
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
}
