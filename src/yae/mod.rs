//! Yae 游戏抓包会话模块：命名管道服务端 + Protobuf 解析 + 成就/背包结构还原。

pub mod parser;
pub mod protobuf;

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc, Mutex};
use std::thread;

use serde::{Deserialize, Serialize};

use crate::error::{AppError, AppResult};
pub use parser::ParsedInventoryItem;

pub const PIPE_NAME: &str = "YaeAchievementPipe";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct AchievementFieldConfig {
    pub id_field: u32,
    pub current_field: u32,
    pub status_field: u32,
    pub timestamp_field: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct YaeSessionConfig {
    pub packet_cmd_ids: Vec<u32>,
    pub player_prop_types: Vec<u32>,
    pub rva_values: [u32; 10],
    pub achievement_fields: Option<AchievementFieldConfig>,
}

impl Default for YaeSessionConfig {
    fn default() -> Self {
        Self {
            packet_cmd_ids: Vec::new(),
            player_prop_types: Vec::new(),
            rva_values: [0; 10],
            achievement_fields: None,
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct YaeSessionResult {
    pub packets: Vec<(u16, Vec<u8>)>,
    pub props: Vec<(u32, f64)>,
    pub achievements: Vec<(u32, u32, i32, i64)>,
    pub inventory: Vec<ParsedInventoryItem>,
    pub ended_by_client: bool,
}

pub struct YaeSessionHandle {
    rx: mpsc::Receiver<AppResult<YaeSessionResult>>,
    cancel: Arc<AtomicBool>,
    done: Arc<AtomicBool>,
    resume_flag: Arc<AtomicBool>,
    cached_result: Mutex<Option<YaeSessionResult>>,
    cached_err: Mutex<Option<AppError>>,
}

impl YaeSessionHandle {
    pub fn is_running(&self) -> bool {
        !self.done.load(Ordering::Relaxed)
    }

    pub fn is_finished(&self) -> bool {
        self.done.load(Ordering::Relaxed)
    }

    /// 恢复信号：当 Yae 客户端请求 `RequestResumeThread` 时置为 true（供宿主恢复游戏主线程）。
    pub fn resume_requested(&self) -> bool {
        self.resume_flag.load(Ordering::Relaxed)
    }

    /// 非阻塞读取会话结果；一旦完成后可多次读取（内部缓存克隆）。
    pub fn try_result(&self) -> Option<AppResult<YaeSessionResult>> {
        if let Ok(g) = self.cached_result.lock() {
            if let Some(v) = g.as_ref() {
                return Some(Ok(v.clone()));
            }
        }
        if let Ok(g) = self.cached_err.lock() {
            if let Some(err) = g.as_ref() {
                // 保留原始 AppError 变体（例如 Cancelled），避免二次读取被包装成 Parse 错误
                return Some(Err(err.clone()));
            }
        }
        match self.rx.try_recv() {
            Ok(Ok(v)) => {
                if let Ok(mut g) = self.cached_result.lock() {
                    *g = Some(v.clone());
                }
                Some(Ok(v))
            }
            Ok(Err(e)) => {
                if let Ok(mut g) = self.cached_err.lock() {
                    *g = Some(e.clone());
                }
                Some(Err(e))
            }
            Err(mpsc::TryRecvError::Empty) => None,
            Err(mpsc::TryRecvError::Disconnected) => {
                Some(Err(AppError::Network("Yae 会话线程意外断开".into())))
            }
        }
    }

    pub fn cancel(&self) {
        self.cancel.store(true, Ordering::Relaxed);
        // 向自身管道发起一次连接以唤醒阻塞的 ConnectNamedPipe
        #[cfg(windows)]
        wake_pipe_connection();
    }
}

impl Drop for YaeSessionHandle {
    fn drop(&mut self) {
        self.cancel();
    }
}

pub fn start_yae_session(cfg: YaeSessionConfig) -> AppResult<YaeSessionHandle> {
    #[cfg(not(windows))]
    {
        let _ = cfg;
        return Err(AppError::InvalidInput(
            "Yae 命名管道仅在 Windows 平台可用".into(),
        ));
    }

    #[cfg(windows)]
    {
        let (tx, rx) = mpsc::channel();
        let cancel = Arc::new(AtomicBool::new(false));
        let done = Arc::new(AtomicBool::new(false));
        let resume_flag = Arc::new(AtomicBool::new(false));

        // 预先在主调线程创建管道句柄，若已被其它进程长期占用则报错返回；
        // 若只是上一次会话刚取消/释放中（ERROR_PIPE_BUSY=231 或 ERROR_ALREADY_EXISTS=183），短暂重试等待句柄关闭。
        let mut last_create_err = None;
        let mut server_opt = None;
        for _attempt in 0..120 {
            match PipeServer::create(PIPE_NAME) {
                Ok(s) => {
                    server_opt = Some(s);
                    break;
                }
                Err(e) => {
                    last_create_err = Some(e);
                    std::thread::sleep(std::time::Duration::from_millis(25));
                }
            }
        }
        let server = server_opt.ok_or_else(|| {
            last_create_err
                .unwrap_or_else(|| AppError::InvalidInput("创建 Yae 命名管道失败".into()))
        })?;
        let cancel_bg = Arc::clone(&cancel);
        let done_bg = Arc::clone(&done);
        let resume_bg = Arc::clone(&resume_flag);

        thread::spawn(move || {
            let res = server.run_session(&cfg, &cancel_bg, &resume_bg);
            done_bg.store(true, Ordering::Relaxed);
            let _ = tx.send(res);
        });

        Ok(YaeSessionHandle {
            rx,
            cancel,
            done,
            resume_flag,
            cached_result: Mutex::new(None),
            cached_err: Mutex::new(None),
        })
    }
}

#[cfg(windows)]
fn wake_pipe_connection() {
    use std::os::windows::ffi::OsStrExt;
    extern "system" {
        #[link_name = "CreateFileW"]
        fn CreateFileW(
            lp_file_name: *const u16,
            dw_desired_access: u32,
            dw_share_mode: u32,
            lp_security_attributes: *mut std::ffi::c_void,
            dw_creation_disposition: u32,
            dw_flags_and_attributes: u32,
            h_template_file: *mut std::ffi::c_void,
        ) -> *mut std::ffi::c_void;
        #[link_name = "CloseHandle"]
        fn CloseHandle(h_object: *mut std::ffi::c_void) -> i32;
    }
    let path: Vec<u16> = std::ffi::OsStr::new(r"\\.\pipe\YaeAchievementPipe")
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();
    unsafe {
        let h = CreateFileW(
            path.as_ptr(),
            0xC000_0000,
            0,
            std::ptr::null_mut(),
            3,
            0,
            std::ptr::null_mut(),
        );
        if !h.is_null() && h as isize != -1 {
            CloseHandle(h);
        }
    }
}

#[cfg(windows)]
struct PipeServer {
    raw: *mut std::ffi::c_void,
}

#[cfg(windows)]
unsafe impl Send for PipeServer {}

#[cfg(windows)]
impl PipeServer {
    fn create(name: &str) -> AppResult<Self> {
        use std::os::windows::ffi::OsStrExt;
        extern "system" {
            #[link_name = "CreateNamedPipeW"]
            fn CreateNamedPipeW(
                lp_name: *const u16,
                dw_open_mode: u32,
                dw_pipe_mode: u32,
                n_max_instances: u32,
                n_out_buffer_size: u32,
                n_in_buffer_size: u32,
                n_default_time_out: u32,
                lp_security_attributes: *mut std::ffi::c_void,
            ) -> *mut std::ffi::c_void;
            #[link_name = "GetLastError"]
            fn GetLastError() -> u32;
        }
        let full = format!(r"\\.\pipe\{name}");
        let wide: Vec<u16> = std::ffi::OsStr::new(&full)
            .encode_wide()
            .chain(std::iter::once(0))
            .collect();
        unsafe {
            let raw = CreateNamedPipeW(
                wide.as_ptr(),
                0x0000_0003, // PIPE_ACCESS_DUPLEX
                0,           // PIPE_TYPE_BYTE | PIPE_READMODE_BYTE
                1,
                65536,
                65536,
                0,
                std::ptr::null_mut(),
            );
            if raw.is_null() || raw as isize == -1 {
                return Err(AppError::InvalidInput(format!(
                    "CreateNamedPipeW({full}) 失败，err={}（管道可能已被其它实例占用）",
                    GetLastError()
                )));
            }
            Ok(Self { raw })
        }
    }

    fn run_session(
        &self,
        cfg: &YaeSessionConfig,
        cancel: &Arc<AtomicBool>,
        resume_flag: &Arc<AtomicBool>,
    ) -> AppResult<YaeSessionResult> {
        use std::io::{Read, Write};
        extern "system" {
            #[link_name = "ConnectNamedPipe"]
            fn ConnectNamedPipe(
                h_named_pipe: *mut std::ffi::c_void,
                lp_overlapped: *mut std::ffi::c_void,
            ) -> i32;
            #[link_name = "GetLastError"]
            fn GetLastError() -> u32;
        }

        unsafe {
            let ok = ConnectNamedPipe(self.raw, std::ptr::null_mut());
            let err = GetLastError();
            // ERROR_PIPE_CONNECTED = 535（客户端已在等待连接）
            if ok == 0 && err != 535 {
                if cancel.load(Ordering::Relaxed) {
                    return Err(AppError::Cancelled);
                }
                return Err(AppError::InvalidInput(format!(
                    "ConnectNamedPipe 失败: err={err}"
                )));
            }
        }
        // 自连接唤醒（cancel 时主动连接一次本管道以解除 ConnectNamedPipe 阻塞）也会进入这里，必须检查取消标志
        if cancel.load(Ordering::Relaxed) {
            return Err(AppError::Cancelled);
        }

        // 用 ManuallyDrop<File> 包装借用句柄（PipeServer::drop 负责 Disconnect/Close，不重复关闭）
        let mut file =
            std::mem::ManuallyDrop::new(unsafe { std::fs::File::from_raw_handle_raw(self.raw) });

        let mut result = YaeSessionResult::default();
        let mut buf1 = [0u8; 1];
        let mut buf2 = [0u8; 2];
        let mut buf4 = [0u8; 4];
        let mut buf12 = [0u8; 12];

        loop {
            if cancel.load(Ordering::Relaxed) {
                return Err(AppError::Cancelled);
            }
            // 读 1 字节命令类型（超时/阻塞由管道自然控制；客户端异常断开返回 UnexpectedEof）
            match file.read_exact(&mut buf1) {
                Ok(()) => {}
                Err(_) => {
                    if cancel.load(Ordering::Relaxed) {
                        return Err(AppError::Cancelled);
                    }
                    break;
                }
            }
            let kind = buf1[0];
            match kind {
                0xFA => {
                    for &id in &cfg.packet_cmd_ids {
                        file.write_all(&id.to_le_bytes())?;
                    }
                    file.write_all(&u32::MAX.to_le_bytes())?;
                    file.flush()?;
                }
                0xFB => {
                    for &t in &cfg.player_prop_types {
                        file.write_all(&t.to_le_bytes())?;
                    }
                    file.write_all(&u32::MAX.to_le_bytes())?;
                    file.flush()?;
                }
                0xFD => {
                    for &rva in &cfg.rva_values {
                        file.write_all(&rva.to_le_bytes())?;
                    }
                    file.flush()?;
                }
                0xFE => {
                    // 原版此分支不写任何字节回客户端，只恢复游戏主线程
                    resume_flag.store(true, Ordering::SeqCst);
                }
                0x04 => {
                    if file.read_exact(&mut buf2).is_err() {
                        break;
                    }
                    let cmd_id = u16::from_le_bytes(buf2);
                    if file.read_exact(&mut buf4).is_err() {
                        break;
                    }
                    let len = i32::from_le_bytes(buf4).max(0) as usize;
                    if len > 64 * 1024 * 1024 {
                        return Err(AppError::Parse(format!("Yae 数据包长度异常: {len}")));
                    }
                    let mut data = vec![0u8; len];
                    if file.read_exact(&mut data).is_err() {
                        break;
                    }
                    if file.write_all(&[1u8]).is_err() {
                        break;
                    }
                    file.flush()?;
                    result.packets.push((cmd_id, data));
                }
                0x03 => {
                    // YaePropertyTypeValue: Pack=1, Type (InterestedPropType = int 4字节) + double (8字节) = 12字节
                    if file.read_exact(&mut buf12).is_err() {
                        break;
                    }
                    let ptype = u32::from_le_bytes([buf12[0], buf12[1], buf12[2], buf12[3]]);
                    let val = f64::from_le_bytes(buf12[4..12].try_into().unwrap_or([0u8; 8]));
                    if file.write_all(&[1u8]).is_err() {
                        break;
                    }
                    file.flush()?;
                    result.props.push((ptype, val));
                }
                0xFF => {
                    let _ = file.write_all(&[1u8]);
                    let _ = file.flush();
                    result.ended_by_client = true;
                    break;
                }
                _ => {
                    // 未知字节，忽略继续读
                }
            }
        }

        if cancel.load(Ordering::Relaxed) {
            return Err(AppError::Cancelled);
        }

        // 汇总成就与背包解析
        let mut all_ach: Vec<(u32, u32, i32, i64)> = Vec::new();
        let mut all_inv: Vec<ParsedInventoryItem> = Vec::new();
        for (_, bytes) in &result.packets {
            let ach = parser::parse_achievement_packet(bytes, cfg.achievement_fields.as_ref());
            for a in ach {
                if let Some(existing) = all_ach.iter_mut().find(|e| e.0 == a.0) {
                    if a.2 >= existing.2 {
                        *existing = a;
                    }
                } else {
                    all_ach.push(a);
                }
            }
            all_inv.extend(parser::parse_store_items(bytes));
        }

        result.achievements = all_ach;
        result.inventory = all_inv;
        Ok(result)
    }
}

#[cfg(windows)]
trait FromRawHandleHelper {
    unsafe fn from_raw_handle_raw(h: *mut std::ffi::c_void) -> Self;
}

#[cfg(windows)]
impl FromRawHandleHelper for std::fs::File {
    unsafe fn from_raw_handle_raw(h: *mut std::ffi::c_void) -> Self {
        use std::os::windows::io::{FromRawHandle, RawHandle};
        std::fs::File::from_raw_handle(h as RawHandle)
    }
}

#[cfg(windows)]
impl Drop for PipeServer {
    fn drop(&mut self) {
        extern "system" {
            #[link_name = "DisconnectNamedPipe"]
            fn DisconnectNamedPipe(h_named_pipe: *mut std::ffi::c_void) -> i32;
            #[link_name = "CloseHandle"]
            fn CloseHandle(h_object: *mut std::ffi::c_void) -> i32;
        }
        unsafe {
            DisconnectNamedPipe(self.raw);
            CloseHandle(self.raw);
        }
    }
}
