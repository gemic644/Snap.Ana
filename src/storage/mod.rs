use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use chrono::{DateTime, FixedOffset, TimeZone, Utc};
use rusqlite::{params, Connection};

use crate::error::{AppError, AppResult};
use crate::models::{GachaArchive, GachaItem, Quality};

pub fn default_data_dir() -> PathBuf {
    if let Ok(dir) = std::env::var("SNAP_HUTAO_DATA_DIR") {
        return PathBuf::from(dir);
    }
    dirs::data_local_dir()
        .unwrap_or_else(std::env::temp_dir)
        .join("SnapAna")
}

pub fn default_db_path() -> PathBuf {
    let new_path = default_data_dir().join("gacha.sqlite");
    // 从旧版本目录 SnapHutaoRust 平滑迁移已有数据库与图标缓存，避免改名后用户历史丢失
    if !new_path.exists() {
        if let Some(old_dir) = dirs::data_local_dir().map(|d| d.join("SnapHutaoRust")) {
            let old_db = old_dir.join("gacha.sqlite");
            if old_db.is_file() {
                let _ = std::fs::create_dir_all(default_data_dir());
                let _ = std::fs::copy(&old_db, &new_path);
            }
        }
    }
    new_path
}

pub struct Database {
    pub conn: Mutex<Connection>,
    pub path: std::path::PathBuf,
}

impl Database {
    pub fn open_default() -> AppResult<Self> {
        let path = default_db_path();
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        Self::open(&path)
    }

