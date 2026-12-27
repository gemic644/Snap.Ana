//! 玩家档案与角色属性/圣遗物面板查询。

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::dailynote::compute_ds_v2;
use crate::error::{AppError, AppResult};
use crate::game_record::avatar_name_fallback;
use crate::hoyolab::{
    build_stoken_cookie, compute_ds_v1, filter_cookie_by_type, parse_cookie_kv, parse_retcode_data,
    random_ds_r_chars, random_ds_r_num, CookieType, HoyolabAccount,
};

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
    /// `true` 表示因 `index` 接口返回 5003 风控而降级自 `roleBasicInfo`，统计字段不完整（不能当作真实的 0 展示）。
    #[serde(default)]
    pub stats_unavailable: bool,
    /// 米游社社区头像 URL（左下角用户卡片主展示）。
    #[serde(default)]
    pub avatar_url: String,
    /// 游戏名片当前头像 URL（来自战绩 `index` 的 `cur_head_icon_url` / `AvatarUrl`，作社区头像失败时的回退）。
    #[serde(default)]
    pub game_avatar_url: String,
}

pub fn fetch_player_index(acc: &HoyolabAccount) -> AppResult<PlayerProfile> {
    let q = acc.query_role_id_server();
    let cn_index =
        format!("https://api-takumi-record.mihoyo.com/game_record/app/genshin/api/index?{q}");
    let os_index = format!("https://bbs-api-os.hoyolab.com/game_record/app/genshin/api/index?{q}");
    let cn_basic = format!(
        "https://api-takumi-record.mihoyo.com/game_record/app/genshin/api/roleBasicInfo?{q}"
    );
    let os_basic =
        format!("https://bbs-api-os.hoyolab.com/game_record/app/genshin/api/roleBasicInfo?{q}");
    // 并发拉取社区头像与战绩概览，避免社区接口耗时叠加到战绩查询上；
    // 左下角用户卡片优先展示社区头像（对齐原版 `UserInfo.AvatarUri`），失败时由界面回退到战绩头像。
    std::thread::scope(|s| {
        let bbs_handle = s.spawn(|| fetch_bbs_avatar_url(acc).unwrap_or_default());
        let mut profile = fetch_player_index_from(acc, &cn_index, &os_index, &cn_basic, &os_basic)?;
        profile.avatar_url = bbs_handle.join().unwrap_or_default();
        Ok(profile)
    })
}

/// 玩家概览查询（可注入端点便于离线测试）：当 `index` 返回 5003（战绩风控）时，
/// 自动降级查询弱风控的 `roleBasicInfo` 以回填昵称与冒险等阶；其余错误（如 Cookie 无效、UID 未绑定）原样返回。
pub fn fetch_player_index_from(
    acc: &HoyolabAccount,
    cn_index: &str,
    os_index: &str,
    cn_basic: &str,
    os_basic: &str,
) -> AppResult<PlayerProfile> {
    match acc.get_game_record(cn_index, os_index) {
        Ok(data) => parse_player_index_data(&data, &acc.uid),
        Err(e) => {
            if !is_risk_5003(&e) {
                return Err(e);
            }
            match acc.get_game_record(cn_basic, os_basic) {
                Ok(data) => parse_role_basic_info_data(&data, &acc.uid),
                Err(_) => Err(e),
            }
        }
    }
}

/// 从战绩 `index` / `roleBasicInfo` 响应解析角色头像：
/// 优先游戏名片当前头像 `cur_head_icon_url`，回退 `AvatarUrl` / `game_head_icon`。
fn avatar_from_game_record_data(data: &Value, role: &Value) -> String {
    for (obj, keys) in [
        (data, &["cur_head_icon_url"][..]),
        (role, &["game_head_icon", "AvatarUrl"]),
        (data, &["AvatarUrl"]),
    ] {
        let s = str_of(obj, keys);
        if s.starts_with("http://") || s.starts_with("https://") {
            return s;
        }
    }
    String::new()
}

