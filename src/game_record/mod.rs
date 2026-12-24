//! 米游社游戏数据查询：深境螺旋、幻想真境剧诗、幽境危战、旅行者的札记、活动日历。

use std::collections::BTreeMap;
use std::sync::OnceLock;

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

fn parse_abyss(data: &Value, schedule_type: u32) -> AppResult<SpiralAbyssReport> {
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
                    let mut teams: Vec<Vec<u32>> = Vec::new();
                    if let Some(battles) = l.get("battles").and_then(|v| v.as_array()) {
                        for b in battles {
                            let mut ids = Vec::new();
                            if let Some(avs) = b.get("teams").and_then(|v| v.as_array()) {
                                for t in avs {
                                    let mut tids = Vec::new();
                                    if let Some(tarr) = t.as_array() {
                                        for av in tarr {
                                            let id = av.get("id").and_then(as_u32).unwrap_or(0);
                                            if id > 0 {
                                                tids.push(id);
                                            }
                                        }
                                    } else if let Some(ids_v) =
                                        t.get("avatars").and_then(|v| v.as_array())
                                    {
                                        for av in ids_v {
                                            let id = av.get("id").and_then(as_u32).unwrap_or(0);
                                            if id > 0 {
                                                tids.push(id);
                                            }
                                        }
                                    }
                                    if !tids.is_empty() {
                                        ids.extend(tids);
                                    }
                                }
                            }
                            teams.push(ids);
                        }
                    }
                    levels.push(LevelInfo {
                        index: u32_of(l, "index"),
                        star: u32_of(l, "star"),
                        teams,
                    });
                }
            }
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
        ("most_kill_rank", "击破最多"),
        ("damage_rank", "最强一击"),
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

    Ok(SpiralAbyssReport {
        total_battle_times: u32_of(data, "total_battle_times"),
        total_win_times: u32_of(data, "total_win_times"),
        max_floor: u32_of(data, "max_floor"),
        total_star: u32_of(data, "total_star"),
        start_time: ts_str(data, "start_time"),
        end_time: ts_str(data, "end_time"),
        schedule_type,
        ranks,
        floors,
    })
}

pub fn demo_abyss() -> SpiralAbyssReport {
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
        total_battle_times: 34,
        total_win_times: 24,
        max_floor: 12,
        total_star: 36,
        start_time: "2026-12-16 04:00".into(),
        end_time: "2027-01-01 03:59".into(),
        schedule_type: 1,
        ranks,
        floors,
    }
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

