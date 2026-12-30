//! 验证 snap-ana-plugin-sdk 的安全封装、导出宏、内存释放与 panic 隔离。

use std::ffi::{CStr, CString};
use std::os::raw::{c_char, c_void};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Mutex, OnceLock};

use serde_json::{json, Value};
use snap_ana_plugin_sdk::{HostClient, Plugin, SnapAnaHostApi, PLUGIN_API_VERSION};

static HOST_REQUESTS: OnceLock<Mutex<Vec<String>>> = OnceLock::new();
static NEXT_RESPONSE: OnceLock<Mutex<String>> = OnceLock::new();
static FREED_COUNT: AtomicUsize = AtomicUsize::new(0);

fn host_requests() -> &'static Mutex<Vec<String>> {
    HOST_REQUESTS.get_or_init(|| Mutex::new(Vec::new()))
}

fn next_response() -> &'static Mutex<String> {
    NEXT_RESPONSE.get_or_init(|| Mutex::new("{\"ok\":true}".into()))
}

unsafe extern "C" fn fake_host_call(_ctx: *mut c_void, req: *const c_char) -> *mut c_char {
    let text = unsafe { CStr::from_ptr(req) }
        .to_string_lossy()
        .into_owned();
    host_requests().lock().unwrap().push(text);
    let resp = next_response().lock().unwrap().clone();
    CString::new(resp).unwrap().into_raw()
}

unsafe extern "C" fn fake_host_free(ptr: *mut c_char) {
    if !ptr.is_null() {
        FREED_COUNT.fetch_add(1, Ordering::SeqCst);
        unsafe {
            drop(CString::from_raw(ptr));
        }
    }
}

#[derive(Default)]
struct SdkDemoPlugin {
    last_config: Value,
}

impl Plugin for SdkDemoPlugin {
    fn info(&self) -> Value {
        json!({
            "id": "sdk-demo",
            "name": "SDK Demo",
            "version": "0.1.0",
            "contributes": {
                "commands": [{ "id": "ping", "title": "Ping" }]
            }
        })
    }

    fn start(&mut self, config: &Value, host: HostClient) -> Result<(), String> {
        self.last_config = config.clone();
        host.set_status("sdk demo running")?;
        Ok(())
    }

    fn configure(&mut self, config: &Value, _host: HostClient) -> Result<(), String> {
        self.last_config = config.clone();
        Ok(())
    }

    fn invoke(&mut self, request: &Value, _host: HostClient) -> Result<Value, String> {
        match request.get("command").and_then(Value::as_str) {
            Some("ping") => Ok(json!({ "ok": true, "message": "sdk pong" })),
            Some("boom") => panic!("intentional panic for FFI boundary test"),
            Some("fail") => Err("business failure".into()),
            _ => Err("unknown command".into()),
        }
    }
}

snap_ana_plugin_sdk::export_plugin!(SdkDemoPlugin);

unsafe fn read_and_free(ptr: *mut c_char) -> String {
    assert!(!ptr.is_null());
    let s = unsafe { CStr::from_ptr(ptr) }
        .to_string_lossy()
        .into_owned();
    unsafe { snap_ana_plugin_free(ptr) };
    s
}

#[test]
fn sdk_macro_exports_host_client_and_panic_isolation() {
    let api = SnapAnaHostApi {
        abi_version: PLUGIN_API_VERSION,
        host_context: std::ptr::null_mut(),
        call: fake_host_call,
        free_string: fake_host_free,
    };

    unsafe {
        // info 为静态可读指针
        let info_ptr = snap_ana_plugin_info();
        let info: Value =
            serde_json::from_str(&CStr::from_ptr(info_ptr).to_string_lossy()).unwrap();
        assert_eq!(info["id"], "sdk-demo");
        assert_eq!(info["contributes"]["commands"][0]["id"], "ping");

        // ABI 版本不匹配拒绝初始化
        let bad_api = SnapAnaHostApi {
            abi_version: 999,
            ..api
        };
        assert_eq!(snap_ana_plugin_init(&bad_api, c"{}".as_ptr()), -3);

        // 正常初始化与生命周期
        let ctx = CString::new("{\"plugin_id\":\"sdk-demo\"}").unwrap();
        assert_eq!(snap_ana_plugin_init(&api, ctx.as_ptr()), 0);
        let cfg = CString::new("{\"greeting\":\"hi\"}").unwrap();
        assert_eq!(snap_ana_plugin_start(cfg.as_ptr()), 0);

        let ping = CString::new("{\"type\":\"command\",\"command\":\"ping\"}").unwrap();
        let pong: Value =
            serde_json::from_str(&read_and_free(snap_ana_plugin_invoke(ping.as_ptr()))).unwrap();
        assert_eq!(pong["message"], "sdk pong");

        // 业务 Err 映射为 ok:false
        let fail = CString::new("{\"command\":\"fail\"}").unwrap();
        let fail_res: Value =
            serde_json::from_str(&read_and_free(snap_ana_plugin_invoke(fail.as_ptr()))).unwrap();
        assert_eq!(fail_res["ok"], false);
        assert_eq!(fail_res["error"], "business failure");

        // 插件 panic 不得跨越 C ABI 边界，且锁中毒后后续请求仍能执行
        let boom = CString::new("{\"command\":\"boom\"}").unwrap();
        let boom_res: Value =
            serde_json::from_str(&read_and_free(snap_ana_plugin_invoke(boom.as_ptr()))).unwrap();
        assert_eq!(boom_res["ok"], false);
        assert!(boom_res["error"].as_str().unwrap().contains("panicked"));

        let after = CString::new("{\"command\":\"ping\"}").unwrap();
        let after_res: Value =
            serde_json::from_str(&read_and_free(snap_ana_plugin_invoke(after.as_ptr()))).unwrap();
        assert_eq!(after_res["message"], "sdk pong");
        assert_eq!(snap_ana_plugin_configure(cfg.as_ptr()), 0);
        assert_eq!(snap_ana_plugin_stop(), 0);
        snap_ana_plugin_free(std::ptr::null_mut());
    }

    // 验证 HostClient 读取响应与 free_string 配对释放（不泄漏宿主内存）
    let before = FREED_COUNT.load(Ordering::SeqCst);
    *next_response().lock().unwrap() = "{\"ok\":true,\"value\":{\"n\":7}}".into();
    let client = unsafe { HostClient::from_api(api).unwrap() };
    let val = client.storage_get("k").unwrap();
    assert_eq!(val, json!({"n": 7}));
    assert_eq!(FREED_COUNT.load(Ordering::SeqCst), before + 1);

    *next_response().lock().unwrap() = "{\"ok\":false,\"error\":\"permission denied\"}".into();
    let err = client.storage_set("k", json!(1)).unwrap_err();
    assert_eq!(err, "permission denied");
    assert_eq!(FREED_COUNT.load(Ordering::SeqCst), before + 2);

    *next_response().lock().unwrap() = "{\"ok\":true}".into();
    let reqs = host_requests().lock().unwrap();
    assert!(reqs.iter().any(|r| r.contains("\"method\":\"status.set\"")));
    assert!(reqs
        .iter()
        .any(|r| r.contains("\"method\":\"storage.set\"")));
}