/// 从米游社 `getUserFullInfo` 返回的 `user_info` 解析社区头像：
/// 对齐原版 `UserInfo.AvatarUri`：优先取 `avatar_ext.hd_resources` 中与 `avatar_type`
/// 对应的高清资源，其次取静态 PNG(4) / WebP(1) 资源（1=WebP, 2=APNG, 3=GIF, 4=PNG；
/// 动图当前位图控件不解码，故跳过）；再回退 `avatar_url`（协议相对地址补全为 https），
/// 最后回退官方默认头像图床。
pub fn parse_bbs_avatar_url(user_info: &Value, is_oversea: bool) -> String {
    if let Some(ext) = user_info.get("avatar_ext") {
        if let Some(arr) = ext.get("hd_resources").and_then(|v| v.as_array()) {
            let avatar_type = ext.get("avatar_type").and_then(|v| {
                v.as_i64()
                    .or_else(|| v.as_str().and_then(|s| s.trim().parse::<i64>().ok()))
            });
            // 原版按 `avatar_type` 选对应资源；本控件只静态解码 PNG(4) / WebP(1)，
            // 动图(APNG/GIF)不选，避免选中无法解码的资源导致整张头像空白。
            let mut formats: Vec<i64> = Vec::with_capacity(2);
            if let Some(t) = avatar_type {
                if t == 4 || t == 1 {
                    formats.push(t);
                }
            }
            for f in [4, 1] {
                if !formats.contains(&f) {
                    formats.push(f);
                }
            }
            for want_fmt in formats {
                for r in arr {
                    let fmt = r.get("format").and_then(|v| {
                        v.as_i64()
                            .or_else(|| v.as_str().and_then(|s| s.trim().parse::<i64>().ok()))
                    });
                    if fmt != Some(want_fmt) {
                        continue;
                    }
                    let url = normalize_http_url(&str_of(r, &["url"]));
                    if !url.is_empty() {
                        return url;
                    }
                }
            }
        }
    }
    let avatar_url = normalize_http_url(&str_of(user_info, &["avatar_url"]));
    if !avatar_url.is_empty() {
        return avatar_url;
    }
    let avatar_id = u32_of(user_info, &["avatar"]).max(1);
    if is_oversea {
        format!("https://img-os-static.hoyolab.com/avatar/avatar{avatar_id}.png")
    } else {
        format!("https://bbs-static.miyoushe.com/avatar/avatar{avatar_id}.png")
    }
}

fn normalize_http_url(raw: &str) -> String {
    let s = raw.trim();
    if let Some(rest) = s.strip_prefix("//") {
        format!("https://{rest}")
    } else if s.starts_with("http://") || s.starts_with("https://") {
        s.to_string()
    } else {
        String::new()
    }
}

fn send_full_info(
    acc: &HoyolabAccount,
    url: &str,
    ctype: CookieType,
    ver: &str,
    ua: &str,
) -> AppResult<Value> {
    let t = chrono::Utc::now().timestamp();
    let is_cn_app = ctype == CookieType::SToken;
    let ds = if is_cn_app {
        compute_ds_v1("24cf11fb14a84f0683e7cadf7c788ba2", t, &random_ds_r_chars())
    } else if ctype == CookieType::CookieToken {
        let raw_q = url.split_once('?').map(|(_, q)| q).unwrap_or("");
        let r = random_ds_r_num();
        compute_ds_v2("xV8v4Qu54lUKrEYFZkJhB8cuOh9Asafs", t, &r, "", raw_q)
    } else {
        String::new()
    };
    let cookie = if ctype == CookieType::SToken {
        build_stoken_cookie(&acc.cookie).unwrap_or_default()
    } else {
        filter_cookie_by_type(&acc.cookie, ctype)
    };
    let client = reqwest::blocking::Client::builder()
        .timeout(std::time::Duration::from_secs(acc.timeout_secs.clamp(1, 8)))
        .build()?;
    // 与战绩/绑定角色请求共用持久化设备身份与指纹，避免因设备不一致被风控拒绝。
    let cookie_fp = if !acc.device_fp.is_empty() {
        acc.device_fp.clone()
    } else {
        crate::hoyolab::extract_cookie_device_fp(&acc.cookie).unwrap_or_default()
    };
    let (device_id, device_fp) =
        crate::hoyolab::resolve_device_pair(&acc.device_id, &cookie_fp, url);
    let mut rb = client
        .get(url)
        .header("Cookie", cookie)
        .header("User-Agent", ua)
        .header("Accept", "application/json")
        .header("x-rpc-app_version", ver)
        .header("x-rpc-client_type", if is_cn_app { "2" } else { "5" })
        .header("x-rpc-device_id", &device_id)
        .header(
            "Referer",
            if acc.is_oversea {
                "https://www.hoyolab.com/"
            } else {
                "https://bbs.mihoyo.com/"
            },
        );
    if !ds.is_empty() {
        rb = rb.header("DS", ds);
    }
    if !device_fp.is_empty() {
        rb = rb.header("x-rpc-device_fp", &device_fp);
    }
    let json: Value = rb.send()?.json()?;
    parse_retcode_data(json)
}

