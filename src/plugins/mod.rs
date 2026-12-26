//! 原生 Rust 动态库插件系统。
//!
//! 原版的 C# 插件依赖 .NET 运行时与 WinUI XAML 控件树，无法在纯 Rust 进程中直接执行；
//! 本模块提供面向原生 Rust/C 动态库的安全加载、状态管理与命令调用接口，
//! 并兼容通过 `manifest.json` / `plugin.toml` 声明元数据以及数据交换格式（UIAF / UIIF / UIGF）。

use std::collections::HashMap;
use std::ffi::{CStr, CString};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use serde::{Deserialize, Serialize};

use crate::error::{AppError, AppResult};

pub fn default_plugins_dir() -> PathBuf {
    crate::storage::default_data_dir().join("plugins")
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct PluginManifest {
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
}

#[derive(Debug, Clone)]
pub struct PluginInfo {
    pub manifest: PluginManifest,
    pub dir: PathBuf,
    pub library_path: Option<PathBuf>,
    pub enabled: bool,
    pub loaded: bool,
    pub status_message: String,
}

fn parse_toml_manifest(content: &str) -> PluginManifest {
    let mut m = PluginManifest::default();
    for line in content.lines() {
        let line = line.trim();
        if line.starts_with('#') || line.starts_with('[') || line.is_empty() {
            continue;
        }
        let Some((k, v)) = line.split_once('=') else {
            continue;
        };
        let k = k.trim();
        let v = v.trim().trim_matches('"').trim_matches('\'');
        match k {
            "id" => m.id = v.to_string(),
            "name" => m.name = v.to_string(),
            "version" => m.version = v.to_string(),
            "author" => m.author = v.to_string(),
            "description" => m.description = v.to_string(),
            "entry" => m.entry = v.to_string(),
            _ => {}
        }
    }
    m
}

fn read_states(dir: &Path) -> HashMap<String, bool> {
    std::fs::read_to_string(dir.join(".states.json"))
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default()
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
            let mut manifest: Option<PluginManifest> = None;
            if let Ok(text) = std::fs::read_to_string(path.join("manifest.json")) {
                if let Ok(mut m) = serde_json::from_str::<PluginManifest>(&text) {
                    if m.id.is_empty() {
                        m.id = entry.file_name().to_string_lossy().into_owned();
                    }
                    if m.name.is_empty() {
                        m.name = m.id.clone();
                    }
                    manifest = Some(m);
                }
            } else if let Ok(text) = std::fs::read_to_string(path.join("plugin.toml")) {
                let mut m = parse_toml_manifest(&text);
                if m.id.is_empty() {
                    m.id = entry.file_name().to_string_lossy().into_owned();
                }
                if m.name.is_empty() {
                    m.name = m.id.clone();
                }
                manifest = Some(m);
            }

            // 若无有效 manifest（不存在、JSON 损坏或缺字段解析失败），回退扫描目录中的 .dll 作为入口
            if manifest.is_none() {
                if let Ok(files) = std::fs::read_dir(&path) {
                    for f in files.flatten() {
                        if f.path()
                            .extension()
                            .is_some_and(|e| e.eq_ignore_ascii_case("dll"))
                        {
                            let name = f
                                .path()
                                .file_stem()
                                .map(|s| s.to_string_lossy().into_owned())
                                .unwrap_or_default();
                            manifest = Some(PluginManifest {
                                id: name.clone(),
                                name: name.clone(),
                                version: "0.0.0".into(),
                                entry: f.file_name().to_string_lossy().into_owned(),
                                ..PluginManifest::default()
                            });
                            break;
                        }
                    }
                }
            }

            if let Some(m) = manifest {
                let enabled = states.get(&m.id).copied().unwrap_or(true);
                let lib_path = if m.entry.is_empty() {
                    path.join(format!("{}.dll", m.id))
                } else {
                    path.join(&m.entry)
                };
                let exists = lib_path.is_file();
                out.push(PluginInfo {
                    manifest: m,
                    dir: path.clone(),
                    library_path: if exists { Some(lib_path) } else { None },
                    enabled,
                    loaded: false,
                    status_message: if exists {
                        if enabled {
                            "就绪（可加载）".into()
                        } else {
                            "已禁用".into()
                        }
                    } else {
                        "未找到入口动态库 .dll".into()
                    },
                });
            }
        } else if path
            .extension()
            .is_some_and(|e| e.eq_ignore_ascii_case("dll"))
        {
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
                dir: path
                    .parent()
                    .map(|p| p.to_path_buf())
                    .unwrap_or_else(|| dir.to_path_buf()),
                library_path: Some(path),
                enabled,
                loaded: false,
                status_message: if enabled {
                    "单文件插件（可加载）".into()
                } else {
                    "已禁用".into()
                },
            });
        }
    }
    out.sort_by(|a, b| a.manifest.name.cmp(&b.manifest.name));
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

