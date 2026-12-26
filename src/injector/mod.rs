//! 游戏进程注入与共享内存配置下发模块。
//!
//! 机制与原版 `GameIslandInterop` 一致：
//! 1. 以 `CREATE_SUSPENDED` 创建游戏主进程（或挂起运行中的目标进程以验证注入机制）；
//! 2. 创建 1024 字节的命名共享内存 `4F3E8543-40F7-4808-82DC-21E48A6037A7`（ABI 与 UnlockerIsland C++ `HookEnvironment` 完全一致，共 320 字节）；
//! 3. 通过 `VirtualAllocEx` + `WriteProcessMemory` + `CreateRemoteThread(LoadLibraryW)` 注入解锁器 DLL；
//! 4. 恢复游戏主线程（`ResumeThread`），DLL 内部按特征码自动扫描游戏函数偏移并用 MinHook 安装钩子；
//! 5. 宿主后台线程每 500ms 把用户在 UI 上修改的开关（FOV、帧率、前后台帧率、去雾等）写进共享内存，并回读 DLL 状态和游戏内 UID。

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};

use crate::error::{AppError, AppResult};
use crate::launcher::LaunchConfig;

pub mod auto;

/// 原版约定的共享内存名称（GUID 字符串）。
pub const ISLAND_ENV_NAME: &str = "4F3E8543-40F7-4808-82DC-21E48A6037A7";

/// 共享内存大小（原版 `MemoryMappedFile.CreateOrOpen(..., 1024)`）。
pub const SHARED_MEMORY_SIZE: usize = 1024;

/// 共享内存 ABI 头部大小（从 Size 到 LegacyPaimonMenu，Offsets 紧跟其后，共 320 字节）。
pub const ISLAND_ENV_STRUCT_SIZE: usize = 320;

/// 配置区结束偏移（Offsets 数组起始）。16..ISLAND_CONFIG_END 是宿主可写的配置区，
/// ISLAND_CONFIG_END..320 是 DLL 特征码扫描后回写的 Offsets，宿主不得覆盖。
pub const ISLAND_CONFIG_END: usize = std::mem::offset_of!(IslandEnvironment, offsets);
const _: () = assert!(ISLAND_CONFIG_END == 140);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[repr(u32)]
pub enum IslandState {
    None = 0,
    Error = 1,
    Started = 2,
    Stopped = 3,
    Unknown = 255,
}

impl IslandState {
    pub fn from_raw(v: u32) -> Self {
        match v {
            0 => Self::None,
            1 => Self::Error,
            2 => Self::Started,
            3 => Self::Stopped,
            _ => Self::Unknown,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::None => "未启动",
            Self::Error => "错误（请查看游戏路径/版本/特征码匹配）",
            Self::Started => "运行中",
            Self::Stopped => "已停止",
            Self::Unknown => "未知状态",
        }
    }
}

/// 与原版 `IslandEnvironment` 逐字节对应的共享内存配置。
#[repr(C, align(4))]
#[derive(Debug, Clone, Copy)]
pub struct IslandEnvironment {
    pub size: u32,                                // 0
    pub state: u32,                               // 4
    pub last_error: u32,                          // 8
    pub uid: u32,                                 // 12
    pub is_oversea: i32,                          // 16
    pub provide_offsets: i32,                     // 20 (0 = DLL 自动按特征码扫描偏移)
    pub enable_set_field_of_view: i32,            // 24
    pub field_of_view: f32,                       // 28
    pub disable_player_perspective: i32,          // 32
    pub disable_fog: i32,                         // 36
    pub enable_set_target_frame_rate: i32,        // 40
    pub target_frame_rate: i32,                   // 44
    pub remove_open_team_progress: i32,           // 48
    pub hide_quest_banner: i32,                   // 52
    pub disable_event_camera_move: i32,           // 56
    pub disable_show_damage_text: i32,            // 60
    pub using_touch_screen: i32,                  // 64
    pub redirect_combine_entry: i32,              // 68
    pub resin_item_000106_allowed: i32,           // 72
    pub resin_item_000201_allowed: i32,           // 76
    pub resin_item_107009_allowed: i32,           // 80
    pub resin_item_107012_allowed: i32,           // 84
    pub resin_item_220007_allowed: i32,           // 88
    pub display_paimon: i32,                      // 92
    pub debug_mode: i32,                          // 96
    pub hide_player_info: i32,                    // 100
    pub hide_grass: i32,                          // 104
    pub gamepad_hot_switch_enabled: i32,          // 108
    pub enable_in_level_clock_page_speed_up: i32, // 112
    pub combine_hotkey: i32,                      // 116
    pub weak_map_check: i32,                      // 120
    pub disable_player_dive_mosaic: i32,          // 124
    pub fast_skip_talk: i32,                      // 128
    pub redirect_catherine: i32,                  // 132
    pub legacy_paimon_menu: i32,                  // 136
    pub offsets: [u32; 45], // 140..320 (ProvideOffsets = 0 时保留为 0，由 DLL 自动扫描)
}

// 编译期断言布局尺寸与原版 DLL 一致（320 字节）。
const _: () = assert!(std::mem::size_of::<IslandEnvironment>() == ISLAND_ENV_STRUCT_SIZE);
const _: () = assert!(std::mem::size_of::<IslandEnvironment>() == 320);

impl Default for IslandEnvironment {
    fn default() -> Self {
        Self {
            size: ISLAND_ENV_STRUCT_SIZE as u32,
            state: IslandState::None as u32,
            last_error: 0,
            uid: 0,
            is_oversea: 0,
            provide_offsets: 0,
            enable_set_field_of_view: 1,
            field_of_view: 45.0,
            disable_player_perspective: 0,
            disable_fog: 0,
            enable_set_target_frame_rate: 1,
            target_frame_rate: 60,
            remove_open_team_progress: 0,
            hide_quest_banner: 0,
            disable_event_camera_move: 0,
            disable_show_damage_text: 0,
            using_touch_screen: 0,
            redirect_combine_entry: 0,
            resin_item_000106_allowed: 1,
            resin_item_000201_allowed: 1,
            resin_item_107009_allowed: 1,
            resin_item_107012_allowed: 1,
            resin_item_220007_allowed: 1,
            display_paimon: 0,
            debug_mode: 0,
            hide_player_info: 0,
            hide_grass: 0,
            gamepad_hot_switch_enabled: 0,
            enable_in_level_clock_page_speed_up: 0,
            combine_hotkey: 0,
            weak_map_check: 0,
            disable_player_dive_mosaic: 0,
            fast_skip_talk: 0,
            redirect_catherine: 0,
            legacy_paimon_menu: 0,
            offsets: [0u32; 45],
        }
    }
}

