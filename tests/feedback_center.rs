//! 反馈中心集成测试：
//! - 品牌与文案对齐 Snap.Ana（移除胡桃服务、Loopback 假功能等遗留）
//! - 常见问题默认展示（修复空关键词误报「暂无搜索结果」）与真实键盘搜索过滤
//! - 功能指南导航到对应页面（含注入选项、幽境危战、插件管理）
//! - 一键提交 Issue：离线模式不打开浏览器，自动生成包含全部磁盘/内存日志与客户端信息的报告，
//!   复制到剪贴板并写入本地附件文件，且全程脱敏 Cookie 与 authkey。

use std::sync::Arc;
use std::time::Duration;

use cpui::accesskit::Role;
use cpui_test::{Harness, Setup};
use snap_ana::config::AppSettings;
use snap_ana::feedback::MAX_ISSUE_URL_LEN;
use snap_ana::logger;
use snap_ana::storage::Database;
use snap_ana::ui::{Page, SnapAnaApp};

fn logger_test_lock() -> std::sync::MutexGuard<'static, ()> {
    static LOCK: std::sync::OnceLock<std::sync::Mutex<()>> = std::sync::OnceLock::new();
    LOCK.get_or_init(|| std::sync::Mutex::new(()))
        .lock()
        .unwrap()
}

fn make_harness(
    settings: AppSettings,
) -> (Harness<SnapAnaApp>, tempfile::TempDir, tempfile::TempDir) {
    let db_dir = tempfile::tempdir().unwrap();
    let db = Arc::new(Database::open(&db_dir.path().join("ui.sqlite")).unwrap());
    let out_dir = tempfile::tempdir().unwrap();
    let mut app = SnapAnaApp::new(db, settings);
    app.offline_mode = true;
    app.page = Page::Feedback;
    app.feedback_dir_override = Some(out_dir.path().to_path_buf());
    let mut h = Harness::with(Setup::new().size(1920.0, 1200.0).motion(false), app);
    h.advance(Duration::from_millis(300));
    (h, db_dir, out_dir)
}

fn click_button(h: &mut Harness<SnapAnaApp>, label: &str) -> Option<String> {
    for _ in 0..80 {
        let centers: Vec<(f32, f32)> = h
            .all(Role::Button)
            .into_iter()
            .filter(|b| b.name() == Some(label))
            .map(|b| b.center())
            .filter(|&(_, y)| y > 60.0 && y < 1160.0)
            .collect();
        if !centers.is_empty() {
            h.frame();
            let stable: Vec<(f32, f32)> = h
                .all(Role::Button)
                .into_iter()
                .filter(|b| b.name() == Some(label))
                .map(|b| b.center())
                .collect();
            if !stable.is_empty() {
                let press_out = h.press_at(stable[0]);
                let release_out = h.release_at(stable[0]);
                let clip = release_out.clipboard.or(press_out.clipboard);
                h.advance(Duration::from_millis(300));
                return clip;
            }
        }
        let need_up = h
            .all(Role::Button)
            .into_iter()
            .any(|b| b.name() == Some(label) && b.center().1 < 60.0);
        // 左栏滚动区域中心 x ≈ 620，右栏 ≈ 1650；优先在左栏滚动，若目标属于右栏按钮则右栏滚动
        let target_is_right = label.contains("诊断")
            || label.contains("日志")
            || label.contains("日志目录")
            || label.contains("功能指南");
        let x = if target_is_right { 1650.0 } else { 600.0 };
        let dy = if need_up { -140.0 } else { 140.0 };
        h.scroll_at((x, 500.0), 0.0, dy);
        h.advance(Duration::from_millis(40));
    }
    panic!("button {label:?} could not be scrolled into view");
}

