//! 插件运行时管理：自动加载/启动、启停生命周期、配置持久化、后台命令调用与宿主回调接口。
//!
//! 并发设计要点：
//! - 不在持有 `entries` 锁时调用任何插件导出函数，也不让宿主回调重入插件导出函数；
//! - 同一模块的 FFI 调用由 `LoadedPlugin` 内部锁串行化；不同插件之间可并行运行；
//! - 启停使用 `generation` + `start_called` 认领机制处理竞态，避免「关闭过程中启动完成又复活」或重复 stop；
//! - DLL 常驻进程不卸载，宿主传给插件的回调上下文同样常驻，避免野指针。

use std::collections::{BTreeSet, HashMap, HashSet, VecDeque};
use std::ffi::{CStr, CString};
use std::os::raw::{c_char, c_void};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc, Mutex, MutexGuard, Weak};
use std::thread;
use std::time::{Duration, Instant};

use serde_json::{json, Map, Value};

use super::{
    load_plugin, scan_plugins, set_plugin_enabled, PluginContributes, PluginInfo, PluginManifest,
    PluginSetting, SnapAnaHostApi, KNOWN_PERMISSIONS, PLUGIN_API_VERSION,
};
use crate::error::{AppError, AppResult};

const RECENT_LOG_LIMIT: usize = 30;
const SHUTDOWN_WAIT: Duration = Duration::from_secs(2);

#[derive(Debug, Clone)]
pub enum PluginEvent {
    StateChanged {
        plugin_id: String,
    },
    Toast {
        title: String,
        description: String,
        kind: String,
    },
}

pub(crate) trait ModuleApi: Send + Sync {
    fn has_symbol(&self, name: &str) -> bool;
    fn info(&self) -> AppResult<String>;
    fn init(&self, host_api: *const SnapAnaHostApi, context_json: &str) -> AppResult<i32>;
    fn start(&self, config_json: &str) -> AppResult<i32>;
    fn stop(&self) -> AppResult<i32>;
    fn configure(&self, config_json: &str) -> AppResult<i32>;
    fn invoke(&self, request_json: &str) -> AppResult<String>;
}

impl ModuleApi for super::LoadedPlugin {
    fn has_symbol(&self, name: &str) -> bool {
        super::LoadedPlugin::has_symbol(self, name)
    }
    fn info(&self) -> AppResult<String> {
        super::LoadedPlugin::info(self)
    }
    fn init(&self, host_api: *const SnapAnaHostApi, context_json: &str) -> AppResult<i32> {
        unsafe { super::LoadedPlugin::init(self, host_api, context_json) }
    }
    fn start(&self, config_json: &str) -> AppResult<i32> {
        super::LoadedPlugin::start(self, config_json)
    }
    fn stop(&self) -> AppResult<i32> {
        super::LoadedPlugin::stop(self)
    }
    fn configure(&self, config_json: &str) -> AppResult<i32> {
        super::LoadedPlugin::configure(self, config_json)
    }
    fn invoke(&self, request_json: &str) -> AppResult<String> {
        super::LoadedPlugin::invoke(self, request_json)
    }
}

type ModuleLoader = Arc<dyn Fn(&Path) -> AppResult<Arc<dyn ModuleApi>> + Send + Sync>;

struct SharedAppContext {
    offline_mode: AtomicBool,
    game_running: AtomicBool,
    uid: Mutex<String>,
    game_exe_path: Mutex<String>,
}

struct HostCallbackContext {
    plugin_id: String,
    plugin_dir: PathBuf,
    data_dir: PathBuf,
    permissions: Arc<Mutex<BTreeSet<String>>>,
    kv: Mutex<HashMap<String, Value>>,
    kv_path: PathBuf,
    config: Arc<Mutex<Value>>,
    app_ctx: Arc<SharedAppContext>,
    runtime: Weak<RuntimeInner>,
    tx: mpsc::Sender<PluginEvent>,
    waker: Arc<Mutex<Option<cpui::Waker>>>,
}

struct Entry {
    plugin_dir: PathBuf,
    library_path: Option<PathBuf>,
    enabled: bool,
    loaded: bool,
    running: bool,
    lifecycle_busy: bool,
    in_flight: usize,
    generation: u64,
    module: Option<Arc<dyn ModuleApi>>,
    loaded_module_key: Option<usize>,
    initialized_module_key: Option<usize>,
    start_called: bool,
    start_attempted: bool,
    status_touched: bool,
    status_message: String,
    last_error: String,
    last_result: String,
    recent_logs: VecDeque<String>,
    info_manifest: Option<PluginManifest>,
    contributes: PluginContributes,
    config: Arc<Mutex<Value>>,
    permissions: Arc<Mutex<BTreeSet<String>>>,
    /// 串行化 start / stop 复合生命周期操作，避免并发启停顺序颠倒。
    lifecycle_serial: Arc<Mutex<()>>,
    host_context_ptr: usize,
    host_api_ptr: usize,
}

impl Entry {
    fn busy(&self) -> bool {
        self.lifecycle_busy || self.in_flight > 0
    }

    fn is_module_loaded(&self) -> bool {
        self.loaded_module_key.is_some()
    }
}

/// 可克隆共享的插件运行时句柄。所有耗时操作都在后台线程执行。
pub struct PluginRuntime {
    inner: Arc<RuntimeInner>,
}

impl Clone for PluginRuntime {
    fn clone(&self) -> Self {
        Self {
            inner: Arc::clone(&self.inner),
        }
    }
}

struct RuntimeInner {
    root_dir: PathBuf,
    data_root: PathBuf,
    loader: ModuleLoader,
    entries: Mutex<HashMap<String, Entry>>,
    modules: Mutex<HashMap<PathBuf, Arc<dyn ModuleApi>>>,
    tx: mpsc::Sender<PluginEvent>,
    rx: Mutex<mpsc::Receiver<PluginEvent>>,
    state_dirty: AtomicBool,
    waker: Arc<Mutex<Option<cpui::Waker>>>,
    app_ctx: Arc<SharedAppContext>,
    shutdown: AtomicBool,
}

fn lock_unpoisoned<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|poison| poison.into_inner())
}

fn default_loader() -> ModuleLoader {
    Arc::new(|path| load_plugin(path).map(|p| Arc::new(p) as Arc<dyn ModuleApi>))
}

fn storage_folder_name(plugin_id: &str) -> String {
    let mut safe: String = plugin_id
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.') {
                c
            } else {
                '_'
            }
        })
        .collect();
    if safe.is_empty() || safe.starts_with('.') {
        safe.insert(0, '_');
    }
    if safe.len() > 48 {
        safe.truncate(48);
    }
    use md5::Digest;
    let hash = format!("{:x}", md5::Md5::digest(plugin_id.as_bytes()));
    format!("{safe}-{}", &hash[..8])
}

fn default_for_setting(field: &PluginSetting) -> Value {
    if let Some(v) = &field.default_value {
        return v.clone();
    }
    match field.kind.as_str() {
        "boolean" => Value::Bool(false),
        "number" => json!(0),
        "select" => field
            .options
            .first()
            .map(|s| Value::String(s.clone()))
            .unwrap_or_else(|| Value::String(String::new())),
        _ => Value::String(String::new()),
    }
}

fn build_effective_config(contrib: &PluginContributes, base: &Value) -> Value {
    let mut map: Map<String, Value> = base.as_object().cloned().unwrap_or_default();
    for field in &contrib.settings {
        if field.key.trim().is_empty() {
            continue;
        }
        if !map.contains_key(&field.key) {
            map.insert(field.key.clone(), default_for_setting(field));
        }
    }
    Value::Object(map)
}

fn write_json_file(path: &Path, value: &Value) -> AppResult<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let text = serde_json::to_string_pretty(value)?;
    let tmp = path.with_extension("json.tmp");
    std::fs::write(&tmp, text.as_bytes())?;
    match std::fs::rename(&tmp, path) {
        Ok(()) => Ok(()),
        Err(_) => {
            // Windows 上目标已存在时 rename 可能失败，退化为覆盖写并清理临时文件
            std::fs::write(path, text.as_bytes())?;
            let _ = std::fs::remove_file(&tmp);
            Ok(())
        }
    }
}

fn read_json_object_file(path: &Path) -> Value {
    std::fs::read_to_string(path)
        .ok()
        .and_then(|s| serde_json::from_str::<Value>(&s).ok())
        .filter(|v| v.is_object())
        .unwrap_or_else(|| json!({}))
}

fn read_kv_file(path: &Path) -> HashMap<String, Value> {
    std::fs::read_to_string(path)
        .ok()
        .and_then(|s| serde_json::from_str::<HashMap<String, Value>>(&s).ok())
        .unwrap_or_default()
}

fn info_manifest_from_value(value: &Value) -> Option<PluginManifest> {
    let obj = value.as_object()?;
    let mut m = serde_json::from_value::<PluginManifest>(value.clone()).unwrap_or_default();
    if m.contributes.commands.is_empty() {
        if let Some(cmds) = obj.get("commands") {
            if let Ok(parsed) = serde_json::from_value(cmds.clone()) {
                m.contributes.commands = parsed;
            }
        }
    }
    if m.contributes.settings.is_empty() {
        if let Some(settings) = obj.get("settings") {
            if let Ok(parsed) = serde_json::from_value(settings.clone()) {
                m.contributes.settings = parsed;
            }
        }
    }
    Some(m)
}

