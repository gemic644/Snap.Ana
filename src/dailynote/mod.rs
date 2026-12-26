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
                e.remaining_time <= elapsed
                    || e.status.contains("Finished")
                    || e.status.contains("完成")
            })
            .count() as i32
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

    pub fn transformer_label(&self) -> String {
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
    device_id: String,
}

impl DailyNoteClient {
    pub fn new() -> AppResult<Self> {
        let device_id = format!("{:032x}", rand::thread_rng().gen::<u128>());
        let client = reqwest::blocking::Client::builder()
            .timeout(Duration::from_secs(20))
            .build()?;
        Ok(Self { client, device_id })
    }

    pub fn fetch(&self, uid: &str, cookie: &str) -> AppResult<DailyNote> {
        self.fetch_from(uid, cookie, CN_ENDPOINT, OS_ENDPOINT)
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
        let t = Utc::now().timestamp();
        let r = random_ds_r();
        let ds = compute_ds_v2(salt, t, &r, "", &query);
        let url = format!("{endpoint}?{query}");

        let mut req = self
            .client
            .get(&url)
            .header("DS", ds)
            .header("Cookie", cookie.trim())
            .header("User-Agent", ua)
            .header("x-rpc-app_version", version)
            .header("x-rpc-client_type", "5")
            .header("x-rpc-device_id", &self.device_id)
            .header("x-rpc-language", "zh-cn");
        if !oversea {
            req = req
                .header("Referer", "https://webstatic.mihoyo.com")
                .header("x-rpc-tool_verison", "v5.0.1-ys");
        }

        let resp = req.send()?;
        let status = resp.status();
        let json: Value = resp.json().map_err(|e| {
            AppError::Network(format!("服务器返回了非 JSON 内容（HTTP {status}）：{e}"))
        })?;
        let retcode = json.get("retcode").and_then(value_to_i64).unwrap_or(-999) as i32;
        let message = json
            .get("message")
            .and_then(|m| m.as_str())
            .unwrap_or("")
            .to_string();
        if retcode != 0 {
            let hint = match retcode {
                1034 => "触发安全验证（Geetest），请在浏览器登录米游社过一下验证码或稍后重试",
                -100 => "Cookie 无效或未登录，请重新获取完整 Cookie（需含 cookie_token_v2 / account_mid_v2）",
                10001 | 10103 => "账号未绑定该 UID 角色，请确认 UID 与 Cookie 属于同一账号",
                _ => "查询失败",
            };
            return Err(AppError::Api {
                code: retcode,
                msg: format!("{message}（{hint}）"),
            });
        }
        parse_daily_note(&json["data"], uid)
    }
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
    })
}