/// 查询米游社 / HoYoLAB 社区用户头像（严格对齐原版 `UserClient` / `UserClientOversea`）：
/// - 国服优先走 stoken App 接口（K2 Gen1 DS + `x-rpc-client_type: 2`），无 stoken 时回退网页 `wapi` 接口（CookieToken + X4 Gen2 DS）；
/// - 海外走 `community/painter/wapi/user/full`（LToken Cookie，无 DS）。
pub fn fetch_bbs_avatar_url(acc: &HoyolabAccount) -> AppResult<String> {
    fetch_bbs_avatar_url_with_base(acc, None)
}

pub fn fetch_bbs_avatar_url_with_base(
    acc: &HoyolabAccount,
    base_override: Option<&str>,
) -> AppResult<String> {
    let kv = parse_cookie_kv(&acc.cookie);
    let aid = ["stuid", "account_id_v2", "account_id", "ltuid_v2", "ltuid"]
        .iter()
        .find_map(|k| kv.get(*k).filter(|s| !s.is_empty()))
        .cloned()
        .unwrap_or_default();
    if acc.is_oversea {
        let url = match base_override {
            Some(b) => format!("{}/os_full?uid={aid}", b.trim_end_matches('/')),
            None => "https://bbs-api-os.hoyolab.com/community/painter/wapi/user/full".to_string(),
        };
        let data = send_full_info(
            acc,
            &url,
            CookieType::LToken,
            "4.20.0",
            "Mozilla/5.0 (Windows NT 10.0; Win64; x64) miHoYoBBSOversea/4.20.0",
        )?;
        let uinfo = data.get("user_info").unwrap_or(&data);
        return Ok(parse_bbs_avatar_url(uinfo, true));
    }

    if build_stoken_cookie(&acc.cookie).is_some() {
        let url = match base_override {
            Some(b) => format!("{}/cn_full?uid={aid}", b.trim_end_matches('/')),
            None => format!("https://bbs-api.miyoushe.com/user/api/getUserFullInfo?uid={aid}"),
        };
        if let Ok(data) = send_full_info(
            acc,
            &url,
            CookieType::SToken,
            "2.119.0",
            "Mozilla/5.0 (Linux; Android 15) Mobile miHoYoBBS/2.119.0",
        ) {
            let uinfo = data.get("user_info").unwrap_or(&data);
            return Ok(parse_bbs_avatar_url(uinfo, false));
        }
    }

    if aid.is_empty() && !crate::hoyolab::has_cookie_token(&acc.cookie) {
        return Ok(String::new());
    }
    let url = match (base_override, aid.is_empty()) {
        (Some(b), false) => format!("{}/cn_wapi_full?uid={aid}", b.trim_end_matches('/')),
        (Some(b), true) => format!("{}/cn_wapi_full", b.trim_end_matches('/')),
        (None, false) => {
            format!("https://bbs-api.miyoushe.com/user/wapi/getUserFullInfo?uid={aid}&gids=2")
        }
        (None, true) => "https://bbs-api.miyoushe.com/user/wapi/getUserFullInfo?gids=2".to_string(),
    };
    let data = send_full_info(
        acc,
        &url,
        CookieType::CookieToken,
        "2.119.0",
        "Mozilla/5.0 (Windows NT 10.0; Win64; x64) miHoYoBBS/2.119.0",
    )?;
    let uinfo = data.get("user_info").unwrap_or(&data);
    Ok(parse_bbs_avatar_url(uinfo, false))
}