    pub fn open(path: &Path) -> AppResult<Self> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let conn = Connection::open(path)?;
        conn.pragma_update(None, "journal_mode", "WAL")?;
        conn.pragma_update(None, "foreign_keys", "ON")?;
        Self::init_schema(&conn)?;
        Ok(Self {
            conn: Mutex::new(conn),
            path: path.to_path_buf(),
        })
    }

    pub fn in_memory() -> AppResult<Self> {
        let conn = Connection::open_in_memory()?;
        Self::init_schema(&conn)?;
        Ok(Self {
            conn: Mutex::new(conn),
            path: std::path::PathBuf::from(":memory:"),
        })
    }

    /// 在同一连接锁内执行闭包，供成就等扩展模块共享数据库（无需另开文件连接）。
    pub fn with_conn<R>(&self, f: impl FnOnce(&Connection) -> AppResult<R>) -> AppResult<R> {
        let conn = self
            .conn
            .lock()
            .map_err(|_| AppError::Database("数据库锁已中毒".into()))?;
        f(&conn)
    }

    fn init_schema(conn: &Connection) -> AppResult<()> {
        conn.execute_batch(
            "
            CREATE TABLE IF NOT EXISTS gacha_items (
                id INTEGER PRIMARY KEY,
                uid TEXT NOT NULL,
                gacha_type INTEGER NOT NULL,
                query_type INTEGER NOT NULL,
                item_id INTEGER NOT NULL,
                name TEXT NOT NULL,
                item_type TEXT NOT NULL,
                quality INTEGER NOT NULL,
                time_unix INTEGER NOT NULL,
                tz_offset INTEGER NOT NULL,
                is_up_override INTEGER
            );
            CREATE INDEX IF NOT EXISTS idx_gacha_uid_type_id ON gacha_items(uid, query_type, id);
            CREATE TABLE IF NOT EXISTS kv_settings (
                key TEXT PRIMARY KEY,
                value TEXT NOT NULL
            );
            CREATE TABLE IF NOT EXISTS spiral_abyss_records (
                uid TEXT NOT NULL,
                schedule_id INTEGER NOT NULL,
                report_json TEXT NOT NULL,
                updated_at INTEGER NOT NULL,
                PRIMARY KEY (uid, schedule_id)
            );
            ",
        )?;
        Ok(())
    }

    pub fn upsert_items(&self, items: &[GachaItem]) -> AppResult<usize> {
        let mut conn = self
            .conn
            .lock()
            .map_err(|_| AppError::Database("数据库锁已中毒".into()))?;
        let tx = conn.transaction()?;
        let changed = Self::upsert_items_tx(&tx, items)?;
        tx.commit()?;
        Ok(changed)
    }

    fn upsert_items_tx(tx: &rusqlite::Transaction<'_>, items: &[GachaItem]) -> AppResult<usize> {
        let mut changed = 0usize;
        let mut stmt = tx.prepare_cached(
            "INSERT INTO gacha_items
                (id, uid, gacha_type, query_type, item_id, name, item_type, quality, time_unix, tz_offset, is_up_override)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)
             ON CONFLICT(id) DO UPDATE SET
                name = excluded.name,
                item_type = excluded.item_type,
                quality = CASE WHEN excluded.quality != 0 THEN excluded.quality ELSE gacha_items.quality END,
                is_up_override = COALESCE(gacha_items.is_up_override, excluded.is_up_override)",
        )?;
        for it in items {
            if it.id <= 0 || it.uid.is_empty() {
                continue;
            }
            changed += stmt.execute(params![
                it.id,
                it.uid,
                it.gacha_type as i64,
                it.query_type as i64,
                it.item_id as i64,
                it.name,
                it.item_type,
                it.quality.rank() as i64,
                it.time.timestamp(),
                it.time.offset().local_minus_utc(),
                it.is_up_override.map(|b| if b { 1i64 } else { 0i64 }),
            ])?;
        }
        Ok(changed)
    }

    /// 全量重新拉取成功后，用服务端结果替换本地卡池记录：
    /// 删除本次抓取到的 UID 在 `query_types` 下服务端已不再返回的旧记录（含历史演示/脏数据），
    /// 同时 UPSERT 本次结果并保留已有记录的手动 UP 纠正。删除与写入在同一事务内完成。
    pub fn replace_fetched_items(
        &self,
        query_types: &[u32],
        items: &[GachaItem],
    ) -> AppResult<usize> {
        let mut conn = self
            .conn
            .lock()
            .map_err(|_| AppError::Database("数据库锁已中毒".into()))?;
        let tx = conn.transaction()?;
        let changed = Self::upsert_items_tx(&tx, items)?;

        let fetched_ids: HashSet<i64> = items
            .iter()
            .filter(|it| it.id > 0 && !it.uid.is_empty())
            .map(|it| it.id)
            .collect();
        let mut uids: Vec<&str> = items
            .iter()
            .map(|it| it.uid.as_str())
            .filter(|uid| !uid.is_empty())
            .collect();
        uids.sort_unstable();
        uids.dedup();

        for uid in uids {
            for &query_type in query_types {
                let existing_ids: Vec<i64> = {
                    let mut stmt = tx
                        .prepare("SELECT id FROM gacha_items WHERE uid = ?1 AND query_type = ?2")?;
                    let rows = stmt.query_map(params![uid, query_type as i64], |row| row.get(0))?;
                    let mut ids = Vec::new();
                    for id in rows {
                        ids.push(id?);
                    }
                    ids
                };
                let mut delete = tx.prepare_cached("DELETE FROM gacha_items WHERE id = ?1")?;
                for id in existing_ids {
                    if !fetched_ids.contains(&id) {
                        delete.execute(params![id])?;
                    }
                }
            }
        }

        tx.commit()?;
        Ok(changed)
    }

    pub fn load_items(&self, uid: Option<&str>) -> AppResult<Vec<GachaItem>> {
        let conn = self
            .conn
            .lock()
            .map_err(|_| AppError::Database("数据库锁已中毒".into()))?;
        let mut stmt = conn.prepare(
            "SELECT id, uid, gacha_type, query_type, item_id, name, item_type, quality, time_unix, tz_offset, is_up_override
             FROM gacha_items
             WHERE (?1 IS NULL OR uid = ?1)
             ORDER BY id ASC",
        )?;
        let rows = stmt.query_map(params![uid], |row| {
            let tz_offset_raw: i32 = row.get(9)?;
            let unix: i64 = row.get(8)?;
            // tz_offset 列历史上写入的是 `local_minus_utc()`（秒）。兼容极早期按小时写入的小整数，避免二次乘 3600 溢出回退到 UTC+8
            let tz_seconds = if (-24..=24).contains(&tz_offset_raw) {
                tz_offset_raw * 3600
            } else {
                tz_offset_raw
            };
            let tz = FixedOffset::east_opt(tz_seconds)
                .unwrap_or_else(|| FixedOffset::east_opt(8 * 3600).unwrap());
            // time_unix 存的是 UTC 时间戳秒；先按 UTC 还原再换算到原偏移时区，保持时刻与偏移均不变
            let dt: DateTime<FixedOffset> = Utc
                .timestamp_opt(unix, 0)
                .single()
                .unwrap_or_else(|| Utc.timestamp_opt(0, 0).single().unwrap())
                .with_timezone(&tz);
            Ok(GachaItem {
                id: row.get(0)?,
                uid: row.get(1)?,
                gacha_type: row.get::<_, i64>(2)? as u32,
                query_type: row.get::<_, i64>(3)? as u32,
                item_id: row.get::<_, i64>(4)? as u32,
                name: row.get(5)?,
                item_type: row.get(6)?,
                quality: Quality::from_rank(row.get::<_, i64>(7)? as u32),
                time: dt,
                is_up_override: row.get::<_, Option<i64>>(10)?.map(|v| v != 0),
            })
        })?;
        let mut items = Vec::new();
        for r in rows {
            items.push(r?);
        }
        Ok(items)
    }

    /// 保存单个 UID 的某一期深境螺旋记录（按 UID + 期号覆盖更新）。
    pub fn save_spiral_abyss_report(
        &self,
        uid: &str,
        report: &crate::game_record::SpiralAbyssReport,
    ) -> AppResult<()> {
        let uid = uid.trim();
        if uid.is_empty() || report.schedule_id == 0 {
            return Ok(());
        }
        let json = serde_json::to_string(report)?;
        let conn = self
            .conn
            .lock()
            .map_err(|_| AppError::Database("数据库锁已中毒".into()))?;
        conn.execute(
            "INSERT INTO spiral_abyss_records (uid, schedule_id, report_json, updated_at)
             VALUES (?1, ?2, ?3, ?4)
             ON CONFLICT(uid, schedule_id) DO UPDATE SET
                report_json = excluded.report_json,
                updated_at = excluded.updated_at",
            params![uid, report.schedule_id as i64, json, Utc::now().timestamp()],
        )?;
        Ok(())
    }

    /// 读取指定 UID 已缓存的全部深境螺旋记录（按期号升序）。
    pub fn load_spiral_abyss_reports(
        &self,
        uid: &str,
    ) -> AppResult<Vec<crate::game_record::SpiralAbyssReport>> {
        let uid = uid.trim();
        if uid.is_empty() {
            return Ok(Vec::new());
        }
        let conn = self
            .conn
            .lock()
            .map_err(|_| AppError::Database("数据库锁已中毒".into()))?;
        let mut stmt = conn.prepare(
            "SELECT report_json FROM spiral_abyss_records
             WHERE uid = ?1 ORDER BY schedule_id ASC",
        )?;
        let rows = stmt.query_map(params![uid], |row| row.get::<_, String>(0))?;
        let mut out = Vec::new();
        for row in rows {
            let raw = row?;
            if let Ok(report) = serde_json::from_str::<crate::game_record::SpiralAbyssReport>(&raw)
            {
                out.push(report);
            }
        }
        Ok(out)
    }

    pub fn list_archives(&self) -> AppResult<Vec<GachaArchive>> {
        let conn = self
            .conn
            .lock()
            .map_err(|_| AppError::Database("数据库锁已中毒".into()))?;
        let mut stmt = conn.prepare(
            "SELECT uid, COUNT(*), MAX(time_unix) FROM gacha_items GROUP BY uid ORDER BY uid ASC",
        )?;
        let rows = stmt.query_map([], |row| {
            let uid: String = row.get(0)?;
            let count: i64 = row.get(1)?;
            let max_ts: Option<i64> = row.get(2)?;
            let last = max_ts.map(|ts| {
                Utc.timestamp_opt(ts, 0)
                    .single()
                    .map(|d| d.format("%Y-%m-%d %H:%M UTC").to_string())
                    .unwrap_or_default()
            });
            Ok(GachaArchive {
                uid,
                item_count: count,
                last_updated: last,
            })
        })?;
        let mut out = Vec::new();
        for r in rows {
            out.push(r?);
        }
        Ok(out)
    }

    pub fn newest_ids_by_query_type(&self, uid: &str) -> AppResult<HashMap<u32, i64>> {
        let conn = self
            .conn
            .lock()
            .map_err(|_| AppError::Database("数据库锁已中毒".into()))?;
        let mut stmt = conn.prepare(
            "SELECT query_type, MAX(id) FROM gacha_items WHERE uid = ?1 GROUP BY query_type",
        )?;
        let rows = stmt.query_map(params![uid], |row| {
            Ok((row.get::<_, i64>(0)? as u32, row.get::<_, i64>(1)?))
        })?;
        let mut map = HashMap::new();
        for r in rows {
            let (k, v) = r?;
            map.insert(k, v);
        }
        Ok(map)
    }

    pub fn newest_id_for_type(&self, uid: Option<&str>, query_type: u32) -> AppResult<Option<i64>> {
        let conn = self
            .conn
            .lock()
            .map_err(|_| AppError::Database("数据库锁已中毒".into()))?;
        let sql = if uid.is_some() {
            "SELECT MAX(id) FROM gacha_items WHERE uid = ?1 AND query_type = ?2"
        } else {
            "SELECT MAX(id) FROM gacha_items WHERE query_type = ?2"
        };
        let val: Option<i64> =
            conn.query_row(sql, params![uid.unwrap_or(""), query_type as i64], |r| {
                r.get(0)
            })?;
        Ok(val)
    }

    pub fn delete_archive(&self, uid: &str) -> AppResult<usize> {
        let conn = self
            .conn
            .lock()
            .map_err(|_| AppError::Database("数据库锁已中毒".into()))?;
        Ok(conn.execute("DELETE FROM gacha_items WHERE uid = ?1", params![uid])?)
    }

    pub fn clear_all(&self) -> AppResult<usize> {
        let conn = self
            .conn
            .lock()
            .map_err(|_| AppError::Database("数据库锁已中毒".into()))?;
        Ok(conn.execute("DELETE FROM gacha_items", [])?)
    }

    pub fn set_up_override(&self, item_id_key: i64, is_up: Option<bool>) -> AppResult<()> {
        let conn = self
            .conn
            .lock()
            .map_err(|_| AppError::Database("数据库锁已中毒".into()))?;
        conn.execute(
            "UPDATE gacha_items SET is_up_override = ?1 WHERE id = ?2",
            params![is_up.map(|b| if b { 1i64 } else { 0i64 }), item_id_key],
        )?;
        Ok(())
    }

    pub fn get_kv(&self, key: &str) -> AppResult<Option<String>> {
        let conn = self
            .conn
            .lock()
            .map_err(|_| AppError::Database("数据库锁已中毒".into()))?;
        let mut stmt = conn.prepare("SELECT value FROM kv_settings WHERE key = ?1")?;
        let mut rows = stmt.query(params![key])?;
        if let Some(row) = rows.next()? {
            Ok(Some(row.get(0)?))
        } else {
            Ok(None)
        }
    }

    pub fn set_kv(&self, key: &str, value: &str) -> AppResult<()> {
        let conn = self
            .conn
            .lock()
            .map_err(|_| AppError::Database("数据库锁已中毒".into()))?;
        conn.execute(
            "INSERT INTO kv_settings(key, value) VALUES (?1, ?2)
             ON CONFLICT(key) DO UPDATE SET value = excluded.value",
            params![key, value],
        )?;
        Ok(())
    }
}
