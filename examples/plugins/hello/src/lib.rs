//! Hello 示例插件：演示后台线程生命周期、宿主回调（状态 / KV / Toast / 打开网页）以及命令与设置表单。

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::thread::JoinHandle;
use std::time::Duration;

use serde_json::{json, Value};
use snap_ana_plugin_sdk::{HostClient, Plugin};

type StopSignal = Arc<(Mutex<bool>, Condvar)>;

struct HelloPlugin {
    interval_secs: Arc<Mutex<u64>>,
    beats: Arc<AtomicU64>,
    worker: Option<(StopSignal, JoinHandle<()>)>,
}

impl Default for HelloPlugin {
    fn default() -> Self {
        Self {
            interval_secs: Arc::new(Mutex::new(10)),
            beats: Arc::new(AtomicU64::new(0)),
            worker: None,
        }
    }
}

fn read_interval(config: &Value) -> u64 {
    config
        .get("interval_secs")
        .and_then(Value::as_u64)
        .unwrap_or(10)
        .clamp(1, 3600)
}

impl Plugin for HelloPlugin {
    fn init(&mut self, host: HostClient, _context: Value) -> Result<(), String> {
        let saved = host.storage_get("total_beats")?;
        if let Some(n) = saved.as_u64() {
            self.beats.store(n, Ordering::Relaxed);
        }
        host.log("info", "Hello 插件 init 完成")?;
        Ok(())
    }

    fn start(&mut self, config: &Value, host: HostClient) -> Result<(), String> {
        if self.worker.is_some() {
            return Ok(()); // 幂等 start
        }
        *self.interval_secs.lock().unwrap() = read_interval(config);
        let stop_pair = Arc::new((Mutex::new(false), Condvar::new()));
        let thread_stop = Arc::clone(&stop_pair);
        let interval_ref = Arc::clone(&self.interval_secs);
        let beats = Arc::clone(&self.beats);
        let toast_each = config
            .get("toast_each_tick")
            .and_then(Value::as_bool)
            .unwrap_or(false);

        let handle = std::thread::Builder::new()
            .name("hello-plugin-ticker".into())
            .spawn(move || {
                let mut tick_index: u64 = 0;
                loop {
                    let (guard, _) = {
                        let (lock, cv) = &*thread_stop;
                        let g = lock.lock().unwrap_or_else(|p| p.into_inner());
                        let timeout = Duration::from_secs(
                            *interval_ref.lock().unwrap_or_else(|p| p.into_inner()),
                        );
                        cv.wait_timeout(g, timeout).unwrap()
                    };
                    if *guard {
                        break;
                    }
                    drop(guard);
                    tick_index += 1;
                    beats.fetch_add(1, Ordering::Relaxed);
                    let _ = host.set_status(&format!(
                        "后台节拍运行中 · 已运行 {tick_index} 轮（间隔 {}s）",
                        *interval_ref.lock().unwrap_or_else(|p| p.into_inner())
                    ));
                    if toast_each {
                        let _ = host.toast(
                            "Hello 节拍提醒",
                            &format!("第 {tick_index} 次节拍"),
                            "info",
                        );
                    }
                }
            })
            .map_err(|e| format!("无法创建后台线程：{e}"))?;

        self.worker = Some((stop_pair, handle));
        host.set_status("Hello 插件后台线程已启动")?;
        Ok(())
    }

    fn stop(&mut self, host: HostClient) -> Result<(), String> {
        if let Some((stop_pair, handle)) = self.worker.take() {
            let (lock, cv) = &*stop_pair;
            *lock.lock().unwrap_or_else(|p| p.into_inner()) = true;
            cv.notify_all();
            let _ = handle.join(); // 确保卸载/再次 start 前旧线程完全退出
        }
        let total = self.beats.load(Ordering::Relaxed);
        let _ = host.storage_set("total_beats", json!(total));
        host.set_status("Hello 插件已停止")?;
        Ok(())
    }

    fn configure(&mut self, config: &Value, _host: HostClient) -> Result<(), String> {
        // 间隔设置实时热更新到正在等待的后台线程（下一轮等待生效）
        *self.interval_secs.lock().unwrap_or_else(|p| p.into_inner()) = read_interval(config);
        Ok(())
    }

    fn invoke(&mut self, request: &Value, host: HostClient) -> Result<Value, String> {
        let cmd = request.get("command").and_then(Value::as_str).unwrap_or("");
        let config = request.get("config").cloned().unwrap_or_else(|| json!({}));
        let greeting = config
            .get("greeting")
            .and_then(Value::as_str)
            .unwrap_or("你好");

        match cmd {
            "ping" => Ok(json!({ "message": format!("{greeting}，这里是 Hello 插件！") })),
            "stats" => Ok(json!({
                "message": "累计节拍统计",
                "total_beats": self.beats.load(Ordering::Relaxed),
                "worker_running": self.worker.is_some(),
            })),
            "open-docs" => {
                host.open_url(
                    "https://github.com/gemic644/Snap.Ana/blob/main/docs/PLUGIN_DEVELOPMENT.md",
                )?;
                Ok(json!({ "message": "已在默认浏览器打开插件开发文档" }))
            }
            _ => Err(format!("未知命令：{cmd}")),
        }
    }
}

snap_ana_plugin_sdk::export_plugin!(HelloPlugin);