/// 查询单个游戏角色的名片头像（弱风控的 `roleBasicInfo` 返回的 `AvatarUrl`）。
pub fn fetch_role_avatar_url(acc: &HoyolabAccount) -> AppResult<String> {
    let q = acc.query_role_id_server();
    let cn_basic = format!(
        "https://api-takumi-record.mihoyo.com/game_record/app/genshin/api/roleBasicInfo?{q}"
    );
    let os_basic =
        format!("https://bbs-api-os.hoyolab.com/game_record/app/genshin/api/roleBasicInfo?{q}");
    let data = acc.get_game_record(&cn_basic, &os_basic)?;
    let url = avatar_from_game_record_data(&data, &data);
    if url.is_empty() {
        return Err(AppError::Parse("roleBasicInfo 未返回角色头像".into()));
    }
    Ok(url)
}

pub fn is_risk_5003(e: &AppError) -> bool {
    matches!(e, AppError::Api { code: 5003, .. })
}

/// 解析 `roleBasicInfo` 返回的 `data`（字段：`AvatarUrl` / `nickname` / `region` / `level` / `card_play_level`）。
/// 由已验证的绑定角色列表（`getUserGameRolesByStoken` 返回，含真实游戏昵称与等级）
/// 构造基础档案，用于 `index` 战绩接口风控/失败时保证登录流程仍能正常完成。
pub fn profile_from_game_role(role: &crate::hoyolab::GameRole) -> PlayerProfile {
    PlayerProfile {
        nickname: role.nickname.trim().to_string(),
        level: role.level,
        uid: role.game_uid.clone(),
        stats_unavailable: true,
        ..Default::default()
    }
}

pub fn parse_role_basic_info_data(data: &Value, uid: &str) -> AppResult<PlayerProfile> {
    if data.is_null() || !data.is_object() {
        return Err(AppError::Parse("角色基础信息接口返回空数据".into()));
    }
    let nickname = str_of(data, &["nickname", "name"]);
    if nickname.is_empty() {
        return Err(AppError::Parse("角色基础信息未返回昵称".into()));
    }
    Ok(PlayerProfile {
        nickname,
        level: u32_of(data, &["level"]),
        uid: uid.to_string(),
        game_avatar_url: avatar_from_game_record_data(data, data),
        stats_unavailable: true,
        ..Default::default()
    })
}

/// 解析米游社 `index` 接口返回的 `data`（字段与原版 `PlayerInfo` DTO 对齐）。
pub fn parse_player_index_data(data: &Value, uid: &str) -> AppResult<PlayerProfile> {
    if data.is_null() || !data.is_object() {
        return Err(AppError::Parse("玩家档案返回空数据".into()));
    }
    let stats = data.get("stats").unwrap_or(&Value::Null);
    let role = data.get("role").unwrap_or(&Value::Null);
    let nickname = {
        let n = str_of(role, &["nickname", "name"]);
        if n.is_empty() {
            str_of(&data, &["nickname", "name"])
        } else {
            n
        }
    };
    let mut regions = Vec::new();
    // 真实接口字段为 `world_explorations`（兼容旧版 `explorations`）；
    // `exploration_percentage` 单位是千分比（1000 = 100%）。
    let expl = data
        .get("world_explorations")
        .or_else(|| data.get("explorations"))
        .and_then(|v| v.as_array());
    if let Some(arr) = expl {
        for r in arr {
            let name = str_of(r, &["name", "region_name"]);
            let pct = r
                .get("exploration_percentage")
                .and_then(|v| v.as_f64())
                .map(|raw| raw / 1000.0)
                .or_else(|| {
                    let raw = r.get("percentage").and_then(|v| v.as_f64())?;
                    Some(if raw > 1.0 { raw / 100.0 } else { raw })
                })
                .unwrap_or(0.0);
            if !name.is_empty() {
                regions.push((name, pct.clamp(0.0, 1.0)));
            }
        }
    }
    Ok(PlayerProfile {
        nickname,
        level: u32_of(role, &["level"]).max(u32_of(&data, &["level"])),
        world_level: u32_of(stats, &["world_level"]).max(u32_of(&data, &["world_level"])),
        uid: uid.to_string(),
        avatar_count: u32_of(stats, &["avatar_number"]),
        achievement_count: u32_of(stats, &["achievement_number"]),
        abyss_floor: str_of(stats, &["spiral_abyss"]),
        active_days: u32_of(stats, &["active_day_number"]),
        regions,
        stats_unavailable: false,
        avatar_url: String::new(),
        game_avatar_url: avatar_from_game_record_data(data, role),
    })
}

