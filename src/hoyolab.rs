//! 米游社 / HoYoverse 公共 HTTP 签名与请求基础设施（供各业务模块复用，DRY）。
//! 与原版 `DataSignAlgorithm` / `GameRecordClient` / `SignInClient` 对齐：
//! - Gen1 DS：`salt={salt}&t={t}&r={r}` 做 MD5（用于祈愿/签到/认证接口）
//! - Gen2 DS：在 Gen1 后追加 `&b={body}&q={sorted_query}`（用于游戏数据查询接口）

use std::time::Duration;

use chrono::Utc;
use md5::{Digest, Md5};
use rand::Rng;
use serde::de::DeserializeOwned;
use serde_json::Value;

use crate::dailynote::compute_ds_v2;
use crate::error::{AppError, AppResult};
use crate::models::{is_oversea_uid, server_region};

const CN_VERSION: &str = "2.119.0";
const OS_VERSION: &str = "4.20.0";
const CN_LK2: &str = "8fb73233f73e200aa1f818b5705d4442";
const OS_LK2: &str = "rk4xg2hakoi26nljpr099fv9fck1ah10";
const CN_X4: &str = "xV8v4Qu54lUKrEYFZkJhB8cuOh9Asafs";
const OS_X4: &str = "h4c1d6ywfq5bsbnbhm1bzq7bxzzv6srt";

pub fn compute_ds_v1(salt: &str, t: i64, r: &str) -> String {
    let content = format!("salt={salt}&t={t}&r={r}");
    let mut h = Md5::new();
    h.update(content.as_bytes());
    format!("{t},{r},{:x}", h.finalize())
}

pub fn random_ds_r_chars() -> String {
    const CHARS: &[u8] = b"abcdefghijklmnopqrstuvwxyz0123456789";
    let mut rng = rand::thread_rng();
    (0..6)
        .map(|_| CHARS[rng.gen_range(0..CHARS.len())] as char)
        .collect()
}

pub fn random_ds_r_num() -> String {
    let mut rng = rand::thread_rng();
    let n: u32 = rng.gen_range(100000..200000);
    if n == 100000 {
        "642367".to_string()
    } else {
        n.to_string()
    }
}

#[derive(Debug, Clone)]
pub struct HoyolabAccount {
    pub uid: String,
    pub cookie: String,
    pub is_oversea: bool,
    pub device_id: String,
    pub timeout_secs: u64,
}

impl HoyolabAccount {
    pub fn new(uid: impl Into<String>, cookie: impl Into<String>) -> AppResult<Self> {
        let uid = uid.into().trim().to_string();
        if uid.len() < 8 || !uid.chars().all(|c| c.is_ascii_digit()) {
            return Err(AppError::InvalidInput(format!(
                "UID 格式无效：{uid}（应为 8~10 位数字）"
            )));
        }
        let is_oversea = is_oversea_uid(&uid);
        Ok(Self {
            uid,
            cookie: cookie.into().trim().to_string(),
            is_oversea,
            device_id: format!("{:032x}", rand::thread_rng().gen::<u128>()),
            timeout_secs: 25,
        })
    }