#[test]
fn feedback_page_matches_snap_ana_branding_and_shows_faq_by_default() {
    let (h, _db, _out) = make_harness(AppSettings::default());

    assert!(
        h.find(Role::Label, "Snap.Ana").is_some(),
        "反馈中心应展示 Snap.Ana 品牌卡片"
    );
    assert!(
        h.all(Role::Label).iter().any(|e| {
            e.name()
                .is_some_and(|n| n.contains("安娜丝塔夏工具箱") && n.contains(snap_ana::VERSION))
        }),
        "品牌副标题应包含当前版本号"
    );

    // 不应再出现胡桃复刻遗留的维护中状态、假 Loopback 或胡桃服务链接
    assert!(h.find(Role::Label, "胡桃").is_none());
    assert!(h.find(Role::Label, "胡桃服务").is_none());
    assert!(h.find(Role::Label, "胡桃服务维护中").is_none());
    assert!(h.find(Role::Button, "查看详情").is_none());
    assert!(h.find(Role::Label, "解除 Loopback 限制").is_none());

    // 空搜索词应展示全部常见问题，而不是「暂无搜索结果」
    assert!(h.find(Role::Label, "暂无搜索结果").is_none());
    assert!(
        h.all(Role::Label).iter().any(|e| {
            e.name()
                .is_some_and(|n| n.contains("祈愿 authkey 提示过期"))
        }),
        "默认应展示常见问题列表"
    );
    assert!(h.find(Role::Button, "一键提交 Issue").is_some());
}

#[test]
fn faq_search_filters_with_real_keyboard_input_and_restores() {
    let (mut h, _db, _out) = make_harness(AppSettings::default());

    // FAQ 搜索框位于「常见问题排查」下方（y ≈ 455），而 y ≈ 183 的是 Issue 标题输入框
    let search_input = h
        .all(Role::TextInput)
        .into_iter()
        .filter(|e| e.center().1 > 400.0)
        .min_by(|a, b| a.center().1.partial_cmp(&b.center().1).unwrap())
        .expect("FAQ search TextInput should exist");
    h.click_at(search_input.center());
    h.advance(Duration::from_millis(150));
    h.type_text("1034");
    h.advance(Duration::from_millis(200));

    assert!(
        h.app.feedback_search.contains("1034"),
        "键盘输入应写入搜索框"
    );
    assert!(
        h.all(Role::Label).iter().any(|e| e
            .name()
            .is_some_and(|n| n.contains("实时便笺 / 深渊 / 危战返回 1034"))),
        "搜索 1034 应命中风控 FAQ"
    );
    assert!(
        !h.all(Role::Label).iter().any(|e| e
            .name()
            .is_some_and(|n| n.contains("插件目录中的插件未显示"))),
        "搜索 1034 不应显示无关插件 FAQ"
    );

    // 输入完全不匹配的字符串 → 显示未匹配提示与清空按钮
    h.app.feedback_search = "zzz_no_match_999".into();
    h.advance(Duration::from_millis(150));
    assert!(h.find(Role::Label, "未找到匹配的常见问题").is_some());
    click_button(&mut h, "清空搜索");
    assert!(h.app.feedback_search.is_empty());
    assert!(h.find(Role::Label, "未找到匹配的常见问题").is_none());
}

#[test]
fn feature_guide_navigates_to_unlocker_and_hard_challenge() {
    let (mut h, _db, _out) = make_harness(AppSettings::default());

    for (label, expected_page) in [
        ("注入选项", Page::Launch),
        ("幽境危战", Page::Endgame),
        ("插件管理", Page::Plugins),
    ] {
        // 每次回到反馈中心（通过真实侧边栏点击，而非直接改字段）
        h.click(Role::Link, "反馈中心");
        h.advance(Duration::from_millis(400));
        let mut clicked = false;
        for _ in 0..80 {
            let pt = h
                .all(Role::Label)
                .into_iter()
                .find(|e| e.name() == Some(label) && e.center().0 > 1400.0)
                .map(|e| e.center());
            if let Some((_, y)) = pt {
                if (60.0..1160.0).contains(&y) {
                    // 推进足够时间让滚动惯性彻底衰减，重新读取稳定坐标后再点击
                    h.advance(Duration::from_millis(500));
                    h.frame();
                    let Some((sx, sy)) = h
                        .all(Role::Label)
                        .into_iter()
                        .find(|e| e.name() == Some(label) && e.center().0 > 1400.0)
                        .map(|e| e.center())
                    else {
                        continue;
                    };
                    if !(60.0..1160.0).contains(&sy) {
                        continue;
                    }
                    h.click_at((sx, sy));
                    h.advance(Duration::from_millis(200));
                    if h.app.page == expected_page {
                        clicked = true;
                        break;
                    }
                }
            }
            let need_up = pt.is_some_and(|(_, y)| y < 60.0);
            let dy = if need_up { -120.0 } else { 120.0 };
            h.scroll_at((1650.0, 600.0), 0.0, dy);
            h.advance(Duration::from_millis(40));
        }
        assert!(clicked, "功能指南中的「{label}」应可滚动进入可视区域");
        assert_eq!(
            h.app.page, expected_page,
            "点击功能指南「{label}」应跳转页面"
        );
        if label == "幽境危战" {
            assert_eq!(h.app.endgame_tab, 2, "幽境危战应切换到危战页签");
        }
        if label == "注入选项" {
            assert_eq!(
                h.app.launch_tab, 2,
                "注入选项应切到启动游戏页的注入选项标签"
            );
        }
    }
}

