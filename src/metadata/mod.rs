//! 本地内嵌元数据（来自 MIT 开源项目 theBowja/genshin-db 精简打包）与图鉴检索。
//!
//! 内嵌数据提供 128 名角色、259 把武器、65 套圣遗物、937 种材料、1621 条成就的中文名称、
//! 稀有度、属性、突破材料消耗表、升级成长曲线等，无需联网即可支持图鉴查询与精确评分。

use std::collections::HashMap;
use std::sync::OnceLock;

use serde::Deserialize;

const CHARACTERS_JSON: &str = include_str!("../../native/metadata-bundle/characters.json");
const WEAPONS_JSON: &str = include_str!("../../native/metadata-bundle/weapons.json");
const ARTIFACTS_JSON: &str = include_str!("../../native/metadata-bundle/artifacts.json");
const MATERIALS_JSON: &str = include_str!("../../native/metadata-bundle/materials.json");
const ENEMIES_JSON: &str = include_str!("../../native/metadata-bundle/enemies.json");
const ACHIEVEMENTS_JSON: &str = include_str!("../../native/metadata-bundle/achievements.json");
const CHAR_STATS_JSON: &str = include_str!("../../native/metadata-bundle/character_stats.json");
const CHAR_CURVE_JSON: &str = include_str!("../../native/metadata-bundle/character_curve.json");
const WEAPON_STATS_JSON: &str = include_str!("../../native/metadata-bundle/weapon_stats.json");
const WEAPON_CURVE_JSON: &str = include_str!("../../native/metadata-bundle/weapon_curve.json");

#[derive(Debug, Clone, Deserialize)]
pub struct CostEntry {
    pub id: u32,
    pub name: String,
    #[serde(default)]
    pub count: u32,
}

#[derive(Debug, Clone, Deserialize)]
pub struct AvatarMeta {
    pub id: u32,
    pub slug: String,
    pub name: String,
    pub title: String,
    pub rarity: u32,
    pub element: String,
    pub weapon_type: String,
    pub substat: String,
    pub substat_prop: String,
    pub region: String,
    #[serde(default)]
    pub icon_url: String,
    #[serde(default)]
    pub icon_file: String,
    #[serde(default)]
    pub icon_enka: String,
    /// 生日，格式 `MMDD`（如 `0715` 表示 7 月 15 日），来自 genshin-db birthdaymmdd。
    #[serde(default)]
    pub birthday_mmdd: String,
    #[serde(default)]
    pub costs: HashMap<String, Vec<CostEntry>>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct WeaponMeta {
    pub id: u32,
    pub slug: String,
    pub name: String,
    pub rarity: u32,
    pub weapon_type: String,
    pub base_atk: f64,
    pub main_stat: String,
    pub effect_name: String,
    pub r1_desc: String,
    pub r5_desc: String,
    #[serde(default)]
    pub icon_file: String,
    #[serde(default)]
    pub costs: HashMap<String, Vec<CostEntry>>,
}

impl WeaponMeta {
    pub fn icon_url(&self) -> String {
        // Enka CDN 收录更全（部分新武器米游社旧 CDN 尚未同步返回 404）
        self.icon_url_enka()
    }

