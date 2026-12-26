use std::collections::HashMap;

use super::protobuf::{flat_varint_map, iter_fields, read_varint, WireValue};
use super::AchievementFieldConfig;

#[derive(Debug, Clone, PartialEq)]
pub enum ItemKind {
    Material {
        count: u32,
    },
    Weapon {
        level: u32,
        promote_level: u32,
        affix_level: u32,
    },
    Reliquary {
        level: u32,
        main_prop_id: u32,
        append_prop_ids: Vec<u32>,
    },
    Other {
        count: u32,
    },
}

#[derive(Debug, Clone, PartialEq)]
pub struct ParsedInventoryItem {
    pub item_id: u32,
    pub guid: u64,
    pub kind: ItemKind,
}

fn most_common_key<F: Fn(&(u32, u32)) -> u32>(counts: &[(u32, u32)], score: F) -> Option<u32> {
    // 与原版 LINQ GroupBy / CountBy 后的 MaxBy 对齐（保持首个最高频稳定排序）
    let mut best_key: Option<u32> = None;
    let mut best_count: i32 = -1;
    let mut freqs: HashMap<u32, i32> = HashMap::new();
    for kv in counts {
        *freqs.entry(score(kv)).or_insert(0) += 1;
    }
    for kv in counts {
        let k = score(kv);
        let c = freqs[&k];
        if c > best_count {
            best_count = c;
            best_key = Some(k);
        }
    }
    best_key
}

/// 严格复刻原版 `AchievementParser.Parse` 的启发式字段推断与转换。
pub fn parse_achievement_packet(
    bytes: &[u8],
    override_fields: Option<&AchievementFieldConfig>,
) -> Vec<(u32, u32, i32, i64)> {
    let mut data_list: Vec<Vec<(u32, u32)>> = Vec::new();
    for (_, val) in iter_fields(bytes) {
        if let WireValue::Bytes(sub) = val {
            if let Some(map) = flat_varint_map(sub) {
                if map.len() > 2 {
                    data_list.push(map);
                }
            }
        }
    }

    if data_list.len() <= 20 {
        return Vec::new();
    }

    let cfg = match override_fields {
        Some(c) => *c,
        None => match infer_achievement_fields(&data_list) {
            Some(c) => c,
            None => return Vec::new(),
        },
    };

    data_list
        .iter()
        .filter_map(|map| {
            let get = |k: u32| map.iter().find(|(kk, _)| *kk == k).map(|(_, v)| *v);
            Some((
                get(cfg.id_field)?,
                get(cfg.current_field).unwrap_or(0),
                get(cfg.status_field).unwrap_or(0) as i32,
                i64::from(get(cfg.timestamp_field).unwrap_or(0)),
            ))
        })
        .collect()
}

