//! 真实用户工作流 UI 交互测试（基于 `cpui-test` 辅助功能树 + 真实鼠标/键盘事件 + 模拟文件对话框结果）：
//! 模拟玩家在实际界面上的完整操作链路，并断言内存状态、SQLite 持久化与导出文件内容。
//!
//! 说明：`HutaoApp::ui` 每帧调用 `ui.set_themes(...)` 会保留主题动画时长，因此对话框与弹出菜单有淡入过程；
//! 测试中在交互后使用 `advance(400ms)` 推进虚拟时钟完成动画（确定性高，不依赖真实 sleep）。

mod common;

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use chrono::TimeZone;
use cpui::accesskit::Role;
use cpui_test::{Harness, Setup};
use snap_ana::config::AppSettings;
use snap_ana::interchange::export_uiaf;
use snap_ana::models::{GachaItem, Quality};
use snap_ana::storage::Database;
use snap_ana::ui::{HutaoApp, Page};

fn isolate_data_dir() {
    static INIT: std::sync::Once = std::sync::Once::new();
    INIT.call_once(|| {
        let dir =
            std::env::temp_dir().join(format!("snap-ana-ui-workflows-{}", std::process::id()));
        std::fs::create_dir_all(&dir).ok();
        std::env::set_var("SNAP_HUTAO_DATA_DIR", &dir);
    });
}

fn sample_pull(id: i64, uid: &str) -> GachaItem {
    GachaItem {
        id,
        uid: uid.to_string(),
        gacha_type: 301,
        query_type: 301,
        item_id: 10000046,
        name: "胡桃".into(),
        item_type: "角色".into(),
        quality: Quality::Five,
        time: chrono::FixedOffset::east_opt(8 * 3600)
            .unwrap()
            .with_ymd_and_hms(2026, 12, 20, 10, 0, 0)
            .single()
            .unwrap(),
        is_up_override: None,
    }
}

struct TestApp {
    h: Harness<HutaoApp>,
}

impl TestApp {
    fn new(db: Arc<Database>, mut settings: AppSettings) -> Self {
        isolate_data_dir();
        settings.auto_check_update = false;
        let mut app = HutaoApp::new(db, settings);
        app.offline_mode = true;
        app.note_loading = false;
        app.update_checking = false;
        let mut h = Harness::with(Setup::new().size(1600.0, 1000.0), app);
        h.advance(Duration::from_millis(300));
        Self { h }
    }

    fn fresh(settings: AppSettings) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("ui.sqlite");
        let db = Arc::new(Database::open(&path).unwrap());
        std::mem::forget(dir);
        Self::new(db, settings)
    }

    fn db_path(&self) -> &Path {
        &self.h.app.db.path
    }

    fn settle(&mut self) {
        self.h.advance(Duration::from_millis(400));
    }

    fn navigate(&mut self, sidebar_label: &str) {
        self.h.click(Role::Link, sidebar_label);
        self.settle();
    }

    fn click_with_dialog(&mut self, role: Role, name: &str, paths: Vec<PathBuf>) {
        let out = self.h.click(role, name);
        if let Some((id, _)) = out.file_dialog {
            self.h.ctx.input.file_dialog = Some((id, paths));
            self.settle();
            return;
        }
        let out2 = self.h.advance(Duration::from_millis(50));
        if let Some((id, _)) = out2.file_dialog {
            self.h.ctx.input.file_dialog = Some((id, paths));
        }
        self.settle();
    }

    fn click_first(&mut self, role: Role, name: &str) {
        let els = self.h.all(role);
        let target = els
            .iter()
            .find(|e| e.name() == Some(name))
            .unwrap_or_else(|| panic!("no {role:?} named {name:?} found"));
        let center = target.center();
        self.h.click_at(center);
        self.settle();
    }

    /// 持续滚动直到所有满足 `pred` 的元素进入窗口可视区域，返回它们的中心坐标列表
    fn scroll_buttons_into_view(&mut self, label: &str) -> Vec<(f32, f32)> {
        for _ in 0..120 {
            let centers: Vec<(f32, f32)> = self
                .h
                .all(Role::Button)
                .iter()
                .filter(|b| b.name() == Some(label))
                .map(|b| b.center())
                .filter(|&(_, y)| y > 60.0 && y < 960.0)
                .collect();
            if !centers.is_empty() {
                // 停止滚动惯性后再多画一帧，确保坐标稳定
                self.h.frame();
                let stable: Vec<(f32, f32)> = self
                    .h
                    .all(Role::Button)
                    .iter()
                    .filter(|b| b.name() == Some(label))
                    .map(|b| b.center())
                    .collect();
                return stable;
            }
            // 若按钮已在辅助功能树中但在窗口下方（y >= 960），向下滚动；否则先向下试探
            let need_up = self
                .h
                .all(Role::Button)
                .iter()
                .any(|b| b.name() == Some(label) && b.center().1 < 60.0);
            let dy = if need_up { -120.0 } else { 120.0 };
            self.h.scroll_at((700.0, 500.0), 0.0, dy);
            self.h.advance(Duration::from_millis(40));
        }
        panic!("button {label:?} could not be scrolled into visible viewport");
    }

    fn scroll_to_button_and_click(&mut self, label: &str) {
        let centers = self.scroll_buttons_into_view(label);
        self.h.click_at(centers[0]);
        self.settle();
    }
}

