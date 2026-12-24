use serde::{Deserialize, Serialize};

/// 游戏内祈愿卡池类型，数值与米哈游 API 的 `gacha_type` 一致。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(into = "u32", try_from = "u32")]
pub enum GachaType {
    NewBie,
    Standard,
    ActivityAvatar,
    ActivityWeapon,
    SpecialActivityAvatar,
    ActivityCity,
    UgcStandard,
    UgcAvatarEvent,
    UgcAvatarMaleOne,
    UgcAvatarMaleTwo,
    UgcAvatarFemaleOne,
    UgcAvatarFemaleTwo,
}

impl From<GachaType> for u32 {
    fn from(t: GachaType) -> u32 {
        t.code()
    }
}

impl TryFrom<u32> for GachaType {
    type Error = String;

    fn try_from(value: u32) -> Result<Self, Self::Error> {
        Self::from_code(value).ok_or_else(|| format!("未知的 gacha_type: {value}"))
    }
}

impl GachaType {
    pub fn code(self) -> u32 {
        match self {
            Self::NewBie => 100,
            Self::Standard => 200,
            Self::ActivityAvatar => 301,
            Self::ActivityWeapon => 302,
            Self::SpecialActivityAvatar => 400,
            Self::ActivityCity => 500,
            Self::UgcStandard => 1000,
            Self::UgcAvatarEvent => 2000,
            Self::UgcAvatarMaleOne => 20011,
            Self::UgcAvatarMaleTwo => 20012,
            Self::UgcAvatarFemaleOne => 20021,
            Self::UgcAvatarFemaleTwo => 20022,
        }
    }

    pub fn from_code(code: u32) -> Option<Self> {
        Some(match code {
            100 => Self::NewBie,
            200 => Self::Standard,
            301 => Self::ActivityAvatar,
            302 => Self::ActivityWeapon,
            400 => Self::SpecialActivityAvatar,
            500 => Self::ActivityCity,
            1000 => Self::UgcStandard,
            2000 => Self::UgcAvatarEvent,
            20011 => Self::UgcAvatarMaleOne,
            20012 => Self::UgcAvatarMaleTwo,
            20021 => Self::UgcAvatarFemaleOne,
            20022 => Self::UgcAvatarFemaleTwo,
            _ => return None,
        })
    }

    /// 合并后的查询类型（对应原版 `ToQueryType`）：
    /// 角色活动祈愿 1/2 期合并为 301，千星奇域各类活动池合并为 2000。
    pub fn query_type(self) -> Self {
        match self {
            Self::SpecialActivityAvatar => Self::ActivityAvatar,
            Self::UgcAvatarMaleOne
            | Self::UgcAvatarMaleTwo
            | Self::UgcAvatarFemaleOne
            | Self::UgcAvatarFemaleTwo => Self::UgcAvatarEvent,
            other => other,
        }
    }

    pub fn uigf_query_code(self) -> u32 {
        self.query_type().code()
    }

    pub fn from_uigf_query(code: u32) -> Self {
        Self::from_code(code)
            .map(|t| t.query_type())
            .unwrap_or(Self::Standard)
    }

    pub fn label(self) -> &'static str {
        match self.query_type() {
            Self::NewBie => "新手祈愿",
            Self::Standard => "常驻祈愿",
            Self::ActivityAvatar => "角色活动祈愿",
            Self::ActivityWeapon => "武器活动祈愿",
            Self::ActivityCity => "集录祈愿",
            Self::UgcStandard => "千星·常驻祈愿",
            Self::UgcAvatarEvent | Self::UgcAvatarMaleOne | Self::UgcAvatarFemaleOne => {
                "千星·活动祈愿"
            }
            _ => "其他祈愿",
        }
    }

    pub fn is_valid_uigf_type(code: u32) -> bool {
        matches!(
            code,
            100 | 200 | 301 | 302 | 500 | 1000 | 2000 | 20011..=20022
        )
    }
}

/// 历史祈愿 API 请求的卡池列表（对应原版 `GachaLog.QueryTypes`）。
pub const QUERY_TYPES: [u32; 5] = [100, 200, 301, 302, 500];
/// 祈愿统计展示的 7 类卡池汇总（对应原版 `GachaStatistics` 的 7 个 `TypedWishSummary`）。
pub const SUMMARY_TYPES: [(u32, &str); 7] = [
    (301, "角色活动祈愿"),
    (302, "武器活动祈愿"),
    (500, "集录祈愿"),
    (200, "常驻祈愿"),
    (100, "新手祈愿"),
    (1000, "千星·常驻祈愿"),
    (2000, "千星·活动祈愿"),
];

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum Quality {
    Unknown,
    Three,
    Four,
    Five,
}