fn infer_achievement_fields(data_list: &[Vec<(u32, u32)>]) -> Option<AchievementFieldConfig> {
    // 1. timestamp 字段：值 > 1600114514 出现次数最多的字段号
    let mut ts_pairs: Vec<(u32, u32)> = Vec::new();
    for map in data_list {
        for &(k, v) in map {
            if v > 1_600_114_514 {
                ts_pairs.push((k, v));
            }
        }
    }
    let timestamp_field = most_common_key(&ts_pairs, |kv| kv.0)?;

    // 2. status 字段：值为 2 或 3 的频次 == ts 最大频次的字段
    let ts_max_count = ts_pairs
        .iter()
        .filter(|(k, _)| *k == timestamp_field)
        .count();
    let mut status_candidates: Vec<(u32, u32)> = Vec::new();
    for map in data_list {
        for &(k, v) in map {
            if v == 2 || v == 3 {
                status_candidates.push((k, v));
            }
        }
    }
    // 按字段号统计频次并保持首次出现顺序
    let mut status_freq_order: Vec<(u32, usize)> = Vec::new();
    for (k, _) in &status_candidates {
        if !status_freq_order.iter().any(|(kk, _)| kk == k) {
            let c = status_candidates.iter().filter(|(kk, _)| kk == k).count();
            status_freq_order.push((*k, c));
        }
    }
    let status_field = status_freq_order
        .into_iter()
        .find(|(_, c)| *c == ts_max_count)
        .map(|(k, _)| k)?;

    // 3. achievementId 字段：(v / 10000) % 10 == 8 频次最高
    let mut id_pairs: Vec<(u32, u32)> = Vec::new();
    for map in data_list {
        for &(k, v) in map {
            if (v / 10000) % 10 == 8 {
                id_pairs.push((k, v));
            }
        }
    }
    let achievement_id_field = most_common_key(&id_pairs, |kv| kv.0)?;

    // 4. current 字段：在 status ∈ {2,3} 的条目中去掉上述三个字段后恰剩 2 个不同 value 的条目，
    //    其中 `(min_key, max_key)` 归一后的键对 (k_small, k_large) 取 k_large 频次最高。
    let mut large_keys: Vec<(u32, u32)> = Vec::new();
    for map in data_list {
        let status = map
            .iter()
            .find(|(k, _)| *k == status_field)
            .map(|(_, v)| *v)
            .unwrap_or(0);
        if status != 2 && status != 3 {
            continue;
        }
        let rem: Vec<(u32, u32)> = map
            .iter()
            .filter(|(k, _)| {
                *k != timestamp_field && *k != status_field && *k != achievement_id_field
            })
            .map(|(k, v)| (*k, *v))
            .collect();
        if rem.len() == 2 && rem[0].1 != rem[1].1 {
            let (k_small, k_large) = if rem[0].1 > rem[1].1 {
                (rem[1].0, rem[0].0)
            } else {
                (rem[0].0, rem[1].0)
            };
            let _ = k_small;
            large_keys.push((k_large, 0));
        }
    }
    let current_field = most_common_key(&large_keys, |kv| kv.0)?;

    Some(AchievementFieldConfig {
        id_field: achievement_id_field,
        current_field,
        status_field,
        timestamp_field,
    })
}

fn parse_repeated_u32(sub: &[u8], field_no: u32) -> Vec<u32> {
    let mut out = Vec::new();
    for (no, val) in iter_fields(sub) {
        if no != field_no {
            continue;
        }
        match val {
            WireValue::Varint(v) => out.push(v as u32),
            WireValue::Bytes(bytes) => {
                // packed repeated varint
                let mut pos = 0usize;
                while pos < bytes.len() {
                    if let Some(v) = read_varint(bytes, &mut pos) {
                        out.push(v as u32);
                    } else {
                        break;
                    }
                }
            }
            _ => {}
        }
    }
    out
}

fn parse_item_slice(mut buf: &[u8]) -> Option<ParsedInventoryItem> {
    let mut item_id = 0u32;
    let mut guid = 0u64;
    let mut kind: Option<ItemKind> = None;

    for (no, val) in iter_fields(buf) {
        match no {
            1 => {
                if let WireValue::Varint(v) = val {
                    item_id = v as u32;
                }
            }
            2 => {
                if let WireValue::Varint(v) = val {
                    guid = v;
                }
            }
            5 => {
                if let WireValue::Bytes(s) = val {
                    let count = first_varint_field(s, 1).unwrap_or(0);
                    kind = Some(ItemKind::Material { count });
                }
            }
            7 => {
                if let WireValue::Bytes(s) = val {
                    let count = first_varint_field(s, 1).unwrap_or(0);
                    kind = Some(ItemKind::Other { count });
                }
            }
            8 | 9 | 255 => {
                if let WireValue::Bytes(s) = val {
                    let count = first_varint_field(s, 1).unwrap_or(0);
                    kind = Some(ItemKind::Other { count });
                }
            }
            6 => {
                if let WireValue::Bytes(equip) = val {
                    kind = parse_equip(equip);
                }
            }
            _ => {}
        }
    }
    let _ = &mut buf;

    let kind = kind.unwrap_or(ItemKind::Other { count: 1 });
    Some(ParsedInventoryItem {
        item_id,
        guid,
        kind,
    })
}