fn parse_role_combat(data: &Value) -> AppResult<RoleCombatReport> {
    let detail = data.get("detail").filter(|v| v.is_object()).unwrap_or(data);
    if detail.is_null() || !detail.is_object() {
        return Err(AppError::Parse("幻想真境剧诗数据为空".into()));
    }
    let mut rounds = Vec::new();
    let candidates = ["rounds", "round_list", "detail_map", "floor_list"];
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
                                a.get("id")
                                    .and_then(as_u32)
                                    .or_else(|| a.get("avatar_id").and_then(as_u32))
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
                let is_win = r
                    .get("is_win")
                    .and_then(|b| b.as_bool())
                    .unwrap_or(!avatars.is_empty());
                let stars = u32_of(r, "star") + u32_of(r, "tarot_star");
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

    let stat = detail
        .get("stat")
        .or_else(|| detail.get("summary"))
        .unwrap_or(&Value::Null);
    let schedule_id = detail
        .get("schedule_id")
        .and_then(|v| v.as_u64())
        .or_else(|| data.get("schedule_id").and_then(|v| v.as_u64()))
        .unwrap_or(0);
    let max_round = detail
        .get("max_round_num")
        .and_then(as_u32)
        .unwrap_or_else(|| {
            detail
                .get("max_round")
                .and_then(as_u32)
                .unwrap_or(rounds.len() as u32)
        });
    let finished_round = stat
        .get("max_round_id")
        .and_then(as_u32)
        .or_else(|| detail.get("finished_round").and_then(as_u32))
        .unwrap_or(rounds.len() as u32);
    let total_medal = stat
        .get("medal_num")
        .and_then(as_u32)
        .or_else(|| detail.get("medal_num").and_then(as_u32))
        .unwrap_or(0);
    let heros_count = stat
        .get("hero_num")
        .and_then(as_u32)
        .or_else(|| detail.get("heros_num").and_then(as_u32))
        .unwrap_or(0);

    let summary_text = format!(
        "完成幕数 {finished_round}/{max_round} · 参演角色 {heros_count} · 奖章 {total_medal}"
    );
    Ok(RoleCombatReport {
        has_data: !rounds.is_empty() || heros_count > 0,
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

fn parse_hard_challenge(data: &Value) -> HardChallengeReport {
    let body = data.get("data").filter(|v| v.is_object()).unwrap_or(data);
    let schedule_id = body.get("schedule_id").and_then(as_u32).unwrap_or(0);
    let mut levels = Vec::new();

    // 多种可能嵌套：difficulties / list / levels / best
    for key in ["difficulties", "difficulty_list", "levels", "list"] {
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
                let best_ms = i64_of(item, "best_time")
                    + i64_of(item, "best_time_ms")
                    + i64_of(item, "second");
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
                            .filter_map(|c| c.get("id").and_then(as_u32).or_else(|| as_u32(c)))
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
            if !levels.is_empty() {
                break;
            }
        }
    }
    let passed_cnt = levels.iter().filter(|l| l.passed).count();
    let summary = if levels.is_empty() {
        format!("本期幽境危战（排期 #{schedule_id}）：暂无挑战记录")
    } else {
        format!(
            "本期排期 #{schedule_id} · 已通过 {} / {} 难度",
            passed_cnt,
            levels.len()
        )
    };
    HardChallengeReport {
        schedule_id,
        has_data: !levels.is_empty(),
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

fn parse_ledger(data: &Value, month: u32) -> LedgerReport {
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
        primogem_rate,
        mora_rate,
        breakdown,
    }
}

pub fn demo_ledger() -> LedgerReport {
    LedgerReport {
        month: 12,
        current_primogem: 9864,
        current_mora: 4280000,
        primogem_rate: "12.4%".into(),
        mora_rate: "8.2%".into(),
        breakdown: vec![
            LedgerBreakdown {
                label: "邮件奖励".into(),
                num: 4200,
                percent: 42.6,
            },
            LedgerBreakdown {
                label: "每日活跃".into(),
                num: 1800,
                percent: 18.3,
            },
            LedgerBreakdown {
                label: "游戏内任务".into(),
                num: 1650,
                percent: 16.7,
            },
            LedgerBreakdown {
                label: "探索与秘境".into(),
                num: 1420,
                percent: 14.4,
            },
            LedgerBreakdown {
                label: "深境螺旋等玩法".into(),
                num: 794,
                percent: 8.0,
            },
        ],
    }
}

// ============================================================================
// 活动日历
// ============================================================================

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct CalendarActivity {
    pub name: String,
    pub activity_type: String,
    pub start_time: String,
    pub end_time: String,
    pub desc: String,
}

pub fn fetch_act_calendar(acc: &HoyolabAccount) -> AppResult<Vec<CalendarActivity>> {
    let data = acc.get_game_record(
        "https://api-takumi-record.mihoyo.com/game_record/app/genshin/api/act_calendar",
        "https://bbs-api-os.hoyolab.com/game_record/app/genshin/api/act_calendar",
    )?;
    let arr = data
        .get("act_list")
        .and_then(|v| v.as_array())
        .or_else(|| data.get("list").and_then(|v| v.as_array()))
        .cloned()
        .unwrap_or_default();
    let mut out = Vec::new();
    for a in arr {
        let name = str_of(&a, &["name"]);
        let act_type = str_of(&a, &["type_name", "type", "act_type"]);
        let start_ts = a
            .get("start_timestamp_sec")
            .and_then(|v| v.as_str())
            .map(|s| s.to_string())
            .unwrap_or_else(|| str_of(&a, &["start_timestamp_sec"]));
        let end_ts = a
            .get("end_timestamp_sec")
            .and_then(|v| v.as_str())
            .map(|s| s.to_string())
            .unwrap_or_else(|| str_of(&a, &["end_timestamp_sec"]));
        let fmt_ts = |raw: &str| -> String {
            raw.parse::<i64>()
                .ok()
                .and_then(|ts| chrono::DateTime::from_timestamp(ts, 0))
                .map(|d| {
                    d.with_timezone(&chrono::FixedOffset::east_opt(8 * 3600).unwrap())
                        .format("%m-%d %H:%M")
                        .to_string()
                })
                .unwrap_or_else(|| raw.to_string())
        };
        out.push(CalendarActivity {
            name,
            activity_type: act_type,
            start_time: fmt_ts(&start_ts),
            end_time: fmt_ts(&end_ts),
            desc: str_of(&a, &["description"]),
        });
    }
    Ok(out)
}

pub fn demo_calendar() -> Vec<CalendarActivity> {
    vec![
        CalendarActivity {
            name: "地脉移涌".into(),
            activity_type: "双倍地脉".into(),
            start_time: "12-25 04:00".into(),
            end_time: "01-01 03:59".into(),
            desc: "挑战地脉衍出消耗原粹树脂享双倍奖励".into(),
        },
        CalendarActivity {
            name: "幽境危战·新一期".into(),
            activity_type: "高难挑战".into(),
            start_time: "12-28 10:00".into(),
            end_time: "01-18 03:59".into(),
            desc: "多阶段首领挑战".into(),
        },
        CalendarActivity {
            name: "深境螺旋 第 12 期".into(),
            activity_type: "深境螺旋".into(),
            start_time: "01-01 04:00".into(),
            end_time: "01-16 03:59".into(),
            desc: "渊月祝福更新".into(),
        },
    ]
}