/// 将米游社元素标识（中文、数字枚举或英文元素名）转换为中文属性名。
pub fn element_label(v: &Value) -> String {
    let raw = str_of(&serde_json::json!({ "v": v }), &["v"]);
    match raw.trim().to_lowercase().as_str() {
        "1" | "pyro" | "fire" | "火" | "火元素" => "火".to_string(),
        "2" | "hydro" | "water" | "水" | "水元素" => "水".to_string(),
        "3" | "dendro" | "grass" | "wood" | "草" | "草元素" => "草".to_string(),
        "4" | "electro" | "electric" | "雷" | "雷元素" => "雷".to_string(),
        "5" | "cryo" | "ice" | "冰" | "冰元素" => "冰".to_string(),
        "7" | "anemo" | "wind" | "风" | "风元素" => "风".to_string(),
        "8" | "geo" | "rock" | "岩" | "岩元素" => "岩".to_string(),
        _ => {
            if raw.is_empty() || raw == "0" {
                String::new()
            } else {
                raw
            }
        }
    }
}

fn rarity_of(v: &Value) -> u32 {
    let raw = str_of(&serde_json::json!({ "v": v }), &["v"]);
    if let Ok(n) = raw.trim().parse::<u32>() {
        return if n == 105 { 5 } else { n };
    }
    let u = raw.trim().to_uppercase();
    if u.contains("ORANGE") || u.contains("GOLD") || u.contains("RED") {
        5
    } else if u.contains("PURPLE") {
        4
    } else if u.contains("BLUE") {
        3
    } else if u.contains("GREEN") {
        2
    } else if u.contains("WHITE") {
        1
    } else {
        0
    }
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
    Ok(parse_character_list_data(&data))
}

/// 解析 `character/list` 返回的 `data`（含 `list` 数组）。
pub fn parse_character_list_data(data: &Value) -> Vec<CharacterSummary> {
    let meta = crate::metadata::MetadataStore::get();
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
            Some(w @ Value::Object(_)) => {
                let n = str_of(w, &["name", "title"]);
                if n.is_empty() {
                    let wid = u32_of(w, &["id"]);
                    if wid > 0 {
                        meta.weapon_name_by_id(wid)
                    } else {
                        String::new()
                    }
                } else {
                    n
                }
            }
            Some(Value::String(s)) => s.clone(),
            _ => str_of(c, &["weapon_name"]),
        };
        let icon = str_of(c, &["icon", "side_icon"]);
        out.push(CharacterSummary {
            id,
            name,
            level: u32_of(c, &["level"]),
            rarity: rarity_of(
                c.get("rarity")
                    .or_else(|| c.get("quality"))
                    .unwrap_or(&Value::Null),
            ),
            element: element_label(
                c.get("element")
                    .or_else(|| c.get("element_attr_name"))
                    .unwrap_or(&Value::Null),
            ),
            icon,
            weapon_name,
        });
    }
    out.sort_by(|a, b| {
        b.rarity
            .cmp(&a.rarity)
            .then(b.level.cmp(&a.level))
            .then(a.id.cmp(&b.id))
    });
    out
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

