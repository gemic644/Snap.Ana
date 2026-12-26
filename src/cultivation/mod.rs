//! 角色与武器养成材料计算、天赋材料计算、养成计划 SQLite 存档与背包库存联动。

use std::collections::{BTreeMap, HashMap};

use chrono::Local;
use rusqlite::{params, Connection};
use serde::{Deserialize, Serialize};

use crate::error::AppResult;
use crate::metadata::MetadataStore;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CultivationItem {
    pub item_id: u32,
    pub name: String,
    pub needed: u32,
    pub owned: u32,
    pub missing: u32,
    pub category: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CultivationPlan {
    pub id: i64,
    pub kind: String,
    pub target_name: String,
    pub target_id: u32,
    pub from_level: u32,
    pub to_level: u32,
    pub second_from: u32,
    pub second_to: u32,
    pub items: Vec<CultivationItem>,
    pub created_at: String,
}

fn init_tables(conn: &Connection) -> AppResult<()> {
    conn.execute_batch(
        "
        CREATE TABLE IF NOT EXISTS cultivation_plans (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            kind TEXT NOT NULL,
            target_name TEXT NOT NULL,
            target_id INTEGER NOT NULL,
            from_level INTEGER NOT NULL,
            to_level INTEGER NOT NULL,
            second_from INTEGER NOT NULL DEFAULT 0,
            second_to INTEGER NOT NULL DEFAULT 0,
            items_json TEXT NOT NULL,
            created_at TEXT NOT NULL
        );
        CREATE TABLE IF NOT EXISTS inventory_items (
            item_id INTEGER PRIMARY KEY,
            count INTEGER NOT NULL,
            item_type TEXT NOT NULL DEFAULT 'material'
        );
        ",
    )?;
    Ok(())
}

type CostMap = BTreeMap<u32, (String, u32, String)>;

fn merge_costs(map: &mut CostMap, entries: &[(u32, String, u32, String)]) {
    for (id, name, count, cat) in entries {
        if *count == 0 {
            continue;
        }
        let entry = map
            .entry(*id)
            .or_insert_with(|| (name.clone(), 0, cat.clone()));
        entry.1 += *count;
    }
}

fn finalize_items(meta: &MetadataStore, map: &CostMap) -> Vec<CultivationItem> {
    map.iter()
        .map(|(id, (name, count, cat))| {
            let real_name = meta.material_name_by_id(*id);
            // 周本材料项是通用汇总占位（item_id 非具体某一种周本材料），保留显式说明名称；
            // 其余材料统一使用元数据官方名称（如「繁荣」的教导），避免显示不带书名号的别名
            let final_name = if cat == "周本材料" || real_name.starts_with("材料#") {
                if name.is_empty() {
                    real_name
                } else {
                    name.clone()
                }
            } else {
                real_name
            };
            CultivationItem {
                item_id: *id,
                name: final_name,
                needed: *count,
                owned: 0,
                missing: *count,
                category: cat.clone(),
            }
        })
        .collect()
}

/// 官方 1~90 级每升一级所需经验精确表。
pub fn avatar_exp_between(from_level: u32, to_level: u32) -> u32 {
    const EXP_PER_LEVEL: [u32; 89] = [
        1000, 1325, 1700, 2150, 2625, 3150, 3725, 4350, 5000, 5700, 6450, 7225, 8050, 8925, 9825,
        10750, 11725, 12725, 13775, 14875, 16800, 18000, 19250, 20550, 21875, 23250, 24650, 26100,
        27575, 29100, 30650, 32250, 33875, 35550, 37250, 38975, 40750, 42575, 44425, 46300, 50625,
        52700, 54775, 56900, 59075, 61275, 63525, 65800, 68125, 70475, 76500, 79050, 81650, 84275,
        86950, 89650, 92400, 95175, 98000, 100875, 108950, 112050, 115175, 118325, 121525, 124775,
        128075, 131400, 134775, 138175, 148700, 152375, 156075, 159825, 163600, 167425, 171300,
        175225, 179175, 183175, 216225, 243025, 273100, 306800, 344600, 386950, 434425, 487625,
        547200,
    ];
    let f = from_level.clamp(1, 90) as usize;
    let t = to_level.clamp(1, 90) as usize;
    if t <= f {
        return 0;
    }
    EXP_PER_LEVEL[f - 1..t - 1].iter().sum()
}

fn add_ascension_stages(
    costs: &HashMap<String, Vec<crate::metadata::CostEntry>>,
    from_level: u32,
    to_level: u32,
    map: &mut CostMap,
    category: &str,
) {
    if to_level <= from_level {
        return;
    }
    // 到达等级 lv 至少需要完成的突破次数（0~6）：
    // 20级以内0次；21~40级1次；41~50级2次；51~60级3次；61~70级4次；71~80级5次；81~90级6次。
    let breaks_needed = |lv: u32| -> usize {
        match lv {
            0..=20 => 0,
            21..=40 => 1,
            41..=50 => 2,
            51..=60 => 3,
            61..=70 => 4,
            71..=80 => 5,
            _ => 6,
        }
    };
    // 起点若恰好停在 20/40/50/60/70/80 的门槛等级，表示该次突破尚未完成，因此用 from_level - 1 计算已完成的突破数。
    let start_probe = from_level.max(1) - 1;
    let done_breaks = breaks_needed(start_probe);
    let need_breaks = breaks_needed(to_level);
    for stage in (done_breaks + 1)..=need_breaks {
        if let Some(entries) = costs.get(&format!("ascend{stage}")) {
            for e in entries {
                merge_costs(
                    map,
                    &[(e.id, e.name.clone(), e.count, category.to_string())],
                );
            }
        }
    }
}

pub fn calc_avatar_level_materials(
    meta: &MetadataStore,
    avatar_id: u32,
    from_level: u32,
    to_level: u32,
) -> Vec<CultivationItem> {
    let mut map = CostMap::new();
    let from = from_level.min(90);
    let to = to_level.min(90).max(from);
    let empty = HashMap::new();
    add_ascension_stages(
        meta.avatar_by_id(avatar_id)
            .map(|a| &a.costs)
            .unwrap_or(&empty),
        from,
        to,
        &mut map,
        "突破材料",
    );

    let exp = avatar_exp_between(from, to);
    if exp > 0 {
        // 20,000 经验一本大英雄经验；不足部分折算冒险家的经验(5,000)
        let big_books = exp / 20_000;
        let rem = exp % 20_000;
        merge_costs(
            &mut map,
            &[(104003, "大英雄的经验".into(), big_books, "经验书".into())],
        );
        if rem > 0 {
            merge_costs(
                &mut map,
                &[(
                    104002,
                    "冒险家的经验".into(),
                    rem.div_ceil(5_000),
                    "经验书".into(),
                )],
            );
        }
        // 角色升级摩拉消耗：约经验的 1/5 + 突破额外摩拉已含在 ascend 中
        merge_costs(&mut map, &[(202, "摩拉".into(), exp / 5, "摩拉".into())]);
    }
    finalize_items(meta, &map)
}

pub fn calc_weapon_level_materials(
    meta: &MetadataStore,
    weapon_id: u32,
    from_level: u32,
    to_level: u32,
) -> Vec<CultivationItem> {
    let mut map = CostMap::new();
    let from = from_level.min(90);
    let to = to_level.min(90).max(from);
    let empty = HashMap::new();
    add_ascension_stages(
        meta.weapon_by_id(weapon_id)
            .map(|w| &w.costs)
            .unwrap_or(&empty),
        from,
        to,
        &mut map,
        "武器突破材料",
    );

    let exp = avatar_exp_between(from, to) / 9 + (to - from) as u32 * 1200;
    if exp > 0 {
        let ore_id = meta
            .find_material_id_by_keyword("精锻用魔矿")
            .unwrap_or(104012);
        merge_costs(
            &mut map,
            &[(
                ore_id,
                "精锻用魔矿".into(),
                exp.div_ceil(4000),
                "强化矿石".into(),
            )],
        );
        merge_costs(&mut map, &[(202, "摩拉".into(), exp, "摩拉".into())]);
    }
    finalize_items(meta, &map)
}

pub fn calc_talent_materials(
    meta: &MetadataStore,
    from_level: u32,
    to_level: u32,
    region_hint: &str,
) -> Vec<CultivationItem> {
    let f = from_level.clamp(1, 10);
    let t = to_level.clamp(f, 10);
    if t <= f {
        return Vec::new();
    }
    let series = match region_hint {
        "蒙德" => "自由",
        "璃月" => "繁荣",
        "稻妻" => "天光",
        "须弥" => "诤言",
        "枫丹" => "公平",
        "纳塔" => "角逐",
        "挪德卡莱" => "月光",
        _ => region_hint,
    };
    // 内嵌材料名称带中文书名号（如「自由」的教导），匹配关键词必须兼容书名号，否则会全部回退成「自由」系列
    let b3 = meta
        .find_material_id_by_keyword(&format!("「{series}」的教导"))
        .or_else(|| meta.find_material_id_by_keyword(&format!("{series}的教导")))
        .unwrap_or(104301);
    let b2 = meta
        .find_material_id_by_keyword(&format!("「{series}」的指引"))
        .or_else(|| meta.find_material_id_by_keyword(&format!("{series}的指引")))
        .unwrap_or(b3 + 1);
    let b1 = meta
        .find_material_id_by_keyword(&format!("「{series}」的哲学"))
        .or_else(|| meta.find_material_id_by_keyword(&format!("{series}的哲学")))
        .unwrap_or(b3 + 2);

    const TABLE: [(u32, u32, u32, u32, u32, u32); 9] = [
        (2, 3, 0, 0, 0, 12_500),
        (3, 0, 2, 0, 0, 17_500),
        (4, 0, 4, 0, 0, 25_000),
        (5, 0, 6, 0, 0, 30_000),
        (6, 0, 9, 0, 0, 37_500),
        (7, 0, 0, 4, 1, 120_000),
        (8, 0, 0, 6, 1, 260_000),
        (9, 0, 0, 12, 2, 450_000),
        (10, 0, 0, 16, 2, 700_000),
    ];
    let mut map = CostMap::new();
    let mut crowns = 0u32;
    for &(target, c3, c2, c1, weekly, mora) in &TABLE {
        if target > f && target <= t {
            merge_costs(
                &mut map,
                &[
                    (b3, format!("{series}的教导"), c3, "天赋书".into()),
                    (b2, format!("{series}的指引"), c2, "天赋书".into()),
                    (b1, format!("{series}的哲学"), c1, "天赋书".into()),
                    (202, "摩拉".into(), mora, "摩拉".into()),
                ],
            );
            if weekly > 0 {
                merge_costs(
                    &mut map,
                    &[(
                        113001,
                        "周本天赋材料（对应角色周本）".into(),
                        weekly,
                        "周本材料".into(),
                    )],
                );
            }
            if target == 10 {
                crowns += 1;
            }
        }
    }
    if crowns > 0 {
        let cid = meta
            .find_material_id_by_keyword("智识之冕")
            .unwrap_or(104319);
        merge_costs(
            &mut map,
            &[(cid, "智识之冕".into(), crowns, "稀有道具".into())],
        );
    }
    finalize_items(meta, &map)
}

pub fn calc_avatar_talent_materials(
    meta: &MetadataStore,
    avatar_id: u32,
    from_level: u32,
    to_level: u32,
) -> Vec<CultivationItem> {
    let avatar = meta.avatar_by_id(avatar_id);
    // 已确认的官方天赋书系列归属（其余角色回退到所属地区默认系列，不再全部错算成「自由」）
    let region = match avatar.map(|a| a.name.as_str()) {
        Some("胡桃" | "香菱" | "蓝砚") => "勤劳",
        Some("钟离" | "凝光" | "行秋" | "重云") => "黄金",
        Some("迪卢克" | "班尼特" | "诺艾尔" | "雷泽") => "抗争",
        Some("甘雨" | "刻晴" | "申鹤") => "繁荣",
        _ => avatar.map(|a| a.region.as_str()).unwrap_or("璃月"),
    };
    calc_talent_materials(meta, from_level, to_level, region)
}

pub fn apply_owned_counts(items: &mut [CultivationItem], owned: &HashMap<u32, u32>) {
    for it in items.iter_mut() {
        it.owned = owned.get(&it.item_id).copied().unwrap_or(0);
        it.missing = it.needed.saturating_sub(it.owned);
    }
}

pub fn get_owned_counts(conn: &Connection) -> AppResult<HashMap<u32, u32>> {
    init_tables(conn)?;
    let mut stmt = conn.prepare("SELECT item_id, count FROM inventory_items")?;
    let rows = stmt.query_map([], |row| {
        Ok((row.get::<_, i64>(0)? as u32, row.get::<_, i64>(1)? as u32))
    })?;
    let mut out = HashMap::new();
    for r in rows {
        let (k, v) = r?;
        out.insert(k, v);
    }
    Ok(out)
}

pub fn list_plans(conn: &Connection) -> AppResult<Vec<CultivationPlan>> {
    init_tables(conn)?;
    let mut stmt = conn.prepare(
        "SELECT id, kind, target_name, target_id, from_level, to_level, second_from, second_to, items_json, created_at
         FROM cultivation_plans ORDER BY id DESC",
    )?;
    let rows = stmt.query_map([], |row| {
        let items_json: String = row.get(8)?;
        Ok(CultivationPlan {
            id: row.get(0)?,
            kind: row.get(1)?,
            target_name: row.get(2)?,
            target_id: row.get::<_, i64>(3)? as u32,
            from_level: row.get::<_, i64>(4)? as u32,
            to_level: row.get::<_, i64>(5)? as u32,
            second_from: row.get::<_, i64>(6)? as u32,
            second_to: row.get::<_, i64>(7)? as u32,
            items: serde_json::from_str(&items_json).unwrap_or_default(),
            created_at: row.get(9)?,
        })
    })?;
    let mut out = Vec::new();
    for r in rows {
        out.push(r?);
    }
    Ok(out)
}

pub fn save_plan(conn: &Connection, plan: &CultivationPlan) -> AppResult<()> {
    init_tables(conn)?;
    let items_json = serde_json::to_string(&plan.items)?;
    let created = if plan.created_at.is_empty() {
        Local::now().format("%Y-%m-%d %H:%M:%S").to_string()
    } else {
        plan.created_at.clone()
    };
    if plan.id > 0 {
        conn.execute(
            "UPDATE cultivation_plans SET kind=?1, target_name=?2, target_id=?3, from_level=?4, to_level=?5, second_from=?6, second_to=?7, items_json=?8 WHERE id=?9",
            params![
                plan.kind,
                plan.target_name,
                plan.target_id as i64,
                plan.from_level as i64,
                plan.to_level as i64,
                plan.second_from as i64,
                plan.second_to as i64,
                items_json,
                plan.id
            ],
        )?;
    } else {
        conn.execute(
            "INSERT INTO cultivation_plans (kind, target_name, target_id, from_level, to_level, second_from, second_to, items_json, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
            params![
                plan.kind, plan.target_name, plan.target_id as i64, plan.from_level as i64, plan.to_level as i64,
                plan.second_from as i64, plan.second_to as i64, items_json, created,
            ],
        )?;
    }
    Ok(())
}

pub fn delete_plan(conn: &Connection, id: i64) -> AppResult<()> {
    init_tables(conn)?;
    conn.execute("DELETE FROM cultivation_plans WHERE id = ?1", params![id])?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cultivation_basic_and_sqlite() {
        let meta = MetadataStore::get();
        let lv = calc_avatar_level_materials(meta, 10000046, 80, 90);
        assert!(!lv.is_empty());
        assert!(
            lv.iter()
                .any(|i| i.name.contains("霓裳花") || i.name.contains("燃愿玛瑙")),
            "80->90 must include stage-6 breakthrough materials, got {lv:?}"
        );
        assert!(lv.iter().all(|i| i.needed > 0));
        let tal = calc_talent_materials(meta, 1, 10, "璃月");
        assert!(tal.iter().any(|i| i.name.contains("智识之冕")));

        let conn = Connection::open_in_memory().unwrap();
        let plan = CultivationPlan {
            id: 0,
            kind: "角色等级".into(),
            target_name: "胡桃".into(),
            target_id: 10000046,
            from_level: 80,
            to_level: 90,
            second_from: 0,
            second_to: 0,
            items: lv,
            created_at: String::new(),
        };
        save_plan(&conn, &plan).unwrap();
        let plans = list_plans(&conn).unwrap();
        assert_eq!(plans.len(), 1);
        delete_plan(&conn, plans[0].id).unwrap();
        assert!(list_plans(&conn).unwrap().is_empty());
    }
}