fn merge_display_manifest(p: &PluginInfo, entry: &Entry) -> PluginManifest {
    let mut m = p.manifest.clone();
    m.contributes = entry.contributes.clone();
    if let Some(im) = &entry.info_manifest {
        if !p.has_manifest {
            if !im.name.is_empty() {
                m.name = im.name.clone();
            }
            if !im.version.is_empty() {
                m.version = im.version.clone();
            }
        }
        if m.author.is_empty() && !im.author.is_empty() {
            m.author = im.author.clone();
        }
        if m.description.is_empty() && !im.description.is_empty() {
            m.description = im.description.clone();
        }
    }
    m
}

fn truncate_chars(s: &str, max: usize) -> String {
    if s.chars().count() <= max {
        return s.to_string();
    }
    s.chars().take(max).collect::<String>() + "…"
}

impl PluginRuntime {
    pub fn new(root_dir: PathBuf, data_root: PathBuf) -> Self {
        Self::build(root_dir, data_root, default_loader())
    }

    #[cfg(test)]
    pub(crate) fn with_module_loader(
        root_dir: PathBuf,
        data_root: PathBuf,
        loader: ModuleLoader,
    ) -> Self {
        Self::build(root_dir, data_root, loader)
    }

    fn build(root_dir: PathBuf, data_root: PathBuf, loader: ModuleLoader) -> Self {
        let (tx, rx) = mpsc::channel();
        Self {
            inner: Arc::new(RuntimeInner {
                root_dir,
                data_root,
                loader,
                entries: Mutex::new(HashMap::new()),
                modules: Mutex::new(HashMap::new()),
                tx,
                rx: Mutex::new(rx),
                state_dirty: AtomicBool::new(false),
                waker: Arc::new(Mutex::new(None)),
                app_ctx: Arc::new(SharedAppContext {
                    offline_mode: AtomicBool::new(false),
                    game_running: AtomicBool::new(false),
                    uid: Mutex::new(String::new()),
                    game_exe_path: Mutex::new(String::new()),
                }),
                shutdown: AtomicBool::new(false),
            }),
        }
    }

    pub fn scan(&self) -> Vec<PluginInfo> {
        let mut list = scan_plugins(&self.inner.root_dir);
        self.overlay(&mut list);
        list
    }

    /// 把运行时真实状态（是否运行、错误、最近输出、动态元数据）合并到扫描结果中。
    pub fn overlay(&self, list: &mut [PluginInfo]) {
        let mut seen = HashSet::new();
        for p in list.iter_mut() {
            self.ensure_entry(p);
            let mut entries = lock_unpoisoned(&self.inner.entries);
            let Some(e) = entries.get_mut(&p.manifest.id) else {
                continue;
            };
            e.plugin_dir = p.dir.clone();
            if !e.is_module_loaded() {
                e.library_path = p.library_path.clone();
            }
            if !e.busy() {
                e.enabled = p.enabled;
            }
            e.contributes = merged_contributes(&p.manifest.contributes, &e.info_manifest);

            if !seen.insert(p.manifest.id.clone()) {
                p.status_message =
                    format!("插件 ID「{}」重复，运行时只会加载第一份", p.manifest.id);
                p.running = false;
                p.busy = false;
                continue;
            }

            p.loaded = e.loaded;
            p.running = e.running;
            p.busy = e.busy();
            p.enabled = e.enabled;
            p.status_message = e.status_message.clone();
            p.last_error = e.last_error.clone();
            p.last_result = e.last_result.clone();
            p.recent_logs = e.recent_logs.iter().cloned().collect();
            p.manifest = merge_display_manifest(p, e);
        }
    }

    /// 应用启动或手动刷新时对齐目标状态：启动未尝试过的已启用插件，停用已被禁用或移除的插件。
    pub fn reconcile(&self, plugins: &[PluginInfo]) {
        let mut desired_ids = HashSet::new();
        for p in plugins {
            if desired_ids.insert(p.manifest.id.clone()) {
                self.ensure_entry(p);
            }
        }

        let mut to_start = Vec::new();
        let mut to_stop = Vec::new();
        {
            let mut entries = lock_unpoisoned(&self.inner.entries);
            let mut first_seen = HashSet::new();
            for p in plugins {
                if !first_seen.insert(p.manifest.id.clone()) {
                    continue;
                }
                let Some(e) = entries.get_mut(&p.manifest.id) else {
                    continue;
                };
                if p.enabled && p.library_path.is_some() {
                    e.enabled = true;
                    if !e.running
                        && !e.lifecycle_busy
                        && !e.start_attempted
                        && !self.inner.shutdown.load(Ordering::Acquire)
                    {
                        e.start_attempted = true;
                        e.lifecycle_busy = true;
                        e.generation = e.generation.wrapping_add(1);
                        e.status_message = "正在启动…".into();
                        e.status_touched = false;
                        to_start.push((p.clone(), e.generation));
                    }
                } else {
                    e.enabled = false;
                    e.start_attempted = false;
                    if e.lifecycle_busy {
                        // 使正在进行中的启动过期，启动线程收尾时会自行清理
                        e.generation = e.generation.wrapping_add(1);
                    } else if e.is_module_loaded() && e.start_called {
                        e.lifecycle_busy = true;
                        e.generation = e.generation.wrapping_add(1);
                        e.status_message = "正在停止插件…".into();
                        to_stop.push((p.manifest.id.clone(), e.generation));
                    } else {
                        e.running = false;
                        e.status_message = "已停用".into();
                    }
                }
            }

            let scanned_ids: HashSet<String> = first_seen.iter().cloned().collect();
            for (id, e) in entries.iter_mut() {
                if !scanned_ids.contains(id) && (e.enabled || e.running) {
                    e.enabled = false;
                    if e.lifecycle_busy {
                        e.generation = e.generation.wrapping_add(1);
                    } else if e.start_called {
                        e.lifecycle_busy = true;
                        e.generation = e.generation.wrapping_add(1);
                        to_stop.push((id.clone(), e.generation));
                    } else {
                        e.running = false;
                        e.status_message = "已停用（插件目录已移除）".into();
                    }
                }
            }
        }

        if !to_start.is_empty() || !to_stop.is_empty() {
            let inner = Arc::clone(&self.inner);
            thread::spawn(move || {
                for (id, gen) in to_stop {
                    stop_plugin_body(&inner, &id, gen);
                }
                for (p, gen) in to_start {
                    start_plugin_body(&inner, &p, gen);
                }
            });
            self.notify_state_dirty();
        }
    }

    /// 持久化启用状态并立即驱动运行时（启用即加载启动，停用即调用 stop）。UI 非阻塞。
    pub fn set_plugin_enabled(&self, plugin: &PluginInfo, enabled: bool) -> AppResult<()> {
        if enabled && plugin.library_path.is_none() {
            let reason = if plugin.status_message.is_empty() {
                "未找到可加载的入口动态库".to_string()
            } else {
                plugin.status_message.clone()
            };
            set_plugin_enabled(&self.inner.root_dir, &plugin.manifest.id, false)?;
            self.ensure_entry(plugin);
            {
                let mut entries = lock_unpoisoned(&self.inner.entries);
                if let Some(e) = entries.get_mut(&plugin.manifest.id) {
                    e.enabled = false;
                    e.status_message = format!("无法启动：{reason}");
                    e.last_error = reason.clone();
                }
            }
            self.notify_state_dirty();
            return Err(AppError::InvalidInput(format!("插件入口不可用：{reason}")));
        }
        set_plugin_enabled(&self.inner.root_dir, &plugin.manifest.id, enabled)?;
        self.ensure_entry(plugin);

        let gen = {
            let mut entries = lock_unpoisoned(&self.inner.entries);
            let e = entries.get_mut(&plugin.manifest.id).expect("entry ensured");
            e.enabled = enabled;
            e.generation = e.generation.wrapping_add(1);
            e.start_attempted = false;
            e.generation
        };

        if enabled {
            self.spawn_start(plugin.clone(), gen);
        } else {
            self.spawn_disable(&plugin.manifest.id, gen);
        }
        Ok(())
    }

    /// 显式重启插件：同一个后台 worker 内先完成 stop 再 start，避免顺序颠倒。
    pub fn restart_plugin(&self, plugin: &PluginInfo) -> AppResult<()> {
        if plugin.library_path.is_none() {
            return Err(AppError::InvalidInput("插件入口动态库不存在".into()));
        }
        set_plugin_enabled(&self.inner.root_dir, &plugin.manifest.id, true)?;
        self.ensure_entry(plugin);
        let gen = {
            let mut entries = lock_unpoisoned(&self.inner.entries);
            let e = entries.get_mut(&plugin.manifest.id).expect("entry ensured");
            e.enabled = true;
            e.start_attempted = false;
            e.lifecycle_busy = true;
            e.generation = e.generation.wrapping_add(1);
            e.status_message = "正在重启插件…".into();
            e.generation
        };
        let inner = Arc::clone(&self.inner);
        let p = plugin.clone();
        thread::spawn(move || {
            let Some(serial) = serial_for(&inner, &p.manifest.id) else {
                return;
            };
            let _guard = lock_unpoisoned(&serial);
            stop_plugin_locked(&inner, &p.manifest.id, gen, true);
            start_plugin_locked(&inner, &p, gen);
        });
        self.notify_state_dirty();
        Ok(())
    }

    fn spawn_start(&self, plugin: PluginInfo, gen: u64) {
        let inner = Arc::clone(&self.inner);
        let id = plugin.manifest.id.clone();
        let res = thread::Builder::new()
            .name(format!("plugin-start-{id}"))
            .spawn(move || start_plugin_body(&inner, &plugin, gen));
        if let Err(e) = res {
            self.mark_start_failure(&id, gen, format!("无法创建启动线程：{e}"));
        }
    }

