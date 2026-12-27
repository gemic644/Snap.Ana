//! 多通行证账号（用户）模型与身份识别。
//!
//! 账号列表随 `AppSettings` 持久化，是否落盘由 `AppSettings::remember_cookie` 决定：
//! 勾选「在本机记住登录」时随设置写入本地磁盘，否则只保留在内存中。

use md5::Digest;
use serde::{Deserialize, Serialize};

use crate::hoyolab::GameRole;

/// 一个已登录的通行证账号（原版「用户」列表的一项）。
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Account {
    /// 账号身份：通行证 aid（缺失时退化为 mid，再缺失时退化为 Cookie 摘要）。
    pub id: String,
    /// 通行证昵称（扫码登录可取得；手动填写 Cookie 时为空）。
    pub name: String,
    pub cookie: String,
    /// 是否为国际服账号（决定绑定角色与刷新 Cookie 使用的接口）。
    #[serde(default)]
    pub is_oversea: bool,
    /// 账号绑定的游戏角色（原版「角色」列表）。
    #[serde(default)]
    pub roles: Vec<GameRole>,
    /// 当前选中的角色 UID。
    #[serde(default)]
    pub uid: String,
    /// 米游社社区头像 URL（登录或刷新资料时从 `getUserFullInfo` 拉取，供侧栏与账号弹出层展示）。
    #[serde(default)]
    pub avatar_url: String,
}

impl Account {
    /// 列表与提示中显示的名称：通行证昵称 → 当前角色昵称 → `通行证 {id}`。
    pub fn display_name(&self) -> String {
        let name = self.name.trim();
        if !name.is_empty() {
            return name.to_string();
        }
        let role = self
            .roles
            .iter()
            .find(|r| r.game_uid == self.uid)
            .or_else(|| self.roles.first());
        if let Some(nickname) = role.map(|r| r.nickname.trim()).filter(|n| !n.is_empty()) {
            return nickname.to_string();
        }
        let id = self.id.trim();
        let label = id.strip_prefix("cookie:").map(|h| &h[..8.min(h.len())]);
        match label {
            Some(short) => format!("通行证 {short}"),
            None => format!("通行证 {id}"),
        }
    }
}

/// 账号身份：优先通行证 aid，其次 mid，都没有时退化为 Cookie 摘要（同一份 Cookie 视为同一账号）。
pub fn account_key(cookie: &str) -> String {
    let kv = crate::hoyolab::parse_cookie_kv(cookie);
    let pick = |keys: &[&str]| {
        keys.iter()
            .filter_map(|k| kv.get(*k))
            .map(|v| v.trim())
            .find(|v| !v.is_empty())
            .map(str::to_string)
    };
    if let Some(aid) = pick(&["account_id_v2", "stuid", "account_id", "ltuid_v2", "ltuid"]) {
        return aid;
    }
    if let Some(mid) = pick(&["account_mid_v2", "mid", "stmid", "ltmid_v2"]) {
        return format!("mid:{mid}");
    }
    let digest = md5::Md5::digest(cookie.trim().as_bytes());
    format!("cookie:{digest:x}")
}

/// 由一份凭据构造账号（旧版本只有一份 Cookie 时的迁移）。
pub fn account_from_cookie(cookie: &str, uid: &str) -> Account {
    let cookie = cookie.trim().to_string();
    let uid = uid.trim().to_string();
    Account {
        id: account_key(&cookie),
        name: String::new(),
        is_oversea: is_oversea(&uid, &[]),
        cookie,
        roles: Vec::new(),
        uid,
        avatar_url: String::new(),
    }
}

/// 账号是否为国际服：优先看绑定角色区服，其次看 UID 首位（空 UID 视为国服）。
pub fn is_oversea(uid: &str, roles: &[GameRole]) -> bool {
    if let Some(role) = roles.first() {
        return role.region.starts_with("os_");
    }
    !uid.trim().is_empty() && crate::models::is_oversea_uid(uid)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn account_key_prefers_aid_then_mid_then_cookie_digest() {
        assert_eq!(
            account_key("cookie_token_v2=x; account_id_v2=10001; mid=abc"),
            "10001"
        );
        assert_eq!(account_key("stoken=x; stuid=20002"), "20002");
        assert_eq!(account_key("stoken=x; account_mid_v2=mid-1"), "mid:mid-1");
        let a = account_key("stoken=only");
        assert!(a.starts_with("cookie:"));
        assert_eq!(a, account_key(" stoken=only "));
        assert_ne!(a, account_key("stoken=other"));
    }

    #[test]
    fn display_name_falls_back_from_passport_name_to_role_nickname() {
        let role = GameRole {
            game_uid: "123456789".into(),
            nickname: "胡桃本桃".into(),
            region: "cn_gf01".into(),
            region_name: "天空岛".into(),
            level: 60,
            avatar_url: String::new(),
        };
        let mut account = account_from_cookie("account_id_v2=1", "123456789");
        assert_eq!(account.display_name(), "通行证 1");
        account.roles = vec![role];
        assert_eq!(account.display_name(), "胡桃本桃");
        account.name = " 德丽哈哈哈 ".into();
        assert_eq!(account.display_name(), "德丽哈哈哈");
    }

    #[test]
    fn oversea_is_decided_by_role_region_then_uid() {
        let os_role = GameRole {
            game_uid: "612345678".into(),
            nickname: "n".into(),
            region: "os_usa".into(),
            region_name: "美服".into(),
            level: 60,
            avatar_url: String::new(),
        };
        assert!(is_oversea("612345678", std::slice::from_ref(&os_role)));
        assert!(is_oversea("612345678", &[]));
        assert!(!is_oversea("123456789", &[]));
        assert!(!is_oversea("", &[]));
    }
}