fn parse_equip(equip: &[u8]) -> Option<ItemKind> {
    for (no, val) in iter_fields(equip) {
        if let WireValue::Bytes(sub) = val {
            match no {
                1 => {
                    let level = first_varint_field(sub, 1).unwrap_or(0);
                    let main_prop_id = first_varint_field(sub, 4).unwrap_or(0);
                    let append_prop_ids = parse_repeated_u32(sub, 5);
                    return Some(ItemKind::Reliquary {
                        level,
                        main_prop_id,
                        append_prop_ids,
                    });
                }
                2 => {
                    let level = first_varint_field(sub, 1).unwrap_or(0);
                    let promote_level = first_varint_field(sub, 3).unwrap_or(0);
                    let mut affix_level = 0u32;
                    for (fno, fval) in iter_fields(sub) {
                        if fno == 4 {
                            if let WireValue::Bytes(entry) = fval {
                                if let Some(v) = first_varint_field(entry, 2) {
                                    affix_level = affix_level.max(v);
                                }
                            }
                        }
                    }
                    return Some(ItemKind::Weapon {
                        level,
                        promote_level,
                        affix_level,
                    });
                }
                _ => {}
            }
        }
    }
    None
}

fn first_varint_field(buf: &[u8], field_no: u32) -> Option<u32> {
    for (no, val) in iter_fields(buf) {
        if no == field_no {
            if let WireValue::Varint(v) = val {
                return Some(v as u32);
            }
        }
    }
    None
}

/// 解析背包 StoreData 包。
///
/// 遵循 Protobuf `repeated Item` 编码语义：每个顶层 LengthDelimited 块对应一个独立的 `Item` 消息
///（对齐原版 `Item.Parser.ParseFrom`）。未知字段按 wire 类型跳过以兼容新版本游戏（对应 C# `UnknownFieldSet`），
/// 但任何块若 wire 结构本身损坏（长度越界、varint 未闭合、非法 tag）立即返回 `None`，
/// 由上层保留旧库存，绝不拿残缺列表覆盖背包！
pub fn try_parse_store_data(bytes: &[u8]) -> Option<Vec<ParsedInventoryItem>> {
    let mut parsed: Vec<ParsedInventoryItem> = Vec::new();
    let mut offset = 0usize;
    let mut saw_length_delimited = false;

    while offset < bytes.len() {
        let tag = read_varint(bytes, &mut offset)?;
        if tag == 0 || (tag >> 3) == 0 {
            return None;
        }
        match tag & 0x07 {
            0 => {
                read_varint(bytes, &mut offset)?;
            }
            2 => {
                let len = read_varint(bytes, &mut offset)? as usize;
                if len > bytes.len().saturating_sub(offset) {
                    return None;
                }
                let sub = &bytes[offset..offset + len];
                offset += len;
                saw_length_delimited = true;
                // Protobuf 编码字段按字段号升序写出，标准 Item 的首个字段必为 item_id（field 1, wire 0）。
                // 若该块不是以 item_id 开头（例如外层包里的字符串或头部子消息），跳过而不当作损坏 Item。
                if !starts_with_item_id(sub) {
                    continue;
                }
                if let Some(item) = parse_item_block(sub).ok()? {
                    parsed.push(item);
                }
            }
            1 => {
                if bytes.len().saturating_sub(offset) < 8 {
                    return None;
                }
                offset += 8;
            }
            5 => {
                if bytes.len().saturating_sub(offset) < 4 {
                    return None;
                }
                offset += 4;
            }
            _ => return None,
        }
    }

    // 没有任何 LengthDelimited 块（非背包包） -> None；有空块/非 Item 子块但 wire 结构完好 -> 返回解析到的列表
    if !saw_length_delimited {
        return None;
    }
    Some(parsed)
}

