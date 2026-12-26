//! 圣遗物评分算法：严格对齐原版 `ReliquaryScoreCalculator.cs` 的词条换算系数、
//! 自定义权重预设（默认 / 攻击倍率 / 生命倍率 / 防御倍率 / 精通 / 自定义）以及米游社推荐副属性权重逻辑。

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReliquaryProp {
    CritRate,
    CritDmg,
    AttackPercent,
    HpPercent,
    DefensePercent,
    EnergyRecharge,
    ElementalMastery,
    Attack,
    Hp,
    Defense,
    Unknown,
}

pub fn parse_prop_name(name: &str) -> ReliquaryProp {
    let clean: String = name
        .chars()
        .filter(|c| !c.is_whitespace() && *c != '+' && *c != '-' && *c != '(' && *c != ')')
        .collect();
    let lower = clean.to_lowercase();
    if lower.contains("crit_rate") || lower.contains("critical") && lower.contains("rate") {
        return ReliquaryProp::CritRate;
    }
    if lower.contains("crit_dmg")
        || lower.contains("critical_hurt")
        || lower.contains("criticaldmg")
    {
        return ReliquaryProp::CritDmg;
    }
    match lower.as_str() {
        "暴击率" | "crit" | "cr" => ReliquaryProp::CritRate,
        "暴击伤害" | "暴伤" | "爆伤" | "cd" | "cdmg" => ReliquaryProp::CritDmg,
        "攻击力%" | "攻击力百分比" | "攻击百分比" | "大攻击" | "attack%" | "atk%"
        | "attack_percent" => ReliquaryProp::AttackPercent,
        "攻击力" | "小攻击" | "attack" | "atk" | "attack_flat" => ReliquaryProp::Attack,
        "生命值%" | "生命值百分比" | "生命百分比" | "大生命" | "hp%" | "hp_percent" => {
            ReliquaryProp::HpPercent
        }
        "生命值" | "生命" | "小生命" | "hp" | "hp_flat" => ReliquaryProp::Hp,
        "防御力%" | "防御力百分比" | "防御百分比" | "大防御" | "def%" | "def_percent" => {
            ReliquaryProp::DefensePercent
        }
        "防御力" | "防御" | "小防御" | "def" | "def_flat" => ReliquaryProp::Defense,
        "元素充能效率"
        | "充能效率"
        | "充能"
        | "er"
        | "recharge"
        | "fight_prop_charge_efficiency" => ReliquaryProp::EnergyRecharge,
        "元素精通" | "精通" | "em" | "elemental_mastery" | "fight_prop_element_mastery" => {
            ReliquaryProp::ElementalMastery
        }
        _ => ReliquaryProp::Unknown,
    }
}

/// 解析带后缀的数值字符串（如 "3.9%"、"3.9％"、"+19"、"19"）。
pub fn parse_value_text(text: &str) -> Option<f64> {
    let cleaned: String = text
        .chars()
        .filter(|c| c.is_ascii_digit() || *c == '.' || *c == '-' || *c == '+')
        .collect();
    if cleaned.is_empty() || cleaned == "+" || cleaned == "-" || cleaned == "." {
        return None;
    }
    cleaned.parse::<f64>().ok()
}