#[test]
fn run_diagnostics_report_includes_environment_and_never_leaks_cookie() {
    let mut settings = AppSettings::default();
    settings.cookie = "cookie_token_v2=LEAK_CHECK_COOKIE_abc123".into();
    settings.remember_cookie = true;
    let (mut h, _db, _out) = make_harness(settings);

    click_button(&mut h, "运行环境诊断");
    let report = &h.app.feedback_report;
    assert!(report.contains("Snap.Ana 诊断报告"));
    assert!(report.contains("操作系统:"));
    assert!(report.contains("当前代理:"));
    assert!(report.contains("CPUI"));
    assert!(!report.contains("LEAK_CHECK_COOKIE_abc123"));
}

#[test]
fn one_click_submit_issue_attaches_all_logs_and_client_info_with_redaction() {
    let _guard = logger_test_lock();
    // 准备独立日志目录，写入跨越文件的大量日志 + 敏感信息，验证「全部日志」与「脱敏」同时成立
    let log_dir = tempfile::tempdir().unwrap();
    let mut early_lines = String::new();
    for i in 0..800 {
        early_lines.push_str(&format!(
            "2026-12-26T08:00:{:02} INFO background task #{} finished successfully with payload padding text\n",
            i % 60,
            i
        ));
    }
    std::fs::write(
        log_dir.path().join("snap-ana-2026-12-26.log"),
        format!("{early_lines}[2026-12-26 08:01:00] [ERROR] gacha fetch failed url=https://api.mihoyo.com/event/getGachaLog?authkey=AUTHKEY_SHOULD_HIDE_98765&sign=ok\n"),
    )
    .unwrap();
    logger::init_with_dir(Some(log_dir.path().to_path_buf()));
    logger::log_error("内存日志最新错误 marker_mem_tail cookie_token_v2=MEM_TOKEN_SHOULD_HIDE");

    let mut settings = AppSettings::default();
    settings.cookie = "account_id=123456; cookie_token_v2=REAL_SESSION_COOKIE_7788".into();
    settings.uid_input = "812345678".into();
    let (mut h, _db, out_dir) = make_harness(settings);
    h.app.feedback_summary = "扫码后祈愿记录抓取报 -100".into();
    h.app.feedback_desc = "期望正常拉取祈愿，实际提示 authkey 过期。".into();
    h.app.feedback_steps = "1. 打开祈愿记录\n2. 点击从游戏缓存提取".into();
    h.advance(Duration::from_millis(100));

    let out = click_button(&mut h, "一键提交 Issue");
    logger::init_with_dir(None);

    // 离线模式：绝不拉起浏览器，但必须生成完整报告、写盘附件并给出明确提示
    assert!(h.app.feedback_last_issue.is_some(), "应生成 Issue 提交材料");
    assert!(h.app.feedback_submit_hint.contains("离线模式"));

    let prepared = h.app.feedback_last_issue.clone().unwrap();
    assert!(prepared
        .issue_url
        .starts_with("https://github.com/gemic644/Snap.Ana/issues/new"));
    assert!(prepared.issue_url.contains("labels=bug"));
    assert!(
        prepared.issue_url.len() <= MAX_ISSUE_URL_LEN,
        "预填 URL 长度 {} 不能超过预算 {}",
        prepared.issue_url.len(),
        MAX_ISSUE_URL_LEN
    );
    assert!(
        !prepared.prefill_has_all_logs,
        "超长日志应走预填截断 + 完整剪贴板/附件方案"
    );

    // 客户端信息进入预填 URL（解码后验证）
    let mut found_title = false;
    if let Some((_, query)) = prepared.issue_url.split_once('?') {
        for pair in query.split('&') {
            let Some((k, v)) = pair.split_once('=') else {
                continue;
            };
            let decoded = percent_encoding::percent_decode_str(v)
                .decode_utf8_lossy()
                .into_owned();
            if k == "body" {
                assert!(
                    decoded.contains("国际服"),
                    "Issue 正文应包含账号服务器区服信息"
                );
                assert!(decoded.contains("解锁器 DLL:"), "Issue 正文应包含环境诊断");
            }
            if k == "title" {
                found_title = true;
                assert!(decoded.contains("[Bug] 扫码后祈愿记录抓取报 -100"));
            }
        }
    }
    assert!(found_title);

    // 剪贴板与磁盘附件：必须包含全部日志（最早一条与最新一条都在）+ 客户端信息，且不含任何凭据
    let clip = out
        .clone()
        .unwrap_or_else(|| prepared.full_markdown.clone());
    for content in [&clip, &prepared.full_markdown] {
        assert!(
            content.contains("background task #0 "),
            "完整报告必须包含最早日志行"
        );
        assert!(
            content.contains("background task #799"),
            "完整报告必须包含第 800 条日志"
        );
        assert!(
            content.contains("marker_mem_tail"),
            "完整报告必须包含本次会话内存日志"
        );
        assert!(
            content.contains("客户端信息") && content.contains("Snap.Ana v"),
            "报告必须含客户端信息"
        );
        assert!(
            !content.contains("AUTHKEY_SHOULD_HIDE_98765"),
            "authkey 必须脱敏"
        );
        assert!(
            !content.contains("MEM_TOKEN_SHOULD_HIDE"),
            "内存日志中的 token 必须脱敏"
        );
        assert!(
            !content.contains("REAL_SESSION_COOKIE_7788"),
            "会话 Cookie 原文必须脱敏"
        );
        assert!(
            !content.contains("cookie_token_v2=MEM"),
            "cookie_token 键值必须脱敏"
        );
    }

    assert!(
        prepared.report_file.starts_with(out_dir.path()),
        "附件必须写入指定隔离目录"
    );
    assert!(prepared.log_file.starts_with(out_dir.path()));
    let md_on_disk = std::fs::read_to_string(&prepared.report_file).unwrap();
    let log_on_disk = std::fs::read_to_string(&prepared.log_file).unwrap();
    assert!(md_on_disk.contains("background task #799") && md_on_disk.contains("marker_mem_tail"));
    assert!(log_on_disk.contains("background task #0 ") && log_on_disk.contains("marker_mem_tail"));
    assert!(!log_on_disk.contains("AUTHKEY_SHOULD_HIDE_98765"));

    // 弹出「Issue 已准备就绪」引导对话框，告知如何补齐完整日志
    assert!(
        h.find(Role::Dialog, "Issue 已准备就绪").is_some(),
        "提交后应弹出结果说明对话框"
    );
}

