//! 左下角头像账号弹出层（对齐原版 `UserView` Flyout）的交互测试：
//! 1. 未登录时列出登录方式与「请先登录」；登录入口按所选方式打开对话框的对应页签。
//! 2. 多账号：点击用户切换当前账号（凭据、UID、界面数据随之切换），旧账号在途请求的结果被丢弃。
//! 3. 角色切换、复制 Cookie、移除用户（切换到剩余账号 / 退出全部账号）。
//! 4. 刷新 Cookie：成功替换当前账号凭据；失败保留原凭据；账号已切换时迟到的结果被丢弃。
//! 5. 依赖内嵌网页控件的入口（手机验证码 / HoYoLAB / 旅行工具）保留并提示未实现。

use std::sync::Arc;

use cpui::accesskit::Role;
use cpui_test::{Harness, Setup};
use snap_ana::accounts::{account_key, Account};
use snap_ana::background::TaskEvent;
use snap_ana::config::AppSettings;
use snap_ana::hoyolab::GameRole;
use snap_ana::storage::Database;
use snap_ana::ui::SnapAnaApp;

const CN_COOKIE: &str =
    "cookie_token_v2=v2_ct_a; account_id_v2=10001; account_mid_v2=mid-a; stoken=st-a; stuid=10001";
const OS_COOKIE: &str =
    "cookie_token_v2=v2_ct_b; account_id_v2=20002; account_mid_v2=mid-b; stoken=st-b; stuid=20002";
const CN_UID: &str = "123456789";
const CN_UID_2: &str = "223456789";
const OS_UID: &str = "612345678";

fn role(uid: &str, nickname: &str, region: &str, region_name: &str, level: u32) -> GameRole {
    GameRole {
        game_uid: uid.into(),
        nickname: nickname.into(),
        region: region.into(),
        region_name: region_name.into(),
        level,
        avatar_url: String::new(),
    }
}

fn account(name: &str, cookie: &str, uid: &str, roles: Vec<GameRole>) -> Account {
    Account {
        id: account_key(cookie),
        name: name.into(),
        cookie: cookie.into(),
        is_oversea: snap_ana::accounts::is_oversea(uid, &roles),
        roles,
        uid: uid.into(),
        avatar_url: String::new(),
    }
}

/// 两个已登录账号：A（国服，当前账号，两个角色）与 B（国际服）。
fn two_account_settings() -> AppSettings {
    let a = account(
        "德丽哈哈哈",
        CN_COOKIE,
        CN_UID,
        vec![
            role(CN_UID, "人不吃饭会饿死", "cn_gf01", "天空岛", 60),
            role(CN_UID_2, "第二个角色", "cn_qd01", "世界树", 45),
        ],
    );
    let b = account(
        "旅行者乙",
        OS_COOKIE,
        OS_UID,
        vec![role(OS_UID, "乙的角色", "os_usa", "美服", 55)],
    );
    AppSettings {
        uid_input: CN_UID.into(),
        cookie: CN_COOKIE.into(),
        accounts: vec![a, b],
        ..Default::default()
    }
}

fn make_harness(settings: AppSettings) -> Harness<SnapAnaApp> {
    // 隔离 SNAP_HUTAO_DATA_DIR，防止测试触发 save_settings 写入真实用户 AppData
    static INIT: std::sync::Once = std::sync::Once::new();
    INIT.call_once(|| {
        let dir =
            std::env::temp_dir().join(format!("snap-ana-account-popover-{}", std::process::id()));
        std::fs::create_dir_all(&dir).ok();
        std::env::set_var("SNAP_HUTAO_DATA_DIR", &dir);
    });

    let dir = tempfile::tempdir().unwrap();
    let db = Arc::new(Database::open(&dir.path().join("ui.sqlite")).unwrap());
    std::mem::forget(dir);
    let mut app = SnapAnaApp::new(db, settings);
    // 全程离线：所有后台结果都由测试直接注入事件，不访问外网
    app.offline_mode = true;
    let mut h = Harness::with(Setup::new().size(1360.0, 860.0), app);
    h.settle();
    h
}

