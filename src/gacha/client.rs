use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

use chrono::{DateTime, FixedOffset, TimeZone, Utc};
use rand::Rng;
use serde_json::Value;

use crate::error::{AppError, AppResult};
use crate::hoyolab::{
    build_stoken_cookie, compute_ds_v1, extract_cookie_device_fp, random_ds_r_chars,
    resolve_device_pair, HoyolabAccount, CN_LK2, CN_VERSION,
};
use crate::models::{GachaItem, Quality, QUERY_TYPES};
use crate::uigf::parse_cn_datetime;

const CN_ENDPOINT: &str = "https://public-operation-hk4e.mihoyo.com/gacha_info/api/getGachaLog";
const OS_ENDPOINT: &str =
    "https://public-operation-hk4e-sg.hoyoverse.com/gacha_info/api/getGachaLog";
const CN_GEN_AUTHKEY_ENDPOINT: &str = "https://api-takumi.mihoyo.com/binding/api/genAuthKey";
const CN_APP_REFERER: &str = "https://app.mihoyo.com";
const GACHA_AUTH_APP_ID: &str = "webview_gacha";
const PAGE_SIZE: usize = 20;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GachaQuery {
    pub endpoint: String,
    pub authkey: String,
    pub authkey_ver: String,
    pub sign_type: String,
    pub auth_appid: String,
    pub game_biz: String,
    pub lang: String,
    pub is_oversea: bool,
}

impl GachaQuery {
    /// 解析用户粘贴的完整祈愿链接或纯 query 字符串，支持 URL 编码与非 ASCII 编码字符。
    pub fn parse(input: &str) -> AppResult<Self> {
        let trimmed = input.trim();
        if trimmed.is_empty() {
            return Err(AppError::InvalidInput("祈愿链接不能为空".into()));
        }
        // 若整串被 percent-encoded（含 '=' 被编码为 %3D、'?' 被编码为 %3F），先整体解码一次再提取 query
        let fully_decoded;
        let working = if !trimmed.contains('?') && !trimmed.contains('=') {
            let dec = percent_encoding::percent_decode_str(trimmed)
                .decode_utf8_lossy()
                .into_owned();
            if dec.contains("authkey=") || dec.contains('?') {
                fully_decoded = dec;
                fully_decoded.trim()
            } else {
                trimmed
            }
        } else {
            trimmed
        };

        let raw_query_part = if let Some((_, q)) = working.split_once('?') {
            q
        } else if working.contains('=') {
            working
        } else {
            return Err(AppError::InvalidInput(
                "未找到 query 参数，请粘贴以 http 开头且包含 authkey= 的完整祈愿链接".into(),
            ));
        };
        // 去除浏览器地址栏复制时可能附带的 URL fragment（#...）
        let query_part = raw_query_part
            .split_once('#')
            .map(|(head, _)| head)
            .unwrap_or(raw_query_part);

        // 原项目从 Chromium 缓存提取的链接可能是 percent-encoded 整个字符串的形式
        let decoded = percent_encoding::percent_decode_str(query_part)
            .decode_utf8_lossy()
            .into_owned();
        let source = if decoded.contains("authkey=") && !query_part.contains("authkey=") {
            // 解码后若仍是完整 URL（含 ? 或 = 前缀），只取其 query 部分，避免把 `https://...?k` 当作参数名
            let s = decoded
                .split_once('?')
                .map(|(_, q)| q)
                .unwrap_or(decoded.as_str());
            s.split_once('#').map(|(h, _)| h).unwrap_or(s)
        } else {
            query_part
        };

        let mut authkey = None;
        let mut authkey_ver = "1".to_string();
        let mut sign_type = "2".to_string();
        let mut auth_appid = GACHA_AUTH_APP_ID.to_string();
        let mut game_biz = None;
        let mut lang = "zh-cn".to_string();
        let mut server = None;
        let mut region = None;

        for pair in source.split('&') {
            let Some((k, v)) = pair.split_once('=') else {
                continue;
            };
            let key = percent_encoding::percent_decode_str(k).decode_utf8_lossy();
            let val = percent_encoding::percent_decode_str(v)
                .decode_utf8_lossy()
                .into_owned();
            match key.as_ref() {
                "authkey" => authkey = Some(val),
                "authkey_ver" => authkey_ver = val,
                "sign_type" => sign_type = val,
                "auth_appid" => auth_appid = val,
                "game_biz" => game_biz = Some(val),
                "lang" => lang = val,
                "server" => server = Some(val),
                "region" => region = Some(val),
                _ => {}
            }
        }

        let authkey = authkey.filter(|s| !s.trim().is_empty()).ok_or_else(|| {
            AppError::InvalidInput("链接中缺少 authkey 参数，请确认打开过“历史记录”页".into())
        })?;

        let is_oversea = game_biz.as_deref() == Some("hk4e_global")
            || region.as_deref().is_some_and(|r| r.starts_with("os_"))
            || server.as_deref().is_some_and(|s| s.starts_with("os_"))
            || trimmed.contains("hoyoverse.com")
            || trimmed.contains("hsr.") && trimmed.contains("global");

        let game_biz = game_biz
            .unwrap_or_else(|| if is_oversea { "hk4e_global" } else { "hk4e_cn" }.to_string());
        let endpoint = if is_oversea { OS_ENDPOINT } else { CN_ENDPOINT }.to_string();
        let lang = if lang.trim().is_empty() {
            "zh-cn".into()
        } else {
            lang
        };

        Ok(Self {
            endpoint,
            authkey,
            authkey_ver,
            sign_type,
            auth_appid,
            game_biz,
            lang,
            is_oversea,
        })
    }

