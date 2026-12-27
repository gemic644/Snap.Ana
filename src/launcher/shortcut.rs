//! 桌面快捷方式创建：使用 Windows 原生 `IShellLinkW` / `IShellLinkDataList` COM 接口创建 `.lnk`，
//! 并通过 `SLDF_RUNAS_USER` 标志实现「双击始终以管理员身份运行」。
//!
//! 游戏启动快捷方式指向 Snap.Ana 本体并附带 `--launch-game`：双击经 UAC 提权启动 Ana，
//! 由 Ana 以当前启动参数自动启动游戏并注入。不能直接指向游戏可执行文件：
//! 注入方（Ana）必须拥有不低于目标游戏的权限，否则非管理员 Ana 无法注入被提权的游戏。

use std::path::PathBuf;

use crate::error::{AppError, AppResult};

/// 管理员模式快捷方式文件名（与安装包创建的普通模式 Snap.Ana.lnk 区分，避免覆盖普通入口）。
pub const ADMIN_SHORTCUT_FILE_NAME: &str = "Snap.Ana（管理员）.lnk";
/// 游戏启动快捷方式文件名。
pub const GAME_SHORTCUT_FILE_NAME: &str = "原神.lnk";
/// 游戏启动快捷方式固定参数：启动 Ana 后自动按当前配置启动游戏并注入。
pub const GAME_SHORTCUT_LAUNCH_ARG: &str = "--launch-game";

/// 在桌面创建指向当前可执行文件的管理员模式快捷方式（双击经 UAC 以管理员启动）。
/// 返回生成的 `.lnk` 文件完整路径。
pub fn create_admin_desktop_shortcut() -> AppResult<PathBuf> {
    let desktop = dirs::desktop_dir().ok_or_else(|| AppError::Io("无法获取系统桌面目录".into()))?;
    create_admin_shortcut_in(&desktop)
}

/// 在指定目录创建管理员模式快捷方式（目标为当前可执行文件）。
pub fn create_admin_shortcut_in(dir: &std::path::Path) -> AppResult<PathBuf> {
    std::fs::create_dir_all(dir)?;
    let exe =
        std::env::current_exe().map_err(|e| AppError::Io(format!("无法获取当前程序路径：{e}")))?;
    create_admin_shortcut_at(&dir.join(ADMIN_SHORTCUT_FILE_NAME), &exe)
}

fn create_admin_shortcut_at(
    path: &std::path::Path,
    target_exe: &std::path::Path,
) -> AppResult<PathBuf> {
    #[cfg(windows)]
    {
        windows_shortcut::write_admin_shortcut(path, target_exe)?;
        windows_shortcut::verify_admin_shortcut(path, target_exe)?;
        Ok(path.to_path_buf())
    }
    #[cfg(not(windows))]
    {
        let _ = (path, target_exe);
        Err(AppError::InvalidInput(
            "仅 Windows 支持创建桌面快捷方式".into(),
        ))
    }
}

/// 在桌面创建游戏启动快捷方式：以管理员身份启动 Ana 并自动启动游戏（应用当前启动参数与注入配置）。
/// 返回生成的 `.lnk` 文件完整路径。
pub fn create_game_desktop_shortcut() -> AppResult<PathBuf> {
    let desktop = dirs::desktop_dir().ok_or_else(|| AppError::Io("无法获取系统桌面目录".into()))?;
    create_game_shortcut_in(&desktop)
}

/// 在指定目录创建游戏启动快捷方式（与桌面入口分离，便于测试验证）。
pub fn create_game_shortcut_in(dir: &std::path::Path) -> AppResult<PathBuf> {
    std::fs::create_dir_all(dir)?;
    let exe =
        std::env::current_exe().map_err(|e| AppError::Io(format!("无法获取当前程序路径：{e}")))?;
    let path = dir.join(GAME_SHORTCUT_FILE_NAME);
    #[cfg(windows)]
    {
        let args = [GAME_SHORTCUT_LAUNCH_ARG.to_string()];
        windows_shortcut::write_game_shortcut(&path, &exe, &args)?;
        windows_shortcut::verify_game_shortcut(&path, &exe)?;
        Ok(path)
    }
    #[cfg(not(windows))]
    {
        let _ = (path, exe);
        Err(AppError::InvalidInput(
            "仅 Windows 支持创建桌面快捷方式".into(),
        ))
    }
}