impl IslandEnvironment {
    pub fn to_bytes(&self) -> [u8; ISLAND_ENV_STRUCT_SIZE] {
        let mut out = [0u8; ISLAND_ENV_STRUCT_SIZE];
        unsafe {
            std::ptr::copy_nonoverlapping(
                (self as *const IslandEnvironment).cast::<u8>(),
                out.as_mut_ptr(),
                ISLAND_ENV_STRUCT_SIZE,
            );
        }
        out
    }

    pub fn read_view(ptr: *const u8) -> (u32, u32, u32, u32) {
        // 读取前 16 字节：Size, State, LastError, Uid（避免覆盖宿主正在写入的区域造成撕裂）
        unsafe {
            let size = (ptr as *const u32).add(0).read_unaligned();
            let state = (ptr as *const u32).add(1).read_unaligned();
            let last_error = (ptr as *const u32).add(2).read_unaligned();
            let uid = (ptr as *const u32).add(3).read_unaligned();
            (size, state, last_error, uid)
        }
    }
}

/// 用户可配置的注入与解锁选项（对应原版 LaunchOptions 中的注入与画面开关）。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UnlockerOptions {
    /// 是否启用注入（对应原版 `IsIslandEnabled`）
    pub enabled: bool,
    /// 游戏启动时自动注入：保持本工具运行时，自动监控新启动的游戏进程并附加注入
    /// （含从官方启动器、桌面快捷方式等外部途径启动的游戏）。
    #[serde(default)]
    pub auto_inject_on_game_start: bool,
    /// 解锁帧率
    pub enable_fps: bool,
    pub target_fps: i32,
    /// 后台降帧（游戏不在前台时降到指定帧率省电）
    pub background_fps_enabled: bool,
    pub background_target_fps: i32,
    /// 自定义 FOV
    pub enable_fov: bool,
    pub target_fov: f32,
    /// 抗透视（取消角色拉近透明）
    pub disable_player_perspective: bool,
    /// 去雾
    pub disable_fog: bool,
    /// 潜水去马赛克
    pub disable_dive_mosaic: bool,
    /// 隐藏草地上某些特效（除草）
    pub hide_grass: bool,
    /// 去除编队界面进度提示
    pub remove_open_team_progress: bool,
    /// 隐藏任务横幅
    pub hide_quest_banner: bool,
    /// 禁用事件镜头移动
    pub disable_event_camera_move: bool,
    /// 隐藏伤害数字
    pub disable_show_damage_text: bool,
    /// 强制触屏模式
    pub using_touch_screen: bool,
    /// 合成台重定向（打开地图合成图标直接跳合成台）
    pub redirect_combine_entry: bool,
    /// 显示派蒙
    pub display_paimon: bool,
    /// 隐藏个人信息（UID/昵称）
    pub hide_player_info: bool,
    /// 手柄键鼠热切换
    pub gamepad_hot_switch: bool,
    /// 游戏内时钟界面加速
    pub clock_page_speed_up: bool,
    /// 弱地图检查
    pub weak_map_check: bool,
    /// 对话快速跳过
    pub fast_skip_talk: bool,
    /// 凯瑟琳重定向（每日委托点直接打开冒险之证）
    pub redirect_catherine: bool,
    /// 旧版派蒙菜单
    pub legacy_paimon_menu: bool,
    /// 合成树脂材料允许列表（浓缩树脂/晶核/月亮等默认允许项）
    pub resin_000106_allowed: bool,
    pub resin_000201_allowed: bool,
    pub resin_107009_allowed: bool,
    pub resin_107012_allowed: bool,
    pub resin_220007_allowed: bool,
    pub combine_hotkey: i32,
    /// 开启 DLL 调试控制台（用于诊断特征码/Hook 情况）
    pub debug_mode: bool,
    /// 解锁器 DLL 路径（为空时自动查找 exe 同级目录 `native/` 或内嵌释放的 DLL）
    pub dll_path: String,
}

impl Default for UnlockerOptions {
    fn default() -> Self {
        Self {
            enabled: false,
            auto_inject_on_game_start: false,
            enable_fps: true,
            target_fps: 120,
            background_fps_enabled: false,
            background_target_fps: 30,
            enable_fov: true,
            target_fov: 45.0,
            disable_player_perspective: false,
            disable_fog: false,
            disable_dive_mosaic: false,
            hide_grass: false,
            remove_open_team_progress: false,
            hide_quest_banner: false,
            disable_event_camera_move: false,
            disable_show_damage_text: false,
            using_touch_screen: false,
            redirect_combine_entry: false,
            display_paimon: false,
            hide_player_info: false,
            gamepad_hot_switch: false,
            clock_page_speed_up: false,
            weak_map_check: false,
            fast_skip_talk: false,
            redirect_catherine: false,
            legacy_paimon_menu: false,
            resin_000106_allowed: true,
            resin_000201_allowed: true,
            resin_107009_allowed: true,
            resin_107012_allowed: true,
            resin_220007_allowed: true,
            combine_hotkey: 0,
            debug_mode: false,
            dll_path: String::new(),
        }
    }
}

impl UnlockerOptions {
    pub fn is_oversea(&self) -> bool {
        false
    }

    /// 按「注入」总开关过滤后实际下发到共享内存的配置：总开关关闭时下发全中性配置，
    /// 使已注入的会话停止覆盖视野、帧率与各交互开关。
    pub fn for_island(&self, island_enabled: bool) -> Self {
        if island_enabled {
            return self.clone();
        }
        Self {
            enabled: false,
            enable_fps: false,
            background_fps_enabled: false,
            enable_fov: false,
            disable_player_perspective: false,
            disable_fog: false,
            disable_dive_mosaic: false,
            hide_grass: false,
            remove_open_team_progress: false,
            hide_quest_banner: false,
            disable_event_camera_move: false,
            disable_show_damage_text: false,
            using_touch_screen: false,
            redirect_combine_entry: false,
            display_paimon: false,
            hide_player_info: false,
            gamepad_hot_switch: false,
            clock_page_speed_up: false,
            weak_map_check: false,
            fast_skip_talk: false,
            redirect_catherine: false,
            legacy_paimon_menu: false,
            resin_000106_allowed: true,
            resin_000201_allowed: true,
            resin_107009_allowed: true,
            resin_107012_allowed: true,
            resin_220007_allowed: true,
            combine_hotkey: 0,
            debug_mode: false,
            ..self.clone()
        }
    }

