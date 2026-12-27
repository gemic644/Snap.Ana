//! 米游社游戏数据查询：深境螺旋、幻想真境剧诗、幽境危战、旅行者的札记、活动日历。

use std::collections::BTreeMap;
use std::sync::OnceLock;

use chrono::TimeZone;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::error::{AppError, AppResult};
use crate::hoyolab::HoyolabAccount;

fn name_map() -> &'static BTreeMap<u32, String> {
    static MAP: OnceLock<BTreeMap<u32, String>> = OnceLock::new();
    MAP.get_or_init(|| {
        let mut m = BTreeMap::new();
        if let Ok(v) = serde_json::from_str::<Value>(include_str!(
            "../../native/metadata-bundle/characters.json"
        )) {
            if let Some(arr) = v.as_array() {
                for item in arr {
                    let id = item.get("id").and_then(as_u32).unwrap_or(0);
                    let name = item
                        .get("name")
                        .and_then(|s| s.as_str())
                        .unwrap_or("")
                        .to_string();
                    if id > 0 && !name.is_empty() {
                        m.insert(id, name);
                    }
                }
            }
        }
        m
    })
}

fn as_u32(v: &Value) -> Option<u32> {
    match v {
        Value::Number(n) => n
            .as_u64()
            .map(|x| x as u32)
            .or_else(|| n.as_i64().map(|x| x as u32)),
        Value::String(s) => {
            let t: String = s.chars().filter(|c| c.is_ascii_digit()).collect();
            t.parse().ok()
        }
        _ => None,
    }
}

fn u32_of(v: &Value, key: &str) -> u32 {
    v.get(key).and_then(as_u32).unwrap_or(0)
}

fn i64_of(v: &Value, key: &str) -> i64 {
    match v.get(key) {
        Some(Value::Number(n)) => n.as_i64().unwrap_or(0),
        Some(Value::String(s)) => s.parse().unwrap_or(0),
        _ => 0,
    }
}

fn f64_of(v: &Value, key: &str) -> f64 {
    match v.get(key) {
        Some(Value::Number(n)) => n.as_f64().unwrap_or(0.0),
        Some(Value::String(s)) => s.parse().unwrap_or(0.0),
        _ => 0.0,
    }
}

fn str_of(v: &Value, keys: &[&str]) -> String {
    for k in keys {
        if let Some(val) = v.get(k) {
            match val {
                Value::String(s) if !s.is_empty() => return s.clone(),
                Value::Number(n) => return n.to_string(),
                _ => {}
            }
        }
    }
    String::new()
}

fn ts_str(v: &Value, key: &str) -> String {
    let raw = match v.get(key) {
        Some(Value::String(s)) => s.clone(),
        Some(Value::Number(n)) => n.to_string(),
        _ => return String::new(),
    };
    if let Ok(ts) = raw.parse::<i64>() {
        if ts > 0 {
            if let Some(dt) = chrono::DateTime::from_timestamp(ts, 0) {
                return dt
                    .with_timezone(&chrono::FixedOffset::east_opt(8 * 3600).unwrap())
                    .format("%Y-%m-%d %H:%M")
                    .to_string();
            }
        }
    }
    raw
}

pub fn avatar_name_fallback(id: u32) -> String {
    if let Some(name) = name_map().get(&id) {
        return name.clone();
    }
    format!("角色#{}", id)
}