/// 与真实入口一致：点击左下角用户卡片打开账号弹出层。
/// 卡片在展开的侧栏（206px）内、位于「设置」入口之上，导航项是链接，所以侧栏内最靠下的文本就是卡片的副标题。
fn open_popover(h: &mut Harness<SnapAnaApp>) {
    let card = h
        .all(Role::Label)
        .into_iter()
        .filter(|el| el.rect().x < 206.0)
        .max_by(|a, b| a.rect().y.partial_cmp(&b.rect().y).unwrap())
        .expect("sidebar user card subtitle must be exposed");
    let (x, y) = card.center();
    h.click_at((x, y));
    h.settle();
    assert!(
        h.find(Role::Button, "米游社").is_some(),
        "clicking the avatar must open the account popover"
    );
}

/// 是否有名为 `name` 的文本（同名文本可能同时出现在侧栏与弹出层，不能用 `find`）。
fn has_label(h: &Harness<SnapAnaApp>, name: &str) -> bool {
    h.all(Role::Label)
        .into_iter()
        .any(|el| el.name() == Some(name))
}

fn toast_texts(h: &Harness<SnapAnaApp>) -> Vec<(String, String)> {
    h.all(Role::Status)
        .into_iter()
        .map(|s| {
            (
                s.node.label().unwrap_or("").to_string(),
                s.node.description().unwrap_or("").to_string(),
            )
        })
        .collect()
}

#[test]
fn logged_out_popover_lists_entries_and_shows_please_login() {
    let mut h = make_harness(AppSettings::default());
    open_popover(&mut h);

    for name in ["米游社", "HoYoLAB", "旅行工具", "刷新 Cookie"] {
        assert!(
            h.find(Role::Button, name).is_some(),
            "popover must expose {name} entry"
        );
    }
    assert!(h.find(Role::Label, "当前用户").is_some());
    assert!(
        h.find(Role::Label, "请先登录").is_some(),
        "logged-out popover must show 请先登录"
    );
    assert!(
        h.find(Role::Button, "刷新 Cookie").is_some(),
        "refresh entry must stay visible when logged out"
    );

    // 未登录时点「刷新 Cookie」只提示，不会发起任何请求
    h.click(Role::Button, "刷新 Cookie");
    h.settle();
    assert!(
        toast_texts(&h)
            .iter()
            .any(|(label, _)| label.contains("请先登录米游社账号")),
        "refresh without an account must ask to log in: {:?}",
        toast_texts(&h)
    );
}

#[test]
fn login_entries_open_dialog_on_the_requested_tab() {
    let mut h = make_harness(AppSettings::default());
    open_popover(&mut h);
    h.click(Role::Button, "米游社");
    h.settle();
    h.click(Role::MenuItem, "手动输入");
    h.settle();
    assert!(h.find(Role::Dialog, "米游社登录").is_some());
    assert_eq!(h.app.login_tab, 1, "手动输入 must open the manual tab");

    h.click(Role::Button, "完成");
    h.settle();
    assert!(h.find(Role::Dialog, "米游社登录").is_none());

    // 重新打开弹出层，选择扫码登录：对话框回到扫码页
    open_popover(&mut h);
    h.click(Role::Button, "米游社");
    h.settle();
    h.click(Role::MenuItem, "扫码登录");
    h.settle();
    assert!(h.find(Role::Dialog, "米游社登录").is_some());
    assert_eq!(h.app.login_tab, 0, "扫码登录 must open the QR tab");
}