    pub fn apply_to(&self, env: &mut IslandEnvironment, is_oversea: bool, target_fps: i32) {
        let b = |v: bool| if v { 1i32 } else { 0i32 };
        env.is_oversea = b(is_oversea);
        // ProvideOffsets 必须为 FALSE（0）：让 DLL 内部使用内置特征码扫描器自动适配游戏版本
        env.provide_offsets = 0;
        env.enable_set_field_of_view = b(self.enable_fov);
        env.field_of_view = self.target_fov.clamp(10.0, 175.0);
        env.disable_player_perspective = b(self.disable_player_perspective);
        env.disable_fog = b(self.disable_fog);
        env.enable_set_target_frame_rate = b(self.enable_fps || self.background_fps_enabled);
        env.target_frame_rate = target_fps.clamp(1, 2000);
        env.remove_open_team_progress = b(self.remove_open_team_progress);
        env.hide_quest_banner = b(self.hide_quest_banner);
        env.disable_event_camera_move = b(self.disable_event_camera_move);
        env.disable_show_damage_text = b(self.disable_show_damage_text);
        env.using_touch_screen = b(self.using_touch_screen);
        env.redirect_combine_entry = b(self.redirect_combine_entry);
        env.resin_item_000106_allowed = b(self.resin_000106_allowed);
        env.resin_item_000201_allowed = b(self.resin_000201_allowed);
        env.resin_item_107009_allowed = b(self.resin_107009_allowed);
        env.resin_item_107012_allowed = b(self.resin_107012_allowed);
        env.resin_item_220007_allowed = b(self.resin_220007_allowed);
        env.display_paimon = b(self.display_paimon);
        env.debug_mode = b(self.debug_mode);
        env.hide_player_info = b(self.hide_player_info);
        env.hide_grass = b(self.hide_grass);
        env.gamepad_hot_switch_enabled = b(self.gamepad_hot_switch);
        env.enable_in_level_clock_page_speed_up = b(self.clock_page_speed_up);
        env.combine_hotkey = self.combine_hotkey;
        env.weak_map_check = b(self.weak_map_check);
        env.disable_player_dive_mosaic = b(self.disable_dive_mosaic);
        env.fast_skip_talk = b(self.fast_skip_talk);
        env.redirect_catherine = b(self.redirect_catherine);
        env.legacy_paimon_menu = b(self.legacy_paimon_menu);
    }
}

/// 原版 `IslandFrameRate.SelectTarget` 的逻辑：游戏不在前台时切到后台帧率。
pub fn select_target_fps(
    frame_rate_enabled: bool,
    foreground_target_fps: i32,
    background_enabled: bool,
    background_target_fps: i32,
    game_process_id: u32,
    foreground_process_id: u32,
) -> i32 {
    if frame_rate_enabled
        && background_enabled
        && (1..=2000).contains(&background_target_fps)
        && game_process_id > 0
        && foreground_process_id != 0
        && foreground_process_id != game_process_id
    {
        background_target_fps
    } else {
        foreground_target_fps
    }
}

pub fn is_process_elevated() -> bool {
    #[cfg(windows)]
    {
        unsafe {
            use std::ffi::c_void;
            extern "system" {
                fn GetCurrentProcess() -> *mut c_void;
                fn OpenProcessToken(
                    process: *mut c_void,
                    access: u32,
                    token: *mut *mut c_void,
                ) -> i32;
                fn GetTokenInformation(
                    token: *mut c_void,
                    info_class: u32,
                    buf: *mut c_void,
                    len: u32,
                    ret_len: *mut u32,
                ) -> i32;
                fn CloseHandle(h: *mut c_void) -> i32;
            }
            let mut token: *mut c_void = std::ptr::null_mut();
            // TOKEN_QUERY = 0x0008, TokenElevation = 20
            if OpenProcessToken(GetCurrentProcess(), 0x0008, &mut token) == 0 || token.is_null() {
                return false;
            }
            let mut elev: u32 = 0;
            let mut ret_len: u32 = 0;
            let ok = GetTokenInformation(
                token,
                20,
                &mut elev as *mut u32 as *mut c_void,
                4,
                &mut ret_len,
            );
            CloseHandle(token);
            ok != 0 && elev != 0
        }
    }
    #[cfg(not(windows))]
    {
        false
    }
}

/// 以管理员权限重启自身（UAC 提权），供注入功能需要管理员权限时使用。
pub fn relaunch_elevated() -> AppResult<()> {
    let exe = std::env::current_exe()?;
    let args: Vec<String> = std::env::args().skip(1).collect();
    let args_joined = args.join(" ");
    #[cfg(windows)]
    unsafe {
        extern "system" {
            fn ShellExecuteW(
                hwnd: *mut std::ffi::c_void,
                lp_operation: *const u16,
                lp_file: *const u16,
                lp_parameters: *const u16,
                lp_directory: *const u16,
                n_show_cmd: i32,
            ) -> *mut std::ffi::c_void;
        }
        let op: Vec<u16> = "runas\0".encode_utf16().collect();
        let file: Vec<u16> = exe
            .as_os_str()
            .to_string_lossy()
            .encode_utf16()
            .chain(std::iter::once(0))
            .collect();
        let params: Vec<u16> = args_joined
            .encode_utf16()
            .chain(std::iter::once(0))
            .collect();
        let r = ShellExecuteW(
            std::ptr::null_mut(),
            op.as_ptr(),
            file.as_ptr(),
            params.as_ptr(),
            std::ptr::null(),
            1,
        );
        if (r as isize) <= 32 {
            return Err(AppError::InvalidInput(
                "用户取消了 UAC 管理员权限提升".into(),
            ));
        }
        std::process::exit(0);
    }
    #[cfg(not(windows))]
    {
        Err(AppError::InvalidInput("仅 Windows 支持 UAC 提权".into()))
    }
}

/// 内嵌的解锁器 DLL 字节（编译时由 build.rs 或预编译放入 `native/prebuilt/UnlockerIsland.dll`；若没有则回退外部路径）。
pub fn default_unlocker_dll_path() -> PathBuf {
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            // 与 exe 同目录的 native/UnlockerIsland.dll
            let p1 = dir.join("native").join("UnlockerIsland.dll");
            if p1.is_file() {
                return p1;
            }
            let p2 = dir.join("Snap.Hutao.Remastered.UnlockerIsland.dll");
            if p2.is_file() {
                return p2;
            }
        }
    }
    PathBuf::from("native/UnlockerIsland.dll")
}