/// 把米游社 `property_type`（数字枚举如 20/2000 或字符串 `FIGHT_PROP_CRITICAL`）映射为中文词条名。
/// 百分比词条统一带 `%` 后缀（如 `攻击力%`），与圣遗物评分器的词条解析保持一致。
pub fn fight_property_name(v: &Value) -> String {
    let code: i64 = match v {
        Value::Number(n) => n.as_i64().unwrap_or(-1),
        Value::String(s) => {
            let t = s.trim();
            if let Ok(n) = t.parse::<i64>() {
                n
            } else {
                return match t.to_uppercase().as_str() {
                    "FIGHT_PROP_BASE_HP" => "基础生命值",
                    "FIGHT_PROP_HP" => "生命值",
                    "FIGHT_PROP_HP_PERCENT" => "生命值%",
                    "FIGHT_PROP_BASE_ATTACK" => "基础攻击力",
                    "FIGHT_PROP_ATTACK" => "攻击力",
                    "FIGHT_PROP_ATTACK_PERCENT" => "攻击力%",
                    "FIGHT_PROP_BASE_DEFENSE" => "基础防御力",
                    "FIGHT_PROP_DEFENSE" => "防御力",
                    "FIGHT_PROP_DEFENSE_PERCENT" => "防御力%",
                    "FIGHT_PROP_CRITICAL" => "暴击率",
                    "FIGHT_PROP_CRITICAL_HURT" => "暴击伤害",
                    "FIGHT_PROP_CHARGE_EFFICIENCY" => "元素充能效率",
                    "FIGHT_PROP_HEAL_ADD" => "治疗加成",
                    "FIGHT_PROP_HEALED_ADD" => "受治疗加成",
                    "FIGHT_PROP_ELEMENT_MASTERY" => "元素精通",
                    "FIGHT_PROP_PHYSICAL_SUB_HURT" => "物理抗性",
                    "FIGHT_PROP_PHYSICAL_ADD_HURT" => "物理伤害加成",
                    "FIGHT_PROP_FIRE_ADD_HURT" => "火元素伤害加成",
                    "FIGHT_PROP_ELEC_ADD_HURT" => "雷元素伤害加成",
                    "FIGHT_PROP_WATER_ADD_HURT" => "水元素伤害加成",
                    "FIGHT_PROP_GRASS_ADD_HURT" => "草元素伤害加成",
                    "FIGHT_PROP_WIND_ADD_HURT" => "风元素伤害加成",
                    "FIGHT_PROP_ROCK_ADD_HURT" => "岩元素伤害加成",
                    "FIGHT_PROP_ICE_ADD_HURT" => "冰元素伤害加成",
                    "FIGHT_PROP_MAX_HP" => "生命值上限",
                    "FIGHT_PROP_CUR_ATTACK" => "攻击力上限",
                    "FIGHT_PROP_CUR_DEFENSE" => "防御力上限",
                    _ => return t.to_string(),
                }
                .to_string();
            }
        }
        _ => -1,
    };
    match code {
        1 => "基础生命值",
        2 => "生命值",
        3 => "生命值%",
        4 => "基础攻击力",
        5 => "攻击力",
        6 => "攻击力%",
        7 => "基础防御力",
        8 => "防御力",
        9 => "防御力%",
        20 => "暴击率",
        22 => "暴击伤害",
        23 => "元素充能效率",
        26 => "治疗加成",
        27 => "受治疗加成",
        28 => "元素精通",
        29 => "物理抗性",
        30 => "物理伤害加成",
        40 => "火元素伤害加成",
        41 => "雷元素伤害加成",
        42 => "水元素伤害加成",
        43 => "草元素伤害加成",
        44 => "风元素伤害加成",
        45 => "岩元素伤害加成",
        46 => "冰元素伤害加成",
        50 => "火元素抗性",
        51 => "雷元素抗性",
        52 => "水元素抗性",
        53 => "草元素抗性",
        54 => "风元素抗性",
        55 => "岩元素抗性",
        56 => "冰元素抗性",
        2000 => "生命值上限",
        2001 => "攻击力",
        2002 => "防御力",
        _ => return String::new(),
    }
    .to_string()
}

