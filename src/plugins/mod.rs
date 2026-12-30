//! Snap.Ana 原生动态库插件系统。
//!
//! 插件以 x64 动态库运行在 Snap.Ana 主程序进程内（非游戏进程），通过稳定的 C ABI 与 JSON 报文交互。
//! - 元数据与扩展点：`manifest.json`（完整 `contributes`）/ `plugin.toml` / 单文件 `.dll` 回退
//! - 生命周期：`init` → `start` / `stop`（可多次启停）+ 运行期 `configure`
//! - 命令调用：`invoke` JSON 请求响应 + 宿主回调函数表（Toast、状态、日志、KV 存储、上下文等）
//! - 运行时管理：见 [`runtime::PluginRuntime`]，负责自动启动、启停切换、后台命令与事件通知

pub mod runtime;

pub use runtime::{PluginEvent, PluginRuntime};

use std::collections::HashMap;
use std::ffi::{CStr, CString};
use std::mem::ManuallyDrop;
use std::path::{Component, Path, PathBuf};
use std::sync::Mutex;

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::error::{AppError, AppResult};

pub use snap_ana_plugin_sdk::{SnapAnaHostApi, PLUGIN_API_VERSION};

/// 未显式声明 `permissions` 的插件默认可用的宿主能力。
pub const DEFAULT_PERMISSIONS: &[&str] = &["context", "storage", "toast", "status", "log"];

/// 所有受支持的宿主接口权限名。
pub const KNOWN_PERMISSIONS: &[&str] =
    &["context", "storage", "toast", "status", "log", "open_url"];

pub fn default_plugins_dir() -> PathBuf {
    crate::storage::default_data_dir().join("plugins")
}

/// 命令贡献点：用户可在插件卡片上点击按钮触发，对应 `invoke` 的 `type == "command"` 请求。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PluginCommand {
    pub id: String,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub description: String,
}

/// 声明式设置字段：宿主自动生成设置控件并持久化到插件独立 `config.json`。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PluginSetting {
    pub key: String,
    #[serde(default)]
    pub label: String,
    /// 支持 `string` / `boolean` / `number` / `select`。
    #[serde(default = "default_setting_kind", rename = "type")]
    pub kind: String,
    #[serde(default, rename = "default")]
    pub default_value: Option<Value>,
    #[serde(default)]
    pub options: Vec<String>,
    #[serde(default)]
    pub description: String,
}

