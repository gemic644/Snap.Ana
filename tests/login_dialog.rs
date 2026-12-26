//! 米游社登录弹窗的交互与布局测试：
//! 1. 验证弹窗内所有按钮与输入框均落在对话框面板范围内（不超出裁剪边界）。
//! 2. 验证二维码生命周期状态机（自动出码 -> 扫码确认 -> 后台收尾 -> 成功/失败）及关闭停止轮询。
//! 3. 验证手动 Cookie 草稿隔离：无效草稿不会覆盖已生效 Cookie，退出登录清空凭据。

use std::sync::Arc;
use std::time::{Duration, Instant};

use cpui::accesskit::Role;
use cpui_test::{Harness, Setup};
use snap_ana::background::TaskEvent;
use snap_ana::config::AppSettings;
use snap_ana::qrcode_login::{QrAccount, QrPollResult, QrSession, QrStatus};
use snap_ana::storage::Database;
use snap_ana::ui::{HutaoApp, QrStage};

fn make_harness(size: (f32, f32)) -> Harness<HutaoApp> {
    // 隔离 SNAP_HUTAO_DATA_DIR，防止测试触发 save_settings 写入真实用户 AppData
    static INIT: std::sync::Once = std::sync::Once::new();
    INIT.call_once(|| {
        let dir = std::env::temp_dir().join(format!("snap-ana-login-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).ok();
        std::env::set_var("SNAP_HUTAO_DATA_DIR", &dir);
    });

    let dir = tempfile::tempdir().unwrap();
    let db = Arc::new(Database::open(&dir.path().join("ui.sqlite")).unwrap());
    std::mem::forget(dir);
    let mut settings = AppSettings::default();
    settings.uid_input = "123456789".into();
    settings.cookie = "cookie_token_v2=initial-cookie; account_id_v2=1".into();
    settings.remember_cookie = false;
    let mut app = HutaoApp::new(db, settings);
    // 必须在首帧渲染前开启离线模式，否则首帧会发起真实 HTTP 请求并卡住 loading spinner
    app.offline_mode = true;
    // 预设二维码已就绪，避免手动开启扫码时请求米游社服务器
    app.qr_session = Some(dummy_session());
    app.qr_bitmap = cpui::Bitmap::from_png(&app.qr_session.as_ref().unwrap().png_bytes).ok();
    app.qr_stage = QrStage::Waiting;
    app.qr_status_text = "请使用米游社 App 扫描二维码".into();
    app.qr_last_poll = Instant::now();

    let mut h = Harness::with(Setup::new().size(size.0, size.1), app);
    h.settle();
    h
}

fn dummy_session() -> QrSession {
    let code =
        qrcode::QrCode::new(b"https://user.mihoyo.com/qr?ticket=TEST_TICKET_123456").unwrap();
    let size = code.width();
    let mut rgba = vec![255u8; (size + 8) * (size + 8) * 4];
    for y in 0..size {
        for x in 0..size {
            if matches!(code[(x, y)], qrcode::Color::Dark) {
                let i = ((y + 4) * (size + 8) + (x + 4)) * 4;
                rgba[i] = 0;
                rgba[i + 1] = 0;
                rgba[i + 2] = 0;
                rgba[i + 3] = 255;
            }
        }
    }
    let mut png_bytes = Vec::new();
    {
        let mut enc = png::Encoder::new(&mut png_bytes, (size + 8) as u32, (size + 8) as u32);
        enc.set_color(png::ColorType::Rgba);
        enc.set_depth(png::BitDepth::Eight);
        let mut w = enc.write_header().unwrap();
        w.write_image_data(&rgba).unwrap();
    }
    QrSession {
        ticket: "TEST_TICKET_123456".into(),
        qr_url: "https://user.mihoyo.com/qr?ticket=TEST_TICKET_123456".into(),
        device_id: "test-device".into(),
        is_oversea: false,
        png_bytes,
        created_at: Instant::now(),
    }
}

fn open_dialog(h: &mut Harness<HutaoApp>) {
    // 与真实入口一致：通过左下角用户卡片打开（离线模式下点击不触发网络）
    let target = h
        .all(Role::Label)
        .into_iter()
        .filter(|el| el.rect().x < 206.0)
        .filter(|el| {
            matches!(
                el.name(),
                Some("点击登录米游社" | "点击查看账号信息" | "同步中")
            )
        })
        .max_by(|a, b| a.rect().y.partial_cmp(&b.rect().y).unwrap())
        .expect("sidebar user card subtitle must be exposed");
    let (x, y) = target.center();
    h.click_at((x, y));
    h.settle();
    assert!(h.find(Role::Dialog, "米游社登录").is_some());
}

#[test]
fn dialog_content_never_overflows_dialog_panel_in_qr_and_manual_tabs() {
    for size in [(1360.0, 860.0), (1240.0, 780.0)] {
        let mut h = make_harness(size);
        open_dialog(&mut h);

        for tab in [0usize, 1usize] {
            h.app.login_tab = tab;
            h.app.qr_status_text =
                "已获取登录凭据（stoken），但自动兑换 cookie_token 未成功（retcode -1），部分米游社数据接口可能无法访问。"
                    .into();
            h.settle();

            let dlg = h.get(Role::Dialog, "米游社登录").rect();
            assert!(
                dlg.w <= size.0 - 16.0,
                "dialog must fit within window: {dlg:?}"
            );

            // 检查所有与对话框矩形相交的按钮：不得有一部分被对话框右边界裁掉
            let buttons = h.all(Role::Button);
            for b in &buttons {
                let r = b.rect();
                if r.w <= 0.0 || r.h <= 0.0 {
                    continue;
                }
                let intersects_dialog = r.x < dlg.right()
                    && r.right() > dlg.x
                    && r.y < dlg.bottom()
                    && r.bottom() > dlg.y;
                if intersects_dialog {
                    assert!(
                        r.right() <= dlg.right() + 1.0 && r.x >= dlg.x - 1.0,
                        "tab={tab} size={size:?} button {:?} rect {:?} overflows dialog {:?}",
                        b.name(),
                        r,
                        dlg
                    );
                }
            }

            // 弹窗核心按钮必须真实存在且完整落在对话框面板内部
            let expected_buttons: &[&str] = if tab == 0 {
                &["刷新二维码", "刷新资料", "复制 Cookie", "退出登录", "完成"]
            } else {
                &["粘贴", "登录并保存", "查询概览", "完成"]
            };
            for name in expected_buttons {
                let el = h
                    .find(Role::Button, name)
                    .unwrap_or_else(|| panic!("missing button {name} in tab {tab}"));
                let r = el.rect();
                assert!(r.w > 10.0, "button {name} should have non-zero width");
                assert!(
                    r.x >= dlg.x - 1.0 && r.right() <= dlg.right() + 1.0,
                    "tab={tab} button {name} rect {r:?} is not fully inside dialog {dlg:?}"
                );
            }
        }
    }
}

#[test]
fn qr_success_flow_updates_credentials_only_after_finalize_and_closes_polling() {
    let mut h = make_harness((1360.0, 860.0));
    open_dialog(&mut h);

    // 模拟扫码确认（后端已兑换到 cookie_token）
    let gen = h.app.qr_generation;
    h.app.bridge.inject_event(TaskEvent::QrPolled(
        gen,
        Ok(QrPollResult {
            status: QrStatus::Confirmed,
            message: "扫码登录成功，已获取完整 Cookie".into(),
            account: Some(QrAccount {
                aid: "10001".into(),
                mid: "mid-abc".into(),
                account_name: "测试账号".into(),
                stoken: "st-123".into(),
                cookie: "cookie_token_v2=ct-999; cookie_token=ct-999; account_id_v2=10001; account_mid_v2=mid-abc"
                    .into(),
                has_cookie_token: true,
            }),
        }),
    ));
    h.frame();

    // 尚未完成后台角色与概览收尾时处于 Finalizing，Cookie 已填入但不应伪装成“已保存本机”
    assert_eq!(h.app.qr_stage, QrStage::Finalizing);
    assert!(h.app.settings.cookie.contains("cookie_token_v2=ct-999"));
    assert!(!h.app.settings.remember_cookie);

    // 后台收尾返回概览成功
    h.app.bridge.inject_event(TaskEvent::QrFinalizeDone {
        generation: gen,
        uid: "123456789".into(),
        cookie: "cookie_token_v2=ct-999; cookie_token=ct-999; account_id_v2=10001; account_mid_v2=mid-abc"
            .into(),
        roles: vec![snap_ana::hoyolab::GameRole {
            game_uid: "123456789".into(),
            nickname: "胡桃本桃".into(),
            region: "cn_gf01".into(),
            region_name: "天空岛".into(),
            level: 60,
        }],
        profile: Ok(snap_ana::account::demo_profile()),
    });
    h.settle();

    assert_eq!(h.app.qr_stage, QrStage::Succeeded);
    assert_eq!(h.app.settings.uid_input, "123456789");
    assert!(
        h.app.qr_session.is_none(),
        "succeeded session must stop polling"
    );
    assert!(h.app.player_profile.is_some());
    assert!(
        !h.app.qr_status_text.starts_with("登录成功：") || !h.app.qr_status_text.contains("已保存"),
        "status text must not claim cookie was saved to disk when remember_cookie is false: {}",
        h.app.qr_status_text
    );
}

#[test]
fn stoken_fallback_is_reported_as_warning_not_success() {
    let mut h = make_harness((1360.0, 860.0));
    open_dialog(&mut h);
    let old_cookie = h.app.settings.cookie.clone();
    let gen = h.app.qr_generation;

    h.app.bridge.inject_event(TaskEvent::QrPolled(
        gen,
        Ok(QrPollResult {
            status: QrStatus::Failed,
            message: "已获取登录凭据（stoken），但自动兑换 cookie_token 未成功".into(),
            account: Some(QrAccount {
                aid: "10001".into(),
                mid: "m".into(),
                account_name: "acct".into(),
                stoken: "st-only".into(),
                cookie: "stoken=st-only; account_id=10001".into(),
                has_cookie_token: false,
            }),
        }),
    ));
    h.settle();

    assert_eq!(h.app.qr_stage, QrStage::Failed);
    assert_eq!(
        h.app.settings.cookie, old_cookie,
        "stoken-only failure must not overwrite existing valid cookie"
    );
}

#[test]
fn invalid_manual_cookie_does_not_clobber_active_session_and_clear_works() {
    let mut h = make_harness((1360.0, 860.0));
    open_dialog(&mut h);
    h.app.login_tab = 1;
    h.app.manual_cookie_input = "not-a-valid-cookie".into();
    h.app.login_manual_dirty = true;
    h.settle();

    let before_cookie = h.app.settings.cookie.clone();
    h.click(Role::Button, "登录并保存");
    h.settle();
    assert_eq!(
        h.app.settings.cookie, before_cookie,
        "invalid input must not start check"
    );
    assert!(h.app.manual_hint.contains("未识别到"));

    // 模拟后端校验失败回调（attempt 必须匹配）
    h.app.manual_cookie_input = "stoken=only-st; stuid=123".into();
    h.app.cookie_login_loading = true;
    let attempt = h.app.login_attempt_id;
    h.app.bridge.inject_event(TaskEvent::CookieLoginChecked {
        attempt,
        cookie: "stoken=only-st; stuid=123".into(),
        uid: String::new(),
        roles: vec![],
        profile: Err(snap_ana::error::AppError::InvalidInput(
            "未能获取绑定角色".into(),
        )),
        warning: None,
    });
    h.settle();
    assert_eq!(
        h.app.settings.cookie, before_cookie,
        "rejected manual cookie must keep previously active cookie untouched"
    );
    assert!(h.app.manual_hint.contains("已保留原登录状态"));

    // 点击「退出」清空当前凭据
    h.click(Role::Button, "退出登录");
    h.settle();
    assert!(h.app.settings.cookie.is_empty());
    assert!(h.app.settings.uid_input.is_empty());
    assert!(!h.app.settings.remember_cookie);
}

#[test]
fn closing_dialog_stops_qr_polling_and_ignores_late_results() {
    let mut h = make_harness((1360.0, 860.0));
    open_dialog(&mut h);
    assert!(h.app.qr_session.is_some());
    let gen_before = h.app.qr_generation;

    h.click(Role::Button, "完成");
    h.settle();
    assert!(h.find(Role::Dialog, "米游社登录").is_none());
    assert!(h.app.qr_session.is_none());
    assert_ne!(h.app.qr_generation, gen_before);

    // 迟到的旧 generation 轮询结果不应改变界面状态
    h.app.bridge.inject_event(TaskEvent::QrPolled(
        gen_before,
        Ok(QrPollResult {
            status: QrStatus::Expired,
            message: "二维码已过期".into(),
            account: None,
        }),
    ));
    h.frame();
    assert_ne!(h.app.qr_stage, QrStage::Expired);
}

#[test]
fn expired_qr_stops_polling_and_offers_one_click_refresh() {
    let mut h = make_harness((1360.0, 860.0));
    open_dialog(&mut h);
    let gen = h.app.qr_generation;
    h.app.qr_last_poll = Instant::now() - Duration::from_secs(10);
    h.app.bridge.inject_event(TaskEvent::QrPolled(
        gen,
        Ok(QrPollResult {
            status: QrStatus::Expired,
            message: "二维码已过期".into(),
            account: None,
        }),
    ));
    h.settle();

    assert_eq!(h.app.qr_stage, QrStage::Expired);
    assert!(h.app.qr_session.is_none());
    assert!(
        h.find(Role::Button, "刷新二维码").is_some(),
        "expired state must expose 刷新二维码 button"
    );
    assert!(h.find(Role::Button, "改用手动填写 Cookie").is_some());

    // 离线模式下点击刷新二维码会引导到手动填写页，不发起网络请求
    h.click(Role::Button, "改用手动填写 Cookie");
    h.settle();
    assert_eq!(h.app.login_tab, 1);
}

#[test]
fn login_dialog_panel_is_opaque_from_first_frame_without_popup_fade() {
    // 开启 CPUI 动效（cpui-test 默认关闭动效），验证登录弹窗跳过默认的半透明淡入过渡：
    // 弹窗面板内容区域在打开后第 1 帧即达到最终像素，与稳定后一致（不再出现淡入重绘帧）。
    let dir = std::env::temp_dir().join(format!("snap-ana-login-opaque-{}", std::process::id()));
    std::fs::create_dir_all(&dir).ok();
    std::env::set_var("SNAP_HUTAO_DATA_DIR", &dir);
    let db = Arc::new(Database::open(&dir.join("ui.sqlite")).unwrap());
    let mut settings = AppSettings::default();
    settings.auto_check_update = false;
    settings.uid_input = "123456789".into();
    settings.cookie = "cookie_token_v2=initial".into();
    let mut app = HutaoApp::new(db, settings);
    app.offline_mode = true;
    app.home_ann_auto_loaded = true;
    app.startup_update_checked = true;

    let mut h = Harness::with(Setup::new().size(1360.0, 860.0).motion(true), app);
    h.settle();

    // 直接调用弹窗打开接口后只画 1 帧
    h.press_at((90.0, 740.0));
    h.release_at((90.0, 740.0));
    if !h.app.login_dialog_was_open {
        // 若侧栏按钮位置不同，回退到直接查找弹窗入口的坐标
        let target = h
            .all(Role::Label)
            .into_iter()
            .filter(|el| el.rect().x < 206.0)
            .filter(|el| matches!(el.name(), Some("点击查看账号信息" | "点击登录米游社")))
            .max_by(|a, b| a.rect().y.partial_cmp(&b.rect().y).unwrap())
            .expect("sidebar user card subtitle");
        let c = target.center();
        h.press_at(c);
        h.release_at(c);
    }
    assert!(h.app.login_dialog_was_open);

    let r = h.get(Role::Dialog, "米游社登录").rect();
    // 取面板内空白标题区附近的像素点（避开文本笔画），比较第 1 帧和后续帧
    let sample = |h: &Harness<HutaoApp>| -> Vec<u32> {
        let snap = h.snapshot();
        let w = snap.width as usize;
        let mut out = Vec::new();
        for dy in 40..70 {
            for dx in [20, 100, 300, 420] {
                let x = (r.x + dx as f32) as usize;
                let y = (r.y + dy as f32) as usize;
                out.push(snap.pixels[y * w + x] & 0x00ff_ffff);
            }
        }
        out
    };
    // release_at 会画一帧，随后推进若干 16ms 时间步；若无弹窗动画，像素应完全不变
    let p0 = sample(&h);
    for i in 1..=5 {
        h.ctx.input.time = Some(h.now() + Duration::from_millis(16 * i));
        h.frame();
    }
    let p1 = sample(&h);
    assert_eq!(
        p0, p1,
        "登录弹窗面板像素不应随帧数渐变（不应存在半透明淡入过渡）"
    );

    // 开启真实动效下，点击「完成」按钮与 Esc 关闭也应立即生效、不残留淡出层
    h.click(Role::Button, "完成");
    h.settle();
    assert!(
        h.find(Role::Dialog, "米游社登录").is_none(),
        "关闭登录弹窗后 Dialog 应立即从辅助功能树移除（不留淡出残影）"
    );
    assert!(!h.app.login_dialog_was_open);
}

#[test]
fn qr_loading_state_uses_static_indicator_not_spinning_repaint_loop() {
    let mut h = make_harness((1360.0, 860.0));
    // 让弹窗打开后不触发新的后台拉取：预设 cookie 非空或 offline 状态受控
    h.app.settings.cookie = "cookie_token_v2=existing".into();
    h.app.settings.uid_input = "123456789".into();
    h.app.home_auto_loaded_for = h.app.home_auto_key();
    h.app.home_profile_loading = false;
    h.app.qr_session = None;
    h.app.qr_bitmap = None;
    h.app.qr_stage = QrStage::Creating;
    h.app.qr_loading = true;
    h.app.qr_status_text = "正在向米游社服务器申请二维码…".into();

    // 点击左下角已登录用户卡片打开弹窗（subtitle 为「点击查看账号信息」）
    let subtitle = h.get(Role::Label, "点击查看账号信息");
    let c = subtitle.center();
    h.press_at(c);
    h.release_at(c);
    assert!(h.find(Role::Dialog, "米游社登录").is_some());

    // 点击后弹窗的打开分支不会改 cookie 非空时的 qr_loading，保持 qr_loading=true
    h.app.qr_loading = true;
    h.app.qr_bitmap = None;
    h.app.qr_stage = QrStage::Creating;
    h.frame();

    // 鼠标移到侧栏空白区域，避免 hover 反馈动画
    h.move_to((120.0, 200.0));
    h.ctx.profile_frames(true);
    let mut repaints = 0;
    for _ in 0..10 {
        h.ctx.input.time = Some(h.now() + Duration::from_millis(500));
        if h.frame().repaint {
            repaints += 1;
        }
    }
    assert_eq!(
        repaints, 0,
        "二维码加载中不应每帧触发 repaint 空转（实际 10 帧内重绘 {repaints} 次）"
    );
    assert!(h.find(Role::Label, "正在获取…").is_some());

    // 底层页面的 loading_spinner 在登录弹窗打开期间必须停转：10 帧内重绘次数保持 0
    // （关闭登录弹窗后 loading_spinner 只会 request_repaint_after(120ms) 定时唤醒，不会置 repaint=true）
    for _ in 0..5 {
        h.ctx.input.time = Some(h.now() + Duration::from_millis(120));
        assert!(
            !h.frame().repaint,
            "loading_spinner 定时刷新不应强制满帧率 repaint"
        );
    }
}