fn score_stat(prop: ReliquaryProp, value: f64, weight: f64) -> f64 {
    match prop {
        ReliquaryProp::CritRate => value * 2.0 * weight,
        ReliquaryProp::CritDmg => value * 1.0 * weight,
        ReliquaryProp::ElementalMastery => value * 0.33 * weight,
        ReliquaryProp::EnergyRecharge => value * 1.1979 * weight,
        ReliquaryProp::HpPercent => value * 1.33 * weight,
        ReliquaryProp::AttackPercent => value * 1.33 * weight,
        ReliquaryProp::DefensePercent => value * 1.06 * weight,
        ReliquaryProp::Attack => value * 0.398 * 0.5 * weight,
        ReliquaryProp::Hp => value * 0.026 * 0.66 * weight,
        ReliquaryProp::Defense => value * 0.335 * 0.66 * weight,
        ReliquaryProp::Unknown => 0.0,
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ReliquaryScoreConfig {
    pub crit_weight: f64,
    pub crit_hurt_weight: f64,
    pub attack_percent_weight: f64,
    pub charge_efficiency_weight: f64,
    pub elemental_mastery_weight: f64,
    pub hp_percent_weight: f64,
    pub defense_percent_weight: f64,
}

impl Default for ReliquaryScoreConfig {
    fn default() -> Self {
        Self {
            crit_weight: 1.0,
            crit_hurt_weight: 1.0,
            attack_percent_weight: 0.2,
            charge_efficiency_weight: 0.2,
            elemental_mastery_weight: 0.2,
            hp_percent_weight: 0.0,
            defense_percent_weight: 0.0,
        }
    }
}

impl ReliquaryScoreConfig {
    pub fn preset(name: &str) -> Self {
        match name {
            "生命倍率" | "HP" | "hp" => Self {
                hp_percent_weight: 0.6,
                charge_efficiency_weight: 0.4,
                ..Self::default()
            },
            "防御倍率" | "DEF" | "def" => Self {
                defense_percent_weight: 0.6,
                charge_efficiency_weight: 0.4,
                ..Self::default()
            },
            "精通流" | "EM" | "em" => Self {
                elemental_mastery_weight: 1.0,
                charge_efficiency_weight: 0.4,
                attack_percent_weight: 0.1,
                ..Self::default()
            },
            "纯双爆" | "双爆" => Self {
                attack_percent_weight: 0.0,
                charge_efficiency_weight: 0.0,
                elemental_mastery_weight: 0.0,
                ..Self::default()
            },
            _ => Self::default(),
        }
    }

    pub fn get_weight(&self, prop: ReliquaryProp) -> f64 {
        match prop {
            ReliquaryProp::CritRate => self.crit_weight,
            ReliquaryProp::CritDmg => self.crit_hurt_weight,
            ReliquaryProp::AttackPercent => self.attack_percent_weight,
            ReliquaryProp::EnergyRecharge => self.charge_efficiency_weight,
            ReliquaryProp::ElementalMastery => self.elemental_mastery_weight,
            ReliquaryProp::HpPercent => self.hp_percent_weight,
            ReliquaryProp::DefensePercent => self.defense_percent_weight,
            _ => 0.0,
        }
    }
}

pub fn score_with_weights(subs: &[(String, String)], cfg: &ReliquaryScoreConfig) -> f64 {
    let mut total = 0.0;
    for (name, val_str) in subs {
        let prop = parse_prop_name(name);
        let weight = cfg.get_weight(prop);
        if weight <= 0.0 {
            continue;
        }
        if let Some(val) = parse_value_text(val_str) {
            total += score_stat(prop, val, weight);
        }
    }
    total
}

/// 按米游社推荐副属性权重评分（对齐原版 `ReliquaryScoreCalculator.GetWeight`）。
/// - `has_energy_cost`：角色是否消耗常规元素能量（普通角色传 `true`；玛薇卡/丝柯克等特殊能量角色传 `false`）。
/// - `is_crit_effective`：双爆对该角色是否有效。
pub fn score_recommended(
    subs: &[(String, String)],
    recommended_props: &[String],
    has_energy_cost: bool,
    is_crit_effective: bool,
) -> f64 {
    let rec_set: Vec<ReliquaryProp> = recommended_props
        .iter()
        .map(|s| parse_prop_name(s))
        .collect();
    let has_crit_hurt = is_crit_effective || rec_set.contains(&ReliquaryProp::CritDmg);
    let mut total = 0.0;
    for (name, val_str) in subs {
        let prop = parse_prop_name(name);
        let is_rec = rec_set.contains(&prop);
        let weight = if is_crit_effective
            && matches!(prop, ReliquaryProp::CritRate | ReliquaryProp::CritDmg)
        {
            1.0
        } else if prop == ReliquaryProp::EnergyRecharge && !is_rec {
            if !has_energy_cost {
                // 特殊能量角色（如玛薇卡/丝柯克）：双爆有效时充能无效（0 权重）
                if has_crit_hurt {
                    0.0
                } else {
                    1.0
                }
            } else if has_crit_hurt {
                0.2
            } else {
                1.0
            }
        } else if !is_rec {
            0.0
        } else {
            match prop {
                ReliquaryProp::Hp | ReliquaryProp::Attack | ReliquaryProp::Defense => 0.5,
                _ => 1.0,
            }
        };
        if weight <= 0.0 {
            continue;
        }
        if let Some(val) = parse_value_text(val_str) {
            total += score_stat(prop, val, weight);
        }
    }
    total
}

pub fn score_rank(score: f64) -> &'static str {
    if score >= 50.0 {
        "ACE"
    } else if score >= 40.0 {
        "S"
    } else if score >= 30.0 {
        "A"
    } else if score >= 20.0 {
        "B"
    } else if score >= 10.0 {
        "C"
    } else {
        "D"
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ReliquarySlot {
    Flower,
    Plume,
    Sands,
    Goblet,
    Circlet,
}

impl ReliquarySlot {
    pub fn label(self) -> &'static str {
        match self {
            Self::Flower => "生之花",
            Self::Plume => "死之羽",
            Self::Sands => "时之沙",
            Self::Goblet => "空之杯",
            Self::Circlet => "理之冠",
        }
    }

    pub fn position_index(self) -> i32 {
        match self {
            Self::Flower => 1,
            Self::Plume => 2,
            Self::Sands => 3,
            Self::Goblet => 4,
            Self::Circlet => 5,
        }
    }

    pub fn all() -> [Self; 5] {
        [
            Self::Flower,
            Self::Plume,
            Self::Sands,
            Self::Goblet,
            Self::Circlet,
        ]
    }

    /// 该部位可选的主词条属性列表（花/羽固定主词条不显示可选）。
    pub fn main_options(self) -> &'static [&'static str] {
        match self {
            Self::Flower => &["生命值"],
            Self::Plume => &["攻击力"],
            Self::Sands => &["攻击力%", "生命值%", "防御力%", "元素精通", "元素充能效率"],
            Self::Goblet => &[
                "攻击力%",
                "生命值%",
                "防御力%",
                "元素精通",
                "火元素伤害加成",
                "水元素伤害加成",
                "雷元素伤害加成",
                "冰元素伤害加成",
                "风元素伤害加成",
                "岩元素伤害加成",
                "草元素伤害加成",
                "物理伤害加成",
            ],
            Self::Circlet => &[
                "攻击力%",
                "生命值%",
                "防御力%",
                "元素精通",
                "暴击率",
                "暴击伤害",
                "治疗加成",
            ],
        }
    }
}
