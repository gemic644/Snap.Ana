//! Snap.Ana 原生插件开发 SDK。
//!
//! 插件作者实现 [`Plugin`] trait 并在 `lib.rs` 根模块调用 [`export_plugin!`]，
//! 即可获得完整的 C ABI 导出、JSON 编解码、panic 隔离与 [`HostClient`] 宿主接口封装。
//! 底层 ABI 同时提供纯 C 头文件 `sdk/c/snap_ana_plugin.h`。

use std::ffi::{CStr, CString};
use std::os::raw::{c_char, c_void};

use serde_json::{json, Value};

pub use serde_json;

/// 宿主接口 ABI 版本。
pub const PLUGIN_API_VERSION: u32 = 1;

/// 宿主传给插件的 C 函数表。
///
/// 该结构体及其 `host_context` 在宿主进程生命周期内保持有效；插件不得释放它们。
#[repr(C)]
#[derive(Clone, Copy)]
pub struct SnapAnaHostApi {
    pub abi_version: u32,
    pub host_context: *mut c_void,
    pub call:
        unsafe extern "C" fn(host_context: *mut c_void, request_json: *const c_char) -> *mut c_char,
    pub free_string: unsafe extern "C" fn(ptr: *mut c_char),
}

/// 封装宿主回调函数的客户端，可在插件的后台线程中克隆使用。
///
/// 同步回调只执行宿主侧查询/投递（配置、KV 存储、通知、状态、日志、打开链接），
/// 不会同步重入插件自身导出函数，因此插件内部持有状态锁时也可安全调用。
pub struct HostClient {
    api: SnapAnaHostApi,
}

// 安全性：宿主保证 `call` 与 `free_string` 可从任意线程并发调用，且 host_context 常驻有效。
unsafe impl Send for HostClient {}
unsafe impl Sync for HostClient {}

impl Copy for HostClient {}

impl Clone for HostClient {
    fn clone(&self) -> Self {
        *self
    }
}

impl HostClient {
    /// # Safety
    /// `api` 必须来自宿主 `snap_ana_plugin_init` 回调参数，且 `abi_version` 匹配。
    pub unsafe fn from_api(api: SnapAnaHostApi) -> Result<Self, String> {
        if api.abi_version != PLUGIN_API_VERSION {
            return Err(format!(
                "宿主插件 ABI 版本不兼容：期望 {PLUGIN_API_VERSION}，实际 {}",
                api.abi_version
            ));
        }
        Ok(Self { api })
    }

    /// 调用宿主方法并解析 JSON 响应。响应 `{"ok":false,"error":...}` 会转换为 `Err`。
    pub fn call(&self, method: &str, params: Value) -> Result<Value, String> {
        let req = json!({ "method": method, "params": params }).to_string();
        let c_req = CString::new(req).map_err(|e| format!("请求包含 NUL 字节: {e}"))?;
        // SAFETY: 按 ABI 契约传入有效上下文与 NUL 结尾字符串；返回值在复制后立即交给宿主释放。
        unsafe {
            let ret = (self.api.call)(self.api.host_context, c_req.as_ptr());
            if ret.is_null() {
                return Err("宿主回调返回 NULL".into());
            }
            let text = CStr::from_ptr(ret).to_string_lossy().into_owned();
            (self.api.free_string)(ret);
            let value: Value = serde_json::from_str(&text)
                .map_err(|e| format!("宿主响应不是有效 JSON: {e}（原文: {text}）"))?;
            if value.get("ok").and_then(Value::as_bool) == Some(false) {
                let err = value
                    .get("error")
                    .and_then(Value::as_str)
                    .unwrap_or("宿主接口调用失败")
                    .to_string();
                return Err(err);
            }
            Ok(value)
        }
    }

    /// 读取宿主与应用上下文（含当前生效的插件 `config`、`offline_mode`、`game_running`、`uid` 等）。
    pub fn context(&self) -> Result<Value, String> {
        self.call("app.get_context", json!({}))
    }

    /// 读取当前插件配置对象。
    pub fn config(&self) -> Result<Value, String> {
        Ok(self
            .context()?
            .get("config")
            .cloned()
            .unwrap_or_else(|| json!({})))
    }

    /// 弹出右下角 Toast 通知。`kind` 支持 `info` / `success` / `warning` / `error`。
    pub fn toast(&self, title: &str, description: &str, kind: &str) -> Result<(), String> {
        self.call(
            "ui.toast",
            json!({ "title": title, "description": description, "kind": kind }),
        )
        .map(|_| ())
    }

    /// 更新插件卡片上的状态说明文字。
    pub fn set_status(&self, message: &str) -> Result<(), String> {
        self.call("status.set", json!({ "message": message }))
            .map(|_| ())
    }

    /// 写日志（`info` / `warn` / `error`），同时记录到应用日志与插件页最近日志。
    pub fn log(&self, level: &str, message: &str) -> Result<(), String> {
        self.call("log.write", json!({ "level": level, "message": message }))
            .map(|_| ())
    }

