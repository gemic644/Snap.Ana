use serde::{Deserialize, Serialize};

use crate::accounts::Account;
use crate::dailynote::DailyNote;
use crate::error::AppResult;
use crate::launcher::LaunchConfig;
use crate::storage::{default_data_dir, Database};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AppSettings {
    pub appearance_dark: bool,
    pub accent_index: usize,
    pub launch: LaunchConfig,
    pub uid_input: String,
    pub cookie: String,
    pub remember_cookie: bool,
    /// 已登录的通行证账号列表；与 `cookie` 一样只在 `remember_cookie` 为真时落盘。
    #[serde(default)]
    pub accounts: Vec<Account>,
    pub auto_refresh_note: bool,
    pub auto_refresh_note_secs: u64,
    /// 启动时/每天自动签到（默认关闭，避免升级后未经同意主动领取）
    #[serde(default)]
    pub auto_sign_in: bool,
    #[serde(default)]
    pub unlocker: crate::injector::UnlockerOptions,
    /// 「自动化任务」联动（游戏启动后拉起 BetterGI），全局开关，不随启动预设切换
    #[serde(default)]
    pub automation: crate::launcher::automation::AutomationConfig,
    /// 启动时自动检查更新（默认开启，发现新版本仅提示不静默安装）
    #[serde(default = "default_true")]
    pub auto_check_update: bool,
    /// 可选：“无感验证”接口 URL 模板（`{0}`=gt，`{1}`=challenge）；留空时触发 Geetest 会打开浏览器完成验证
    #[serde(default)]
    pub geetest_custom_url: String,
}

fn default_true() -> bool {
    true
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            appearance_dark: false,
            accent_index: 0,
            launch: LaunchConfig::default(),
            uid_input: String::new(),
            cookie: String::new(),
            remember_cookie: false,
            accounts: Vec::new(),
            auto_refresh_note: false,
            auto_refresh_note_secs: 180,
            auto_sign_in: false,
            unlocker: crate::injector::UnlockerOptions::default(),
            automation: crate::launcher::automation::AutomationConfig::default(),
            auto_check_update: true,
            geetest_custom_url: String::new(),
        }
    }
}

/// `cookie.local` 存放在对应数据库所在目录：
/// 正式默认库位于 `default_data_dir()/gacha.sqlite`，因此 `cookie.local` 路径与原先一致；
/// 测试使用临时数据库时，`cookie.local` 只会写入/删除该临时库目录，避免误删真实用户凭据。
fn cookie_local_path(db: &Database) -> std::path::PathBuf {
    db.path
        .parent()
        .map(|p| p.to_path_buf())
        .unwrap_or_else(default_data_dir)
        .join("cookie.local")
}

impl AppSettings {
    pub fn load(db: &Database) -> Self {
        let mut s = db
            .get_kv("app_settings_v1")
            .ok()
            .flatten()
            .and_then(|v| serde_json::from_str::<Self>(&v).ok())
            .unwrap_or_default();
        if !s.remember_cookie {
            s.cookie.clear();
            s.accounts.clear();
        } else if let Ok(raw) = std::fs::read_to_string(cookie_local_path(db)) {
            if !raw.trim().is_empty() {
                s.cookie = raw;
            }
        }
        s
    }

    pub fn save(&self, db: &Database) -> AppResult<()> {
        let mut copy = self.clone();
        if !copy.remember_cookie {
            copy.cookie.clear();
            // 未勾选记住登录：账号列表里的其它 Cookie 同样不落盘
            copy.accounts.clear();
        }
        db.set_kv("app_settings_v1", &serde_json::to_string(&copy)?)?;
        let cookie_path = cookie_local_path(db);
        if self.remember_cookie && !self.cookie.trim().is_empty() {
            if let Some(parent) = cookie_path.parent() {
                std::fs::create_dir_all(parent)?;
            }
            std::fs::write(cookie_path, self.cookie.trim())?;
        } else if cookie_path.exists() {
            let _ = std::fs::remove_file(cookie_path);
        }
        Ok(())
    }

    /// 需要从日志与诊断报告中脱敏的 Cookie：当前凭据与账号列表中的全部 Cookie。
    pub fn cookies_for_redaction(&self) -> Vec<&str> {
        let mut all: Vec<&str> = std::iter::once(self.cookie.as_str())
            .chain(self.accounts.iter().map(|a| a.cookie.as_str()))
            .filter(|c| !c.trim().is_empty())
            .collect();
        all.sort_unstable();
        all.dedup();
        all
    }
}