#[test]
fn switching_account_replaces_credentials_and_drops_stale_results() {
    let mut h = make_harness(two_account_settings());
    h.app.player_profile = Some(snap_ana::account::demo_profile());
    h.settle();
    open_popover(&mut h);

    assert!(has_label(&h, "德丽哈哈哈"));
    assert!(has_label(&h, "旅行者乙"));
    assert!(has_label(&h, "人不吃饭会饿死"));
    // 角色行在弹出层内（侧栏之外）；侧栏卡片此时也显示同一行「天空岛 | Lv.60」
    assert!(h
        .all(Role::Label)
        .into_iter()
        .any(|el| el.name() == Some("天空岛 | Lv.60") && el.rect().x >= 206.0));

    let epoch_before = h.app.account_epoch;
    let (x, y) = h.get(Role::Label, "旅行者乙").center();
    h.click_at((x, y));
    h.settle();

    assert_eq!(h.app.settings.cookie, OS_COOKIE);
    assert_eq!(h.app.settings.uid_input, OS_UID);
    assert_eq!(
        h.app.settings.accounts.len(),
        2,
        "switching must keep both accounts"
    );
    assert_ne!(h.app.account_epoch, epoch_before);
    assert!(
        h.app.player_profile.is_none(),
        "previous account's profile must be cleared on switch"
    );

    // 切换前发出的请求结果（带着旧批次号）全部作废
    h.app.bridge.inject_event(TaskEvent::PlayerProfileLoaded {
        epoch: epoch_before,
        res: Ok(snap_ana::account::demo_profile()),
        quiet: true,
    });
    h.app.bridge.inject_event(TaskEvent::NoteFetched {
        epoch: epoch_before,
        res: Ok(snap_ana::demo::sample_daily_note(CN_UID)),
        quiet: true,
    });
    h.frame();
    assert!(h.app.player_profile.is_none());
    assert!(h.app.note.is_none());

    // 切换后发出的请求正常生效
    h.app.bridge.inject_event(TaskEvent::NoteFetched {
        epoch: h.app.account_epoch,
        res: Ok(snap_ana::demo::sample_daily_note(OS_UID)),
        quiet: true,
    });
    h.frame();
    assert_eq!(h.app.note.as_ref().map(|n| n.uid.as_str()), Some(OS_UID));
}

#[test]
fn switching_role_updates_uid_of_the_active_account() {
    let mut h = make_harness(two_account_settings());
    open_popover(&mut h);
    let epoch_before = h.app.account_epoch;

    let (x, y) = h.get(Role::Label, "第二个角色").center();
    h.click_at((x, y));
    h.settle();

    assert_eq!(h.app.settings.uid_input, CN_UID_2);
    assert_eq!(
        h.app.settings.cookie, CN_COOKIE,
        "role switch must keep the account"
    );
    let active = h
        .app
        .settings
        .accounts
        .iter()
        .find(|a| a.cookie == CN_COOKIE)
        .expect("account A must still be listed");
    assert_eq!(
        active.uid, CN_UID_2,
        "selected role must be remembered on the account"
    );
    assert_ne!(h.app.account_epoch, epoch_before);
}

#[test]
fn copy_cookie_puts_that_account_cookie_on_the_clipboard() {
    let mut h = make_harness(two_account_settings());
    open_popover(&mut h);

    let out = h.click(Role::Button, "复制 德丽哈哈哈 的 Cookie");
    assert_eq!(out.clipboard.as_deref(), Some(CN_COOKIE));

    // 非当前账号的 Cookie 同样可以复制
    let out = h.click(Role::Button, "复制 旅行者乙 的 Cookie");
    assert_eq!(out.clipboard.as_deref(), Some(OS_COOKIE));
}

#[test]
fn removing_users_switches_to_the_remaining_account_then_logs_out() {
    let mut h = make_harness(two_account_settings());
    open_popover(&mut h);

    // 移除当前账号：切换到剩下的账号，凭据随之替换
    h.click(Role::Button, "移除用户 德丽哈哈哈");
    h.settle();
    assert_eq!(h.app.settings.accounts.len(), 1);
    assert_eq!(h.app.settings.cookie, OS_COOKIE);
    assert_eq!(h.app.settings.uid_input, OS_UID);

    // 移除最后一个账号：退出全部账号
    h.click(Role::Button, "移除用户 旅行者乙");
    h.settle();
    assert!(h.app.settings.accounts.is_empty());
    assert!(h.app.settings.cookie.is_empty());
    assert!(h.app.settings.uid_input.is_empty());
    assert!(!h.app.settings.remember_cookie);
    assert!(
        h.find(Role::Label, "请先登录").is_some(),
        "popover must fall back to 请先登录 after the last account is removed"
    );
}