/// 解析要注入的 DLL 文件路径：优先用户指定，其次 exe 旁 native/ 目录，再次开发目录。
pub fn resolve_unlocker_dll(custom_path: &str) -> AppResult<PathBuf> {
    // 1. 用户显式指定的路径优先
    let trimmed = custom_path.trim();
    if !trimmed.is_empty() {
        let p = PathBuf::from(trimmed);
        if p.is_file() {
            return Ok(p);
        }
        return Err(AppError::InvalidInput(format!(
            "指定的解锁器 DLL 路径不存在：{trimmed}"
        )));
    }
    // 2. exe 同目录 native/UnlockerIsland.dll
    let beside = default_unlocker_dll_path();
    if beside.is_file() {
        return Ok(beside);
    }
    let local_rel = PathBuf::from("native/UnlockerIsland.dll");
    if local_rel.is_file() {
        return Ok(local_rel);
    }
    // 3. 回退到内嵌随主程序分发的 DLL（自动释放到本地数据目录，单文件 exe 也可直接用）
    let embedded_dir = crate::storage::default_data_dir().join("native");
    let embedded_path = embedded_dir.join("UnlockerIsland.dll");
    let embedded_bytes: &[u8] = include_bytes!("../../native/prebuilt/UnlockerIsland.dll");
    if embedded_bytes.len() < 10_000 {
        return Err(AppError::InvalidInput(
            "内嵌解锁器 DLL 无效，请重新编译".into(),
        ));
    }
    std::fs::create_dir_all(&embedded_dir)?;
    let need_write = match std::fs::metadata(&embedded_path) {
        Ok(meta) => meta.len() != embedded_bytes.len() as u64,
        Err(_) => true,
    };
    if need_write {
        let tmp = embedded_path.with_extension("dll.tmp");
        std::fs::write(&tmp, embedded_bytes)?;
        std::fs::rename(&tmp, &embedded_path)?;
    }
    Ok(embedded_path)
}

// ============================================================================
// Windows 原生注入原语（CreateProcess suspended / CreateRemoteThread / ReadWrite）
// ============================================================================

#[cfg(windows)]
pub mod win32 {
    use super::*;
    use std::ffi::c_void;

    pub const CREATE_SUSPENDED: u32 = 0x0000_0004;
    pub const MEM_COMMIT: u32 = 0x0000_1000;
    pub const MEM_RESERVE: u32 = 0x0000_2000;
    pub const MEM_RELEASE: u32 = 0x0000_8000;
    pub const PAGE_READWRITE: u32 = 0x04;
    pub const INFINITE: u32 = 0xFFFF_FFFF;

    pub const FILE_MAP_ALL_ACCESS: u32 = 0x000F_001F;
    pub const PAGE_READWRITE_MAP: u32 = 0x04;

    #[repr(C)]
    #[derive(Default)]
    pub struct StartupInfoW {
        pub cb: u32,
        pub lp_reserved: *mut u16,
        pub lp_desktop: *mut u16,
        pub lp_title: *mut u16,
        pub dw_x: u32,
        pub dw_y: u32,
        pub dw_x_size: u32,
        pub dw_y_size: u32,
        pub dw_x_count_chars: u32,
        pub dw_y_count_chars: u32,
        pub dw_fill_attribute: u32,
        pub dw_flags: u32,
        pub w_show_window: u16,
        pub cb_reserved2: u16,
        pub lp_reserved2: *mut u8,
        pub h_std_input: *mut c_void,
        pub h_std_output: *mut c_void,
        pub h_std_error: *mut c_void,
    }

    #[repr(C)]
    #[derive(Default, Debug)]
    pub struct ProcessInformation {
        pub h_process: *mut c_void,
        pub h_thread: *mut c_void,
        pub dw_process_id: u32,
        pub dw_thread_id: u32,
    }

    #[link(name = "kernel32")]
    extern "system" {
        pub fn CreateProcessW(
            lp_application_name: *const u16,
            lp_command_line: *mut u16,
            lp_process_attributes: *mut c_void,
            lp_thread_attributes: *mut c_void,
            b_inherit_handles: i32,
            dw_creation_flags: u32,
            lp_environment: *mut c_void,
            lp_current_directory: *const u16,
            lp_startup_info: *mut StartupInfoW,
            lp_process_information: *mut ProcessInformation,
        ) -> i32;
        pub fn OpenProcess(
            dw_desired_access: u32,
            b_inherit_handle: i32,
            dw_process_id: u32,
        ) -> *mut c_void;
        pub fn VirtualAllocEx(
            h_process: *mut c_void,
            lp_address: *mut c_void,
            dw_size: usize,
            fl_allocation_type: u32,
            fl_protect: u32,
        ) -> *mut c_void;
        pub fn VirtualFreeEx(
            h_process: *mut c_void,
            lp_address: *mut c_void,
            dw_size: usize,
            dw_free_type: u32,
        ) -> i32;
        pub fn WriteProcessMemory(
            h_process: *mut c_void,
            lp_base_address: *mut c_void,
            lp_buffer: *const c_void,
            n_size: usize,
            lp_number_of_bytes_written: *mut usize,
        ) -> i32;
        pub fn ReadProcessMemory(
            h_process: *mut c_void,
            lp_base_address: *const c_void,
            lp_buffer: *mut c_void,
            n_size: usize,
            lp_number_of_bytes_read: *mut usize,
        ) -> i32;
        pub fn CreateRemoteThread(
            h_process: *mut c_void,
            lp_thread_attributes: *mut c_void,
            dw_stack_size: usize,
            lp_start_address: *mut c_void,
            lp_parameter: *mut c_void,
            dw_creation_flags: u32,
            lp_thread_id: *mut u32,
        ) -> *mut c_void;
        pub fn GetModuleHandleW(lp_module_name: *const u16) -> *mut c_void;
        pub fn GetProcAddress(h_module: *mut c_void, lp_proc_name: *const u8) -> *mut c_void;
        pub fn WaitForSingleObject(h_handle: *mut c_void, dw_milliseconds: u32) -> u32;
        pub fn GetExitCodeThread(h_thread: *mut c_void, lp_exit_code: *mut u32) -> i32;
        pub fn ResumeThread(h_thread: *mut c_void) -> u32;
        pub fn SuspendThread(h_thread: *mut c_void) -> u32;
        pub fn CloseHandle(h_object: *mut c_void) -> i32;
        pub fn GetLastError() -> u32;
        pub fn CreateFileMappingW(
            h_file: *mut c_void,
            lp_file_mapping_attributes: *mut c_void,
            fl_protect: u32,
            dw_maximum_size_high: u32,
            dw_maximum_size_low: u32,
            lp_name: *const u16,
        ) -> *mut c_void;
        pub fn OpenFileMappingW(
            dw_desired_access: u32,
            b_inherit_handle: i32,
            lp_name: *const u16,
        ) -> *mut c_void;
        pub fn MapViewOfFile(
            h_file_mapping_object: *mut c_void,
            dw_desired_access: u32,
            dw_file_offset_high: u32,
            dw_file_offset_low: u32,
            dw_number_of_bytes_to_map: usize,
        ) -> *mut c_void;
        pub fn UnmapViewOfFile(lp_base_address: *const c_void) -> i32;
        pub fn GetCurrentProcessId() -> u32;
        pub fn GetForegroundWindow() -> *mut c_void;
        pub fn GetWindowThreadProcessId(hwnd: *mut c_void, lpdw_process_id: *mut u32) -> u32;
        pub fn TerminateProcess(h_process: *mut c_void, u_exit_code: u32) -> i32;
    }

