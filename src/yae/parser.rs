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
            8 | 9 | 127 => {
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
/// 原版 `PlayerStoreParser.TryParseItems` 的关键行为：顶层 LengthDelimited 块内包含**连续拼接的多个 Item 消息**，
/// 用循环解析子流直到字节耗尽（而不是把外层子流当成单个 Item）。此处严格按此语义实现，
/// 返回 `None` 表示解析失败（供上层保留旧库存而不是用残缺列表覆盖！原版设计约束）。
pub fn try_parse_store_data(bytes: &[u8]) -> Option<Vec<ParsedInventoryItem>> {
    let mut parsed: Vec<ParsedInventoryItem> = Vec::new();
    for (top_no, val) in iter_fields(bytes) {
        let _ = top_no;
        match val {
            WireValue::Varint(_) => continue,
            WireValue::Bytes(sub) => {
                let mut offset = 0usize;
                while offset < sub.len() {
                    // 循环读取 Item 的字段直到下一个字节不构成 Item 字段（Item 字段号集合：1,2,5,6,7,8,9,127）
                    let remaining = &sub[offset..];
                    let (consumed, item) = parse_one_item_from_stream(remaining)?;
                    if consumed == 0 {
                        return None;
                    }
                    parsed.push(item);
                    offset += consumed;
                }
            }
            _ => return None,
        }
    }
    Some(parsed)
}

fn parse_one_item_from_stream(mut buf: &[u8]) -> Option<(usize, ParsedInventoryItem)> {
    let orig_len = buf.len();
    let mut item_id = 0u32;
    let mut guid = 0u64;
    let mut kind: Option<ItemKind> = None;
    let mut any = false;

    while !buf.is_empty() {
        let mut pos = 0usize;
        let tag = read_varint(buf, &mut pos)?;
        let field_no = (tag >> 3) as u32;
        let wire = (tag & 0x07) as u8;
        // 检查是否为 Item 的合法字段（Protobuf tag 字段号不可能 0 或超大）
        let valid = field_no > 0 && (wire == 0 || wire == 2);
        let is_item_field = matches!(field_no, 1 | 2 | 5 | 6 | 7 | 8 | 9 | 127);
        if !valid || !is_item_field {
            break;
        }
        buf = &buf[pos..];
        pos = 0;
        match wire {
            0 => {
                let v = read_varint(buf, &mut pos)?;
                match field_no {
                    1 => item_id = v as u32,
                    2 => guid = v,
                    _ => {}
                }
            }
            2 => {
                let len = read_varint(buf, &mut pos)? as usize;
                if buf.len() - pos < len {
                    return None;
                }
                let sub = &buf[pos..pos + len];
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
                    7 => {
                        kind = Some(ItemKind::Other {
                            count: first_varint_field(sub, 1).unwrap_or(0),
                        })
                    }
                    _ => {
                        if let Some(c) = first_varint_field(sub, 1) {
                            kind = Some(ItemKind::Other { count: c });
                        }
                    }
                }
                pos += len;
            }
            _ => return None,
        }
        any = true;
        buf = &buf[pos..];
    }

    if !any || item_id == 0 {
        return None;
    }
    let consumed = orig_len - buf.len();
    let kind = kind.unwrap_or(ItemKind::Other { count: 1 });
    Some((
        consumed,
        ParsedInventoryItem {
            item_id,
            guid,
            kind,
        },
    ))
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
            "export_app": "Embedded Yae (Snap.Hutao.Rust)",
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