#[test]
fn refresh_cookie_replaces_active_credentials_and_ignores_stale_results() {
    let mut h = make_harness(two_account_settings());
    open_popover(&mut h);
    let id_a = account_key(CN_COOKIE);

    // 离线模式：不发起请求，只提示
    h.click(Role::Button, "刷新 Cookie");
    h.settle();
    assert!(
        toast_texts(&h)
            .iter()
            .any(|(label, _)| label.contains("离线模式下无法刷新 Cookie")),
        "{:?}",
        toast_texts(&h)
    );
    assert!(h.app.cookie_refreshing.is_none());

    // 刷新成功：当前账号凭据被替换，账号列表同步
    let refreshed = "cookie_token_v2=v2_ct_refreshed; account_id_v2=10001; stoken=st-a";
    h.app.cookie_refreshing = Some(id_a.clone());
    h.app.bridge.inject_event(TaskEvent::CookieRefreshed {
        id: id_a.clone(),
        result: Ok(refreshed.into()),
    });
    h.frame();
    assert_eq!(h.app.settings.cookie, refreshed);
    assert_eq!(h.app.settings.accounts[0].cookie, refreshed);
    assert_eq!(h.app.manual_cookie_input, refreshed);
    assert!(h.app.cookie_refreshing.is_none());
    assert!(toast_texts(&h)
        .iter()
        .any(|(label, _)| label.contains("刷新 CookieToken 成功")));

    // 刷新失败：保留原凭据
    h.app.cookie_refreshing = Some(id_a.clone());
    h.app.bridge.inject_event(TaskEvent::CookieRefreshed {
        id: id_a.clone(),
        result: Err("换取 cookie_token 失败：retcode -100".into()),
    });
    h.frame();
    assert_eq!(h.app.settings.cookie, refreshed);
    assert!(h.app.cookie_refreshing.is_none());

    // 刷新在途时切换了账号：迟到的结果不得改动新账号的凭据
    h.app.cookie_refreshing = Some(id_a.clone());
    let (x, y) = h.get(Role::Label, "旅行者乙").center();
    h.click_at((x, y));
    h.settle();
    assert_eq!(h.app.settings.cookie, OS_COOKIE);
    h.app.bridge.inject_event(TaskEvent::CookieRefreshed {
        id: id_a,
        result: Ok("cookie_token_v2=v2_ct_stale; account_id_v2=10001; stoken=st-a".into()),
    });
    h.frame();
    assert_eq!(
        h.app.settings.cookie, OS_COOKIE,
        "a refresh started for the previous account must not overwrite the new one"
    );
}

#[test]
fn webview_dependent_entries_stay_visible_and_explain_why() {
    let mut h = make_harness(AppSettings::default());
    open_popover(&mut h);

    h.click(Role::Button, "米游社");
    h.settle();
    h.click(Role::MenuItem, "手机验证码");
    h.settle();
    assert!(
        h.find(Role::Dialog, "米游社登录").is_none(),
        "pending login methods must not open the login dialog"
    );
    assert!(
        toast_texts(&h)
            .iter()
            .any(|(label, desc)| label.contains("手机验证码登录暂未实现")
                && desc.contains("cpui/issues/675")),
        "{:?}",
        toast_texts(&h)
    );

    open_popover(&mut h);
    h.click(Role::Button, "HoYoLAB");
    h.settle();
    h.click(Role::MenuItem, "Google");
    h.settle();
    assert!(
        toast_texts(&h)
            .iter()
            .any(|(label, _)| label.contains("HoYoLAB Google 登录暂未实现")),
        "{:?}",
        toast_texts(&h)
    );

    open_popover(&mut h);
    h.click(Role::Button, "旅行工具");
    h.settle();
    assert!(
        toast_texts(&h)
            .iter()
            .any(|(label, _)| label.contains("旅行工具暂未实现")),
        "{:?}",
        toast_texts(&h)
    );
}