    pub fn to_wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(std::iter::once(0)).collect()
    }

    /// 在指定进程中远程调用 `LoadLibraryW` 加载 DLL，返回 DLL 模块句柄（远端 HMODULE）。
    pub fn inject_dll_remote_thread(
        process_handle: *mut c_void,
        dll_path: &Path,
    ) -> AppResult<usize> {
        let abs_path = dll_path
            .canonicalize()
            .map_err(|e| AppError::Io(format!("无法定位 DLL {}: {e}", dll_path.display())))?;
        let abs_str = abs_path.to_string_lossy().replace('/', "\\");
        let wide = to_wide(&abs_str);
        let byte_len = wide.len() * std::mem::size_of::<u16>();

        unsafe {
            let remote_buf = VirtualAllocEx(
                process_handle,
                std::ptr::null_mut(),
                byte_len,
                MEM_COMMIT | MEM_RESERVE,
                PAGE_READWRITE,
            );
            if remote_buf.is_null() {
                return Err(AppError::InvalidInput(format!(
                    "VirtualAllocEx 失败（权限不足？请用管理员身份运行本程序）: err={}",
                    GetLastError()
                )));
            }

            let mut written: usize = 0;
            let ok = WriteProcessMemory(
                process_handle,
                remote_buf,
                wide.as_ptr() as *const c_void,
                byte_len,
                &mut written,
            );
            if ok == 0 || written != byte_len {
                VirtualFreeEx(process_handle, remote_buf, 0, MEM_RELEASE);
                return Err(AppError::InvalidInput(format!(
                    "WriteProcessMemory 失败: err={}",
                    GetLastError()
                )));
            }

            let k32 = GetModuleHandleW(to_wide("kernel32.dll").as_ptr());
            let load_lib = GetProcAddress(k32, b"LoadLibraryW\0".as_ptr());
            if load_lib.is_null() {
                VirtualFreeEx(process_handle, remote_buf, 0, MEM_RELEASE);
                return Err(AppError::InvalidInput("无法获取 LoadLibraryW 地址".into()));
            }

            let thread = CreateRemoteThread(
                process_handle,
                std::ptr::null_mut(),
                0,
                load_lib,
                remote_buf,
                0,
                std::ptr::null_mut(),
            );
            if thread.is_null() {
                VirtualFreeEx(process_handle, remote_buf, 0, MEM_RELEASE);
                return Err(AppError::InvalidInput(format!(
                    "CreateRemoteThread 失败（可能被杀毒软件拦截）: err={}",
                    GetLastError()
                )));
            }

            let wait = WaitForSingleObject(thread, 20_000);
            let mut exit_code: u32 = 0;
            GetExitCodeThread(thread, &mut exit_code);
            CloseHandle(thread);
            VirtualFreeEx(process_handle, remote_buf, 0, MEM_RELEASE);

            if wait != 0 {
                return Err(AppError::InvalidInput(format!(
                    "等待远线程加载超时（wait={wait}）"
                )));
            }
            if exit_code == 0 {
                return Err(AppError::InvalidInput(
                    "目标进程内 LoadLibraryW 返回 NULL（DLL 位数不匹配、依赖缺失或被拒绝加载）"
                        .into(),
                ));
            }
            Ok(exit_code as usize)
        }
    }

    pub fn read_remote_memory<T: Copy>(h_process: *mut c_void, addr: *const u8) -> AppResult<T> {
        let mut out = std::mem::MaybeUninit::<T>::uninit();
        let mut read = 0usize;
        let ok = unsafe {
            ReadProcessMemory(
                h_process,
                addr as *const c_void,
                out.as_mut_ptr() as *mut c_void,
                std::mem::size_of::<T>(),
                &mut read,
            )
        };
        if ok == 0 {
            return Err(AppError::InvalidInput("ReadProcessMemory 失败".into()));
        }
        Ok(unsafe { out.assume_init() })
    }

    pub fn write_remote_memory<T>(
        h_process: *mut c_void,
        addr: *mut u8,
        value: &T,
    ) -> AppResult<()> {
        let mut written = 0usize;
        let ok = unsafe {
            WriteProcessMemory(
                h_process,
                addr as *mut c_void,
                value as *const T as *const c_void,
                std::mem::size_of::<T>(),
                &mut written,
            )
        };
        if ok == 0 || written != std::mem::size_of::<T>() {
            return Err(AppError::InvalidInput("WriteProcessMemory 失败".into()));
        }
        Ok(())
    }

    pub struct SharedMapping {
        handle: *mut c_void,
        ptr: *mut u8,
    }

    unsafe impl Send for SharedMapping {}
    unsafe impl Sync for SharedMapping {}

    impl SharedMapping {
        pub fn create_or_open() -> AppResult<Self> {
            Self::open_named(ISLAND_ENV_NAME)
        }

        pub fn open_named(name: &str) -> AppResult<Self> {
            let wide = to_wide(name);
            unsafe {
                let handle = CreateFileMappingW(
                    (-1isize) as *mut c_void, // INVALID_HANDLE_VALUE -> 页面文件支持
                    std::ptr::null_mut(),
                    PAGE_READWRITE_MAP,
                    0,
                    SHARED_MEMORY_SIZE as u32,
                    wide.as_ptr(),
                );
                if handle.is_null() {
                    return Err(AppError::InvalidInput(format!(
                        "CreateFileMappingW 失败: err={}",
                        GetLastError()
                    )));
                }
                let ptr =
                    MapViewOfFile(handle, FILE_MAP_ALL_ACCESS, 0, 0, SHARED_MEMORY_SIZE) as *mut u8;
                if ptr.is_null() {
                    CloseHandle(handle);
                    return Err(AppError::InvalidInput("MapViewOfFile 失败".into()));
                }
                // 清零（只在创建时清零一次，避免覆盖正在运行的实例；若已有 DLL 写入 Started 则保留）
                if (ptr as *const u32).read_unaligned() == 0 {
                    std::ptr::write_bytes(ptr, 0u8, SHARED_MEMORY_SIZE);
                }
                Ok(Self { handle, ptr })
            }
        }

        pub fn write_env(&self, env: &IslandEnvironment) {
            unsafe {
                let src = env.to_bytes();
                // 保留 DLL 写入的头部（0..16：Size/State/LastError/Uid）和特征码扫描结果
                // Offsets（140..320，由 DLL 的 SetupHooks 写入），只写配置区（16..140）。
                // 若把 Offsets 一起覆盖成 0，DLL 扫描耗时（秒级）远大于本线程 500ms 的
                // 同步周期，扫描结果会在 SetupHooks 完成前被反复清空，导致 hook 不安装。
                std::ptr::copy_nonoverlapping(
                    src.as_ptr().add(16),
                    self.ptr.add(16),
                    ISLAND_CONFIG_END - 16,
                );
            }
        }

        pub fn write_full(&self, env: &IslandEnvironment) {
            unsafe {
                let bytes = env.to_bytes();
                std::ptr::copy_nonoverlapping(bytes.as_ptr(), self.ptr, ISLAND_ENV_STRUCT_SIZE);
            }
        }

        pub fn read_view(&self) -> (u32, u32, u32, u32) {
            IslandEnvironment::read_view(self.ptr)
        }

        pub fn zero_all(&self) {
            unsafe {
                std::ptr::write_bytes(self.ptr, 0u8, SHARED_MEMORY_SIZE);
            }
        }
    }

    impl Drop for SharedMapping {
        fn drop(&mut self) {
            unsafe {
                UnmapViewOfFile(self.ptr as *const c_void);
                CloseHandle(self.handle);
            }
        }
    }
}

