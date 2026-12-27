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

pub(crate) const CN_VERSION: &str = "2.119.0";
const OS_VERSION: &str = "4.20.0";
pub(crate) const CN_LK2: &str = "8fb73233f73e200aa1f818b5705d4442";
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
struct GeetestVerification {
    gt: String,
    challenge: String,
}

#[derive(Debug, Clone)]
pub struct HoyolabAccount {
    pub uid: String,
    pub cookie: String,
    pub is_oversea: bool,
    pub device_id: String,
    pub timeout_secs: u64,
    /// 非空时在请求中携带 `x-rpc-device_fp`（由 `with_device_fp` 或自动持久化逻辑填充）。
    pub device_fp: String,
    /// 用户配置的“无感验证”接口 URL 模板（`{0}`=gt，`{1}`=challenge）；留空时打开浏览器完成验证。
    pub geetest_custom_url: String,
    geetest_solver: crate::geetest::SolverHandle,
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
        let device_id = stored_device_id().unwrap_or_else(new_uuid_v4);
        Ok(Self {
            uid,
            cookie: cookie.into().trim().to_string(),
            is_oversea,
            device_id,
            device_fp: String::new(),
            timeout_secs: 25,
            geetest_custom_url: crate::geetest::custom_url(),
            geetest_solver: crate::geetest::SolverHandle::default(),
        })
    }

    /// 指定固定的 `device_id` / `device_fp`（不读写本地缓存），供测试与扫码会话绑定使用。
    pub fn with_device_info(
        mut self,
        device_id: impl Into<String>,
        device_fp: impl Into<String>,
    ) -> Self {
        self.device_id = device_id.into();
        self.device_fp = device_fp.into();
        self
    }

    /// 指定“无感验证”接口 URL 模板（覆盖全局设置，便于测试或单次请求定制）。
    pub fn with_geetest_custom_url(mut self, url: impl Into<String>) -> Self {
        self.geetest_custom_url = url.into().trim().to_string();
        self
    }

    /// 注入自定义 Geetest 求解器（测试用，避免真正打开浏览器）。
    pub fn with_geetest_solver(
        mut self,
        solver: std::sync::Arc<dyn crate::geetest::GeetestSolver>,
    ) -> Self {
        self.geetest_solver = crate::geetest::SolverHandle::new(solver);
        self
    }

    fn solve_geetest(&self, gt: &str, challenge: &str) -> AppResult<crate::geetest::GeetestData> {
        if let Some(solver) = self.geetest_solver.get() {
            return solver.solve(gt, challenge, self.is_oversea);
        }
        crate::geetest::solve_with_custom_or_browser(
            &self.geetest_custom_url,
            gt,
            challenge,
            self.is_oversea,
        )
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

    fn prepare_request(
        &self,
        client: &reqwest::blocking::Client,
        method: reqwest::Method,
        url: &str,
        ctype: CookieType,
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
        let cookie_fp = extract_cookie_device_fp(&self.cookie).unwrap_or_default();
        let explicit_fp = if !self.device_fp.is_empty() {
            self.device_fp.as_str()
        } else {
            cookie_fp.as_str()
        };
        let (device_id, device_fp) = resolve_device_pair(&self.device_id, explicit_fp, url);
        let cookie = filter_cookie_by_type(&self.cookie, ctype);
        let mut rb = client
            .request(method, url)
            .header("User-Agent", ua)
            .header("Accept", "application/json")
            .header("x-rpc-app_version", ver)
            .header("x-rpc-client_type", "5")
            .header("x-rpc-device_id", &device_id)
            .header("x-rpc-language", "zh-cn");
        if !cookie.is_empty() {
            rb = rb.header("Cookie", cookie);
        }
        if !device_fp.is_empty() {
            rb = rb.header("x-rpc-device_fp", device_fp);
        }
        if !self.is_oversea {
            rb = rb
                .header("Referer", ref_url)
                .header("x-rpc-tool_verison", "v5.0.1-ys");
        }
        rb
    }

    fn retcode_of(json: &Value) -> i32 {
        json.get("retcode").and_then(|v| v.as_i64()).unwrap_or(-999) as i32
    }

    fn message_of(json: &Value) -> String {
        json.get("message")
            .and_then(|m| m.as_str())
            .unwrap_or("")
            .to_string()
    }

    fn check_retcode(json: Value) -> AppResult<Value> {
        let retcode = Self::retcode_of(&json);
        let message = Self::message_of(&json);
        if retcode != 0 {
            let hint = match retcode {
                1034 => "（触发 Geetest 安全验证，请完成验证后重试；若未自动弹出验证页面，可稍后重试或检查默认浏览器设置）",
                -100 | -111 => {
                    "（Cookie 无效或已过期，请重新登录获取含 cookie_token_v2 的完整 Cookie）"
                }
                -1 | -110 => "（请求参数错误，请检查 UID 与服务器区域是否匹配）",
                10103 | 10001 => "（UID 未绑定该账号或角色信息未公开）",
                -10001 | -5003 => "（本月/今日已领取或次数已用完）",
                5003 => {
                    "（战绩风控限制：当前账号、设备或网络存在风险，该接口暂不提供数据；可在浏览器/App 打开米游社战绩或实时便笺完成一次验证，并建议直连网络后重试）"
                }
                _ => "",
            };
            return Err(AppError::Api {
                code: retcode,
                msg: format!("{message}{hint}"),
            });
        }
        Ok(json.get("data").cloned().unwrap_or(Value::Null))
    }

    fn error_1034_with_reason(json: &Value, reason: Option<&AppError>) -> AppError {
        let message = Self::message_of(json);
        let hint = match reason {
            Some(e) => format!("（触发 Geetest 安全验证，自动验证未完成：{e}；请稍后重试）"),
            None => "（触发 Geetest 安全验证，请在浏览器打开米游社过一下验证码，或稍后重试）"
                .to_string(),
        };
        AppError::Api {
            code: 1034,
            msg: format!("{message}{hint}"),
        }
    }

    /// 根据请求 URL 推断 Card 验证接口域名：
    /// - 正式环境固定 `https://api-takumi-record.mihoyo.com`；
    /// - 回环地址（本地模拟测试）沿用请求的 scheme://host:port，避免测试访问外网。
    fn card_base_for_url(url: &str) -> Option<String> {
        let parsed = url::Url::parse(url).ok()?;
        match parsed.host_str()? {
            "api-takumi-record.mihoyo.com" => {
                Some("https://api-takumi-record.mihoyo.com".to_string())
            }
            "127.0.0.1" | "localhost" => {
                let mut base = format!("{}://{}", parsed.scheme(), parsed.host_str()?);
                if let Some(port) = parsed.port() {
                    base.push_str(&format!(":{port}"));
                }
                Some(base)
            }
            _ => None,
        }
    }

    /// `x-rpc-challenge_path`：与原版 `CardVerificationHeaders` 一致，使用国服完整接口 URL（不含 query）。
    /// 其中角色详情复用角色列表路径、活动日历复用幽境危战路径（对齐原版实现）。
    fn card_challenge_path_for_url(url: &str) -> String {
        let path = url::Url::parse(url)
            .map(|u| u.path().to_string())
            .unwrap_or_default();
        let mapped = if path.contains("/character/detail") {
            "/game_record/app/genshin/api/character/list"
        } else if path.contains("/act_calendar") {
            "/game_record/app/genshin/api/hard_challenge"
        } else {
            path.as_str()
        };
        format!("https://api-takumi-record.mihoyo.com{mapped}")
    }

    fn create_card_verification(
        &self,
        client: &reqwest::blocking::Client,
        card_base: &str,
        challenge_path: &str,
    ) -> AppResult<GeetestVerification> {
        let url = format!("{card_base}/game_record/app/card/wapi/createVerification?is_high=true");
        let t = Utc::now().timestamp();
        let r = random_ds_r_num();
        let ds = compute_ds_v2(CN_X4, t, &r, "", "is_high=true");
        let resp = self
            .prepare_request(client, reqwest::Method::GET, &url, CookieType::Cookie)
            .header("DS", ds)
            .header("x-rpc-challenge_game", "2")
            .header("x-rpc-challenge_path", challenge_path)
            .send()?;
        let json: Value = resp.json()?;
        let data = Self::check_retcode(json)?;
        let gt = data
            .get("gt")
            .and_then(Value::as_str)
            .unwrap_or("")
            .trim()
            .to_string();
        let challenge = data
            .get("challenge")
            .and_then(Value::as_str)
            .unwrap_or("")
            .trim()
            .to_string();
        if gt.is_empty() || challenge.is_empty() {
            return Err(AppError::Parse("米游社验证接口未返回 gt/challenge".into()));
        }
        Ok(GeetestVerification { gt, challenge })
    }

    fn verify_card_verification(
        &self,
        client: &reqwest::blocking::Client,
        card_base: &str,
        challenge_path: &str,
        challenge: &str,
        validate: &str,
    ) -> AppResult<String> {
        let url = format!("{card_base}/game_record/app/card/wapi/verifyVerification");
        let body = serde_json::json!({
            "geetest_challenge": challenge,
            "geetest_validate": validate,
            "geetest_seccode": format!("{validate}|jordan"),
        });
        let body_str = serde_json::to_string(&body)?;
        let t = Utc::now().timestamp();
        let r = random_ds_r_num();
        let ds = compute_ds_v2(CN_X4, t, &r, &body_str, "");
        let resp = self
            .prepare_request(client, reqwest::Method::POST, &url, CookieType::Cookie)
            .header("DS", ds)
            .header("Content-Type", "application/json")
            .header("x-rpc-challenge_game", "2")
            .header("x-rpc-challenge_path", challenge_path)
            .body(body_str)
            .send()?;
        let json: Value = resp.json()?;
        let data = Self::check_retcode(json)?;
        let challenge = data
            .get("challenge")
            .and_then(Value::as_str)
            .unwrap_or("")
            .trim()
            .to_string();
        if challenge.is_empty() {
            return Err(AppError::Parse("米游社验证接口未返回 challenge".into()));
        }
        Ok(challenge)
    }

    fn verify_1034_flow(
        &self,
        client: &reqwest::blocking::Client,
        card_base: &str,
        challenge_path: &str,
        account_key: &str,
    ) -> AppResult<String> {
        crate::geetest::with_verify_lock(|| {
            let verification = self.create_card_verification(client, card_base, challenge_path)?;
            let data = self.solve_geetest(&verification.gt, &verification.challenge)?;
            let challenge = self.verify_card_verification(
                client,
                card_base,
                challenge_path,
                &data.challenge,
                &data.validate,
            )?;
            crate::geetest::mark_verified(account_key);
            Ok(challenge)
        })
    }

    /// 发送 GameRecord 请求并在遇到 1034 时完成验证后重试一次。
    /// `send` 参数为 `Some(challenge)` 时需在请求中携带 `x-rpc-challenge` 头并重新签 DS。
    /// 返回原始 JSON（未做 retcode 校验），由调用方沿用各自的错误提示逻辑。
    pub(crate) fn send_game_record_with_1034_retry<F>(
        &self,
        client: &reqwest::blocking::Client,
        url: &str,
        mut send: F,
    ) -> AppResult<Value>
    where
        F: FnMut(Option<&str>) -> AppResult<Value>,
    {
        let json = send(None)?;
        if Self::retcode_of(&json) != 1034 || self.is_oversea {
            return Ok(json);
        }
        let Some(card_base) = Self::card_base_for_url(url) else {
            return Ok(json);
        };
        let account_key = crate::geetest::account_key(&self.cookie);
        if crate::geetest::was_recently_verified(&account_key) {
            let retried = send(None)?;
            if Self::retcode_of(&retried) != 1034 {
                return Ok(retried);
            }
        }
        let challenge_path = Self::card_challenge_path_for_url(url);
        match self.verify_1034_flow(client, &card_base, &challenge_path, &account_key) {
            Ok(challenge) => send(Some(&challenge)),
            Err(e) => Err(Self::error_1034_with_reason(&json, Some(&e))),
        }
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
        let json = self.send_game_record_with_1034_retry(client, url, |challenge| {
            let t = Utc::now().timestamp();
            let r = random_ds_r_num();
            let ds = compute_ds_v2(salt, t, &r, "", raw_query);
            let mut rb = self
                .prepare_request(client, reqwest::Method::GET, url, CookieType::Cookie)
                .header("DS", ds);
            if let Some(challenge) = challenge {
                rb = rb.header("x-rpc-challenge", challenge);
            }
            let resp = rb.send()?;
            Ok(resp.json()?)
        })?;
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
        let json = self.send_game_record_with_1034_retry(client, url, |challenge| {
            let t = Utc::now().timestamp();
            let r = random_ds_r_num();
            let ds = compute_ds_v2(salt, t, &r, &body_str, raw_query);
            let mut rb = self
                .prepare_request(client, reqwest::Method::POST, url, CookieType::Cookie)
                .header("DS", ds)
                .header("Content-Type", "application/json")
                .body(body_str.clone());
            for (k, v) in extra_headers {
                rb = rb.header(*k, *v);
            }
            if let Some(challenge) = challenge {
                rb = rb.header("x-rpc-challenge", challenge);
            }
            let resp = rb.send()?;
            Ok(resp.json()?)
        })?;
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
        if matches!(action, SignInAction::Sign) && Self::retcode_of(&json) == 0 {
            let data = json.get("data").cloned().unwrap_or(Value::Null);
            let gt = data
                .get("gt")
                .and_then(Value::as_str)
                .unwrap_or("")
                .trim()
                .to_string();
            let challenge = data
                .get("challenge")
                .and_then(Value::as_str)
                .unwrap_or("")
                .trim()
                .to_string();
            let risk_code = data.get("risk_code").and_then(Value::as_i64).unwrap_or(0);
            let success = data.get("success").and_then(Value::as_i64).unwrap_or(0);
            if !gt.is_empty() && !challenge.is_empty() {
                let verified =
                    crate::geetest::with_verify_lock(|| self.solve_geetest(&gt, &challenge))
                        .map_err(|e| AppError::Api {
                            code: risk_code as i32,
                            msg: format!(
                                "触发米游社 Geetest 安全验证，自动验证未完成：{e}；请稍后重试"
                            ),
                        })?;
                let json = self.send_signin_sign_with_challenge(
                    client,
                    &url,
                    salt,
                    act_id,
                    &verified.challenge,
                    &verified.validate,
                )?;
                if Self::retcode_of(&json) == 0 {
                    crate::geetest::mark_verified(&crate::geetest::account_key(&self.cookie));
                }
                return Self::finish_signin_json(json);
            }
            if risk_code != 0 || (success != 0 && success != 1) {
                return Err(AppError::Api {
                    code: risk_code as i32,
                    msg: format!(
                        "触发米游社 Geetest 安全验证（RiskCode {risk_code}）：请在浏览器登录米游社完成一次手动签到或人机验证后再试"
                    ),
                });
            }
        }
        Self::finish_signin_json(json)
    }

    fn finish_signin_json(json: Value) -> AppResult<Value> {
        let retcode = Self::retcode_of(&json);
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

    /// 签到 Geetest 重试：与原版 `SignInClient` 一致，携带 `x-rpc-challenge` /
    /// `x-rpc-validate` / `x-rpc-seccode` 三个头并重新生成 Gen1 DS。
    fn send_signin_sign_with_challenge(
        &self,
        client: &reqwest::blocking::Client,
        url: &str,
        salt: &str,
        act_id: &str,
        challenge: &str,
        validate: &str,
    ) -> AppResult<Value> {
        let body = serde_json::json!({
            "act_id": act_id,
            "region": self.region(),
            "uid": self.uid,
        });
        let body_str = serde_json::to_string(&body)?;
        let t = Utc::now().timestamp();
        let r = random_ds_r_chars();
        let ds = compute_ds_v1(salt, t, &r);
        let cookie_header = extract_cookie_tokens(&self.cookie);
        let resp = client
            .request(reqwest::Method::POST, url)
            .header(
                "User-Agent",
                format!("Mozilla/5.0 (Windows NT 10.0; Win64; x64) miHoYoBBS/{CN_VERSION}"),
            )
            .header("x-rpc-app_version", CN_VERSION)
            .header("x-rpc-client_type", "5")
            .header("x-rpc-device_id", &self.device_id)
            .header("x-rpc-signgame", "hk4e")
            .header("Referer", "https://webstatic.mihoyo.com")
            .header("Cookie", cookie_header)
            .header("DS", ds)
            .header("Content-Type", "application/json")
            .header("x-rpc-challenge", challenge)
            .header("x-rpc-validate", validate)
            .header("x-rpc-seccode", format!("{validate}|jordan"))
            .body(body_str)
            .send()?;
        Ok(resp.json()?)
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
                let (device_id, device_fp) =
                    resolve_device_pair(&self.device_id, &self.device_fp, url);
                let mut rb = client
                    .request(reqwest::Method::GET, url)
                    .header("Cookie", st_cookie)
                    .header("DS", ds)
                    .header(
                        "User-Agent",
                        format!("Mozilla/5.0 (Linux; Android 13) Mobile miHoYoBBS/{CN_VERSION}"),
                    )
                    .header("Accept", "application/json")
                    .header("x-rpc-app_version", CN_VERSION)
                    .header("x-rpc-client_type", "2")
                    .header("x-rpc-device_id", device_id)
                    .header("Referer", "https://app.mihoyo.com");
                if !device_fp.is_empty() {
                    rb = rb.header("x-rpc-device_fp", device_fp);
                }
                let resp = rb.send()?;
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
            .prepare_request(&client, reqwest::Method::GET, url, CookieType::LToken)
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
                avatar_url: ["game_head_icon", "AvatarUrl", "avatar_url"]
                    .iter()
                    .find_map(|k| {
                        r.get(*k)
                            .and_then(|v| v.as_str())
                            .map(str::trim)
                            .filter(|s| s.starts_with("http://") || s.starts_with("https://"))
                    })
                    .unwrap_or("")
                    .to_string(),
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

/// Cookie 中的 stoken 凭据：通行证 aid、mid 与 stoken。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StokenCredentials {
    pub aid: String,
    pub mid: String,
    pub stoken: String,
}

/// 解析 Cookie 中的 stoken 凭据（任一字段缺失时返回 `None`）。
pub fn stoken_credentials(cookie: &str) -> Option<StokenCredentials> {
    let map = parse_cookie_kv(cookie);
    let pick = |keys: &[&str]| -> Option<String> {
        keys.iter()
            .filter_map(|k| map.get(*k))
            .map(|v| v.trim())
            .find(|v| !v.is_empty())
            .map(str::to_string)
    };
    Some(StokenCredentials {
        aid: pick(&["stuid", "account_id_v2", "account_id", "ltuid_v2", "ltuid"])?,
        mid: pick(&["mid", "account_mid_v2", "ltmid_v2", "account_mid"])?,
        stoken: pick(&["stoken"])?,
    })
}

/// 组装 stoken 请求 Cookie：`stuid` 兼容别名，保留原串中的 `=` 填充。
pub fn build_stoken_cookie(cookie: &str) -> Option<String> {
    let c = stoken_credentials(cookie)?;
    Some(format!(
        "stuid={}; mid={}; stoken={}",
        c.aid, c.mid, c.stoken
    ))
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

/// 对应原版 `CookieType` 标志位，用于按接口需要过滤发送的 Cookie 字段，避免把 `stoken` 泄漏给战绩接口。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CookieType {
    CookieToken,
    LToken,
    SToken,
    Cookie,
    All,
}

/// 按 `CookieType` 从原始 Cookie 中白名单挑选字段拼接（对齐原版 `SetUserCookieAndFpHeader`）：
/// - `CookieToken`：`cookie_token` / `cookie_token_v2` / `account_id` / `account_id_v2` / `account_mid_v2`
/// - `LToken`：`ltoken_v2`（或 `ltoken`）/ `ltuid_v2` / `ltmid_v2`（及 v1 `ltuid` / `ltoken` / `mid`）
/// - `SToken`：`stoken` / `stuid` / `mid`
/// - `Cookie`：CookieToken + LToken 两组（国服战绩 GameRecord 接口标准用法，不含 stoken）
pub fn filter_cookie_by_type(cookie: &str, ctype: CookieType) -> String {
    const CT_KEYS: &[&str] = &[
        "cookie_token",
        "cookie_token_v2",
        "account_id",
        "account_id_v2",
        "account_mid_v2",
    ];
    const LT_KEYS: &[&str] = &[
        "ltoken_v2",
        "ltoken",
        "ltuid_v2",
        "ltmid_v2",
        "ltuid",
        "mid",
        "account_id_v2",
        "account_id",
    ];
    const ST_KEYS: &[&str] = &["stoken", "stuid", "mid"];

    let allowed: &[&str] = match ctype {
        CookieType::CookieToken => CT_KEYS,
        CookieType::LToken => LT_KEYS,
        CookieType::SToken => ST_KEYS,
        CookieType::Cookie => &[
            "cookie_token",
            "cookie_token_v2",
            "account_id",
            "account_id_v2",
            "account_mid_v2",
            "ltoken_v2",
            "ltoken",
            "ltuid_v2",
            "ltmid_v2",
            "ltuid",
            "mid",
        ],
        CookieType::All => return cookie.trim().to_string(),
    };

    let mut parts = Vec::new();
    for kv in cookie.split([';', '\r', '\n']) {
        let kv = kv.trim();
        if let Some((k, v)) = kv.split_once('=') {
            let k = k.trim();
            let v = v.trim();
            if allowed.contains(&k) && !v.is_empty() {
                parts.push(format!("{k}={v}"));
            }
        }
    }
    parts.join("; ")
}

/// 从用户 Cookie 字符串中提取官方网页/App 自带的设备指纹（`DEVICEFP`），对齐原版 `InputCookie`。
pub fn extract_cookie_device_fp(cookie: &str) -> Option<String> {
    let kv = parse_cookie_kv(cookie);
    for key in ["DEVICEFP", "device_fp"] {
        if let Some(v) = kv.get(key).map(|s| s.trim()).filter(|s| !s.is_empty()) {
            return Some(v.to_string());
        }
    }
    None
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
    /// 角色名片头像 URL（来自 `roleBasicInfo` 的 `AvatarUrl` 或绑定接口的 `game_head_icon`）。
    #[serde(default)]
    pub avatar_url: String,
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

fn new_uuid_v4() -> String {
    let mut b = rand::thread_rng().gen::<[u8; 16]>();
    b[6] = (b[6] & 0x0f) | 0x40;
    b[8] = (b[8] & 0x3f) | 0x80;
    let hex: String = b.iter().map(|x| format!("{x:02x}")).collect();
    format!(
        "{}-{}-{}-{}-{}",
        &hex[0..8],
        &hex[8..12],
        &hex[12..16],
        &hex[16..20],
        &hex[20..32]
    )
}

pub fn new_ephemeral_device_id() -> String {
    new_uuid_v4()
}

fn device_identity_path() -> std::path::PathBuf {
    crate::storage::default_data_dir().join("device_identity.json")
}

fn device_fp_cache_path() -> std::path::PathBuf {
    crate::storage::default_data_dir().join("device_fp.json")
}

fn is_valid_device_uuid(s: &str) -> bool {
    s.len() == 36 && s.chars().all(|c| c.is_ascii_hexdigit() || c == '-')
}

fn is_valid_android_id(s: &str) -> bool {
    s.len() == 16 && s.chars().all(|c| c.is_ascii_hexdigit())
}

/// 持久化的本机设备身份 `(device_id(UUID), android_id(16位hex))`，首次生成后落盘复用。
pub fn persistent_device_identity() -> (String, String) {
    let path = device_identity_path();
    if let Ok(raw) = std::fs::read_to_string(&path) {
        if let Ok(v) = serde_json::from_str::<Value>(&raw) {
            let did = v.get("device_id").and_then(|x| x.as_str()).unwrap_or("");
            let aid = v.get("android_id").and_then(|x| x.as_str()).unwrap_or("");
            if is_valid_device_uuid(did) && is_valid_android_id(aid) {
                return (did.to_string(), aid.to_string());
            }
        }
    }
    let did = new_uuid_v4();
    let aid = format!("{:016X}", rand::thread_rng().gen::<u64>());
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let _ = std::fs::write(
        &path,
        serde_json::json!({ "device_id": did, "android_id": aid }).to_string(),
    );
    (did, aid)
}

/// 读取已持久化的 `device_id`（只读，不落盘）；不存在时返回 None。
pub fn stored_device_id() -> Option<String> {
    let raw = std::fs::read_to_string(device_identity_path()).ok()?;
    let v: Value = serde_json::from_str(&raw).ok()?;
    let did = v.get("device_id").and_then(|x| x.as_str()).unwrap_or("");
    if is_valid_device_uuid(did) {
        Some(did.to_string())
    } else {
        None
    }
}

pub fn persistent_device_id() -> String {
    persistent_device_identity().0
}

fn load_cached_device_fp_for(device_id: &str) -> String {
    let Ok(raw) = std::fs::read_to_string(device_fp_cache_path()) else {
        return String::new();
    };
    let Ok(v) = serde_json::from_str::<Value>(&raw) else {
        return String::new();
    };
    let cached_did = v.get("device_id").and_then(|x| x.as_str()).unwrap_or("");
    let fetched_at = v.get("fetched_at").and_then(|x| x.as_i64()).unwrap_or(0);
    let fp = v.get("device_fp").and_then(|x| x.as_str()).unwrap_or("");
    let now = Utc::now().timestamp();
    // 指纹与申请时的设备 ID 绑定，有效期 7 天（对齐原版 FingerprintLastUpdateTime）
    if !fp.is_empty()
        && cached_did == device_id
        && now >= fetched_at
        && now - fetched_at < 7 * 86_400
    {
        fp.to_string()
    } else {
        String::new()
    }
}

fn save_cached_device_fp(device_id: &str, fp: &str) {
    let path = device_fp_cache_path();
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let body = serde_json::json!({
        "device_id": device_id,
        "device_fp": fp,
        "fetched_at": Utc::now().timestamp(),
    });
    let _ = std::fs::write(path, body.to_string());
}

/// 请求 `public-data-api.mihoyo.com/device-fp/api/getFp` 获取设备指纹。
pub fn request_device_fp(device_id: &str, android_id: &str) -> AppResult<String> {
    request_device_fp_at(
        "https://public-data-api.mihoyo.com/device-fp/api/getFp",
        device_id,
        android_id,
    )
}

pub fn request_device_fp_at(
    endpoint: &str,
    device_id: &str,
    android_id: &str,
) -> AppResult<String> {
    let now_ms = Utc::now().timestamp_millis();
    let oaid = format!("{:016x}", rand::thread_rng().gen::<u64>());
    let vaid = format!("{:016x}", rand::thread_rng().gen::<u64>());
    let aaid = new_uuid_v4();
    let mut ext = std::collections::BTreeMap::new();
    macro_rules! kv {
        ($k:expr, $v:expr) => {
            ext.insert($k.to_string(), serde_json::json!($v));
        };
    }
    kv!("androidId", android_id);
    kv!("serialNumber", "unknown");
    kv!("board", "alioth");
    kv!("brand", "Xiaomi");
    kv!("hardware", "qcom");
    kv!("cpuType", "arm64-v8a");
    kv!("deviceType", "alioth");
    kv!("display", "M2012K11AC_14.0.9.0.SKHCNXM");
    kv!("hostname", "c5-miui-ota-bd102.bj");
    kv!("manufacturer", "Xiaomi");
    kv!("productName", "alioth");
    kv!("model", "M2012K11AC");
    kv!(
        "deviceInfo",
        format!("Xiaomi/alioth/alioth:13/RKQ1.211001.001/{now_ms}:user/release-keys")
    );
    kv!("sdkVersion", "33");
    kv!("osVersion", "13");
    kv!("devId", "REL");
    kv!("buildTags", "release-keys");
    kv!("buildType", "user");
    kv!("buildUser", "builder");
    kv!("buildTime", "1688455751000");
    kv!("screenSize", "1080x2400");
    kv!("romCapacity", "256");
    kv!("ramCapacity", "7639");
    kv!("appMemory", "512");
    kv!("isTablet", 0);
    kv!("simState", 5);
    kv!("ui_mode", "UI_MODE_TYPE_NORMAL");
    kv!("sdCapacity", 251465);
    kv!("hasKeyboard", 0);
    kv!("appInstallTimeDiff", now_ms - 90 * 86_400_000i64);
    kv!("appUpdateTimeDiff", now_ms - 20 * 86_400_000i64);
    kv!("deviceName", "M2012K11AC");
    kv!("oaid", oaid);
    kv!("vaid", vaid);
    kv!("aaid", aaid);
    kv!("vendor", "China Mobile");
    kv!("packageName", "com.mihoyo.hyperion");
    kv!("packageVersion", CN_VERSION);
    kv!("networkType", "WiFi");
    kv!("romRemain", "128");
    kv!("ramRemain", "3245");
    kv!("accelerometer", "0.125x0.031x9.807");
    kv!("magnetometer", "21.31x-12.08x39.42");
    kv!("gyroscope", "0.012x-0.021x0.008");
    kv!("sdRemain", 132800);
    kv!("ringMode", 2);
    kv!("isAirMode", 0);
    kv!("batteryStatus", 78);
    kv!("chargeStatus", 0);
    kv!("isRoot", 0);
    kv!("debugStatus", 0);
    kv!("proxyStatus", 0);
    kv!("emulatorStatus", 0);
    kv!("isMockLocation", 0);
    let ext_fields = Value::Object(ext.into_iter().collect());
    let init_fp = format!(
        "{:013x}",
        rand::thread_rng().gen::<u64>() & 0x1F_FFFF_FFFF_FFFF
    );
    let body = serde_json::json!({
        "device_id": android_id,
        "seed_id": new_uuid_v4(),
        "seed_time": now_ms.to_string(),
        "platform": "2",
        "device_fp": init_fp,
        "app_name": "bbs_cn",
        "bbs_device_id": device_id,
        "ext_fields": ext_fields.to_string(),
    });

    let client = reqwest::blocking::Client::builder()
        .timeout(Duration::from_secs(10))
        .build()?;
    let resp: Value = client
        .post(endpoint)
        .header("Content-Type", "application/json")
        .header("User-Agent", "okhttp/3.12.1")
        .body(body.to_string())
        .send()?
        .json()?;
    let code = resp.get("code").and_then(|v| v.as_i64()).unwrap_or(-1);
    let retcode = resp.get("retcode").and_then(|v| v.as_i64()).unwrap_or(0);
    let fp = resp
        .get("data")
        .and_then(|d| d.get("device_fp"))
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .trim()
        .to_string();
    if (code != 200 && retcode != 0) || fp.is_empty() {
        return Err(AppError::Parse(format!(
            "获取设备指纹失败（code={code}）：{}",
            resp.get("message")
                .or_else(|| resp.get("msg"))
                .and_then(|v| v.as_str())
                .unwrap_or("未知错误")
        )));
    }
    Ok(fp)
}

static FP_MINT_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

fn is_loopback_url(url: &str) -> bool {
    url::Url::parse(url)
        .ok()
        .and_then(|u| {
            u.host_str().map(|h| {
                h.eq_ignore_ascii_case("localhost")
                    || h == "127.0.0.1"
                    || h == "::1"
                    || h == "[::1]"
            })
        })
        .unwrap_or(false)
}

/// 为请求准备配对的 `(x-rpc-device_id, device_fp)`：
/// - 本地回环地址（模拟测试服务器）原样使用调用方传入值，不读写磁盘；
/// - 真实米游社服务器使用本机持久化的 `device_id` 配对 7 天内有效的指纹缓存；缓存缺失时在互斥锁内申请并落盘。
pub fn resolve_device_pair(
    explicit_did: &str,
    explicit_fp: &str,
    target_url: &str,
) -> (String, String) {
    if is_loopback_url(target_url) {
        return (explicit_did.to_string(), explicit_fp.to_string());
    }
    // 显式指定或 Cookie 自带的指纹（优先级最高，且与 cookie 中的设备指纹匹配）直接采用
    if !explicit_fp.is_empty() {
        let did = stored_device_id().unwrap_or_else(|| explicit_did.to_string());
        let did = if did.is_empty() { new_uuid_v4() } else { did };
        return (did, explicit_fp.to_string());
    }
    if let Some(stored) = stored_device_id() {
        let cached = load_cached_device_fp_for(&stored);
        if !cached.is_empty() {
            return (stored, cached);
        }
    }
    let _guard = FP_MINT_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let (did, aid) = persistent_device_identity();
    let cached = load_cached_device_fp_for(&did);
    if !cached.is_empty() {
        return (did, cached);
    }
    match request_device_fp(&did, &aid) {
        Ok(fp) => {
            save_cached_device_fp(&did, &fp);
            (did, fp)
        }
        Err(_) if !explicit_fp.is_empty() => (explicit_did.to_string(), explicit_fp.to_string()),
        Err(_) => (did, String::new()),
    }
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

    #[test]
    fn card_verification_paths_follow_upstream_mapping() {
        let base = "https://api-takumi-record.mihoyo.com/game_record/app/genshin/api";
        assert_eq!(
            HoyolabAccount::card_challenge_path_for_url(&format!(
                "{base}/character/list?role_id=1"
            )),
            format!("{base}/character/list")
        );
        assert_eq!(
            HoyolabAccount::card_challenge_path_for_url(&format!("{base}/character/detail")),
            format!("{base}/character/list"),
            "角色详情与上游一致复用角色列表挑战路径"
        );
        assert_eq!(
            HoyolabAccount::card_challenge_path_for_url(&format!("{base}/act_calendar")),
            format!("{base}/hard_challenge"),
            "活动日历与上游一致复用幽境危战挑战路径"
        );
        assert_eq!(
            HoyolabAccount::card_challenge_path_for_url(&format!("{base}/dailyNote?role_id=1")),
            format!("{base}/dailyNote")
        );
        assert_eq!(
            HoyolabAccount::card_base_for_url(&format!("{base}/index")),
            Some("https://api-takumi-record.mihoyo.com".to_string())
        );
        assert_eq!(
            HoyolabAccount::card_base_for_url("http://127.0.0.1:1234/dailyNote"),
            Some("http://127.0.0.1:1234".to_string())
        );
        assert_eq!(
            HoyolabAccount::card_base_for_url(
                "https://hk4e-api.mihoyo.com/event/ys_ledger/monthInfo"
            ),
            None
        );
    }
}