fn is_percent_prop(v: &Value) -> bool {
    matches!(
        fight_property_name(v).as_str(),
        "生命值%"
            | "攻击力%"
            | "防御力%"
            | "暴击率"
            | "暴击伤害"
            | "元素充能效率"
            | "治疗加成"
            | "受治疗加成"
            | "物理伤害加成"
            | "火元素伤害加成"
            | "雷元素伤害加成"
            | "水元素伤害加成"
            | "草元素伤害加成"
            | "风元素伤害加成"
            | "岩元素伤害加成"
            | "冰元素伤害加成"
            | "物理抗性"
            | "火元素抗性"
            | "雷元素抗性"
            | "水元素抗性"
            | "草元素抗性"
            | "风元素抗性"
            | "岩元素抗性"
            | "冰元素抗性"
    )
}

fn format_prop_value(raw: &Value, percent_prop: bool) -> String {
    match raw {
        Value::String(s) => {
            let t = s.trim();
            if t.is_empty() {
                return String::new();
            }
            if percent_prop && !t.ends_with('%') {
                if let Ok(f) = t.parse::<f64>() {
                    // API 对 BaseProperty.final 与 ReliquaryProperty.value 均返回百分数数值字符串（如 "67.4"）
                    let scaled = if f.abs() < 1.0 && f != 0.0 {
                        f * 100.0
                    } else {
                        f
                    };
                    return format!("{scaled:.1}%");
                }
            }
            t.to_string()
        }
        Value::Number(n) => {
            let f = n.as_f64().unwrap_or(0.0);
            if percent_prop {
                let scaled = if f.abs() < 1.0 { f * 100.0 } else { f };
                format!("{scaled:.1}%")
            } else if f.fract().abs() < 1e-6 {
                format!("{}", f.round() as i64)
            } else {
                format!("{f:.1}")
            }
        }
        _ => String::new(),
    }
}