// ============================================================================
// 跨平台封装（非 Windows 返回明确错误）
// ============================================================================

/// 注入会话状态快照（供 UI 展示）。
#[derive(Debug, Clone, PartialEq)]
pub struct InjectionStatus {
    pub running: bool,
    pub process_id: u32,
    pub dll_loaded: bool,
    pub state: IslandState,
    pub state_label: String,
    pub size: u32,
    pub uid: u32,
    pub message: String,
    pub injected_at: Option<Instant>,
}

impl Default for InjectionStatus {
    fn default() -> Self {
        Self {
            running: false,
            process_id: 0,
            dll_loaded: false,
            state: IslandState::None,
            state_label: "未运行".into(),
            size: 0,
            uid: 0,
            message: "注入未开启".into(),
            injected_at: None,
        }
    }
}

/// 共享的可变配置槽（UI 直接修改，后台下发线程每 500ms 读取并写入共享内存）。
pub type SharedUnlockerConfig = Arc<Mutex<UnlockerOptions>>;

pub struct InjectionSession {
    pub status: Arc<Mutex<InjectionStatus>>,
    pub config: SharedUnlockerConfig,
    stop_flag: Arc<AtomicBool>,
    process_id: u32,
}

impl InjectionSession {
    /// 启动并注入游戏：
    /// - 如果游戏已在运行且 `attach_running = true`：向运行中的游戏进程附加注入（用于动态调试）；
    ///   `target_pid` 指定要附加的进程 PID（自动注入传入监控到的具体进程，避免附加错进程），为 `None` 时按进程名查找；
    /// - 否则以 `CREATE_SUSPENDED` 创建游戏进程、注入 DLL、恢复主线程（忽略 `target_pid`）。
    pub fn start(
        launch_cfg: LaunchConfig,
        unlocker_cfg: UnlockerOptions,
        attach_running: bool,
        target_pid: Option<u32>,
    ) -> AppResult<Arc<Self>> {
        #[cfg(not(windows))]
        {
            let _ = (launch_cfg, unlocker_cfg, attach_running, target_pid);
            return Err(AppError::InvalidInput(
                "进程注入仅在 Windows 平台支持".into(),
            ));
        }

        #[cfg(windows)]
        {
            use win32::*;
            let dll_path = resolve_unlocker_dll(&unlocker_cfg.dll_path)?;

            let (h_process, h_thread, pid, owned_handles): (
                *mut std::ffi::c_void,
                *mut std::ffi::c_void,
                u32,
                bool,
            ) = if attach_running {
                let pid = match target_pid {
                    Some(p) if p != 0 => p,
                    _ => find_game_pid().ok_or_else(|| {
                        AppError::InvalidInput(
                            "未检测到运行中的游戏进程（YuanShen.exe / GenshinImpact.exe）".into(),
                        )
                    })?,
                };
                let h = unsafe {
                    OpenProcess(0x1F0FFF /* PROCESS_ALL_ACCESS */, 0, pid)
                };
                if h.is_null() {
                    return Err(AppError::InvalidInput(format!(
                        "OpenProcess({pid}) 失败：请以管理员身份运行本工具（err={})",
                        unsafe { GetLastError() }
                    )));
                }
                (h, std::ptr::null_mut(), pid, false)
            } else {
                let exe = crate::launcher::resolve_game_executable(
                    &launch_cfg.game_exe_path,
                    launch_cfg.scheme,
                )?;
                let args = crate::launcher::build_arguments(&launch_cfg);
                // 组装命令行：applicationName\0 + "exe" args\0
                let cmd_str = format!(
                    "\"{}\" {}",
                    exe.display(),
                    args.iter()
                        .map(|a| {
                            if a.contains(' ') {
                                format!("\"{a}\"")
                            } else {
                                a.clone()
                            }
                        })
                        .collect::<Vec<_>>()
                        .join(" ")
                );
                let mut cmd_wide = to_wide(&cmd_str);
                let exe_wide = to_wide(&exe.to_string_lossy());
                let dir_wide = to_wide(
                    &exe.parent()
                        .map(|p| p.to_string_lossy().into_owned())
                        .unwrap_or_default(),
                );

                unsafe {
                    let mut si = StartupInfoW::default();
                    si.cb = std::mem::size_of::<StartupInfoW>() as u32;
                    let mut pi = ProcessInformation::default();
                    let ok = CreateProcessW(
                        exe_wide.as_ptr(),
                        cmd_wide.as_mut_ptr(),
                        std::ptr::null_mut(),
                        std::ptr::null_mut(),
                        0,
                        CREATE_SUSPENDED,
                        std::ptr::null_mut(),
                        dir_wide.as_ptr(),
                        &mut si,
                        &mut pi,
                    );
                    if ok == 0 {
                        return Err(AppError::InvalidInput(format!(
                                "CreateProcessW (CREATE_SUSPENDED) 失败：请确认路径正确并尝试管理员权限运行（err={}）",
                                GetLastError()
                            )));
                    }
                    (pi.h_process, pi.h_thread, pi.dw_process_id, true)
                }
            };

            // 创建共享内存并初始化环境
            let mapping = SharedMapping::create_or_open()?;
            let is_oversea =
                launch_cfg.scheme == crate::launcher::LaunchSchemeKind::OverseaOfficial;
            let mut env = IslandEnvironment::default();
            let initial_cfg = unlocker_cfg.for_island(unlocker_cfg.enabled);
            initial_cfg.apply_to(&mut env, is_oversea, initial_cfg.target_fps);
            mapping.write_full(&env);

            // 注入 DLL
            let inject_res = inject_dll_remote_thread(h_process, &dll_path);

            // 如果是新挂起启动的进程，无论如何都恢复主线程，避免游戏永久卡死
            if owned_handles {
                unsafe {
                    ResumeThread(h_thread);
                }
            }

            let module_handle = match inject_res {
                Ok(m) => m,
                Err(e) => {
                    unsafe {
                        if owned_handles {
                            TerminateProcess(h_process, 1);
                            CloseHandle(h_thread);
                            CloseHandle(h_process);
                        } else {
                            CloseHandle(h_process);
                        }
                    }
                    return Err(e);
                }
            };

            let status = Arc::new(Mutex::new(InjectionStatus {
                running: true,
                process_id: pid,
                dll_loaded: true,
                state: IslandState::None,
                state_label: "已注入，等待游戏初始化...".into(),
                size: 0,
                uid: 0,
                message: format!("DLL 已加载（远端模块句柄 0x{module_handle:x}），正在下发配置"),
                injected_at: Some(Instant::now()),
            }));
            let config = Arc::new(Mutex::new(unlocker_cfg.clone()));
            let stop_flag = Arc::new(AtomicBool::new(false));

            let status_bg = Arc::clone(&status);
            let config_bg = Arc::clone(&config);
            let stop_bg = Arc::clone(&stop_flag);
            let pid_bg = pid;
            // 把裸句柄转成 usize 跨线程传递，在子线程内还原，满足 Rust Send 安全约束
            let h_thread_usize = h_thread as usize;
            let h_process_usize = h_process as usize;

            // 后台线程 500ms 周期同步共享内存（对应原版 PeriodicUpdateIslandEnvironmentAsync）
            thread::spawn(move || {
                let mut bad_ticks = 0u32;
                while !stop_bg.load(Ordering::Relaxed) {
                    thread::sleep(Duration::from_millis(500));

                    // 检查游戏进程是否仍在运行
                    let alive = unsafe {
                        let ph = OpenProcess(
                            0x1000, /* PROCESS_QUERY_LIMITED_INFORMATION */
                            0, pid_bg,
                        );
                        if ph.is_null() {
                            false
                        } else {
                            let mut code: u32 = 0;
                            extern "system" {
                                fn GetExitCodeProcess(
                                    h: *mut std::ffi::c_void,
                                    code: *mut u32,
                                ) -> i32;
                            }
                            let ok = GetExitCodeProcess(ph, &mut code);
                            CloseHandle(ph);
                            ok != 0 && code == 259 /* STILL_ACTIVE */
                        }
                    };
                    if !alive {
                        if let Ok(mut st) = status_bg.lock() {
                            st.running = false;
                            st.state = IslandState::Stopped;
                            st.state_label = IslandState::Stopped.label().into();
                            st.message = "游戏进程已退出".into();
                        }
                        break;
                    }

                    // 前后台帧率切换
                    let mut fg_pid: u32 = 0;
                    unsafe {
                        let fg = GetForegroundWindow();
                        if !fg.is_null() {
                            GetWindowThreadProcessId(fg, &mut fg_pid);
                        }
                    }
                    if let Ok(cfg) = config_bg.lock() {
                        let effective = cfg.for_island(cfg.enabled);
                        let fps = select_target_fps(
                            effective.enable_fps,
                            effective.target_fps,
                            effective.background_fps_enabled,
                            effective.background_target_fps,
                            pid_bg,
                            fg_pid,
                        );
                        let mut updated = IslandEnvironment::default();
                        effective.apply_to(&mut updated, is_oversea, fps);
                        mapping.write_env(&updated);
                    }

                    // 回读状态
                    let (size, raw_state, last_err, uid) = mapping.read_view();
                    let state = IslandState::from_raw(raw_state);
                    if let Ok(mut st) = status_bg.lock() {
                        st.size = size;
                        st.uid = uid;
                        st.state = state;
                        st.state_label = state.label().to_string();
                        match state {
                            IslandState::Started => {
                                bad_ticks = 0;
                                st.message = format!(
                                    "解锁器运行正常 · 目标游戏 PID {pid_bg} · 游戏内 UID {}",
                                    if uid > 0 {
                                        uid.to_string()
                                    } else {
                                        "未登录".into()
                                    }
                                );
                            }
                            IslandState::Error => {
                                st.message = format!("DLL 初始化出错（错误码 {last_err}）");
                            }
                            _ => {
                                bad_ticks += 1;
                                st.message = format!("等待 DLL 响应...（状态 {raw_state}）");
                                if bad_ticks >= 20 {
                                    st.message = "DLL 长时间未进入 Started 状态：当前游戏版本特征码可能未匹配".into();
                                }
                            }
                        }
                    }
                }
                drop(mapping);
                unsafe {
                    let ht = h_thread_usize as *mut std::ffi::c_void;
                    let hp = h_process_usize as *mut std::ffi::c_void;
                    if owned_handles && !ht.is_null() {
                        CloseHandle(ht);
                    }
                    if !hp.is_null() {
                        CloseHandle(hp);
                    }
                }
            });

            Ok(Arc::new(Self {
                status,
                config,
                stop_flag,
                process_id: pid,
            }))
        }
    }

