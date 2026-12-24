use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc};

use cpui::Waker;

use crate::dailynote::DailyNote;
use crate::error::{AppError, AppResult};
use crate::gacha::{extract_url_from_webcache, FetchProgress, GachaLogClient, GachaQuery};
use crate::models::{GachaArchive, GachaItem};
use crate::storage::Database;

/// 后台任务完成后的消息（投递给 UI 主线程，在 `ui()` 中消费，保证线程安全且 toast 正确触发）。
#[derive(Debug)]
pub enum TaskEvent {
    FetchProgress(FetchProgress),
    FetchDone(AppResult<(usize, Vec<GachaItem>)>),
    UrlExtracted(AppResult<String>),
    NoteFetched(AppResult<DailyNote>),
    GameLaunched(AppResult<u32>),
    UigfImported(AppResult<(usize, String, usize)>),
    UigfExported(AppResult<usize>),
    ItemsRefreshed(Vec<GachaArchive>),
}

/// 跨线程共享的取消标志。
#[derive(Clone, Default)]
pub struct CancelFlag(Arc<AtomicBool>);

impl CancelFlag {
    pub fn cancel(&self) {
        self.0.store(true, Ordering::Relaxed);
    }

    pub fn is_cancelled(&self) -> bool {
        self.0.load(Ordering::Relaxed)
    }

    pub fn inner(&self) -> Arc<AtomicBool> {
        self.0.clone()
    }
}

pub struct TaskBridge {
    tx: mpsc::Sender<TaskEvent>,
    rx: mpsc::Receiver<TaskEvent>,
}

impl Default for TaskBridge {
    fn default() -> Self {
        Self::new()
    }
}

impl TaskBridge {
    pub fn new() -> Self {
        let (tx, rx) = mpsc::channel();
        Self { tx, rx }
    }

    pub fn drain(&self) -> Vec<TaskEvent> {
        let mut out = Vec::new();
        while let Ok(ev) = self.rx.try_recv() {
            out.push(ev);
        }
        out
    }

    pub fn start_fetch(
        &self,
        waker: Waker,
        query: GachaQuery,
        only_type: Option<u32>,
        lazy: bool,
        db: Arc<Database>,
        cancel: CancelFlag,
    ) {
        let tx = self.tx.clone();
        let flag = cancel.inner();
        std::thread::spawn(move || {
            let result = (|| -> AppResult<Vec<GachaItem>> {
                let client = GachaLogClient::new()?;
                let db_for_known = Arc::clone(&db);
                let items = client.fetch_all(
                    &query,
                    only_type,
                    lazy,
                    &move |t| db_for_known.newest_id_for_type(None, t).ok().flatten(),
                    &flag,
                    &mut |p| {
                        let _ = tx.send(TaskEvent::FetchProgress(p));
                        waker.wake();
                    },
                )?;
                Ok(items)
            })();

            let final_res = match result {
                Ok(items) => {
                    let n = items.len();
                    // 用后台新开的 DB 连接做写入，避免与 UI 读操作抢同一把互斥锁时长时间阻塞
                    let save = db.upsert_items(&items);
                    match save {
                        Ok(saved) => {
                            let _ = saved;
                            let uid_filter = items.first().map(|i| i.uid.clone());
                            let loaded = db.load_items(uid_filter.as_deref()).unwrap_or(items);
                            Ok((n, loaded))
                        }
                        Err(e) => Err(e),
                    }
                }
                Err(AppError::Cancelled) => {
                    // 取消时也把已抓到的部分保存（此处 items 已丢失，直接提示取消）
                    Err(AppError::Cancelled)
                }
                Err(e) => Err(e),
            };
            let _ = tx.send(TaskEvent::FetchDone(final_res));
            waker.wake();
        });
    }

    pub fn start_extract_url(&self, waker: Waker, exe_path: String) {
        let tx = self.tx.clone();
        std::thread::spawn(move || {
            let res = extract_url_from_webcache(&PathBuf::from(exe_path));
            let _ = tx.send(TaskEvent::UrlExtracted(res));
            waker.wake();
        });
    }

    pub fn start_fetch_note(&self, waker: Waker, uid: String, cookie: String, is_demo: bool) {
        let tx = self.tx.clone();
        std::thread::spawn(move || {
            let res = if is_demo {
                Ok(crate::demo::sample_daily_note(&uid))
            } else {
                crate::dailynote::DailyNoteClient::new().and_then(|c| c.fetch(&uid, &cookie))
            };
            let _ = tx.send(TaskEvent::NoteFetched(res));
            waker.wake();
        });
    }

    pub fn start_launch(&self, waker: Waker, cfg: crate::launcher::LaunchConfig) {
        let tx = self.tx.clone();
        std::thread::spawn(move || {
            let res = crate::launcher::launch_game(&cfg);
            let _ = tx.send(TaskEvent::GameLaunched(res));
            waker.wake();
        });
    }

    pub fn start_uigf_import(&self, waker: Waker, path: PathBuf, db_path: PathBuf) {
        let tx = self.tx.clone();
        std::thread::spawn(move || {
            let res = (|| -> AppResult<(usize, String, usize)> {
                let (items, uids, version) = crate::uigf::import_uigf_file(&path)?;
                let db = Database::open(&db_path)?;
                db.upsert_items(&items)?;
                Ok((items.len(), version, uids.len()))
            })();
            let _ = tx.send(TaskEvent::UigfImported(res));
            waker.wake();
        });
    }

    pub fn start_uigf_export(&self, waker: Waker, items: Vec<GachaItem>, path: PathBuf, csv: bool) {
        let tx = self.tx.clone();
        std::thread::spawn(move || {
            let res = if csv {
                crate::uigf::export_csv(&items, &path)
            } else {
                crate::uigf::export_uigf_json(&items, &path)
            };
            let _ = tx.send(TaskEvent::UigfExported(res));
            waker.wake();
        });
    }
}