    /// 对齐原版 `GachaLogQuerySTokenProvider` + `BindingClient2.GenerateAuthenticationKeyAsync`：
    /// 使用当前账号的 stoken 调用 `binding/api/genAuthKey`（`auth_appid=webview_gacha`）
    /// 换取临时祈愿 authkey，无需用户粘贴链接。原版仅支持国服，国际服返回明确错误。
    pub fn from_stoken(acc: &HoyolabAccount) -> AppResult<Self> {
        Self::from_stoken_with_base(acc, None)
    }

    /// 与 `from_stoken` 相同，但允许测试注入本地模拟端点（避免外网请求与真实账号依赖）。
    pub fn from_stoken_with_base(
        acc: &HoyolabAccount,
        endpoint_override: Option<&str>,
    ) -> AppResult<Self> {
        if acc.is_oversea {
            return Err(AppError::InvalidInput(
                "国际服暂不支持通过账号直接获取祈愿记录，请使用游戏缓存提取或手动粘贴链接".into(),
            ));
        }
        let stoken_cookie = build_stoken_cookie(&acc.cookie).ok_or_else(|| {
            AppError::InvalidInput(
                "当前账号 Cookie 缺少 stoken，无法直接获取祈愿授权；请重新扫码登录，或使用游戏缓存 / 手动链接"
                    .into(),
            )
        })?;
        let uid: i64 = acc
            .uid
            .trim()
            .parse()
            .map_err(|_| AppError::InvalidInput(format!("UID 格式无效：{}", acc.uid)))?;
        let region = crate::models::server_region(&acc.uid).unwrap_or("cn_gf01");
        let url = endpoint_override.unwrap_or(CN_GEN_AUTHKEY_ENDPOINT);
        let body = serde_json::json!({
            "auth_appid": GACHA_AUTH_APP_ID,
            "game_biz": "hk4e_cn",
            "game_uid": uid,
            "region": region,
        });
        let body_str = serde_json::to_string(&body)?;
        let t = Utc::now().timestamp();
        let r = random_ds_r_chars();
        let ds = compute_ds_v1(CN_LK2, t, &r);

        let cookie_fp = extract_cookie_device_fp(&acc.cookie).unwrap_or_default();
        let explicit_fp = if !acc.device_fp.is_empty() {
            acc.device_fp.as_str()
        } else {
            cookie_fp.as_str()
        };
        let (device_id, device_fp) = resolve_device_pair(&acc.device_id, explicit_fp, url);

        let client = acc.client()?;
        let mut rb = client
            .post(url)
            .header(
                "User-Agent",
                format!("Mozilla/5.0 (Windows NT 10.0; Win64; x64) miHoYoBBS/{CN_VERSION}"),
            )
            .header("Accept", "application/json")
            .header("x-rpc-app_version", CN_VERSION)
            .header("x-rpc-client_type", "5")
            .header("x-rpc-device_id", &device_id)
            .header("Cookie", stoken_cookie)
            .header("Referer", CN_APP_REFERER)
            .header("DS", ds)
            .header("Content-Type", "application/json")
            .body(body_str);
        if !device_fp.is_empty() {
            rb = rb.header("x-rpc-device_fp", device_fp);
        }
        let resp = rb.send()?;
        if !resp.status().is_success() {
            return Err(AppError::Network(format!("HTTP {}", resp.status())));
        }
        let json: Value = resp.json()?;
        let data: Value = crate::hoyolab::parse_retcode_data(json)?;
        let authkey = data
            .get("authkey")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .trim()
            .to_string();
        if authkey.is_empty() {
            return Err(AppError::Parse("genAuthKey 响应缺少 authkey".into()));
        }
        let authkey_ver = data
            .get("authkey_ver")
            .and_then(value_to_i64)
            .map(|v| v.to_string())
            .unwrap_or_else(|| "1".to_string());
        let sign_type = data
            .get("sign_type")
            .and_then(value_to_i64)
            .map(|v| v.to_string())
            .unwrap_or_else(|| "2".to_string());
        Ok(Self {
            endpoint: CN_ENDPOINT.to_string(),
            authkey,
            authkey_ver,
            sign_type,
            auth_appid: GACHA_AUTH_APP_ID.to_string(),
            game_biz: "hk4e_cn".to_string(),
            lang: "zh-cn".to_string(),
            is_oversea: false,
        })
    }