    pub fn snapshot(&self) -> InjectionStatus {
        self.status.lock().map(|s| s.clone()).unwrap_or_default()
    }

    pub fn update_config<F: FnOnce(&mut UnlockerOptions)>(&self, f: F) {
        if let Ok(mut cfg) = self.config.lock() {
            f(&mut cfg);
        }
    }

    pub fn stop(&self) {
        self.stop_flag.store(true, Ordering::Relaxed);
    }

    pub fn process_id(&self) -> u32 {
        self.process_id
    }

    /// 纯内存会话占位（供测试验证会话管理与停止语义，不启动后台线程、不打开任何进程或共享内存）。
    #[doc(hidden)]
    pub fn in_memory_stub_for_test(pid: u32) -> Arc<Self> {
        Arc::new(Self {
            status: Arc::new(Mutex::new(InjectionStatus {
                running: true,
                process_id: pid,
                ..InjectionStatus::default()
            })),
            config: Arc::new(Mutex::new(UnlockerOptions::default())),
            stop_flag: Arc::new(AtomicBool::new(false)),
            process_id: pid,
        })
    }
}

impl Drop for InjectionSession {
    fn drop(&mut self) {
        self.stop();
    }
}

/// 在系统中查找正在运行的游戏进程 PID（ToolHelp 快照，仅进程名匹配，不读取内存内容）。
pub fn find_game_pid() -> Option<u32> {
    find_pids_by_names(&["yuanshen.exe", "genshinimpact.exe"])
        .into_iter()
        .next()
}

