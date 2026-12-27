//! 全应用对话框与标签栏截断审计与回归测试：
//! 在多种窗口尺寸与系统文本缩放（100% / 125% / 150%）下，通过真实入口打开各个对话框，
//! 验证：
//! 1. 对话框面板本身不超出窗口；
//! 2. 对话框内按钮、输入框、下拉框、开关、文本均不超出面板内边距（左右不被裁剪）；
//! 3. 底部核心操作按钮存在、在窗口可视范围内，且可点击关闭弹窗；
//! 4. 各页面顶部标签栏在文本放大时仍完整显示、可点击切换。

use std::sync::Arc;
use std::time::Duration;

use cpui::accesskit::Role;
use cpui::{Key, TextScale};
use cpui_test::{Harness, Setup};
use snap_ana::config::AppSettings;
use snap_ana::storage::Database;
use snap_ana::ui::{HutaoApp, Page};

const ROLES: &[Role] = &[
    Role::Button,
    Role::TextInput,
    Role::ComboBox,
    Role::Switch,
    Role::CheckBox,
    Role::RadioButton,
    Role::Label,
];

fn make_harness(size: (f32, f32), text_scale: f32) -> Harness<HutaoApp> {
    static INIT: std::sync::Once = std::sync::Once::new();
    INIT.call_once(|| {
        let dir = std::env::temp_dir().join(format!("snap-ana-dlg-audit-{}", std::process::id()));
        std::fs::create_dir_all(&dir).ok();
        std::env::set_var("SNAP_HUTAO_DATA_DIR", &dir);
    });

    let dir = tempfile::tempdir().unwrap();
    let dir_path = dir.path().to_path_buf();
    let db = Arc::new(Database::open(&dir_path.join("ui.sqlite")).unwrap());
    std::mem::forget(dir);
    let mut settings = AppSettings::default();
    settings.auto_check_update = false;
    settings.uid_input = "123456789".into();
    settings.cookie = "cookie_token_v2=test".into();
    settings.launch.game_exe_path = r"D:\Game\mhy\ys\Genshin Impact Game\YuanShen.exe".into();
    let mut app = HutaoApp::new(db, settings);
    app.feedback_dir_override = Some(dir_path);
    app.offline_mode = true;
    app.note_loading = false;
    app.update_checking = false;

    let mut h = Harness::with(Setup::new().size(size.0, size.1), app);
    h.ctx.set_text_scale(TextScale::Fixed(text_scale));
    h.advance(Duration::from_millis(400));
    h
}

fn dialog_overflows(h: &Harness<HutaoApp>, title: &str, win: (f32, f32)) -> Vec<String> {
    let Some(dlg_el) = h.find(Role::Dialog, title) else {
        return vec![format!("dialog {title:?} not found in accessibility tree")];
    };
    let dlg = dlg_el.rect();
    let mut errs = Vec::new();

    if dlg.x < -0.5 || dlg.right() > win.0 + 0.5 || dlg.y < -0.5 || dlg.bottom() > win.1 + 0.5 {
        errs.push(format!("dialog panel {dlg:?} exceeds window {win:?}"));
    }

    // CPUI Dialog 内边距为 spacing * 2.5 = 20px（不随文本缩放变化），
    // 内容控件的左右边缘不应超出面板内边距 [dlg.x + 20, dlg.right() - 20]。
    let left_bound = dlg.x + 19.0;
    let right_bound = dlg.right() - 19.0;

    for role in ROLES {
        for el in h.all(*role) {
            let r = el.rect();
            if r.w <= 0.0 || r.h <= 0.0 {
                continue;
            }
            let intersects =
                r.x < dlg.right() && r.right() > dlg.x && r.y < dlg.bottom() && r.bottom() > dlg.y;
            if !intersects {
                continue;
            }
            if r.x < left_bound - 1.0 || r.right() > right_bound + 1.0 {
                errs.push(format!(
                    "{role:?} {:?} x=[{:.1}, {:.1}] overflows dialog inner x=[{:.1}, {:.1}] (panel x=[{:.1}, {:.1}], w={:.1})",
                    el.name(),
                    r.x,
                    r.right(),
                    left_bound,
                    right_bound,
                    dlg.x,
                    dlg.right(),
                    dlg.w
                ));
            }
        }
    }
    errs
}