    pub fn icon_url_enka(&self) -> String {
        format!("https://enka.network/ui/{}.png", self.icon_file)
    }
}

#[derive(Debug, Clone, Deserialize)]
pub struct ReliquarySetMeta {
    pub id: u32,
    pub slug: String,
    pub name: String,
    pub effect2pc: String,
    pub effect4pc: String,
    pub flower: String,
}

#[derive(Debug, Clone, Deserialize)]
pub struct MaterialMeta {
    pub id: u32,
    pub name: String,
    pub rarity: u32,
    pub category: String,
    #[serde(rename = "type", alias = "type_text")]
    pub type_text: String,
    #[serde(default)]
    pub icon_url: String,
    pub description: String,
}

impl MaterialMeta {
    pub fn effective_icon_url(&self) -> String {
        if !self.icon_url.is_empty() && self.icon_url.starts_with("http") {
            self.icon_url.clone()
        } else {
            format!("https://enka.network/ui/UI_ItemIcon_{}.png", self.id)
        }
    }
}

#[derive(Debug, Clone, Deserialize)]
pub struct AchievementMeta {
    pub id: u32,
    pub name: String,
    pub group_id: u32,
    pub group_name: String,
    pub hidden: bool,
    pub desc: String,
}

#[derive(Debug, Deserialize)]
struct StatCurveBlock {
    hp: Option<f64>,
    attack: Option<f64>,
    defense: Option<f64>,
    specialized: Option<f64>,
}

#[derive(Debug, Deserialize)]
struct StatCurveMap {
    hp: Option<String>,
    attack: Option<String>,
    defense: Option<String>,
    specialized: Option<String>,
}

#[derive(Debug, Deserialize)]
struct PromotionRow {
    maxlevel: u32,
    hp: Option<f64>,
    attack: Option<f64>,
    defense: Option<f64>,
    specialized: Option<f64>,
}

#[derive(Debug, Deserialize)]
struct AvatarStatInfo {
    base: StatCurveBlock,
    curve: StatCurveMap,
    promotion: Vec<PromotionRow>,
}

#[derive(Debug, Deserialize)]
struct WeaponStatInfo {
    base: StatCurveBlock,
    curve: StatCurveMap,
    promotion: Vec<PromotionRow>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct EnemyMeta {
    pub id: u32,
    pub name: String,
    pub category: String,
    pub hp_base: f64,
    pub atk_base: f64,
    pub resist: HashMap<String, f64>,
    pub desc: String,
}

pub struct MetadataStore {
    avatars: Vec<AvatarMeta>,
    weapons: Vec<WeaponMeta>,
    relics: Vec<ReliquarySetMeta>,
    materials: Vec<MaterialMeta>,
    achievements: Vec<AchievementMeta>,
    enemies: Vec<EnemyMeta>,
    avatar_by_id: HashMap<u32, usize>,
    weapon_by_id: HashMap<u32, usize>,
    material_by_id: HashMap<u32, usize>,
    char_stats: HashMap<String, AvatarStatInfo>,
    char_curve: HashMap<String, HashMap<String, f64>>,
    weapon_stats: HashMap<String, WeaponStatInfo>,
    weapon_curve: HashMap<String, HashMap<String, f64>>,
}

impl MetadataStore {
    pub fn get() -> &'static Self {
        static INSTANCE: OnceLock<MetadataStore> = OnceLock::new();
        INSTANCE.get_or_init(Self::load_embedded)
    }

    fn load_embedded() -> Self {
        let avatars: Vec<AvatarMeta> = serde_json::from_str(CHARACTERS_JSON).unwrap_or_default();
        let weapons: Vec<WeaponMeta> = serde_json::from_str(WEAPONS_JSON).unwrap_or_default();
        let relics: Vec<ReliquarySetMeta> =
            serde_json::from_str(ARTIFACTS_JSON).unwrap_or_default();
        let materials: Vec<MaterialMeta> = serde_json::from_str(MATERIALS_JSON).unwrap_or_default();
        let achievements: Vec<AchievementMeta> =
            serde_json::from_str(ACHIEVEMENTS_JSON).unwrap_or_default();
        let enemies: Vec<EnemyMeta> = serde_json::from_str(ENEMIES_JSON).unwrap_or_default();

        let avatar_by_id = avatars.iter().enumerate().map(|(i, a)| (a.id, i)).collect();
        let weapon_by_id = weapons.iter().enumerate().map(|(i, w)| (w.id, i)).collect();
        let material_by_id = materials
            .iter()
            .enumerate()
            .map(|(i, m)| (m.id, i))
            .collect();

        Self {
            avatars,
            weapons,
            relics,
            materials,
            achievements,
            enemies,
            avatar_by_id,
            weapon_by_id,
            material_by_id,
            char_stats: serde_json::from_str(CHAR_STATS_JSON).unwrap_or_default(),
            char_curve: serde_json::from_str(CHAR_CURVE_JSON).unwrap_or_default(),
            weapon_stats: serde_json::from_str(WEAPON_STATS_JSON).unwrap_or_default(),
            weapon_curve: serde_json::from_str(WEAPON_CURVE_JSON).unwrap_or_default(),
        }
    }

    pub fn achievement_by_id(&self, id: u32) -> Option<&AchievementMeta> {
        self.achievements.iter().find(|a| a.id == id)
    }