// ============================================================================
// 工作流 1：祈愿导出 -> 清空确认 -> 菜单导入恢复
// ============================================================================

#[test]
fn gacha_export_clear_confirm_and_uigf_import_restores_records() {
    let dir = tempfile::tempdir().unwrap();
    let db = Arc::new(Database::open(&dir.path().join("gacha_ui.sqlite")).unwrap());
    let mut t = TestApp::new(db, AppSettings::default());
    let temp_dir = tempfile::tempdir().unwrap();

    t.navigate("祈愿记录");
    t.h.click(Role::Button, "演示数据");
    t.settle();
    assert!(!t.h.app.items.is_empty(), "demo button populates items");
    let initial_count = t.h.app.items.len();

    // 1) 通过「…」菜单 ->「导出 UIGF v4」导出到临时文件
    t.h.click(Role::Button, "…");
    t.h.advance(Duration::from_millis(400));
    let menu_item =
        t.h.find(Role::MenuItem, "导出 UIGF v4")
            .expect("more menu popover must show 导出 UIGF v4 after animation");
    let out = t.h.click_at(menu_item.center());
    assert!(
        out.file_dialog.is_some(),
        "file dialog requested on release frame: {:?}",
        t.h.all(Role::MenuItem)
            .iter()
            .map(|m| m.name())
            .collect::<Vec<_>>()
    );
    let (dlg_id, _) = out.file_dialog.unwrap();
    let export_path = temp_dir.path().join("exported.uigf.json");
    t.h.ctx.input.file_dialog = Some((dlg_id, vec![export_path.clone()]));
    t.h.frame();
    t.settle();

    let ok = common::wait_until(Duration::from_secs(5), || {
        export_path.exists()
            && std::fs::metadata(&export_path)
                .map(|m| m.len() > 100)
                .unwrap_or(false)
    });
    assert!(ok, "exported UIGF file must be written by background task");
    t.settle();
    let (preview, _, ver) = snap_ana::uigf::import_uigf_file(&export_path).unwrap();
    assert_eq!(ver, "4.0");
    assert_eq!(preview.len(), initial_count);

    // 2) 到设置页点击「清空全部祈愿数据」，未确认前不删除，确认后清空
    t.navigate("设置");
    t.scroll_to_button_and_click("清空全部祈愿数据");
    assert!(t.h.app.confirm_clear_data);
    assert!(t.h.find(Role::Button, "全部清空").is_some());
    assert_eq!(t.h.app.db.load_items(None).unwrap().len(), initial_count);

    t.h.click(Role::Button, "全部清空");
    t.settle();
    assert_eq!(t.h.app.db.load_items(None).unwrap().len(), 0);
    assert!(t.h.app.items.is_empty());

    // 3) 回祈愿页通过菜单「导入 UIGF」恢复数据
    t.navigate("祈愿记录");
    t.h.click(Role::Button, "…");
    t.h.advance(Duration::from_millis(400));
    let import_item = t.h.find(Role::MenuItem, "导入 UIGF").unwrap();
    let out = t.h.click_at(import_item.center());
    let (dlg_id, _) = out.file_dialog.expect("导入 UIGF must open file dialog");
    t.h.ctx.input.file_dialog = Some((dlg_id, vec![export_path.clone()]));
    t.h.frame();

    let mut restored = false;
    for _ in 0..100 {
        t.h.advance(Duration::from_millis(50));
        if t.h.app.items.len() == initial_count {
            restored = true;
            break;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    assert!(
        restored && t.h.app.items.len() == initial_count,
        "UIGF import via menu must restore items into the active database (got {} vs {initial_count})",
        t.h.app.items.len()
    );
    let _ = t.db_path();
}

// ============================================================================
// 工作流 2：设置页按 UID 查看 / 删除单个档案与主题强调色持久化
// ============================================================================

#[test]
fn settings_delete_single_uid_archive_and_persist_accent_color() {
    let dir = tempfile::tempdir().unwrap();
    let db = Arc::new(Database::open(&dir.path().join("settings.sqlite")).unwrap());
    db.upsert_items(&[
        sample_pull(101, "123456789"),
        sample_pull(102, "123456789"),
        sample_pull(201, "612345678"),
    ])
    .unwrap();
    let mut settings = AppSettings::default();
    settings.uid_input = "123456789".into();

    let mut t = TestApp::new(Arc::clone(&db), settings);
    t.navigate("设置");

    let view_centers = t.scroll_buttons_into_view("查看");
    assert_eq!(
        view_centers.len(),
        2,
        "two UID archives listed in settings, got {view_centers:?}"
    );
    t.h.click_at(view_centers[0]);
    t.settle();

    assert_eq!(t.h.app.page, Page::Gacha);
    assert_eq!(t.h.app.uid_filter.as_deref(), Some("123456789"));
    assert!(t.h.app.items.iter().all(|i| i.uid == "123456789"));

    t.navigate("设置");
    let delete_centers = t.scroll_buttons_into_view("删除");
    assert!(!delete_centers.is_empty());
    t.h.click_at(delete_centers[0]);
    t.settle();
    assert!(t.h.app.confirm_delete_uid.is_some());

    t.click_first(Role::Button, "删除");
    let remaining = t.h.app.db.load_items(None).unwrap();
    assert_eq!(
        remaining.len(),
        1,
        "only the selected UID archive is deleted"
    );
    assert_ne!(remaining[0].uid, "123456789");

    for _ in 0..20 {
        t.h.scroll_at((700.0, 500.0), 0.0, -1000.0);
        t.h.advance(Duration::from_millis(30));
    }
    t.h.click(Role::Button, "翡翠绿");
    t.settle();
    assert_eq!(t.h.app.settings.accent_index, 3);
    assert_eq!(AppSettings::load(&db).accent_index, 3);
}

// ============================================================================
// 工作流 3：养成计划新建（背包库存扣减缺口）与删除闭环
// ============================================================================

#[test]
fn cultivation_new_plan_dialog_uses_inventory_and_can_be_deleted() {
    let dir = tempfile::tempdir().unwrap();
    let db = Arc::new(Database::open(&dir.path().join("cult.sqlite")).unwrap());
    db.with_conn(|c| snap_ana::interchange::save_material_counts(c, &[(100029, 60)]))
        .unwrap();

    let mut t = TestApp::new(db.clone(), AppSettings::default());
    t.h.app.page = Page::Cultivation;
    t.settle();

    assert!(t.h.app.cult_plans.is_empty());
    t.h.click(Role::Button, "新建计划");
    t.settle();
    assert!(
        t.h.find(Role::Dialog, "新建养成计划").is_some(),
        "新建养成计划 modal dialog must be visible"
    );

    t.h.click(Role::Button, "保存计划");
    t.settle();

    assert_eq!(t.h.app.cult_plans.len(), 1);
    let saved = &t.h.app.cult_plans[0];
    assert_eq!(saved.target_name, "胡桃");
    assert_eq!((saved.from_level, saved.to_level), (80, 90));
    let silk = saved
        .items
        .iter()
        .find(|i| i.item_id == 100029)
        .expect("silk flower item present");
    assert_eq!(silk.needed, 60);
    assert_eq!(silk.owned, 60);
    assert_eq!(
        silk.missing, 0,
        "60 owned silk flowers fully cover 60 needed"
    );

    let reopened = Database::open(t.db_path()).unwrap();
    assert_eq!(
        reopened
            .with_conn(snap_ana::cultivation::list_plans)
            .unwrap()
            .len(),
        1
    );

    t.h.click(Role::Button, "删除当前计划");
    t.settle();
    assert!(t.h.app.cult_plans.is_empty());
    assert!(reopened
        .with_conn(snap_ana::cultivation::list_plans)
        .unwrap()
        .is_empty());
}

// ============================================================================
// 工作流 4：成就存档创建（空名称拒绝）、导入模式遵守、导出与删除
// ============================================================================

#[test]
fn achievements_create_import_modes_export_and_delete() {
    let mut t = TestApp::fresh(AppSettings::default());
    let temp_dir = tempfile::tempdir().unwrap();
    t.navigate("成就管理");
    assert!(t.h.app.achievement_archives.is_empty());

    t.h.click(Role::Button, "创建新存档");
    t.settle();
    assert!(t.h.find(Role::Dialog, "设置成就存档的名称").is_some());

    t.h.click(Role::Button, "确认");
    t.settle();
    assert!(
        t.h.app.achievement_archives.is_empty(),
        "blank archive name rejected"
    );

    t.h.app.achievement_new_name = "主号".into();
    t.h.frame();
    t.h.click(Role::Button, "确认");
    t.settle();
    assert_eq!(t.h.app.achievement_archives.len(), 1);
    assert_eq!(t.h.app.achievement_archive_sel, "主号");

    let meta = snap_ana::metadata::MetadataStore::get();
    let real_id1 = meta.achievements()[0].id;
    let real_id2 = meta.achievements()[1].id;
    let mk_rec = |id: u32, status: i32, cur: u32| snap_ana::interchange::AchievementRecord {
        id,
        current: cur,
        status,
        timestamp: 1_700_000_000,
        name: meta.achievement_by_id(id).unwrap().name.clone(),
        group_name: meta.achievement_by_id(id).unwrap().group_name.clone(),
    };

    let base_path = temp_dir.path().join("base.uiaf.json");
    std::fs::write(
        &base_path,
        export_uiaf(&[mk_rec(real_id1, 3, 10), mk_rec(real_id2, 3, 10)]),
    )
    .unwrap();

    let current_items = |t: &TestApp| {
        t.h.app
            .achievement_archives
            .iter()
            .find(|a| a.name == t.h.app.achievement_archive_sel)
            .map(|a| a.items.clone())
            .unwrap_or_default()
    };
    let import_via_dialog = |t: &mut TestApp, mode: usize, path: &Path| {
        t.h.app.achievement_import_mode = mode;
        t.h.click(Role::Button, "导入");
        t.settle();
        assert!(t.h.find(Role::Dialog, "为当前存档导入成就").is_some());
        // h.click 返回 release 那一帧的 FrameOutput，file_dialog 请求就在这一帧产生
        let out = t.h.click(Role::Button, "从 UIAF 文件导入");
        let (id, _) = out.file_dialog.expect("UIAF file import opens file dialog");
        t.h.ctx.input.file_dialog = Some((id, vec![path.to_path_buf()]));
        t.settle();
        for _ in 0..5 {
            t.h.advance(Duration::from_millis(50));
        }
    };

    import_via_dialog(&mut t, 2, &base_path);
    assert_eq!(current_items(&t).len(), 2);

    let regressed_path = temp_dir.path().join("regressed.json");
    std::fs::write(&regressed_path, export_uiaf(&[mk_rec(real_id1, 1, 2)])).unwrap();

    import_via_dialog(&mut t, 1, &regressed_path);
    assert_eq!(current_items(&t).len(), 2);
    assert!(current_items(&t).iter().all(|r| r.status == 3));

    import_via_dialog(&mut t, 2, &regressed_path);
    let cur_over = current_items(&t);
    assert_eq!(
        cur_over.len(),
        1,
        "overwrite mode via file import must replace archive content"
    );
    assert_eq!(cur_over[0].id, real_id1);

    let exported_path = temp_dir.path().join("exported_uiaf.json");
    t.click_with_dialog(Role::Button, "导出", vec![exported_path.clone()]);
    assert!(exported_path.exists());
    let (re_read, _) =
        snap_ana::interchange::import_uiaf(&std::fs::read(&exported_path).unwrap()).unwrap();
    assert_eq!(re_read.len(), 1);

    t.h.click(Role::Button, "删除当前存档");
    t.settle();
    assert!(t.h.app.achievement_archives.is_empty());
    assert!(t.h.find(Role::Button, "创建新存档").is_some());
}

// ============================================================================
// 工作流 5：启动页预设保存 / 切换 / 应用 / 删除 与 复制参数到剪贴板
// ============================================================================

#[test]
fn launch_presets_save_apply_switch_delete_and_copy_arguments() {
    let mut t = TestApp::fresh(AppSettings::default());
    t.navigate("启动游戏");

    // 在新「游戏选项 → 启动参数」面板中设置 2560×1440 无边框
    t.h.click(Role::Switch, "-popupwindow");
    t.settle();
    assert!(t.h.app.settings.launch.is_borderless);
    t.h.click(Role::Switch, "-screen-fullscreen");
    t.settle();
    assert!(!t.h.app.settings.launch.is_fullscreen);
    t.h.app.settings.launch.width = 2560;
    t.h.app.settings.launch.height = 1440;
    t.h.frame();

    // 预设编辑入口位于顶栏齿轮按钮「管理启动预设与命令行」打开的对话框中
    t.h.click(Role::Button, "管理启动预设与命令行");
    t.settle();
    t.h.app.new_preset_name = "2K无边框".into();
    t.h.frame();
    t.h.click(Role::Button, "保存预设");
    t.settle();
    assert_eq!(t.h.app.launch_presets.len(), 1);
    assert_eq!(t.h.app.launch_presets[0].name, "2K无边框");

    t.h.click(Role::Button, "完成");
    t.settle();
    t.h.click(Role::Switch, "-popupwindow");
    t.settle();
    t.h.app.settings.launch.width = 1920;
    t.h.app.settings.launch.height = 1080;
    t.h.frame();
    assert_eq!(t.h.app.settings.launch.width, 1920);
    assert!(!t.h.app.settings.launch.is_borderless);

    t.h.click(Role::Button, "管理启动预设与命令行");
    t.settle();
    t.h.app.selected_preset_index = Some(0);
    t.h.frame();
    t.h.click(Role::Button, "应用");
    t.settle();
    assert_eq!(
        t.h.app.settings.launch.width, 2560,
        "applying preset restores 2560 width"
    );
    assert!(t.h.app.settings.launch.is_borderless);

    let reopened = Database::open(t.db_path()).unwrap();
    assert_eq!(
        reopened
            .with_conn(snap_ana::launcher::extras::list_presets)
            .unwrap()
            .len(),
        1
    );

    let out = t.h.click(Role::Button, "复制启动参数");
    let clip = out.clipboard.unwrap_or_default();
    assert!(clip.contains("-popupwindow"), "clipboard: {clip}");
    assert!(clip.contains("-screen-width 2560"));

    t.h.app.selected_preset_index = Some(0);
    t.h.frame();
    t.h.click(Role::Button, "删除选中");
    t.settle();
    assert!(t.h.app.launch_presets.is_empty());
    assert!(reopened
        .with_conn(snap_ana::launcher::extras::list_presets)
        .unwrap()
        .is_empty());
}

// ============================================================================
// 工作流 6：启动器通过真实子进程执行参数并回报 PID（端到端进程启动验证）
// ============================================================================

#[cfg(windows)]
#[test]
fn launch_executable_spawns_real_process_with_expected_cwd_and_args() {
    let sys32 = std::env::var("SystemRoot").unwrap_or_else(|_| r"C:\Windows".into());
    let cmd_exe = PathBuf::from(sys32).join("System32").join("cmd.exe");
    assert!(cmd_exe.is_file());

    let dir = tempfile::tempdir().unwrap();
    let exe_copy = dir.path().join("fake_yuanshen.exe");
    std::fs::copy(&cmd_exe, &exe_copy).unwrap();
    let marker = dir.path().join("marker.txt");

    let cfg = snap_ana::launcher::LaunchConfig {
        game_exe_path: exe_copy.display().to_string(),
        arguments_enabled: false,
        extra_args: format!(
            "/c echo started>{}",
            marker.file_name().unwrap().to_string_lossy()
        ),
        ..Default::default()
    };
    let resolved = snap_ana::launcher::resolve_game_executable(
        &cfg.game_exe_path,
        snap_ana::launcher::LaunchSchemeKind::CnOfficial,
    )
    .unwrap();
    assert_eq!(resolved, exe_copy);

    let args = snap_ana::launcher::build_arguments(&cfg);
    let pid = snap_ana::launcher::launch_executable(&exe_copy, &args).unwrap();
    assert!(pid > 0);

    let ok = common::wait_until(Duration::from_secs(5), || {
        std::fs::read_to_string(&marker)
            .map(|s| s.trim() == "started")
            .unwrap_or(false)
    });
    assert!(
        ok,
        "child process must write expected output in its working directory"
    );

    let game_dir = dir.path().join("GameDir");
    std::fs::create_dir_all(&game_dir).unwrap();
    std::fs::write(game_dir.join("YuanShen.exe"), b"MZ").unwrap();
    std::fs::write(game_dir.join("GenshinImpact.exe"), b"MZ").unwrap();
    let r_off = snap_ana::launcher::resolve_game_executable(
        &game_dir.display().to_string(),
        snap_ana::launcher::LaunchSchemeKind::CnOfficial,
    )
    .unwrap();
    assert!(r_off.ends_with("YuanShen.exe"));
    let r_bi = snap_ana::launcher::resolve_game_executable(
        &game_dir.display().to_string(),
        snap_ana::launcher::LaunchSchemeKind::CnBilibili,
    )
    .unwrap();
    assert!(r_bi.ends_with("GenshinImpact.exe"));
}

// ============================================================================
// 工作流 7：反馈中心环境诊断与导出报告
// ============================================================================

#[test]
fn feedback_self_diagnostics_and_export_txt_file() {
    let mut t = TestApp::fresh(AppSettings::default());
    let temp_dir = tempfile::tempdir().unwrap();
    t.navigate("反馈中心");

    t.h.click(Role::Button, "运行环境诊断");
    t.settle();
    assert!(t.h.app.feedback_report.contains("Snap.Ana 诊断报告"));
    assert!(t.h.app.feedback_report.contains(snap_ana::VERSION));
    assert!(t.h.app.feedback_report.contains("解锁器 DLL:"));

    let report_path = temp_dir.path().join("diag.txt");
    let out = t.h.click(Role::Button, "导出诊断报告 (.txt)");
    let out2 = t.h.frame();
    let fd = out.file_dialog.or(out2.file_dialog);
    assert!(fd.is_some(), "feedback export must request save dialog");
    let (dlg_id, _) = fd.unwrap();
    t.h.ctx.input.file_dialog = Some((dlg_id, vec![report_path.clone()]));
    t.settle();
    assert!(report_path.exists());
    let content = std::fs::read_to_string(&report_path).unwrap();
    assert_eq!(content, t.h.app.feedback_report);
}