    fn spawn_disable(&self, id: &str, gen: u64) {
        let already_clean = {
            let mut entries = lock_unpoisoned(&self.inner.entries);
            if let Some(e) = entries.get_mut(id) {
                if !e.is_module_loaded() && !e.lifecycle_busy {
                    e.running = false;
                    e.start_called = false;
                    e.lifecycle_busy = false;
                    e.status_message = "已停用".into();
                    e.status_touched = false;
                    true
                } else {
                    e.lifecycle_busy = true;
                    e.status_message = "正在停止插件…".into();
                    false
                }
            } else {
                true
            }
        };
        if already_clean {
            self.notify_state_dirty();
            return;
        }
        let inner = Arc::clone(&self.inner);
        let id_owned = id.to_string();
        thread::spawn(move || stop_plugin_body(&inner, &id_owned, gen));
        self.notify_state_dirty();
    }

    /// 后台执行命令调用；完成后通过 `PluginEvent` 通知 UI 刷新并弹出结果提示。
    pub fn invoke_command(
        &self,
        plugin: &PluginInfo,
        command_id: &str,
        args: Value,
    ) -> AppResult<()> {
        if !plugin.enabled {
            return Err(AppError::InvalidInput("请先启用插件再运行命令".into()));
        }
        self.ensure_entry(plugin);
        self.spawn_invoke(
            plugin.clone(),
            Some((command_id.to_string(), args)),
            None,
            true,
        );
        Ok(())
    }

    /// 开发调试：向插件 `invoke` 发送任意合法 JSON 请求，结果显示在卡片「最近输出」中。
    pub fn invoke_raw(&self, plugin: &PluginInfo, request_json: &str) -> AppResult<()> {
        if !plugin.enabled {
            return Err(AppError::InvalidInput("请先启用插件再发送请求".into()));
        }
        serde_json::from_str::<Value>(request_json)
            .map_err(|e| AppError::InvalidInput(format!("调试请求必须是合法 JSON：{e}")))?;
        self.ensure_entry(plugin);
        self.spawn_invoke(plugin.clone(), None, Some(request_json.to_string()), false);
        Ok(())
    }

    fn spawn_invoke(
        &self,
        plugin: PluginInfo,
        command: Option<(String, Value)>,
        raw: Option<String>,
        auto_toast: bool,
    ) {
        {
            let mut entries = lock_unpoisoned(&self.inner.entries);
            if let Some(e) = entries.get_mut(&plugin.manifest.id) {
                e.in_flight += 1;
            }
        }
        let inner = Arc::clone(&self.inner);
        let id = plugin.manifest.id.clone();
        let task_plugin = plugin.clone();
        let res = thread::Builder::new()
            .name(format!("plugin-cmd-{id}"))
            .spawn(move || invoke_request_body(&inner, &task_plugin, command, raw, auto_toast));
        if let Err(e) = res {
            self.finish_invoke_error(&plugin, format!("无法创建命令线程：{e}"), auto_toast);
        }
    }

    pub fn get_config(&self, plugin: &PluginInfo) -> Value {
        self.ensure_entry(plugin);
        let config = {
            let entries = lock_unpoisoned(&self.inner.entries);
            entries
                .get(&plugin.manifest.id)
                .map(|e| Arc::clone(&e.config))
        };
        config
            .map(|c| lock_unpoisoned(&c).clone())
            .unwrap_or_else(|| json!({}))
    }

    pub fn set_config_value(&self, plugin: &PluginInfo, key: &str, value: Value) -> AppResult<()> {
        self.ensure_entry(plugin);
        let (config_arc, module) = {
            let entries = lock_unpoisoned(&self.inner.entries);
            let e = entries
                .get(&plugin.manifest.id)
                .ok_or_else(|| AppError::InvalidInput("插件运行记录不存在".into()))?;
            (
                Arc::clone(&e.config),
                if e.running { e.module.clone() } else { None },
            )
        };
        let snapshot = {
            let mut guard = lock_unpoisoned(&config_arc);
            if !guard.is_object() {
                *guard = json!({});
            }
            guard
                .as_object_mut()
                .expect("object ensured")
                .insert(key.to_string(), value);
            guard.clone()
        };
        let path = self
            .inner
            .data_root
            .join(storage_folder_name(&plugin.manifest.id))
            .join("config.json");
        write_json_file(&path, &snapshot)?;

        if let Some(module) = module {
            if module.has_symbol("snap_ana_plugin_configure") {
                let config_json = serde_json::to_string(&snapshot)?;
                let weak = Arc::downgrade(&self.inner);
                let id = plugin.manifest.id.clone();
                thread::spawn(move || {
                    if let Err(e) = module.configure(&config_json) {
                        if let Some(inner) = weak.upgrade() {
                            let mut entries = lock_unpoisoned(&inner.entries);
                            if let Some(entry) = entries.get_mut(&id) {
                                entry.last_error = format!("配置热更新失败：{e}");
                            }
                            drop(entries);
                            inner.notify_state_dirty();
                        }
                    }
                });
            }
        }
        Ok(())
    }

    pub fn plugin_data_dir(&self, plugin_id: &str) -> PathBuf {
        self.inner.data_root.join(storage_folder_name(plugin_id))
    }

    pub fn drain_events(&self) -> Vec<PluginEvent> {
        // 先清标志再取队列，保证 drain 期间产生的新状态一定还会发一条通知
        self.inner.state_dirty.store(false, Ordering::SeqCst);
        let mut out = Vec::new();
        let rx = lock_unpoisoned(&self.inner.rx);
        while let Ok(ev) = rx.try_recv() {
            out.push(ev);
        }
        out
    }

    pub fn has_busy(&self) -> bool {
        let entries = lock_unpoisoned(&self.inner.entries);
        entries.values().any(Entry::busy)
    }

    pub fn set_waker(&self, waker: cpui::Waker) {
        *lock_unpoisoned(&self.inner.waker) = Some(waker);
    }

    pub fn update_context(&self, offline: bool, game_running: bool, uid: &str, game_exe: &str) {
        self.inner
            .app_ctx
            .offline_mode
            .store(offline, Ordering::Relaxed);
        self.inner
            .app_ctx
            .game_running
            .store(game_running, Ordering::Relaxed);
        let mut uid_guard = lock_unpoisoned(&self.inner.app_ctx.uid);
        if uid_guard.as_str() != uid {
            *uid_guard = uid.to_string();
        }
        drop(uid_guard);
        let mut exe_guard = lock_unpoisoned(&self.inner.app_ctx.game_exe_path);
        if exe_guard.as_str() != game_exe {
            *exe_guard = game_exe.to_string();
        }
    }

    /// 尽力通知运行中的插件停止。最多等待 2 秒，避免异常插件阻塞宿主退出。
    pub fn shutdown(&self) {
        if self.inner.shutdown.swap(true, Ordering::SeqCst) {
            return;
        }
        let to_stop = collect_running_modules_for_stop(&self.inner);
        stop_modules_with_timeout(to_stop, SHUTDOWN_WAIT);
    }

    fn ensure_entry(&self, plugin: &PluginInfo) {
        let mut entries = lock_unpoisoned(&self.inner.entries);
        let filtered_permissions: BTreeSet<String> = plugin
            .manifest
            .effective_permissions()
            .into_iter()
            .filter(|p| KNOWN_PERMISSIONS.contains(&p.as_str()))
            .collect();
        let permissions = Arc::new(Mutex::new(filtered_permissions.clone()));
        let entry = entries
            .entry(plugin.manifest.id.clone())
            .or_insert_with(|| {
                let data_dir = self
                    .inner
                    .data_root
                    .join(storage_folder_name(&plugin.manifest.id));
                let saved = read_json_object_file(&data_dir.join("config.json"));
                let config = build_effective_config(&plugin.manifest.contributes, &saved);
                Entry {
                    plugin_dir: plugin.dir.clone(),
                    library_path: plugin.library_path.clone(),
                    enabled: plugin.enabled,
                    loaded: false,
                    running: false,
                    lifecycle_busy: false,
                    in_flight: 0,
                    generation: 0,
                    module: None,
                    loaded_module_key: None,
                    initialized_module_key: None,
                    start_called: false,
                    start_attempted: false,
                    status_touched: false,
                    status_message: if plugin.enabled {
                        "待启动".into()
                    } else {
                        plugin.status_message.clone()
                    },
                    last_error: String::new(),
                    last_result: String::new(),
                    recent_logs: VecDeque::new(),
                    info_manifest: None,
                    contributes: plugin.manifest.contributes.clone(),
                    config: Arc::new(Mutex::new(config)),
                    permissions: Arc::clone(&permissions),
                    lifecycle_serial: Arc::new(Mutex::new(())),
                    host_context_ptr: 0,
                    host_api_ptr: 0,
                }
            });
        entry.contributes = merged_contributes(&plugin.manifest.contributes, &entry.info_manifest);
        {
            let mut perms = lock_unpoisoned(&entry.permissions);
            *perms = filtered_permissions;
        }
        {
            let mut cfg = lock_unpoisoned(&entry.config);
            *cfg = build_effective_config(&entry.contributes, &cfg);
        }
    }

    fn mark_start_failure(&self, id: &str, gen: u64, message: String) {
        self.inner.fail_start(id, gen, message);
    }

