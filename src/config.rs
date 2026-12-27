use serde::{Deserialize, Serialize};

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
    pub auto_refresh_note: bool,
    pub auto_refresh_note_secs: u64,
    #[serde(default)]
    pub unlocker: crate::injector::UnlockerOptions,
    /// 「自动化任务」联动（游戏启动后拉起 BetterGI），全局开关，不随启动预设切换
    #[serde(default)]
    pub automation: crate::launcher::automation::AutomationConfig,
    /// 启动时自动检查更新（默认开启，发现新版本仅提示不静默安装）
    #[serde(default = "default_true")]
    pub auto_check_update: bool,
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
            auto_refresh_note: false,
            auto_refresh_note_secs: 180,
            unlocker: crate::injector::UnlockerOptions::default(),
            automation: crate::launcher::automation::AutomationConfig::default(),
            auto_check_update: true,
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