/// 按可执行文件名（不区分大小写）查找所有匹配的进程 PID。
pub fn find_pids_by_names(names: &[&str]) -> Vec<u32> {
    #[cfg(windows)]
    {
        unsafe {
            extern "system" {
                fn CreateToolhelp32Snapshot(
                    dw_flags: u32,
                    th32_process_id: u32,
                ) -> *mut std::ffi::c_void;
                fn Process32FirstW(
                    h_snapshot: *mut std::ffi::c_void,
                    lppe: *mut ProcessEntry32W,
                ) -> i32;
                fn Process32NextW(
                    h_snapshot: *mut std::ffi::c_void,
                    lppe: *mut ProcessEntry32W,
                ) -> i32;
            }
            const TH32CS_SNAPPROCESS: u32 = 0x0000_0002;
            #[repr(C)]
            struct ProcessEntry32W {
                dw_size: u32,
                cnt_usage: u32,
                th32_process_id: u32,
                th32_default_heap_id: usize,
                th32_module_id: u32,
                cnt_threads: u32,
                th32_parent_process_id: u32,
                pc_pri_class_base: i32,
                dw_flags: u32,
                sz_exe_file: [u16; 260],
            }
            let snap = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
            if snap.is_null() || snap as isize == -1 {
                return Vec::new();
            }
            let mut pe = ProcessEntry32W {
                dw_size: std::mem::size_of::<ProcessEntry32W>() as u32,
                cnt_usage: 0,
                th32_process_id: 0,
                th32_default_heap_id: 0,
                th32_module_id: 0,
                cnt_threads: 0,
                th32_parent_process_id: 0,
                pc_pri_class_base: 0,
                dw_flags: 0,
                sz_exe_file: [0u16; 260],
            };
            let targets: Vec<String> = names.iter().map(|n| n.to_lowercase()).collect();
            let mut found = Vec::new();
            if Process32FirstW(snap, &mut pe) != 0 {
                loop {
                    let len = pe.sz_exe_file.iter().position(|&c| c == 0).unwrap_or(260);
                    let name = String::from_utf16_lossy(&pe.sz_exe_file[..len]).to_lowercase();
                    if targets.contains(&name) {
                        found.push(pe.th32_process_id);
                    }
                    if Process32NextW(snap, &mut pe) == 0 {
                        break;
                    }
                }
            }
            win32::CloseHandle(snap);
            found
        }
    }
    #[cfg(not(windows))]
    {
        let _ = names;
        Vec::new()
    }
}

/// 读取运行中游戏模块内某个 RVA 的值（通用只读内存查看，便于高级调试；不做写操作）。
pub fn read_module_bytes(pid: u32, rva: usize, len: usize) -> AppResult<Vec<u8>> {
    #[cfg(windows)]
    {
        use win32::*;
        unsafe {
            extern "system" {
                fn CreateToolhelp32Snapshot(
                    dw_flags: u32,
                    th32_process_id: u32,
                ) -> *mut std::ffi::c_void;
                fn Module32FirstW(
                    h_snapshot: *mut std::ffi::c_void,
                    lpme: *mut ModuleEntry32W,
                ) -> i32;
                fn Module32NextW(
                    h_snapshot: *mut std::ffi::c_void,
                    lpme: *mut ModuleEntry32W,
                ) -> i32;
            }
            #[repr(C)]
            struct ModuleEntry32W {
                dw_size: u32,
                th32_module_id: u32,
                th32_process_id: u32,
                glblcnt_usage: u32,
                proccnt_usage: u32,
                mod_base_addr: *mut u8,
                mod_base_size: u32,
                h_module: *mut std::ffi::c_void,
                sz_module: [u16; 256],
                sz_exe_path: [u16; 260],
            }
            const TH32CS_SNAPMODULE: u32 = 0x0000_0008;
            const TH32CS_SNAPMODULE32: u32 = 0x0000_0010;
            let snap = CreateToolhelp32Snapshot(TH32CS_SNAPMODULE | TH32CS_SNAPMODULE32, pid);
            if snap.is_null() || snap as isize == -1 {
                return Err(AppError::InvalidInput("创建模块快照失败".into()));
            }
            let mut me = ModuleEntry32W {
                dw_size: std::mem::size_of::<ModuleEntry32W>() as u32,
                th32_module_id: 0,
                th32_process_id: 0,
                glblcnt_usage: 0,
                proccnt_usage: 0,
                mod_base_addr: std::ptr::null_mut(),
                mod_base_size: 0,
                h_module: std::ptr::null_mut(),
                sz_module: [0u16; 256],
                sz_exe_path: [0u16; 260],
            };
            let mut base = None;
            if Module32FirstW(snap, &mut me) != 0 {
                loop {
                    let name = String::from_utf16_lossy(
                        &me.sz_module[..me.sz_module.iter().position(|&c| c == 0).unwrap_or(256)],
                    )
                    .to_lowercase();
                    if name == "yuanshen.exe" || name == "genshinimpact.exe" {
                        base = Some(me.mod_base_addr);
                        break;
                    }
                    if Module32NextW(snap, &mut me) == 0 {
                        break;
                    }
                }
            }
            CloseHandle(snap);
            let base = base.ok_or_else(|| AppError::InvalidInput("未找到游戏主模块".into()))?;

            let hp = OpenProcess(0x0010 /* PROCESS_VM_READ */, 0, pid);
            if hp.is_null() {
                return Err(AppError::InvalidInput(
                    "OpenProcess(PROCESS_VM_READ) 权限不足，请以管理员身份运行".into(),
                ));
            }
            let mut out = vec![0u8; len];
            let mut read = 0usize;
            let ok = ReadProcessMemory(
                hp,
                base.add(rva) as *const std::ffi::c_void,
                out.as_mut_ptr() as *mut std::ffi::c_void,
                len,
                &mut read,
            );
            CloseHandle(hp);
            if ok == 0 {
                return Err(AppError::InvalidInput(
                    "ReadProcessMemory 读取失败（目标地址未映射？）".into(),
                ));
            }
            out.truncate(read);
            Ok(out)
        }
    }
    #[cfg(not(windows))]
    {
        let _ = (pid, rva, len);
        Err(AppError::InvalidInput("仅 Windows 支持".into()))
    }
}

/// 取消对参数未使用警告的兼容：公开给 UI 的状态机事件桥接辅助。
pub struct InjectionEventBridge {
    tx: mpsc::Sender<InjectionStatus>,
}

impl InjectionEventBridge {
    pub fn new(tx: mpsc::Sender<InjectionStatus>) -> Self {
        Self { tx }
    }

    pub fn emit(&self, status: InjectionStatus) {
        let _ = self.tx.send(status);
    }
}