    pub fn page_url(&self, gacha_type: u32, end_id: i64) -> String {
        format!(
            "{}?authkey_ver={}&sign_type={}&auth_appid={}&game_biz={}&lang={}&gacha_type={}&size={}&end_id={}&authkey={}",
            self.endpoint,
            self.authkey_ver,
            self.sign_type,
            self.auth_appid,
            self.game_biz,
            self.lang,
            gacha_type,
            PAGE_SIZE,
            end_id,
            percent_encoding::utf8_percent_encode(
                &self.authkey,
                percent_encoding::NON_ALPHANUMERIC
            )
        )
    }
}

#[derive(Debug, Clone, Default)]
pub struct FetchProgress {
    pub current_query_type: u32,
    pub current_type_label: String,
    pub pages_fetched: usize,
    pub total_new_items: usize,
    pub finished: bool,
    pub message: String,
}

/// 抽卡历史页结构（兼容米哈游返回的数字或字符串类型字段）。
pub fn parse_api_item(raw: &Value, default_tz_hours: i32) -> Option<GachaItem> {
    let id = value_to_i64(raw.get("id")?)?;
    let uid = raw
        .get("uid")
        .map(value_to_string)
        .filter(|s| !s.is_empty())
        .unwrap_or_default();
    let gacha_type = raw.get("gacha_type").and_then(value_to_u32).unwrap_or(200);
    let item_id = raw.get("item_id").and_then(value_to_u32).unwrap_or(0);
    let name = raw
        .get("name")
        .and_then(|v| v.as_str())
        .unwrap_or("未知物品")
        .to_string();
    let item_type = raw
        .get("item_type")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    let rank = raw.get("rank_type").and_then(value_to_u32).unwrap_or(0);
    let quality = Quality::from_rank(rank);

    let offset_secs = default_tz_hours * 3600;
    let tz = FixedOffset::east_opt(offset_secs)?;
    let time: DateTime<FixedOffset> = raw
        .get("time")
        .and_then(|v| v.as_str())
        .and_then(|s| parse_cn_datetime(s, tz))
        .unwrap_or_else(|| tz.from_utc_datetime(&chrono::DateTime::UNIX_EPOCH.naive_utc()));

    let query_type = crate::models::GachaType::from_code(gacha_type)
        .map(|t| t.query_type().code())
        .unwrap_or(gacha_type);

    Some(GachaItem {
        id,
        uid,
        gacha_type,
        query_type,
        item_id,
        name,
        item_type,
        quality,
        time,
        is_up_override: None,
    })
}

pub(crate) fn value_to_i64(v: &Value) -> Option<i64> {
    match v {
        Value::Number(n) => n.as_i64().or_else(|| n.as_u64().map(|u| u as i64)),
        Value::String(s) => s.trim().parse::<i64>().ok(),
        _ => None,
    }
}

pub(crate) fn value_to_u32(v: &Value) -> Option<u32> {
    match v {
        Value::Number(n) => n.as_u64().map(|u| u as u32),
        Value::String(s) => s.trim().parse::<u32>().ok(),
        _ => None,
    }
}

pub(crate) fn value_to_string(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        Value::Number(n) => n.to_string(),
        _ => String::new(),
    }
}