    pub fn avatars(&self) -> &[AvatarMeta] {
        &self.avatars
    }
    pub fn weapons(&self) -> &[WeaponMeta] {
        &self.weapons
    }
    pub fn reliquary_sets(&self) -> &[ReliquarySetMeta] {
        &self.relics
    }
    pub fn materials(&self) -> &[MaterialMeta] {
        &self.materials
    }
    pub fn enemies(&self) -> &[EnemyMeta] {
        &self.enemies
    }

    pub fn achievements(&self) -> &[AchievementMeta] {
        &self.achievements
    }

    /// 返回指定公历月日过生日的角色列表（`birthday_mmdd` 如 `0715`）。
    pub fn avatars_with_birthday(&self, month: u32, day: u32) -> Vec<&AvatarMeta> {
        let key = format!("{month:02}{day:02}");
        self.avatars
            .iter()
            .filter(|a| a.birthday_mmdd == key)
            .collect()
    }

    pub fn avatar_by_id(&self, id: u32) -> Option<&AvatarMeta> {
        self.avatar_by_id.get(&id).map(|&i| &self.avatars[i])
    }

    pub fn weapon_by_id(&self, id: u32) -> Option<&WeaponMeta> {
        self.weapon_by_id.get(&id).map(|&i| &self.weapons[i])
    }

    pub fn material_by_id(&self, id: u32) -> Option<&MaterialMeta> {
        self.material_by_id.get(&id).map(|&i| &self.materials[i])
    }

    pub fn avatar_name_by_id(&self, id: u32) -> String {
        self.avatar_by_id(id)
            .map(|a| a.name.clone())
            .unwrap_or_else(|| format!("角色#{id}"))
    }

    pub fn weapon_name_by_id(&self, id: u32) -> String {
        self.weapon_by_id(id)
            .map(|w| w.name.clone())
            .unwrap_or_else(|| format!("武器#{id}"))
    }

    pub fn material_name_by_id(&self, id: u32) -> String {
        self.material_by_id(id)
            .map(|m| m.name.clone())
            .unwrap_or_else(|| format!("材料#{id}"))
    }

    pub fn item_name_by_id(&self, id: u32) -> String {
        if let Some(a) = self.avatar_by_id(id) {
            return a.name.clone();
        }
        if let Some(w) = self.weapon_by_id(id) {
            return w.name.clone();
        }
        if let Some(m) = self.material_by_id(id) {
            return m.name.clone();
        }
        format!("未知物品 #{id}")
    }

    pub fn avatar_icon_url(&self, id: u32) -> Option<String> {
        self.avatar_by_id(id).map(|a| {
            // Enka CDN 收录更全（米游社旧 CDN 对新角色返回 404 / 连接超时）
            if !a.icon_enka.is_empty() {
                a.icon_enka.clone()
            } else if !a.icon_file.is_empty() {
                format!("https://enka.network/ui/{}.png", a.icon_file)
            } else {
                a.icon_url.clone()
            }
        })
    }

    pub fn weapon_icon_url(&self, id: u32) -> Option<String> {
        self.weapon_by_id(id).map(|w| w.icon_url())
    }

    pub fn avatar_by_name(&self, name: &str) -> Option<&AvatarMeta> {
        let target = name.trim();
        self.avatars.iter().find(|a| a.name == target).or_else(|| {
            self.avatars
                .iter()
                .find(|a| a.name.contains(target) || target.contains(&a.name))
        })
    }

    pub fn weapon_by_name(&self, name: &str) -> Option<&WeaponMeta> {
        let target = name.trim();
        self.weapons.iter().find(|w| w.name == target).or_else(|| {
            self.weapons
                .iter()
                .find(|w| w.name.contains(target) || target.contains(&w.name))
        })
    }

    pub fn find_material_id_by_keyword(&self, keyword: &str) -> Option<u32> {
        self.materials
            .iter()
            .find(|m| m.name.contains(keyword))
            .map(|m| m.id)
    }