    pub fn region(&self) -> &'static str {
        server_region(&self.uid).unwrap_or(if self.is_oversea {
            "os_asia"
        } else {
            "cn_gf01"
        })
    }

    pub fn query_role_id_server(&self) -> String {
        format!("role_id={}&server={}", self.uid, self.region())
    }

    pub fn query_uid_region(&self) -> String {
        format!("uid={}&region={}", self.uid, self.region())
    }

    pub fn client(&self) -> AppResult<reqwest::blocking::Client> {
        reqwest::blocking::Client::builder()
            .timeout(Duration::from_secs(self.timeout_secs.max(1)))
            .build()
            .map_err(AppError::from)
    }

    fn base_request(
        &self,
        client: &reqwest::blocking::Client,
        method: reqwest::Method,
        url: &str,
    ) -> reqwest::blocking::RequestBuilder {
        let (ua, ver, ref_url) = if self.is_oversea {
            (
                format!("Mozilla/5.0 (Windows NT 10.0; Win64; x64) miHoYoBBSOversea/{OS_VERSION}"),
                OS_VERSION,
                "https://webstatic-sea.mihoyo.com",
            )
        } else {
            (
                format!("Mozilla/5.0 (Windows NT 10.0; Win64; x64) miHoYoBBS/{CN_VERSION}"),
                CN_VERSION,
                "https://webstatic.mihoyo.com",
            )
        };
        let mut rb = client
            .request(method, url)
            .header("User-Agent", ua)
            .header("Accept", "application/json")
            .header("x-rpc-app_version", ver)
            .header("x-rpc-client_type", "5")
            .header("x-rpc-device_id", &self.device_id)
            .header("x-rpc-language", "zh-cn");
        if !self.cookie.is_empty() {
            rb = rb.header("Cookie", &self.cookie);
        }
        if !self.is_oversea {
            rb = rb
                .header("Referer", ref_url)
                .header("x-rpc-tool_verison", "v5.0.1-ys");
        }
        rb
    }

    fn check_retcode(json: Value) -> AppResult<Value> {
        let retcode = json.get("retcode").and_then(|v| v.as_i64()).unwrap_or(-999) as i32;
        let message = json
            .get("message")
            .and_then(|m| m.as_str())
            .unwrap_or("")
            .to_string();
        if retcode != 0 {
            let hint = match retcode {
                1034 => "（触发 Geetest 安全验证，请在浏览器打开米游社过一下验证码，或稍后重试）",
                -100 | -111 => {
                    "（Cookie 无效或已过期，请重新登录获取含 cookie_token_v2 的完整 Cookie）"
                }
                -1 | -110 => "（请求参数错误，请检查 UID 与服务器区域是否匹配）",
                10103 | 10001 => "（UID 未绑定该账号或角色信息未公开）",
                -10001 | -5003 => "（本月/今日已领取或次数已用完）",
                _ => "",
            };
            return Err(AppError::Api {
                code: retcode,
                msg: format!("{message}{hint}"),
            });
        }
        Ok(json.get("data").cloned().unwrap_or(Value::Null))
    }

    /// GET 请求 + Gen2 DS（GameRecord 系列：深渊、剧诗、危战、札记、角色、活动日历）
    pub fn get_game_record(&self, cn_url: &str, os_url: &str) -> AppResult<Value> {
        let client = self.client()?;
        self.get_game_record_with_client(&client, cn_url, os_url)
    }

    pub fn get_game_record_with_client(
        &self,
        client: &reqwest::blocking::Client,
        cn_url: &str,
        os_url: &str,
    ) -> AppResult<Value> {
        let url = if self.is_oversea { os_url } else { cn_url };
        let salt = if self.is_oversea { OS_X4 } else { CN_X4 };
        let raw_query = url.split_once('?').map(|(_, q)| q).unwrap_or("");
        let t = Utc::now().timestamp();
        let r = random_ds_r_num();
        let ds = compute_ds_v2(salt, t, &r, "", raw_query);
        let resp = self
            .base_request(client, reqwest::Method::GET, url)
            .header("DS", ds)
            .send()?;
        let json: Value = resp.json()?;
        Self::check_retcode(json)
    }

    /// POST JSON + Gen2 DS（角色列表 / 角色详情 / 同步养成列表）
    pub fn post_game_record(
        &self,
        cn_url: &str,
        os_url: &str,
        body: &Value,
        extra_headers: &[(&str, &str)],
    ) -> AppResult<Value> {
        let client = self.client()?;
        self.post_game_record_with_client(&client, cn_url, os_url, body, extra_headers)
    }

    pub fn post_game_record_with_client(
        &self,
        client: &reqwest::blocking::Client,
        cn_url: &str,
        os_url: &str,
        body: &Value,
        extra_headers: &[(&str, &str)],
    ) -> AppResult<Value> {
        let url = if self.is_oversea { os_url } else { cn_url };
        let body_str = serde_json::to_string(body)?;
        let salt = if self.is_oversea { OS_X4 } else { CN_X4 };
        let raw_query = url.split_once('?').map(|(_, q)| q).unwrap_or("");
        let t = Utc::now().timestamp();
        let r = random_ds_r_num();
        let ds = compute_ds_v2(salt, t, &r, &body_str, raw_query);
        let mut rb = self
            .base_request(client, reqwest::Method::POST, url)
            .header("DS", ds)
            .header("Content-Type", "application/json")
            .body(body_str);
        for (k, v) in extra_headers {
            rb = rb.header(*k, *v);
        }
        let resp = rb.send()?;
        let json: Value = resp.json()?;
        Self::check_retcode(json)
    }

    /// 米游社签到奖励查询（Gen1 DS + LK2 盐 + cookie_token，签到接口必须使用 cookie_token 而非 v2）
    pub fn signin_request(&self, action: SignInAction) -> AppResult<Value> {
        let client = self.client()?;
        self.signin_request_with_base(&client, None, action)
    }

    /// 与 `signin_request` 相同的签名与 Cookie 过滤逻辑，可选传入自定义基础 URL（如 `http://127.0.0.1:port`）供本地模拟测试。
    pub fn signin_request_with_base(
        &self,
        client: &reqwest::blocking::Client,
        base_override: Option<&str>,
        action: SignInAction,
    ) -> AppResult<Value> {
        let act_id: &str = if self.is_oversea {
            "e202102251931481"
        } else {
            "e202311201442471"
        };
        let lang = "zh-cn";
        let (method, url) = if let Some(b) = base_override {
            match action {
                SignInAction::Info => (
                    reqwest::Method::GET,
                    format!(
                        "{b}/info?lang={lang}&act_id={act_id}&{}",
                        self.query_uid_region()
                    ),
                ),
                SignInAction::Home => (
                    reqwest::Method::GET,
                    format!("{b}/home?lang={lang}&act_id={act_id}"),
                ),
                SignInAction::Sign => (reqwest::Method::POST, format!("{b}/sign?lang={lang}")),
            }
        } else {
            match action {
                SignInAction::Info => {
                    if self.is_oversea {
                        (reqwest::Method::GET, format!("https://sg-hk4e-api.hoyoverse.com/event/sol/info?lang={lang}&act_id={act_id}&{}", self.query_uid_region()))
                    } else {
                        (reqwest::Method::GET, format!("https://api-takumi.mihoyo.com/event/luna/info?lang={lang}&act_id={act_id}&{}", self.query_uid_region()))
                    }
                }
                SignInAction::Home => {
                    if self.is_oversea {
                        (reqwest::Method::GET, format!("https://sg-hk4e-api.hoyoverse.com/event/sol/home?lang={lang}&act_id={act_id}"))
                    } else {
                        (reqwest::Method::GET, format!("https://api-takumi.mihoyo.com/event/luna/home?lang={lang}&act_id={act_id}"))
                    }
                }
                SignInAction::Sign => {
                    if self.is_oversea {
                        (
                            reqwest::Method::POST,
                            format!("https://sg-hk4e-api.hoyoverse.com/event/sol/sign?lang={lang}"),
                        )
                    } else {
                        (
                            reqwest::Method::POST,
                            "https://api-takumi.mihoyo.com/event/luna/sign".to_string(),
                        )
                    }
                }
            }
        };

        let salt = if self.is_oversea { OS_LK2 } else { CN_LK2 };
        let t = Utc::now().timestamp();
        let r = random_ds_r_chars();
        let ds = compute_ds_v1(salt, t, &r);

        // 签到接口使用 CookieToken（cookie_token=xxx）
        let cookie_header = extract_cookie_tokens(&self.cookie);
        let mut rb = client
            .request(method, &url)
            .header(
                "User-Agent",
                format!("Mozilla/5.0 (Windows NT 10.0; Win64; x64) miHoYoBBS/{CN_VERSION}"),
            )
            .header("x-rpc-app_version", CN_VERSION)
            .header("x-rpc-client_type", "5")
            .header("x-rpc-device_id", &self.device_id)
            .header("x-rpc-signgame", "hk4e")
            .header("Referer", "https://webstatic.mihoyo.com")
            .header("Cookie", cookie_header);
        if !matches!(action, SignInAction::Home) {
            rb = rb.header("DS", ds);
        }

        if matches!(action, SignInAction::Sign) {
            let body = serde_json::json!({
                "act_id": act_id,
                "region": self.region(),
                "uid": self.uid,
            });
            let body_str = serde_json::to_string(&body)?;
            let t2 = Utc::now().timestamp();
            let r2 = random_ds_r_chars();
            // Gen1 DS 不携带 body，重新生成 DS 保持与服务端一致
            let ds2 = compute_ds_v1(salt, t2, &r2);
            rb = rb
                .header("DS", ds2)
                .header("Content-Type", "application/json")
                .body(body_str);
        }

        let resp = rb.send()?;
        let json: Value = resp.json()?;
        let retcode = json.get("retcode").and_then(|v| v.as_i64()).unwrap_or(-999) as i32;
        if retcode == -5003 || retcode == -50001 {
            // 已签到：原版视为成功状态并返回提示
            let mut data = json.get("data").cloned().unwrap_or(serde_json::json!({}));
            if let Some(obj) = data.as_object_mut() {
                obj.insert("already_signed".into(), Value::Bool(true));
            }
            return Ok(data);
        }
        Self::check_retcode(json)
    }

    /// 获取绑定的游戏角色列表（支持导入 Cookie 后自动带出 UID 与昵称）。
    /// 国服 Cookie 含 stoken 时优先走米游社 App 的 stoken 接口（与原版 BindingClient2 一致），
    /// 其余情况回退到 getUserGameRolesByCookie。
    pub fn get_game_roles(&self) -> AppResult<Vec<GameRole>> {
        let client = self.client()?;
        if !self.is_oversea {
            if let Some(st_cookie) = build_stoken_cookie(&self.cookie) {
                let url = "https://api-takumi.miyoushe.com/binding/api/getUserGameRolesByStoken";
                let t = Utc::now().timestamp();
                let r = random_ds_r_chars();
                let ds = compute_ds_v1("24cf11fb14a84f0683e7cadf7c788ba2", t, &r);
                let resp = self
                    .base_request(&client, reqwest::Method::GET, url)
                    .header("Cookie", st_cookie)
                    .header("DS", ds)
                    .header("x-rpc-client_type", "2")
                    .header("Referer", "https://app.mihoyo.com")
                    .send()?;
                let json: Value = resp.json()?;
                if let Ok(roles) = Self::parse_game_roles(json, Some("hk4e_cn")) {
                    if !roles.is_empty() {
                        return Ok(roles);
                    }
                }
            }
        }

        let url = if self.is_oversea {
            "https://api-os-takumi.hoyoverse.com/binding/api/getUserGameRolesByCookie?game_biz=hk4e_global"
        } else {
            "https://api-takumi.mihoyo.com/binding/api/getUserGameRolesByCookie?game_biz=hk4e_cn"
        };
        let resp = self
            .base_request(&client, reqwest::Method::GET, url)
            .send()?;
        let json: Value = resp.json()?;
        Self::parse_game_roles(json, None)
    }

    fn parse_game_roles(json: Value, game_biz_filter: Option<&str>) -> AppResult<Vec<GameRole>> {
        let data = Self::check_retcode(json)?;
        let arr = data
            .get("list")
            .and_then(|v| v.as_array())
            .cloned()
            .unwrap_or_default();
        Ok(arr
            .into_iter()
            .filter(
                |r| match (game_biz_filter, r.get("game_biz").and_then(|v| v.as_str())) {
                    (Some(expected), Some(biz)) => biz.eq_ignore_ascii_case(expected),
                    _ => true,
                },
            )
            .map(|r| GameRole {
                game_uid: r
                    .get("game_uid")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .to_string(),
                nickname: r
                    .get("nickname")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .to_string(),
                region: r
                    .get("region")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .to_string(),
                region_name: r
                    .get("region_name")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .to_string(),
                level: r.get("level").and_then(|v| v.as_u64()).unwrap_or(0) as u32,
            })
            .filter(|r| !r.game_uid.is_empty())
            .collect())
    }
}