fn collect(
    failures: &mut Vec<String>,
    h: &Harness<HutaoApp>,
    title: &str,
    win: (f32, f32),
    case: &str,
) {
    for e in dialog_overflows(h, title, win) {
        failures.push(format!("{case} [{title}]: {e}"));
    }
}

/// 账号弹出层左列的入口必须真实存在且完整落在窗口内（文本放大时不越界、不互相遮挡到不可点）。
fn popover_overflows(h: &Harness<HutaoApp>, win: (f32, f32)) -> Vec<String> {
    let mut errs = Vec::new();
    for (role, name) in [
        (Role::Button, "米游社"),
        (Role::Button, "HoYoLAB"),
        (Role::Label, "当前用户"),
        (Role::Button, "旅行工具"),
        (Role::Button, "刷新 Cookie"),
    ] {
        let Some(el) = h.find(role, name) else {
            errs.push(format!("{role:?} {name:?} not found"));
            continue;
        };
        let r = el.rect();
        if r.w <= 0.0 || r.h <= 0.0 {
            errs.push(format!("{role:?} {name:?} has empty rect {r:?}"));
        } else if r.x < -0.5 || r.y < -0.5 || r.right() > win.0 + 0.5 || r.bottom() > win.1 + 0.5 {
            errs.push(format!(
                "{role:?} {name:?} rect {r:?} exceeds window {win:?}"
            ));
        }
    }
    errs
}

fn close_all_dialogs(h: &mut Harness<HutaoApp>) {
    for _ in 0..3 {
        h.key(Key::Escape);
        h.advance(Duration::from_millis(200));
    }
    h.app.confirm_clear_data = false;
    h.app.confirm_delete_uid = None;
    h.advance(Duration::from_millis(100));
}

fn goto_link(h: &mut Harness<HutaoApp>, label: &str, win: (f32, f32)) {
    let el = h
        .find(Role::Link, label)
        .unwrap_or_else(|| panic!("sidebar link {label:?} must exist"));
    let r = el.rect();
    assert!(
        r.x >= 0.0 && r.right() <= win.0 && r.y >= 0.0 && r.bottom() <= win.1,
        "sidebar link {label:?} rect {r:?} outside window {win:?}"
    );
    let (x, y) = el.center();
    h.click_at((x, y));
    h.advance(Duration::from_millis(250));
}

fn goto_page(h: &mut Harness<HutaoApp>, page: Page) {
    h.app.page = page;
    h.advance(Duration::from_millis(250));
}

fn safe_click_button(h: &mut Harness<HutaoApp>, label: &str, win: (f32, f32)) -> bool {
    let Some(el) = h.find(Role::Button, label) else {
        return false;
    };
    let r = el.rect();
    if r.x < 0.0 || r.right() > win.0 || r.y < 0.0 || r.bottom() > win.1 {
        return false;
    }
    let (x, y) = el.center();
    h.click_at((x, y));
    true
}