#[cfg(windows)]
mod windows_shortcut {
    use std::ffi::c_void;
    use std::os::windows::ffi::OsStrExt;
    use std::path::Path;

    use crate::error::{AppError, AppResult};
    use windows_sys::core::{GUID, HRESULT};
    use windows_sys::Win32::System::Com::{
        CoCreateInstance, CoInitializeEx, CoUninitialize, CLSCTX_INPROC_SERVER,
        COINIT_APARTMENTTHREADED, STGM_READ,
    };

    /// 快捷方式属性 -> 高级 ->「以管理员身份运行」（shlobj_core.h SLDF_RUNAS_USER）
    const SLDF_RUNAS_USER: u32 = 0x0000_2000;

    const CLSID_SHELL_LINK: GUID = GUID {
        data1: 0x0002_1401,
        data2: 0x0000,
        data3: 0x0000,
        data4: [0xc0, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x46],
    };
    const IID_ISHELL_LINK_W: GUID = GUID {
        data1: 0x0002_14f9,
        data2: 0x0000,
        data3: 0x0000,
        data4: [0xc0, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x46],
    };
    const IID_ISHELL_LINK_DATA_LIST: GUID = GUID {
        data1: 0x45e2_b4ae,
        data2: 0xb1c3,
        data3: 0x11d0,
        data4: [0xb9, 0x2f, 0x00, 0xa0, 0xc9, 0x03, 0x12, 0xe1],
    };
    const IID_IPERSIST_FILE: GUID = GUID {
        data1: 0x0000_010b,
        data2: 0x0000,
        data3: 0x0000,
        data4: [0xc0, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x46],
    };

    #[repr(C)]
    struct IUnknownVtbl {
        query_interface:
            unsafe extern "system" fn(*mut c_void, *const GUID, *mut *mut c_void) -> HRESULT,
        add_ref: unsafe extern "system" fn(*mut c_void) -> u32,
        release: unsafe extern "system" fn(*mut c_void) -> u32,
    }

    #[repr(C)]
    struct ShellLinkVtbl {
        base: IUnknownVtbl,
        get_path:
            unsafe extern "system" fn(*mut c_void, *mut u16, i32, *mut c_void, u32) -> HRESULT,
        _get_id_list: usize,
        _set_id_list: usize,
        _get_description: usize,
        _set_description: usize,
        _get_working_directory: usize,
        set_working_directory: unsafe extern "system" fn(*mut c_void, *const u16) -> HRESULT,
        get_arguments: unsafe extern "system" fn(*mut c_void, *mut u16, i32) -> HRESULT,
        set_arguments: unsafe extern "system" fn(*mut c_void, *const u16) -> HRESULT,
        _get_hotkey: usize,
        _set_hotkey: usize,
        _get_show_cmd: usize,
        _set_show_cmd: usize,
        _get_icon_location: usize,
        set_icon_location: unsafe extern "system" fn(*mut c_void, *const u16, i32) -> HRESULT,
        _set_relative_path: usize,
        _resolve: usize,
        set_path: unsafe extern "system" fn(*mut c_void, *const u16) -> HRESULT,
    }

    #[repr(C)]
    struct ShellLinkDataListVtbl {
        base: IUnknownVtbl,
        _add_data_block: usize,
        _copy_data_block: usize,
        _remove_data_block: usize,
        get_flags: unsafe extern "system" fn(*mut c_void, *mut u32) -> HRESULT,
        set_flags: unsafe extern "system" fn(*mut c_void, u32) -> HRESULT,
    }

    #[repr(C)]
    struct PersistFileVtbl {
        base: IUnknownVtbl,
        _get_class_id: usize,
        _is_dirty: usize,
        load: unsafe extern "system" fn(*mut c_void, *const u16, u32) -> HRESULT,
        save: unsafe extern "system" fn(*mut c_void, *const u16, i32) -> HRESULT,
        _save_completed: usize,
        _get_cur_file: usize,
    }

    struct ComPtr(*mut c_void);

    impl Drop for ComPtr {
        fn drop(&mut self) {
            if !self.0.is_null() {
                unsafe {
                    let vtbl: &IUnknownVtbl = vtbl_of(self.0);
                    (vtbl.release)(self.0);
                }
            }
        }
    }

    unsafe fn vtbl_of<'a, T>(obj: *mut c_void) -> &'a T {
        // COM 接口指针的首字段是 vtable 指针（&*const vtable）
        unsafe { &*(*(obj as *const *const T)) }
    }

