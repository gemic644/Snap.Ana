use std::time::Duration;

use chrono::{DateTime, Utc};
use md5::{Digest, Md5};
use rand::Rng;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::error::{AppError, AppResult};
use crate::gacha::client::value_to_i64;
use crate::models::{is_oversea_uid, server_region};

const CN_VERSION: &str = "2.119.0";
const OS_VERSION: &str = "4.20.0";
const CN_SALT_X4: &str = "xV8v4Qu54lUKrEYFZkJhB8cuOh9Asafs";
const OS_SALT_X4: &str = "h4c1d6ywfq5bsbnbhm1bzq7bxzzv6srt";
const CN_ENDPOINT: &str =
    "https://api-takumi-record.mihoyo.com/game_record/app/genshin/api/dailyNote";
const OS_ENDPOINT: &str = "https://bbs-api-os.hoyolab.com/game_record/app/genshin/api/dailyNote";
const CN_WIDGET_ENDPOINT: &str =
    "https://api-takumi-record.mihoyo.com/game_record/app/genshin/aapi/widget/v2";
const OS_WIDGET_ENDPOINT: &str = "https://bbs-api-os.hoyolab.com/game_record/genshin/api/dailyNote";
const CN_SALT_X6: &str = "t0qEgfub6cvueAPgR5m9aQWWVciEer7v";

/// DS v2 签名：
/// 1. query 先 URL decode，再按字典序排序后用 `&` 连接（b 为空字符串）；
/// 2. `salt={salt}&t={t}&r={r}&b={b}&q={q}` 做 MD5 小写 hex；
/// 3. 输出 `{t},{r},{hash}`。
pub fn compute_ds_v2(salt: &str, t: i64, r: &str, body: &str, raw_query: &str) -> String {
    let decoded = percent_encoding::percent_decode_str(raw_query)
        .decode_utf8_lossy()
        .into_owned();
    let mut parts: Vec<&str> = decoded.split('&').filter(|s| !s.is_empty()).collect();
    parts.sort_unstable();
    let q = parts.join("&");
    let content = format!("salt={salt}&t={t}&r={r}&b={body}&q={q}");
    let mut hasher = Md5::new();
    hasher.update(content.as_bytes());
    let hash = format!("{:x}", hasher.finalize());
    format!("{t},{r},{hash}")
}

