use std::collections::HashMap;

use super::protobuf::{flat_varint_map, iter_fields, WireValue};
use super::AchievementFieldConfig;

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