/// 从 Cookie 字符串中提取 key=value（支持 `;` 或换行分隔，保留 value 中的 `=` 填充与首尾 trim）。
pub fn parse_cookie_kv(cookie: &str) -> std::collections::BTreeMap<String, String> {
    let mut map = std::collections::BTreeMap::new();
    for item in cookie.split([';', '\r', '\n']) {
        let item = item.trim();
        if item.is_empty() {
            continue;
        }
        let (k, v) = item.split_once('=').unwrap_or((item, ""));
        let k = k.trim();
        if !k.is_empty() {
            map.entry(k.to_string())
                .or_insert_with(|| v.trim().to_string());
        }
    }
    map
}

/// 组装 stoken 请求 Cookie：`stuid` 兼容别名，保留原串中的 `=` 填充。
pub fn build_stoken_cookie(cookie: &str) -> Option<String> {
    let map = parse_cookie_kv(cookie);
    let pick = |keys: &[&str]| -> Option<&str> {
        keys.iter()
            .find_map(|k| map.get(*k).map(|s| s.trim()).filter(|s| !s.is_empty()))
    };
    let aid = pick(&["stuid", "account_id_v2", "account_id", "ltuid_v2", "ltuid"])?;
    let mid = pick(&["mid", "account_mid_v2", "ltmid_v2", "account_mid"])?;
    let stoken = pick(&["stoken"])?;
    Some(format!("stuid={aid}; mid={mid}; stoken={stoken}"))
}