// ============================================================================
// 深境螺旋
// ============================================================================

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct LevelInfo {
    pub index: u32,
    pub star: u32,
    pub teams: Vec<Vec<u32>>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct FloorInfo {
    pub index: u32,
    pub star: u32,
    pub max_star: u32,
    pub levels: Vec<LevelInfo>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct RankEntry {
    pub label: String,
    pub avatar_id: u32,
    pub value: u32,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct SpiralAbyssReport {
    /// 米游社返回的深渊期号（如第 126 期对应 126）。
    #[serde(default)]
    pub schedule_id: u32,
    pub total_battle_times: u32,
    pub total_win_times: u32,
    pub max_floor: u32,
    pub total_star: u32,
    pub start_time: String,
    pub end_time: String,
    pub schedule_type: u32,
    pub ranks: Vec<RankEntry>,
    pub floors: Vec<FloorInfo>,
}

/// 深境螺旋单期排期（与米游社 `spiralAbyss` 返回的 `schedule_id/start_time/end_time` 对齐）。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SpiralAbyssSchedule {
    pub schedule_id: u32,
    pub start_time: String,
    pub end_time: String,
}

fn cn_tz() -> chrono::FixedOffset {
    chrono::FixedOffset::east_opt(8 * 3600).unwrap()
}

fn add_months(year: i32, month: u32, delta: i32) -> (i32, u32) {
    let total = year * 12 + (month as i32 - 1) + delta;
    (total.div_euclid(12), (total.rem_euclid(12) + 1) as u32)
}

/// 计算第 `schedule_id` 期的起止时间（UTC+8）：
/// - 第 1~95 期（2020-07-01 ~ 2024-06-16）为每月 1 日 / 16 日 04:00 切换；
/// - 第 96 期起（2024-06-16 起）改为每月 16 日 04:00 切换，一期持续一个月。
fn spiral_abyss_schedule_bounds(
    schedule_id: u32,
) -> (
    chrono::DateTime<chrono::FixedOffset>,
    chrono::DateTime<chrono::FixedOffset>,
) {
    let tz = cn_tz();
    let id = schedule_id.max(1);
    let (start, end_exclusive) = if id <= 95 {
        let index = id - 1;
        let (y, m) = add_months(2020, 7, (index / 2) as i32);
        let start_day = if index % 2 == 0 { 1 } else { 16 };
        let start = tz
            .with_ymd_and_hms(y, m, start_day, 4, 0, 0)
            .single()
            .unwrap();
        let (ey, em, ed) = if index % 2 == 0 {
            (y, m, 16)
        } else {
            let (ny, nm) = add_months(y, m, 1);
            (ny, nm, 1)
        };
        let end = tz.with_ymd_and_hms(ey, em, ed, 4, 0, 0).single().unwrap();
        (start, end)
    } else {
        let (y, m) = add_months(2024, 6, (id - 96) as i32);
        let (ny, nm) = add_months(y, m, 1);
        let start = tz.with_ymd_and_hms(y, m, 16, 4, 0, 0).single().unwrap();
        let end = tz.with_ymd_and_hms(ny, nm, 16, 4, 0, 0).single().unwrap();
        (start, end)
    };
    (start, end_exclusive - chrono::Duration::minutes(1))
}

fn format_schedule_time(dt: chrono::DateTime<chrono::FixedOffset>) -> String {
    dt.format("%Y-%m-%d %H:%M").to_string()
}

/// 指定 UTC+8 时间所在的深境螺旋期号。
pub fn spiral_abyss_schedule_id_for(now: chrono::DateTime<chrono::FixedOffset>) -> u32 {
    use chrono::{Datelike, Timelike};
    let tz = cn_tz();
    let now = now.with_timezone(&tz);
    let (year, month, day, hour) = (now.year(), now.month(), now.day(), now.hour());
    let transition = tz.with_ymd_and_hms(2024, 6, 16, 4, 0, 0).single().unwrap();
    if now >= transition {
        // 2024-06-16 04:00 为第 96 期，此后每月 16 日 04:00 进入下一期
        let mut months = (year - 2024) * 12 + (month as i32 - 6);
        if day < 16 || (day == 16 && hour < 4) {
            months -= 1;
        }
        96 + months.max(0) as u32
    } else {
        // 2020-07-01 04:00 为第 1 期，此前每月 1 日 / 16 日 04:00 切换
        let mut period = ((year - 2020) * 12 + (month as i32 - 6)) * 2;
        if day < 16 || (day == 16 && hour < 4) {
            period -= 1;
        }
        if day == 1 && hour < 4 {
            period -= 1;
        }
        period.max(1) as u32
    }
}

/// 当前深境螺旋期号（按 UTC+8 时间）。
pub fn current_spiral_abyss_schedule_id() -> u32 {
    spiral_abyss_schedule_id_for(chrono::Utc::now().with_timezone(&cn_tz()))
}

/// 构造指定期号的排期信息。
pub fn spiral_abyss_schedule(schedule_id: u32) -> SpiralAbyssSchedule {
    let (start, end) = spiral_abyss_schedule_bounds(schedule_id);
    SpiralAbyssSchedule {
        schedule_id: schedule_id.max(1),
        start_time: format_schedule_time(start),
        end_time: format_schedule_time(end),
    }
}

/// 截至 `now` 所在期为止的全部深境螺旋排期（按期号升序）。
pub fn spiral_abyss_schedules(
    now: chrono::DateTime<chrono::FixedOffset>,
) -> Vec<SpiralAbyssSchedule> {
    let current = spiral_abyss_schedule_id_for(now);
    (1..=current).map(spiral_abyss_schedule).collect()
}

/// 以当前时间生成截至本期的全部排期。
pub fn current_spiral_abyss_schedules() -> Vec<SpiralAbyssSchedule> {
    spiral_abyss_schedules(chrono::Utc::now().with_timezone(&cn_tz()))
}

pub fn fetch_spiral_abyss(
    acc: &HoyolabAccount,
    schedule_type: u32,
) -> AppResult<SpiralAbyssReport> {
    let q = acc.query_role_id_server();
    let cn = format!("https://api-takumi-record.mihoyo.com/game_record/app/genshin/api/spiralAbyss?schedule_type={schedule_type}&{q}");
    let os = format!("https://bbs-api-os.hoyolab.com/game_record/app/genshin/api/spiralAbyss?{q}&schedule_type={schedule_type}");
    let data = acc.get_game_record(&cn, &os)?;
    parse_abyss(&data, schedule_type)
}

/// 解析米游社 `spiralAbyss` 接口返回的 `data`（字段与原版 `SpiralAbyss` DTO 对齐）。
pub fn parse_abyss(data: &Value, schedule_type: u32) -> AppResult<SpiralAbyssReport> {
    if data.is_null() || !data.is_object() {
        return Err(AppError::Parse(
            "深境螺旋接口返回空数据（请确认已通关至少一层深境螺旋）".into(),
        ));
    }
    let mut floors = Vec::new();
    if let Some(arr) = data.get("floors").and_then(|v| v.as_array()) {
        for f in arr {
            let mut levels = Vec::new();
            if let Some(larr) = f.get("levels").and_then(|v| v.as_array()) {
                for l in larr {
                    // 每层 3 间（index 1/2/3），每间含 index=1（上半）与 index=2（下半）两场战斗。
                    // 页面固定将 teams[0] 显示为「上半」、teams[1] 显示为「下半」，因此必须保持这两个槽位。
                    let mut top_team = Vec::new();
                    let mut bottom_team = Vec::new();
                    if let Some(battles) = l.get("battles").and_then(|v| v.as_array()) {
                        for (b_pos, b) in battles.iter().enumerate() {
                            let b_idx = b.get("index").and_then(as_u32).unwrap_or(b_pos as u32 + 1);
                            let target = if b_idx == 1 {
                                &mut top_team
                            } else {
                                &mut bottom_team
                            };
                            if let Some(avs) = b
                                .get("avatars")
                                .or_else(|| b.get("teams"))
                                .and_then(|v| v.as_array())
                            {
                                for av in avs {
                                    let id = av
                                        .get("id")
                                        .and_then(as_u32)
                                        .or_else(|| as_u32(av))
                                        .unwrap_or(0);
                                    if id > 0 {
                                        target.push(id);
                                    }
                                }
                            }
                        }
                    }
                    levels.push(LevelInfo {
                        index: u32_of(l, "index"),
                        star: u32_of(l, "star"),
                        teams: vec![top_team, bottom_team],
                    });
                }
            }
            levels.sort_by_key(|lv| lv.index);
            floors.push(FloorInfo {
                index: u32_of(f, "index"),
                star: u32_of(f, "star"),
                max_star: u32_of(f, "max_star"),
                levels,
            });
        }
    }
    floors.sort_by_key(|f| f.index);

    let mut ranks = Vec::new();
    let labels = [
        ("reveal_rank", "出战最多"),
        ("defeat_rank", "击破最多"),
        ("most_kill_rank", "击破最多"),
        ("damage_rank", "最强一击"),
        ("take_damage_rank", "承受伤害"),
        ("damage_take_rank", "承受伤害"),
        ("energy_skill_rank", "元素爆发最多"),
    ];
    for (key, label) in labels {
        if let Some(arr) = data.get(key).and_then(|v| v.as_array()) {
            for item in arr {
                let avatar_id = item
                    .get("avatar_id")
                    .and_then(as_u32)
                    .or_else(|| item.get("id").and_then(as_u32))
                    .unwrap_or(0);
                let value = u32_of(item, "value");
                if avatar_id > 0 {
                    ranks.push(RankEntry {
                        label: label.to_string(),
                        avatar_id,
                        value,
                    });
                }
            }
        }
    }
    if ranks.is_empty() {
        let mut counts: BTreeMap<u32, u32> = BTreeMap::new();
        for f in &floors {
            for l in &f.levels {
                for team in &l.teams {
                    for &id in team {
                        *counts.entry(id).or_insert(0) += 1;
                    }
                }
            }
        }
        let mut v: Vec<(u32, u32)> = counts.into_iter().collect();
        v.sort_by(|a, b| b.1.cmp(&a.1));
        for (id, cnt) in v.into_iter().take(6) {
            ranks.push(RankEntry {
                label: "出场次数".into(),
                avatar_id: id,
                value: cnt,
            });
        }
    }

    // API `max_floor` 返回形如 "12-3"（第 12 层第 3 间）或数字；取层号部分避免把 "12-3" 解析成 123
    let max_floor = data
        .get("max_floor")
        .and_then(|v| match v {
            Value::String(s) => s.split('-').next().and_then(|p| p.trim().parse().ok()),
            Value::Number(n) => n.as_u64().map(|n| n as u32),
            _ => None,
        })
        .unwrap_or_else(|| u32_of(data, "max_floor"));

    let schedule_id = {
        let explicit = u32_of(data, "schedule_id");
        if explicit > 0 {
            explicit
        } else {
            let from_start = data
                .get("start_time")
                .and_then(|v| match v {
                    Value::Number(n) => n.as_i64(),
                    Value::String(s) => s.parse::<i64>().ok(),
                    _ => None,
                })
                .and_then(|ts| chrono::DateTime::from_timestamp(ts, 0))
                .map(|dt| spiral_abyss_schedule_id_for(dt.with_timezone(&cn_tz())));
            from_start.unwrap_or_else(|| {
                let current = current_spiral_abyss_schedule_id();
                if schedule_type == 2 {
                    current.saturating_sub(1).max(1)
                } else {
                    current
                }
            })
        }
    };

    let start_time = ts_str(data, "start_time");
    let end_time = ts_str(data, "end_time");
    Ok(SpiralAbyssReport {
        schedule_id,
        total_battle_times: u32_of(data, "total_battle_times"),
        total_win_times: u32_of(data, "total_win_times"),
        max_floor,
        total_star: u32_of(data, "total_star"),
        start_time,
        end_time,
        schedule_type,
        ranks,
        floors,
    })
}

fn demo_abyss_for(schedule: &SpiralAbyssSchedule) -> SpiralAbyssReport {
    let pool = [
        [10000046, 10000032, 10000029, 10000026],
        [10000089, 10000102, 10000046, 10000027],
        [10000089, 10000079, 10000047, 10000026],
        [10000046, 10000102, 10000032, 10000026],
    ];
    let mut floors = Vec::new();
    for idx in 9..=12u32 {
        let star = if idx < 12 { 9 } else { 9 };
        let mut levels = Vec::new();
        for l in 1..=3u32 {
            let a = pool[((idx + l) as usize) % pool.len()].to_vec();
            let b = pool[((idx + l + 1) as usize) % pool.len()].to_vec();
            levels.push(LevelInfo {
                index: l,
                star: 3,
                teams: vec![a, b],
            });
        }
        floors.push(FloorInfo {
            index: idx,
            star,
            max_star: 9,
            levels,
        });
    }
    let ranks = vec![
        RankEntry {
            label: "出战最多".into(),
            avatar_id: 10000046,
            value: 12,
        },
        RankEntry {
            label: "出战最多".into(),
            avatar_id: 10000089,
            value: 12,
        },
        RankEntry {
            label: "最强一击".into(),
            avatar_id: 10000046,
            value: 358000,
        },
    ];
    SpiralAbyssReport {
        schedule_id: schedule.schedule_id,
        total_battle_times: 34,
        total_win_times: 24,
        max_floor: 12,
        total_star: 36,
        start_time: schedule.start_time.clone(),
        end_time: schedule.end_time.clone(),
        schedule_type: 1,
        ranks,
        floors,
    }
}

pub fn demo_abyss() -> SpiralAbyssReport {
    demo_abyss_for(&spiral_abyss_schedule(current_spiral_abyss_schedule_id()))
}

/// 最近几期演示数据（用于展示往期期数列表与切换效果）。
pub fn demo_abyss_history() -> Vec<SpiralAbyssReport> {
    let current = current_spiral_abyss_schedule_id();
    let mut out = Vec::new();
    for offset in (0..6u32).rev() {
        let id = current.saturating_sub(offset).max(1);
        let mut report = demo_abyss_for(&spiral_abyss_schedule(id));
        report.schedule_type = if offset == 0 { 1 } else { 2 };
        report.total_star = match offset {
            0 => 36,
            1 => 33,
            2 => 36,
            3 => 30,
            4 => 36,
            _ => 27,
        };
        report.total_battle_times = 12 + offset * 2;
        report.total_win_times = (6 + offset).min(report.total_battle_times);
        out.push(report);
    }
    out
}

// ============================================================================
// 幻想真境剧诗 (RoleCombat)
// ============================================================================

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct RoleCombatRound {
    pub round_id: u32,
    pub is_win: bool,
    pub avatars: Vec<u32>,
    pub stars: u32,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct RoleCombatReport {
    pub has_data: bool,
    pub max_round: u32,
    pub finished_round: u32,
    pub total_medal: u32,
    pub heros_count: u32,
    pub schedule_id: u64,
    pub rounds: Vec<RoleCombatRound>,
    pub summary_text: String,
}

pub fn fetch_role_combat(acc: &HoyolabAccount) -> AppResult<RoleCombatReport> {
    let q = acc.query_role_id_server();
    let cn = format!("https://api-takumi-record.mihoyo.com/game_record/app/genshin/api/role_combat?{q}&need_detail=true&active=1");
    let os = format!("https://sg-public-api.hoyolab.com/event/game_record/genshin/api/role_combat?{q}&need_detail=true&active=1");
    let data = acc.get_game_record(&cn, &os)?;
    parse_role_combat(&data)
}

/// 解析米游社 `role_combat` 接口返回的 `data`。
/// 真实结构为 `{ "data": [ { "schedule": {...}, "stat": {...}, "detail": { "rounds_data": [...] } } ] }`，
/// 同时兼容扁平 `detail` / `rounds` 结构。
pub fn parse_role_combat(data: &Value) -> AppResult<RoleCombatReport> {
    // 新版接口顶层 data 是按期数排列的数组，取最近一期有数据的记录
    let entry = data
        .get("data")
        .and_then(|v| v.as_array())
        .and_then(|arr| {
            arr.iter().filter(|e| e.is_object()).max_by_key(|e| {
                let sid = e
                    .get("schedule")
                    .and_then(|s| s.get("schedule_id"))
                    .and_then(as_u32)
                    .unwrap_or(0) as u64;
                let has = e.get("has_data").and_then(|b| b.as_bool()).unwrap_or(false);
                (has, sid)
            })
        })
        .unwrap_or(data);

    let detail = entry
        .get("detail")
        .filter(|v| v.is_object())
        .unwrap_or(entry);
    if detail.is_null() || !detail.is_object() {
        return Err(AppError::Parse("幻想真境剧诗数据为空".into()));
    }
    let mut rounds = Vec::new();
    let candidates = [
        "rounds_data",
        "rounds",
        "round_list",
        "detail_map",
        "floor_list",
    ];
    for key in candidates {
        if let Some(arr) = detail.get(key).and_then(|v| v.as_array()) {
            for (i, r) in arr.iter().enumerate() {
                let avatars: Vec<u32> = r
                    .get("avatars")
                    .or_else(|| r.get("heros"))
                    .or_else(|| r.get("characters"))
                    .and_then(|v| v.as_array())
                    .map(|arr| {
                        arr.iter()
                            .filter_map(|a| {
                                a.get("avatar_id")
                                    .and_then(as_u32)
                                    .or_else(|| a.get("id").and_then(as_u32))
                                    .or_else(|| as_u32(a))
                            })
                            .collect()
                    })
                    .unwrap_or_default();
                let rid = r
                    .get("round_id")
                    .and_then(as_u32)
                    .or_else(|| r.get("id").and_then(as_u32))
                    .unwrap_or(i as u32 + 1);
                let has_medal = r
                    .get("is_get_medal")
                    .and_then(|b| b.as_bool())
                    .unwrap_or(false);
                let is_win = r
                    .get("is_win")
                    .and_then(|b| b.as_bool())
                    .unwrap_or(!avatars.is_empty() || rid > 0);
                let stars =
                    u32_of(r, "star") + u32_of(r, "tarot_star") + if has_medal { 1 } else { 0 };
                rounds.push(RoleCombatRound {
                    round_id: rid,
                    is_win,
                    avatars,
                    stars,
                });
            }
            if !rounds.is_empty() {
                break;
            }
        }
    }
    rounds.sort_by_key(|r| r.round_id);

    let stat = entry
        .get("stat")
        .or_else(|| detail.get("stat"))
        .or_else(|| detail.get("summary"))
        .unwrap_or(&Value::Null);
    let schedule_id = detail
        .get("schedule_id")
        .and_then(|v| v.as_u64())
        .or_else(|| {
            entry
                .get("schedule")
                .and_then(|s| s.get("schedule_id"))
                .and_then(|v| v.as_u64())
        })
        .or_else(|| entry.get("schedule_id").and_then(|v| v.as_u64()))
        .or_else(|| data.get("schedule_id").and_then(|v| v.as_u64()))
        .unwrap_or(0);

    let finished_round = stat
        .get("max_round_id")
        .and_then(as_u32)
        .or_else(|| entry.get("finished_round").and_then(as_u32))
        .unwrap_or(rounds.len() as u32);

    let difficulty_id = stat.get("difficulty_id").and_then(as_u32).unwrap_or(0);
    // 剧诗各难度总幕数：简单/普通 8 幕、困难/卓越 10 幕、月谕 12 幕
    let max_round = detail
        .get("max_round_num")
        .and_then(as_u32)
        .or_else(|| detail.get("max_round").and_then(as_u32))
        .unwrap_or_else(|| match difficulty_id {
            1 | 2 => 8,
            3 | 4 => 10,
            5 => 12,
            _ => (rounds.len() as u32).max(finished_round).max(1),
        })
        .max(finished_round);

    let total_medal = stat
        .get("medal_num")
        .and_then(as_u32)
        .or_else(|| detail.get("medal_num").and_then(as_u32))
        .or_else(|| entry.get("medal_num").and_then(as_u32))
        .unwrap_or_else(|| rounds.iter().filter(|r| r.stars > 0).count() as u32);

    // 参演角色数：真实接口没有 `hero_num` 字段，统计各幕去重后的出场角色数
    let explicit_heroes = stat
        .get("hero_num")
        .and_then(as_u32)
        .or_else(|| detail.get("heros_num").and_then(as_u32));
    let heros_count = explicit_heroes.unwrap_or_else(|| {
        let mut set = std::collections::BTreeSet::new();
        for r in &rounds {
            for &id in &r.avatars {
                if id > 0 {
                    set.insert(id);
                }
            }
        }
        set.len() as u32
    });

    let summary_text = format!(
        "完成幕数 {finished_round}/{max_round} · 参演角色 {heros_count} · 奖章 {total_medal}"
    );
    Ok(RoleCombatReport {
        has_data: !rounds.is_empty() || heros_count > 0 || finished_round > 0,
        max_round,
        finished_round,
        total_medal,
        heros_count,
        schedule_id,
        rounds,
        summary_text,
    })
}

pub fn demo_role_combat() -> RoleCombatReport {
    let pool = [
        10000046, 10000102, 10000089, 10000032, 10000047, 10000041, 10000026, 10000027,
    ];
    let mut rounds = Vec::new();
    for r in 1..=10u32 {
        let a = (r as usize) % pool.len();
        rounds.push(RoleCombatRound {
            round_id: r,
            is_win: r != 7,
            avatars: vec![
                pool[a],
                pool[(a + 1) % pool.len()],
                pool[(a + 3) % pool.len()],
                pool[(a + 4) % pool.len()],
            ],
            stars: if r % 3 == 0 { 2 } else { 1 },
        });
    }
    RoleCombatReport {
        has_data: true,
        max_round: 12,
        finished_round: 10,
        total_medal: 8,
        heros_count: 22,
        schedule_id: 42,
        rounds,
        summary_text: "完成幕数 10/12 · 参演角色 22 · 奖章 8（演示数据）".into(),
    }
}

// ============================================================================
// 幽境危战 (HardChallenge)
// ============================================================================

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct HardChallengeLevel {
    pub id: u32,
    pub difficulty_name: String,
    pub best_time_ms: i64,
    pub passed: bool,
    pub challenge_char_ids: Vec<u32>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct HardChallengeReport {
    pub schedule_id: u32,
    pub has_data: bool,
    pub difficulties: Vec<HardChallengeLevel>,
    pub summary: String,
}

pub fn fetch_hard_challenge(acc: &HoyolabAccount) -> AppResult<HardChallengeReport> {
    let q = acc.query_role_id_server();
    let cn = format!("https://api-takumi-record.mihoyo.com/game_record/app/genshin/api/hard_challenge?{q}&need_detail=true");
    let os = format!("https://sg-public-api.hoyolab.com/event/game_record/genshin/api/hard_challenge?{q}&need_detail=true");
    let data = acc.get_game_record(&cn, &os)?;
    Ok(parse_hard_challenge(&data))
}

/// 解析米游社 `hard_challenge` 接口返回的 `data`。
/// 真实结构：`{ "data": [ { "schedule": { "schedule_id": N }, "single": { "has_data": true, "best": {...}, "challenge": [...] }, "mp": {...} } ] }`。
/// 同时兼容旧版扁平 `difficulties` / `list` 结构。
pub fn parse_hard_challenge(data: &Value) -> HardChallengeReport {
    let entry = data.get("data").and_then(|v| v.as_array()).and_then(|arr| {
        arr.iter().filter(|e| e.is_object()).max_by_key(|e| {
            let sid = e
                .get("schedule")
                .and_then(|s| s.get("schedule_id"))
                .and_then(as_u32)
                .unwrap_or(0);
            let has = e
                .get("single")
                .and_then(|s| s.get("has_data"))
                .and_then(|b| b.as_bool())
                .unwrap_or(false);
            (has, sid)
        })
    });

    let (body, schedule_id) = if let Some(entry) = entry {
        let sid = entry
            .get("schedule")
            .and_then(|s| s.get("schedule_id"))
            .and_then(as_u32)
            .unwrap_or(0);
        // 单人挑战记录优先（对齐原版最高难度判定，联机模式仅在单人无记录时回退）
        let single = entry.get("single").filter(|v| v.is_object());
        let use_single = single
            .and_then(|s| s.get("has_data"))
            .and_then(|b| b.as_bool())
            .unwrap_or(false)
            || single
                .and_then(|s| s.get("challenge"))
                .and_then(|c| c.as_array())
                .is_some_and(|arr| !arr.is_empty());
        let src = if use_single {
            single
        } else {
            entry.get("mp").filter(|v| v.is_object()).or(single)
        };
        (src.unwrap_or(entry), sid)
    } else {
        let body = data.get("data").filter(|v| v.is_object()).unwrap_or(data);
        let sid = body.get("schedule_id").and_then(as_u32).unwrap_or(0);
        (body, sid)
    };

    let mut levels = Vec::new();

    // 真实接口：单人 `challenge` 数组保存各关卡挑战记录（`name` 关卡/怪物名，`second` 用时秒，`teams` 阵容）
    if let Some(arr) = body.get("challenge").and_then(|v| v.as_array()) {
        for (idx, item) in arr.iter().enumerate() {
            let secs = i64_of(item, "second").max(0);
            let ms = secs * 1000;
            let id = item.get("id").and_then(as_u32).unwrap_or(idx as u32 + 1);
            let name = str_of(item, &["name", "difficulty_name", "title"]);
            let ids: Vec<u32> = item
                .get("teams")
                .or_else(|| item.get("avatars"))
                .or_else(|| item.get("characters"))
                .and_then(|v| v.as_array())
                .map(|arr| {
                    arr.iter()
                        .filter_map(|c| {
                            c.get("avatar_id")
                                .and_then(as_u32)
                                .or_else(|| c.get("id").and_then(as_u32))
                                .or_else(|| as_u32(c))
                        })
                        .collect()
                })
                .unwrap_or_default();
            levels.push(HardChallengeLevel {
                id,
                difficulty_name: if name.is_empty() {
                    format!("关卡 {}", idx + 1)
                } else {
                    name
                },
                best_time_ms: ms,
                passed: ms > 0,
                challenge_char_ids: ids,
            });
        }
    }

    // 兼容旧版扁平嵌套结构
    for key in ["difficulties", "difficulty_list", "levels", "list"] {
        if levels.is_empty() {
            if let Some(arr) = body.get(key).and_then(|v| v.as_array()) {
                for item in arr {
                    let id = item
                        .get("id")
                        .and_then(as_u32)
                        .or_else(|| item.get("difficulty").and_then(as_u32))
                        .unwrap_or(levels.len() as u32 + 1);
                    let dname = {
                        let s = str_of(item, &["name", "difficulty_name", "title"]);
                        if s.is_empty() {
                            format!("难度 {}", id)
                        } else {
                            s
                        }
                    };
                    let best_ms = i64_of(item, "best_time_ms")
                        .max((i64_of(item, "best_time") + i64_of(item, "second")) * 1000);
                    let passed = item
                        .get("is_passed")
                        .or_else(|| item.get("passed"))
                        .and_then(|b| b.as_bool())
                        .unwrap_or(best_ms > 0);
                    let ids: Vec<u32> = item
                        .get("avatars")
                        .or_else(|| item.get("characters"))
                        .and_then(|v| v.as_array())
                        .map(|arr| {
                            arr.iter()
                                .filter_map(|c| {
                                    c.get("avatar_id")
                                        .and_then(as_u32)
                                        .or_else(|| c.get("id").and_then(as_u32))
                                        .or_else(|| as_u32(c))
                                })
                                .collect()
                        })
                        .unwrap_or_default();
                    levels.push(HardChallengeLevel {
                        id,
                        difficulty_name: dname,
                        best_time_ms: best_ms,
                        passed,
                        challenge_char_ids: ids,
                    });
                }
            }
        }
    }

    // 最高通关难度来自 `best.difficulty`（1 普通 2 进阶 3 困难 4 险恶 5 无畏 6 绝境）
    let best_diff = body
        .get("best")
        .and_then(|b| b.get("difficulty"))
        .and_then(as_u32)
        .unwrap_or(0);
    let summary = if levels.is_empty() {
        format!("本期幽境危战（排期 #{schedule_id}）：暂无挑战记录")
    } else {
        let diff_label = match best_diff {
            1 => "普通",
            2 => "进阶",
            3 => "困难",
            4 => "险恶",
            5 => "无畏",
            6 => "绝境",
            _ => "",
        };
        if diff_label.is_empty() {
            format!(
                "本期排期 #{schedule_id} · 已记录 {} 个关卡挑战成绩",
                levels.len()
            )
        } else {
            format!(
                "本期排期 #{schedule_id} · 最高通关难度：{diff_label} · 已记录 {} 个关卡成绩",
                levels.len()
            )
        }
    };
    HardChallengeReport {
        schedule_id,
        has_data: !levels.is_empty() || best_diff > 0,
        difficulties: levels,
        summary,
    }
}

pub fn demo_hard_challenge() -> HardChallengeReport {
    let names = ["简单", "普通", "困难", "险恶", "无畏", "绝境"];
    let mut levels = Vec::new();
    for (i, n) in names.iter().enumerate() {
        let i = i as u32 + 1;
        levels.push(HardChallengeLevel {
            id: i,
            difficulty_name: n.to_string(),
            best_time_ms: if i <= 5 {
                (40 + i * 12) as i64 * 1000
            } else {
                0
            },
            passed: i <= 5,
            challenge_char_ids: if i <= 5 {
                vec![10000046, 10000102, 10000032]
            } else {
                vec![]
            },
        });
    }
    HardChallengeReport {
        schedule_id: 101,
        has_data: true,
        difficulties: levels,
        summary: "本期排期 #101 · 已通过 5 / 6 难度（演示数据）".into(),
    }
}

// ============================================================================
// 旅行者的札记 (Ledger)
// ============================================================================

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct LedgerBreakdown {
    pub label: String,
    pub num: i64,
    pub percent: f64,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct LedgerReport {
    pub month: u32,
    pub current_primogem: i64,
    pub current_mora: i64,
    /// 今日原石收入（来自真实接口 `day_data.current_primogems`）
    #[serde(default)]
    pub day_primogem: i64,
    /// 今日摩拉收入（来自真实接口 `day_data.current_mora`）
    #[serde(default)]
    pub day_mora: i64,
    pub primogem_rate: String,
    pub mora_rate: String,
    pub breakdown: Vec<LedgerBreakdown>,
}

pub fn fetch_ledger_month(acc: &HoyolabAccount, month: u32) -> AppResult<LedgerReport> {
    let uid = &acc.uid;
    let region = acc.region();
    let cn = format!("https://hk4e-api.mihoyo.com/event/ys_ledger/monthInfo?month={month}&bind_uid={uid}&bind_region={region}&bbs_presentation_style=fullscreen&bbs_auth_required=true&utm_source=bbs&utm_medium=mys&utm_campaign=icon");
    let os = format!("https://sg-hk4e-api.hoyolab.com/event/ysledgeros/month_info?month={month}&region={region}&uid={uid}&lang=zh-cn");
    let data = acc.get_game_record(&cn, &os)?;
    Ok(parse_ledger(&data, month))
}

/// 解析旅行者札记接口（按原版 `Ledger.cs`：`day_data` / `month_data` 嵌套结构）。
fn parse_ledger(data: &Value, month: u32) -> LedgerReport {
    if let Some(month_data) = data.get("month_data").filter(|v| v.is_object()) {
        let day_data = data.get("day_data").unwrap_or(&Value::Null);
        let current_primogem = i64_of(month_data, "current_primogems");
        let current_mora = i64_of(month_data, "current_mora");
        let day_primogem = i64_of(day_data, "current_primogems");
        let day_mora = i64_of(day_data, "current_mora");
        let rate_fmt = |key: &str| -> String {
            let v = i64_of(month_data, key);
            if v != 0 {
                format!("{v}%")
            } else {
                String::new()
            }
        };
        let mut breakdown = Vec::new();
        if let Some(arr) = month_data.get("group_by").and_then(|v| v.as_array()) {
            for item in arr {
                let label = str_of(item, &["action", "name"]);
                let num = i64_of(item, "num");
                let percent = f64_of(item, "percent");
                if !label.is_empty() && num != 0 {
                    breakdown.push(LedgerBreakdown {
                        label,
                        num,
                        percent,
                    });
                }
            }
        }
        let api_month = data
            .get("month")
            .and_then(|v| v.as_u64())
            .map(|m| m as u32)
            .unwrap_or(month);
        return LedgerReport {
            month: if api_month == 0 { month } else { api_month },
            current_primogem,
            current_mora,
            day_primogem,
            day_mora,
            primogem_rate: rate_fmt("primogems_rate"),
            mora_rate: rate_fmt("mora_rate"),
            breakdown,
        };
    }

    // 兼容旧格式（summary / current_primogem 扁平结构）
    let sum = data
        .get("summary")
        .filter(|v| v.is_object())
        .unwrap_or(data);
    let current_primogem = i64_of(sum, "current_primogem");
    let current_mora = i64_of(sum, "current_mora");
    let primogem_rate = str_of(sum, &["primogem_rate"]);
    let mora_rate = str_of(sum, &["mora_rate"]);

    let mut breakdown = Vec::new();
    for container in [
        data.get("ledger"),
        data.get("detail"),
        data.get("list"),
        Some(sum),
        Some(data),
    ]
    .into_iter()
    .flatten()
    {
        if let Some(arr) = container
            .as_array()
            .or_else(|| container.get("list").and_then(|l| l.as_array()))
            .or_else(|| container.get("data").and_then(|l| l.as_array()))
        {
            for item in arr {
                let label = str_of(item, &["action", "name", "label", "title"]);
                let num = i64_of(item, "num") + i64_of(item, "count") + i64_of(item, "value");
                let percent = f64_of(item, "percent");
                if !label.is_empty() && num != 0 {
                    breakdown.push(LedgerBreakdown {
                        label,
                        num,
                        percent,
                    });
                }
            }
            if !breakdown.is_empty() {
                break;
            }
        }
    }

    LedgerReport {
        month,
        current_primogem,
        current_mora,
        day_primogem: 0,
        day_mora: 0,
        primogem_rate,
        mora_rate,
        breakdown,
    }
}

pub fn demo_ledger() -> LedgerReport {
    LedgerReport {
        month: 12,
        current_primogem: 6218,
        current_mora: 5_390_348,
        day_primogem: 0,
        day_mora: 0,
        primogem_rate: "12%".into(),
        mora_rate: "8%".into(),
        breakdown: vec![
            LedgerBreakdown {
                label: "每日活跃".into(),
                num: 1800,
                percent: 28.9,
            },
            LedgerBreakdown {
                label: "游戏内任务".into(),
                num: 1650,
                percent: 26.5,
            },
            LedgerBreakdown {
                label: "邮件奖励".into(),
                num: 1300,
                percent: 20.9,
            },
            LedgerBreakdown {
                label: "探索与秘境".into(),
                num: 800,
                percent: 12.9,
            },
            LedgerBreakdown {
                label: "深境螺旋等玩法".into(),
                num: 668,
                percent: 10.8,
            },
        ],
    }
}

// ============================================================================
// 活动日历（复刻原版 ActCalendar.cs / CardPool.cs / Act.cs 等模型）
// ============================================================================

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct CalendarActivity {
    pub name: String,
    pub activity_type: String,
    pub start_time: String,
    pub end_time: String,
    pub desc: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct CardPoolItemView {
    pub id: u32,
    pub name: String,
    pub icon: String,
    pub rarity: u32,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ActCardPool {
    pub pool_id: i64,
    pub version_name: String,
    pub pool_name: String,
    pub pool_type: i32,
    pub items: Vec<CardPoolItemView>,
    pub start_timestamp: i64,
    pub end_timestamp: i64,
    pub countdown_seconds: i64,
    pub pool_status: i32,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ActRewardItem {
    pub name: String,
    pub icon: String,
    pub num: i32,
    pub rarity: u32,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ActDetail {
    pub has_detail: bool,
    pub is_unlock: bool,
    pub max_star: i32,
    pub total_star: i32,
    pub max_round_id: i32,
    pub sub_end_timestamp: i64,
    pub sub_x: i32,
    pub sub_y: i32,
    pub explore_percent: i32,
    pub progress: i32,
    pub total: i32,
    pub left: i32,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ActEntry {
    pub id: i64,
    pub name: String,
    pub act_type: String,
    pub start_timestamp: i64,
    pub end_timestamp: i64,
    pub countdown_seconds: i64,
    pub status: i32,
    pub desc: String,
    pub rewards: Vec<ActRewardItem>,
    pub detail: ActDetail,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ActCalendarData {
    /// 拉取时刻的 Unix 秒时间戳，用于根据 `countdown_seconds` 推算剩余时间。
    pub fetched_at: i64,
    pub pools: Vec<ActCardPool>,
    pub acts: Vec<ActEntry>,
}

impl ActCalendarData {
    /// 当前剩余秒数：优先按「拉取时刻 + 接口 countdown_seconds」推算，否则按结束时间推算。
    pub fn remaining_seconds(&self, countdown_seconds: i64, end_timestamp: i64) -> i64 {
        let now = chrono::Utc::now().timestamp();
        if countdown_seconds > 0 {
            (self.fetched_at + countdown_seconds - now).max(0)
        } else if end_timestamp > 0 {
            (end_timestamp - now).max(0)
        } else {
            0
        }
    }

    /// 转换为终局页「活动日历」表格使用的精简行数据。
    pub fn to_activities(&self) -> Vec<CalendarActivity> {
        self.acts
            .iter()
            .map(|a| CalendarActivity {
                name: a.name.clone(),
                activity_type: act_type_label(&a.act_type),
                start_time: format_short_ts(a.start_timestamp),
                end_time: format_short_ts(a.end_timestamp),
                desc: a.desc.clone(),
            })
            .collect()
    }
}

fn format_short_ts(ts: i64) -> String {
    if ts <= 0 {
        return String::new();
    }
    chrono::DateTime::from_timestamp(ts, 0)
        .map(|d| {
            d.with_timezone(&chrono::Local)
                .format("%Y-%m-%d %H:%M")
                .to_string()
        })
        .unwrap_or_default()
}

fn act_type_label(act_type: &str) -> String {
    let t = act_type.to_lowercase();
    if t.contains("tower") {
        "深境螺旋".into()
    } else if t.contains("rolecombat") {
        "幻想真境剧诗".into()
    } else if t.contains("hardchallenge") {
        "幽境危战".into()
    } else if t.contains("double") {
        "双倍活动".into()
    } else if t.contains("explore") {
        "探索活动".into()
    } else if t.contains("liben") {
        "版本活动".into()
    } else if t.contains("signin") {
        "每日签到".into()
    } else {
        "活动".into()
    }
}

/// 将原版 `ActType` 枚举的数字/字符串统一成字符串类型名。
fn act_type_from_value(v: Option<&Value>) -> String {
    match v {
        Some(Value::String(s)) if !s.is_empty() => s.clone(),
        Some(Value::Number(n)) => match n.as_i64().unwrap_or(0) {
            1 => "ActTypeSignIn".into(),
            2 => "ActTypeDouble".into(),
            3 => "ActTypeExplore".into(),
            4 => "ActTypeLiBen".into(),
            5 => "ActTypeTower".into(),
            6 => "ActTypeRoleCombat".into(),
            10 => "ActTypeHardChallenge".into(),
            100 => "ActTypeOther".into(),
            other => format!("ActType{other}"),
        },
        _ => String::new(),
    }
}

/// 解析 `rarity`（兼容数字 5/4/3 与 `QUALITY_ORANGE` 等字符串枚举）。
fn parse_rarity_value(v: Option<&Value>) -> u32 {
    match v {
        Some(Value::Number(n)) => n.as_u64().map(|x| x as u32).unwrap_or(0),
        Some(Value::String(s)) => {
            if let Ok(x) = s.trim().parse::<u32>() {
                return x;
            }
            let u = s.to_uppercase();
            if u.contains("ORANGE") || u.contains("RED") || u.contains("GOLD") {
                5
            } else if u.contains("PURPLE") {
                4
            } else if u.contains("BLUE") {
                3
            } else if u.contains("GREEN") {
                2
            } else {
                1
            }
        }
        _ => 0,
    }
}

fn parse_pool_item(item: &Value) -> Option<CardPoolItemView> {
    if item
        .get("is_invisible")
        .and_then(|v| v.as_bool())
        .unwrap_or(false)
    {
        return None;
    }
    let name = str_of(item, &["name"]);
    let id = u32_of(item, "id");
    if name.is_empty() && id == 0 {
        return None;
    }
    Some(CardPoolItemView {
        id,
        name,
        icon: str_of(item, &["icon"]),
        rarity: parse_rarity_value(item.get("rarity")),
    })
}

/// 解析原版 `ActCalendar` 响应（`avatar_card_pool_list` / `weapon_card_pool_list` /
/// `mixed_card_pool_list` 与 `fixed_act_list` / `act_list`）。
pub fn parse_act_calendar_data(data: &Value) -> ActCalendarData {
    let fetched_at = chrono::Utc::now().timestamp();
    let mut pools = Vec::new();
    for key in [
        "avatar_card_pool_list",
        "weapon_card_pool_list",
        "mixed_card_pool_list",
    ] {
        if let Some(arr) = data.get(key).and_then(|v| v.as_array()) {
            for pool in arr {
                let pool_type = i64_of(pool, "pool_type") as i32;
                let mut items = Vec::new();
                for subkey in ["avatars", "weapon", "weapons"] {
                    if let Some(list) = pool.get(subkey).and_then(|v| v.as_array()) {
                        for it in list {
                            if let Some(view) = parse_pool_item(it) {
                                items.push(view);
                            }
                        }
                    }
                }
                let pool_name = str_of(pool, &["pool_name"]);
                if pool_name.is_empty() && items.is_empty() {
                    continue;
                }
                pools.push(ActCardPool {
                    pool_id: i64_of(pool, "pool_id"),
                    version_name: str_of(pool, &["version_name"]),
                    pool_name,
                    pool_type,
                    items,
                    start_timestamp: i64_of(pool, "start_timestamp"),
                    end_timestamp: i64_of(pool, "end_timestamp"),
                    countdown_seconds: i64_of(pool, "countdown_seconds"),
                    pool_status: i64_of(pool, "pool_status") as i32,
                });
            }
        }
    }

    let mut acts = Vec::new();
    for key in ["fixed_act_list", "act_list"] {
        if let Some(arr) = data.get(key).and_then(|v| v.as_array()) {
            for a in arr {
                let mut detail = ActDetail::default();
                let mut act_type = act_type_from_value(a.get("type"));

                if let Some(d) = a.get("tower_detail").filter(|v| v.is_object()) {
                    if act_type.is_empty() {
                        act_type = "ActTypeTower".into();
                    }
                    detail.has_detail = true;
                    detail.is_unlock = d.get("is_unlock").and_then(|v| v.as_bool()).unwrap_or(true);
                    detail.max_star = i64_of(d, "max_star") as i32;
                    detail.total_star = i64_of(d, "total_star") as i32;
                }
                if let Some(d) = a.get("role_combat_detail").filter(|v| v.is_object()) {
                    if act_type.is_empty() {
                        act_type = "ActTypeRoleCombat".into();
                    }
                    detail.has_detail = true;
                    detail.is_unlock = d.get("is_unlock").and_then(|v| v.as_bool()).unwrap_or(true);
                    detail.max_round_id = i64_of(d, "max_round_id") as i32;
                }
                if let Some(d) = a.get("hard_challenge_detail").filter(|v| v.is_object()) {
                    if act_type.is_empty() {
                        act_type = "ActTypeHardChallenge".into();
                    }
                    detail.has_detail = true;
                    detail.is_unlock = d.get("is_unlock").and_then(|v| v.as_bool()).unwrap_or(true);
                    if let Some(sub) = d.get("sub").filter(|v| v.is_object()) {
                        let secs = i64_of(sub, "seconds");
                        detail.sub_end_timestamp = if secs > 0 { fetched_at + secs } else { 0 };
                        detail.sub_x = i64_of(sub, "x") as i32;
                        detail.sub_y = i64_of(sub, "y") as i32;
                    }
                }
                if let Some(d) = a.get("double_detail").filter(|v| v.is_object()) {
                    if act_type.is_empty() {
                        act_type = "ActTypeDouble".into();
                    }
                    detail.has_detail = true;
                    detail.left = i64_of(d, "left") as i32;
                    detail.total = i64_of(d, "total") as i32;
                }
                if let Some(d) = a.get("explore_detail").filter(|v| v.is_object()) {
                    if act_type.is_empty() {
                        act_type = "ActTypeExplore".into();
                    }
                    detail.has_detail = true;
                    detail.explore_percent = i64_of(d, "explore_percent") as i32;
                }
                if let Some(d) = a.get("liben_detail").filter(|v| v.is_object()) {
                    if act_type.is_empty() {
                        act_type = "ActTypeLiBen".into();
                    }
                    detail.has_detail = true;
                    detail.progress = i64_of(d, "progress") as i32;
                    detail.total = i64_of(d, "total") as i32;
                }
                if let Some(d) = a.get("sign_in_detail").filter(|v| v.is_object()) {
                    if act_type.is_empty() {
                        act_type = "ActTypeSignIn".into();
                    }
                    detail.has_detail = true;
                    detail.progress = i64_of(d, "progress") as i32;
                    detail.total = i64_of(d, "total") as i32;
                }

                let mut rewards = Vec::new();
                if let Some(arr) = a.get("reward_list").and_then(|v| v.as_array()) {
                    for r in arr {
                        rewards.push(ActRewardItem {
                            name: str_of(r, &["name"]),
                            icon: str_of(r, &["icon"]),
                            num: i64_of(r, "num") as i32,
                            rarity: parse_rarity_value(r.get("rarity")),
                        });
                    }
                }

                let name = str_of(a, &["name"]);
                if name.is_empty() {
                    continue;
                }
                acts.push(ActEntry {
                    id: i64_of(a, "id"),
                    name,
                    act_type,
                    start_timestamp: i64_of(a, "start_timestamp"),
                    end_timestamp: i64_of(a, "end_timestamp"),
                    countdown_seconds: i64_of(a, "countdown_seconds"),
                    status: i64_of(a, "status") as i32,
                    desc: str_of(a, &["desc", "description"]),
                    rewards,
                    detail,
                });
            }
        }
    }

    ActCalendarData {
        fetched_at,
        pools,
        acts,
    }
}

/// 获取完整活动日历（卡池排期 + 活动列表），与原版 `GameRecordClient.GetActCalendarAsync` 一致：
/// POST JSON `{"role_id": uid, "server": region}` + Gen2 DS (X4)。
pub fn fetch_act_calendar_data(acc: &HoyolabAccount) -> AppResult<ActCalendarData> {
    let body = serde_json::json!({
        "role_id": acc.uid,
        "server": acc.region(),
    });
    let data = acc.post_game_record(
        "https://api-takumi-record.mihoyo.com/game_record/app/genshin/api/act_calendar",
        "https://bbs-api-os.hoyolab.com/game_record/app/genshin/api/act_calendar",
        &body,
        &[],
    )?;
    Ok(parse_act_calendar_data(&data))
}

/// 兼容旧调用：仅返回活动日历表格行。
pub fn fetch_act_calendar(acc: &HoyolabAccount) -> AppResult<Vec<CalendarActivity>> {
    Ok(fetch_act_calendar_data(acc)?.to_activities())
}

fn demo_pool_items(names: &[&str], is_weapon: bool) -> Vec<CardPoolItemView> {
    let store = crate::metadata::MetadataStore::get();
    names
        .iter()
        .filter_map(|n| {
            if is_weapon {
                store.weapon_by_name(n).map(|w| CardPoolItemView {
                    id: w.id,
                    name: w.name.clone(),
                    icon: format!("https://enka.network/ui/{}.png", w.icon_file),
                    rarity: w.rarity,
                })
            } else {
                store.avatar_by_name(n).map(|a| CardPoolItemView {
                    id: a.id,
                    name: a.name.clone(),
                    icon: format!("https://enka.network/ui/{}.png", a.icon_file),
                    rarity: a.rarity,
                })
            }
        })
        .collect()
}

fn demo_reward(name: &str, item_id: u32, num: i32) -> ActRewardItem {
    ActRewardItem {
        name: name.into(),
        icon: format!("https://enka.network/ui/UI_ItemIcon_{item_id}.png"),
        num,
        rarity: 5,
    }
}

/// 演示用活动日历（时间基于当前时刻动态生成，卡池与活动内容对应原版截图示例）。
pub fn demo_act_calendar() -> ActCalendarData {
    let now = chrono::Utc::now().timestamp();
    let day = 86_400i64;
    let hour = 3_600i64;
    let mk_act = |id: i64,
                  name: &str,
                  act_type: &str,
                  start_offset: i64,
                  end_offset: i64,
                  status: i32,
                  desc: &str,
                  rewards: Vec<ActRewardItem>,
                  detail: ActDetail| ActEntry {
        id,
        name: name.into(),
        act_type: act_type.into(),
        start_timestamp: now + start_offset,
        end_timestamp: now + end_offset,
        countdown_seconds: end_offset.max(0),
        status,
        desc: desc.into(),
        rewards,
        detail,
    };

    let pools = vec![
        ActCardPool {
            pool_id: 1,
            version_name: "7.3".into(),
            pool_name: "角色活动祈愿".into(),
            pool_type: 1,
            items: demo_pool_items(&["芙宁娜", "胡桃", "莱欧斯利", "砂糖"], false),
            start_timestamp: now - 9 * day,
            end_timestamp: now + (10 * day + 23 * hour),
            countdown_seconds: 10 * day + 23 * hour,
            pool_status: 2,
        },
        ActCardPool {
            pool_id: 2,
            version_name: "7.3".into(),
            pool_name: "角色活动祈愿 - 2".into(),
            pool_type: 1,
            items: demo_pool_items(&["那维莱特", "芙宁娜", "莱欧斯利", "砂糖"], false),
            start_timestamp: now - 9 * day,
            end_timestamp: now + (10 * day + 23 * hour),
            countdown_seconds: 10 * day + 23 * hour,
            pool_status: 2,
        },
        ActCardPool {
            pool_id: 3,
            version_name: "7.3".into(),
            pool_name: "武器活动祈愿".into(),
            pool_type: 2,
            items: demo_pool_items(
                &[
                    "静水流涌之辉",
                    "护摩之杖",
                    "祭礼剑",
                    "匣里灭辰",
                    "西风长枪",
                    "流浪乐章",
                ],
                true,
            ),
            start_timestamp: now - 9 * day,
            end_timestamp: now + (10 * day + 23 * hour),
            countdown_seconds: 10 * day + 23 * hour,
            pool_status: 2,
        },
    ];

    let acts = vec![
        mk_act(
            101,
            "渊月螺旋",
            "ActTypeTower",
            -5 * day,
            21 * day + 9 * hour,
            2,
            "深境螺旋第 12 期",
            vec![demo_reward("原石", 201, 800)],
            ActDetail {
                has_detail: true,
                is_unlock: true,
                max_star: 36,
                total_star: 18,
                ..Default::default()
            },
        ),
        mk_act(
            102,
            "幻想真境剧诗",
            "ActTypeRoleCombat",
            -20 * day,
            6 * day + 9 * hour,
            2,
            "幻想真境剧诗",
            vec![demo_reward("原石", 201, 1000)],
            ActDetail {
                has_detail: true,
                is_unlock: true,
                max_round_id: 0,
                ..Default::default()
            },
        ),
        mk_act(
            103,
            "幽境危战 · 霜锋之役",
            "ActTypeHardChallenge",
            -2 * day,
            30 * day,
            2,
            "幽境危战高难挑战",
            vec![demo_reward("原石", 201, 450)],
            ActDetail {
                has_detail: true,
                is_unlock: true,
                sub_end_timestamp: now + 7 * day + 9 * hour,
                sub_x: 1200,
                sub_y: 1200,
                ..Default::default()
            },
        ),
        mk_act(
            104,
            "详寻殊异之理",
            "ActTypeOther",
            -6 * day,
            2 * day + 9 * hour,
            2,
            "版本主题活动",
            vec![demo_reward("原石", 201, 420)],
            ActDetail::default(),
        ),
        mk_act(
            105,
            "铸境研炼 · 奕思巧战",
            "ActTypeOther",
            -5 * day,
            32 * day + 12 * hour,
            2,
            "七圣召唤铸境研炼活动",
            vec![demo_reward("摩拉", 202, 8000)],
            ActDetail::default(),
        ),
        mk_act(
            106,
            "地脉移涌",
            "ActTypeDouble",
            -2 * day,
            6 * day + 9 * hour,
            2,
            "挑战地脉衍出消耗原粹树脂享双倍奖励",
            vec![demo_reward("原石", 201, 60)],
            ActDetail {
                has_detail: true,
                left: 3,
                total: 3,
                ..Default::default()
            },
        ),
    ];

    ActCalendarData {
        fetched_at: now,
        pools,
        acts,
    }
}

pub fn demo_calendar() -> Vec<CalendarActivity> {
    demo_act_calendar().to_activities()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn parses_real_ledger_day_and_month_data_shape() {
        let data = json!({
            "uid": 104430566,
            "region": "cn_gf01",
            "month": 12,
            "day_data": {
                "current_primogems": 120,
                "current_mora": 45000,
                "last_primogems": 60,
                "last_mora": 30000
            },
            "month_data": {
                "current_primogems": 6218,
                "current_mora": 5390348,
                "last_primogems": 5000,
                "last_mora": 4000000,
                "primogems_rate": 24,
                "mora_rate": 35,
                "group_by": [
                    { "action": "每日活跃", "action_id": 1, "num": 1800, "percent": 28 },
                    { "action": "深境螺旋", "action_id": 2, "num": 800, "percent": 13 }
                ]
            }
        });
        let report = parse_ledger(&data, 1);
        assert_eq!(report.month, 12);
        assert_eq!(report.current_primogem, 6218);
        assert_eq!(report.current_mora, 5_390_348);
        assert_eq!(report.day_primogem, 120);
        assert_eq!(report.day_mora, 45_000);
        assert_eq!(report.primogem_rate, "24%");
        assert_eq!(report.mora_rate, "35%");
        assert_eq!(report.breakdown.len(), 2);
        assert_eq!(report.breakdown[0].label, "每日活跃");
        assert_eq!(report.breakdown[0].num, 1800);
    }

    #[test]
    fn parses_real_act_calendar_shape_with_pools_and_acts() {
        let data = json!({
            "avatar_card_pool_list": [{
                "pool_id": 101,
                "version_name": "7.3",
                "pool_name": "角色活动祈愿",
                "pool_type": 1,
                "avatars": [
                    { "id": 10000089, "name": "芙宁娜", "icon": "https://example/furina.png", "rarity": 5, "element": "Water", "is_invisible": false },
                    { "id": 10000046, "name": "胡桃", "icon": "https://example/hutao.png", "rarity": 5, "element": "Fire", "is_invisible": false },
                    { "id": 99999999, "name": "隐藏角色", "icon": "", "rarity": 4, "is_invisible": true }
                ],
                "weapon": [],
                "start_timestamp": 1797462000i64,
                "end_timestamp": 1799152740i64,
                "countdown_seconds": 942300,
                "pool_status": 2
            }],
            "weapon_card_pool_list": [{
                "pool_id": 102,
                "version_name": "7.3",
                "pool_name": "武器活动祈愿",
                "pool_type": 2,
                "avatars": [],
                "weapon": [
                    { "id": 11515, "name": "静水流涌之辉", "icon": "https://example/sword.png", "rarity": 5 }
                ],
                "start_timestamp": 1797462000i64,
                "end_timestamp": 1799152740i64,
                "countdown_seconds": 942300,
                "pool_status": 2
            }],
            "fixed_act_list": [{
                "id": 1,
                "name": "渊月螺旋",
                "type": "ActTypeTower",
                "start_timestamp": 1797384000i64,
                "end_timestamp": 1800000000i64,
                "countdown_seconds": 1800000,
                "status": 2,
                "desc": "深境螺旋",
                "reward_list": [{ "name": "原石", "icon": "https://example/primogem.png", "num": 800, "rarity": 5 }],
                "tower_detail": { "is_unlock": true, "max_star": 36, "total_star": 18, "has_data": true }
            }],
            "act_list": [{
                "id": 2,
                "name": "幽境危战·霜锋之役",
                "type": "ActTypeHardChallenge",
                "start_timestamp": 1797991200i64,
                "end_timestamp": 1801000000i64,
                "countdown_seconds": 600000,
                "status": 2,
                "desc": "危战",
                "reward_list": [{ "name": "原石", "icon": "https://example/primogem.png", "num": 450, "rarity": 5 }],
                "hard_challenge_detail": { "is_unlock": true, "difficulty": 5, "second": 1, "icon": "", "sub": { "seconds": 600000, "x": 1200, "y": 1200 } }
            }]
        });
        let cal = parse_act_calendar_data(&data);
        assert_eq!(cal.pools.len(), 2);
        assert_eq!(cal.pools[0].pool_name, "角色活动祈愿");
        assert_eq!(cal.pools[0].version_name, "7.3");
        assert_eq!(
            cal.pools[0].items.len(),
            2,
            "invisible avatars must be skipped"
        );
        assert_eq!(cal.pools[0].items[0].name, "芙宁娜");
        assert_eq!(cal.pools[0].items[0].rarity, 5);
        assert_eq!(cal.pools[1].items.len(), 1);
        assert_eq!(cal.acts.len(), 2);
        let tower = &cal.acts[0];
        assert_eq!(tower.name, "渊月螺旋");
        assert!(tower.act_type.contains("Tower"));
        assert_eq!(tower.detail.total_star, 18);
        assert_eq!(tower.detail.max_star, 36);
        let hard = &cal.acts[1];
        assert_eq!(hard.detail.sub_x, 1200);
        assert_eq!(hard.detail.sub_y, 1200);
        assert!(hard.detail.sub_end_timestamp > cal.fetched_at);
        assert_eq!(hard.rewards[0].num, 450);
        let rows = cal.to_activities();
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0].activity_type, "深境螺旋");
    }

    #[test]
    fn demo_act_calendar_is_consistent() {
        let cal = demo_act_calendar();
        assert_eq!(cal.pools.len(), 3);
        assert!(cal.pools[0].items.len() >= 4);
        assert_eq!(cal.acts.len(), 6);
        assert_eq!(cal.acts[0].name, "渊月螺旋");
        assert_eq!(cal.acts[0].detail.total_star, 18);
        assert!(!cal.to_activities().is_empty());
    }
}