    struct ComScope(bool);

    impl ComScope {
        /// 在当前线程初始化 COM（STA）。若调用线程已初始化（S_FALSE 或已是 MTA 的 RPC_E_CHANGED_MODE），
        /// 直接复用且不调用 CoUninitialize。
        fn enter() -> AppResult<Self> {
            const RPC_E_CHANGED_MODE: HRESULT = 0x8001_0106u32 as i32;
            unsafe {
                let hr = CoInitializeEx(std::ptr::null(), COINIT_APARTMENTTHREADED as u32);
                if hr < 0 && hr != RPC_E_CHANGED_MODE {
                    check_hr("初始化 COM", hr)?;
                }
                Ok(Self(hr == 0))
            }
        }
    }

    impl Drop for ComScope {
        fn drop(&mut self) {
            if self.0 {
                unsafe { CoUninitialize() };
            }
        }
    }

    fn check_hr(op: &str, hr: HRESULT) -> AppResult<()> {
        if hr < 0 {
            Err(AppError::Io(format!(
                "{op}失败（HRESULT = 0x{:08X}）",
                hr as u32
            )))
        } else {
            Ok(())
        }
    }

    fn wide_str(s: &std::ffi::OsStr) -> Vec<u16> {
        s.encode_wide().chain(Some(0)).collect()
    }

    fn new_shell_link() -> AppResult<(ComPtr, &'static ShellLinkVtbl)> {
        unsafe {
            let mut raw: *mut c_void = std::ptr::null_mut();
            check_hr(
                "创建 IShellLink 实例",
                CoCreateInstance(
                    &CLSID_SHELL_LINK,
                    std::ptr::null_mut(),
                    CLSCTX_INPROC_SERVER,
                    &IID_ISHELL_LINK_W,
                    &mut raw,
                ),
            )?;
            let obj = ComPtr(raw);
            Ok((obj, vtbl_of(raw)))
        }
    }

    unsafe fn data_list(this: *mut c_void) -> AppResult<(ComPtr, &'static ShellLinkDataListVtbl)> {
        let mut out: *mut c_void = std::ptr::null_mut();
        let base: &IUnknownVtbl = unsafe { vtbl_of(this) };
        check_hr("查询 IShellLinkDataList 接口", unsafe {
            (base.query_interface)(this, &IID_ISHELL_LINK_DATA_LIST, &mut out)
        })?;
        Ok((ComPtr(out), vtbl_of(out)))
    }

    pub(super) fn write_admin_shortcut(lnk_path: &Path, target_exe: &Path) -> AppResult<()> {
        let _com = ComScope::enter()?;
        unsafe {
            let (link, link_vtbl) = new_shell_link()?;
            let this = link.0;

            let target_w = wide_str(target_exe.as_os_str());
            check_hr(
                "设置快捷方式目标路径",
                (link_vtbl.set_path)(this, target_w.as_ptr()),
            )?;
            check_hr(
                "设置快捷方式图标",
                (link_vtbl.set_icon_location)(this, target_w.as_ptr(), 0),
            )?;

            let (dl, dl_vtbl) = data_list(this)?;
            let mut flags = 0u32;
            check_hr("读取快捷方式标志位", (dl_vtbl.get_flags)(dl.0, &mut flags))?;
            check_hr(
                "设置以管理员身份运行标志",
                (dl_vtbl.set_flags)(dl.0, flags | SLDF_RUNAS_USER),
            )?;

            let mut pf_raw: *mut c_void = std::ptr::null_mut();
            check_hr(
                "查询 IPersistFile 接口",
                (link_vtbl.base.query_interface)(this, &IID_IPERSIST_FILE, &mut pf_raw),
            )?;
            let pf = ComPtr(pf_raw);
            let pf_vtbl: &PersistFileVtbl = vtbl_of(pf.0);
            let lnk_w = wide_str(lnk_path.as_os_str());
            check_hr("保存快捷方式文件", (pf_vtbl.save)(pf.0, lnk_w.as_ptr(), 1))?;
            Ok(())
        }
    }