/// 从游戏 `webCaches` 的 Chromium 缓存中提取最新的祈愿历史记录 URL。
/// 复刻原版 `GachaLogQueryWebCacheProvider`：先复制缓存文件避免占用冲突，
/// 在字节流中倒序查找祈愿活动页 URL 并以 `\0` 结尾截断。
pub fn extract_url_from_webcache(exe_path: &std::path::Path) -> AppResult<String> {
    let exe_name = exe_path
        .file_name()
        .map(|s| s.to_string_lossy().to_lowercase())
        .unwrap_or_default();
    let data_folder = if exe_name == "genshinimpact.exe" {
        "GenshinImpact_Data"
    } else {
        "YuanShen_Data"
    };
    let dir = exe_path
        .parent()
        .ok_or_else(|| AppError::InvalidInput("游戏路径无效".into()))?;
    let web_caches = dir.join(data_folder).join("webCaches");
    if !web_caches.is_dir() {
        return Err(AppError::InvalidInput(format!(
            "未找到 webCaches 目录：{}（请确认先登录游戏并打开过一次祈愿历史记录页）",
            web_caches.display()
        )));
    }

    let mut candidates: Vec<(Vec<u32>, std::path::PathBuf)> = Vec::new();
    for entry in std::fs::read_dir(&web_caches)? {
        let entry = entry?;
        if !entry.path().is_dir() {
            continue;
        }
        let name = entry.file_name().to_string_lossy().to_string();
        let parts: Vec<u32> = name.split('.').filter_map(|p| p.parse().ok()).collect();
        if parts.len() == 4 {
            candidates.push((
                parts,
                entry.path().join("Cache").join("Cache_Data").join("data_2"),
            ));
        }
    }
    let file = candidates
        .into_iter()
        .max_by(|a, b| a.0.cmp(&b.0))
        .map(|(_, p)| p)
        .filter(|p| p.exists())
        .unwrap_or_else(|| web_caches.join("data_2"));

    if !file.exists() {
        return Err(AppError::InvalidInput(format!(
            "找不到缓存文件 {}，请先进入游戏 → 祈愿 → 历史记录，再点击“从游戏缓存提取”",
            file.display()
        )));
    }

    // 复制到临时文件，避免原文件被游戏独占锁定
    let tmp = std::env::temp_dir().join(format!("hutao_webcache_{}.tmp", std::process::id()));
    std::fs::copy(&file, &tmp)
        .map_err(|e| AppError::Io(format!("复制 webCaches 失败（权限不足或文件被占用）：{e}")))?;
    let bytes = std::fs::read(&tmp);
    let _ = std::fs::remove_file(&tmp);
    let bytes = bytes?;

    find_url_in_bytes(&bytes).ok_or_else(|| {
        AppError::InvalidInput(
            "缓存中未找到祈愿历史 URL（authkey 可能尚未生成）。请在游戏内重新打开“历史记录”页面后再试".into(),
        )
    })
}

/// 解析在线抓取所需的祈愿授权：优先使用当前登录账号的 stoken 直接换取 authkey，
/// 失败时回退到游戏 webCaches 缓存；两者都不可用时返回可操作的错误提示。
pub fn resolve_gacha_query(
    account: Option<&HoyolabAccount>,
    exe_path: Option<&std::path::Path>,
) -> AppResult<GachaQuery> {
    resolve_gacha_query_with_base(account, exe_path, None)
}

/// 与 `resolve_gacha_query` 相同，但允许测试注入 genAuthKey 的本地模拟端点。
pub fn resolve_gacha_query_with_base(
    account: Option<&HoyolabAccount>,
    exe_path: Option<&std::path::Path>,
    gen_endpoint_override: Option<&str>,
) -> AppResult<GachaQuery> {
    let mut account_err = None;
    if let Some(acc) = account {
        match GachaQuery::from_stoken_with_base(acc, gen_endpoint_override) {
            Ok(q) => return Ok(q),
            Err(e) => account_err = Some(e),
        }
    }
    if let Some(exe) = exe_path.filter(|p| !p.as_os_str().is_empty()) {
        match extract_url_from_webcache(exe).and_then(|url| GachaQuery::parse(&url)) {
            Ok(q) => return Ok(q),
            Err(cache_err) => {
                return Err(match account_err {
                    Some(account_err) => AppError::InvalidInput(format!(
                        "{account_err}；从游戏缓存提取也失败：{cache_err}"
                    )),
                    None => cache_err,
                });
            }
        }
    }
    Err(account_err.unwrap_or_else(|| {
        AppError::InvalidInput(
            "未登录账号且未设置游戏路径，无法自动获取祈愿记录授权；请先登录账号，或在“游戏启动”页设置游戏路径后重试"
                .into(),
        )
    }))
}