#[cfg(windows)]
extern "system" {
    #[link_name = "LoadLibraryW"]
    fn LoadLibraryW(lib_file_name: *const u16) -> *mut std::ffi::c_void;
    #[link_name = "GetProcAddress"]
    fn GetProcAddress(
        h_module: *mut std::ffi::c_void,
        lp_proc_name: *const u8,
    ) -> *mut std::ffi::c_void;
    #[link_name = "FreeLibrary"]
    fn FreeLibrary(h_lib_module: *mut std::ffi::c_void) -> i32;
    #[link_name = "GetLastError"]
    fn GetLastError() -> u32;
}

pub struct LoadedPlugin {
    handle: *mut std::ffi::c_void,
    path: PathBuf,
    sync_lock: Mutex<()>,
}

unsafe impl Send for LoadedPlugin {}
unsafe impl Sync for LoadedPlugin {}

#[cfg(windows)]
pub fn load_plugin(path: &Path) -> AppResult<LoadedPlugin> {
    if !path.is_file() {
        return Err(AppError::InvalidInput(format!(
            "插件动态库不存在：{}",
            path.display()
        )));
    }
    let wide: Vec<u16> = path
        .as_os_str()
        .to_string_lossy()
        .encode_utf16()
        .chain(std::iter::once(0))
        .collect();
    unsafe {
        let handle = LoadLibraryW(wide.as_ptr());
        if handle.is_null() {
            return Err(AppError::InvalidInput(format!(
                "LoadLibraryW 失败（err={}）：请确认这是 x64 原生动态库而非 .NET 程序集",
                GetLastError()
            )));
        }
        Ok(LoadedPlugin {
            handle,
            path: path.to_path_buf(),
            sync_lock: Mutex::new(()),
        })
    }
}

#[cfg(not(windows))]
pub fn load_plugin(path: &Path) -> AppResult<LoadedPlugin> {
    Err(AppError::InvalidInput(format!(
        "当前平台不支持 Windows 动态库加载：{}",
        path.display()
    )))
}

impl LoadedPlugin {
    pub fn library_path(&self) -> &Path {
        &self.path
    }

    #[cfg(windows)]
    fn symbol(&self, name: &str) -> *mut std::ffi::c_void {
        unsafe {
            let mut bytes = name.as_bytes().to_vec();
            bytes.push(0);
            GetProcAddress(self.handle, bytes.as_ptr())
        }
    }

    pub fn has_symbol(&self, name: &str) -> bool {
        #[cfg(windows)]
        {
            !self.symbol(name).is_null()
        }
        #[cfg(not(windows))]
        {
            let _ = name;
            false
        }
    }

    pub fn info(&self) -> AppResult<String> {
        let _guard = self
            .sync_lock
            .lock()
            .map_err(|_| AppError::InvalidInput("插件锁中毒".into()))?;
        #[cfg(windows)]
        unsafe {
            let sym = self.symbol("snap_ana_plugin_info");
            if sym.is_null() {
                return Ok(format!(
                    "{{\"path\":\"{}\",\"note\":\"未导出 snap_ana_plugin_info\"}}",
                    self.path.display()
                ));
            }
            let f: unsafe extern "C" fn() -> *const std::ffi::c_char = std::mem::transmute(sym);
            let ptr = f();
            if ptr.is_null() {
                return Err(AppError::InvalidInput(
                    "snap_ana_plugin_info 返回 NULL".into(),
                ));
            }
            Ok(CStr::from_ptr(ptr).to_string_lossy().into_owned())
        }
        #[cfg(not(windows))]
        {
            Ok("{}".into())
        }
    }

