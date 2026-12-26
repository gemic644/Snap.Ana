//! HOMA 公开社区统计（复刻原版 `Homa` 深渊/剧诗社区使用率统计接口，无需登录即可访问）。

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::error::{AppError, AppResult};
use crate::metadata::MetadataStore;

pub const HOMA_PRIMARY: &str = "https://homa.snaphutaorp.org";
pub const HOMA_BACKUP: &str = "https://homa.hutaorp.org";

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct AbyssOverview {
    pub schedule_id: i64,
    pub record_total: i64,
    pub abyss_total: i64,
    pub full_star_count: i64,
    pub is_demo: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AvatarRateItem {
    pub floor: i32,
    pub avatar_id: u32,
    pub name: String,
    pub icon_url: String,
    pub rate: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TeamRankItem {
    pub team_desc: String,
    pub avatar_ids: Vec<u32>,
    pub rate: f64,
    pub count: i64,
}

fn get_homa_json_from(path: &str, roots: &[&str]) -> AppResult<Value> {
    let client = reqwest::blocking::Client::builder()
        .timeout(std::time::Duration::from_secs(20))
        .user_agent(format!("Snap.Ana/{}", crate::VERSION))
        .build()?;
    for root in roots {
        let url = format!("{}{}", root.trim_end_matches('/'), path);
        if let Ok(resp) = client.get(&url).send() {
            if resp.status().is_success() {
                if let Ok(json) = resp.json::<Value>() {
                    let rc = json.get("retcode").and_then(|v| v.as_i64()).unwrap_or(0);
                    let code = json.get("code").and_then(|v| v.as_i64()).unwrap_or(0);
                    if (rc == 0 && code == 0) || rc == 200 {
                        if let Some(d) = json.get("data") {
                            return Ok(d.clone());
                        }
                    }
                }
            }
        }
    }
    Err(AppError::Network(
        "无法连接到胡桃社区统计服务器（主/备域名均失败或数据未就绪）".into(),
    ))
}

pub fn fetch_abyss_overview(last: bool) -> AppResult<AbyssOverview> {
    fetch_abyss_overview_from(last, &[HOMA_PRIMARY, HOMA_BACKUP])
}

pub fn fetch_abyss_overview_from(last: bool, roots: &[&str]) -> AppResult<AbyssOverview> {
    let d = get_homa_json_from(
        &format!(
            "/Statistics/Overview?Last={}",
            if last { "true" } else { "false" }
        ),
        roots,
    )?;
    Ok(AbyssOverview {
        schedule_id: d.get("ScheduleId").and_then(|v| v.as_i64()).unwrap_or(0),
        record_total: d.get("RecordTotal").and_then(|v| v.as_i64()).unwrap_or(0),
        abyss_total: d
            .get("SpiralAbyssTotal")
            .and_then(|v| v.as_i64())
            .unwrap_or(0),
        full_star_count: d
            .get("SpiralAbyssFullStar")
            .and_then(|v| v.as_i64())
            .unwrap_or(0),
        is_demo: false,
    })
}

pub fn fetch_avatar_rates(mode: RateKind, last: bool) -> AppResult<Vec<AvatarRateItem>> {
    fetch_avatar_rates_from(mode, last, &[HOMA_PRIMARY, HOMA_BACKUP])
}

pub fn fetch_avatar_rates_from(
    mode: RateKind,
    last: bool,
    roots: &[&str],
) -> AppResult<Vec<AvatarRateItem>> {
    let path = match mode {
        RateKind::Attendance => format!("/Statistics/Avatar/AttendanceRate?Last={}", last as u8),
        RateKind::Utilization => format!("/Statistics/Avatar/UtilizationRate?Last={}", last as u8),
        RateKind::Holding => format!("/Statistics/Avatar/HoldingRate?Last={}", last as u8),
    };
    // HOMA 的 bool 参数是小写 true/false
    let path = path
        .replace("Last=1", "Last=true")
        .replace("Last=0", "Last=false");
    let d = get_homa_json_from(&path, roots)?;
    let meta = MetadataStore::get();
    let mut out = Vec::new();

    // 优先统计第 12 层（最能代表实战强度）；持有率无楼层字段则直接取顶层
    let groups: Vec<(i32, Vec<&Value>)> = match &d {
        Value::Array(arr) => {
            let mut by_floor: std::collections::BTreeMap<i32, Vec<&Value>> =
                std::collections::BTreeMap::new();
            for item in arr {
                let floor = item.get("Floor").and_then(|v| v.as_i64()).unwrap_or(0) as i32;
                if let Some(ranks) = item.get("Ranks").and_then(|v| v.as_array()) {
                    for r in ranks {
                        by_floor.entry(floor).or_default().push(r);
                    }
                }
            }
            // 只保留最高楼层（通常是 12 层）
            let max_floor = by_floor.keys().copied().max().unwrap_or(0);
            if let Some(rows) = by_floor.get(&max_floor) {
                vec![(max_floor, rows.clone())]
            } else {
                vec![]
            }
        }
        _ => Vec::new(),
    };

    for (floor, ranks) in groups {
        for r in ranks {
            let item = r.get("Item");
            let id = item
                .and_then(|v| v.get("Id").or_else(|| v.get("Value")))
                .and_then(|v| v.as_u64())
                .or_else(|| item.and_then(|v| v.as_u64()))
                .unwrap_or(0) as u32;
            let rate = r.get("Rate").and_then(|v| v.as_f64()).unwrap_or(0.0);
            if id == 0 {
                continue;
            }
            let name = meta.avatar_name_by_id(id);
            let icon = meta.avatar_icon_url(id).unwrap_or_default();
            out.push(AvatarRateItem {
                floor,
                avatar_id: id,
                name,
                icon_url: icon,
                rate,
            });
        }
    }
    out.sort_by(|a, b| {
        b.rate
            .partial_cmp(&a.rate)
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    Ok(out)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RateKind {
    Attendance,
    Utilization,
    Holding,
}

pub fn demo_rates() -> Vec<AvatarRateItem> {
    let meta = MetadataStore::get();
    let picks = [
        10000089, 10000102, 10000046, 10000075, 10000095, 10000116, 10000126, 10000129,
    ];
    picks
        .iter()
        .enumerate()
        .map(|(i, id)| AvatarRateItem {
            floor: 12,
            avatar_id: *id,
            name: meta.avatar_name_by_id(*id),
            icon_url: meta.avatar_icon_url(*id).unwrap_or_default(),
            rate: 0.88 - i as f64 * 0.09,
        })
        .collect()
}