fn default_setting_kind() -> String {
    "string".into()
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct PluginContributes {
    #[serde(default)]
    pub commands: Vec<PluginCommand>,
    #[serde(default)]
    pub settings: Vec<PluginSetting>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct PluginManifest {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub version: String,
    #[serde(default)]
    pub author: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub entry: String,
    /// 宿主接口权限声明；不填则使用默认基础权限，显式给空数组则全部禁用。
    #[serde(default)]
    pub permissions: Option<Vec<String>>,
    #[serde(default)]
    pub contributes: PluginContributes,
}

impl PluginManifest {
    pub fn effective_permissions(&self) -> Vec<String> {
        match &self.permissions {
            Some(list) => list.clone(),
            None => DEFAULT_PERMISSIONS.iter().map(|s| s.to_string()).collect(),
        }
    }
}

#[derive(Debug, Clone)]
pub struct PluginInfo {
    pub manifest: PluginManifest,
    pub dir: PathBuf,
    pub library_path: Option<PathBuf>,
    pub enabled: bool,
    pub loaded: bool,
    pub running: bool,
    pub busy: bool,
    pub status_message: String,
    pub last_error: String,
    pub last_result: String,
    pub recent_logs: Vec<String>,
    /// 是否来自显式 manifest.json / plugin.toml（false 表示从 .dll 自动推断）。
    pub has_manifest: bool,
}

fn parse_manifest_value(value: &str) -> Option<Value> {
    serde_json::from_str(value).ok()
}

/// 兼容扁平 `key = value` 的 TOML 元数据文件。
/// 数组与内联对象同时接受 JSON 字面量写法（例如 `permissions = ["toast"]`）。
fn parse_toml_manifest(content: &str) -> PluginManifest {
    let mut m = PluginManifest::default();
    let mut permissions: Option<Vec<String>> = None;
    let mut contributes = PluginContributes::default();
    for line in content.lines() {
        let line = line.trim();
        if line.starts_with('#') || line.starts_with('[') || line.is_empty() {
            continue;
        }
        let Some((k, raw_v)) = line.split_once('=') else {
            continue;
        };
        let k = k.trim();
        let v = raw_v.trim();
        let unquoted = || v.trim_matches('"').trim_matches('\'').to_string();
        match k {
            "id" => m.id = unquoted(),
            "name" => m.name = unquoted(),
            "version" => m.version = unquoted(),
            "author" => m.author = unquoted(),
            "description" => m.description = unquoted(),
            "entry" => m.entry = unquoted(),
            "permissions" => {
                if let Some(Value::Array(arr)) = parse_manifest_value(v) {
                    permissions = Some(
                        arr.into_iter()
                            .filter_map(|x| x.as_str().map(str::to_string))
                            .collect(),
                    );
                } else {
                    let inner = v.trim_matches('[').trim_matches(']');
                    permissions = Some(
                        inner
                            .split(',')
                            .map(|s| s.trim().trim_matches('"').trim_matches('\'').to_string())
                            .filter(|s| !s.is_empty())
                            .collect(),
                    );
                }
            }
            "contributes" => {
                if let Some(Value::Object(obj)) = parse_manifest_value(v) {
                    contributes = serde_json::from_value(Value::Object(obj)).unwrap_or_default();
                }
            }
            _ => {}
        }
    }
    m.permissions = permissions;
    m.contributes = contributes;
    m
}

fn read_states(dir: &Path) -> HashMap<String, bool> {
    std::fs::read_to_string(dir.join(".states.json"))
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default()
}

fn is_library_file(path: &Path) -> bool {
    path.extension().is_some_and(|ext| {
        #[cfg(windows)]
        {
            ext.eq_ignore_ascii_case("dll")
        }
        #[cfg(not(windows))]
        {
            ext.eq_ignore_ascii_case("dll") || ext.eq_ignore_ascii_case("so")
        }
    })
}

/// 校验并解析入口库路径：拒绝绝对路径与 `..` 逃逸出插件目录。
pub fn resolve_library_path(dir: &Path, manifest: &PluginManifest) -> Result<PathBuf, String> {
    if !manifest.entry.trim().is_empty() {
        let rel = Path::new(&manifest.entry);
        if rel.is_absolute()
            || rel
                .components()
                .any(|c| !matches!(c, Component::Normal(_) | Component::CurDir))
        {
            return Err("entry 必须是插件目录内的相对路径（不允许绝对路径或 ..）".into());
        }
        return Ok(dir.join(rel));
    }

    let direct = dir.join(format!("{}.dll", manifest.id));
    if direct.is_file() || cfg!(windows) {
        return Ok(direct);
    }
    #[cfg(not(windows))]
    {
        let so_plain = dir.join(format!("{}.so", manifest.id));
        if so_plain.is_file() {
            return Ok(so_plain);
        }
        Ok(dir.join(format!("lib{}.so", manifest.id)))
    }
    #[cfg(windows)]
    {
        unreachable!()
    }
}

fn make_plugin_info(
    dir: PathBuf,
    manifest: PluginManifest,
    states: &HashMap<String, bool>,
    has_manifest: bool,
) -> PluginInfo {
    let enabled = states.get(&manifest.id).copied().unwrap_or(true);
    let resolved = resolve_library_path(&dir, &manifest);
    let (library_path, base_message) = match resolved {
        Ok(p) if p.is_file() => (
            Some(p),
            if !has_manifest {
                if enabled {
                    "单文件插件（可加载）".to_string()
                } else {
                    "已停用".to_string()
                }
            } else if enabled {
                "待启动".to_string()
            } else {
                "已停用".to_string()
            },
        ),
        Ok(_) => (None, "未找到入口动态库".to_string()),
        Err(e) => (None, e),
    };
    PluginInfo {
        manifest,
        dir,
        library_path,
        enabled,
        loaded: false,
        running: false,
        busy: false,
        status_message: base_message,
        last_error: String::new(),
        last_result: String::new(),
        recent_logs: Vec::new(),
        has_manifest,
    }
}

pub fn scan_plugins(dir: &Path) -> Vec<PluginInfo> {
    let states = read_states(dir);
    let mut out = Vec::new();
    let Ok(entries) = std::fs::read_dir(dir) else {
        return out;
    };

    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            let manifest = std::fs::read_to_string(path.join("manifest.json"))
                .ok()
                .and_then(|text| serde_json::from_str::<PluginManifest>(&text).ok())
                .map(|mut m| {
                    if m.id.is_empty() {
                        m.id = entry.file_name().to_string_lossy().into_owned();
                    }
                    if m.name.is_empty() {
                        m.name = m.id.clone();
                    }
                    (m, true)
                })
                .or_else(|| {
                    std::fs::read_to_string(path.join("plugin.toml"))
                        .ok()
                        .map(|text| {
                            let mut m = parse_toml_manifest(&text);
                            if m.id.is_empty() {
                                m.id = entry.file_name().to_string_lossy().into_owned();
                            }
                            if m.name.is_empty() {
                                m.name = m.id.clone();
                            }
                            (m, true)
                        })
                })
                .or_else(|| {
                    // 无有效 manifest 时回退扫描目录内第一个动态库
                    std::fs::read_dir(&path).ok().and_then(|files| {
                        files
                            .flatten()
                            .map(|f| f.path())
                            .find(|p| p.is_file() && is_library_file(p))
                            .map(|dll| {
                                let name = dll
                                    .file_stem()
                                    .map(|s| s.to_string_lossy().into_owned())
                                    .unwrap_or_default();
                                (
                                    PluginManifest {
                                        id: name.clone(),
                                        name: name.clone(),
                                        version: "0.0.0".into(),
                                        entry: dll
                                            .file_name()
                                            .map(|s| s.to_string_lossy().into_owned())
                                            .unwrap_or_default(),
                                        ..PluginManifest::default()
                                    },
                                    false,
                                )
                            })
                    })
                });

            if let Some((m, has_manifest)) = manifest {
                out.push(make_plugin_info(path, m, &states, has_manifest));
            }
        } else if is_library_file(&path) {
            let id = path
                .file_stem()
                .map(|s| s.to_string_lossy().into_owned())
                .unwrap_or_default();
            let enabled = states.get(&id).copied().unwrap_or(true);
            out.push(PluginInfo {
                manifest: PluginManifest {
                    id: id.clone(),
                    name: id,
                    version: "0.0.0".into(),
                    entry: path
                        .file_name()
                        .map(|s| s.to_string_lossy().into_owned())
                        .unwrap_or_default(),
                    ..PluginManifest::default()
                },
                dir: dir.to_path_buf(),
                library_path: Some(path),
                enabled,
                loaded: false,
                running: false,
                busy: false,
                status_message: if enabled {
                    "单文件插件（可加载）"
                } else {
                    "已停用"
                }
                .into(),
                last_error: String::new(),
                last_result: String::new(),
                recent_logs: Vec::new(),
                has_manifest: false,
            });
        }
    }
    out.sort_by(|a, b| {
        a.manifest
            .name
            .cmp(&b.manifest.name)
            .then(a.dir.cmp(&b.dir))
    });
    out
}

