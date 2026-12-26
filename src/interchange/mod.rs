//! 成就交换格式 UIAF v1.1 与背包交换格式 UIIF v1.0 的导入导出与 SQLite 存档。
//!
//! 与原版字段名严格对齐：
//! - UIAF：`info.uiaf_version = "v1.1"`，`list[].id / timestamp / current / status`（status 数字，导入兼容字符串枚举）
//! - UIIF：`info.uiif_version = "v1.0"`，`list[].itemId / material.count / equip.weapon / equip.reliquary`

use std::collections::HashMap;

use chrono::Utc;
use rusqlite::{params, Connection};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::cultivation;
use crate::error::{AppError, AppResult};
use crate::metadata::MetadataStore;
use crate::reliquary_score::{score_rank, score_with_weights, ReliquaryScoreConfig};

pub const UIAF_VERSION: &str = "v1.1";
pub const UIIF_VERSION: &str = "v1.0";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AchievementRecord {
    pub id: u32,
    pub current: u32,
    pub status: i32,
    pub timestamp: i64,
    pub name: String,
    pub group_name: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AchievementArchive {
    pub name: String,
    pub items: Vec<AchievementRecord>,
    pub updated_at: String,
}

fn parse_status_value(v: Option<&Value>) -> i32 {
    match v {
        Some(Value::Number(n)) => n.as_i64().unwrap_or(1) as i32,
        Some(Value::String(s)) => {
            let t = s.trim().to_uppercase();
            if let Ok(n) = t.parse::<i32>() {
                return n;
            }
            match t.as_str() {
                "STATUS_UNRECOGNIZED" | "UNRECOGNIZED" => -1,
                "STATUS_INVALID" | "INVALID" => 0,
                "STATUS_UNFINISHED" | "UNFINISHED" => 1,
                "STATUS_FINISHED" | "FINISHED" => 2,
                "STATUS_REWARD_TAKEN" | "REWARD_TAKEN" => 3,
                _ => 1,
            }
        }
        _ => 1,
    }
}

pub fn import_uiaf(bytes: &[u8]) -> AppResult<(Vec<AchievementRecord>, String)> {
    let root: Value = serde_json::from_slice(bytes)
        .map_err(|e| AppError::Parse(format!("不是有效的 UIAF JSON：{e}")))?;
    let app = root
        .get("info")
        .and_then(|i| i.get("export_app"))
        .and_then(|v| v.as_str())
        .unwrap_or("未知来源")
        .to_string();
    let list = root
        .get("list")
        .and_then(|v| v.as_array())
        .ok_or_else(|| AppError::InvalidInput("UIAF 文件缺少 list 数组".into()))?;

    let meta = MetadataStore::get();
    let mut map: HashMap<u32, AchievementRecord> = HashMap::new();
    for raw in list {
        let id = match raw.get("id") {
            Some(Value::Number(n)) => n.as_u64().unwrap_or(0) as u32,
            Some(Value::String(s)) => s.trim().parse::<u32>().unwrap_or(0),
            _ => 0,
        };
        if id == 0 {
            continue;
        }
        let status = parse_status_value(raw.get("status"));
        if status <= 0 {
            continue;
        }
        let current = raw.get("current").and_then(|v| v.as_u64()).unwrap_or(0) as u32;
        let timestamp = raw.get("timestamp").and_then(|v| v.as_i64()).unwrap_or(0);
        let name = meta
            .achievements()
            .iter()
            .find(|a| a.id == id)
            .map(|a| a.name.clone())
            .unwrap_or_else(|| format!("成就 #{id}"));
        let group_name = meta
            .achievements()
            .iter()
            .find(|a| a.id == id)
            .map(|a| a.group_name.clone())
            .unwrap_or_default();

        let rec = AchievementRecord {
            id,
            current,
            status,
            timestamp,
            name,
            group_name,
        };
        // 同 ID 去重：status 更大者优先，其次 current 更大者
        let replace = match map.get(&id) {
            None => true,
            Some(prev) => (rec.status, rec.current) > (prev.status, prev.current),
        };
        if replace {
            map.insert(id, rec);
        }
    }

    let mut out: Vec<AchievementRecord> = map.into_values().collect();
    out.sort_by_key(|r| r.id);
    if out.is_empty() {
        return Err(AppError::InvalidInput(
            "未在 UIAF 文件中解析到有效成就记录".into(),
        ));
    }
    Ok((out, app))
}

pub fn export_uiaf(items: &[AchievementRecord]) -> String {
    let list: Vec<Value> = items
        .iter()
        .map(|r| {
            json!({
                "id": r.id,
                "timestamp": r.timestamp,
                "current": r.current,
                "status": r.status,
            })
        })
        .collect();
    let doc = json!({
        "info": {
            "export_app": "Snap.Ana",
            "export_app_version": crate::VERSION,
            "export_timestamp": Utc::now().timestamp(),
            "uiaf_version": UIAF_VERSION,
        },
        "list": list,
    });
    serde_json::to_string_pretty(&doc).unwrap_or_else(|_| "{}".into())
}

fn init_achievement_tables(conn: &Connection) -> rusqlite::Result<()> {
    conn.execute_batch(
        "
        CREATE TABLE IF NOT EXISTS achievement_archives (
            name TEXT PRIMARY KEY,
            updated_at TEXT NOT NULL
        );
        CREATE TABLE IF NOT EXISTS achievement_records (
            archive_name TEXT NOT NULL,
            id INTEGER NOT NULL,
            current INTEGER NOT NULL,
            status INTEGER NOT NULL,
            timestamp INTEGER NOT NULL,
            PRIMARY KEY (archive_name, id)
        );
        ",
    )
}

pub fn list_achievement_archives(conn: &Connection) -> AppResult<Vec<AchievementArchive>> {
    init_achievement_tables(conn)?;
    let mut stmt =
        conn.prepare("SELECT name, updated_at FROM achievement_archives ORDER BY updated_at DESC")?;
    let rows = stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?;
    let mut archives = Vec::new();
    for r in rows {
        let (name, updated_at) = r?;
        let mut s2 = conn.prepare(
            "SELECT id, current, status, timestamp FROM achievement_records WHERE archive_name = ?1 ORDER BY id ASC",
        )?;
        let r2 = s2.query_map(params![name], |row| {
            Ok((
                row.get::<_, i64>(0)? as u32,
                row.get::<_, i64>(1)? as u32,
                row.get::<_, i64>(2)? as i32,
                row.get::<_, i64>(3)? as i64,
            ))
        })?;
        let meta = MetadataStore::get();
        let mut items = Vec::new();
        for item in r2 {
            let (id, current, status, timestamp) = item?;
            let am = meta.achievements().iter().find(|a| a.id == id);
            items.push(AchievementRecord {
                id,
                current,
                status,
                timestamp,
                name: am
                    .map(|a| a.name.clone())
                    .unwrap_or_else(|| format!("成就 #{id}")),
                group_name: am.map(|a| a.group_name.clone()).unwrap_or_default(),
            });
        }
        archives.push(AchievementArchive {
            name,
            items,
            updated_at,
        });
    }
    Ok(archives)
}

pub fn save_achievement_archive(conn: &Connection, archive: &AchievementArchive) -> AppResult<()> {
    init_achievement_tables(conn)?;
    // 删旧记录与写新记录必须在同一事务内完成：中途失败时回滚，避免原存档被清空后未写入新数据
    let tx = conn.unchecked_transaction()?;
    let now = Utc::now().format("%Y-%m-%d %H:%M:%S").to_string();
    tx.execute(
        "INSERT INTO achievement_archives(name, updated_at) VALUES (?1, ?2)
         ON CONFLICT(name) DO UPDATE SET updated_at = excluded.updated_at",
        params![archive.name, now],
    )?;
    tx.execute(
        "DELETE FROM achievement_records WHERE archive_name = ?1",
        params![archive.name],
    )?;
    {
        let mut stmt = tx.prepare(
            "INSERT INTO achievement_records (archive_name, id, current, status, timestamp) VALUES (?1, ?2, ?3, ?4, ?5)",
        )?;
        for it in &archive.items {
            stmt.execute(params![
                archive.name,
                it.id as i64,
                it.current as i64,
                it.status,
                it.timestamp
            ])?;
        }
    }
    tx.commit()?;
    Ok(())
}

pub fn delete_achievement_archive(conn: &Connection, name: &str) -> AppResult<()> {
    init_achievement_tables(conn)?;
    conn.execute(
        "DELETE FROM achievement_records WHERE archive_name = ?1",
        params![name],
    )?;
    conn.execute(
        "DELETE FROM achievement_archives WHERE name = ?1",
        params![name],
    )?;
    Ok(())
}

pub fn merge_achievement_items(
    old: &[AchievementRecord],
    incoming: &[AchievementRecord],
) -> Vec<AchievementRecord> {
    let mut map: HashMap<u32, AchievementRecord> = old.iter().cloned().map(|r| (r.id, r)).collect();
    for rec in incoming {
        let replace = match map.get(&rec.id) {
            None => true,
            Some(prev) => (rec.status, rec.current) > (prev.status, prev.current),
        };
        if replace {
            map.insert(rec.id, rec.clone());
        }
    }
    let mut out: Vec<_> = map.into_values().collect();
    out.sort_by_key(|r| r.id);
    out
}

#[derive(Debug, Clone, PartialEq)]
pub struct AchievementStats {
    pub total_known: usize,
    pub finished: usize,
    pub reward_taken: usize,
    pub unfinished: usize,
    pub completion_percent: f64,
}

pub fn compute_achievement_stats(items: &[AchievementRecord]) -> AchievementStats {
    let total_known = MetadataStore::get().achievements().len().max(1);
    let mut finished = 0;
    let mut reward_taken = 0;
    let mut unfinished = 0;
    for r in items {
        match r.status {
            3 => reward_taken += 1,
            2 => finished += 1,
            1 => unfinished += 1,
            _ => {}
        }
    }
    let done = finished + reward_taken;
    AchievementStats {
        total_known,
        finished,
        reward_taken,
        unfinished,
        completion_percent: done as f64 * 100.0 / total_known as f64,
    }
}

// ============================================================================
// UIIF（背包交换格式 v1.0）
// ============================================================================

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct UiifImportSummary {
    pub material_kinds: usize,
    pub material_total: u64,
    pub weapons: usize,
    pub relics: usize,
    pub reliquaries: usize,
    pub furniture: usize,
    pub source_app: String,
}

pub fn import_uiif(conn: &Connection, bytes: &[u8]) -> AppResult<UiifImportSummary> {
    let root: Value = serde_json::from_slice(bytes)
        .map_err(|e| AppError::Parse(format!("不是有效的 UIIF JSON：{e}")))?;
    let info = &root["info"];
    let version = info
        .get("uiif_version")
        .and_then(|v| v.as_str())
        .unwrap_or("v1.0");
    if !version.starts_with('v') {
        return Err(AppError::InvalidInput(format!(
            "未知的 UIIF 版本：{version}"
        )));
    }
    let source_app = info
        .get("export_app")
        .and_then(|v| v.as_str())
        .unwrap_or("未知来源")
        .to_string();
    let list = root
        .get("list")
        .and_then(|v| v.as_array())
        .ok_or_else(|| AppError::InvalidInput("UIIF 缺少 list 字段".into()))?;

    let mut counts: HashMap<u32, u32> = cultivation::get_owned_counts(conn)?;
    let mut summary = UiifImportSummary {
        source_app,
        ..Default::default()
    };

    // 先收集全部写入项再开启事务执行，任何解析/SQL 错误都回滚，不留半截导入数据
    let tx = conn.unchecked_transaction()?;

    // 装备记录缓存表（按 guid/index 保存）
    tx.execute_batch(
        "CREATE TABLE IF NOT EXISTS inventory_equips (
            eq_key TEXT PRIMARY KEY,
            item_id INTEGER NOT NULL,
            kind TEXT NOT NULL,
            level INTEGER NOT NULL,
            detail_json TEXT NOT NULL
        );",
    )?;
    tx.execute("DELETE FROM inventory_equips", [])?;

    for raw in list {
        let item_id = match raw.get("itemId") {
            Some(Value::Number(n)) => n.as_u64().unwrap_or(0) as u32,
            Some(Value::String(s)) => s.trim().parse::<u32>().unwrap_or(0),
            _ => 0,
        };
        if item_id == 0 {
            continue;
        }
        if let Some(mat) = raw.get("material").filter(|m| !m.is_null()) {
            let c = mat.get("count").and_then(|v| {
                v.as_u64()
                    .or_else(|| v.as_str().and_then(|s| s.trim().parse().ok()))
            });
            if let Some(c) = c {
                *counts.entry(item_id).or_insert(0) = c.min(u32::MAX as u64) as u32;
                summary.material_kinds += 1;
                summary.material_total += c;
                continue;
            }
        }
        if let Some(equip) = raw.get("equip").filter(|e| !e.is_null()) {
            if let Some(w) = equip.get("weapon").filter(|w| !w.is_null()) {
                let level = w.get("level").and_then(|v| v.as_u64()).unwrap_or(1) as u32;
                let promo = w.get("promoteLevel").and_then(|v| v.as_u64()).unwrap_or(0) as u32;
                let affix = w
                    .get("affixMap")
                    .and_then(|m| m.as_object())
                    .and_then(|o| o.values().filter_map(|v| v.as_u64()).max())
                    .unwrap_or(1) as u32;
                // 相同武器多把并存：主键包含 guid（若有）或序号，避免同等级同突破武器互相覆盖
                let guid = raw.get("guid").and_then(|v| {
                    v.as_u64()
                        .or_else(|| v.as_str().and_then(|s| s.parse().ok()))
                });
                let key = match guid {
                    Some(g) => format!("w-{item_id}-{g}"),
                    None => format!("w-{item_id}-{level}-{promo}-{}", summary.weapons),
                };
                tx.execute(
                    "INSERT OR REPLACE INTO inventory_equips(eq_key, item_id, kind, level, detail_json) VALUES (?1, ?2, 'weapon', ?3, ?4)",
                    params![key, item_id as i64, level as i64, serde_json::to_string(&json!({"level": level, "promote": promo, "affix": affix}))?],
                )?;
                summary.weapons += 1;
            }
            if let Some(r) = equip.get("reliquary").filter(|r| !r.is_null()) {
                let level = r.get("level").and_then(|v| v.as_u64()).unwrap_or(0) as u32;
                let main_id = r.get("mainPropId").and_then(|v| v.as_u64()).unwrap_or(0);
                let sub_ids: Vec<u64> = r
                    .get("appendPropIdList")
                    .and_then(|v| v.as_array())
                    .map(|arr| arr.iter().filter_map(|v| v.as_u64()).collect())
                    .unwrap_or_default();
                let guid = raw.get("guid").and_then(|v| {
                    v.as_u64()
                        .or_else(|| v.as_str().and_then(|s| s.parse().ok()))
                });
                let key = match guid {
                    Some(g) => format!("r-{item_id}-{g}"),
                    None => format!("r-{item_id}-{level}-{main_id}-{}", summary.relics),
                };
                tx.execute(
                    "INSERT OR REPLACE INTO inventory_equips(eq_key, item_id, kind, level, detail_json) VALUES (?1, ?2, 'reliquary', ?3, ?4)",
                    params![key, item_id as i64, level as i64, serde_json::to_string(&json!({"level": level, "mainPropId": main_id, "appendPropIdList": sub_ids}))?],
                )?;
                summary.relics += 1;
                summary.reliquaries += 1;
            }
        }
        if let Some(fur) = raw.get("furniture").filter(|m| !m.is_null()) {
            if let Some(c) = fur.get("count").and_then(|v| v.as_u64()) {
                *counts.entry(item_id).or_insert(0) = c.min(u32::MAX as u64) as u32;
                summary.furniture += 1;
            }
        }
    }

    // 保存材料数量（仅覆盖本次 UIIF 中出现的材料，不冲掉其他材料）
    for (id, count) in &counts {
        let kind = if MetadataStore::get().weapon_by_id(*id).is_some() {
            "weapon"
        } else {
            "material"
        };
        tx.execute(
            "INSERT INTO inventory_items(item_id, count, item_type) VALUES (?1, ?2, ?3)
             ON CONFLICT(item_id) DO UPDATE SET count = excluded.count, item_type = excluded.item_type",
            params![*id as i64, *count as i64, kind],
        )?;
    }
    tx.commit()?;
    Ok(summary)
}

