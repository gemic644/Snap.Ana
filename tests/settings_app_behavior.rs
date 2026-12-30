//! 设置页右栏「应用行为」交互测试：
//! - 移除误导性的 `>` 箭头与折叠混用，删除「游戏启动快捷方式」与占位的普通快捷方式入口
//! - 「检查更新」点击有明确反馈（离线时弹出离线提示）
//! - 「创建管理员桌面快捷方式」真实生成带 SLDF_RUNAS_USER 标志的 .lnk 快捷方式（在临时目录验证，不触碰用户桌面）

use std::sync::Arc;
use std::time::Duration;

use cpui::accesskit::Role;
use cpui_test::{Harness, Setup};
use snap_ana::config::AppSettings;
use snap_ana::launcher::shortcut::ADMIN_SHORTCUT_FILE_NAME;
use snap_ana::storage::Database;
use snap_ana::ui::{Page, SnapAnaApp};

fn make_harness() -> (Harness<SnapAnaApp>, tempfile::TempDir, tempfile::TempDir) {
    static INIT: std::sync::Once = std::sync::Once::new();
    INIT.call_once(|| {
        let dir =
            std::env::temp_dir().join(format!("snap-ana-settings-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).ok();
        std::env::set_var("SNAP_HUTAO_DATA_DIR", &dir);
    });
    let db_dir = tempfile::tempdir().unwrap();
    let db = Arc::new(Database::open(&db_dir.path().join("ui.sqlite")).unwrap());
    let shortcut_dir = tempfile::tempdir().unwrap();
    let mut settings = AppSettings::default();
    settings.auto_check_update = false;
    let mut app = SnapAnaApp::new(db, settings);
    app.offline_mode = true;
    app.page = Page::Settings;
    app.shortcut_dir_override = Some(shortcut_dir.path().to_path_buf());
    let mut h = Harness::with(Setup::new().size(1920.0, 1200.0).motion(false), app);
    h.advance(Duration::from_millis(400));
    (h, db_dir, shortcut_dir)
}

fn click_button_named(h: &mut Harness<SnapAnaApp>, label: &str) {
    let btn = h
        .all(Role::Button)
        .into_iter()
        .find(|b| b.name() == Some(label))
        .unwrap_or_else(|| panic!("button {label:?} not found in settings right column"));
    h.click_at(btn.center());
    h.advance(Duration::from_millis(300));
}

fn has_status_containing(h: &Harness<SnapAnaApp>, needle: &str) -> bool {
    h.all(Role::Status)
        .iter()
        .any(|el| el.name().is_some_and(|n| n.contains(needle)))
}

#[test]
fn right_column_removes_game_shortcut_and_misleading_arrows() {
    let (h, _db_dir, _shortcut_dir) = make_harness();

    assert!(
        h.find(Role::Label, "在桌面上创建游戏启动快捷方式")
            .is_none(),
        "game launch shortcut entry must be removed"
    );
    assert!(
        h.find(Role::Label, "在桌面上创建新的快捷方式").is_none(),
        "unimplemented normal shortcut placeholder must be replaced"
    );
    // 管理员模式不再是 CPUI collapsible 折叠按钮，而是直接展示说明与动作按钮的分区
    assert!(h.find(Role::Button, "管理员模式").is_none());
    assert!(h.find(Role::Label, "管理员模式").is_some());

    assert!(h.find(Role::Button, "立即检查").is_some());
    assert!(h.find(Role::Button, "创建").is_some());
    // 原占位 link_row 不是 Button 角色且无任何交互反馈
    assert!(h.find(Role::Button, "检查更新").is_none());
}

#[test]
fn check_update_button_gives_immediate_feedback() {
    let (mut h, _db_dir, _shortcut_dir) = make_harness();
    assert!(!h.app.update_checking);

    click_button_named(&mut h, "立即检查");
    assert!(
        has_status_containing(&h, "离线模式"),
        "clicking check update must show immediate feedback toast"
    );

    // 点击行左侧标题文字区域，同样触发检查更新
    let next_toast_before = h.all(Role::Status).len();
    let title = h.get(Role::Label, "检查更新");
    h.click_at(title.center());
    h.advance(Duration::from_millis(300));
    assert!(
        h.all(Role::Status).len() >= next_toast_before
            && h.all(Role::Status)
                .iter()
                .any(|el| el.name().is_some_and(|n| n.contains("离线模式"))),
        "clicking anywhere on the action row must also trigger update check"
    );
}

#[cfg(windows)]
#[test]
fn create_admin_shortcut_row_body_click_also_works() {
    let (mut h, _db_dir, shortcut_dir) = make_harness();
    let title = h.get(Role::Label, "创建管理员桌面快捷方式");
    h.click_at(title.center());
    h.advance(Duration::from_millis(300));
    assert!(shortcut_dir.path().join(ADMIN_SHORTCUT_FILE_NAME).is_file());
}

#[cfg(windows)]
#[test]
fn create_admin_shortcut_button_writes_runas_lnk() {
    use windows_sys::Win32::System::Com::STGM_READ;

    let (mut h, _db_dir, shortcut_dir) = make_harness();
    let expected_lnk = shortcut_dir.path().join(ADMIN_SHORTCUT_FILE_NAME);
    assert!(!expected_lnk.exists());

    click_button_named(&mut h, "创建");

    assert!(
        expected_lnk.is_file(),
        "expected admin shortcut at {}",
        expected_lnk.display()
    );
    assert!(
        has_status_containing(&h, "已创建管理员桌面快捷方式"),
        "successful shortcut creation must show a success toast"
    );

    // 用独立的 ShellLink COM 对象加载文件，确认系统读到的快捷方式带有「以管理员身份运行」标志
    #[link(name = "ole32")]
    extern "system" {
        fn CoInitializeEx(pv: *const std::ffi::c_void, mode: u32) -> i32;
        fn CoCreateInstance(
            clsid: *const windows_sys::core::GUID,
            outer: *mut std::ffi::c_void,
            ctx: u32,
            iid: *const windows_sys::core::GUID,
            ppv: *mut *mut std::ffi::c_void,
        ) -> i32;
        fn CoUninitialize();
    }

    unsafe {
        let hr_init = CoInitializeEx(std::ptr::null(), 2u32);
        let coinit_done = hr_init == 0;

        let clsid = windows_sys::core::GUID::from_u128(0x00021401_0000_0000_c000_000000000046);
        let iid_link = windows_sys::core::GUID::from_u128(0x000214f9_0000_0000_c000_000000000046);
        let iid_dl = windows_sys::core::GUID::from_u128(0x45e2b4ae_b1c3_11d0_b92f_00a0c90312e1);
        let iid_pf = windows_sys::core::GUID::from_u128(0x0000010b_0000_0000_c000_000000000046);

        let mut link: *mut std::ffi::c_void = std::ptr::null_mut();
        assert_eq!(
            CoCreateInstance(&clsid, std::ptr::null_mut(), 1, &iid_link, &mut link),
            0
        );

        let link_vtbl = *(link as *const *const usize);
        let query_interface: unsafe extern "system" fn(
            *mut std::ffi::c_void,
            *const windows_sys::core::GUID,
            *mut *mut std::ffi::c_void,
        ) -> i32 = std::mem::transmute(*link_vtbl);
        let release: unsafe extern "system" fn(*mut std::ffi::c_void) -> u32 =
            std::mem::transmute(*link_vtbl.add(2));

        let mut pf: *mut std::ffi::c_void = std::ptr::null_mut();
        assert_eq!(query_interface(link, &iid_pf, &mut pf), 0);
        let pf_vtbl = *(pf as *const *const usize);
        let load: unsafe extern "system" fn(*mut std::ffi::c_void, *const u16, u32) -> i32 =
            std::mem::transmute(*pf_vtbl.add(5));
        let pf_release: unsafe extern "system" fn(*mut std::ffi::c_void) -> u32 =
            std::mem::transmute(*pf_vtbl.add(2));

        let path_wide: Vec<u16> = expected_lnk
            .as_os_str()
            .to_string_lossy()
            .encode_utf16()
            .chain(Some(0))
            .collect();
        assert_eq!(load(pf, path_wide.as_ptr(), STGM_READ), 0);

        let mut dl: *mut std::ffi::c_void = std::ptr::null_mut();
        assert_eq!(query_interface(link, &iid_dl, &mut dl), 0);
        let dl_vtbl = *(dl as *const *const usize);
        let get_flags: unsafe extern "system" fn(*mut std::ffi::c_void, *mut u32) -> i32 =
            std::mem::transmute(*dl_vtbl.add(6));
        let dl_release: unsafe extern "system" fn(*mut std::ffi::c_void) -> u32 =
            std::mem::transmute(*dl_vtbl.add(2));

        let mut flags = 0u32;
        assert_eq!(get_flags(dl, &mut flags), 0);
        assert_ne!(
            flags & 0x2000,
            0,
            "SLDF_RUNAS_USER must be set on desktop shortcut"
        );

        dl_release(dl);
        pf_release(pf);
        release(link);
        if coinit_done {
            CoUninitialize();
        }
    }
}