pub fn set_plugin_enabled(root_dir: &Path, id: &str, enabled: bool) -> AppResult<()> {
    std::fs::create_dir_all(root_dir)?;
    let mut states = read_states(root_dir);
    states.insert(id.to_string(), enabled);
    let text = serde_json::to_string_pretty(&states)?;
    std::fs::write(root_dir.join(".states.json"), text)?;
    Ok(())
}

// ============================================================================
// 原生动态库加载与 C ABI 封装
// ============================================================================

type InfoFn = unsafe extern "C" fn() -> *const std::ffi::c_char;
type InitFn = unsafe extern "C" fn(*const SnapAnaHostApi, *const std::ffi::c_char) -> i32;
type ConfigFn = unsafe extern "C" fn(*const std::ffi::c_char) -> i32;
type StopFn = unsafe extern "C" fn() -> i32;
type InvokeFn = unsafe extern "C" fn(*const std::ffi::c_char) -> *mut std::ffi::c_char;
type FreeFn = unsafe extern "C" fn(*mut std::ffi::c_char);

pub struct LoadedPlugin {
    // 常驻加载：插件后台线程与宿主回调指针在模块停用后仍可能活动，进程退出前不 FreeLibrary/dlclose。
    library: ManuallyDrop<libloading::Library>,
    path: PathBuf,
    sync_lock: Mutex<()>,
}

impl LoadedPlugin {
    pub fn library_path(&self) -> &Path {
        &self.path
    }