    pub(super) fn write_game_shortcut(
        lnk_path: &Path,
        target_exe: &Path,
        args: &[String],
    ) -> AppResult<()> {
        let _com = ComScope::enter()?;
        unsafe {
            let (link, link_vtbl) = new_shell_link()?;
            let this = link.0;

            let target_w = wide_str(target_exe.as_os_str());
            check_hr(
                "设置快捷方式目标路径",
                (link_vtbl.set_path)(this, target_w.as_ptr()),
            )?;
            check_hr(
                "设置快捷方式图标",
                (link_vtbl.set_icon_location)(this, target_w.as_ptr(), 0),
            )?;
            if let Some(dir) = target_exe.parent() {
                let dir_w = wide_str(dir.as_os_str());
                check_hr(
                    "设置快捷方式工作目录",
                    (link_vtbl.set_working_directory)(this, dir_w.as_ptr()),
                )?;
            }
            if !args.is_empty() {
                let arg_str = args
                    .iter()
                    .map(|a| {
                        if a.contains(' ') || a.contains('"') {
                            format!("\"{}\"", a.replace('"', "\\\""))
                        } else {
                            a.clone()
                        }
                    })
                    .collect::<Vec<_>>()
                    .join(" ");
                let args_w: Vec<u16> = arg_str.encode_utf16().chain(Some(0)).collect();
                check_hr(
                    "设置快捷方式启动参数",
                    (link_vtbl.set_arguments)(this, args_w.as_ptr()),
                )?;
            }

            let (dl, dl_vtbl) = data_list(this)?;
            let mut flags = 0u32;
            check_hr("读取快捷方式标志位", (dl_vtbl.get_flags)(dl.0, &mut flags))?;
            check_hr(
                "设置以管理员身份运行标志",
                (dl_vtbl.set_flags)(dl.0, flags | SLDF_RUNAS_USER),
            )?;

            let mut pf_raw: *mut c_void = std::ptr::null_mut();
            check_hr(
                "查询 IPersistFile 接口",
                (link_vtbl.base.query_interface)(this, &IID_IPERSIST_FILE, &mut pf_raw),
            )?;
            let pf = ComPtr(pf_raw);
            let pf_vtbl: &PersistFileVtbl = vtbl_of(pf.0);
            let lnk_w = wide_str(lnk_path.as_os_str());
            check_hr(
                "保存游戏快捷方式文件",
                (pf_vtbl.save)(pf.0, lnk_w.as_ptr(), 1),
            )?;
            Ok(())
        }
    }

    pub(super) fn verify_game_shortcut(lnk_path: &Path, expected_target: &Path) -> AppResult<()> {
        let _com = ComScope::enter()?;
        unsafe {
            let (link, link_vtbl) = new_shell_link()?;
            let mut pf_raw: *mut c_void = std::ptr::null_mut();
            check_hr(
                "查询 IPersistFile 接口",
                (link_vtbl.base.query_interface)(link.0, &IID_IPERSIST_FILE, &mut pf_raw),
            )?;
            let pf = ComPtr(pf_raw);
            let pf_vtbl: &PersistFileVtbl = vtbl_of(pf.0);
            let lnk_w = wide_str(lnk_path.as_os_str());
            check_hr(
                "加载已保存的游戏快捷方式",
                (pf_vtbl.load)(pf.0, lnk_w.as_ptr(), STGM_READ),
            )?;

            let (dl, dl_vtbl) = data_list(link.0)?;
            let mut flags = 0u32;
            check_hr("回读快捷方式标志位", (dl_vtbl.get_flags)(dl.0, &mut flags))?;
            if flags & SLDF_RUNAS_USER == 0 {
                return Err(AppError::Io(
                    "游戏快捷方式未包含「以管理员身份运行」标志".into(),
                ));
            }
            let mut arg_buf = [0u16; 260];
            check_hr(
                "回读游戏快捷方式启动参数",
                (link_vtbl.get_arguments)(link.0, arg_buf.as_mut_ptr(), arg_buf.len() as i32),
            )?;
            let arg_len = arg_buf
                .iter()
                .position(|&c| c == 0)
                .unwrap_or(arg_buf.len());
            let got_args = String::from_utf16_lossy(&arg_buf[..arg_len]);
            if got_args != super::GAME_SHORTCUT_LAUNCH_ARG {
                return Err(AppError::Io(format!(
                    "游戏快捷方式启动参数不一致：期望 {}，实际 {}",
                    super::GAME_SHORTCUT_LAUNCH_ARG,
                    got_args
                )));
            }
            let mut buf = [0u16; 260];
            check_hr(
                "回读游戏快捷方式目标路径",
                (link_vtbl.get_path)(
                    link.0,
                    buf.as_mut_ptr(),
                    buf.len() as i32,
                    std::ptr::null_mut(),
                    0,
                ),
            )?;
            let len = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
            let got = std::path::PathBuf::from(String::from_utf16_lossy(&buf[..len]));
            if !got
                .to_string_lossy()
                .eq_ignore_ascii_case(&expected_target.to_string_lossy())
            {
                return Err(AppError::Io(format!(
                    "游戏快捷方式目标路径不一致：期望 {}，实际 {}",
                    expected_target.display(),
                    got.display()
                )));
            }
            Ok(())
        }
    }