fn assert_close_via_button(
    failures: &mut Vec<String>,
    h: &mut Harness<HutaoApp>,
    title: &str,
    close_labels: &[&str],
    win: (f32, f32),
    case: &str,
) {
    let Some(dlg_el) = h.find(Role::Dialog, title) else {
        failures.push(format!(
            "{case} [{title}]: dialog not open when checking close button"
        ));
        return;
    };
    let dlg = dlg_el.rect();
    let found = close_labels.iter().find_map(|label| {
        h.all(Role::Button)
            .into_iter()
            .find(|el| {
                el.name() == Some(label) && {
                    let r = el.rect();
                    r.x >= dlg.x - 1.0
                        && r.right() <= dlg.right() + 20.0
                        && r.y >= dlg.y - 1.0
                        && r.bottom() <= dlg.bottom() + 20.0
                }
            })
            .map(|el| ((*label).to_string(), el.rect()))
    });
    match found {
        Some((label, r)) => {
            if r.x < dlg.x + 18.0 || r.right() > dlg.right() - 18.0 {
                failures.push(format!(
                    "{case} [{title}]: close button {label} rect {r:?} clipped by dialog {dlg:?}"
                ));
            }
            if r.x < 0.0 || r.right() > win.0 || r.y < 0.0 || r.bottom() > win.1 {
                failures.push(format!(
                    "{case} [{title}]: close button {label} rect {r:?} outside window {win:?}"
                ));
                close_all_dialogs(h);
                return;
            }
            h.click_at((r.x + r.w / 2.0, r.y + r.h / 2.0));
            h.advance(Duration::from_millis(400));
            if h.find(Role::Dialog, title).is_some() {
                failures.push(format!(
                    "{case} [{title}]: clicking {label} did not close dialog"
                ));
                close_all_dialogs(h);
            }
        }
        None => {
            failures.push(format!(
                "{case} [{title}]: none of close buttons {close_labels:?} found"
            ));
            close_all_dialogs(h);
        }
    }
}

#[test]
fn presets_manager_dialog_never_clips_buttons_or_preview() {
    let mut failures = Vec::new();
    for win in [(1600.0, 956.0), (1360.0, 860.0), (1240.0, 780.0)] {
        for text_scale in [1.0_f32, 1.25, 1.5] {
            let case = format!("win={win:?} ts={text_scale}");
            let mut h = make_harness(win, text_scale);
            goto_link(&mut h, "启动游戏", win);
            h.click(Role::Button, "管理启动预设与命令行");
            h.advance(Duration::from_millis(400));

            collect(&mut failures, &h, "启动参数预设与命令行", win, &case);

            let input = h
                .all(Role::TextInput)
                .into_iter()
                .next()
                .expect("preset name text input must exist");
            let (ix, iy) = input.center();
            h.click_at((ix, iy));
            h.type_text("1080p 无边框");
            h.click(Role::Button, "保存预设");
            h.advance(Duration::from_millis(400));
            if h.app.launch_presets.is_empty() {
                failures.push(format!(
                    "{case}: saving preset via dialog did not persist to list"
                ));
            }
            collect(&mut failures, &h, "启动参数预设与命令行", win, &case);

            assert_close_via_button(
                &mut failures,
                &mut h,
                "启动参数预设与命令行",
                &["完成"],
                win,
                &case,
            );
        }
    }
    assert!(
        failures.is_empty(),
        "presets dialog issues ({}):\n{}",
        failures.len(),
        failures.join("\n")
    );
}