#[test]
fn prepare_issue_prefills_all_logs_when_log_volume_is_small() {
    let _guard = logger_test_lock();
    logger::init_with_dir(None); // 仅内存日志
    logger::log_info("small_prefill_marker_alpha");
    logger::log_info("small_prefill_marker_beta");
    let (mut h, _db, out_dir) = make_harness(AppSettings::default());
    h.app.feedback_summary = "建议增加导出格式".into();
    h.app.feedback_category = 1; // Feature
    h.advance(Duration::from_millis(100));

    let prepared = h.app.prepare_feedback_issue().unwrap();
    assert!(
        prepared.prefill_has_all_logs,
        "小日志量应完整预填进 URL，无需截断"
    );
    assert!(prepared.issue_url.contains("labels=enhancement"));
    assert!(prepared
        .issue_url
        .starts_with("https://github.com/gemic644/Snap.Ana/issues/new"));

    let (_, query) = prepared.issue_url.split_once('?').unwrap();
    let body_encoded = query
        .split('&')
        .find_map(|p| p.strip_prefix("body="))
        .unwrap();
    let body = percent_encoding::percent_decode_str(body_encoded)
        .decode_utf8_lossy()
        .into_owned();
    assert!(body.contains("small_prefill_marker_alpha"));
    assert!(body.contains("small_prefill_marker_beta"));
    assert!(body.contains("建议增加导出格式"));
    assert!(prepared.report_file.starts_with(out_dir.path()));
}