    pub(super) fn verify_admin_shortcut(lnk_path: &Path, expected_target: &Path) -> AppResult<()> {
        let _com = ComScope::enter()?;
        unsafe {
            let (link, link_vtbl) = new_shell_link()?;
            let mut pf_raw: *mut c_void = std::ptr::null_mut();
            check_hr(
                "查询 IPersistFile 接口",
                (link_vtbl.base.query_interface)(link.0, &IID_IPERSIST_FILE, &mut pf_raw),
            )?;
            let pf = ComPtr(pf_raw);
            let pf_vtbl: &PersistFileVtbl = vtbl_of(pf.0);
            let lnk_w = wide_str(lnk_path.as_os_str());
            check_hr(
                "加载已保存的快捷方式",
                (pf_vtbl.load)(pf.0, lnk_w.as_ptr(), STGM_READ),
            )?;

            let (dl, dl_vtbl) = data_list(link.0)?;
            let mut flags = 0u32;
            check_hr("回读快捷方式标志位", (dl_vtbl.get_flags)(dl.0, &mut flags))?;
            if flags & SLDF_RUNAS_USER == 0 {
                return Err(AppError::Io(
                    "快捷方式已保存，但回读校验未检测到「以管理员身份运行」标志".into(),
                ));
            }

            let mut buf = [0u16; 260];
            check_hr(
                "回读快捷方式目标路径",
                (link_vtbl.get_path)(
                    link.0,
                    buf.as_mut_ptr(),
                    buf.len() as i32,
                    std::ptr::null_mut(),
                    0,
                ),
            )?;
            let len = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
            let got = std::path::PathBuf::from(String::from_utf16_lossy(&buf[..len]));
            if !got
                .to_string_lossy()
                .eq_ignore_ascii_case(&expected_target.to_string_lossy())
            {
                return Err(AppError::Io(format!(
                    "快捷方式目标路径不一致：期望 {}，实际 {}",
                    expected_target.display(),
                    got.display()
                )));
            }
            Ok(())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shortcut_file_name_does_not_clobber_normal_shortcut() {
        assert_ne!(ADMIN_SHORTCUT_FILE_NAME, "Snap.Ana.lnk");
        assert!(ADMIN_SHORTCUT_FILE_NAME.ends_with(".lnk"));
    }

    #[cfg(windows)]
    #[test]
    fn writes_and_verifies_runas_shortcut() {
        let dir = tempfile::tempdir().unwrap();
        let lnk = dir.path().join("admin.lnk");
        let target = std::env::current_exe().unwrap();
        create_admin_shortcut_at(&lnk, &target).expect("create admin shortcut");
        assert!(lnk.is_file());

        // 目标不匹配时应被回读校验拒绝
        let wrong_target = std::env::temp_dir().join("definitely-not-target.exe");
        let err = windows_shortcut::verify_admin_shortcut(&lnk, &wrong_target);
        assert!(err.is_err(), "mismatched target must fail verification");
    }

    #[cfg(windows)]
    #[test]
    fn writes_and_verifies_game_launch_shortcut() {
        let dir = tempfile::tempdir().unwrap();
        let target = std::env::current_exe().unwrap();
        let lnk = create_game_shortcut_in(dir.path()).expect("create game launch shortcut");
        assert!(lnk.is_file());
        assert!(lnk.file_name().unwrap().to_string_lossy().contains("原神"));

        // 回读校验：目标为当前 Ana 可执行文件、带管理员标志且参数为 --launch-game
        windows_shortcut::verify_game_shortcut(&lnk, &target).expect("verify game shortcut");

        let wrong_target = std::env::temp_dir().join("not-the-game-exe.exe");
        assert!(windows_shortcut::verify_game_shortcut(&lnk, &wrong_target).is_err());
    }
}