#[test]
fn all_other_dialogs_never_clip_controls_across_sizes_and_scales() {
    let mut failures = Vec::new();
    let configs = [
        ((1600.0, 956.0), 1.0_f32),
        ((1240.0, 780.0), 1.0_f32),
        ((1360.0, 860.0), 1.25_f32),
        ((1600.0, 956.0), 1.5_f32),
        ((1240.0, 780.0), 1.5_f32),
    ];

    for (win, ts) in configs {
        let case = format!("win={win:?} ts={ts}");
        let mut h = make_harness(win, ts);

        // 1. 成就：新建存档
        goto_link(&mut h, "成就管理", win);
        if safe_click_button(&mut h, "创建新存档", win) {
            h.advance(Duration::from_millis(400));
            collect(&mut failures, &h, "设置成就存档的名称", win, &case);
            assert_close_via_button(
                &mut failures,
                &mut h,
                "设置成就存档的名称",
                &["取消"],
                win,
                &case,
            );
        } else {
            failures.push(format!("{case}: 成就 创建新存档 button missing/offscreen"));
        }
        // 先创建一个存档以进入有存档视图（含「导入」按钮）
        if safe_click_button(&mut h, "创建新存档", win) {
            h.advance(Duration::from_millis(400));
            h.app.achievement_new_name = "测试存档".into();
            h.click(Role::Button, "确认");
            h.advance(Duration::from_millis(400));
        }
        close_all_dialogs(&mut h);
        if safe_click_button(&mut h, "导入", win) {
            h.advance(Duration::from_millis(400));
            collect(&mut failures, &h, "为当前存档导入成就", win, &case);
            assert_close_via_button(
                &mut failures,
                &mut h,
                "为当前存档导入成就",
                &["关闭"],
                win,
                &case,
            );
        } else {
            failures.push(format!("{case}: 成就 导入 button missing/offscreen"));
        }

        // 2. 背包：创建存档
        goto_page(&mut h, Page::Backpack);
        if safe_click_button(&mut h, "创建存档", win) {
            h.advance(Duration::from_millis(400));
            collect(&mut failures, &h, "设置背包存档的名称", win, &case);
            assert_close_via_button(
                &mut failures,
                &mut h,
                "设置背包存档的名称",
                &["取消"],
                win,
                &case,
            );
        } else {
            failures.push(format!("{case}: 背包 创建存档 button missing/offscreen"));
        }

        // 3. 角色：圣遗物评分工具
        goto_link(&mut h, "我的角色", win);
        if safe_click_button(&mut h, "…", win) {
            h.advance(Duration::from_millis(400));
            collect(&mut failures, &h, "圣遗物评分工具", win, &case);
            assert_close_via_button(
                &mut failures,
                &mut h,
                "圣遗物评分工具",
                &["关闭"],
                win,
                &case,
            );
        } else {
            failures.push(format!(
                "{case}: 我的角色 … (圣遗物评分工具) button missing/offscreen"
            ));
        }

        // 4. 养成计划：新建计划
        goto_page(&mut h, Page::Cultivation);
        if safe_click_button(&mut h, "新建计划", win) {
            h.advance(Duration::from_millis(400));
            collect(&mut failures, &h, "新建养成计划", win, &case);
            assert_close_via_button(&mut failures, &mut h, "新建养成计划", &["取消"], win, &case);
        } else {
            failures.push(format!(
                "{case}: 养成计划 新建计划 button missing/offscreen"
            ));
        }

        // 5. 实时便笺：通知设置
        goto_link(&mut h, "实时便笺", win);
        if safe_click_button(&mut h, "通知设置", win) {
            h.advance(Duration::from_millis(400));
            collect(&mut failures, &h, "通知设置", win, &case);
            assert_close_via_button(&mut failures, &mut h, "通知设置", &["关闭"], win, &case);
        } else {
            failures.push(format!(
                "{case}: 实时便笺 通知设置 button missing/offscreen"
            ));
        }

        // 6. 反馈中心：一键提交 Issue（离线模式）-> Issue 已准备就绪弹窗
        goto_link(&mut h, "反馈中心", win);
        if safe_click_button(&mut h, "一键提交 Issue", win) {
            h.advance(Duration::from_millis(400));
            collect(&mut failures, &h, "Issue 已准备就绪", win, &case);
            assert_close_via_button(
                &mut failures,
                &mut h,
                "Issue 已准备就绪",
                &["关闭"],
                win,
                &case,
            );
        } else {
            failures.push(format!(
                "{case}: 反馈中心 一键提交 Issue button missing/offscreen"
            ));
        }

        // 7. 设置：清空确认与删除 UID 确认
        goto_link(&mut h, "设置", win);
        h.app.confirm_clear_data = true;
        h.advance(Duration::from_millis(400));
        collect(&mut failures, &h, "确定要清空全部祈愿记录吗？", win, &case);
        close_all_dialogs(&mut h);

        h.app.confirm_delete_uid = Some("123456789".into());
        h.advance(Duration::from_millis(400));
        collect(
            &mut failures,
            &h,
            "删除 UID 123456789 的祈愿档案？",
            win,
            &case,
        );
        close_all_dialogs(&mut h);

        // 8. 账号弹出层（左下角头像）与米游社登录弹窗
        if let Some(card) = h
            .all(Role::Label)
            .into_iter()
            .filter(|el| el.rect().x < 210.0)
            .filter(|el| {
                matches!(
                    el.name(),
                    Some("点击登录米游社" | "点击查看账号信息" | "同步中")
                )
            })
            .max_by(|a, b| a.rect().y.partial_cmp(&b.rect().y).unwrap())
        {
            let (x, y) = card.center();
            h.click_at((x, y));
            h.advance(Duration::from_millis(400));
            for e in popover_overflows(&h, win) {
                failures.push(format!("{case} [账号弹出层]: {e}"));
            }
            // 登录入口在弹出层的「米游社」子菜单里
            h.click(Role::Button, "米游社");
            h.advance(Duration::from_millis(400));
            h.click(Role::MenuItem, "扫码登录");
            h.advance(Duration::from_millis(400));
            collect(&mut failures, &h, "米游社登录", win, &case);
            assert_close_via_button(&mut failures, &mut h, "米游社登录", &["完成"], win, &case);
        }

        // 9. 启动页：显示器编号 / 检测账号
        close_all_dialogs(&mut h);
        goto_link(&mut h, "启动游戏", win);
        h.app.launch_tab = 0;
        h.advance(Duration::from_millis(200));
        // 「识别显示器」位于 -monitor 参数行，向下滚动到可视区内再真实点击
        for _ in 0..6 {
            if let Some(b) = h.find(Role::Button, "识别显示器") {
                let r = b.rect();
                if r.y > 150.0 && r.bottom() < win.1 - 40.0 && r.right() < win.0 {
                    break;
                }
            }
            h.scroll_at((win.0 * 0.6, win.1 * 0.6), 0.0, 350.0);
            h.advance(Duration::from_millis(120));
        }
        if let Some(btn) = h.find(Role::Button, "识别显示器").filter(|b| {
            let r = b.rect();
            r.y > 100.0 && r.bottom() < win.1 - 10.0 && r.right() <= win.0 && r.x >= 0.0
        }) {
            let (x, y) = btn.center();
            h.click_at((x, y));
            h.advance(Duration::from_millis(400));
            collect(&mut failures, &h, "显示器编号", win, &case);
            assert_close_via_button(&mut failures, &mut h, "显示器编号", &["关闭"], win, &case);
        } else {
            failures.push(format!("{case}: 识别显示器 button missing/offscreen"));
        }

        if let Some(btn) = h
            .find(Role::Button, "检测")
            .filter(|b| b.rect().right() <= win.0 && b.rect().x >= 0.0)
        {
            let (x, y) = btn.center();
            h.click_at((x, y));
            h.advance(Duration::from_millis(400));
            if h.find(Role::Dialog, "检测账号").is_some() {
                collect(&mut failures, &h, "检测账号", win, &case);
                assert_close_via_button(&mut failures, &mut h, "检测账号", &["关闭"], win, &case);
            }
        }

        // 10. 注入选项：移除对话跳过冷却 & 树脂全关
        close_all_dialogs(&mut h);
        h.app.launch_tab = 2;
        h.app.unlocker_options.enabled = true;
        h.app.unlocker_options.fast_skip_talk = false;
        h.advance(Duration::from_millis(200));
        for _ in 0..8 {
            h.scroll_at((900.0, 600.0), 0.0, 500.0);
            h.advance(Duration::from_millis(80));
        }
        if let Some(sw) = h
            .find(Role::Switch, "移除对话跳过冷却")
            .filter(|s| s.rect().right() <= win.0 && s.rect().x >= 0.0)
        {
            let (x, y) = sw.center();
            h.click_at((x, y));
            h.advance(Duration::from_millis(400));
            collect(&mut failures, &h, "移除对话跳过冷却", win, &case);
            assert_close_via_button(
                &mut failures,
                &mut h,
                "移除对话跳过冷却",
                &["取消"],
                win,
                &case,
            );
        } else {
            failures.push(format!(
                "{case}: 移除对话跳过冷却 switch missing/offscreen after scroll"
            ));
        }

        close_all_dialogs(&mut h);
        h.app.unlocker_options.resin_000106_allowed = false;
        h.app.unlocker_options.resin_000201_allowed = false;
        h.app.unlocker_options.resin_107009_allowed = false;
        h.app.unlocker_options.resin_107012_allowed = false;
        h.app.unlocker_options.resin_220007_allowed = false;
        h.advance(Duration::from_millis(400));
        collect(&mut failures, &h, "树脂物品选项已全部关闭", win, &case);
        assert_close_via_button(
            &mut failures,
            &mut h,
            "树脂物品选项已全部关闭",
            &["取消"],
            win,
            &case,
        );
    }

    assert!(
        failures.is_empty(),
        "other dialogs issues ({}):\n{}",
        failures.len(),
        failures.join("\n")
    );
}