    pub fn invoke(&self, request_json: &str) -> AppResult<String> {
        let _guard = self
            .sync_lock
            .lock()
            .map_err(|_| AppError::InvalidInput("插件锁中毒".into()))?;
        #[cfg(windows)]
        unsafe {
            let sym = self.symbol("snap_ana_plugin_invoke");
            if sym.is_null() {
                return Err(AppError::InvalidInput(
                    "插件未导出 snap_ana_plugin_invoke 接口".into(),
                ));
            }
            let f: unsafe extern "C" fn(*const std::ffi::c_char) -> *mut std::ffi::c_char =
                std::mem::transmute(sym);
            let c_req = CString::new(request_json)
                .map_err(|e| AppError::InvalidInput(format!("请求字符串包含 NUL: {e}")))?;
            let ret = f(c_req.as_ptr());
            if ret.is_null() {
                return Err(AppError::InvalidInput("插件返回 NULL".into()));
            }
            let s = CStr::from_ptr(ret).to_string_lossy().into_owned();
            let free_sym = self.symbol("snap_ana_plugin_free");
            if !free_sym.is_null() {
                let free_fn: unsafe extern "C" fn(*mut std::ffi::c_char) =
                    std::mem::transmute(free_sym);
                free_fn(ret);
            }
            Ok(s)
        }
        #[cfg(not(windows))]
        {
            let _ = request_json;
            Err(AppError::InvalidInput("仅 Windows 支持".into()))
        }
    }
}

impl Drop for LoadedPlugin {
    fn drop(&mut self) {
        #[cfg(windows)]
        unsafe {
            if !self.handle.is_null() {
                FreeLibrary(self.handle);
            }
        }
    }
}

pub fn plugin_abi_help_text() -> &'static str {
    "原生 Rust 插件使用标准 C ABI 导出函数（x64 Windows DLL）：\n\
     1. snap_ana_plugin_info() -> *const c_char ：可选，返回静态 UTF-8 JSON 描述插件元数据；\n\
     2. snap_ana_plugin_invoke(req: *const c_char) -> *mut c_char ：必选，接收 UTF-8 JSON 请求，返回堆分配的 UTF-8 JSON 响应；\n\
     3. snap_ana_plugin_free(ptr: *mut c_char) ：强烈建议导出（如 Rust 插件用 CString::into_raw / from_raw 成对实现），宿主在读取完响应后调用它释放内存；若不导出，宿主保守不释放以避免跨运行库堆冲突。\n\n\
     为什么原版 C# 插件不能直接加载：原版插件依赖 .NET CLR、WinUI XAML 控件实例与 WinRT 投影对象，而本程序是零 .NET 依赖的原生 Rust 进程。若需与原版插件生态交换数据（如 Paimon / uigf 工具），请使用成就 UIAF、背包 UIIF、祈愿 UIGF 标准 JSON 互导。"
}

/// 把用户选择的插件文件夹复制到插件目录（原版「安装插件」的操作逻辑），返回安装后的插件名。
pub fn install_plugin_dir(src: &Path, root: &Path) -> AppResult<String> {
    if !src.is_dir() {
        return Err(AppError::InvalidInput("请选择插件文件夹".into()));
    }
    let name = src
        .file_name()
        .map(|s| s.to_string_lossy().into_owned())
        .filter(|s| !s.is_empty())
        .ok_or_else(|| AppError::InvalidInput("无法识别插件文件夹名称".into()))?;
    let dest = root.join(&name);
    if dest.exists() {
        return Err(AppError::InvalidInput(format!("插件「{name}」已经安装")));
    }
    fn copy_dir(from: &Path, to: &Path) -> std::io::Result<()> {
        std::fs::create_dir_all(to)?;
        for entry in std::fs::read_dir(from)? {
            let entry = entry?;
            let path = entry.path();
            let target = to.join(entry.file_name());
            if path.is_dir() {
                copy_dir(&path, &target)?;
            } else {
                std::fs::copy(&path, &target)?;
            }
        }
        Ok(())
    }
    std::fs::create_dir_all(root)?;
    copy_dir(src, &dest)?;
    Ok(name)
}
