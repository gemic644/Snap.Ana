//! 带磁盘缓存与内存 LRU 缓存的网络图标加载器（用于角色头像、武器图标显示）。

use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};

use cpui::Bitmap;
use md5::Digest;

use crate::storage::default_data_dir;

/// 解码网络/磁盘缓存图片字节（米游社头像可能是 PNG、JPEG 或 WebP）。
fn decode_image_bytes(bytes: &[u8]) -> Option<Bitmap> {
    Bitmap::from_png(bytes)
        .ok()
        .or_else(|| Bitmap::from_jpeg(bytes).ok())
        .or_else(|| Bitmap::from_webp(bytes).ok())
}

struct IconCache {
    map: HashMap<String, Option<Bitmap>>,
    queue: Vec<String>,
    pending: std::collections::HashSet<String>,
    failed_at: HashMap<String, std::time::Instant>,
}

/// 下载失败后的冷却时间，避免 404 / 网络异常头像每帧重新入队。
const RETRY_AFTER_FAILURE_SECS: u64 = 120;

fn in_failure_cooldown(url: &str) -> bool {
    global_cache()
        .lock()
        .ok()
        .and_then(|c| c.failed_at.get(url).copied())
        .is_some_and(|t| t.elapsed().as_secs() < RETRY_AFTER_FAILURE_SECS)
}

static OFFLINE_MODE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

pub fn set_offline(on: bool) {
    OFFLINE_MODE.store(on, std::sync::atomic::Ordering::SeqCst);
}

fn global_cache() -> &'static Mutex<IconCache> {
    static C: OnceLock<Mutex<IconCache>> = OnceLock::new();
    C.get_or_init(|| {
        Mutex::new(IconCache {
            map: HashMap::new(),
            queue: Vec::new(),
            pending: std::collections::HashSet::new(),
            failed_at: HashMap::new(),
        })
    })
}

/// 获取图标：命中内存缓存直接返回；命中磁盘缓存解码后返回；否则后台下载并本帧返回 None。
/// 离线模式下仍会读取内存/磁盘缓存，只是不再发起网络下载。
pub fn load_icon_cached(ui: &mut cpui::Ui<'_>, url: &str) -> Option<Bitmap> {
    if url.is_empty() || !url.starts_with("http") {
        return None;
    }
    if let Ok(cache) = global_cache().lock() {
        if let Some(v) = cache.map.get(url) {
            return v.clone();
        }
    }

    // 尝试磁盘缓存（默认数据目录 icon_cache/），离线模式也允许使用缓存
    let cache_dir = default_data_dir().join("icon_cache");
    let key_hash = format!("{:x}", md5::Md5::digest(url.as_bytes()));
    let disk_path = cache_dir.join(format!("{key_hash}.png"));
    if disk_path.is_file() {
        if let Ok(bytes) = std::fs::read(&disk_path) {
            if let Some(bmp) = decode_image_bytes(&bytes) {
                if let Ok(mut c) = global_cache().lock() {
                    c.map.insert(url.to_string(), Some(bmp.clone()));
                    c.pending.remove(url);
                }
                return Some(bmp);
            }
        }
    }

    if OFFLINE_MODE.load(std::sync::atomic::Ordering::SeqCst) || in_failure_cooldown(url) {
        return None;
    }

    {
        let mut cache = global_cache().lock().ok()?;
        cache.map.insert(url.to_string(), None);
        if cache.pending.insert(url.to_string()) {
            cache.queue.push(url.to_string());
        }
    }

    // 启动后台下载器（4 个并发工作线程消费共享队列，卡池头像/武器图标一次即可同时拉完）
    static STARTED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
    if !STARTED.swap(true, std::sync::atomic::Ordering::SeqCst) {
        let _ = std::fs::create_dir_all(&cache_dir);
        for _ in 0..4 {
            let waker = ui.waker();
            std::thread::spawn(move || {
                let client = match reqwest::blocking::Client::builder()
                    .timeout(std::time::Duration::from_secs(8))
                    .build()
                {
                    Ok(c) => c,
                    Err(_) => return,
                };
                loop {
                    let next = {
                        let mut c = match global_cache().lock() {
                            Ok(c) => c,
                            Err(_) => break,
                        };
                        if c.queue.is_empty() {
                            None
                        } else {
                            Some(c.queue.remove(0))
                        }
                    };
                    match next {
                        Some(url) => {
                            let mut bmp_opt = None;
                            let dir = default_data_dir().join("icon_cache");
                            let key_h = format!("{:x}", md5::Md5::digest(url.as_bytes()));
                            let disk = dir.join(format!("{key_h}.png"));
                            if let Ok(bytes) = std::fs::read(&disk) {
                                bmp_opt = decode_image_bytes(&bytes);
                            }
                            if bmp_opt.is_none() {
                                if let Ok(resp) = client.get(&url).send() {
                                    if resp.status().is_success() {
                                        if let Ok(bytes) = resp.bytes() {
                                            if bytes.len() > 100 && bytes.len() < 5 * 1024 * 1024 {
                                                if let Some(bmp) = decode_image_bytes(&bytes) {
                                                    bmp_opt = Some(bmp);
                                                    let _ = std::fs::write(&disk, &bytes);
                                                }
                                            }
                                        }
                                    }
                                }
                            }
                            if let Ok(mut c) = global_cache().lock() {
                                if let Some(bmp) = bmp_opt {
                                    c.map.insert(url.clone(), Some(bmp));
                                    c.failed_at.remove(&url);
                                } else {
                                    c.map.remove(&url);
                                    c.failed_at.insert(url.clone(), std::time::Instant::now());
                                }
                                c.pending.remove(&url);
                            }
                            waker.wake();
                        }
                        None => std::thread::sleep(std::time::Duration::from_millis(80)),
                    }
                }
            });
        }
    }
    None
}