impl Quality {
    pub fn from_rank(rank: u32) -> Self {
        match rank {
            5 | 105 => Self::Five,
            4 => Self::Four,
            3 => Self::Three,
            _ => Self::Unknown,
        }
    }

    pub fn rank(self) -> u32 {
        match self {
            Self::Unknown => 0,
            Self::Three => 3,
            Self::Four => 4,
            Self::Five => 5,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Five => "5★",
            Self::Four => "4★",
            Self::Three => "3★",
            Self::Unknown => "未知",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GachaItem {
    /// 米哈游祈愿记录唯一 ID（雪花 ID），用于去重与 `end_id` 分页。
    pub id: i64,
    pub uid: String,
    /// 原始 `gacha_type`（例如 301 或 400）。
    pub gacha_type: u32,
    /// 归并后的查询类型（例如 400 归到 301）。
    pub query_type: u32,
    pub item_id: u32,
    pub name: String,
    /// `"角色"` / `"武器"` / 外部语言的对应字符串。
    pub item_type: String,
    pub quality: Quality,
    /// 带服务器时区偏移的时间。
    pub time: chrono::DateTime<chrono::FixedOffset>,
    /// 手动纠正后的 UP 标记（`None` 表示按规则自动推断）。
    pub is_up_override: Option<bool>,
}

impl GachaItem {
    pub fn is_weapon(&self) -> bool {
        let t = self.item_type.to_lowercase();
        if t.contains("武器") || t.contains("weapon") {
            return true;
        }
        if t.contains("角色") || t.contains("character") {
            return false;
        }
        let digits = self.item_id.to_string().len();
        digits == 5
    }

    pub fn is_character(&self) -> bool {
        !self.is_weapon()
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GachaArchive {
    pub uid: String,
    pub item_count: i64,
    pub last_updated: Option<String>,
}

/// 根据 UID 第 9 位判断服务器时区（美服 UTC-5，欧服 UTC+1，其余 UTC+8）。
pub fn server_tz_offset_hours(uid: &str) -> i32 {
    match uid.as_bytes().iter().nth_back(8).copied() {
        Some(b'6') => -5,
        Some(b'7') => 1,
        _ => 8,
    }
}

/// 根据 UID 推断米哈游服务器区域代码。
pub fn server_region(uid: &str) -> Option<&'static str> {
    match uid.as_bytes().iter().nth_back(8).copied() {
        Some(b'1'..=b'4') => Some("cn_gf01"),
        Some(b'5') => Some("cn_qd01"),
        Some(b'6') => Some("os_usa"),
        Some(b'7') => Some("os_euro"),
        Some(b'8') => Some("os_asia"),
        Some(b'9') => Some("os_cht"),
        _ => None,
    }
}

pub fn is_oversea_uid(uid: &str) -> bool {
    !matches!(
        uid.as_bytes().iter().nth_back(8).copied(),
        Some(b'1'..=b'5')
    )
}

/// 常驻池非限定五星角色/武器名称（用于自动推断“小保底歪了”）。
/// 不在名单中的五星默认视为当期 UP；武器池定轨等场景可在界面手动点击纠正并落库。
pub const STANDARD_FIVE_STAR_NAMES: &[&str] = &[
    "琴",
    "迪卢克",
    "七七",
    "莫娜",
    "刻晴",
    "提纳里",
    "迪希雅",
    "梦见月瑞希",
    "Jean",
    "Diluc",
    "Qiqi",
    "Mona",
    "Keqing",
    "Tighnari",
    "Dehya",
    "Mizuki",
    "Mizuki Yumemizuki",
    "天空之翼",
    "阿莫斯之弓",
    "狼的末路",
    "和璞鸢",
    "天空之刃",
    "天空之脊",
    "天空之卷",
    "天空之傲",
    "风鹰剑",
    "Skyward Harp",
    "Amos' Bow",
    "Wolf's Gravestone",
    "Primordial Jade Winged-Spear",
    "Skyward Blade",
    "Skyward Spine",
    "Skyward Atlas",
    "Skyward Pride",
    "Aquila Favonia",
];

pub fn is_standard_five_star(name: &str) -> bool {
    STANDARD_FIVE_STAR_NAMES
        .iter()
        .any(|known| name.eq_ignore_ascii_case(known))
}