fn parse_property(p: &Value) -> (String, String) {
    let explicit = str_of(p, &["property_name", "name"]);
    let pt = p.get("property_type").unwrap_or(&Value::Null);
    let is_pct = is_percent_prop(pt);
    let name = if !explicit.is_empty() {
        explicit
    } else {
        fight_property_name(pt)
    };

    // `ReliquaryProperty` 有 `value`；`BaseProperty` 面板属性有 `final` / `base` / `add`（不含 `value`）
    let value = if let Some(val) = p.get("value").or_else(|| p.get("final_value")) {
        format_prop_value(val, is_pct)
    } else if let Some(fin) = p.get("final") {
        let f_str = format_prop_value(fin, is_pct);
        let base_str = p
            .get("base")
            .map(|v| format_prop_value(v, is_pct))
            .unwrap_or_default();
        let add_str = p
            .get("add")
            .map(|v| format_prop_value(v, is_pct))
            .unwrap_or_default();
        if !base_str.is_empty() && !add_str.is_empty() && add_str != "0" && add_str != "0.0%" {
            format!("{f_str} ({base_str}+{add_str})")
        } else {
            f_str
        }
    } else {
        p.get("base_value")
            .map(|v| format_prop_value(v, is_pct))
            .unwrap_or_default()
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
    Ok(parse_character_details_data(&data))
}

/// 解析 `character/detail` 返回的 `data`（含 `list` 数组）。
pub fn parse_character_details_data(data: &Value) -> Vec<CharacterDetail> {
    let arr = data
        .get("list")
        .and_then(|v| v.as_array())
        .cloned()
        .unwrap_or_default();
    arr.iter().map(parse_character_detail).collect()
}

/// 解析单个 `DetailedCharacter` 对象（`base` / `weapon` / `relics` / `constellations` / `selected_properties`）。
pub fn parse_character_detail(c: &Value) -> CharacterDetail {
    let meta = crate::metadata::MetadataStore::get();
    let base = c.get("base").filter(|b| b.is_object()).unwrap_or(c);
    let id = u32_of(base, &["id", "avatar_id"]);
    let mut name = str_of(base, &["name"]);
    if name.is_empty() {
        name = avatar_name_fallback(id);
    }

    // 真实接口武器字段位于顶层 `weapon`（名称可能为字符串或缺失，需要按武器 ID 查内嵌元数据补齐）
    let weapon_v = c
        .get("weapon")
        .filter(|w| w.is_object())
        .or_else(|| base.get("weapon").filter(|w| w.is_object()))
        .unwrap_or(&Value::Null);
    let weapon_id = u32_of(weapon_v, &["id", "weapon_id"]);
    let mut weapon_name = str_of(weapon_v, &["name", "title"]);
    if weapon_name.is_empty() && weapon_id > 0 {
        weapon_name = meta.weapon_name_by_id(weapon_id);
    }
    let weapon_rarity = if weapon_v.get("rarity").is_some() {
        rarity_of(weapon_v.get("rarity").unwrap())
    } else {
        meta.weapon_by_id(weapon_id).map(|w| w.rarity).unwrap_or(0)
    };

    // 命座：真实接口 `base.actived_constellation_num` 或 `constellations` 中 `is_actived == true` 的数量
    let actived_from_arr = c
        .get("constellations")
        .and_then(|v| v.as_array())
        .map(|arr| {
            arr.iter()
                .filter(|item| {
                    item.get("is_actived")
                        .and_then(|b| b.as_bool())
                        .unwrap_or(false)
                })
                .count() as u32
        })
        .unwrap_or(0);
    let constellation = u32_of(base, &["actived_constellation_num"])
        .max(u32_of(c, &["constellation"]))
        .max(actived_from_arr);

    let mut relics = Vec::new();
    if let Some(rarr) = c
        .get("relics")
        .or_else(|| c.get("reliquaries"))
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
            // 真实接口副词条字段名为 `sub_property_list`（兼容旧名 `sub_properties`）
            if let Some(sarr) = r
                .get("sub_property_list")
                .or_else(|| r.get("sub_properties"))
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
            let rarity = if r.get("rarity").is_some() {
                rarity_of(r.get("rarity").unwrap())
            } else {
                5
            };
            relics.push(ReliquaryInfo {
                pos: i32_of(r, &["pos"]),
                name: str_of(r, &["name"]),
                rarity,
                level: u32_of(r, &["level"]),
                main_prop_name: mp_name,
                main_prop_value: mp_val,
                sub_stats: subs,
            });
        }
    }

    let mut properties = Vec::new();
    if let Some(plist) = c
        .get("selected_properties")
        .or_else(|| c.get("properties"))
        .or_else(|| c.get("fight_property_list"))
        .and_then(|v| v.as_array())
    {
        for p in plist {
            let (n, v) = parse_property(p);
            if !n.is_empty() {
                properties.push(FightPropertyEntry { name: n, value: v });
            }
        }
    }

    // 套装名：优先取圣遗物自身 `set.name`（出现最多的一套），兼容顶层 `reliquary_set` 或回退到第一件圣遗物名
    let set_name = {
        let mut set_counts: std::collections::HashMap<String, usize> =
            std::collections::HashMap::new();
        if let Some(rarr) = c
            .get("relics")
            .or_else(|| c.get("reliquaries"))
            .and_then(|v| v.as_array())
        {
            for r in rarr {
                if let Some(s) = r.get("set") {
                    let sn = str_of(s, &["name"]);
                    if !sn.is_empty() {
                        *set_counts.entry(sn).or_insert(0) += 1;
                    }
                }
            }
        }
        set_counts
            .into_iter()
            .max_by_key(|(_, cnt)| *cnt)
            .map(|(name, _)| name)
            .or_else(|| {
                c.get("reliquary_set")
                    .map(|s| str_of(s, &["name"]))
                    .filter(|s| !s.is_empty())
            })
            .unwrap_or_else(|| relics.first().map(|r| r.name.clone()).unwrap_or_default())
    };

    CharacterDetail {
        id,
        name,
        level: u32_of(base, &["level"]),
        ascension: u32_of(base, &["promote_level", "act_level"]),
        rarity: if base.get("rarity").is_some() {
            rarity_of(base.get("rarity").unwrap())
        } else {
            u32_of(base, &["quality"])
        },
        constellation,
        weapon_name,
        weapon_rarity,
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
        stats_unavailable: false,
        avatar_url: String::new(),
        game_avatar_url: String::new(),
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