    /// 读取插件私有 KV 存储（不存在时返回 `Value::Null`）。
    pub fn storage_get(&self, key: &str) -> Result<Value, String> {
        let resp = self.call("storage.get", json!({ "key": key }))?;
        Ok(resp.get("value").cloned().unwrap_or(Value::Null))
    }

    /// 写入插件私有 KV 存储（自动持久化到插件数据目录的 `kv.json`）。
    pub fn storage_set(&self, key: &str, value: Value) -> Result<(), String> {
        self.call("storage.set", json!({ "key": key, "value": value }))
            .map(|_| ())
    }

    /// 使用系统默认浏览器打开 `http://` 或 `https://` 链接（需要 `open_url` 权限）。
    pub fn open_url(&self, url: &str) -> Result<(), String> {
        self.call("shell.open_url", json!({ "url": url }))
            .map(|_| ())
    }
}

/// Snap.Ana 原生插件 trait。所有方法均有默认实现，按需重写即可。
///
/// 宿主对同一插件实例的导出函数调用会串行执行；若插件自行派生后台线程修改共享状态，
/// 请自行使用 `Mutex` 等同步原语保护，并在 [`Plugin::stop`] 中停止并 `join` 后台线程。
pub trait Plugin: Send + 'static {
    /// 可选元数据 JSON，支持 `name` / `version` / `author` / `description` 与 `contributes`。
    /// 无 `manifest.json` 的单文件 DLL 可通过它声明命令与设置表单。
    fn info(&self) -> Value {
        json!({})
    }

    /// 模块首次加载后调用一次，用于保存 `host` 客户端或做一次性初始化。
    fn init(&mut self, _host: HostClient, _context: Value) -> Result<(), String> {
        Ok(())
    }

    /// 插件被启用（应用启动时自动恢复、或用户打开开关）时调用，启动插件业务逻辑。
    fn start(&mut self, _config: &Value, _host: HostClient) -> Result<(), String> {
        Ok(())
    }

    /// 插件被停用或应用退出时调用。必须停止并回收自己创建的后台线程；需支持再次 `start`。
    fn stop(&mut self, _host: HostClient) -> Result<(), String> {
        Ok(())
    }

    /// 插件在运行期间设置项被用户修改并保存后调用（实时生效）。
    fn configure(&mut self, _config: &Value, _host: HostClient) -> Result<(), String> {
        Ok(())
    }

    /// 处理命令或自定义调用请求。命令请求形如 `{"type":"command","command":"...","args":{...},"config":{...}}`。
    ///
    /// 推荐返回 `json!({"message": "展示给用户的结果"})`；返回 `{"ok": false, "error": "原因"}`
    /// 或 `Err(...)` 会按失败处理并展示错误信息。
    fn invoke(&mut self, _request: &Value, _host: HostClient) -> Result<Value, String> {
        Err("该插件未实现 invoke 命令接口".into())
    }
}

