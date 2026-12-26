//! 游戏启动附加实用工具：启动参数预设（多配置保存切换）、本地游戏时长统计、游戏目录只读属性修复。

use std::path::PathBuf;
use std::time::{Duration, Instant};

use rusqlite::{params, Connection};
use serde::{Deserialize, Serialize};

use super::LaunchConfig;
use crate::error::{AppError, AppResult};

/// 自定义启动「延时启动程序列表」中的一项（对应原版 `AdvancedStartDelayedProgramEntry`）。
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct DelayedProgram {
    pub name: String,
    pub path: String,
    pub delay_seconds: u32,
}

/// 延时启动列表与「连带启动」开关的持久化配置。
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct LaunchDelayedConfig {
    #[serde(default)]
    pub entries: Vec<DelayedProgram>,
    #[serde(default)]
    pub co_start_custom: bool,
    #[serde(default)]
    pub co_start_game: bool,
}

const DELAYED_PROGRAMS_KV_KEY: &str = "launch_delayed_programs_v1";

pub fn load_delayed_config(conn: &Connection) -> AppResult<LaunchDelayedConfig> {
    let mut stmt = conn.prepare("SELECT value FROM kv_settings WHERE key = ?1")?;
    let mut rows = stmt.query(params![DELAYED_PROGRAMS_KV_KEY])?;
    if let Some(row) = rows.next()? {
        let text: String = row.get(0)?;
        serde_json::from_str(&text)
            .map_err(|e| AppError::Parse(format!("延时启动配置解析失败：{e}")))
    } else {
        Ok(LaunchDelayedConfig::default())
    }
}

pub fn save_delayed_config(conn: &Connection, cfg: &LaunchDelayedConfig) -> AppResult<()> {
    let text = serde_json::to_string(cfg)?;
    conn.execute(
        "INSERT INTO kv_settings(key, value) VALUES (?1, ?2)
         ON CONFLICT(key) DO UPDATE SET value = excluded.value",
        params![DELAYED_PROGRAMS_KV_KEY, text],
    )?;
    Ok(())
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LaunchPreset {
    pub id: i64,
    pub name: String,
    pub config: LaunchConfig,
    pub updated_at: String,
}

fn init_tables(conn: &Connection) -> AppResult<()> {
    conn.execute_batch(
        "
        CREATE TABLE IF NOT EXISTS launch_presets (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            name TEXT NOT NULL UNIQUE,
            config_json TEXT NOT NULL,
            updated_at TEXT NOT NULL
        );
        CREATE TABLE IF NOT EXISTS game_playtime_sessions (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            started_at TEXT NOT NULL,
            duration_seconds INTEGER NOT NULL DEFAULT 0
        );
        ",
    )?;
    Ok(())
}

pub fn list_presets(conn: &Connection) -> AppResult<Vec<LaunchPreset>> {
    init_tables(conn)?;
    let mut stmt = conn
        .prepare("SELECT id, name, config_json, updated_at FROM launch_presets ORDER BY id ASC")?;
    let rows = stmt.query_map([], |row| {
        let json_str: String = row.get(2)?;
        Ok(LaunchPreset {
            id: row.get(0)?,
            name: row.get(1)?,
            config: serde_json::from_str(&json_str).unwrap_or_default(),
            updated_at: row.get(3)?,
        })
    })?;
    let mut out = Vec::new();
    for r in rows {
        out.push(r?);
    }
    Ok(out)
}

pub fn save_preset(conn: &Connection, name: &str, cfg: &LaunchConfig) -> AppResult<()> {
    init_tables(conn)?;
    let json_str = serde_json::to_string(cfg)?;
    let now = chrono::Local::now().format("%Y-%m-%d %H:%M").to_string();
    conn.execute(
        "INSERT INTO launch_presets(name, config_json, updated_at) VALUES (?1, ?2, ?3)
         ON CONFLICT(name) DO UPDATE SET config_json = excluded.config_json, updated_at = excluded.updated_at",
        params![name, json_str, now],
    )?;
    Ok(())
}

pub fn delete_preset(conn: &Connection, id: i64) -> AppResult<()> {
    init_tables(conn)?;
    conn.execute("DELETE FROM launch_presets WHERE id = ?1", params![id])?;
    Ok(())
}

pub fn record_playtime_session(conn: &Connection, seconds: u64) -> AppResult<()> {
    init_tables(conn)?;
    if seconds >= 5 {
        let now = chrono::Local::now().format("%Y-%m-%d %H:%M").to_string();
        conn.execute(
            "INSERT INTO game_playtime_sessions(started_at, duration_seconds) VALUES (?1, ?2)",
            params![now, seconds as i64],
        )?;
    }
    Ok(())
}

pub fn playtime_stats(conn: &Connection) -> AppResult<(u64, u32)> {
    init_tables(conn)?;
    let mut stmt = conn.prepare(
        "SELECT COALESCE(SUM(duration_seconds), 0), COUNT(*) FROM game_playtime_sessions",
    )?;
    let (total_secs, sessions): (i64, i64) = stmt.query_row([], |r| Ok((r.get(0)?, r.get(1)?)))?;
    Ok((total_secs.max(0) as u64, sessions as u32))
}

/// 清除游戏目录下所有文件与文件夹的 Windows 只读属性（原版渠道转换前的常见准备步骤）。
pub fn clear_readonly_attributes(root: PathBuf) -> Result<(usize, usize), String> {
    if !root.exists() {
        return Err(format!("目录不存在：{}", root.display()));
    }
    let mut dirs_ok = 0usize;
    let mut files_ok = 0usize;
    let mut stack = vec![root];
    while let Some(dir) = stack.pop() {
        for entry in std::fs::read_dir(&dir).map_err(|e| e.to_string())? {
            let entry = entry.map_err(|e| e.to_string())?;
            let path = entry.path();
            let meta = entry.metadata().map_err(|e| e.to_string())?;
            if meta.permissions().readonly() {
                let mut perm = meta.permissions();
                perm.set_readonly(false);
                if std::fs::set_permissions(&path, perm).is_ok() {
                    if path.is_dir() {
                        dirs_ok += 1;
                    } else {
                        files_ok += 1;
                    }
                }
            }
            if path.is_dir() {
                stack.push(path);
            }
        }
    }
    Ok((dirs_ok, files_ok))
}

/// 跟踪一次游戏运行会话的计时器。
pub struct PlaytimeTracker {
    started: Option<Instant>,
}

impl Default for PlaytimeTracker {
    fn default() -> Self {
        Self { started: None }
    }
}

impl PlaytimeTracker {
    pub fn on_running_change(&mut self, is_running: bool) -> Option<u64> {
        match (is_running, self.started) {
            (true, None) => {
                self.started = Some(Instant::now());
                None
            }
            (false, Some(t)) => {
                self.started = None;
                Some(t.elapsed().as_secs())
            }
            _ => None,
        }
    }

    pub fn current_session_secs(&self) -> Option<u64> {
        self.started.map(|t| t.elapsed().as_secs())
    }

    pub fn format_hms(secs: u64) -> String {
        let h = secs / 3600;
        let m = (secs % 3600) / 60;
        let s = secs % 60;
        format!("{h:02}:{m:02}:{s:02}")
    }

    #[allow(dead_code)]
    pub fn _dur(&self) -> Option<Duration> {
        self.started.map(|t| t.elapsed())
    }
}