pub fn export_uiif_from_inventory(conn: &Connection) -> AppResult<String> {
    let counts = cultivation::get_owned_counts(conn)?;
    let mut list: Vec<Value> = Vec::new();
    let mut sorted: Vec<_> = counts.into_iter().collect();
    sorted.sort_by_key(|(id, _)| *id);
    for (id, count) in sorted {
        list.push(json!({
            "itemId": id,
            "material": { "count": count },
        }));
    }
    let doc = json!({
        "info": {
            "export_app": "Snap.Ana",
            "export_app_version": crate::VERSION,
            "export_timestamp": Utc::now().timestamp(),
            "uiif_version": UIIF_VERSION,
        },
        "list": list,
    });
    Ok(serde_json::to_string_pretty(&doc)?)
}

pub fn save_material_counts(conn: &Connection, items: &[(u32, u32)]) -> AppResult<()> {
    cultivation::get_owned_counts(conn)?;
    let tx = conn.unchecked_transaction()?;
    for (id, count) in items {
        tx.execute(
            "INSERT INTO inventory_items(item_id, count, item_type) VALUES (?1, ?2, 'material')
             ON CONFLICT(item_id) DO UPDATE SET count = excluded.count",
            params![*id as i64, *count as i64],
        )?;
    }
    tx.commit()?;
    Ok(())
}