#[test]
fn top_tabs_are_fully_visible_and_clickable_under_text_scaling() {
    let mut failures = Vec::new();
    for (win, ts) in [
        ((1600.0, 956.0), 1.0_f32),
        ((1240.0, 780.0), 1.25_f32),
        ((1600.0, 956.0), 1.5_f32),
        ((1240.0, 780.0), 1.5_f32),
    ] {
        let case = format!("win={win:?} ts={ts}");
        let mut h = make_harness(win, ts);

        // 启动游戏：游戏选项 / 自定义启动 / 注入选项
        goto_link(&mut h, "启动游戏", win);
        h.advance(Duration::from_millis(100));
        for (label, expected) in [("游戏选项", 0usize), ("自定义启动", 1), ("注入选项", 2)]
        {
            match h.find(Role::Tab, label) {
                Some(el) => {
                    let r = el.rect();
                    if r.x < 0.0 || r.right() > win.0 {
                        failures.push(format!("{case}: launch tab {label} offscreen {r:?}"));
                        continue;
                    }
                    h.click_at(el.center());
                    h.advance(Duration::from_millis(300));
                    if h.app.launch_tab != expected {
                        failures.push(format!(
                            "{case}: clicking launch tab {label} rect {r:?} did not select index {expected} (got {})",
                            h.app.launch_tab
                        ));
                    }
                }
                None => failures.push(format!("{case}: launch tab {label} missing")),
            }
        }

        // 祈愿记录：6 个标签（总览 / 历史 / 角色 / 武器 / 计时 / 全球祈愿统计）
        goto_link(&mut h, "祈愿记录", win);
        h.advance(Duration::from_millis(100));
        for label in ["总览", "历史", "角色", "武器", "计时", "全球祈愿统计"] {
            match h.find(Role::Tab, label) {
                Some(el) => {
                    let r = el.rect();
                    if r.x < 0.0 || r.right() > win.0 {
                        failures.push(format!("{case}: gacha tab {label} offscreen {r:?}"));
                        continue;
                    }
                    h.click_at(el.center());
                    h.advance(Duration::from_millis(250));
                    let now_selected = h
                        .all(Role::Tab)
                        .into_iter()
                        .filter(|t| t.name() == Some(label))
                        .count();
                    if now_selected == 0 {
                        failures.push(format!("{case}: gacha tab {label} disappeared after click"));
                    }
                }
                None => failures.push(format!("{case}: gacha tab {label} missing")),
            }
        }

        // 养成计划：材料清单 / 背包物品 与 养成物品 / 材料统计
        goto_page(&mut h, Page::Cultivation);
        h.advance(Duration::from_millis(100));
        for (label, sub) in [
            ("材料清单", false),
            ("背包物品", false),
            ("养成物品", true),
            ("材料统计", true),
        ] {
            if sub {
                h.app.cult_tab = 0;
                h.advance(Duration::from_millis(200));
            }
            match h.find(Role::Tab, label) {
                Some(el) => {
                    let r = el.rect();
                    if r.x < 0.0 || r.right() > win.0 {
                        failures.push(format!("{case}: cult tab {label} offscreen {r:?}"));
                        continue;
                    }
                    h.click_at(el.center());
                    h.advance(Duration::from_millis(250));
                    let active = if sub {
                        h.app.cult_sub_tab
                    } else {
                        h.app.cult_tab
                    };
                    let expected = match label {
                        "材料清单" => 0,
                        "背包物品" => 1,
                        "养成物品" => 0,
                        _ => 1,
                    };
                    if active != expected {
                        failures.push(format!(
                            "{case}: clicking cult tab {label} rect {r:?} failed (got {active}, want {expected})"
                        ));
                    }
                }
                None => failures.push(format!("{case}: cult tab {label} missing")),
            }
        }
    }
    assert!(
        failures.is_empty(),
        "tabs issues ({}):\n{}",
        failures.len(),
        failures.join("\n")
    );
}