    fn finish_invoke_error(&self, plugin: &PluginInfo, message: String, auto_toast: bool) {
        self.inner
            .record_invoke_error(&plugin.manifest.id, message.clone(), plugin, auto_toast);
    }

    fn notify_state_dirty(&self) {
        self.inner.notify_state_dirty();
    }
}

impl RuntimeInner {
    fn notify_state_dirty(&self) {
        if !self.state_dirty.swap(true, Ordering::SeqCst) {
            let _ = self.tx.send(PluginEvent::StateChanged {
                plugin_id: String::new(),
            });
            if let Some(w) = lock_unpoisoned(&self.waker).as_ref().cloned() {
                w.wake();
            }
        }
    }

    fn push_toast(&self, title: String, description: String, kind: String) {
        let _ = self.tx.send(PluginEvent::Toast {
            title,
            description,
            kind,
        });
        if let Some(w) = lock_unpoisoned(&self.waker).as_ref().cloned() {
            w.wake();
        }
    }

    fn fail_start(&self, id: &str, gen: u64, message: String) {
        crate::logger::log_error(&format!("[插件 {id}] 启动失败：{message}"));
        let mut entries = lock_unpoisoned(&self.entries);
        if let Some(e) = entries.get_mut(id) {
            if e.generation == gen {
                e.running = false;
                e.lifecycle_busy = false;
                e.last_error = message.clone();
                e.status_message = if e.enabled {
                    format!("启动失败：{message}")
                } else {
                    "已停用".into()
                };
            }
        }
        drop(entries);
        self.notify_state_dirty();
    }

    fn record_invoke_error(
        &self,
        id: &str,
        message: String,
        plugin: &PluginInfo,
        auto_toast: bool,
    ) {
        crate::logger::log_error(&format!("[插件 {id}] {message}"));
        {
            let mut entries = lock_unpoisoned(&self.entries);
            if let Some(e) = entries.get_mut(id) {
                e.in_flight = e.in_flight.saturating_sub(1);
                e.last_error = message.clone();
                e.last_result = message.clone();
            }
        }
        if auto_toast {
            self.push_toast(
                format!("{} · 运行失败", plugin.manifest.name),
                truncate_chars(&message, 240),
                "error".into(),
            );
        }
        self.notify_state_dirty();
    }
}

impl Drop for RuntimeInner {
    fn drop(&mut self) {
        self.shutdown.store(true, Ordering::SeqCst);
        let to_stop = collect_running_modules_for_stop(self);
        stop_modules_with_timeout(to_stop, SHUTDOWN_WAIT);
    }
}

fn merged_contributes(
    disk: &PluginContributes,
    info: &Option<PluginManifest>,
) -> PluginContributes {
    let mut out = disk.clone();
    if let Some(im) = info {
        if out.commands.is_empty() {
            out.commands = im.contributes.commands.clone();
        }
        if out.settings.is_empty() {
            out.settings = im.contributes.settings.clone();
        }
    }
    out
}

/// 在 entries 锁内认领一次 stop：把 `start_called` 从 true 翻为 false。
/// 启动中的线程若发现过期，同样通过认领决定是否补调 stop，从而保证最多只调用一次。
fn claim_stop(entries: &mut HashMap<String, Entry>, id: &str) -> Option<Arc<dyn ModuleApi>> {
    let e = entries.get_mut(id)?;
    if !e.start_called {
        return None;
    }
    e.start_called = false;
    e.module.clone()
}

fn collect_running_modules_for_stop(inner: &RuntimeInner) -> Vec<Arc<dyn ModuleApi>> {
    let mut entries = lock_unpoisoned(&inner.entries);
    for e in entries.values_mut() {
        e.enabled = false;
        e.running = false;
        e.lifecycle_busy = false;
        e.generation = e.generation.wrapping_add(1);
    }
    let mut out = Vec::new();
    let ids: Vec<String> = entries.keys().cloned().collect();
    for id in ids {
        if let Some(m) = claim_stop(&mut entries, &id) {
            if m.has_symbol("snap_ana_plugin_stop") {
                out.push(m);
            }
        }
    }
    out
}

fn stop_modules_with_timeout(modules: Vec<Arc<dyn ModuleApi>>, timeout: Duration) {
    if modules.is_empty() {
        return;
    }
    let (tx, rx) = mpsc::channel();
    thread::spawn(move || {
        for m in modules {
            let _ = m.stop();
        }
        let _ = tx.send(());
    });
    let _ = rx.recv_timeout(timeout);
}

fn run_claimed_stop(inner: &Arc<RuntimeInner>, id: &str) -> Option<String> {
    let module = {
        let mut entries = lock_unpoisoned(&inner.entries);
        claim_stop(&mut entries, id)
    };
    module.and_then(|m| {
        if m.has_symbol("snap_ana_plugin_stop") {
            match m.stop() {
                Ok(0) => None,
                Ok(code) => Some(format!("stop 返回错误码 {code}")),
                Err(e) => Some(format!("stop 调用异常：{e}")),
            }
        } else {
            None
        }
    })
}

fn serial_for(inner: &RuntimeInner, id: &str) -> Option<Arc<Mutex<()>>> {
    lock_unpoisoned(&inner.entries)
        .get(id)
        .map(|e| Arc::clone(&e.lifecycle_serial))
}

fn stop_plugin_body(inner: &Arc<RuntimeInner>, id: &str, gen: u64) {
    let Some(serial) = serial_for(inner, id) else {
        return;
    };
    let _guard = lock_unpoisoned(&serial);
    stop_plugin_locked(inner, id, gen, false);
}

fn stop_plugin_locked(inner: &Arc<RuntimeInner>, id: &str, gen: u64, allow_enabled: bool) {
    {
        let entries = lock_unpoisoned(&inner.entries);
        let Some(e) = entries.get(id) else {
            return;
        };
        if e.generation != gen || (!allow_enabled && e.enabled) {
            return;
        }
    }

    let stop_error = run_claimed_stop(inner, id);
    let mut entries = lock_unpoisoned(&inner.entries);
    if let Some(e) = entries.get_mut(id) {
        if e.generation == gen {
            e.lifecycle_busy = false;
            e.running = false;
            match &stop_error {
                Some(err) => {
                    e.last_error = err.clone();
                    e.status_message = format!("停止清理异常：{err}");
                }
                None => {
                    e.last_error.clear();
                    e.status_message = if e.enabled {
                        "已停止".into()
                    } else {
                        "已停用".into()
                    };
                }
            }
        }
    }
    drop(entries);
    inner.notify_state_dirty();
}

fn start_plugin_body(inner: &Arc<RuntimeInner>, plugin: &PluginInfo, gen: u64) {
    let Some(serial) = serial_for(inner, &plugin.manifest.id) else {
        return;
    };
    let _guard = lock_unpoisoned(&serial);
    start_plugin_locked(inner, plugin, gen);
}