fn starts_with_item_id(buf: &[u8]) -> bool {
    if buf.is_empty() {
        return false;
    }
    let mut pos = 0usize;
    if let Some(tag) = read_varint(buf, &mut pos) {
        (tag >> 3) == 1 && (tag & 0x07) == 0
    } else {
        false
    }
}

/// 解析单个 `Item` 消息字节块。
/// 返回 `Err(())` 表示 wire 损坏；`Ok(None)` 表示 wire 正常但不含有效 `item_id`（非物品条目，跳过）；
/// `Ok(Some(item))` 为解析成功。
fn parse_item_block(buf: &[u8]) -> Result<Option<ParsedInventoryItem>, ()> {
    let mut offset = 0usize;
    let mut item_id = 0u32;
    let mut guid = 0u64;
    let mut kind: Option<ItemKind> = None;

    while offset < buf.len() {
        let tag = read_varint(buf, &mut offset).ok_or(())?;
        if tag == 0 || (tag >> 3) == 0 {
            return Err(());
        }
        let field_no = (tag >> 3) as u32;
        let wire = (tag & 0x07) as u8;
        match wire {
            0 => {
                let v = read_varint(buf, &mut offset).ok_or(())?;
                match field_no {
                    1 => item_id = v as u32,
                    2 => guid = v,
                    _ => {}
                }
            }
            2 => {
                let len = read_varint(buf, &mut offset).ok_or(())? as usize;
                if len > buf.len().saturating_sub(offset) {
                    return Err(());
                }
                let sub = &buf[offset..offset + len];
                offset += len;
                match field_no {
                    5 => {
                        kind = Some(ItemKind::Material {
                            count: first_varint_field(sub, 1).unwrap_or(0),
                        })
                    }
                    6 => {
                        if let Some(k) = parse_equip(sub) {
                            kind = Some(k);
                        }
                    }
                    7 | 8 | 9 | 255 => {
                        kind = Some(ItemKind::Other {
                            count: first_varint_field(sub, 1).unwrap_or(1),
                        })
                    }
                    _ => {}
                }
            }
            1 => {
                if buf.len().saturating_sub(offset) < 8 {
                    return Err(());
                }
                offset += 8;
            }
            5 => {
                if buf.len().saturating_sub(offset) < 4 {
                    return Err(());
                }
                offset += 4;
            }
            _ => return Err(()),
        }
    }

    if item_id == 0 {
        return Ok(None);
    }
    Ok(Some(ParsedInventoryItem {
        item_id,
        guid,
        kind: kind.unwrap_or(ItemKind::Other { count: 1 }),
    }))
}

pub fn parse_store_items(bytes: &[u8]) -> Vec<ParsedInventoryItem> {
    try_parse_store_data(bytes).unwrap_or_default()
}

pub fn build_uiaf_json(items: &[(u32, u32, i32, i64)]) -> String {
    let ts = chrono::Utc::now().timestamp();
    let list: Vec<serde_json::Value> = items
        .iter()
        .map(|(id, cur, status, time)| {
            serde_json::json!({
                "id": id,
                "timestamp": time,
                "current": cur,
                "status": status,
            })
        })
        .collect();
    serde_json::to_string_pretty(&serde_json::json!({
        "info": {
            "export_app": "Embedded Yae (Snap.Ana)",
            "export_app_version": crate::VERSION,
            "export_timestamp": ts,
            "uiaf_version": "v1.1"
        },
        "list": list
    }))
    .unwrap_or_default()
}

// 保持 ItemKind 辅助引用（避免未使用警告，供外部类型判别）
#[allow(dead_code)]
fn _kind_ref(k: &ItemKind) -> bool {
    matches!(k, ItemKind::Weapon { .. })
}

#[allow(dead_code)]
fn _parse_item_ref(b: &[u8]) -> Option<ParsedInventoryItem> {
    parse_item_slice(b)
}