#[test]
fn page_toolbars_and_sidebar_never_push_controls_outside_window() {
    let mut failures = Vec::new();
    let navs = [
        "祈愿记录",
        "深境螺旋",
        "成就管理",
        "我的角色",
        "实时便笺",
        "启动游戏",
        "插件管理",
        "反馈中心",
    ];

    for (win, ts) in [
        ((1240.0, 780.0), 1.0_f32),
        ((1240.0, 780.0), 1.25_f32),
        ((1240.0, 780.0), 1.5_f32),
        ((1600.0, 956.0), 1.5_f32),
    ] {
        let case = format!("win={win:?} ts={ts}");
        let mut h = make_harness(win, ts);

        for nav in navs {
            goto_link(&mut h, nav, win);
            // Scroll page back to top
            for _ in 0..8 {
                h.scroll_at((win.0 * 0.6, win.1 * 0.5), 0.0, -600.0);
                h.advance(Duration::from_millis(40));
            }
            for b in h.all(Role::Button) {
                let r = b.rect();
                if r.w <= 0.0 || r.h <= 0.0 {
                    continue;
                }
                // Ignore vertically scrolled-off items; only horizontal overflow is never expected for toolbars
                if r.y + r.h < 44.0 || r.y > win.1 {
                    continue;
                }
                if r.x < -1.0 || r.right() > win.0 + 1.0 {
                    failures.push(format!(
                        "{case} [{nav}]: button {:?} rect {r:?} exceeds window width {win:?}",
                        b.name()
                    ));
                }
            }
            // Sidebar 设置 must always stay inside the window
            if let Some(settings) = h.find(Role::Link, "设置") {
                let r = settings.rect();
                if r.y < 0.0 || r.bottom() > win.1 {
                    failures.push(format!(
                        "{case} [{nav}]: sidebar 设置 rect {r:?} outside window {win:?}"
                    ));
                }
            }
        }
    }
    assert!(
        failures.is_empty(),
        "page toolbar/sidebar overflow ({}):\n{}",
        failures.len(),
        failures.join("\n")
    );
}

#[test]
fn background_tasks_popover_toggles_and_closes_cleanly() {
    let mut h = make_harness((1360.0, 860.0), 1.25);
    h.advance(Duration::from_millis(200));

    let shown = |h: &Harness<HutaoApp>| {
        h.find(Role::Label, "本地静态资源元数据已内嵌就绪")
            .is_some()
    };
    assert!(!shown(&h), "popover starts closed");

    h.click(Role::Button, "后台任务 ⌄");
    h.advance(Duration::from_millis(400));
    assert!(shown(&h), "first click must open popover");

    // Clicking the trigger again closes it (no double-state desync)
    h.click(Role::Button, "后台任务 ⌄");
    h.advance(Duration::from_millis(400));
    assert!(!shown(&h), "second click on trigger must close popover");

    h.click(Role::Button, "后台任务 ⌄");
    h.advance(Duration::from_millis(400));
    assert!(shown(&h), "third click must reopen popover");

    h.key(Key::Escape);
    h.advance(Duration::from_millis(400));
    assert!(!shown(&h), "Escape must close popover");

    h.click(Role::Button, "后台任务 ⌄");
    h.advance(Duration::from_millis(400));
    assert!(shown(&h), "clicking after Escape must reopen popover");
}