    fn lock(&self) -> AppResult<std::sync::MutexGuard<'_, ()>> {
        self.sync_lock
            .lock()
            .map_err(|_| AppError::InvalidInput("插件调用锁中毒".into()))
    }

    unsafe fn function<T: Copy>(&self, name: &str) -> AppResult<T> {
        let mut bytes = name.as_bytes().to_vec();
        bytes.push(0);
        // SAFETY: 符号地址按调用方指定的 C ABI 函数签名使用，符号不存在时返回错误。
        let sym = unsafe {
            self.library.get::<T>(&bytes).map_err(|e| {
                AppError::InvalidInput(format!("导出函数 {name} 不存在或无法解析：{e}"))
            })?
        };
        Ok(*sym)
    }
}

/// 加载原生动态库。Windows 下使用 `LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR`，支持插件目录私有依赖 DLL。
pub fn load_plugin(path: &Path) -> AppResult<LoadedPlugin> {
    if !path.is_file() {
        return Err(AppError::InvalidInput(format!(
            "插件动态库不存在：{}",
            path.display()
        )));
    }
    let lib = unsafe {
        #[cfg(windows)]
        {
            use libloading::os::windows::Library as WinLibrary;
            WinLibrary::load_with_flags(
                path,
                libloading::os::windows::LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR
                    | libloading::os::windows::LOAD_LIBRARY_SEARCH_DEFAULT_DIRS,
            )
            .map(libloading::Library::from)
        }
        #[cfg(not(windows))]
        {
            libloading::Library::new(path)
        }
    }
    .map_err(|e| {
        AppError::InvalidInput(format!(
            "加载插件动态库失败（请确认架构匹配且非托管 .NET 程序集）：{e}"
        ))
    })?;
    Ok(LoadedPlugin {
        library: ManuallyDrop::new(lib),
        path: path.to_path_buf(),
        sync_lock: Mutex::new(()),
    })
}

impl LoadedPlugin {
    pub fn has_symbol(&self, name: &str) -> bool {
        let mut bytes = name.as_bytes().to_vec();
        bytes.push(0);
        unsafe {
            self.library
                .get::<*const std::ffi::c_void>(&bytes)
                .map(|s| !(*s).is_null())
                .unwrap_or(false)
        }
    }

    pub fn info(&self) -> AppResult<String> {
        let _guard = self.lock()?;
        if !self.has_symbol("snap_ana_plugin_info") {
            return Ok(json!({
                "path": self.path.display().to_string(),
                "note": "未导出 snap_ana_plugin_info"
            })
            .to_string());
        }
        unsafe {
            let f: InfoFn = self.function("snap_ana_plugin_info")?;
            let ptr = f();
            if ptr.is_null() {
                return Err(AppError::InvalidInput(
                    "snap_ana_plugin_info 返回 NULL".into(),
                ));
            }
            Ok(CStr::from_ptr(ptr).to_string_lossy().into_owned())
        }
    }

    /// 初始化宿主函数表（可选导出；未导出时返回 0）。
    ///
    /// # Safety
    /// `host_api` 指针及其指向的回调上下文在插件调用期间必须有效。
    pub unsafe fn init(
        &self,
        host_api: *const SnapAnaHostApi,
        context_json: &str,
    ) -> AppResult<i32> {
        let _guard = self.lock()?;
        if !self.has_symbol("snap_ana_plugin_init") {
            return Ok(0);
        }
        let c_ctx = CString::new(context_json)
            .map_err(|e| AppError::InvalidInput(format!("上下文包含 NUL: {e}")))?;
        unsafe {
            let f: InitFn = self.function("snap_ana_plugin_init")?;
            Ok(f(host_api, c_ctx.as_ptr()))
        }
    }

    /// 启动插件后台逻辑（可选导出；未导出时返回 0）。
    pub fn start(&self, config_json: &str) -> AppResult<i32> {
        let _guard = self.lock()?;
        if !self.has_symbol("snap_ana_plugin_start") {
            return Ok(0);
        }
        let c_cfg = CString::new(config_json)
            .map_err(|e| AppError::InvalidInput(format!("配置包含 NUL: {e}")))?;
        unsafe {
            let f: ConfigFn = self.function("snap_ana_plugin_start")?;
            Ok(f(c_cfg.as_ptr()))
        }
    }

    /// 停止插件后台逻辑（可选导出；未导出时返回 0）。
    pub fn stop(&self) -> AppResult<i32> {
        let _guard = self.lock()?;
        if !self.has_symbol("snap_ana_plugin_stop") {
            return Ok(0);
        }
        unsafe {
            let f: StopFn = self.function("snap_ana_plugin_stop")?;
            Ok(f())
        }
    }