/// 导出 Snap.Ana 插件所需的全部 C ABI 符号。在插件 `lib.rs` 根作用域调用一次。
/// 类型需实现 `Default`。
#[macro_export]
macro_rules! export_plugin {
    ($plugin:ty) => {
        struct __SnapAnaPluginSlot {
            plugin: Box<dyn $crate::Plugin>,
            host: Option<$crate::HostClient>,
            info_buf: Option<std::ffi::CString>,
        }

        static __SNAP_ANA_PLUGIN_SLOT: std::sync::OnceLock<
            std::sync::Mutex<__SnapAnaPluginSlot>,
        > = std::sync::OnceLock::new();

        fn __snap_ana_lock(
        ) -> std::sync::MutexGuard<'static, __SnapAnaPluginSlot> {
            __SNAP_ANA_PLUGIN_SLOT
                .get_or_init(|| {
                    std::sync::Mutex::new(__SnapAnaPluginSlot {
                        plugin: Box::new(<$plugin as ::std::default::Default>::default()),
                        host: None,
                        info_buf: None,
                    })
                })
                .lock()
                .unwrap_or_else(|poison| poison.into_inner())
        }

        fn __snap_ana_cstring(text: String) -> *mut std::os::raw::c_char {
            match std::ffi::CString::new(text) {
                Ok(s) => s.into_raw(),
                Err(_) => std::ffi::CString::new("{\"ok\":false,\"error\":\"response contains NUL\"}")
                    .map(|s| s.into_raw())
                    .unwrap_or(std::ptr::null_mut()),
            }
        }

        fn __snap_ana_error_json(msg: &str) -> *mut std::os::raw::c_char {
            __snap_ana_cstring($crate::serde_json::json!({ "ok": false, "error": msg }).to_string())
        }

        #[no_mangle]
        pub extern "C" fn snap_ana_plugin_info() -> *const std::os::raw::c_char {
            std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                let mut slot = __snap_ana_lock();
                let value = slot.plugin.info();
                let text = $crate::serde_json::to_string(&value)
                    .unwrap_or_else(|_| "{}".to_string());
                slot.info_buf = std::ffi::CString::new(text).ok();
                slot.info_buf
                    .as_ref()
                    .map(|s| s.as_ptr())
                    .unwrap_or(std::ptr::null())
            }))
            .unwrap_or(std::ptr::null())
        }

        #[no_mangle]
        pub unsafe extern "C" fn snap_ana_plugin_init(
            api: *const $crate::SnapAnaHostApi,
            context_json: *const std::os::raw::c_char,
        ) -> std::os::raw::c_int {
            std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                if api.is_null() || context_json.is_null() {
                    return -1;
                }
                let ctx: $crate::serde_json::Value =
                    match $crate::serde_json::from_str(&std::ffi::CStr::from_ptr(context_json).to_string_lossy()) {
                        Ok(v) => v,
                        Err(_) => return -2,
                    };
                let host = match $crate::HostClient::from_api(*api) {
                    Ok(h) => h,
                    Err(msg) => {
                        let _ = msg;
                        return -3;
                    }
                };
                let mut slot = __snap_ana_lock();
                slot.host = Some(host);
                match slot.plugin.init(host, ctx) {
                    Ok(()) => 0,
                    Err(e) => {
                        let _ = host.log("error", &format!("init 失败：{e}"));
                        -4
                    }
                }
            }))
            .unwrap_or(-99)
        }

        #[no_mangle]
        pub unsafe extern "C" fn snap_ana_plugin_start(
            config_json: *const std::os::raw::c_char,
        ) -> std::os::raw::c_int {
            std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                if config_json.is_null() {
                    return -1;
                }
                let config: $crate::serde_json::Value =
                    match $crate::serde_json::from_str(&std::ffi::CStr::from_ptr(config_json).to_string_lossy()) {
                        Ok(v) => v,
                        Err(_) => return -2,
                    };
                let mut slot = __snap_ana_lock();
                let Some(host) = slot.host else { return -3 };
                match slot.plugin.start(&config, host) {
                    Ok(()) => 0,
                    Err(e) => {
                        let _ = host.log("error", &format!("start 失败：{e}"));
                        -4
                    }
                }
            }))
            .unwrap_or(-99)
        }

        #[no_mangle]
        pub extern "C" fn snap_ana_plugin_stop() -> std::os::raw::c_int {
            std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                let mut slot = __snap_ana_lock();
                let Some(host) = slot.host else { return 0 };
                match slot.plugin.stop(host) {
                    Ok(()) => 0,
                    Err(e) => {
                        let _ = host.log("error", &format!("stop 失败：{e}"));
                        -4
                    }
                }
            }))
            .unwrap_or(-99)
        }

        #[no_mangle]
        pub unsafe extern "C" fn snap_ana_plugin_configure(
            config_json: *const std::os::raw::c_char,
        ) -> std::os::raw::c_int {
            std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                if config_json.is_null() {
                    return -1;
                }
                let config: $crate::serde_json::Value =
                    match $crate::serde_json::from_str(&std::ffi::CStr::from_ptr(config_json).to_string_lossy()) {
                        Ok(v) => v,
                        Err(_) => return -2,
                    };
                let mut slot = __snap_ana_lock();
                let Some(host) = slot.host else { return -3 };
                match slot.plugin.configure(&config, host) {
                    Ok(()) => 0,
                    Err(e) => {
                        let _ = host.log("error", &format!("configure 失败：{e}"));
                        -4
                    }
                }
            }))
            .unwrap_or(-99)
        }

        #[no_mangle]
        pub unsafe extern "C" fn snap_ana_plugin_invoke(
            req_json: *const std::os::raw::c_char,
        ) -> *mut std::os::raw::c_char {
            std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                if req_json.is_null() {
                    return __snap_ana_error_json("request JSON is NULL");
                }
                let req: $crate::serde_json::Value =
                    match $crate::serde_json::from_str(&std::ffi::CStr::from_ptr(req_json).to_string_lossy()) {
                        Ok(v) => v,
                        Err(e) => return __snap_ana_error_json(&format!("invalid request JSON: {e}")),
                    };
                let mut slot = __snap_ana_lock();
                let Some(host) = slot.host else {
                    return __snap_ana_error_json("plugin is not initialized");
                };
                match slot.plugin.invoke(&req, host) {
                    Ok(value) => match $crate::serde_json::to_string(&value) {
                        Ok(text) => __snap_ana_cstring(text),
                        Err(e) => __snap_ana_error_json(&format!("serialize response failed: {e}")),
                    },
                    Err(e) => {
                        let _ = host.log("warn", &format!("invoke 失败：{e}"));
                        __snap_ana_error_json(&e)
                    }
                }
            }))
            .unwrap_or_else(|_| __snap_ana_error_json("plugin panicked during invoke"))
        }

        #[no_mangle]
        pub unsafe extern "C" fn snap_ana_plugin_free(ptr: *mut std::os::raw::c_char) {
            let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                if !ptr.is_null() {
                    unsafe {
                        drop(std::ffi::CString::from_raw(ptr));
                    }
                }
            }));
        }
    };
}