    /// 角色在指定等级与突破阶数下的基础三维与额外突破属性百分比。
    pub fn avatar_base_stats_at_level(
        &self,
        slug: &str,
        level: u32,
        ascension: u32,
    ) -> Option<(f64, f64, f64, f64)> {
        let s = self.char_stats.get(slug)?;
        let lv_key = level.clamp(1, 100).to_string();
        let curves = self.char_curve.get(&lv_key);

        let cv = |cname: Option<&String>| -> f64 {
            match (curves, cname) {
                (Some(c), Some(n)) => c.get(n.as_str()).copied().unwrap_or(1.0),
                _ => 1.0,
            }
        };
        let hp_curve = cv(s.curve.hp.as_ref());
        let atk_curve = cv(s.curve.attack.as_ref());
        let def_curve = cv(s.curve.defense.as_ref());

        // promotion 表存的是各突破阶满级时的累计突破加成，取当前突破阶（ascension）对应的行即可，不累加。
        let mut promo: Option<&PromotionRow> = None;
        for row in &s.promotion {
            if row.maxlevel <= ascension_cap(ascension) {
                promo = Some(row);
            }
        }
        // 若目标等级达到 90 级且突破阶为 6，也包含 maxlevel == 90 的末行
        if level >= 90 {
            if let Some(last) = s.promotion.last() {
                promo = Some(last);
            }
        }
        let (p_hp, p_atk, p_def, p_spec) = match promo {
            Some(r) => (
                r.hp.unwrap_or(0.0),
                r.attack.unwrap_or(0.0),
                r.defense.unwrap_or(0.0),
                r.specialized.unwrap_or(0.0),
            ),
            None => (0.0, 0.0, 0.0, 0.0),
        };
        Some((
            s.base.hp.unwrap_or(0.0) * hp_curve + p_hp,
            s.base.attack.unwrap_or(0.0) * atk_curve + p_atk,
            s.base.defense.unwrap_or(0.0) * def_curve + p_def,
            p_spec,
        ))
    }

    pub fn avatar_base_stats_by_id(
        &self,
        id: u32,
        level: u32,
        ascension: u32,
    ) -> Option<(f64, f64, f64, f64)> {
        let a = self.avatar_by_id(id)?;
        self.avatar_base_stats_at_level(&a.slug, level, ascension)
    }

    pub fn weapon_base_stats_at_level(&self, weapon_id: u32, level: u32) -> Option<(f64, f64)> {
        let w = self.weapon_by_id(weapon_id)?;
        let s = self.weapon_stats.get(&w.slug)?;
        let lv_key = level.clamp(1, 90).to_string();
        let curves = self.weapon_curve.get(&lv_key);

        let cv = |cname: Option<&String>| -> f64 {
            match (curves, cname) {
                (Some(c), Some(n)) => c.get(n.as_str()).copied().unwrap_or(1.0),
                _ => 1.0,
            }
        };
        let atk_curve = cv(s.curve.attack.as_ref());
        let spec_curve = cv(s.curve.specialized.as_ref());

        // 武器 promotion 表按突破阶 0..=6 存放累计攻击加成（maxlevel 依次为 20/40/50/60/70/80/90）；
        // 副词条（暴伤/充能/精通等）不随突破增加，只随等级曲线成长：base.specialized × 曲线系数。
        let asc_idx = match level {
            0..=20 => 0,
            21..=40 => 1,
            41..=50 => 2,
            51..=60 => 3,
            61..=70 => 4,
            71..=80 => 5,
            _ => 6,
        };
        let add_atk = s
            .promotion
            .get(asc_idx)
            .or_else(|| s.promotion.last())
            .and_then(|r| r.attack)
            .unwrap_or(0.0);
        let spec_raw = s.base.specialized.unwrap_or(0.0);
        Some((
            s.base.attack.unwrap_or(0.0) * atk_curve + add_atk,
            if spec_raw.abs() < 1e-9 {
                0.0
            } else {
                spec_raw * spec_curve
            },
        ))
    }
}

fn ascension_cap(ascension: u32) -> u32 {
    match ascension {
        0 => 20,
        1 => 40,
        2 => 50,
        3 => 60,
        4 => 70,
        5 => 80,
        _ => 90,
    }
}

pub fn element_color_hex(element: &str) -> u32 {
    match element.trim() {
        "火" | "Pyro" => 0xef6c4d,
        "水" | "Hydro" => 0x3b9eff,
        "雷" | "Electro" => 0x9a6bff,
        "冰" | "Cryo" => 0x4db8d8,
        "风" | "Anemo" => 0x38b28a,
        "岩" | "Geo" => 0xd4a017,
        "草" | "Dendro" => 0x68b830,
        _ => 0x6b7280,
    }
}