/// Cookie 是否包含可用于游戏数据查询的 cookie_token / cookie_token_v2。
pub fn has_cookie_token(cookie: &str) -> bool {
    let map = parse_cookie_kv(cookie);
    ["cookie_token_v2", "cookie_token"]
        .iter()
        .any(|k| map.get(*k).is_some_and(|v| !v.trim().is_empty()))
}

fn extract_cookie_tokens(cookie: &str) -> String {
    // 原版 CookieType.CookieToken 只传递 cookie_token / cookie_token_v2 及 account_id / account_mid
    let keep = [
        "cookie_token",
        "cookie_token_v2",
        "account_id",
        "account_id_v2",
        "account_mid",
        "account_mid_v2",
    ];
    let mut parts = Vec::new();
    for kv in cookie.split(';') {
        let kv = kv.trim();
        if let Some((k, _)) = kv.split_once('=') {
            if keep.contains(&k.trim()) {
                parts.push(kv.to_string());
            }
        }
    }
    if parts.is_empty() {
        cookie.to_string()
    } else {
        let joined = parts.join("; ");
        let mut extras = String::new();
        if !joined.contains("cookie_token=") && joined.contains("cookie_token_v2=") {
            if let Some(v) = extract_single(&joined, "cookie_token_v2") {
                extras.push_str(&format!("; cookie_token={v}"));
            }
        }
        if !joined.contains("account_id=") && joined.contains("account_id_v2=") {
            if let Some(v) = extract_single(&joined, "account_id_v2") {
                extras.push_str(&format!("; account_id={v}"));
            }
        }
        format!("{joined}{extras}")
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SignInAction {
    Info,
    Home,
    Sign,
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct GameRole {
    pub game_uid: String,
    pub nickname: String,
    pub region: String,
    pub region_name: String,
    pub level: u32,
}

pub fn parse_retcode_data<T: DeserializeOwned>(v: Value) -> AppResult<T> {
    let data = HoyolabAccount::check_retcode(v)?;
    serde_json::from_value(data).map_err(AppError::from)
}

fn extract_single(cookie: &str, key: &str) -> Option<String> {
    for kv in cookie.split(';') {
        if let Some((k, v)) = kv.trim().split_once('=') {
            if k.trim() == key {
                return Some(v.trim().to_string());
            }
        }
    }
    None
}

/// 用当前登录 Cookie 中的 `stoken` 向米哈游 Passport 换取 `login_auth_ticket`（对应原版 `HoyoPlayPassportClient.CreateAuthTicketAsync`）。
pub fn create_login_auth_ticket(cookie: &str, oversea: bool) -> AppResult<String> {
    let kv = parse_cookie_kv(cookie);
    let pick = |keys: &[&str]| -> Option<String> {
        keys.iter()
            .filter_map(|k| kv.get(*k))
            .find(|v| !v.trim().is_empty())
            .cloned()
    };
    let stoken = pick(&["stoken", "stoken_v2"]).ok_or_else(|| {
        AppError::InvalidInput(
            "当前 Cookie 不含 stoken，请先在左下角头像处使用「扫码登录」或填写包含 stoken 的 Cookie".into(),
        )
    })?;
    let mid = pick(&["mid", "account_mid_v2", "stmid"]).ok_or_else(|| {
        AppError::InvalidInput("当前 Cookie 缺少 mid 字段，无法生成登录票据".into())
    })?;
    let aid = pick(&["account_id_v2", "stuid", "account_id", "ltuid_v2", "ltuid"])
        .ok_or_else(|| AppError::InvalidInput("当前 Cookie 缺少 account_id 字段".into()))?;

    let client = reqwest::blocking::Client::builder()
        .timeout(Duration::from_secs(20))
        .build()?;

    let (url, body) = if oversea {
        (
            "https://sg-public-api.hoyoverse.com/account/ma-verifier/api/createAuthTicketBySToken",
            serde_json::json!({ "biz_name": "hk4e_global", "mid": mid, "stoken": stoken }),
        )
    } else {
        let uid_num: u64 = aid
            .parse()
            .map_err(|_| AppError::InvalidInput("account_id 非数字，无法生成登录票据".into()))?;
        (
            "https://passport-api.mihoyo.com/account/ma-cn-verifier/app/createAuthTicketByGameBiz",
            serde_json::json!({ "game_biz": "hk4e_cn", "mid": mid, "stoken": stoken, "uid": uid_num }),
        )
    };

    let resp: Value = client
        .post(url)
        .header("User-Agent", "HYPContainer/1.1.4.133")
        .header("Accept", "application/json")
        .header("x-rpc-app_id", "ddxf5dufpuyo")
        .header("x-rpc-client_type", "3")
        .header("Cookie", format!("stoken={stoken}; mid={mid}; stuid={aid}"))
        .json(&body)
        .send()?
        .json()
        .map_err(|e| AppError::Parse(format!("解析登录票据响应失败：{e}")))?;

    let retcode = resp.get("retcode").and_then(|v| v.as_i64()).unwrap_or(-999) as i32;
    if retcode != 0 {
        let msg = resp
            .get("message")
            .and_then(|m| m.as_str())
            .unwrap_or("未知错误")
            .to_string();
        return Err(AppError::Api {
            code: retcode,
            msg: format!("获取登录票据失败：{msg}"),
        });
    }

    resp.get("data")
        .and_then(|d| d.get("ticket"))
        .and_then(|t| t.as_str())
        .filter(|s| !s.is_empty())
        .map(|s| s.to_string())
        .ok_or_else(|| AppError::Parse("登录票据接口未返回 ticket 字段".into()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_cookie_kv_preserves_base64_padding_and_newline_separators() {
        let raw = "stoken = abcdef==\r\nltmid_v2=test-mid; account_id_v2= 123456 ; cookie_token_v2=v2token=";
        let map = parse_cookie_kv(raw);
        assert_eq!(map.get("stoken").map(|s| s.as_str()), Some("abcdef=="));
        assert_eq!(map.get("ltmid_v2").map(|s| s.as_str()), Some("test-mid"));
        assert_eq!(map.get("account_id_v2").map(|s| s.as_str()), Some("123456"));
        assert_eq!(
            map.get("cookie_token_v2").map(|s| s.as_str()),
            Some("v2token=")
        );
    }

    #[test]
    fn build_stoken_cookie_resolves_v2_aliases() {
        let raw = "account_id_v2=10001; account_mid_v2=mid999; stoken=STOKEN_WITH_EQUALS==";
        let st = build_stoken_cookie(raw).expect("stoken cookie built from v2 aliases");
        assert!(st.contains("stuid=10001"));
        assert!(st.contains("mid=mid999"));
        assert!(st.contains("stoken=STOKEN_WITH_EQUALS=="));
        assert!(build_stoken_cookie("cookie_token_v2=only").is_none());
    }

    #[test]
    fn has_cookie_token_distinguishes_full_cookie_from_stoken_only() {
        assert!(has_cookie_token(
            "cookie_token_v2=abc; account_mid_v2=m; account_id_v2=1"
        ));
        assert!(has_cookie_token("cookie_token=abc"));
        assert!(!has_cookie_token("stoken=xyz; stuid=123"));
    }
}