pub fn load_daily_note_cache(db: &Database) -> Option<DailyNote> {
    db.get_kv("daily_note_cache")
        .ok()
        .flatten()
        .and_then(|s| serde_json::from_str(&s).ok())
}

pub fn save_daily_note_cache(db: &Database, note: &DailyNote) -> AppResult<()> {
    db.set_kv("daily_note_cache", &serde_json::to_string(note)?)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_db() -> (tempfile::TempDir, Database) {
        let dir = tempfile::tempdir().unwrap();
        let db = Database::open(&dir.path().join("settings.sqlite")).unwrap();
        (dir, db)
    }

    fn account(cookie: &str, name: &str) -> Account {
        Account {
            id: crate::accounts::account_key(cookie),
            name: name.into(),
            cookie: cookie.into(),
            is_oversea: false,
            roles: Vec::new(),
            uid: "123456789".into(),
            avatar_url: String::new(),
        }
    }

    #[test]
    fn accounts_reach_disk_only_when_remembering_cookie() {
        let (_dir, db) = temp_db();
        let cookie = "cookie_token_v2=ct-1; account_id_v2=10001; stoken=st-1";
        let mut s = AppSettings {
            cookie: cookie.into(),
            uid_input: "123456789".into(),
            accounts: vec![account(cookie, "德丽哈哈哈")],
            ..Default::default()
        };

        // 未勾选记住登录：SQLite 与 cookie.local 都不能留存任何账号 Cookie
        s.save(&db).unwrap();
        let raw = db.get_kv("app_settings_v1").unwrap().unwrap();
        assert!(
            !raw.contains("ct-1"),
            "account cookie leaked into SQLite: {raw}"
        );
        assert!(!raw.contains("st-1"));
        assert!(!cookie_local_path(&db).exists());
        let loaded = AppSettings::load(&db);
        assert!(loaded.cookie.is_empty());
        assert!(loaded.accounts.is_empty());

        // 勾选后账号列表随设置落盘，重新加载可恢复
        s.remember_cookie = true;
        s.save(&db).unwrap();
        let loaded = AppSettings::load(&db);
        assert_eq!(loaded.cookie, cookie);
        assert_eq!(loaded.accounts.len(), 1);
        assert_eq!(loaded.accounts[0].cookie, cookie);
        assert_eq!(loaded.accounts[0].name, "德丽哈哈哈");
        assert_eq!(loaded.accounts[0].uid, "123456789");

        // 再次关闭：账号列表与 cookie.local 立即清除
        s.remember_cookie = false;
        s.save(&db).unwrap();
        let loaded = AppSettings::load(&db);
        assert!(loaded.cookie.is_empty());
        assert!(loaded.accounts.is_empty());
        assert!(!cookie_local_path(&db).exists());
    }

    #[test]
    fn auto_sign_in_setting_defaults_off_and_persists() {
        let (_dir, db) = temp_db();
        let mut value = serde_json::to_value(AppSettings::default()).unwrap();
        value.as_object_mut().unwrap().remove("auto_sign_in");
        db.set_kv("app_settings_v1", &value.to_string()).unwrap();
        assert!(
            !AppSettings::load(&db).auto_sign_in,
            "缺少字段的老配置默认不开启自动签到"
        );

        AppSettings {
            auto_sign_in: true,
            ..Default::default()
        }
        .save(&db)
        .unwrap();
        assert!(AppSettings::load(&db).auto_sign_in);
    }

    #[test]
    fn legacy_settings_without_accounts_field_still_load() {
        let (_dir, db) = temp_db();
        let mut value = serde_json::to_value(AppSettings::default()).unwrap();
        value.as_object_mut().unwrap().remove("accounts");
        db.set_kv("app_settings_v1", &value.to_string()).unwrap();
        assert!(AppSettings::load(&db).accounts.is_empty());
    }

    #[test]
    fn redaction_covers_active_and_listed_account_cookies() {
        let s = AppSettings {
            cookie: "cookie_token_v2=active-cookie-value".into(),
            accounts: vec![account("cookie_token_v2=other-cookie-value", "")],
            ..Default::default()
        };
        let secrets = s.cookies_for_redaction();
        assert_eq!(secrets.len(), 2);
        let redacted = crate::logger::redact_with_secrets(
            "a cookie_token_v2=active-cookie-value b cookie_token_v2=other-cookie-value",
            &secrets,
        );
        assert!(!redacted.contains("active-cookie-value"), "{redacted}");
        assert!(!redacted.contains("other-cookie-value"), "{redacted}");
    }
}