pub fn find_url_in_bytes(bytes: &[u8]) -> Option<String> {
    const CN_MARK: &[u8] = b"https://webstatic.mihoyo.com/hk4e/event/e20190909gacha";
    const OS_MARK: &[u8] = b"https://gs.hoyoverse.com/genshin/event/e20190909gacha";

    // 缓存中可能先写入国服、后写入国际服（或相反），按在整个文件中最后出现的位置选取最新记录，
    // 与原版 LastIndexOf 一致；若最新一条是未写完的截断记录，再向前回退查找更早的完整记录。
    let mut positions: Vec<(usize, &[u8])> = Vec::new();
    for marker in [CN_MARK, OS_MARK] {
        let mut from = 0usize;
        while let Some(pos) = find_subslice(&bytes[from..], marker) {
            positions.push((from + pos, marker));
            from += pos + marker.len();
            if from > bytes.len() {
                break;
            }
        }
    }
    positions.sort_by_key(|(pos, _)| std::cmp::Reverse(*pos));

    for (pos, _) in positions {
        let tail = &bytes[pos..];
        // Chromium 缓存条目以 NUL 结尾；无 NUL 终止符说明 URL 尚未完整写入，跳过
        let Some(end) = tail.iter().position(|&b| b == 0) else {
            continue;
        };
        if let Ok(s) = std::str::from_utf8(&tail[..end]) {
            let cleaned = s.trim_end_matches(|c: char| c.is_whitespace() || c == '"' || c == '\'');
            if cleaned
                .split_once("authkey=")
                .is_some_and(|(_, k)| !k.is_empty())
            {
                return Some(cleaned.to_string());
            }
        }
    }
    None
}

fn find_subslice(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    if needle.len() > haystack.len() {
        return None;
    }
    (0..=haystack.len() - needle.len()).find(|&i| &haystack[i..i + needle.len()] == needle)
}

pub struct GachaLogClient {
    client: reqwest::blocking::Client,
}

impl GachaLogClient {
    pub fn new() -> AppResult<Self> {
        Self::with_client(
            reqwest::blocking::Client::builder()
                .timeout(Duration::from_secs(20))
                .user_agent("Mozilla/5.0 (Windows NT 10.0; Win64; x64) miHoYoBBS/2.119.0")
                .build()?,
        )
    }

    /// 允许测试或调用方注入自定义 `reqwest::blocking::Client`（例如指向本地模拟服务器）。
    pub fn with_client(client: reqwest::blocking::Client) -> AppResult<Self> {
        Ok(Self { client })
    }

    pub fn fetch_page(
        &self,
        query: &GachaQuery,
        gacha_type: u32,
        end_id: i64,
    ) -> AppResult<(String, Vec<GachaItem>)> {
        self.fetch_page_from_url(&query.page_url(gacha_type, end_id))
    }

    fn fetch_page_from_url(&self, url: &str) -> AppResult<(String, Vec<GachaItem>)> {
        let resp = self
            .client
            .get(url)
            .header("Referer", "https://webstatic.mihoyo.com/")
            .send()?;
        if !resp.status().is_success() {
            return Err(AppError::Network(format!("HTTP {}", resp.status())));
        }
        let json: Value = resp.json()?;
        let retcode = json.get("retcode").and_then(value_to_i64).unwrap_or(-999);
        let message = json
            .get("message")
            .and_then(|m| m.as_str())
            .unwrap_or("")
            .to_string();

        // 米哈游抽卡 API：retcode -100 表示 authkey 无效，-101 表示 authkey 过期
        if retcode == -100 || retcode == -101 {
            return Err(AppError::AuthKeyExpired {
                code: retcode as i32,
                msg: message,
            });
        }
        if retcode != 0 {
            return Err(AppError::Api {
                code: retcode as i32,
                msg: message,
            });
        }

        let data = &json["data"];
        let region = data.get("region").and_then(|v| v.as_str()).unwrap_or("");
        let tz_hours = match region {
            "os_usa" => -5,
            "os_euro" => 1,
            _ => 8,
        };

        let mut items = Vec::new();
        if let Some(arr) = data.get("list").and_then(|v| v.as_array()) {
            for raw in arr {
                if let Some(it) = parse_api_item(raw, tz_hours) {
                    items.push(it);
                }
            }
        }
        Ok((region.to_string(), items))
    }

