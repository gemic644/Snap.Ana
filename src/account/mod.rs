//! 玩家档案与角色属性/圣遗物面板查询。

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::error::{AppError, AppResult};
use crate::game_record::avatar_name_fallback;
use crate::hoyolab::HoyolabAccount;

fn as_u32(v: &Value) -> Option<u32> {
    match v {
        Value::Number(n) => n
            .as_u64()
            .map(|x| x as u32)
            .or_else(|| n.as_i64().map(|x| x as u32)),
        Value::String(s) => s.trim().parse().ok(),
        _ => None,
    }
}

fn u32_of(v: &Value, keys: &[&str]) -> u32 {
    for k in keys {
        if let Some(val) = v.get(k).and_then(as_u32) {
            return val;
        }
    }
    0
}

fn i32_of(v: &Value, keys: &[&str]) -> i32 {
    u32_of(v, keys) as i32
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

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct PlayerProfile {
    pub nickname: String,
    pub level: u32,
    pub world_level: u32,
    pub uid: String,
    pub avatar_count: u32,
    pub achievement_count: u32,
    pub abyss_floor: String,
    pub active_days: u32,
    pub regions: Vec<(String, f64)>,
}

pub fn fetch_player_index(acc: &HoyolabAccount) -> AppResult<PlayerProfile> {
    let q = acc.query_role_id_server();
    let cn = format!("https://api-takumi-record.mihoyo.com/game_record/app/genshin/api/index?{q}");
    let os = format!("https://bbs-api-os.hoyolab.com/game_record/app/genshin/api/index?{q}");
    let data = acc.get_game_record(&cn, &os)?;
    if data.is_null() || !data.is_object() {
        return Err(AppError::Parse("玩家档案返回空数据".into()));
    }
    let stats = data.get("stats").unwrap_or(&Value::Null);
    let nickname = {
        let n = str_of(&data, &["nickname", "name"]);
        if n.is_empty() {
            str_of(stats, &["nickname"])
        } else {
            n
        }
    };
    let mut regions = Vec::new();
    if let Some(arr) = data.get("explorations").and_then(|v| v.as_array()) {
        for r in arr {
            let name = str_of(r, &["name", "region_name"]);
            let pct = r
                .get("exploration_percentage")
                .and_then(|v| v.as_f64())
                .unwrap_or_else(|| {
                    let raw = r.get("percentage").and_then(|v| v.as_f64()).unwrap_or(0.0);
                    if raw > 1.0 {
                        raw / 100.0
                    } else {
                        raw
                    }
                });
            if !name.is_empty() {
                regions.push((name, pct.clamp(0.0, 1.0)));
            }
        }
    }
    Ok(PlayerProfile {
        nickname,
        level: u32_of(&data, &["level"]),
        world_level: u32_of(&data, &["world_level"]),
        uid: acc.uid.clone(),
        avatar_count: u32_of(stats, &["avatar_number"]),
        achievement_count: u32_of(stats, &["achievement_number"]),
        abyss_floor: str_of(stats, &["spiral_abyss"]),
        active_days: u32_of(stats, &["active_day_number"]),
        regions,
    })
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct CharacterSummary {
    pub id: u32,
    pub name: String,
    pub level: u32,
    pub rarity: u32,
    pub element: String,
    pub icon: String,
    pub weapon_name: String,
}

pub fn fetch_character_list(acc: &HoyolabAccount) -> AppResult<Vec<CharacterSummary>> {
    let body = serde_json::json!({ "server": acc.region(), "role_id": acc.uid });
    let data = acc.post_game_record(
        "https://api-takumi-record.mihoyo.com/game_record/app/genshin/api/character/list",
        "https://bbs-api-os.hoyolab.com/game_record/app/genshin/api/character/list",
        &body,
        &[],
    )?;
    let arr = data
        .get("list")
        .and_then(|v| v.as_array())
        .cloned()
        .unwrap_or_default();
    let mut out = Vec::new();
    for c in &arr {
        let id = u32_of(c, &["id", "avatar_id"]);
        let mut name = str_of(c, &["name"]);
        if name.is_empty() {
            name = avatar_name_fallback(id);
        }
        let weapon_name = match c.get("weapon") {
            Some(Value::Object(_)) => str_of(&c["weapon"], &["name", "title"]),
            Some(Value::String(s)) => s.clone(),
            _ => str_of(c, &["weapon_name"]),
        };
        out.push(CharacterSummary {
            id,
            name,
            level: u32_of(c, &["level"]),
            rarity: u32_of(c, &["rarity", "quality"]),
            element: str_of(c, &["element_attr_name", "element", "element_type"]),
            icon: str_of(c, &["icon", "side_icon"]),
            weapon_name,
        });
    }
    out.sort_by(|a, b| {
        b.rarity
            .cmp(&a.rarity)
            .then(b.level.cmp(&a.level))
            .then(a.id.cmp(&b.id))
    });
    Ok(out)
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct SubStatEntry {
    pub name: String,
    pub value: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ReliquaryInfo {
    pub pos: i32,
    pub name: String,
    pub rarity: u32,
    pub level: u32,
    pub main_prop_name: String,
    pub main_prop_value: String,
    pub sub_stats: Vec<SubStatEntry>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct FightPropertyEntry {
    pub name: String,
    pub value: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct CharacterDetail {
    pub id: u32,
    pub name: String,
    pub level: u32,
    pub ascension: u32,
    pub rarity: u32,
    pub constellation: u32,
    pub weapon_name: String,
    pub weapon_rarity: u32,
    pub weapon_level: u32,
    pub weapon_affix_level: u32,
    pub relic_set_name: String,
    pub relics: Vec<ReliquaryInfo>,
    pub properties: Vec<FightPropertyEntry>,
}

fn parse_property(p: &Value) -> (String, String) {
    let name = str_of(p, &["property_name", "name", "property_type"]);
    let value = match p
        .get("value")
        .or_else(|| p.get("final_value"))
        .or_else(|| p.get("base_value"))
    {
        Some(Value::String(s)) => s.clone(),
        Some(Value::Number(n)) => {
            if let Some(f) = n.as_f64() {
                if f > 0.0 && f < 1.0 {
                    format!("{:.1}%", f * 100.0)
                } else {
                    format!("{f:.1}")
                }
            } else {
                n.to_string()
            }
        }
        _ => String::new(),
    };
    (name, value)
}

pub fn fetch_character_details(
    acc: &HoyolabAccount,
    ids: &[u32],
) -> AppResult<Vec<CharacterDetail>> {
    let body = serde_json::json!({
        "server": acc.region(),
        "role_id": acc.uid,
        "character_ids": ids,
    });
    let data = acc.post_game_record(
        "https://api-takumi-record.mihoyo.com/game_record/app/genshin/api/character/detail",
        "https://bbs-api-os.hoyolab.com/game_record/app/genshin/api/character/detail",
        &body,
        &[],
    )?;
    let arr = data
        .get("list")
        .and_then(|v| v.as_array())
        .cloned()
        .unwrap_or_default();
    let mut out = Vec::new();
    for c in &arr {
        out.push(parse_character_detail(c));
    }
    Ok(out)
}

fn parse_character_detail(c: &Value) -> CharacterDetail {
    let id = u32_of(c, &["id", "avatar_id"]);
    let mut name = str_of(c, &["name"]);
    if name.is_empty() {
        name = avatar_name_fallback(id);
    }
    let weapon_v = c
        .get("weapon")
        .filter(|w| w.is_object())
        .unwrap_or(&Value::Null);
    let constellation = u32_of(c, &["constellation"]).max(
        c.get("constellations")
            .and_then(|v| v.as_array())
            .map(|a| a.len() as u32)
            .unwrap_or(0),
    );

    let mut relics = Vec::new();
    if let Some(rarr) = c
        .get("reliquaries")
        .or_else(|| c.get("relics"))
        .and_then(|v| v.as_array())
    {
        for r in rarr {
            let main = r.get("main_property").unwrap_or(&Value::Null);
            let (mp_name, mp_val) = if main.is_object() {
                parse_property(main)
            } else {
                (
                    str_of(r, &["main_property_name"]),
                    str_of(r, &["main_property_value"]),
                )
            };
            let mut subs = Vec::new();
            if let Some(sarr) = r
                .get("sub_properties")
                .or_else(|| r.get("sub_props"))
                .and_then(|v| v.as_array())
            {
                for sp in sarr {
                    let (sn, sv) = parse_property(sp);
                    if !sn.is_empty() {
                        subs.push(SubStatEntry {
                            name: sn,
                            value: sv,
                        });
                    }
                }
            }
            relics.push(ReliquaryInfo {
                pos: i32_of(r, &["pos"]),
                name: str_of(r, &["name"]),
                rarity: u32_of(r, &["rarity"]),
                level: u32_of(r, &["level"]),
                main_prop_name: mp_name,
                main_prop_value: mp_val,
                sub_stats: subs,
            });
        }
    }

    let mut properties = Vec::new();
    if let Some(plist) = c
        .get("fight_property_list")
        .or_else(|| c.get("properties"))
        .and_then(|v| v.as_array())
    {
        for p in plist {
            let (n, v) = parse_property(p);
            if !n.is_empty() {
                properties.push(FightPropertyEntry { name: n, value: v });
            }
        }
    }

    let set_name = c
        .get("reliquary_set")
        .map(|s| str_of(s, &["name"]))
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| relics.first().map(|r| r.name.clone()).unwrap_or_default());

    CharacterDetail {
        id,
        name,
        level: u32_of(c, &["level"]),
        ascension: u32_of(c, &["act_level"]),
        rarity: u32_of(c, &["rarity", "quality"]),
        constellation,
        weapon_name: str_of(weapon_v, &["name"]),
        weapon_rarity: u32_of(weapon_v, &["rarity"]),
        weapon_level: u32_of(weapon_v, &["level"]),
        weapon_affix_level: u32_of(weapon_v, &["affix_level"]),
        relic_set_name: set_name,
        relics,
        properties,
    }
}

// ============================================================================
// 演示数据
// ============================================================================

pub fn demo_profile() -> PlayerProfile {
    PlayerProfile {
        nickname: "胡桃本桃".into(),
        level: 60,
        world_level: 9,
        uid: "123456789".into(),
        avatar_count: 72,
        achievement_count: 1185,
        abyss_floor: "12-3".into(),
        active_days: 1124,
        regions: vec![
            ("蒙德".into(), 1.0),
            ("璃月".into(), 1.0),
            ("稻妻".into(), 0.98),
            ("须弥".into(), 0.91),
            ("枫丹".into(), 0.86),
            ("纳塔".into(), 0.72),
        ],
    }
}

pub fn demo_characters() -> Vec<CharacterSummary> {
    vec![
        CharacterSummary {
            id: 10000046,
            name: "胡桃".into(),
            level: 90,
            rarity: 5,
            element: "火".into(),
            icon: String::new(),
            weapon_name: "护摩之杖".into(),
        },
        CharacterSummary {
            id: 10000089,
            name: "那维莱特".into(),
            level: 90,
            rarity: 5,
            element: "水".into(),
            icon: String::new(),
            weapon_name: "万世流涌大典".into(),
        },
        CharacterSummary {
            id: 10000102,
            name: "芙宁娜".into(),
            level: 90,
            rarity: 5,
            element: "水".into(),
            icon: String::new(),
            weapon_name: "静水流涌之辉".into(),
        },
        CharacterSummary {
            id: 10000032,
            name: "钟离".into(),
            level: 90,
            rarity: 5,
            element: "岩".into(),
            icon: String::new(),
            weapon_name: "黑缨枪".into(),
        },
        CharacterSummary {
            id: 10000041,
            name: "夜兰".into(),
            level: 90,
            rarity: 5,
            element: "水".into(),
            icon: String::new(),
            weapon_name: "若水".into(),
        },
    ]
}

fn mk_relic(
    pos: i32,
    name: &str,
    main_name: &str,
    main_val: &str,
    subs: &[(&str, &str)],
) -> ReliquaryInfo {
    ReliquaryInfo {
        pos,
        name: name.into(),
        rarity: 5,
        level: 20,
        main_prop_name: main_name.into(),
        main_prop_value: main_val.into(),
        sub_stats: subs
            .iter()
            .map(|(n, v)| SubStatEntry {
                name: n.to_string(),
                value: v.to_string(),
            })
            .collect(),
    }
}

pub fn demo_character_details() -> Vec<CharacterDetail> {
    vec![
        CharacterDetail {
            id: 10000046,
            name: "胡桃".into(),
            level: 90,
            ascension: 6,
            rarity: 5,
            constellation: 1,
            weapon_name: "护摩之杖".into(),
            weapon_rarity: 5,
            weapon_level: 90,
            weapon_affix_level: 1,
            relic_set_name: "炽烈的炎之魔女".into(),
            relics: vec![
                mk_relic(
                    1,
                    "魔女的炎之花",
                    "生命值",
                    "4780",
                    &[
                        ("暴击率", "3.9%"),
                        ("暴击伤害", "14.0%"),
                        ("元素精通", "40"),
                        ("生命值%", "5.8%"),
                    ],
                ),
                mk_relic(
                    2,
                    "魔女的常燃之羽",
                    "攻击力",
                    "311",
                    &[
                        ("暴击率", "6.2%"),
                        ("暴击伤害", "21.0%"),
                        ("元素精通", "20"),
                        ("元素充能效率", "5.2%"),
                    ],
                ),
                mk_relic(
                    3,
                    "魔女破灭之时",
                    "生命值%",
                    "46.6%",
                    &[
                        ("暴击率", "6.6%"),
                        ("暴击伤害", "13.2%"),
                        ("元素精通", "19"),
                        ("小攻击", "18"),
                    ],
                ),
                mk_relic(
                    4,
                    "魔女的心之火",
                    "火元素伤害加成",
                    "46.6%",
                    &[
                        ("暴击率", "3.1%"),
                        ("暴击伤害", "26.4%"),
                        ("元素精通", "33"),
                        ("防御力%", "6.2%"),
                    ],
                ),
                mk_relic(
                    5,
                    "焦阳乐祸之容",
                    "暴击伤害",
                    "62.2%",
                    &[
                        ("暴击率", "6.6%"),
                        ("生命值%", "5.8%"),
                        ("元素精通", "27"),
                        ("元素充能效率", "4.5%"),
                    ],
                ),
            ],
            properties: vec![
                FightPropertyEntry {
                    name: "生命值上限".into(),
                    value: "32948".into(),
                },
                FightPropertyEntry {
                    name: "攻击力".into(),
                    value: "1852".into(),
                },
                FightPropertyEntry {
                    name: "防御力".into(),
                    value: "1136".into(),
                },
                FightPropertyEntry {
                    name: "元素精通".into(),
                    value: "239".into(),
                },
                FightPropertyEntry {
                    name: "暴击率".into(),
                    value: "67.4%".into(),
                },
                FightPropertyEntry {
                    name: "暴击伤害".into(),
                    value: "224.6%".into(),
                },
                FightPropertyEntry {
                    name: "元素充能效率".into(),
                    value: "109.7%".into(),
                },
                FightPropertyEntry {
                    name: "火元素伤害加成".into(),
                    value: "61.6%".into(),
                },
            ],
        },
        CharacterDetail {
            id: 10000089,
            name: "那维莱特".into(),
            level: 90,
            ascension: 6,
            rarity: 5,
            constellation: 1,
            weapon_name: "万世流涌大典".into(),
            weapon_rarity: 5,
            weapon_level: 90,
            weapon_affix_level: 1,
            relic_set_name: "逐影猎人".into(),
            relics: vec![
                mk_relic(
                    1,
                    "猎人先祖之花",
                    "生命值",
                    "4780",
                    &[
                        ("暴击伤害", "15.5%"),
                        ("生命值%", "10.9%"),
                        ("元素充能效率", "5.8%"),
                    ],
                ),
                mk_relic(
                    2,
                    "猎人染血之羽",
                    "攻击力",
                    "311",
                    &[
                        ("暴击率", "6.2%"),
                        ("暴击伤害", "19.4%"),
                        ("生命值%", "8.2%"),
                    ],
                ),
                mk_relic(
                    3,
                    "猎人潜影之沙",
                    "生命值%",
                    "46.6%",
                    &[
                        ("暴击率", "7.4%"),
                        ("暴击伤害", "21.0%"),
                        ("元素充能效率", "9.7%"),
                    ],
                ),
                mk_relic(
                    4,
                    "猎人沧浪之杯",
                    "水元素伤害加成",
                    "46.6%",
                    &[
                        ("暴击率", "5.4%"),
                        ("暴击伤害", "24.8%"),
                        ("生命值%", "5.3%"),
                    ],
                ),
                mk_relic(
                    5,
                    "猎人审判之冠",
                    "暴击伤害",
                    "62.2%",
                    &[
                        ("暴击率", "3.5%"),
                        ("生命值%", "8.7%"),
                        ("元素充能效率", "5.2%"),
                    ],
                ),
            ],
            properties: vec![
                FightPropertyEntry {
                    name: "生命值上限".into(),
                    value: "42150".into(),
                },
                FightPropertyEntry {
                    name: "攻击力".into(),
                    value: "1124".into(),
                },
                FightPropertyEntry {
                    name: "暴击率".into(),
                    value: "38.5%".into(),
                },
                FightPropertyEntry {
                    name: "暴击伤害".into(),
                    value: "302.5%".into(),
                },
                FightPropertyEntry {
                    name: "水元素伤害加成".into(),
                    value: "46.6%".into(),
                },
            ],
        },
        CharacterDetail {
            id: 10000102,
            name: "芙宁娜".into(),
            level: 90,
            ascension: 6,
            rarity: 5,
            constellation: 2,
            weapon_name: "静水流涌之辉".into(),
            weapon_rarity: 5,
            weapon_level: 90,
            weapon_affix_level: 1,
            relic_set_name: "黄金剧团".into(),
            relics: vec![
                mk_relic(
                    1,
                    "剧团之花",
                    "生命值",
                    "4780",
                    &[
                        ("暴击率", "7.0%"),
                        ("暴击伤害", "15.5%"),
                        ("元素充能效率", "11.0%"),
                    ],
                ),
                mk_relic(
                    2,
                    "剧团之羽",
                    "攻击力",
                    "311",
                    &[
                        ("暴击伤害", "22.0%"),
                        ("生命值%", "5.8%"),
                        ("暴击率", "3.5%"),
                    ],
                ),
                mk_relic(
                    3,
                    "剧团之沙",
                    "生命值%",
                    "46.6%",
                    &[
                        ("暴击伤害", "21.8%"),
                        ("元素充能效率", "15.3%"),
                        ("暴击率", "3.1%"),
                    ],
                ),
                mk_relic(
                    4,
                    "剧团之杯",
                    "水元素伤害加成",
                    "46.6%",
                    &[
                        ("暴击率", "6.6%"),
                        ("暴击伤害", "19.4%"),
                        ("生命值%", "5.3%"),
                    ],
                ),
                mk_relic(
                    5,
                    "剧团之冠",
                    "暴击率",
                    "31.1%",
                    &[
                        ("暴击伤害", "20.2%"),
                        ("生命值%", "10.2%"),
                        ("元素充能效率", "5.8%"),
                    ],
                ),
            ],
            properties: vec![
                FightPropertyEntry {
                    name: "生命值上限".into(),
                    value: "39800".into(),
                },
                FightPropertyEntry {
                    name: "暴击率".into(),
                    value: "58.3%".into(),
                },
                FightPropertyEntry {
                    name: "暴击伤害".into(),
                    value: "240.8%".into(),
                },
                FightPropertyEntry {
                    name: "元素充能效率".into(),
                    value: "132.0%".into(),
                },
            ],
        },
        CharacterDetail {
            id: 10000032,
            name: "钟离".into(),
            level: 90,
            ascension: 6,
            rarity: 5,
            constellation: 0,
            weapon_name: "黑缨枪".into(),
            weapon_rarity: 3,
            weapon_level: 90,
            weapon_affix_level: 5,
            relic_set_name: "千岩牢固".into(),
            relics: vec![
                mk_relic(
                    1,
                    "千岩之花",
                    "生命值",
                    "4780",
                    &[
                        ("生命值%", "11.6%"),
                        ("元素充能效率", "5.8%"),
                        ("小防御", "23"),
                    ],
                ),
                mk_relic(
                    2,
                    "千岩之羽",
                    "攻击力",
                    "311",
                    &[
                        ("生命值%", "8.7%"),
                        ("暴击伤害", "12.4%"),
                        ("元素充能效率", "9.7%"),
                    ],
                ),
                mk_relic(
                    3,
                    "千岩之砂",
                    "生命值%",
                    "46.6%",
                    &[("生命值%", "9.3%"), ("元素充能效率", "12.4%")],
                ),
                mk_relic(
                    4,
                    "千岩之杯",
                    "生命值%",
                    "46.6%",
                    &[("生命值%", "5.8%"), ("元素充能效率", "14.0%")],
                ),
                mk_relic(
                    5,
                    "千岩之冠",
                    "生命值%",
                    "46.6%",
                    &[("暴击率", "6.2%"), ("元素充能效率", "13.0%")],
                ),
            ],
            properties: vec![
                FightPropertyEntry {
                    name: "生命值上限".into(),
                    value: "55280".into(),
                },
                FightPropertyEntry {
                    name: "元素充能效率".into(),
                    value: "145.6%".into(),
                },
            ],
        },
    ]
}