pub fn random_ds_r() -> String {
    const CHARS: &[u8] = b"abcdefghijklmnopqrstuvwxyz0123456789";
    let mut rng = rand::thread_rng();
    (0..6)
        .map(|_| CHARS[rng.gen_range(0..CHARS.len())] as char)
        .collect()
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ExpeditionInfo {
    pub status: String,
    pub remaining_time: i64,
}

impl Default for ExpeditionInfo {
    fn default() -> Self {
        Self {
            status: String::new(),
            remaining_time: 0,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TransformerInfo {
    /// 玩家是否已解锁参量质变仪（对应 API `transformer.obtained`）。
    #[serde(default = "default_true")]
    pub obtained: bool,
    pub reached: bool,
    pub recovery_seconds: i64,
    pub obtain_num: i32,
}

fn default_true() -> bool {
    true
}

impl Default for TransformerInfo {
    fn default() -> Self {
        Self {
            obtained: true,
            reached: true,
            recovery_seconds: 0,
            obtain_num: 0,
        }
    }
}

/// 实时便笺快照，时间推进时可通过 `resin_now()` 等实时推算，无需反复请求服务器。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DailyNote {
    pub uid: String,
    pub fetched_at: DateTime<Utc>,
    pub current_resin: i32,
    pub max_resin: i32,
    pub resin_recovery_seconds: i64,
    pub current_home_coin: i32,
    pub max_home_coin: i32,
    pub home_coin_recovery_seconds: i64,
    pub finished_task_num: i32,
    pub total_task_num: i32,
    pub extra_task_reward_received: bool,
    pub current_expedition_num: i32,
    pub max_expedition_num: i32,
    pub remain_resin_discount: i32,
    pub resin_discount_limit: i32,
    pub transformer: TransformerInfo,
    pub expeditions: Vec<ExpeditionInfo>,
    pub is_demo: bool,
    /// `true` 表示数据来自小组件备用接口（`widget/v2`），不含质变仪、周本树脂减半和派遣剩余秒数。
    #[serde(default)]
    pub partial: bool,
}

impl DailyNote {
    /// 原粹树脂每 8 分钟恢复 1 点。
    pub fn resin_now(&self) -> i32 {
        if self.current_resin >= self.max_resin || self.max_resin <= 0 {
            return self.current_resin;
        }
        let elapsed = (Utc::now() - self.fetched_at).num_seconds().max(0);
        let gained = elapsed / 480;
        (self.current_resin as i64 + gained).min(self.max_resin as i64) as i32
    }

    pub fn resin_remaining_seconds(&self) -> i64 {
        if self.max_resin <= 0 {
            return 0;
        }
        let missing = (self.max_resin - self.resin_now()).max(0) as i64;
        if missing == 0 {
            return 0;
        }
        // 已流逝的当前点恢复进度
        let elapsed_into_point = (Utc::now() - self.fetched_at).num_seconds().max(0) % 480;
        missing * 480 - elapsed_into_point
    }

    pub fn resin_fraction(&self) -> f64 {
        if self.max_resin <= 0 {
            return 0.0;
        }
        (self.resin_now() as f64 / self.max_resin as f64).clamp(0.0, 1.0)
    }

    pub fn resin_full_eta_label(&self) -> String {
        let rem = self.resin_remaining_seconds();
        if rem <= 0 {
            return "已回满".to_string();
        }
        format_duration(rem) + "后回满"
    }

    pub fn home_coin_now(&self) -> i32 {
        if self.max_home_coin <= 0 || self.current_home_coin >= self.max_home_coin {
            return self.current_home_coin;
        }
        let elapsed_minutes = (Utc::now() - self.fetched_at).num_minutes().max(0);
        (self.current_home_coin as i64 + elapsed_minutes).min(self.max_home_coin as i64) as i32
    }

    pub fn expeditions_done_count(&self) -> i32 {
        let elapsed = (Utc::now() - self.fetched_at).num_seconds().max(0);
        self.expeditions
            .iter()
            .filter(|e| {
                e.status.contains("Finished")
                    || e.status.contains("完成")
                    || (!self.partial && e.remaining_time <= elapsed)
            })
            .count() as i32
    }

    pub fn transformer_label(&self) -> String {
        if self.partial {
            return "小组件数据不含此项".to_string();
        }
        if !self.transformer.obtained {
            return "尚未获得".to_string();
        }
        if self.transformer.reached {
            return "可使用".to_string();
        }
        format!(
            "冷却 {}",
            format_duration(self.transformer.recovery_seconds)
        )
    }

    pub fn task_status_label(&self) -> &'static str {
        if self.extra_task_reward_received {
            "额外奖励已领取"
        } else if self.finished_task_num >= self.total_task_num && self.total_task_num > 0 {
            "委托完成 · 待领奖励"
        } else {
            "委托进行中"
        }
    }
}

pub fn format_duration(seconds: i64) -> String {
    let s = seconds.max(0);
    let h = s / 3600;
    let m = (s % 3600) / 60;
    let sec = s % 60;
    if h > 0 {
        format!("{h}小时{m:02}分")
    } else if m > 0 {
        format!("{m}分{sec:02}秒")
    } else {
        format!("{sec}秒")
    }
}

pub struct DailyNoteClient {
    client: reqwest::blocking::Client,
    geetest_custom_url: Option<String>,
    geetest_solver: Option<std::sync::Arc<dyn crate::geetest::GeetestSolver>>,
}

impl DailyNoteClient {
    pub fn new() -> AppResult<Self> {
        let client = reqwest::blocking::Client::builder()
            .timeout(Duration::from_secs(20))
            .build()?;
        Ok(Self {
            client,
            geetest_custom_url: None,
            geetest_solver: None,
        })
    }

    /// 指定“无感验证”接口 URL 模板（覆盖全局设置，便于测试或单次请求定制）。
    pub fn with_geetest_custom_url(mut self, url: impl Into<String>) -> Self {
        self.geetest_custom_url = Some(url.into().trim().to_string());
        self
    }

    /// 注入自定义 Geetest 求解器（测试用，避免真正打开浏览器）。
    pub fn with_geetest_solver(
        mut self,
        solver: std::sync::Arc<dyn crate::geetest::GeetestSolver>,
    ) -> Self {
        self.geetest_solver = Some(solver);
        self
    }

    pub fn fetch(&self, uid: &str, cookie: &str) -> AppResult<DailyNote> {
        self.fetch_with_widget_fallback(
            uid,
            cookie,
            CN_ENDPOINT,
            OS_ENDPOINT,
            CN_WIDGET_ENDPOINT,
            OS_WIDGET_ENDPOINT,
        )
    }

    /// 实时便笺主接口失败且属于风控类错误（5003 / 1034）时，回退到小组件通道：
    /// - 国服：`aapi/widget/v2?game_id=2`，`client_type=2` + Gen2 `X6` 盐 + `stoken`（原版 `CardClient.GetWidgetDataAsync` 路线）；
    /// - 海外服：`bbs-api-os.hoyolab.com/game_record/genshin/api/dailyNote` 镜像端点，`client_type=2`。
    /// Cookie 无效（-100/-111/10001 等）不触发回退，避免掩盖真实登录问题。
    pub fn fetch_with_widget_fallback(
        &self,
        uid: &str,
        cookie: &str,
        cn_endpoint: &str,
        os_endpoint: &str,
        cn_widget_endpoint: &str,
        os_widget_endpoint: &str,
    ) -> AppResult<DailyNote> {
        match self.fetch_from(uid, cookie, cn_endpoint, os_endpoint) {
            Ok(note) => Ok(note),
            Err(e) => {
                if !is_risk_or_captcha(&e) {
                    return Err(e);
                }
                match self.fetch_widget_fallback(
                    uid,
                    cookie,
                    cn_widget_endpoint,
                    os_widget_endpoint,
                ) {
                    Ok(note) => Ok(note),
                    Err(_) => Err(e),
                }
            }
        }
    }

    fn fetch_widget_fallback(
        &self,
        uid: &str,
        cookie: &str,
        cn_widget_endpoint: &str,
        os_widget_endpoint: &str,
    ) -> AppResult<DailyNote> {
        let uid = uid.trim();
        let region = server_region(uid)
            .ok_or_else(|| AppError::InvalidInput("无法根据 UID 判断服务器区域".into()))?;
        let oversea = is_oversea_uid(uid);
        let kv = crate::hoyolab::parse_cookie_kv(cookie);

        if oversea {
            let lt = kv
                .get("ltoken_v2")
                .or_else(|| kv.get("ltoken"))
                .cloned()
                .unwrap_or_default();
            let ltuid = kv
                .get("ltuid_v2")
                .or_else(|| kv.get("ltuid"))
                .or_else(|| kv.get("account_id_v2"))
                .cloned()
                .unwrap_or_default();
            let ltmid = kv
                .get("ltmid_v2")
                .or_else(|| kv.get("mid"))
                .cloned()
                .unwrap_or_default();
            let os_cookie = format!(
                "ltuid_v2={ltuid}; account_id_v2={ltuid}; ltoken_v2={lt}; ltmid_v2={ltmid}"
            );
            let query = format!("role_id={uid}&server={region}");
            let url = format!("{os_widget_endpoint}?{query}");
            let t = Utc::now().timestamp();
            let r = random_ds_r();
            let ds = compute_ds_v2(OS_SALT_X4, t, &r, "", &query);
            let (device_id, device_fp) = crate::hoyolab::resolve_device_pair("", "", &url);
            let mut req = self
                .client
                .get(&url)
                .header("DS", ds)
                .header("Cookie", os_cookie)
                .header(
                    "User-Agent",
                    format!("Mozilla/5.0 (Linux; Android 13) Mobile miHoYoBBSOversea/{OS_VERSION}"),
                )
                .header("x-rpc-app_version", OS_VERSION)
                .header("x-rpc-client_type", "2")
                .header("x-rpc-device_id", &device_id)
                .header("Origin", "https://act.hoyolab.com")
                .header("Referer", "https://act.hoyolab.com/");
            if !device_fp.is_empty() {
                req = req.header("x-rpc-device_fp", &device_fp);
            }
            return Self::parse_note_response(req.send()?, uid, true);
        }

        let stoken = kv.get("stoken").map(|s| s.trim()).unwrap_or("");
        if stoken.is_empty() {
            return Err(AppError::InvalidInput(
                "备用小组件便笺接口需要 Cookie 包含 stoken".into(),
            ));
        }
        let stuid = kv
            .get("stuid")
            .or_else(|| kv.get("account_id_v2"))
            .or_else(|| kv.get("account_id"))
            .map(|s| s.trim())
            .unwrap_or("");
        let mid = kv
            .get("mid")
            .or_else(|| kv.get("account_mid_v2"))
            .map(|s| s.trim())
            .unwrap_or("");
        let st_cookie = format!("stuid={stuid}; mid={mid}; stoken={stoken}");

        let query = "game_id=2";
        let url = format!("{cn_widget_endpoint}?{query}");
        let t = Utc::now().timestamp();
        let r = random_ds_r();
        let ds = compute_ds_v2(CN_SALT_X6, t, &r, "", query);
        let (device_id, device_fp) = crate::hoyolab::resolve_device_pair("", "", &url);
        let mut req = self
            .client
            .get(&url)
            .header("DS", ds)
            .header("Cookie", st_cookie)
            .header(
                "User-Agent",
                format!("Mozilla/5.0 (Linux; Android 13) Mobile miHoYoBBS/{CN_VERSION}"),
            )
            .header("x-rpc-app_version", CN_VERSION)
            .header("x-rpc-client_type", "2")
            .header("x-rpc-device_id", &device_id)
            .header("Referer", "https://app.mihoyo.com/");
        if !device_fp.is_empty() {
            req = req.header("x-rpc-device_fp", &device_fp);
        }
        Self::parse_note_response(req.send()?, uid, true)
    }

    /// 与 `fetch` 相同的请求头与 DS v2 签名逻辑，可指定自定义端点（供本地模拟服务器测试真实 HTTP 契约）。
    pub fn fetch_from(
        &self,
        uid: &str,
        cookie: &str,
        cn_endpoint: &str,
        os_endpoint: &str,
    ) -> AppResult<DailyNote> {
        let uid = uid.trim();
        if !(8..=10).contains(&uid.len()) || !uid.chars().all(|c| c.is_ascii_digit()) {
            return Err(AppError::InvalidInput(
                "UID 格式无效（应为 8~10 位数字）".into(),
            ));
        }
        if cookie.trim().is_empty() {
            return Err(AppError::InvalidInput(
                "请先填入米游社 Cookie（至少包含 account_id 与 cookie_token）".into(),
            ));
        }
        let region = server_region(uid)
            .ok_or_else(|| AppError::InvalidInput("无法根据 UID 判断服务器区域".into()))?;
        let oversea = is_oversea_uid(uid);
        let (endpoint, salt, version, ua) = if oversea {
            (
                os_endpoint,
                OS_SALT_X4,
                OS_VERSION,
                format!("Mozilla/5.0 (Windows NT 10.0; Win64; x64) miHoYoBBSOversea/{OS_VERSION}"),
            )
        } else {
            (
                cn_endpoint,
                CN_SALT_X4,
                CN_VERSION,
                format!("Mozilla/5.0 (Windows NT 10.0; Win64; x64) miHoYoBBS/{CN_VERSION}"),
            )
        };
        let query = format!("role_id={uid}&server={region}");
        let url = format!("{endpoint}?{query}");
        let fallback_did = crate::hoyolab::new_ephemeral_device_id();
        let cookie_fp = crate::hoyolab::extract_cookie_device_fp(cookie).unwrap_or_default();
        let (device_id, device_fp) =
            crate::hoyolab::resolve_device_pair(&fallback_did, &cookie_fp, &url);
        let cookie_filtered =
            crate::hoyolab::filter_cookie_by_type(cookie, crate::hoyolab::CookieType::Cookie);
        let cookie_header = if cookie_filtered.is_empty() {
            cookie.trim()
        } else {
            cookie_filtered.as_str()
        };

        // 1034 时沿用 GameRecord 的 createVerification → Geetest → verifyVerification 流程，
        // 拿到 x-rpc-challenge 后重新签 DS 并重试一次本请求。
        let mut acc = crate::hoyolab::HoyolabAccount::new(uid, cookie)?;
        if let Some(solver) = &self.geetest_solver {
            acc = acc.with_geetest_solver(std::sync::Arc::clone(solver));
        }
        if let Some(custom_url) = &self.geetest_custom_url {
            acc = acc.with_geetest_custom_url(custom_url.clone());
        }
        let json = acc.send_game_record_with_1034_retry(&self.client, &url, |challenge| {
            Self::send_note_json(
                &self.client,
                &url,
                &query,
                salt,
                cookie_header,
                &ua,
                version,
                &device_id,
                &device_fp,
                oversea,
                challenge,
            )
        })?;
        Self::parse_note_json(json, uid, false)
    }

    #[allow(clippy::too_many_arguments)]
    fn send_note_json(
        client: &reqwest::blocking::Client,
        url: &str,
        query: &str,
        salt: &str,
        cookie_header: &str,
        ua: &str,
        version: &str,
        device_id: &str,
        device_fp: &str,
        oversea: bool,
        challenge: Option<&str>,
    ) -> AppResult<Value> {
        let t = Utc::now().timestamp();
        let r = random_ds_r();
        let ds = compute_ds_v2(salt, t, &r, "", query);
        let mut req = client
            .get(url)
            .header("DS", ds)
            .header("Cookie", cookie_header)
            .header("User-Agent", ua)
            .header("x-rpc-app_version", version)
            .header("x-rpc-client_type", "5")
            .header("x-rpc-device_id", device_id)
            .header("x-rpc-language", "zh-cn");
        if !device_fp.is_empty() {
            req = req.header("x-rpc-device_fp", device_fp);
        }
        if !oversea {
            req = req
                .header("Referer", "https://webstatic.mihoyo.com")
                .header("x-rpc-tool_verison", "v5.0.1-ys");
        }
        if let Some(challenge) = challenge {
            req = req.header("x-rpc-challenge", challenge);
        }
        let resp = req.send()?;
        let status = resp.status();
        resp.json().map_err(|e| {
            AppError::Network(format!("服务器返回了非 JSON 内容（HTTP {status}）：{e}"))
        })
    }

    fn parse_note_response(
        resp: reqwest::blocking::Response,
        uid: &str,
        partial: bool,
    ) -> AppResult<DailyNote> {
        let status = resp.status();
        let json: Value = resp.json().map_err(|e| {
            AppError::Network(format!("服务器返回了非 JSON 内容（HTTP {status}）：{e}"))
        })?;
        Self::parse_note_json(json, uid, partial)
    }

    fn parse_note_json(json: Value, uid: &str, partial: bool) -> AppResult<DailyNote> {
        let retcode = json.get("retcode").and_then(value_to_i64).unwrap_or(-999) as i32;
        let message = json
            .get("message")
            .and_then(|m| m.as_str())
            .unwrap_or("")
            .to_string();
        if retcode != 0 {
            let hint = match retcode {
                1034 => "触发安全验证（Geetest），请完成验证后重试；若未自动弹出验证页面，可稍后重试或检查默认浏览器设置",
                -100 => "Cookie 无效或未登录，请重新获取完整 Cookie（需含 cookie_token_v2 / account_mid_v2）",
                10001 | 10103 => "账号未绑定该 UID 角色，请确认 UID 与 Cookie 属于同一账号",
                5003 => "战绩风控限制：当前账号、设备或网络存在风险，实时便笺暂不可用；可在浏览器/App 打开米游社实时便笺完成一次验证，并建议直连网络后重试",
                _ => "查询失败",
            };
            return Err(AppError::Api {
                code: retcode,
                msg: format!("{message}（{hint}）"),
            });
        }
        let mut note = parse_daily_note(&json["data"], uid)?;
        note.partial = partial;
        Ok(note)
    }
}

fn is_risk_or_captcha(e: &AppError) -> bool {
    matches!(
        e,
        AppError::Api {
            code: 5003 | 1034,
            ..
        }
    )
}

pub fn parse_daily_note(data: &Value, uid: &str) -> AppResult<DailyNote> {
    if data.is_null() || !data.is_object() {
        return Err(AppError::Parse(
            "实时便笺接口返回空 data（请确认角色信息已公开）".into(),
        ));
    }
    let get_i32 = |k: &str| data.get(k).and_then(value_to_i64).unwrap_or(0) as i32;
    let get_i64 = |k: &str| data.get(k).and_then(value_to_i64).unwrap_or(0);

    let mut expeditions = Vec::new();
    if let Some(arr) = data.get("expeditions").and_then(|v| v.as_array()) {
        for e in arr {
            expeditions.push(ExpeditionInfo {
                status: e
                    .get("status")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .to_string(),
                remaining_time: e.get("remained_time").and_then(value_to_i64).unwrap_or(0),
            });
        }
    }

    let tr = &data["transformer"];
    let recovery_time = &tr["recovery_time"];
    let recovery_seconds = (recovery_time.get("day").and_then(value_to_i64).unwrap_or(0) * 86400)
        + (recovery_time
            .get("hour")
            .and_then(value_to_i64)
            .unwrap_or(0)
            * 3600)
        + (recovery_time
            .get("minute")
            .and_then(value_to_i64)
            .unwrap_or(0)
            * 60)
        + recovery_time
            .get("second")
            .and_then(value_to_i64)
            .unwrap_or(0);

    Ok(DailyNote {
        uid: uid.to_string(),
        fetched_at: Utc::now(),
        current_resin: get_i32("current_resin"),
        max_resin: get_i32("max_resin"),
        resin_recovery_seconds: get_i64("resin_recovery_time"),
        current_home_coin: get_i32("current_home_coin"),
        max_home_coin: get_i32("max_home_coin"),
        home_coin_recovery_seconds: get_i64("home_coin_recovery_time"),
        finished_task_num: get_i32("finished_task_num"),
        total_task_num: get_i32("total_task_num"),
        extra_task_reward_received: data
            .get("is_extra_task_reward_received")
            .and_then(|v| v.as_bool())
            .unwrap_or(false),
        current_expedition_num: get_i32("current_expedition_num"),
        max_expedition_num: get_i32("max_expedition_num"),
        remain_resin_discount: get_i32("remain_resin_discount_num"),
        resin_discount_limit: get_i32("resin_discount_num_limit"),
        transformer: TransformerInfo {
            obtained: tr
                .get("obtained")
                .and_then(|b| b.as_bool())
                .unwrap_or(false),
            reached: tr
                .get("recovery_time")
                .and_then(|r| r.get("reached"))
                .and_then(|b| b.as_bool())
                .unwrap_or(false),
            recovery_seconds,
            obtain_num: tr.get("obtain_num").and_then(value_to_i64).unwrap_or(0) as i32,
        },
        expeditions,
        is_demo: false,
        partial: false,
    })
}