fn start_plugin_locked(inner: &Arc<RuntimeInner>, plugin: &PluginInfo, gen: u64) {
    let id = plugin.manifest.id.clone();

    // 1. 状态准备检查（纯内存，不碰插件代码）
    {
        let mut entries = lock_unpoisoned(&inner.entries);
        let Some(e) = entries.get_mut(&id) else {
            return;
        };
        if e.generation != gen || !e.enabled || inner.shutdown.load(Ordering::Acquire) {
            if e.generation == gen {
                e.lifecycle_busy = false;
            }
            return;
        }
        e.lifecycle_busy = true;
        e.status_message = "正在加载插件…".into();
        e.last_error.clear();
    }
    inner.notify_state_dirty();

    let Some(lib_path) = plugin.library_path.clone() else {
        inner.fail_start(&id, gen, "未找到入口动态库".into());
        return;
    };
    let cache_key = lib_path.canonicalize().unwrap_or_else(|_| lib_path.clone());

    // 2. 加载并缓存模块（同一规范路径只加载一次）
    let module = {
        let mut modules = lock_unpoisoned(&inner.modules);
        if let Some(m) = modules.get(&cache_key) {
            Arc::clone(m)
        } else {
            match (inner.loader)(&lib_path) {
                Ok(m) => {
                    modules.insert(cache_key, Arc::clone(&m));
                    m
                }
                Err(e) => {
                    inner.fail_start(&id, gen, format!("加载动态库失败：{e}"));
                    return;
                }
            }
        }
    };
    let mod_key = Arc::as_ptr(&module) as *const () as usize;

    // 3. 读取 info() 元数据（可选），单文件插件与命令/表单声明可由此提供
    if module.has_symbol("snap_ana_plugin_info") {
        if let Ok(raw) = module.info() {
            if let Ok(v) = serde_json::from_str::<Value>(&raw) {
                let mut entries = lock_unpoisoned(&inner.entries);
                if let Some(e) = entries.get_mut(&id) {
                    e.info_manifest = info_manifest_from_value(&v);
                    e.contributes =
                        merged_contributes(&plugin.manifest.contributes, &e.info_manifest);
                    let mut cfg = lock_unpoisoned(&e.config);
                    *cfg = build_effective_config(&e.contributes, &cfg);
                }
            }
        }
    }

    let has_start = module.has_symbol("snap_ana_plugin_start");
    let has_invoke = module.has_symbol("snap_ana_plugin_invoke");
    if !has_start && !has_invoke {
        inner.fail_start(
            &id,
            gen,
            "动态库既未导出 snap_ana_plugin_start，也未导出 snap_ana_plugin_invoke".into(),
        );
        return;
    }

    // 4. 准备常驻 HostApi（每个插件实例只创建一次，后续启停复用）
    {
        let mut entries = lock_unpoisoned(&inner.entries);
        let Some(e) = entries.get_mut(&id) else {
            return;
        };
        if e.generation != gen || !e.enabled || inner.shutdown.load(Ordering::Acquire) {
            if e.generation == gen {
                e.lifecycle_busy = false;
            }
            return;
        }
        e.module = Some(Arc::clone(&module));
        e.loaded_module_key = Some(mod_key);
        e.loaded = true;

        if e.host_api_ptr == 0 {
            let data_dir = inner.data_root.join(storage_folder_name(&id));
            let kv_path = data_dir.join("kv.json");
            let kv = read_kv_file(&kv_path);
            let permissions = Arc::clone(&e.permissions);
            let host_ctx = Box::new(HostCallbackContext {
                plugin_id: id.clone(),
                plugin_dir: plugin.dir.clone(),
                data_dir: data_dir.clone(),
                permissions,
                kv: Mutex::new(kv),
                kv_path,
                config: Arc::clone(&e.config),
                app_ctx: Arc::clone(&inner.app_ctx),
                runtime: Arc::downgrade(inner),
                tx: inner.tx.clone(),
                waker: Arc::clone(&inner.waker),
            });
            let ctx_ptr = Box::into_raw(host_ctx);
            let api = Box::new(SnapAnaHostApi {
                abi_version: PLUGIN_API_VERSION,
                host_context: ctx_ptr as *mut c_void,
                call: host_call,
                free_string: host_free,
            });
            let api_ptr = Box::into_raw(api);
            e.host_context_ptr = ctx_ptr as usize;
            e.host_api_ptr = api_ptr as usize;
        }
    }

    // 5. 首次加载调用 init（可跨多次启停复用同一次 init 上下文）
    let (need_init, api_ptr, context_json) = {
        let entries = lock_unpoisoned(&inner.entries);
        let e = entries.get(&id).expect("entry exists");
        let need_init = e.initialized_module_key != Some(mod_key);
        let cfg = lock_unpoisoned(&e.config).clone();
        let ctx = json!({
            "api_version": PLUGIN_API_VERSION,
            "plugin_id": id,
            "plugin_dir": plugin.dir.display().to_string(),
            "data_dir": inner.data_root.join(storage_folder_name(&id)).display().to_string(),
            "app_version": crate::VERSION,
            "config": cfg,
        });
        (
            need_init,
            e.host_api_ptr as *const SnapAnaHostApi,
            ctx.to_string(),
        )
    };

    if need_init && module.has_symbol("snap_ana_plugin_init") {
        match module.init(api_ptr, &context_json) {
            Ok(0) => {}
            Ok(code) => {
                inner.fail_start(
                    &id,
                    gen,
                    format!("init 返回错误码 {code}（详情见插件日志）"),
                );
                return;
            }
            Err(e) => {
                inner.fail_start(&id, gen, format!("init 调用失败：{e}"));
                return;
            }
        }
        let mut entries = lock_unpoisoned(&inner.entries);
        if let Some(e) = entries.get_mut(&id) {
            e.initialized_module_key = Some(mod_key);
        }
    }

    // 6. 启动前再次确认仍处启用状态（若用户已关开关，由停用路径接管）
    {
        let mut entries = lock_unpoisoned(&inner.entries);
        let e = entries.get_mut(&id).expect("entry exists");
        if e.generation != gen || !e.enabled || inner.shutdown.load(Ordering::Acquire) {
            e.lifecycle_busy = false;
            if e.generation == gen {
                e.status_message = "已停用".into();
            }
            let was_initialized = e.initialized_module_key == Some(mod_key);
            drop(entries);
            inner.notify_state_dirty();
            // 已执行过 init 且当前持有 lifecycle_serial，不存在并发 stop，这里做一次幂等清理
            if was_initialized && module.has_symbol("snap_ana_plugin_stop") {
                let _ = module.stop();
            }
            return;
        }

        if has_start {
            e.start_called = true;
            e.start_attempted = true;
        }
    }

    if has_start {
        let cfg = {
            let entries = lock_unpoisoned(&inner.entries);
            let e = entries.get(&id).expect("entry exists");
            let c = lock_unpoisoned(&e.config).clone();
            serde_json::to_string(&c).unwrap_or_else(|_| "{}".into())
        };
        match module.start(&cfg) {
            Ok(0) => {}
            Ok(code) => {
                // 认领清理：若并发停用线程已认领，则由它执行 stop
                let need_cleanup = {
                    let mut entries = lock_unpoisoned(&inner.entries);
                    claim_stop(&mut entries, &id).is_some()
                };
                if need_cleanup && module.has_symbol("snap_ana_plugin_stop") {
                    let _ = module.stop();
                }
                inner.fail_start(
                    &id,
                    gen,
                    format!("start 返回错误码 {code}（详情见插件日志）"),
                );
                return;
            }
            Err(e) => {
                let need_cleanup = {
                    let mut entries = lock_unpoisoned(&inner.entries);
                    claim_stop(&mut entries, &id).is_some()
                };
                if need_cleanup && module.has_symbol("snap_ana_plugin_stop") {
                    let _ = module.stop();
                }
                inner.fail_start(&id, gen, format!("start 调用失败：{e}"));
                return;
            }
        }
    }

    // 7. 收尾或补偿停用
    let mut stale_after_start = false;
    {
        let mut entries = lock_unpoisoned(&inner.entries);
        if let Some(e) = entries.get_mut(&id) {
            if e.generation == gen && e.enabled && !inner.shutdown.load(Ordering::Acquire) {
                e.running = true;
                e.loaded = true;
                e.lifecycle_busy = false;
                e.start_attempted = true;
                e.last_error.clear();
                if !e.status_touched {
                    e.status_message = if has_start {
                        "运行中".into()
                    } else {
                        "已加载（按命令调用）".into()
                    };
                }
            } else {
                e.lifecycle_busy = false;
                e.running = false;
                if !e.enabled {
                    e.status_message = "已停用".into();
                }
                stale_after_start = true;
            }
        }
    }
    if stale_after_start {
        let claimed = {
            let mut entries = lock_unpoisoned(&inner.entries);
            claim_stop(&mut entries, &id)
        };
        if let Some(m) = claimed {
            if m.has_symbol("snap_ana_plugin_stop") {
                let _ = m.stop();
            }
        }
    }

    crate::logger::log_info(&format!("[插件 {id}] 已启用并运行"));
    inner.notify_state_dirty();
}

fn ensure_running_for_invoke(
    inner: &Arc<RuntimeInner>,
    plugin: &PluginInfo,
) -> Result<Arc<dyn ModuleApi>, String> {
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        {
            let entries = lock_unpoisoned(&inner.entries);
            let Some(e) = entries.get(&plugin.manifest.id) else {
                return Err("插件运行记录不存在".into());
            };
            if !e.enabled {
                return Err("插件已停用，拒绝执行调用".into());
            }
            if e.running {
                if let Some(m) = &e.module {
                    return Ok(Arc::clone(m));
                }
            }
            if !e.lifecycle_busy {
                break;
            }
        }
        if Instant::now() >= deadline {
            return Err("等待插件启动超时".into());
        }
        thread::sleep(Duration::from_millis(20));
    }

    // 尚未运行且空闲：同步在本 worker 内完成一次启动
    let gen = {
        let mut entries = lock_unpoisoned(&inner.entries);
        let e = entries
            .get_mut(&plugin.manifest.id)
            .ok_or_else(|| "插件运行记录不存在".to_string())?;
        if e.running {
            return e.module.clone().ok_or_else(|| "模块句柄缺失".to_string());
        }
        if !e.enabled {
            return Err("插件已停用，拒绝执行调用".into());
        }
        e.lifecycle_busy = true;
        e.start_attempted = true;
        e.generation = e.generation.wrapping_add(1);
        e.generation
    };
    start_plugin_body(inner, plugin, gen);

    let entries = lock_unpoisoned(&inner.entries);
    let e = entries.get(&plugin.manifest.id).expect("entry exists");
    if e.running {
        e.module.clone().ok_or_else(|| "模块句柄缺失".to_string())
    } else {
        Err(if e.last_error.is_empty() {
            "插件未成功进入运行状态".into()
        } else {
            e.last_error.clone()
        })
    }
}