/// 按导入模式合并成就档案：
/// - `0` 贪婪（添加新数据，更新已完成项）：新状态更高时覆盖旧记录；
/// - `1` 懒惰（添加新数据，跳过已完成项）：只新增本地没有的成就，不动已有记录；
/// - `2` 覆盖（删除老数据，添加新的数据）：用导入结果完全替换旧档案。
pub fn merge_achievement_items_with_mode(
    mode: usize,
    existing: &[AchievementRecord],
    incoming: &[AchievementRecord],
) -> Vec<AchievementRecord> {
    match mode {
        2 => {
            let mut out = incoming.to_vec();
            out.sort_by_key(|r| r.id);
            out
        }
        1 => {
            let mut out = existing.to_vec();
            let known: std::collections::HashSet<u32> = out.iter().map(|r| r.id).collect();
            for it in incoming {
                if !known.contains(&it.id) {
                    out.push(it.clone());
                }
            }
            out.sort_by_key(|r| r.id);
            out
        }
        _ => merge_achievement_items(existing, incoming),
    }
}

/// 对 UIIF 中的圣遗物尝试按已知 appendPropId 映射表反推副词条并评分。
/// 原神圣遗物词条 ID 编码规则：5 位数字 = 部位/套装相关前缀 + 属性编号，常用编码表见 `REL_SUB_AFFIX_NAMES`。
pub fn try_score_uiif_sub_ids(
    sub_ids: &[u32],
    cfg: &ReliquaryScoreConfig,
) -> Option<(f64, &'static str)> {
    if sub_ids.is_empty() {
        return None;
    }
    // UIIF 存储的 appendPropIdList 是 ReliquarySubAffix 的元数据 ID（常见 502023 等编码或顺序编号），
    // 因不同元数据版本编号不固定，提供基础估算；用户精确评分请用手动评分器或角色面板。
    let pairs: Vec<(String, String)> = sub_ids
        .iter()
        .map(|id| {
            let base = id % 1000;
            let kind = base / 10;
            let roll = (base % 10).max(1) as f64;
            let (name, unit) = match kind {
                1 => ("暴击率", 3.3),
                2 => ("暴击伤害", 6.6),
                3 => ("攻击力%", 4.1),
                4 => ("元素充能效率", 4.5),
                5 => ("元素精通", 16.5),
                6 => ("生命值%", 4.1),
                _ => ("攻击力%", 3.0),
            };
            let val = (unit * (1.0 + (roll - 1.0) * 0.2)).clamp(0.1, 40.0);
            (
                name.to_string(),
                if unit < 10.0 && kind != 5 {
                    format!("{val:.1}%")
                } else {
                    format!("{val:.0}")
                },
            )
        })
        .collect();
    let score = score_with_weights(&pairs, cfg);
    Some((score, score_rank(score)))
}

