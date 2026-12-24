use std::path::Path;

use chrono::{DateTime, FixedOffset, NaiveDateTime, Utc};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::error::{AppError, AppResult};
use crate::gacha::client::{value_to_i64, value_to_string, value_to_u32};
use crate::models::{server_region, server_tz_offset_hours, GachaItem, GachaType, Quality};
use crate::VERSION;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UigfInfo {
    pub export_timestamp: i64,
    pub export_app: String,
    pub export_app_version: String,
    pub version: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct UigfEntry {
    pub uid: u64,
    pub timezone: i32,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub lang: Option<String>,
    pub list: Vec<UigfItem>,
}

/// 输出时 `gacha_type`、`uigf_gacha_type`、`rank_type`、`item_id` 均按 UIGF 标准写为字符串数字，
/// 与原版 `NumberStringEnumConverter`（写入数字字符串）保持一致；读取时数字或字符串均可。
#[derive(Debug, Clone, Serialize)]
pub struct UigfItem {
    pub gacha_type: String,
    pub item_id: String,
    pub count: String,
    pub time: String,
    pub name: String,
    pub item_type: String,
    pub rank_type: String,
    pub id: String,
    pub uigf_gacha_type: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct UigfDocument {
    pub info: UigfInfo,
    pub hk4e: Vec<UigfEntry>,
}

pub fn parse_cn_datetime(s: &str, tz: FixedOffset) -> Option<DateTime<FixedOffset>> {
    let s = s.trim();
    if let Ok(dt) = DateTime::parse_from_rfc3339(s) {
        return Some(dt.with_timezone(&tz));
    }
    for fmt in ["%Y-%m-%d %H:%M:%S", "%Y/%m/%d %H:%M:%S", "%Y-%m-%d %H:%M"] {
        if let Ok(naive) = NaiveDateTime::parse_from_str(s, fmt) {
            return Some(tz.from_local_datetime(&naive).single()?);
        }
    }
    None
}

use chrono::TimeZone;

pub fn to_uigf_item(item: &GachaItem, tz_hours: i32) -> UigfItem {
    // UIGF 的 time 字段以服务器当地时区时间字符串存储（原版 `Time.UtcDateTime.AddHours(timezone)`）
    let local_naive =
        item.time.with_timezone(&Utc).naive_utc() + chrono::Duration::hours(tz_hours as i64);
    let item_type = if !item.item_type.is_empty() {
        item.item_type.clone()
    } else if item.is_weapon() {
        "武器".to_string()
    } else {
        "角色".to_string()
    };
    UigfItem {
        gacha_type: item.gacha_type.to_string(),
        item_id: item.item_id.to_string(),
        count: "1".to_string(),
        time: local_naive.format("%Y-%m-%d %H:%M:%S").to_string(),
        name: item.name.clone(),
        item_type,
        rank_type: item.quality.rank().to_string(),
        id: item.id.to_string(),
        uigf_gacha_type: GachaType::from_code(item.query_type)
            .map(|t| t.uigf_query_code())
            .unwrap_or(item.query_type)
            .to_string(),
    }
}

pub fn build_uigf_v4(items: &[GachaItem], app_name: &str) -> UigfDocument {
    let mut by_uid: std::collections::BTreeMap<String, Vec<&GachaItem>> =
        std::collections::BTreeMap::new();
    for it in items {
        by_uid.entry(it.uid.clone()).or_default().push(it);
    }
    let mut entries = Vec::new();
    for (uid, mut list) in by_uid {
        list.sort_by_key(|i| i.id);
        let tz = server_tz_offset_hours(&uid);
        entries.push(UigfEntry {
            uid: uid.parse().unwrap_or(0),
            timezone: tz,
            lang: Some("zh-cn".to_string()),
            list: list.iter().map(|it| to_uigf_item(it, tz)).collect(),
        });
    }
    UigfDocument {
        info: UigfInfo {
            export_timestamp: Utc::now().timestamp(),
            export_app: app_name.to_string(),
            export_app_version: VERSION.to_string(),
            version: "4.0".to_string(),
        },
        hk4e: entries,
    }
}

pub fn export_uigf_json(items: &[GachaItem], path: &Path) -> AppResult<usize> {
    let doc = build_uigf_v4(items, &format!("Snap Hutao Rust {}", VERSION));
    let json = serde_json::to_string_pretty(&doc)?;
    std::fs::write(path, json)?;
    Ok(doc.hk4e.iter().map(|e| e.list.len()).sum())
}

fn csv_escape(s: &str) -> String {
    if s.contains([',', '"', '\n', '\r']) {
        format!("\"{}\"", s.replace('"', "\"\""))
    } else {
        s.to_string()
    }
}

pub fn export_csv(items: &[GachaItem], path: &Path) -> AppResult<usize> {
    let mut out = String::from(
        "\u{FEFF}uid,id,gacha_type,uigf_gacha_type,item_id,name,item_type,rank_type,time\n",
    );
    let mut sorted: Vec<&GachaItem> = items.iter().collect();
    sorted.sort_by_key(|i| (i.uid.clone(), i.id));
    for it in sorted {
        let local = it.time.format("%Y-%m-%d %H:%M:%S").to_string();
        out.push_str(&format!(
            "{},{},{},{},{},{},{},{},{}\n",
            csv_escape(&it.uid),
            it.id,
            it.gacha_type,
            GachaType::from_code(it.query_type)
                .map(|t| t.uigf_query_code())
                .unwrap_or(it.query_type),
            it.item_id,
            csv_escape(&it.name),
            csv_escape(&it.item_type),
            it.quality.rank(),
            local
        ));
    }
    std::fs::write(path, out.as_bytes())?;
    Ok(items.len())
}

fn default_tz_from_info_or_uid(uid: &str, timezone_field: Option<i32>) -> i32 {
    if let Some(tz) = timezone_field {
        // UIGF v3/v4 规范：timezone 是服务器 UTC 偏移小时（-5 / 1 / 8）；
        // 部分工具会写入时区代码 0~23 或偏移分钟，做常见值容错
        match tz {
            -12..=14 => return tz,
            _ => return tz,
        }
    }
    server_tz_offset_hours(uid)
}

/// 从一条 UIGF item JSON 解析为 `GachaItem`。
pub fn parse_uigf_item(raw: &Value, uid_hint: &str, tz_hours: i32) -> Option<GachaItem> {
    let id = raw.get("id").and_then(value_to_i64)?;
    let uid = raw
        .get("uid")
        .map(value_to_string)
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| uid_hint.to_string());
    let item_id = raw.get("item_id").and_then(value_to_u32).unwrap_or(0);
    let gacha_type = raw.get("gacha_type").and_then(value_to_u32).unwrap_or(200);
    let uigf_type = raw
        .get("uigf_gacha_type")
        .and_then(value_to_u32)
        .unwrap_or_else(|| {
            GachaType::from_code(gacha_type)
                .map(|t| t.uigf_query_code())
                .unwrap_or(gacha_type)
        });

    if !GachaType::is_valid_uigf_type(uigf_type) {
        return None;
    }
    let query_type = GachaType::from_uigf_query(uigf_type).code();
    // gacha_type 为 400 时保留原始 400，以便日志表格显示真实卡池；query_type 用于合并统计
    let effective_gacha_type = if gacha_type == 0 {
        query_type
    } else {
        gacha_type
    };

    let name = raw
        .get("name")
        .and_then(|v| v.as_str())
        .filter(|s| !s.is_empty())
        .unwrap_or("未知物品")
        .to_string();
    let item_type = raw
        .get("item_type")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    let rank = raw.get("rank_type").and_then(value_to_u32).unwrap_or(0);
    let quality = match Quality::from_rank(rank) {
        Quality::Unknown => {
            // 某些第三方工具未写 rank_type，按名称常见词做弱兜底，不污染计数
            Quality::Unknown
        }
        q => q,
    };

    let tz = FixedOffset::east_opt(tz_hours * 3600)?;
    let time = raw
        .get("time")
        .and_then(|v| v.as_str())
        .and_then(|s| parse_cn_datetime(s, tz))
        .unwrap_or_else(|| tz.from_utc_datetime(&chrono::DateTime::UNIX_EPOCH.naive_utc()));

    Some(GachaItem {
        id,
        uid,
        gacha_type: effective_gacha_type,
        query_type,
        item_id,
        name,
        item_type,
        quality,
        time,
        is_up_override: None,
    })
}

/// 导入 UIGF 文件内容，自动兼容：
/// - v2.0~v2.4: 顶层 `list` + `info.uid` / `info.uigf_version`
/// - v3.0: 顶层 `list` + `info.uid` / `info.region_time_zone`
/// - v4.0+: 顶层 `hk4e` 数组（每项含 `uid` / `timezone` / `list`）
/// 返回 `(去重前的解析条目, 合并后的 UID 列表, 检测到的 UIGF 版本)`。
pub fn import_uigf_bytes(bytes: &[u8]) -> AppResult<(Vec<GachaItem>, Vec<String>, String)> {
    let root: Value = serde_json::from_slice(bytes)
        .map_err(|e| AppError::Parse(format!("不是有效的 UIGF JSON 文件：{e}")))?;

    let version = root
        .get("info")
        .and_then(|i| i.get("version").or_else(|| i.get("uigf_version")))
        .and_then(|v| v.as_str())
        .unwrap_or("2.x")
        .to_string();

    let mut result = Vec::new();
    let mut uids: Vec<String> = Vec::new();

    // v3 / v2 顶层 list
    if let Some(list) = root.get("list").and_then(|v| v.as_array()) {
        let info = &root["info"];
        let uid = info
            .get("uid")
            .map(value_to_string)
            .filter(|s| !s.is_empty())
            .unwrap_or_default();
        if !uid.is_empty() && !uids.contains(&uid) {
            uids.push(uid.clone());
        }
        let tz_field = info
            .get("timezone")
            .or_else(|| info.get("region_time_zone"))
            .and_then(value_to_i64)
            .map(|v| v as i32);
        let tz_hours = default_tz_from_info_or_uid(&uid, tz_field);
        for raw in list {
            if let Some(item) = parse_uigf_item(raw, &uid, tz_hours) {
                if !uids.contains(&item.uid) {
                    uids.push(item.uid.clone());
                }
                result.push(item);
            }
        }
    }

    // v4 hk4e 数组
    if let Some(hk4e) = root.get("hk4e").and_then(|v| v.as_array()) {
        for entry in hk4e {
            let uid = entry.get("uid").map(value_to_string).unwrap_or_default();
            if uid.is_empty() {
                continue;
            }
            if !uids.contains(&uid) {
                uids.push(uid.clone());
            }
            let tz_field = entry
                .get("timezone")
                .and_then(value_to_i64)
                .map(|v| v as i32);
            let tz_hours = default_tz_from_info_or_uid(&uid, tz_field);
            if let Some(list) = entry.get("list").and_then(|v| v.as_array()) {
                for raw in list {
                    if let Some(item) = parse_uigf_item(raw, &uid, tz_hours) {
                        result.push(item);
                    }
                }
            }
        }
    }

    // 兼容直接粘贴数组的格式
    if result.is_empty() {
        if let Some(arr) = root.as_array() {
            for raw in arr {
                if let Some(item) = parse_uigf_item(raw, "", 8) {
                    if !uids.contains(&item.uid) {
                        uids.push(item.uid.clone());
                    }
                    result.push(item);
                }
            }
        }
    }

    if result.is_empty() {
        return Err(AppError::InvalidInput(
            "未在文件中解析到任何祈愿记录。请确认这是 UIGF v2/v3/v4 格式（顶层含 list 或 hk4e 字段）".into(),
        ));
    }

    let _ = server_region; // 保留导出给上层做区域校验
    Ok((result, uids, version))
}

pub fn import_uigf_file(path: &Path) -> AppResult<(Vec<GachaItem>, Vec<String>, String)> {
    let bytes = std::fs::read(path)?;
    import_uigf_bytes(&bytes)
}