fn invoke_request_body(
    inner: &Arc<RuntimeInner>,
    plugin: &PluginInfo,
    command: Option<(String, Value)>,
    raw: Option<String>,
    auto_toast: bool,
) {
    let id = &plugin.manifest.id;
    let module = match ensure_running_for_invoke(inner, plugin) {
        Ok(m) => m,
        Err(msg) => {
            inner.record_invoke_error(id, msg, plugin, auto_toast);
            return;
        }
    };
    if !module.has_symbol("snap_ana_plugin_invoke") {
        inner.record_invoke_error(
            id,
            "插件未导出 snap_ana_plugin_invoke，不支持命令调用".into(),
            plugin,
            auto_toast,
        );
        return;
    }

    let request_str = if let Some(raw) = raw {
        raw
    } else {
        let (cmd_id, args) = command.clone().unwrap_or_default();
        let config = {
            let entries = lock_unpoisoned(&inner.entries);
            entries
                .get(id)
                .map(|e| lock_unpoisoned(&e.config).clone())
                .unwrap_or_else(|| json!({}))
        };
        json!({
            "type": "command",
            "command": cmd_id,
            "args": args,
            "config": config,
            "plugin_id": id,
        })
        .to_string()
    };

    let result = module.invoke(&request_str);
    match result {
        Ok(text) => {
            let (summary, toast_text, err_opt, toast_kind, status_opt) =
                summarize_plugin_response(&text);
            {
                let mut entries = lock_unpoisoned(&inner.entries);
                if let Some(e) = entries.get_mut(id) {
                    e.in_flight = e.in_flight.saturating_sub(1);
                    e.last_result = summary.clone();
                    if let Some(err) = &err_opt {
                        e.last_error = err.clone();
                    } else {
                        e.last_error.clear();
                    }
                    if let Some(st) = status_opt {
                        e.status_message = st;
                    }
                }
            }
            if auto_toast {
                let label = command
                    .as_ref()
                    .map(|(cid, _)| {
                        plugin
                            .manifest
                            .contributes
                            .commands
                            .iter()
                            .find(|c| &c.id == cid)
                            .map(|c| {
                                if c.title.is_empty() {
                                    c.id.clone()
                                } else {
                                    c.title.clone()
                                }
                            })
                            .unwrap_or_else(|| cid.clone())
                    })
                    .unwrap_or_else(|| "命令完成".into());
                inner.push_toast(
                    format!("{} · {label}", plugin.manifest.name),
                    truncate_chars(&toast_text, 240),
                    toast_kind,
                );
            }
            if let Some(err) = err_opt {
                crate::logger::log_warn(&format!("[插件 {id}] 返回业务错误：{err}"));
            }
            inner.notify_state_dirty();
        }
        Err(e) => {
            inner.record_invoke_error(id, format!("调用插件 invoke 失败：{e}"), plugin, auto_toast);
        }
    }
}

type ResponseSummary = (String, String, Option<String>, String, Option<String>);

fn summarize_plugin_response(raw: &str) -> ResponseSummary {
    if let Ok(v) = serde_json::from_str::<Value>(raw) {
        let status = v.get("status").and_then(Value::as_str).map(str::to_string);
        let explicit_err = if v.get("ok").and_then(Value::as_bool) == Some(false) {
            Some(
                v.get("error")
                    .or_else(|| v.get("message"))
                    .and_then(Value::as_str)
                    .unwrap_or("插件返回失败")
                    .to_string(),
            )
        } else {
            None
        };
        // 仅含摘要字段时展示干净的 message；带有自定义业务字段时保留完整格式化 JSON 供开发者检查。
        let has_extra_fields = v
            .as_object()
            .map(|o| {
                o.keys()
                    .any(|k| !matches!(k.as_str(), "ok" | "message" | "toast" | "status" | "error"))
            })
            .unwrap_or(false);
        let pretty = || serde_json::to_string_pretty(&v).unwrap_or_else(|_| raw.to_string());
        let msg = v.get("message").and_then(Value::as_str);
        let (summary, toast_text) = if let Some(err) = &explicit_err {
            (err.clone(), err.clone())
        } else if has_extra_fields {
            (pretty(), msg.unwrap_or("命令已完成").to_string())
        } else if let Some(m) = msg {
            (m.to_string(), m.to_string())
        } else {
            (pretty(), "命令已完成".into())
        };
        let kind = v
            .get("toast")
            .and_then(Value::as_str)
            .map(str::to_string)
            .unwrap_or_else(|| {
                if explicit_err.is_some() {
                    "warning".into()
                } else {
                    "success".into()
                }
            });
        return (summary, toast_text, explicit_err, kind, status);
    }
    (raw.to_string(), raw.to_string(), None, "info".into(), None)
}

fn make_host_string(value: Value) -> *mut c_char {
    let text = serde_json::to_string(&value).unwrap_or_else(|_| {
        "{\"ok\":false,\"error\":\"failed to serialize host response\"}".into()
    });
    CString::new(text)
        .map(|s| s.into_raw())
        .unwrap_or_else(|_| {
            CString::new("{\"ok\":false,\"error\":\"invalid NUL in response\"}")
                .map(|s| s.into_raw())
                .unwrap_or(std::ptr::null_mut())
        })
}

unsafe extern "C" fn host_free(ptr: *mut c_char) {
    let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        if !ptr.is_null() {
            // SAFETY: ptr 只能来自本宿主 host_call 的 CString::into_raw，且仅释放一次。
            unsafe {
                drop(CString::from_raw(ptr));
            }
        }
    }));
}