    /// 运行期配置变更通知（可选导出；未导出时返回 0）。
    pub fn configure(&self, config_json: &str) -> AppResult<i32> {
        let _guard = self.lock()?;
        if !self.has_symbol("snap_ana_plugin_configure") {
            return Ok(0);
        }
        let c_cfg = CString::new(config_json)
            .map_err(|e| AppError::InvalidInput(format!("配置包含 NUL: {e}")))?;
        unsafe {
            let f: ConfigFn = self.function("snap_ana_plugin_configure")?;
            Ok(f(c_cfg.as_ptr()))
        }
    }

    pub fn invoke(&self, request_json: &str) -> AppResult<String> {
        let _guard = self.lock()?;
        if !self.has_symbol("snap_ana_plugin_invoke") {
            return Err(AppError::InvalidInput(
                "插件未导出 snap_ana_plugin_invoke 接口".into(),
            ));
        }
        unsafe {
            let f: InvokeFn = self.function("snap_ana_plugin_invoke")?;
            let c_req = CString::new(request_json)
                .map_err(|e| AppError::InvalidInput(format!("请求字符串包含 NUL: {e}")))?;
            let ret = f(c_req.as_ptr());
            if ret.is_null() {
                return Err(AppError::InvalidInput("插件返回 NULL".into()));
            }
            let s = CStr::from_ptr(ret).to_string_lossy().into_owned();
            if self.has_symbol("snap_ana_plugin_free") {
                let free_fn: FreeFn = self.function("snap_ana_plugin_free")?;
                free_fn(ret);
            }
            Ok(s)
        }
    }
}

pub fn plugin_abi_help_text() -> &'static str {
    "Snap.Ana 原生插件（进程内 x64 DLL）接口速览：\n\
     1. 导出要求：snap_ana_plugin_start 与 snap_ana_plugin_invoke 至少导出其一；\n\
     2. 生命周期（可选）：init(host_api, context_json) 首次加载调一次；start(config_json) 启用时调用；stop() 停用时调用；configure(config_json) 配置变更时调用；\n\
     3. 元数据（可选）：info() -> *const c_char，返回静态 JSON（可含 contributes.commands / settings）；\n\
     4. 命令与调用：invoke(req) -> *mut c_char，接收 UTF-8 JSON，返回 JSON；free(ptr) 释放 invoke 返回值；\n\
     5. 宿主能力：通过 init 传入的 SnapAnaHostApi.call 调用 app.get_context / storage.get / storage.set / ui.toast / status.set / log.write / shell.open_url；\n\
     6. 模块常驻：DLL 加载后不卸载；stop 必须停止自身后台线程并支持再次 start。\n\
     完整说明见 docs/PLUGIN_DEVELOPMENT.md，Rust 开发可用 snap-ana-plugin-sdk crate。"
}

/// 把用户选择的插件文件夹复制到插件目录，返回安装后的插件名。
pub fn install_plugin_dir(src: &Path, root: &Path) -> AppResult<String> {
    if !src.is_dir() {
        return Err(AppError::InvalidInput("请选择插件文件夹".into()));
    }
    let name = src
        .file_name()
        .map(|s| s.to_string_lossy().into_owned())
        .filter(|s| !s.is_empty())
        .ok_or_else(|| AppError::InvalidInput("无法识别插件文件夹名称".into()))?;
    if name.starts_with('.') || name == ".." {
        return Err(AppError::InvalidInput("插件文件夹名称不合法".into()));
    }
    let dest = root.join(&name);
    if dest.exists() {
        return Err(AppError::InvalidInput(format!(
            "插件「{name}」已经安装（如需覆盖请先手动移除旧目录）"
        )));
    }
    fn copy_dir(from: &Path, to: &Path) -> std::io::Result<()> {
        std::fs::create_dir_all(to)?;
        for entry in std::fs::read_dir(from)? {
            let entry = entry?;
            // 不跟随符号链接/目录联接，避免递归越界或死循环
            let file_type = entry.file_type()?;
            if file_type.is_symlink() {
                continue;
            }
            let path = entry.path();
            let target = to.join(entry.file_name());
            if file_type.is_dir() {
                copy_dir(&path, &target)?;
            } else if file_type.is_file() {
                std::fs::copy(&path, &target)?;
            }
        }
        Ok(())
    }
    std::fs::create_dir_all(root)?;
    if let Err(e) = copy_dir(src, &dest) {
        let _ = std::fs::remove_dir_all(&dest);
        return Err(e.into());
    }
    Ok(name)
}