    /// 抓取指定类型或全部 5 类祈愿，调用 `should_stop` 可中途取消。
    /// `lazy = true` 时遇到本地已有记录即停止该卡池抓取；`false` 时全量翻页（配合数据库 UPSERT 不会重复）。
    /// `known_newest_id(uid, query_type)` 按记录所属 UID 返回本地最新记录 ID，避免多账号时被其他 UID 的更大 ID 截断。
    pub fn fetch_all(
        &self,
        query: &GachaQuery,
        only_type: Option<u32>,
        lazy: bool,
        known_newest_id: &dyn Fn(&str, u32) -> Option<i64>,
        should_cancel: &Arc<AtomicBool>,
        on_progress: &mut dyn FnMut(FetchProgress),
    ) -> AppResult<Vec<GachaItem>> {
        self.fetch_all_with_base_url(
            query,
            only_type,
            lazy,
            known_newest_id,
            should_cancel,
            on_progress,
            None,
        )
    }

    /// 与 `fetch_all` 相同的翻页逻辑，但允许测试传入本地模拟服务器的基础 URL（避免外网请求与真实账号依赖）。
    /// 真实调用传 `None` 时使用 `query.endpoint` 与 `PAGE_SIZE` 分页大小。
    pub fn fetch_all_with_base_url(
        &self,
        query: &GachaQuery,
        only_type: Option<u32>,
        lazy: bool,
        known_newest_id: &dyn Fn(&str, u32) -> Option<i64>,
        should_cancel: &Arc<AtomicBool>,
        on_progress: &mut dyn FnMut(FetchProgress),
        base_url_override: Option<(&str, usize)>,
    ) -> AppResult<Vec<GachaItem>> {
        let types: Vec<u32> = match only_type {
            Some(t) => vec![t],
            None => QUERY_TYPES.to_vec(),
        };
        let mut collected = Vec::new();
        let mut progress = FetchProgress::default();

        for (type_index, &qtype) in types.iter().enumerate() {
            if should_cancel.load(Ordering::Relaxed) {
                break;
            }
            progress.current_query_type = qtype;
            progress.current_type_label = crate::models::GachaType::from_code(qtype)
                .map(|t| t.label().to_string())
                .unwrap_or_else(|| qtype.to_string());
            // 记录所属 UID 只能从服务端返回中得知，首条记录到达时再查该 UID 的本地最新 ID
            let mut db_end: Option<i64> = None;
            let mut end_id: i64 = 0;

            loop {
                if should_cancel.load(Ordering::Relaxed) {
                    break;
                }
                let page_url = match base_url_override {
                    Some((base, page_size)) => {
                        format!("{base}?gacha_type={qtype}&size={page_size}&end_id={end_id}")
                    }
                    None => query.page_url(qtype, end_id),
                };
                let (_, page) = self.fetch_page_from_url(&page_url)?;
                progress.pages_fetched += 1;
                let count = page.len();
                let mut hit_known = false;

                for item in page {
                    if lazy {
                        let known_end = *db_end
                            .get_or_insert_with(|| known_newest_id(&item.uid, qtype).unwrap_or(0));
                        if item.id <= known_end {
                            hit_known = true;
                            break;
                        }
                    }
                    end_id = item.id;
                    collected.push(item);
                }

                progress.total_new_items = collected.len();
                progress.message = format!(
                    "{} 第 {} 页，已累计 {} 条新记录",
                    progress.current_type_label,
                    progress.pages_fetched,
                    collected.len()
                );
                on_progress(progress.clone());

                let page_size = base_url_override.map(|(_, s)| s).unwrap_or(PAGE_SIZE);
                if hit_known || count < page_size || should_cancel.load(Ordering::Relaxed) {
                    break;
                }
                if end_id == 0 {
                    break;
                }

                // 限速随机休眠 0.8~1.4 秒，与原项目的 1~2 秒策略一致（本地模拟端点跳过限速）
                if base_url_override.is_none() {
                    let sleep_ms = rand::thread_rng().gen_range(800..1400);
                    std::thread::sleep(Duration::from_millis(sleep_ms));
                }
            }

            if type_index + 1 < types.len() && base_url_override.is_none() {
                std::thread::sleep(Duration::from_millis(
                    rand::thread_rng().gen_range(800..1200),
                ));
            }
        }

        progress.finished = true;
        progress.message = if should_cancel.load(Ordering::Relaxed) {
            format!("已取消，保存已获取的 {} 条记录", collected.len())
        } else {
            format!("抓取完成，共获取 {} 条记录", collected.len())
        };
        on_progress(progress);
        Ok(collected)
    }
}