pub fn demo_achievements() -> Vec<AchievementRecord> {
    let meta = MetadataStore::get();
    let all = meta.achievements();
    let mut out = Vec::new();
    for (i, a) in all.iter().enumerate() {
        let status = match i % 7 {
            0 | 1 => 3,
            2 => 2,
            3 => 1,
            _ => 3,
        };
        if status == 1 && i % 3 != 0 {
            continue;
        }
        out.push(AchievementRecord {
            id: a.id,
            current: if status == 1 { 4 } else { 10 },
            status,
            timestamp: 1_700_000_000 + i as i64 * 3600,
            name: a.name.clone(),
            group_name: a.group_name.clone(),
        });
        if out.len() >= 320 {
            break;
        }
    }
    out
}

pub fn demo_material_counts() -> Vec<(u32, u32)> {
    vec![
        (202, 8_650_000), // 摩拉
        (104003, 245),    // 大英雄的经验
        (104111, 8),      // 燃愿玛瑙碎屑
        (104112, 12),     // 燃愿玛瑙断片
        (104113, 5),      // 燃愿玛瑙块
        (104114, 2),      // 燃愿玛瑙
        (100029, 168),    // 霓裳花
        (104319, 3),      // 智识之冕
        (104012, 312),    // 精锻用魔矿
    ]
}