unsafe extern "C" fn host_call(
    host_context: *mut c_void,
    request_json: *const c_char,
) -> *mut c_char {
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        if host_context.is_null() || request_json.is_null() {
            return Err("host_context 或 request_json 为空".to_string());
        }
        // SAFETY: host_context 是宿主常驻分配的 HostCallbackContext，request_json 由插件按 C 契约提供。
        let cx = unsafe { &*(host_context as *const HostCallbackContext) };
        let req_text = unsafe { CStr::from_ptr(request_json) }
            .to_str()
            .map_err(|_| "请求不是合法 UTF-8".to_string())?;
        let req: Value =
            serde_json::from_str(req_text).map_err(|e| format!("宿主请求 JSON 解析失败：{e}"))?;
        let method = req
            .get("method")
            .and_then(Value::as_str)
            .ok_or_else(|| "缺少字符串字段 method".to_string())?;
        let params = req.get("params").filter(|p| p.is_object()).unwrap_or(&req);

        let require = |perm: &str| -> Result<(), String> {
            if lock_unpoisoned(&cx.permissions).contains(perm) {
                Ok(())
            } else {
                Err(format!(
                    "插件未声明所需权限「{perm}」，请在 manifest.json 的 permissions 中添加"
                ))
            }
        };

        match method {
            "app.get_context" => {
                require("context")?;
                let cfg = lock_unpoisoned(&cx.config).clone();
                let permissions: Vec<String> =
                    lock_unpoisoned(&cx.permissions).iter().cloned().collect();
                Ok(json!({
                    "ok": true,
                    "api_version": PLUGIN_API_VERSION,
                    "app_version": crate::VERSION,
                    "plugin_id": cx.plugin_id,
                    "plugin_dir": cx.plugin_dir.display().to_string(),
                    "data_dir": cx.data_dir.display().to_string(),
                    "offline_mode": cx.app_ctx.offline_mode.load(Ordering::Relaxed),
                    "game_running": cx.app_ctx.game_running.load(Ordering::Relaxed),
                    "uid": lock_unpoisoned(&cx.app_ctx.uid).as_str(),
                    "game_exe_path": lock_unpoisoned(&cx.app_ctx.game_exe_path).as_str(),
                    "config": cfg,
                    "permissions": permissions,
                }))
            }
            "storage.get" => {
                require("storage")?;
                let key = params
                    .get("key")
                    .and_then(Value::as_str)
                    .filter(|k| !k.is_empty())
                    .ok_or_else(|| "storage.get 需要非空字符串参数 key".to_string())?;
                let value = lock_unpoisoned(&cx.kv)
                    .get(key)
                    .cloned()
                    .unwrap_or(Value::Null);
                Ok(json!({ "ok": true, "value": value }))
            }
            "storage.set" => {
                require("storage")?;
                let key = params
                    .get("key")
                    .and_then(Value::as_str)
                    .filter(|k| !k.is_empty())
                    .ok_or_else(|| "storage.set 需要非空字符串参数 key".to_string())?;
                let value = params.get("value").cloned().unwrap_or(Value::Null);
                let mut kv = lock_unpoisoned(&cx.kv);
                kv.insert(key.to_string(), value);
                let obj = serde_json::to_value(&*kv).map_err(|e| e.to_string())?;
                write_json_file(&cx.kv_path, &obj).map_err(|e| e.to_string())?;
                Ok(json!({ "ok": true }))
            }
            "ui.toast" => {
                require("toast")?;
                let title = params
                    .get("title")
                    .or_else(|| params.get("message"))
                    .and_then(Value::as_str)
                    .unwrap_or("插件通知")
                    .to_string();
                let description = params
                    .get("description")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string();
                let kind = params
                    .get("kind")
                    .and_then(Value::as_str)
                    .unwrap_or("info")
                    .to_string();
                let _ = cx.tx.send(PluginEvent::Toast {
                    title,
                    description,
                    kind,
                });
                if let Some(w) = lock_unpoisoned(&cx.waker).as_ref().cloned() {
                    w.wake();
                }
                Ok(json!({ "ok": true }))
            }
            "status.set" => {
                require("status")?;
                let message = params
                    .get("message")
                    .and_then(Value::as_str)
                    .ok_or_else(|| "status.set 需要字符串参数 message".to_string())?
                    .to_string();
                if let Some(rt) = cx.runtime.upgrade() {
                    {
                        let mut entries = lock_unpoisoned(&rt.entries);
                        if let Some(e) = entries.get_mut(&cx.plugin_id) {
                            e.status_message = message;
                            e.status_touched = true;
                        }
                    }
                    rt.notify_state_dirty();
                }
                Ok(json!({ "ok": true }))
            }
            "log.write" => {
                require("log")?;
                let message = params
                    .get("message")
                    .and_then(Value::as_str)
                    .ok_or_else(|| "log.write 需要字符串参数 message".to_string())?;
                let level = params
                    .get("level")
                    .and_then(Value::as_str)
                    .unwrap_or("info");
                let line = format!("[插件 {}] {message}", cx.plugin_id);
                match level {
                    "warn" | "warning" => crate::logger::log_warn(&line),
                    "error" => crate::logger::log_error(&line),
                    _ => crate::logger::log_info(&line),
                }
                if let Some(rt) = cx.runtime.upgrade() {
                    {
                        let mut entries = lock_unpoisoned(&rt.entries);
                        if let Some(e) = entries.get_mut(&cx.plugin_id) {
                            if e.recent_logs.len() >= RECENT_LOG_LIMIT {
                                e.recent_logs.pop_front();
                            }
                            e.recent_logs.push_back(format!("[{level}] {message}"));
                        }
                    }
                    rt.notify_state_dirty();
                }
                Ok(json!({ "ok": true }))
            }
            "shell.open_url" => {
                require("open_url")?;
                let url = params
                    .get("url")
                    .and_then(Value::as_str)
                    .ok_or_else(|| "shell.open_url 需要字符串参数 url".to_string())?;
                let parsed = url::Url::parse(url).map_err(|e| format!("URL 格式无效：{e}"))?;
                if !matches!(parsed.scheme(), "http" | "https") {
                    return Err("仅允许打开 http:// 或 https:// 链接".into());
                }
                crate::launcher::open_url(url).map_err(|e| e.to_string())?;
                Ok(json!({ "ok": true }))
            }
            _ => Err(format!("未知的宿主方法：{method}")),
        }
    }));

    match result {
        Ok(Ok(value)) => make_host_string(value),
        Ok(Err(msg)) => make_host_string(json!({ "ok": false, "error": msg })),
        Err(_) => make_host_string(json!({ "ok": false, "error": "宿主回调内部异常已拦截" })),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::AtomicUsize;

    #[derive(Clone, Copy)]
    struct SavedHost {
        context: usize,
        call: unsafe extern "C" fn(*mut c_void, *const c_char) -> *mut c_char,
        free: unsafe extern "C" fn(*mut c_char),
    }

    impl SavedHost {
        fn request(&self, method: &str, params: Value) -> String {
            let req = json!({ "method": method, "params": params }).to_string();
            let c_req = CString::new(req).unwrap();
            unsafe {
                let ret = (self.call)(self.context as *mut c_void, c_req.as_ptr());
                assert!(!ret.is_null());
                let s = CStr::from_ptr(ret).to_string_lossy().into_owned();
                (self.free)(ret);
                s
            }
        }
    }

    #[derive(Default)]
    struct FakeStats {
        inits: usize,
        starts: usize,
        stops: usize,
        configures: usize,
        invokes: Vec<Value>,
        start_configs: Vec<Value>,
        host_store_resp: String,
    }

    struct FakeModule {
        stats: Arc<Mutex<FakeStats>>,
        saved_host: Arc<Mutex<Option<SavedHost>>>,
        has_invoke: bool,
        has_start: bool,
        start_delay_ms: u64,
        report_custom_status: bool,
    }

    impl ModuleApi for FakeModule {
        fn has_symbol(&self, name: &str) -> bool {
            match name {
                "snap_ana_plugin_info" => true,
                "snap_ana_plugin_init" => true,
                "snap_ana_plugin_start" => self.has_start,
                "snap_ana_plugin_stop" => true,
                "snap_ana_plugin_configure" => true,
                "snap_ana_plugin_invoke" => self.has_invoke,
                _ => false,
            }
        }

        fn info(&self) -> AppResult<String> {
            Ok(json!({
                "name": "来自 info 的动态名称",
                "version": "3.2.1",
                "description": "由 info 提供的描述",
                "contributes": {
                    "commands": [{ "id": "dyn-cmd", "title": "动态命令" }]
                }
            })
            .to_string())
        }

        fn init(&self, api: *const SnapAnaHostApi, context_json: &str) -> AppResult<i32> {
            unsafe {
                *lock_unpoisoned(&self.saved_host) = Some(SavedHost {
                    context: (*api).host_context as usize,
                    call: (*api).call,
                    free: (*api).free_string,
                });
            }
            lock_unpoisoned(&self.stats).inits += 1;
            let _: Value = serde_json::from_str(context_json).unwrap();
            Ok(0)
        }

        fn start(&self, config_json: &str) -> AppResult<i32> {
            let host = *lock_unpoisoned(&self.saved_host);
            if self.start_delay_ms > 0 {
                thread::sleep(Duration::from_millis(self.start_delay_ms));
            }
            {
                let mut st = lock_unpoisoned(&self.stats);
                st.starts += 1;
                st.start_configs
                    .push(serde_json::from_str(config_json).unwrap_or(Value::Null));
            }
            if let Some(h) = host {
                let resp = h.request(
                    "storage.set",
                    json!({ "key": "from_start", "value": st_start_val(&self.stats) }),
                );
                lock_unpoisoned(&self.stats).host_store_resp = resp;
                if self.report_custom_status {
                    let _ = h.request("status.set", json!({ "message": "插件自定义后台状态" }));
                }
            }
            Ok(0)
        }

        fn stop(&self) -> AppResult<i32> {
            lock_unpoisoned(&self.stats).stops += 1;
            Ok(0)
        }

        fn configure(&self, config_json: &str) -> AppResult<i32> {
            let mut st = lock_unpoisoned(&self.stats);
            st.configures += 1;
            st.start_configs
                .push(serde_json::from_str(config_json).unwrap());
            Ok(0)
        }

        fn invoke(&self, request_json: &str) -> AppResult<String> {
            let v: Value = serde_json::from_str(request_json).unwrap();
            lock_unpoisoned(&self.stats).invokes.push(v.clone());
            let cmd = v.get("command").and_then(Value::as_str).unwrap_or("raw");
            if cmd == "kv-read" {
                if let Some(h) = *lock_unpoisoned(&self.saved_host) {
                    let s = h.request("storage.get", json!({ "key": "from_start" }));
                    let hv: Value = serde_json::from_str(&s).unwrap();
                    let val = hv.get("value").cloned().unwrap_or(Value::Null);
                    return Ok(json!({ "message": format!("kv={}", val) }).to_string());
                }
            }
            let greeting = v
                .get("config")
                .and_then(|c| c.get("greeting"))
                .and_then(Value::as_str)
                .unwrap_or("");
            Ok(json!({ "message": format!("handled:{cmd} greeting={greeting}") }).to_string())
        }
    }

    fn st_start_val(st: &Mutex<FakeStats>) -> Value {
        let n = lock_unpoisoned(st).starts;
        json!(n)
    }

    fn write_test_plugin(root: &Path, folder: &str, manifest: Value) {
        let dir = root.join(folder);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("mock.dll"), b"MZ fake for injected loader").unwrap();
        std::fs::write(
            dir.join("manifest.json"),
            serde_json::to_string_pretty(&manifest).unwrap(),
        )
        .unwrap();
    }

    fn shared_host_slot() -> Arc<Mutex<Option<SavedHost>>> {
        Arc::new(Mutex::new(None))
    }

    fn wait_until(mut cond: impl FnMut() -> bool) {
        let deadline = Instant::now() + Duration::from_secs(5);
        while !cond() {
            assert!(Instant::now() < deadline, "等待条件超时");
            thread::sleep(Duration::from_millis(10));
        }
    }

    #[test]
    fn reconcile_auto_starts_enabled_and_never_touches_disabled() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().join("plugins");
        write_test_plugin(
            &root,
            "on",
            json!({
                "id": "p-on", "name": "启用插件", "version": "1.0.0", "entry": "mock.dll",
                "settings": [{ "key": "greeting", "type": "string", "default": "hi" }], // 顶层 settings 兼容检查\n                "contributes": { "settings": [{ "key": "greeting", "type": "string", "default": "hi" }] }
            }),
        );
        write_test_plugin(
            &root,
            "off",
            json!({
                "id": "p-off", "name": "禁用插件", "version": "1.0.0", "entry": "mock.dll"
            }),
        );
        set_plugin_enabled(&root, "p-off", false).unwrap();

        let calls = Arc::new(AtomicUsize::new(0));
        let st_on = Arc::new(Mutex::new(FakeStats::default()));
        let st_off = Arc::new(Mutex::new(FakeStats::default()));
        let host_on = shared_host_slot();
        let loader_calls = Arc::clone(&calls);
        let stats_on = Arc::clone(&st_on);
        let stats_off = Arc::clone(&st_off);
        let host_on_loader = host_on.clone();
        let loader: ModuleLoader = Arc::new(move |path| {
            loader_calls.fetch_add(1, Ordering::SeqCst);
            if path.to_string_lossy().contains("off") {
                Ok(Arc::new(FakeModule {
                    stats: stats_off.clone(),
                    saved_host: shared_host_slot(),
                    has_invoke: true,
                    has_start: true,
                    start_delay_ms: 0,
                    report_custom_status: false,
                }))
            } else {
                Ok(Arc::new(FakeModule {
                    stats: stats_on.clone(),
                    saved_host: host_on_loader.clone(),
                    has_invoke: true,
                    has_start: true,
                    start_delay_ms: 0,
                    report_custom_status: true,
                }))
            }
        });
        let rt = PluginRuntime::with_module_loader(root.clone(), tmp.path().join("data"), loader);
        let list = rt.scan();
        rt.reconcile(&list);

        wait_until(|| {
            let l = rt.scan();
            l.iter()
                .any(|p| p.manifest.id == "p-on" && p.running && !p.busy)
        });
        let l = rt.scan();
        let on = l.iter().find(|p| p.manifest.id == "p-on").unwrap();
        assert!(on.loaded && on.running);
        assert_eq!(
            on.status_message, "插件自定义后台状态",
            "start 内通过宿主回调设置的状态不应被覆盖"
        );
        assert!(
            on.manifest
                .contributes
                .commands
                .iter()
                .any(|c| c.id == "dyn-cmd"),
            "info() 补充命令贡献点"
        );
        let _ = l;
        let off_p = l.iter().find(|p| p.manifest.id == "p-off").unwrap();
        assert!(!off_p.loaded && !off_p.running && !off_p.enabled);
        assert_eq!(lock_unpoisoned(&st_off).starts, 0);
        assert_eq!(calls.load(Ordering::SeqCst), 1, "禁用插件绝不能加载 DLL");

        // 即使后续再次 reconcile，失败/运行中的插件不会重复 start
        rt.reconcile(&l);
        thread::sleep(Duration::from_millis(50));
        assert_eq!(lock_unpoisoned(&st_on).starts, 1);
        rt.shutdown();
        assert_eq!(lock_unpoisoned(&st_on).stops, 1);
    }

    #[test]
    fn toggle_runs_lifecycle_caches_module_and_executes_commands_with_config() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().join("plugins");
        write_test_plugin(
            &root,
            "demo",
            json!({
                "id": "demo", "name": "演示插件", "version": "1.0.0", "entry": "mock.dll",
                "contributes": {
                    "commands": [{ "id": "ping", "title": "测试 Ping" }],
                    "settings": [{ "key": "greeting", "type": "string", "default": "default-greet" }]
                }
            }),
        );
        set_plugin_enabled(&root, "demo", false).unwrap();

        let loader_calls = Arc::new(AtomicUsize::new(0));
        let stats = Arc::new(Mutex::new(FakeStats::default()));
        let loader_stats = stats.clone();
        let loader_calls_clone = loader_calls.clone();
        let loader: ModuleLoader = Arc::new(move |_p| {
            loader_calls_clone.fetch_add(1, Ordering::SeqCst);
            Ok(Arc::new(FakeModule {
                stats: loader_stats.clone(),
                saved_host: Arc::new(Mutex::new(None)),
                has_invoke: true,
                has_start: true,
                start_delay_ms: 0,
                report_custom_status: false,
            }))
        });
        let rt = PluginRuntime::with_module_loader(root.clone(), tmp.path().join("data"), loader);
        let p = rt.scan().pop().unwrap();
        assert!(!p.enabled);
        assert!(
            rt.invoke_command(&p, "ping", json!({})).is_err(),
            "禁用状态下禁止执行命令"
        );

        rt.set_plugin_enabled(&p, true).unwrap();
        assert!(rt.inner.root_dir.join(".states.json").is_file());
        wait_until(|| rt.scan()[0].running);
        assert!(rt.scan()[0].library_path.is_some());

        let p = rt.scan().pop().unwrap();
        rt.invoke_command(&p, "ping", json!({ "x": 1 })).unwrap();
        wait_until(|| rt.scan()[0].last_result.contains("handled:ping"));
        assert!(
            rt.scan()[0].last_result.contains("greeting=default-greet"),
            "命令请求中携带当前生效配置"
        );
        assert!(rt
            .drain_events()
            .iter()
            .any(|e| matches!(e, PluginEvent::Toast { kind, .. } if kind == "success")));

        // 宿主 KV 闭环（start 写入 -> invoke 通过宿主读回）
        rt.invoke_command(&p, "kv-read", json!({})).unwrap();
        wait_until(|| rt.scan()[0].last_result == "kv=1");

        // 设置修改持久化并触发 configure
        rt.set_config_value(&p, "greeting", json!("new-greet"))
            .unwrap();
        wait_until(|| lock_unpoisoned(&stats).configures == 1);
        rt.invoke_command(&p, "ping", json!({})).unwrap();
        wait_until(|| rt.scan()[0].last_result.contains("greeting=new-greet"));
        let saved_cfg = read_json_object_file(&rt.plugin_data_dir("demo").join("config.json"));
        assert_eq!(saved_cfg["greeting"], json!("new-greet"));

        // 停用 -> 重新启用复用同一已加载模块，不重复 init
        let p = rt.scan().pop().unwrap();
        rt.set_plugin_enabled(&p, false).unwrap();
        wait_until(|| {
            let cur = rt.scan().pop().unwrap();
            !cur.running && !cur.busy
        });
        assert_eq!(lock_unpoisoned(&stats).stops, 1);

        let p = rt.scan().pop().unwrap();
        assert!(!p.enabled);
        rt.set_plugin_enabled(&p, true).unwrap();
        wait_until(|| rt.scan()[0].running);
        let st = lock_unpoisoned(&stats);
        assert_eq!(st.starts, 2);
        assert_eq!(st.inits, 1, "模块常驻，重新启用复用 init 结果");
        drop(st);
        assert_eq!(loader_calls.load(Ordering::SeqCst), 1);
        rt.shutdown();
    }

    #[test]
    fn disable_while_slow_start_in_flight_never_leaves_plugin_running() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().join("plugins");
        write_test_plugin(&root, "slow", json!({ "id": "slow", "entry": "mock.dll" }));
        let stats = Arc::new(Mutex::new(FakeStats::default()));
        let st_clone = stats.clone();
        let loader: ModuleLoader = Arc::new(move |_p| {
            Ok(Arc::new(FakeModule {
                stats: st_clone.clone(),
                saved_host: Arc::new(Mutex::new(None)),
                has_invoke: true,
                has_start: true,
                start_delay_ms: 200,
                report_custom_status: false,
            }))
        });
        let rt = PluginRuntime::with_module_loader(root.clone(), tmp.path().join("data"), loader);
        let p = rt.scan().pop().unwrap();

        // 连续多次快速开关制造启停竞态，最终状态必须为停用
        rt.set_plugin_enabled(&p, true).unwrap();
        thread::sleep(Duration::from_millis(30));
        rt.set_plugin_enabled(&p, false).unwrap();
        rt.set_plugin_enabled(&p, true).unwrap();
        thread::sleep(Duration::from_millis(20));
        rt.set_plugin_enabled(&p, false).unwrap();

        wait_until(|| {
            let cur = rt.scan().pop().unwrap();
            !cur.running && !cur.busy
        });
        let st = lock_unpoisoned(&stats);
        assert_eq!(
            st.starts, st.stops,
            "每次成功 start 后都必须恰好一次补偿/正常 stop"
        );
        assert!(!rt.scan()[0].enabled);
        assert!(rt.set_plugin_enabled(&rt.scan()[0], false).is_ok());
    }

    #[test]
    fn host_permissions_storage_and_url_validation_work() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().join("plugins");
        write_test_plugin(
            &root,
            "restricted",
            json!({
                "id": "restricted", "entry": "mock.dll",
                "permissions": ["storage"]
            }),
        );
        let rt = PluginRuntime::new(root.clone(), tmp.path().join("data"));
        let mut list = rt.scan();
        rt.overlay(&mut list);
        // 直接测试宿主回调权限分派（不加载真实 DLL）
        {
            let entries = lock_unpoisoned(&rt.inner.entries);
            let e = entries.get("restricted").unwrap();
            let data_dir = rt.plugin_data_dir("restricted");
            let ctx = Box::new(HostCallbackContext {
                plugin_id: "restricted".into(),
                plugin_dir: e.plugin_dir.clone(),
                data_dir: data_dir.clone(),
                permissions: Arc::clone(&e.permissions),
                kv: Mutex::new(HashMap::new()),
                kv_path: data_dir.join("kv.json"),
                config: Arc::clone(&e.config),
                app_ctx: Arc::clone(&rt.inner.app_ctx),
                runtime: Arc::downgrade(&rt.inner),
                tx: rt.inner.tx.clone(),
                waker: Arc::clone(&rt.inner.waker),
            });
            let ctx_ptr = Box::into_raw(ctx) as *mut c_void;
            let call = |method: &str, params: Value| -> Value {
                let req = CString::new(json!({ "method": method, "params": params }).to_string())
                    .unwrap();
                unsafe {
                    let ret = host_call(ctx_ptr, req.as_ptr());
                    let s = CStr::from_ptr(ret).to_string_lossy().into_owned();
                    host_free(ret);
                    serde_json::from_str(&s).unwrap()
                }
            };

            assert_eq!(
                call("storage.set", json!({ "key": "a", "value": [1, 2] }))["ok"],
                true
            );
            assert_eq!(
                call("storage.get", json!({ "key": "a" }))["value"],
                json!([1, 2])
            );
            assert!(data_dir.join("kv.json").is_file());

            // 未声明 toast / status / open_url 权限均被拒绝
            assert_eq!(call("ui.toast", json!({ "title": "x" }))["ok"], false);
            assert_eq!(call("status.set", json!({ "message": "x" }))["ok"], false);
            assert_eq!(
                call("shell.open_url", json!({ "url": "https://example.com" }))["ok"],
                false
            );
            assert_eq!(call("unknown.method", json!({}))["ok"], false);

            unsafe {
                drop(Box::from_raw(ctx_ptr as *mut HostCallbackContext));
            }
        }
    }

    #[test]
    fn traversal_entry_and_invalid_dll_are_not_executed() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().join("plugins");
        write_test_plugin(
            &root,
            "evil",
            json!({ "id": "evil", "entry": "../outside.dll" }),
        );
        let outside = tmp.path().join("outside.dll");
        std::fs::write(&outside, b"MZ").unwrap();

        let rt = PluginRuntime::new(root.clone(), tmp.path().join("data"));
        let list = rt.scan();
        assert_eq!(list.len(), 1);
        assert!(list[0].library_path.is_none());
        assert!(rt.set_plugin_enabled(&list[0], true).is_err());
        assert!(!rt.scan()[0].enabled);
    }
}
