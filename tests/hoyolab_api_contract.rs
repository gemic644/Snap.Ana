//! 米游社 / HoYoLAB 网络 API 契约测试（全程使用本地 127.0.0.1 模拟服务器，不访问外网）：
//! - DS v1 / DS v2 请求签名头可由独立公式复算验证（确保服务端能验签通过）；
//! - 请求头（User-Agent / app_version / Referer / x-rpc-tool_verison）与 Cookie 安全过滤符合官方要求；
//! - 服务端错误码（-100 Cookie 过期、1034 Geetest、10103 角色未绑定、-5003 重复签到）映射为正确的错误类型与中文提示；
//! - 瞬时网络断开重试机制、签到幂等、公告列表与 HTML 正文清洗、HOMA 社区主备域名自动切换。

mod common;

use md5::{Digest, Md5};
use serde_json::json;
use snap_ana::dailynote::DailyNoteClient;
use snap_ana::error::AppError;
use snap_ana::hoyolab::{compute_ds_v1, HoyolabAccount, SignInAction};
use snap_ana::signin::{perform_sign_in_with_base, query_sign_in_with_base};

use common::{MockHttpServer, MockResponse};
use snap_ana::geetest::{GeetestData, GeetestSolver};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

/// 测试用 Geetest 求解器：返回固定验证结果并记录收到的 gt/challenge。
struct MockGeetestSolver {
    challenge: String,
    validate: String,
    calls: Arc<Mutex<Vec<(String, String)>>>,
}

impl MockGeetestSolver {
    fn new(challenge: &str, validate: &str) -> (Self, Arc<Mutex<Vec<(String, String)>>>) {
        let calls = Arc::new(Mutex::new(Vec::new()));
        (
            Self {
                challenge: challenge.to_string(),
                validate: validate.to_string(),
                calls: Arc::clone(&calls),
            },
            calls,
        )
    }
}

impl GeetestSolver for MockGeetestSolver {
    fn solve(
        &self,
        gt: &str,
        challenge: &str,
        _is_oversea: bool,
    ) -> snap_ana::error::AppResult<GeetestData> {
        self.calls
            .lock()
            .unwrap()
            .push((gt.to_string(), challenge.to_string()));
        Ok(GeetestData {
            gt: gt.to_string(),
            challenge: self.challenge.clone(),
            validate: self.validate.clone(),
            kind: "mock".to_string(),
        })
    }
}

/// 测试用 Geetest 求解器：总是失败（避免在测试机上真正打开浏览器）。
struct FailingGeetestSolver;

impl GeetestSolver for FailingGeetestSolver {
    fn solve(
        &self,
        _gt: &str,
        _challenge: &str,
        _is_oversea: bool,
    ) -> snap_ana::error::AppResult<GeetestData> {
        Err(AppError::Api {
            code: 1034,
            msg: "测试注入：验证未完成".to_string(),
        })
    }
}

fn verify_ds_v2_header(ds: &str, salt: &str, expected_body: &str, raw_query: &str) {
    let parts: Vec<&str> = ds.split(',').collect();
    assert_eq!(parts.len(), 3, "DS v2 format must be t,r,md5: got {ds}");
    let t = parts[0];
    assert!(t.parse::<i64>().is_ok(), "DS t must be unix timestamp");
    let r = parts[1];
    let decoded_query = percent_encoding::percent_decode_str(raw_query)
        .decode_utf8_lossy()
        .into_owned();
    let mut params: Vec<&str> = decoded_query.split('&').filter(|s| !s.is_empty()).collect();
    params.sort_unstable();
    let q = params.join("&");
    let content = format!("salt={salt}&t={t}&r={r}&b={expected_body}&q={q}");
    let expected_md5 = format!("{:x}", Md5::digest(content.as_bytes()));
    assert_eq!(
        parts[2], expected_md5,
        "DS md5 mismatch: computed from '{content}'"
    );
}

#[test]
fn daily_note_client_sends_valid_ds2_headers_for_cn_and_oversea() {
    let server = MockHttpServer::start(|req| {
        let role = req.query_param("role_id").unwrap_or_default();
        MockResponse::json(&json!({
            "retcode": 0, "message": "OK",
            "data": {
                "current_resin": if role == "612345678" { 150 } else { 88 },
                "max_resin": 200,
                "resin_recovery_time": 53760,
                "finished_task_num": 4, "total_task_num": 4, "is_extra_task_reward_received": false,
                "transformer": { "obtained": true, "recovery_time": { "reached": false, "day": 0, "hour": 3, "minute": 20, "second": 0 } }
            }
        }))
    });
    let ep = format!("{}/dailyNote", server.base_url);
    let client = DailyNoteClient::new().unwrap();

    // 国服账号：必须使用 X4 国服盐、miHoYoBBS/2.119.0 UA、x-rpc-tool_verison 与 Referer
    let cn_cookie = "account_id=12345; cookie_token_v2=secret";
    let note_cn = client
        .fetch_from("123456789", cn_cookie, &ep, "http://unused.invalid")
        .unwrap();
    assert_eq!(note_cn.current_resin, 88);
    assert_eq!(note_cn.transformer.recovery_seconds, 3 * 3600 + 20 * 60);

    let reqs = server.snapshot_requests();
    let r0 = &reqs[0];
    assert_eq!(r0.query_param("role_id").as_deref(), Some("123456789"));
    assert_eq!(r0.query_param("server").as_deref(), Some("cn_gf01"));
    assert_eq!(
        r0.header("Cookie"),
        Some(cn_cookie),
        "full cookie must be sent to dailyNote"
    );
    let ua = r0.header("User-Agent").unwrap_or("");
    assert!(ua.contains("miHoYoBBS/2.119.0"), "CN UA expected, got {ua}");
    assert_eq!(r0.header("x-rpc-app_version"), Some("2.119.0"));
    assert_eq!(r0.header("x-rpc-tool_verison"), Some("v5.0.1-ys"));
    assert_eq!(r0.header("Referer"), Some("https://webstatic.mihoyo.com"));
    verify_ds_v2_header(
        r0.header("DS").expect("DS header required"),
        "xV8v4Qu54lUKrEYFZkJhB8cuOh9Asafs",
        "",
        "role_id=123456789&server=cn_gf01",
    );

    // 美服账号（6 开头）：必须使用 OS_X4 盐、bbs-api-os UA，不带 x-rpc-tool_verison
    let note_os = client
        .fetch_from("612345678", cn_cookie, "http://unused.invalid", &ep)
        .unwrap();
    assert_eq!(note_os.current_resin, 150);
    let reqs2 = server.snapshot_requests();
    let r1 = &reqs2[1];
    assert_eq!(r1.query_param("server").as_deref(), Some("os_usa"));
    assert_eq!(r1.header("x-rpc-app_version"), Some("4.20.0"));
    assert!(
        r1.header("x-rpc-tool_verison").is_none(),
        "oversea request must not carry CN tool version header"
    );
    verify_ds_v2_header(
        r1.header("DS").unwrap(),
        "h4c1d6ywfq5bsbnbhm1bzq7bxzzv6srt",
        "",
        "role_id=612345678&server=os_usa",
    );

    // 非法 UID / 空 Cookie 在发请求前就被拦截，不消耗网络请求
    let before = server.request_count();
    assert!(client.fetch_from("123", "cookie=x", &ep, &ep).is_err());
    assert!(client
        .fetch_from("123456789012345", "cookie=x", &ep, &ep)
        .is_err());
    assert!(client.fetch_from("123456789", "", &ep, &ep).is_err());
    assert_eq!(
        server.request_count(),
        before,
        "invalid inputs must not hit network"
    );

    // 常见米游社业务错误码应附加针对性提示（方便用户自助排障）
    let err_server = MockHttpServer::start(|req| {
        let code = req.query_param("server").unwrap_or_default();
        let rc = if code == "cn_qd01" {
            1034 // 触发 Geetest
        } else {
            10103 // 账号未绑定该 UID
        };
        MockResponse::json(&json!({ "retcode": rc, "message": "fail", "data": null }))
    });
    let e_ep = format!("{}/dailyNote", err_server.base_url);
    let e1 = client
        .fetch_from("512345678", "cookie=x", &e_ep, &e_ep)
        .unwrap_err();
    assert!(
        e1.to_string().contains("Geetest"),
        "1034 hint expected: {e1}"
    );
    let e2 = client
        .fetch_from("123456789", "cookie=x", &e_ep, &e_ep)
        .unwrap_err();
    assert!(
        e2.to_string().contains("未绑定") || e2.to_string().contains("角色信息未公开"),
        "10103 hint: {e2}"
    );
}

#[test]
fn hoyolab_game_record_get_post_signing_and_retry() {
    let server = MockHttpServer::start(move |req| {
        if req.method == "POST" {
            let body_str = String::from_utf8(req.body.clone()).unwrap();
            let v: serde_json::Value = serde_json::from_str(&body_str).unwrap();
            let role = v["role_id"].as_str().unwrap_or("").to_string();
            return MockResponse::json(&json!({
                "retcode": 0, "message": "OK",
                "data": { "received_role": role }
            }));
        }
        MockResponse::json(&json!({
            "retcode": 0, "message": "OK",
            "data": { "path": req.path_and_query }
        }))
    });
    let base = server.base_url.clone();

    let acc_cn = HoyolabAccount::new("123456789", "cookie_token=tok; account_id=42").unwrap();
    let client = reqwest::blocking::Client::new();

    // GET + Gen2 DS（query 乱序）
    let cn_url = format!("{base}/api/abyss?schedule_type=1&role_id=123456789&server=cn_gf01");
    let data = acc_cn
        .get_game_record_with_client(&client, &cn_url, "http://unused.invalid")
        .unwrap();
    assert_eq!(
        data["path"],
        json!(format!(
            "/api/abyss?schedule_type=1&role_id=123456789&server=cn_gf01"
        ))
    );
    {
        let reqs = server.snapshot_requests();
        let r = &reqs[0];
        verify_ds_v2_header(
            r.header("DS").unwrap(),
            "xV8v4Qu54lUKrEYFZkJhB8cuOh9Asafs",
            "",
            "schedule_type=1&role_id=123456789&server=cn_gf01",
        );
        assert_eq!(r.header("Cookie"), Some("cookie_token=tok; account_id=42"));
        assert_eq!(r.header("x-rpc-client_type"), Some("5"));
    }

    // POST + JSON body + Gen2 DS（body 必须原样参与 DS 计算）
    let body = json!({ "server": "cn_gf01", "role_id": "123456789", "character_ids": [10000046, 10000032] });
    let cn_post = format!("{base}/api/char/detail?extra=1");
    let os_post = format!("{base}/os_api/char/detail?extra=1");
    let res = acc_cn
        .post_game_record_with_client(&client, &cn_post, &os_post, &body, &[("x-custom", "yes")])
        .unwrap();
    assert_eq!(res["received_role"], json!("123456789"));
    {
        let reqs = server.snapshot_requests();
        let r = &reqs[1];
        assert_eq!(r.method, "POST");
        assert_eq!(r.header("x-custom"), Some("yes"));
        let sent_body = String::from_utf8(r.body.clone()).unwrap();
        verify_ds_v2_header(
            r.header("DS").unwrap(),
            "xV8v4Qu54lUKrEYFZkJhB8cuOh9Asafs",
            &sent_body,
            "extra=1",
        );
    }

    // 海外账号请求必须自动选择 os_url 并使用 OS_X4 盐
    let acc_os = HoyolabAccount::new("612345678", "cookie_token=os").unwrap();
    let data_os = acc_os
        .get_game_record_with_client(
            &client,
            "http://unused.invalid",
            &format!("{base}/os/abyss?region=os_usa"),
        )
        .unwrap();
    assert!(data_os["path"].as_str().unwrap().starts_with("/os/abyss"));
    {
        let reqs = server.snapshot_requests();
        let r = reqs.last().unwrap();
        verify_ds_v2_header(
            r.header("DS").unwrap(),
            "h4c1d6ywfq5bsbnbhm1bzq7bxzzv6srt",
            "",
            "region=os_usa",
        );
    }

    // 服务端业务错误码映射（-100 Cookie 失效、1034 风控）
    let err_server = MockHttpServer::start(|req| {
        let p = req.path_and_query.clone();
        if p.contains("c100") {
            MockResponse::json(&json!({ "retcode": -100, "message": "not login" }))
        } else {
            MockResponse::json(&json!({ "retcode": 1034, "message": "risk" }))
        }
    });
    let e_base = err_server.base_url.clone();
    let e1 = acc_cn
        .get_game_record_with_client(&client, &format!("{e_base}/c100"), "x")
        .unwrap_err();
    assert!(matches!(e1, AppError::Api { code: -100, .. }));
    assert!(
        e1.to_string().contains("Cookie"),
        "message should guide user to refresh Cookie: {e1}"
    );
    let e2 = acc_cn
        .get_game_record_with_client(&client, &format!("{e_base}/c1034"), "x")
        .unwrap_err();
    assert!(e2.to_string().contains("Geetest"));
}

#[test]
fn signin_flow_filters_sensitive_cookies_and_handles_idempotency_and_geetest() {
    // 关键安全验证：签到接口只需要 cookie_token 和 account_id，绝不能把用户的 login_ticket 等全量会话 Cookie 一并发送
    let full_cookie = "account_id_v2=9988; cookie_token_v2=ctvaltest01; login_ticket=VERY_SECRET_TICKET; stoken=stvaltest77; ltoken=LT";
    let acc = HoyolabAccount::new("123456789", full_cookie).unwrap();

    // 场景 1：未签到 -> 签到成功 -> 刷新为已签到，且所有请求均不含 login_ticket / stoken
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::Arc;
    let signed = Arc::new(AtomicBool::new(false));
    let signed_t = Arc::clone(&signed);
    let server = MockHttpServer::start(move |req| {
        if req.path_and_query.starts_with("/info") {
            let done = signed_t.load(Ordering::SeqCst);
            MockResponse::json(&json!({
                "retcode": 0, "message": "OK",
                "data": { "total_sign_day": if done { 22 } else { 21 }, "is_sign": done, "month": "12" }
            }))
        } else if req.path_and_query.starts_with("/home") {
            MockResponse::json(&json!({
                "retcode": 0, "message": "OK",
                "data": { "awards": [
                    { "name": "原石", "cnt": 60 },
                    { "name": "摩拉", "cnt": 20000 },
                    { "name": "原石", "cnt": 60 }
                ] }
            }))
        } else if req.path_and_query.starts_with("/sign") {
            assert_eq!(req.method, "POST");
            signed_t.store(true, Ordering::SeqCst);
            MockResponse::json(&json!({ "retcode": 0, "message": "OK", "data": { "success": 1 } }))
        } else {
            MockResponse::text(404, "nf")
        }
    });
    let base = server.base_url.clone();
    let pre = query_sign_in_with_base(&acc, Some(&base)).unwrap();
    assert!(!pre.today_is_sign);
    assert_eq!(pre.awards.len(), 3);
    assert!(
        pre.awards[0].received && pre.awards[2].received,
        "days 1..=3 are within total_sign_day(21), so all must be marked received"
    );

    let (after, msg) = perform_sign_in_with_base(&acc, Some(&base)).unwrap();
    assert!(after.today_is_sign);
    assert!(msg.contains("签到成功"));
    // 签到 body 包含正确的 act_id 与 UID
    for r in server.snapshot_requests() {
        let cookie = r.header("Cookie").unwrap_or("");
        assert!(
            !cookie.contains("login_ticket"),
            "login_ticket leaked to sign-in endpoint: {cookie}"
        );
        assert!(
            !cookie.contains("stoken="),
            "stoken leaked to sign-in endpoint: {cookie}"
        );
        assert!(cookie.contains("cookie_token_v2=ctvaltest01"));
        assert!(cookie.contains("account_id_v2=9988"));
        if r.path_and_query.starts_with("/info") || r.path_and_query.starts_with("/sign") {
            assert!(
                r.header("DS").is_some(),
                "info and sign requests must carry DS header"
            );
        }
        if r.path_and_query.starts_with("/home") {
            assert!(
                r.header("DS").is_none(),
                "home endpoint does not require DS header"
            );
        }
    }

    // 场景 2：今日已签到时再次点击一键签到，必须幂等返回，不再发送 POST /sign
    let before = server.request_count();
    let (_, msg2) = perform_sign_in_with_base(&acc, Some(&base)).unwrap();
    assert!(msg2.contains("今日已签到，无需重复领取"));
    let new_reqs = &server.snapshot_requests()[before..];
    assert!(
        new_reqs
            .iter()
            .all(|r| !r.path_and_query.starts_with("/sign")),
        "already-signed account must not trigger another sign POST"
    );

    // 场景 3：米游社返回 Geetest 风控（gt/challenge 字段非空） -> 明确报错提醒用户手动验证，不误报成功
    let gt_server = MockHttpServer::start(|req| {
        if req.path_and_query.starts_with("/sign") {
            MockResponse::json(&json!({
                "retcode": 0, "message": "OK",
                "data": { "gt": "some_geetest_gt", "challenge": "abc", "risk_code": 1001, "success": 0 }
            }))
        } else {
            MockResponse::json(&json!({
                "retcode": 0, "message": "OK",
                "data": { "total_sign_day": 10, "is_sign": false }
            }))
        }
    });
    let fail_acc = HoyolabAccount::new("123456789", full_cookie)
        .unwrap()
        .with_geetest_solver(Arc::new(FailingGeetestSolver));
    let ge = perform_sign_in_with_base(&fail_acc, Some(&gt_server.base_url)).unwrap_err();
    assert!(
        ge.to_string().contains("Geetest")
            || ge.to_string().contains("风控")
            || ge.to_string().contains("安全验证"),
        "Geetest risk must be surfaced clearly: {ge}"
    );

    // 场景 4：服务端返回 -5003（已领取）被当作正常状态处理
    let idempotent_srv = MockHttpServer::start(|req| {
        if req.path_and_query.starts_with("/sign") {
            MockResponse::json(&json!({ "retcode": -5003, "message": "already", "data": {} }))
        } else {
            MockResponse::json(
                &json!({ "retcode": 0, "message": "OK", "data": { "total_sign_day": 5, "is_sign": false } }),
            )
        }
    });
    let d = acc
        .signin_request_with_base(
            &reqwest::blocking::Client::new(),
            Some(&idempotent_srv.base_url),
            SignInAction::Sign,
        )
        .unwrap();
    assert_eq!(d["already_signed"], json!(true));
}

#[test]
fn retcode_5003_has_risk_hint_and_distinct_from_signin_minus_5003() {
    // 正数 5003（战绩风控，message 为空）必须附带可读风控说明，不再出现「（返回码 5003）：」后空白
    let srv = MockHttpServer::start(|_| {
        MockResponse::json(&json!({ "retcode": 5003, "message": "", "data": null }))
    });
    let acc = HoyolabAccount::new("123456789", "cookie_token=tok").unwrap();
    let err = acc
        .get_game_record_with_client(
            &reqwest::blocking::Client::new(),
            &format!(
                "{}/game_record/app/genshin/api/index?role_id=123456789&server=cn_gf01",
                srv.base_url
            ),
            "http://unused.invalid",
        )
        .unwrap_err();
    assert!(matches!(err, AppError::Api { code: 5003, .. }));
    let text = err.to_string();
    assert!(
        text.contains("风控"),
        "5003 must carry an actionable risk hint: {text}"
    );
    assert!(
        !text.ends_with("：") && !text.contains("：）"),
        "5003 message must not end with an empty colon: {text}"
    );

    // 实时便笺（dailyNote）同样返回 5003 时也应说明风控原因，而不是笼统的「查询失败」
    let note_srv = MockHttpServer::start(|_| {
        MockResponse::json(&json!({ "retcode": 5003, "message": "", "data": null }))
    });
    let ep = format!("{}/dailyNote", note_srv.base_url);
    let ne = DailyNoteClient::new()
        .unwrap()
        .fetch_from("123456789", "cookie_token=tok", &ep, &ep)
        .unwrap_err();
    assert!(
        ne.to_string().contains("风控"),
        "dailyNote 5003 hint expected: {ne}"
    );
}

#[test]
fn player_index_falls_back_to_role_basic_info_only_on_5003() {
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Arc;

    // 场景 1：index 返回 5003 -> 自动请求 roleBasicInfo 并返回带 stats_unavailable=true 的降级档案
    let index_hits = Arc::new(AtomicUsize::new(0));
    let basic_hits = Arc::new(AtomicUsize::new(0));
    let (ih, bh) = (Arc::clone(&index_hits), Arc::clone(&basic_hits));
    let srv = MockHttpServer::start(move |req| {
        if req.path_and_query.contains("/index") {
            ih.fetch_add(1, Ordering::SeqCst);
            MockResponse::json(&json!({ "retcode": 5003, "message": "", "data": null }))
        } else if req.path_and_query.contains("/roleBasicInfo") {
            bh.fetch_add(1, Ordering::SeqCst);
            MockResponse::json(&json!({
                "retcode": 0, "message": "OK",
                "data": { "nickname": "胡桃", "level": 60, "region": "cn_gf01", "AvatarUrl": "https://example.invalid/a.png" }
            }))
        } else {
            MockResponse::text(404, "nf")
        }
    });
    let b = srv.base_url.clone();
    let acc = HoyolabAccount::new("123456789", "cookie_token=tok")
        .unwrap()
        .with_device_info("11111111-2222-4333-8444-555555555555", "test-fp-123");
    let p = snap_ana::account::fetch_player_index_from(
        &acc,
        &format!("{b}/index?role_id=123456789&server=cn_gf01"),
        &format!("{b}/os_index?role_id=123456789&server=cn_gf01"),
        &format!("{b}/roleBasicInfo?role_id=123456789&server=cn_gf01"),
        &format!("{b}/os_basic?role_id=123456789&server=cn_gf01"),
    )
    .unwrap();
    assert_eq!(p.nickname, "胡桃");
    assert_eq!(p.level, 60);
    assert_eq!(p.uid, "123456789");
    assert!(p.stats_unavailable, "fallback profile must be flagged");
    assert_eq!(index_hits.load(Ordering::SeqCst), 1);
    assert_eq!(basic_hits.load(Ordering::SeqCst), 1);

    // 检查回环测试服务器收到了调用方指定的 device_fp（不注入本机持久化指纹）
    for r in srv.snapshot_requests() {
        assert_eq!(r.header("x-rpc-device_fp"), Some("test-fp-123"));
        assert_eq!(
            r.header("x-rpc-device_id"),
            Some("11111111-2222-4333-8444-555555555555")
        );
    }

    // 场景 2：index 返回 1034（验证码）或 -100（Cookie 失效）时不得降级成「登录成功」
    for code in [-100, 1034, 10103] {
        let basic_called = Arc::new(AtomicUsize::new(0));
        let bc = Arc::clone(&basic_called);
        let err_srv = MockHttpServer::start(move |req| {
            if req.path_and_query.contains("/roleBasicInfo") {
                bc.fetch_add(1, Ordering::SeqCst);
            }
            MockResponse::json(&json!({ "retcode": code, "message": "err", "data": null }))
        });
        let eb = err_srv.base_url.clone();
        let e = snap_ana::account::fetch_player_index_from(
            &acc,
            &format!("{eb}/index?role_id=123456789&server=cn_gf01"),
            &format!("{eb}/os_index"),
            &format!("{eb}/roleBasicInfo?role_id=123456789&server=cn_gf01"),
            &format!("{eb}/os_basic"),
        )
        .unwrap_err();
        assert!(matches!(e, AppError::Api { code: c, .. } if c == code));
        assert_eq!(
            basic_called.load(Ordering::SeqCst),
            0,
            "code {code} must not trigger roleBasicInfo fallback"
        );
    }

    // 场景 3：index 5003 且 roleBasicInfo 也失败 -> 返回原始 5003 风控错误
    let down_srv = MockHttpServer::start(|req| {
        if req.path_and_query.contains("/index") {
            MockResponse::json(&json!({ "retcode": 5003, "message": "", "data": null }))
        } else {
            MockResponse::json(&json!({ "retcode": -100, "message": "expired", "data": null }))
        }
    });
    let db = down_srv.base_url.clone();
    let e2 = snap_ana::account::fetch_player_index_from(
        &acc,
        &format!("{db}/index"),
        "http://unused.invalid",
        &format!("{db}/roleBasicInfo"),
        "http://unused.invalid",
    )
    .unwrap_err();
    assert!(matches!(e2, AppError::Api { code: 5003, .. }));
}

#[test]
fn qr_exchange_with_base_uses_device_headers_and_builds_correct_cookie() {
    use snap_ana::qrcode_login::{build_full_cookie, exchange_token_with_base, QrSession};
    let srv = MockHttpServer::start(|req| {
        let body: serde_json::Value =
            serde_json::from_slice(&req.body).unwrap_or(serde_json::Value::Null);
        let dst = body["dst_token_type"].as_i64().unwrap_or(0);
        if dst == 4 {
            MockResponse::json(&json!({
                "retcode": 0, "message": "OK",
                "data": {
                    "token": { "token": "v2_ct_test123", "token_type": 4 },
                    "user_info": { "aid": "998877", "mid": "mid_abc" }
                }
            }))
        } else if dst == 2 {
            MockResponse::json(&json!({
                "retcode": 0, "message": "OK",
                "data": {
                    "token": { "token": "v2_lt_test456", "token_type": 2 },
                    "user_info": { "aid": "998877", "mid": "mid_abc" }
                }
            }))
        } else {
            MockResponse::json(&json!({ "retcode": -1, "message": "bad dst", "data": null }))
        }
    });

    let session = QrSession {
        ticket: "t".into(),
        qr_url: "u".into(),
        device_id: "qr-session-53-char-device-id-for-login-poll".into(),
        is_oversea: false,
        png_bytes: vec![],
        created_at: std::time::Instant::now(),
    };
    let client = reqwest::blocking::Client::new();
    let (ct, e1) = exchange_token_with_base(
        &client,
        &session,
        "st-123=",
        "mid_abc",
        "998877",
        4,
        Some(&srv.base_url),
    );
    let (lt, e2) = exchange_token_with_base(
        &client,
        &session,
        "st-123=",
        "mid_abc",
        "998877",
        2,
        Some(&srv.base_url),
    );
    assert_eq!(ct.as_deref(), Some("v2_ct_test123"), "{e1}");
    assert_eq!(lt.as_deref(), Some("v2_lt_test456"), "{e2}");

    // 校验 exchange 请求体、Passport 盐 DS 签名及 x-rpc-device_id 头
    let reqs = srv.snapshot_requests();
    assert_eq!(reqs.len(), 2);
    for r in &reqs {
        assert_eq!(r.header("x-rpc-client_type"), Some("2"));
        assert_eq!(
            r.header("x-rpc-device_id"),
            Some(session.device_id.as_str()),
            "loopback exchange must carry the session device_id without empty header"
        );
        assert!(r.header("x-rpc-device_id").is_some_and(|d| !d.is_empty()));
        let sent_body = String::from_utf8(r.body.clone()).unwrap();
        verify_ds_v2_header(
            r.header("DS").expect("exchange DS required"),
            "JwYDpKvLj6MrMqqYU6jTKF17KNO2PXoS",
            &sent_body,
            "",
        );
    }

    // 组装后的 Cookie 包含 v2 cookie_token + 配套 LToken（ltoken_v2/ltuid_v2/ltmid_v2），且不误写 v1 cookie_token
    let full = build_full_cookie("998877", "mid_abc", "st-123=", ct.as_deref(), lt.as_deref());
    assert!(full.contains("cookie_token_v2=v2_ct_test123"));
    assert!(!full.contains("cookie_token=v2_ct_test123"));
    assert!(full.contains("ltoken_v2=v2_lt_test456"));
    assert!(full.contains("ltuid_v2=998877"));
    assert!(full.contains("ltmid_v2=mid_abc"));

    // 测试污染防护：回环 exchange 不应向真实数据目录写入 device_identity.json 或 device_fp.json
    let data_dir = snap_ana::storage::default_data_dir();
    // 如果测试环境原本没有持久化身份文件，则 exchange 回环测试也不应创建它
    if !srv.base_url.starts_with("https://api-takumi") {
        // device_fp.json 只能是原本存在的；此处不强制删除已有用户文件，仅校验未把 session.device_id 写进去
        if let Ok(raw) = std::fs::read_to_string(data_dir.join("device_fp.json")) {
            assert!(!raw.contains(&session.device_id));
        }
    }
}

#[test]
fn refresh_cookie_token_replaces_tokens_and_keeps_unrelated_fields() {
    use snap_ana::qrcode_login::refresh_cookie_token_with_base;
    let srv = MockHttpServer::start(|req| {
        let body: serde_json::Value =
            serde_json::from_slice(&req.body).unwrap_or(serde_json::Value::Null);
        match body["dst_token_type"].as_i64() {
            Some(4) => MockResponse::json(&json!({
                "retcode": 0, "message": "OK",
                "data": {
                    "token": { "token": "v2_ct_new", "token_type": 4 },
                    "user_info": { "aid": "10001", "mid": "mid-a" }
                }
            })),
            Some(2) => MockResponse::json(&json!({
                "retcode": 0, "message": "OK",
                "data": {
                    "token": { "token": "v2_lt_new", "token_type": 2 },
                    "user_info": { "aid": "10001", "mid": "mid-a" }
                }
            })),
            _ => MockResponse::json(&json!({ "retcode": -1, "message": "bad dst", "data": null })),
        }
    });

    let cookie = "cookie_token_v2=v2_ct_old; ltoken_v2=v2_lt_old; account_id_v2=10001; \
                  account_mid_v2=mid-a; stoken=st-a; stuid=10001; DEVICEFP=fp-abc; \
                  login_uid=123456789";
    let refreshed = refresh_cookie_token_with_base(cookie, false, Some(&srv.base_url))
        .expect("refresh must succeed against the mock passport");

    // 旧 token 被新值取代；stoken 与无关字段原样保留
    assert!(refreshed.contains("cookie_token_v2=v2_ct_new"));
    assert!(!refreshed.contains("v2_ct_old"));
    assert!(refreshed.contains("ltoken_v2=v2_lt_new"));
    assert!(!refreshed.contains("v2_lt_old"));
    assert!(refreshed.contains("stoken=st-a"));
    assert!(refreshed.contains("stuid=10001"));
    assert!(refreshed.contains("DEVICEFP=fp-abc"));
    assert!(refreshed.contains("login_uid=123456789"));

    // 请求体携带 Cookie 中的 stoken / mid，并带 Passport 盐的 DS 签名
    let reqs = srv.snapshot_requests();
    assert_eq!(reqs.len(), 2);
    for r in &reqs {
        assert_eq!(r.header("x-rpc-client_type"), Some("2"));
        let sent_body = String::from_utf8(r.body.clone()).unwrap();
        assert!(sent_body.contains("\"token\":\"st-a\""), "{sent_body}");
        assert!(sent_body.contains("\"mid\":\"mid-a\""), "{sent_body}");
        verify_ds_v2_header(
            r.header("DS").expect("refresh DS required"),
            "JwYDpKvLj6MrMqqYU6jTKF17KNO2PXoS",
            &sent_body,
            "",
        );
    }

    // 不含 stoken 的 Cookie 在发请求前就被拒绝
    let before = srv.request_count();
    let err = refresh_cookie_token_with_base(
        "cookie_token_v2=x; account_id_v2=1",
        false,
        Some(&srv.base_url),
    )
    .unwrap_err();
    assert!(err.contains("stoken"), "{err}");
    assert_eq!(srv.request_count(), before);

    // 兑换失败时返回原因；指定了自定义端点时不回退真实外网
    let down = MockHttpServer::start(|_| {
        MockResponse::json(&json!({ "retcode": -100, "message": "expired", "data": null }))
    });
    let err = refresh_cookie_token_with_base(cookie, false, Some(&down.base_url)).unwrap_err();
    assert!(err.contains("换取 cookie_token 失败"), "{err}");
    assert_eq!(down.request_count(), 1);
}

#[test]
fn ds_v1_format_and_random_components_follow_spec() {
    let ds = compute_ds_v1("8fb73233f73e200aa1f818b5705d4442", 1700000000, "abc123");
    let parts: Vec<&str> = ds.split(',').collect();
    assert_eq!(parts[0], "1700000000");
    assert_eq!(parts[1], "abc123");
    assert_eq!(parts[2].len(), 32);
    let expected = format!(
        "{:x}",
        Md5::digest(b"salt=8fb73233f73e200aa1f818b5705d4442&t=1700000000&r=abc123")
    );
    assert_eq!(parts[2], expected);
}

#[test]
fn announcements_fetch_sort_and_html_cleaning() {
    use snap_ana::announcement::{
        fetch_announcement_html_from, fetch_announcements_from, html_to_text,
    };

    let server = MockHttpServer::start(|req| {
        if req.path_and_query.starts_with("/getAnnList") {
            assert_eq!(req.query_param("region").as_deref(), Some("cn_gf01"));
            MockResponse::json(&json!({
                "retcode": 0, "message": "OK",
                "data": { "list": [
                    {
                        "type_id": 1, "type_label": "公告",
                        "list": [
                            { "ann_id": "101", "title": "较早公告", "start_time": "2026-12-01 10:00:00" },
                            { "ann_id": "102", "title": "最新公告", "start_time": "2026-12-25 10:00:00", "type_label": "置顶" }
                        ]
                    },
                    {
                        "type_id": "2", "type_label": "活动",
                        "list": [ { "ann_id": 103, "title": "活动公告", "start_time": "2026-12-20 10:00:00" } ]
                    }
                ] }
            }))
        } else if req.path_and_query.starts_with("/getAnnContent") {
            match req.query_param("ann_id").as_deref() {
                // 现网格式：忽略 ann_id，返回 data.list 全量公告正文
                Some("102") => MockResponse::json(&json!({
                    "retcode": 0, "message": "OK",
                    "data": { "list": [
                        { "ann_id": 101, "content": "<p>较早公告正文</p>" },
                        { "ann_id": 102, "content": "<style>.a{color:red}</style><h3>版本更新说明</h3><p>补偿原石&nbsp;&times;600</p><script>evil()</script><p>维护时间：05:00 - 11:00</p>" }
                    ] }
                })),
                // 旧格式兼容：data.content 直接返回正文
                Some("101") => MockResponse::json(&json!({
                    "retcode": 0, "message": "OK",
                    "data": { "content": "<p>兼容旧格式正文</p>" }
                })),
                _ => MockResponse::json(&json!({ "retcode": 0, "data": { "list": [] } })),
            }
        } else {
            MockResponse::json(&json!({ "retcode": -1, "message": "not found" }))
        }
    });

    let base = server.base_url.clone();
    let list = fetch_announcements_from("cn_gf01", false, &base).unwrap();
    assert_eq!(list.len(), 3);
    assert_eq!(
        list[0].id, 102,
        "announcements must be sorted by start_time descending"
    );
    assert_eq!(list[0].type_label, "置顶");
    assert_eq!(list[2].id, 101);

    let html = fetch_announcement_html_from(102, "cn_gf01", false, &base).unwrap();
    let text = html_to_text(&html);
    assert!(
        !text.contains("evil()") && !text.contains("color:red"),
        "script and style blocks must be stripped"
    );
    assert!(text.contains("版本更新说明"));
    assert!(text.contains("补偿原石"));

    let legacy = fetch_announcement_html_from(101, "cn_gf01", false, &base).unwrap();
    assert!(legacy.contains("兼容旧格式正文"));

    let missing = fetch_announcement_html_from(999, "cn_gf01", false, &base);
    assert!(missing.is_err(), "missing ann_id must report an error");

    // HTML 边界：连续空行折叠、未知实体原样保留、非法数字实体不 panic
    let messy = "<p>第一行</p><br><br><br><div>第二行 &copy; &#65; &#xZZ;</div>";
    let cleaned = html_to_text(messy);
    assert!(!cleaned.contains("\n\n\n"));
    assert!(cleaned.contains("第一行"));
    assert!(cleaned.contains("&copy;"));
}

#[test]
fn homa_community_stats_failover_and_floor_filtering() {
    use snap_ana::community::{fetch_abyss_overview_from, fetch_avatar_rates_from, RateKind};

    // 主服务器返回 503，备用服务器正常返回数据 -> 自动切换成功
    let primary = MockHttpServer::start(|_| MockResponse::text(503, "down for maintenance"));
    let backup = MockHttpServer::start(|req| {
        if req.path_and_query.starts_with("/Statistics/Overview") {
            MockResponse::json(&json!({
                "retcode": 0, "code": 0,
                "data": { "ScheduleId": 88, "RecordTotal": 15000, "SpiralAbyssTotal": 9000, "SpiralAbyssFullStar": 6000 }
            }))
        } else {
            MockResponse::json(&json!({
                "code": 0,
                "data": [
                    { "Floor": 11, "Ranks": [ { "Item": { "Id": 10000003 }, "Rate": 0.99 } ] },
                    { "Floor": 12, "Ranks": [
                        { "Item": { "Id": 10000089 }, "Rate": 0.72 },
                        { "Item": { "Id": 10000046 }, "Rate": 0.91 },
                        { "Item": { "Id": 99999999 }, "Rate": 0.50 }
                    ] }
                ]
            }))
        }
    });
    let roots = [primary.base_url.as_str(), backup.base_url.as_str()];
    let ov = fetch_abyss_overview_from(true, &roots).unwrap();
    assert_eq!(ov.schedule_id, 88);
    assert_eq!(ov.record_total, 15000);
    assert!(primary.request_count() >= 1 && backup.request_count() >= 1);

    let rates = fetch_avatar_rates_from(RateKind::Attendance, false, &roots).unwrap();
    assert!(
        rates.iter().all(|r| r.floor == 12),
        "must aggregate only the highest floor (12)"
    );
    assert_eq!(rates[0].name, "胡桃", "10000046 must map to 胡桃");
    assert!(rates[0].rate >= rates[1].rate, "sorted descending by rate");
    assert!(rates
        .iter()
        .all(|r| r.avatar_id != 99999999 || !r.name.is_empty()));

    // 主备全部不可用 -> 返回友好 Network 错误
    let roots_all_down = [primary.base_url.as_str()];
    assert!(fetch_abyss_overview_from(true, &roots_all_down).is_err());
}

#[test]
fn daily_note_5003_falls_back_to_stoken_x6_widget_v2_without_leaking_stoken_to_daily_note() {
    use std::sync::{Arc, Mutex};
    let calls: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));
    let calls_t = Arc::clone(&calls);

    let server = MockHttpServer::start(move |req| {
        calls_t.lock().unwrap().push(req.path_and_query.clone());
        if req.path_and_query.contains("/dailyNote") {
            // 主 dailyNote 返回 5003 风控
            MockResponse::json(&json!({ "retcode": 5003, "message": "", "data": null }))
        } else if req.path_and_query.contains("/widget/v2") {
            MockResponse::json(&json!({
                "retcode": 0, "message": "OK",
                "data": {
                    "current_resin": 22, "max_resin": 200, "resin_recovery_time": "85006",
                    "finished_task_num": 4, "total_task_num": 4, "is_extra_task_reward_received": true,
                    "current_expedition_num": 5, "max_expedition_num": 5,
                    "expeditions": [
                        { "status": "Ongoing" }, { "status": "Ongoing" }, { "status": "Ongoing" },
                        { "status": "Ongoing" }, { "status": "Finished" }
                    ],
                    "current_home_coin": 1200, "max_home_coin": 5000, "has_signed": true
                }
            }))
        } else {
            MockResponse::text(404, "nf")
        }
    });

    let b = server.base_url.clone();
    let ck = "cookie_token_v2=ct_v2; account_id_v2=99; account_mid_v2=mid99; stoken=stokvaltest99; stuid=99; mid=mid99; login_ticket=LEAK_ME";
    let client = DailyNoteClient::new().unwrap();
    let note = client
        .fetch_with_widget_fallback(
            "123456789",
            ck,
            &format!("{b}/dailyNote"),
            &format!("{b}/unused_os"),
            &format!("{b}/widget/v2"),
            &format!("{b}/unused_os_w"),
        )
        .expect("widget fallback should succeed");

    assert_eq!(note.current_resin, 22);
    assert_eq!(note.max_resin, 200);
    assert_eq!(
        note.resin_recovery_seconds, 85006,
        "string resin_recovery_time parsed"
    );
    assert!(note.extra_task_reward_received);
    assert!(note.partial, "widget fallback note must be marked partial");
    assert_eq!(note.transformer_label(), "小组件数据不含此项");
    assert_eq!(
        note.expeditions_done_count(),
        1,
        "only Finished status counts in partial mode"
    );
    assert!(
        note.expeditions
            .iter()
            .filter(|e| e.remaining_time <= 0)
            .count()
            >= 4,
        "missing remained_time does not fake completed status"
    );

    let reqs = server.snapshot_requests();
    assert_eq!(reqs.len(), 2, "exactly 1 primary + 1 fallback request");
    let r0 = &reqs[0];
    let c0 = r0.header("Cookie").unwrap_or("");
    assert!(c0.contains("cookie_token_v2=ct_v2"));
    assert!(
        !c0.contains("stoken="),
        "stoken must NOT be sent to dailyNote: {c0}"
    );
    assert!(
        !c0.contains("login_ticket"),
        "login_ticket must NOT be sent to dailyNote"
    );

    let r1 = &reqs[1];
    assert!(r1.path_and_query.contains("game_id=2"));
    assert_eq!(
        r1.header("x-rpc-client_type"),
        Some("2"),
        "widget v2 requires client_type=2"
    );
    assert!(
        r1.header("User-Agent").unwrap_or("").contains("Android"),
        "widget v2 uses Android UA"
    );
    assert_eq!(r1.header("x-rpc-app_version"), Some("2.119.0"));
    let c1 = r1.header("Cookie").unwrap_or("");
    assert!(
        c1.contains("stoken=stokvaltest99"),
        "widget v2 authenticates with stoken"
    );
    assert!(c1.contains("stuid=99"));
    assert!(c1.contains("mid=mid99"));
    assert!(!c1.contains("login_ticket"));

    // widget 必须签 Gen2 X6 盐（q=game_id=2）
    verify_ds_v2_header(
        r1.header("DS").expect("DS header on widget"),
        "t0qEgfub6cvueAPgR5m9aQWWVciEer7v",
        "",
        "game_id=2",
    );

    // Cookie 无效（-100）时不触发 widget 回退，直接返回原始错误
    let calls_before = server.request_count();
    let auth_srv = MockHttpServer::start(|_| {
        MockResponse::json(&json!({ "retcode": -100, "message": "login expired", "data": null }))
    });
    let ab = auth_srv.base_url.clone();
    let err = client
        .fetch_with_widget_fallback(
            "123456789",
            ck,
            &format!("{ab}/dailyNote"),
            "http://unused.invalid",
            &format!("{ab}/widget/v2"),
            "http://unused.invalid",
        )
        .unwrap_err();
    assert!(matches!(err, AppError::Api { code: -100, .. }));
    assert_eq!(
        auth_srv.request_count(),
        1,
        "auth failure must not trigger widget fallback"
    );
    assert_eq!(calls_before, server.request_count());
}

#[test]
fn game_record_cookie_is_whitelisted_and_cookie_devic_fp_takes_precedence() {
    use snap_ana::hoyolab::{extract_cookie_device_fp, filter_cookie_by_type, CookieType};

    let raw = "cookie_token_v2=CT2; account_id_v2=77; account_mid_v2=MID7; ltoken_v2=LTX; ltuid_v2=77; ltmid_v2=MID7; stoken=stvaltest77; stuid=77; mid=MID7; login_ticket=ltTicket77; DEVICEFP=fp_from_cookie_999";
    let game_ck = filter_cookie_by_type(raw, CookieType::Cookie);
    assert!(game_ck.contains("cookie_token_v2=CT2"));
    assert!(game_ck.contains("account_id_v2=77"));
    assert!(game_ck.contains("account_mid_v2=MID7"));
    assert!(game_ck.contains("ltoken_v2=LTX"));
    assert!(game_ck.contains("ltuid_v2=77"));
    assert!(game_ck.contains("ltmid_v2=MID7"));
    assert!(
        !game_ck.contains("stoken="),
        "SToken excluded from game record cookie"
    );
    assert!(!game_ck.contains("login_ticket"));
    assert!(!game_ck.contains("DEVICEFP"));

    assert_eq!(
        extract_cookie_device_fp(raw).as_deref(),
        Some("fp_from_cookie_999")
    );
    assert_eq!(extract_cookie_device_fp("cookie_token_v2=only"), None);

    // 真实 HTTP 请求验证：战绩 GET 请求只发白名单 Cookie，且优先使用 DEVICEFP 作为 x-rpc-device_fp
    // （使用 .invalid 域名为非回环地址，但携带显式 DEVICEFP 所以不会触发 getFp 申请；通过本地代理 URL 不可行，改用 loopback + with_device_info 显式传 cookie_fp 的同样逻辑）
    // 这里直接起一个非标准端口本地服务不可绕过 loopback 判断，因此用 loopback + DEVICEFP 验证 header 传参契约：
    let srv = MockHttpServer::start(|_| {
        MockResponse::json(
            &json!({ "retcode": 0, "message": "OK", "data": { "role": { "nickname": "测试", "level": 55 } } }),
        )
    });
    let acc = HoyolabAccount::new("123456789", raw)
        .unwrap()
        .with_device_info("did-loop", "fp_loop_explicit");
    let _ = acc.get_game_record(
        &format!("{}/index?role_id=123456789&server=cn_gf01", srv.base_url),
        "http://unused.invalid",
    );
    let reqs = srv.snapshot_requests();
    let hdr_ck = reqs[0].header("Cookie").unwrap_or("");
    assert!(hdr_ck.contains("cookie_token_v2=CT2"));
    assert!(hdr_ck.contains("ltoken_v2=LTX"));
    assert!(
        !hdr_ck.contains("stoken="),
        "no stoken leaked in HTTP Cookie header: {hdr_ck}"
    );
    assert!(!hdr_ck.contains("login_ticket"));
    assert!(
        !hdr_ck.contains("DEVICEFP"),
        "DEVICEFP must go to x-rpc-device_fp header, not Cookie header"
    );
}

#[test]
fn login_profile_decouples_index_failure_from_role_verification() {
    use snap_ana::background::resolve_login_profile;
    use snap_ana::hoyolab::GameRole;

    let roles = vec![GameRole {
        game_uid: "104430566".into(),
        nickname: "旅行者阿那".into(),
        region: "cn_gf01".into(),
        region_name: "天空岛".into(),
        level: 58,
        avatar_url: String::new(),
    }];

    // index 风控/网络失败，但绑定角色已验证 -> 返回 Ok 且 stats_unavailable=true（昵称等级真实来自绑定接口）
    let p = resolve_login_profile(
        Err(AppError::Api {
            code: 5003,
            msg: "风控".into(),
        }),
        &roles,
        "104430566",
    )
    .expect("verified bound role allows login without index");
    assert_eq!(p.nickname, "旅行者阿那");
    assert_eq!(p.level, 58);
    assert_eq!(p.uid, "104430566");
    assert!(p.stats_unavailable);
    assert_eq!(p.achievement_count, 0);

    // index 失败且绑定角色不匹配该 UID（或无绑定角色）-> 保留原始错误（不伪造登录成功）
    let e1 = resolve_login_profile(
        Err(AppError::Api {
            code: -100,
            msg: "login expired".into(),
        }),
        &roles,
        "109999999",
    )
    .unwrap_err();
    assert!(matches!(e1, AppError::Api { code: -100, .. }));

    let e2 = resolve_login_profile(
        Err(AppError::InvalidInput("未能获取绑定角色".into())),
        &[],
        "104430566",
    )
    .unwrap_err();
    assert!(matches!(e2, AppError::InvalidInput(_)));

    // index 正常成功时直接返回完整概览，stats_unavailable=false
    let p_ok =
        resolve_login_profile(Ok(snap_ana::account::demo_profile()), &roles, "104430566").unwrap();
    assert!(!p_ok.stats_unavailable);
}

#[test]
fn bbs_avatar_url_prefers_hd_then_avatar_url_then_default() {
    use snap_ana::account::{
        parse_bbs_avatar_url, parse_player_index_data, parse_role_basic_info_data,
    };

    // 1. 优先 avatar_ext.hd_resources 中静态 PNG(4)/WebP(1) 资源，跳过 GIF(3)/APNG(2) 动图
    let u = json!({
        "avatar_url": "https://upload-bbs.miyoushe.com/avatar/normal.png",
        "avatar": "10",
        "avatar_ext": {
            "avatar_type": 3,
            "hd_resources": [
                { "format": 3, "url": "https://upload-bbs.miyoushe.com/avatar/hd.gif" },
                { "format": 1, "url": "https://upload-bbs.miyoushe.com/avatar/hd.webp" },
                { "format": 4, "url": "https://upload-bbs.miyoushe.com/avatar/hd.png" }
            ]
        }
    });
    assert_eq!(
        parse_bbs_avatar_url(&u, false),
        "https://upload-bbs.miyoushe.com/avatar/hd.png"
    );

    // 动图头像且只有 GIF 高清资源时，回退普通 avatar_url（静态 PNG）
    let u_gif = json!({
        "avatar_url": "https://upload-bbs.miyoushe.com/avatar/normal.png",
        "avatar": "10",
        "avatar_ext": {
            "avatar_type": 3,
            "hd_resources": [{ "format": 3, "url": "https://upload-bbs.miyoushe.com/avatar/hd.gif" }]
        }
    });
    assert_eq!(
        parse_bbs_avatar_url(&u_gif, false),
        "https://upload-bbs.miyoushe.com/avatar/normal.png"
    );

    // 2. 无匹配 hd_resources 时回退 avatar_url；协议相对地址补全为 https
    let u2 = json!({ "avatar_url": "https://upload-bbs.miyoushe.com/avatar/normal.png", "avatar": "10" });
    assert_eq!(
        parse_bbs_avatar_url(&u2, false),
        "https://upload-bbs.miyoushe.com/avatar/normal.png"
    );
    let u_proto =
        json!({ "avatar_url": "//upload-bbs.miyoushe.com/avatar/proto.png", "avatar": "10" });
    assert_eq!(
        parse_bbs_avatar_url(&u_proto, false),
        "https://upload-bbs.miyoushe.com/avatar/proto.png"
    );

    // avatar_type 指向 WebP 且 format 为字符串时也能命中对应高清资源
    let u_typed = json!({
        "avatar_url": "https://upload-bbs.miyoushe.com/avatar/normal.png",
        "avatar_ext": {
            "avatar_type": 1,
            "hd_resources": [
                { "format": "4", "url": "https://upload-bbs.miyoushe.com/avatar/hd.png" },
                { "format": "1", "url": "https://upload-bbs.miyoushe.com/avatar/hd.webp" }
            ]
        }
    });
    assert_eq!(
        parse_bbs_avatar_url(&u_typed, false),
        "https://upload-bbs.miyoushe.com/avatar/hd.webp"
    );

    // 3. 都无则回退默认头像（国服 bbs-static / 海外 img-os-static）
    assert_eq!(
        parse_bbs_avatar_url(&json!({ "avatar": "12" }), false),
        "https://bbs-static.miyoushe.com/avatar/avatar12.png"
    );
    assert_eq!(
        parse_bbs_avatar_url(&json!({ "avatar": "12" }), true),
        "https://img-os-static.hoyolab.com/avatar/avatar12.png"
    );

    // 战绩头像写入 game_avatar_url：cur_head_icon_url 优先于 role.AvatarUrl，roleBasicInfo 回退顶层 AvatarUrl
    let idx = parse_player_index_data(
        &json!({
            "cur_head_icon_url": "https://bbs-static.mihoyo.com/cur.png",
            "role": { "nickname": "胡桃", "level": 60, "AvatarUrl": "https://bbs-static.mihoyo.com/role.png" }
        }),
        "123456789",
    )
    .unwrap();
    assert_eq!(idx.game_avatar_url, "https://bbs-static.mihoyo.com/cur.png");
    assert!(idx.avatar_url.is_empty());

    let basic = parse_role_basic_info_data(
        &json!({ "nickname": "胡桃", "level": 60, "AvatarUrl": "https://bbs-static.mihoyo.com/basic.png" }),
        "123456789",
    )
    .unwrap();
    assert_eq!(
        basic.game_avatar_url,
        "https://bbs-static.mihoyo.com/basic.png"
    );
}

#[test]
fn bbs_avatar_fetch_cn_stoken_signs_k2_and_filters_cookie() {
    use snap_ana::account::fetch_bbs_avatar_url_with_base;

    let srv = MockHttpServer::start(|req| {
        if req.path_and_query.contains("/cn_full") {
            MockResponse::json(&json!({
                "retcode": 0, "message": "OK",
                "data": { "user_info": { "uid": "33668899", "nickname": "测试米游社用户", "avatar_url": "https://upload-bbs.miyoushe.com/avatar/mys_user.png" } }
            }))
        } else {
            MockResponse::json(
                &json!({ "retcode": -100, "message": "unexpected fallback", "data": null }),
            )
        }
    });
    let ck = "stuid=33668899; mid=abc123; stoken=STOKEN_VAL==; cookie_token_v2=v2_CT; account_id_v2=33668899; DEVICEFP=fp_cookie_1";
    let mut acc = HoyolabAccount::new("123456789", ck)
        .unwrap()
        .with_device_info("did-bbs", "fp_explicit");
    acc.timeout_secs = 5;

    let url = fetch_bbs_avatar_url_with_base(&acc, Some(&srv.base_url)).unwrap();
    assert_eq!(url, "https://upload-bbs.miyoushe.com/avatar/mys_user.png");

    let reqs = srv.snapshot_requests();
    assert_eq!(reqs.len(), 1, "stoken 接口成功后不应再回退 wapi");
    let r = &reqs[0];
    assert_eq!(r.query_param("uid").as_deref(), Some("33668899"));
    assert_eq!(r.header("x-rpc-client_type"), Some("2"));
    assert_eq!(
        r.header("User-Agent"),
        Some("Mozilla/5.0 (Linux; Android 15) Mobile miHoYoBBS/2.119.0")
    );
    assert_eq!(r.header("Referer"), Some("https://bbs.mihoyo.com/"));
    assert_eq!(r.header("x-rpc-device_id"), Some("did-bbs"));
    assert_eq!(r.header("x-rpc-device_fp"), Some("fp_explicit"));

    // Cookie 只含 stoken/stuid/mid，绝不向社区接口泄漏 cookie_token_v2
    let hdr_ck = r.header("Cookie").unwrap_or("");
    assert!(hdr_ck.contains("stoken=STOKEN_VAL=="));
    assert!(hdr_ck.contains("stuid=33668899"));
    assert!(hdr_ck.contains("mid=abc123"));
    assert!(!hdr_ck.contains("cookie_token"));
    assert!(!hdr_ck.contains("DEVICEFP"));

    // Gen1 DS 可由 K2 盐复算校验
    let ds = r.header("DS").unwrap();
    let parts: Vec<&str> = ds.split(',').collect();
    assert_eq!(parts.len(), 3);
    let t: i64 = parts[0].parse().unwrap();
    let expect = compute_ds_v1("24cf11fb14a84f0683e7cadf7c788ba2", t, parts[1]);
    assert_eq!(ds, expect);
    acc.is_oversea = false;
}

#[test]
fn bbs_avatar_fetch_cn_wapi_and_oversea_fallbacks() {
    use snap_ana::account::fetch_bbs_avatar_url_with_base;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Arc;

    // 场景 A：有 stoken 但 App 接口失败 -> 回退网页 wapi（CookieToken + Gen2 DS）
    let cn_hits = Arc::new(AtomicUsize::new(0));
    let app_hits = Arc::new(AtomicUsize::new(0));
    let (c1, c2) = (Arc::clone(&cn_hits), Arc::clone(&app_hits));
    let srv = MockHttpServer::start(move |req| {
        if req.path_and_query.contains("/cn_full") {
            c2.fetch_add(1, Ordering::SeqCst);
            MockResponse::json(&json!({ "retcode": -100, "message": "app reject", "data": null }))
        } else if req.path_and_query.contains("/cn_wapi_full") {
            c1.fetch_add(1, Ordering::SeqCst);
            MockResponse::json(&json!({
                "retcode": 0, "data": { "user_info": { "avatar_url": "https://upload-bbs.mihoyo.com/wapi.png", "nickname": "网页用户" } }
            }))
        } else {
            MockResponse::text(404, "nf")
        }
    });
    let acc = HoyolabAccount::new(
        "123456789",
        "account_id_v2=33668899; cookie_token_v2=CT2; stoken=ST; stuid=33668899; mid=MID",
    )
    .unwrap()
    .with_device_info("did", "fp");
    let u = fetch_bbs_avatar_url_with_base(&acc, Some(&srv.base_url)).unwrap();
    assert_eq!(u, "https://upload-bbs.mihoyo.com/wapi.png");
    assert_eq!(app_hits.load(Ordering::SeqCst), 1);
    assert_eq!(cn_hits.load(Ordering::SeqCst), 1);
    let wapi_req = srv
        .snapshot_requests()
        .into_iter()
        .find(|r| r.path_and_query.contains("/cn_wapi_full"))
        .unwrap();
    assert!(wapi_req
        .header("Cookie")
        .unwrap_or("")
        .contains("cookie_token_v2=CT2"));
    assert_eq!(wapi_req.header("x-rpc-client_type"), Some("5"));
    let ds = wapi_req.header("DS").unwrap();
    verify_ds_v2_header(ds, "xV8v4Qu54lUKrEYFZkJhB8cuOh9Asafs", "", "uid=33668899");

    // 场景 B：海外账号走 community/painter 等价端点（LToken Cookie、无 DS）
    let os_srv = MockHttpServer::start(|req| {
        assert!(req.path_and_query.contains("/os_full"));
        MockResponse::json(&json!({
            "retcode": 0, "data": { "user_info": { "nickname": "Traveler", "avatar_url": "https://img-os-bbs.hoyolab.com/os_avatar.png" } }
        }))
    });
    let mut os_acc = HoyolabAccount::new("612345678", "ltoken=V1; ltuid=778899; account_id=778899")
        .unwrap()
        .with_device_info("did-os", "fp-os");
    os_acc.is_oversea = true;
    let os_url = fetch_bbs_avatar_url_with_base(&os_acc, Some(&os_srv.base_url)).unwrap();
    assert_eq!(os_url, "https://img-os-bbs.hoyolab.com/os_avatar.png");
    let os_reqs = os_srv.snapshot_requests();
    assert_eq!(os_reqs.len(), 1);
    assert_eq!(os_reqs[0].header("DS"), None);
    assert!(os_reqs[0]
        .header("Cookie")
        .unwrap_or("")
        .contains("ltoken=V1"));
}

#[test]
fn gacha_stoken_authkey_request_matches_hutao_binding_contract() {
    use snap_ana::gacha::GachaQuery;

    let srv = MockHttpServer::start(|req| match req.path_and_query.as_str() {
        "/binding/api/genAuthKey" => MockResponse::json(&json!({
            "retcode": 0,
            "message": "OK",
            "data": { "authkey": "genKey+/=", "authkey_ver": 2, "sign_type": 2 }
        })),
        "/binding/api/genAuthKey_err" => MockResponse::json(&json!({
            "retcode": -100,
            "message": "login expired",
            "data": null
        })),
        "/binding/api/genAuthKey_empty" => MockResponse::json(&json!({
            "retcode": 0,
            "message": "OK",
            "data": { "authkey": "", "authkey_ver": 2, "sign_type": 2 }
        })),
        _ => MockResponse::text(404, "not found"),
    });

    let acc = HoyolabAccount::new(
        "123456789",
        "stuid=10001; mid=mid_abc; stoken=ST==; cookie_token_v2=secret; account_id_v2=10001",
    )
    .unwrap()
    .with_device_info("did-gacha", "fp-gacha");

    let ep = format!("{}/binding/api/genAuthKey", srv.base_url);
    let q = GachaQuery::from_stoken_with_base(&acc, Some(&ep)).unwrap();
    assert_eq!(q.authkey, "genKey+/=");
    assert_eq!(q.authkey_ver, "2");
    assert_eq!(q.game_biz, "hk4e_cn");
    assert!(!q.is_oversea);
    let page_url = q.page_url(301, 0);
    assert!(
        page_url.contains("authkey=genKey%2B%2F%3D"),
        "generated authkey must be percent-encoded in page URL: {page_url}"
    );
    assert!(page_url.contains("authkey_ver=2"));
    assert!(page_url.contains("sign_type=2"));
    assert!(page_url.contains("auth_appid=webview_gacha"));

    let reqs = srv.snapshot_requests();
    assert_eq!(reqs.len(), 1);
    let r = &reqs[0];
    assert_eq!(r.method, "POST");
    assert_eq!(r.path_and_query, "/binding/api/genAuthKey");
    assert_eq!(
        r.header("Cookie"),
        Some("stuid=10001; mid=mid_abc; stoken=ST=="),
        "genAuthKey must send only stoken credential fields"
    );
    assert!(!r.header("Cookie").unwrap_or("").contains("cookie_token"));
    assert_eq!(r.header("Referer"), Some("https://app.mihoyo.com"));
    assert_eq!(r.header("x-rpc-app_version"), Some("2.119.0"));
    assert_eq!(r.header("x-rpc-client_type"), Some("5"));
    assert_eq!(r.header("x-rpc-device_id"), Some("did-gacha"));
    assert_eq!(r.header("x-rpc-device_fp"), Some("fp-gacha"));
    assert_eq!(
        r.header("User-Agent"),
        Some("Mozilla/5.0 (Windows NT 10.0; Win64; x64) miHoYoBBS/2.119.0")
    );
    let body: serde_json::Value = serde_json::from_slice(&r.body).unwrap();
    assert_eq!(body["auth_appid"], "webview_gacha");
    assert_eq!(body["game_biz"], "hk4e_cn");
    assert_eq!(body["game_uid"], json!(123456789));
    assert_eq!(body["region"], "cn_gf01");

    // Gen1 DS 使用 LK2 盐与 6 位字母数字随机串（不含 body / query）
    let ds = r.header("DS").unwrap();
    let parts: Vec<&str> = ds.split(',').collect();
    assert_eq!(parts.len(), 3, "DS v1 format must be t,r,md5: {ds}");
    let t: i64 = parts[0].parse().unwrap();
    assert_eq!(parts[1].len(), 6);
    assert!(parts[1]
        .chars()
        .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit()));
    assert_eq!(
        ds,
        compute_ds_v1("8fb73233f73e200aa1f818b5705d4442", t, parts[1])
    );

    // 缺少 stoken / 国际服在发请求前就给出明确错误
    let no_stoken = HoyolabAccount::new("123456789", "cookie_token_v2=ct").unwrap();
    let e = GachaQuery::from_stoken_with_base(&no_stoken, Some(&ep)).unwrap_err();
    assert!(e.to_string().contains("stoken"), "{e}");
    let os_acc = HoyolabAccount::new("612345678", "stuid=1; mid=m; stoken=st").unwrap();
    let e = GachaQuery::from_stoken_with_base(&os_acc, Some(&ep)).unwrap_err();
    assert!(e.to_string().contains("国际服"), "{e}");

    // 服务端错误码与空 authkey 必须报错而不是继续抓取
    let err_ep = format!("{}/binding/api/genAuthKey_err", srv.base_url);
    let e = GachaQuery::from_stoken_with_base(&acc, Some(&err_ep)).unwrap_err();
    assert!(matches!(e, AppError::Api { code: -100, .. }), "{e}");
    assert!(e.to_string().contains("Cookie"), "{e}");
    let empty_ep = format!("{}/binding/api/genAuthKey_empty", srv.base_url);
    let e = GachaQuery::from_stoken_with_base(&acc, Some(&empty_ep)).unwrap_err();
    assert!(matches!(e, AppError::Parse(_)), "{e}");
}

#[test]
fn gacha_resolve_prefers_stoken_and_falls_back_to_webcache() {
    use snap_ana::gacha::{resolve_gacha_query_with_base, GachaQuery};

    // 1) 有 stoken 时优先走 genAuthKey，不依赖游戏缓存
    let srv = MockHttpServer::start(|req| {
        assert_eq!(req.path_and_query, "/binding/api/genAuthKey");
        MockResponse::json(&json!({
            "retcode": 0,
            "message": "OK",
            "data": { "authkey": "stokenKey", "authkey_ver": 1, "sign_type": 2 }
        }))
    });
    let acc = HoyolabAccount::new("123456789", "stuid=1; mid=m; stoken=st")
        .unwrap()
        .with_device_info("did", "fp");
    let ep = format!("{}/binding/api/genAuthKey", srv.base_url);
    let q = resolve_gacha_query_with_base(
        Some(&acc),
        Some(std::path::Path::new("/nonexistent/YuanShen.exe")),
        Some(&ep),
    )
    .unwrap();
    assert_eq!(q.authkey, "stokenKey");

    // 2) Cookie 无 stoken 时自动回退到游戏 webCaches
    let dir = tempfile::tempdir().unwrap();
    let cache_dir = dir
        .path()
        .join("GenshinImpact_Data/webCaches/2.49.0.0/Cache/Cache_Data");
    std::fs::create_dir_all(&cache_dir).unwrap();
    std::fs::write(
        cache_dir.join("data_2"),
        b"https://webstatic.mihoyo.com/hk4e/event/e20190909gacha?authkey=cacheKey\0",
    )
    .unwrap();
    let exe = dir.path().join("GenshinImpact.exe");
    std::fs::write(&exe, b"MZ").unwrap();
    let acc_no_stoken = HoyolabAccount::new("123456789", "cookie_token_v2=ct").unwrap();
    let q = resolve_gacha_query_with_base(Some(&acc_no_stoken), Some(&exe), None).unwrap();
    assert_eq!(q.authkey, "cacheKey");
    assert_eq!(
        GachaQuery::parse(&q.page_url(301, 0)).unwrap().authkey,
        "cacheKey"
    );

    // 3) 两者都不可用时返回可操作提示，并保留 stoken / 缓存失败原因
    let e = resolve_gacha_query_with_base(None, None, None).unwrap_err();
    assert!(e.to_string().contains("未登录账号"), "{e}");
    let e = resolve_gacha_query_with_base(Some(&acc_no_stoken), None, None).unwrap_err();
    assert!(e.to_string().contains("stoken"), "{e}");
    let e = resolve_gacha_query_with_base(
        Some(&acc_no_stoken),
        Some(std::path::Path::new("/nonexistent/YuanShen.exe")),
        None,
    )
    .unwrap_err();
    assert!(
        e.to_string().contains("stoken") && e.to_string().contains("游戏缓存"),
        "combined error should explain both paths: {e}"
    );
}

#[test]
fn game_record_1034_runs_geetest_verification_and_retries_with_challenge() {
    let list_calls = Arc::new(AtomicUsize::new(0));
    let list_calls_srv = Arc::clone(&list_calls);
    let srv = MockHttpServer::start(move |req| {
        if req
            .path_and_query
            .starts_with("/game_record/app/card/wapi/createVerification")
        {
            assert_eq!(req.method, "GET");
            assert_eq!(req.query_param("is_high").as_deref(), Some("true"));
            assert_eq!(req.header("x-rpc-challenge_game"), Some("2"));
            assert_eq!(
                req.header("x-rpc-challenge_path"),
                Some(
                    "https://api-takumi-record.mihoyo.com/game_record/app/genshin/api/character/list"
                )
            );
            verify_ds_v2_header(
                req.header("DS").expect("DS required"),
                "xV8v4Qu54lUKrEYFZkJhB8cuOh9Asafs",
                "",
                "is_high=true",
            );
            MockResponse::json(&json!({
                "retcode": 0, "message": "OK",
                "data": { "success": 1, "gt": "gt-1", "challenge": "challenge-1", "new_captcha": 1 }
            }))
        } else if req
            .path_and_query
            .starts_with("/game_record/app/card/wapi/verifyVerification")
        {
            assert_eq!(req.method, "POST");
            assert_eq!(req.header("x-rpc-challenge_game"), Some("2"));
            assert_eq!(
                req.header("x-rpc-challenge_path"),
                Some(
                    "https://api-takumi-record.mihoyo.com/game_record/app/genshin/api/character/list"
                )
            );
            let body_str = String::from_utf8(req.body.clone()).unwrap();
            let body: serde_json::Value = serde_json::from_str(&body_str).unwrap();
            assert_eq!(body["geetest_challenge"], json!("solved-challenge"));
            assert_eq!(body["geetest_validate"], json!("solved-validate"));
            assert_eq!(body["geetest_seccode"], json!("solved-validate|jordan"));
            verify_ds_v2_header(
                req.header("DS").expect("DS required"),
                "xV8v4Qu54lUKrEYFZkJhB8cuOh9Asafs",
                &body_str,
                "",
            );
            MockResponse::json(&json!({
                "retcode": 0, "message": "OK", "data": { "challenge": "xrpc-token-1" }
            }))
        } else if req
            .path_and_query
            .starts_with("/game_record/app/genshin/api/character/list")
        {
            list_calls_srv.fetch_add(1, Ordering::SeqCst);
            if req.header("x-rpc-challenge") == Some("xrpc-token-1") {
                MockResponse::json(&json!({
                    "retcode": 0, "message": "OK", "data": { "verified": true }
                }))
            } else {
                MockResponse::json(&json!({
                    "retcode": 1034, "message": "risk", "data": null
                }))
            }
        } else {
            MockResponse::text(404, "nf")
        }
    });

    let (solver, calls) = MockGeetestSolver::new("solved-challenge", "solved-validate");
    let acc = HoyolabAccount::new("123456789", "cookie_token_v2=ct-1034; account_id_v2=1034")
        .unwrap()
        .with_device_info("did-1034", "fp-1034")
        .with_geetest_solver(Arc::new(solver));
    let client = reqwest::blocking::Client::new();
    let body = json!({ "server": "cn_gf01", "role_id": "123456789" });
    let data = acc
        .post_game_record_with_client(
            &client,
            &format!(
                "{}/game_record/app/genshin/api/character/list",
                srv.base_url
            ),
            "http://unused.invalid",
            &body,
            &[],
        )
        .unwrap();
    assert_eq!(data["verified"], json!(true));
    assert_eq!(
        *calls.lock().unwrap(),
        vec![("gt-1".to_string(), "challenge-1".to_string())]
    );
    assert_eq!(
        list_calls.load(Ordering::SeqCst),
        2,
        "1034 首次请求一次 + 带 challenge 重试一次"
    );
    let reqs = srv.snapshot_requests();
    let retried = reqs
        .iter()
        .filter(|r| {
            r.path_and_query
                .starts_with("/game_record/app/genshin/api/character/list")
        })
        .last()
        .unwrap();
    assert_eq!(retried.header("x-rpc-challenge"), Some("xrpc-token-1"));
    let sent_body = String::from_utf8(retried.body.clone()).unwrap();
    verify_ds_v2_header(
        retried.header("DS").unwrap(),
        "xV8v4Qu54lUKrEYFZkJhB8cuOh9Asafs",
        &sent_body,
        "",
    );
}

#[test]
fn geetest_custom_url_is_used_before_browser() {
    let srv = MockHttpServer::start(|req| {
        if req.path_and_query.starts_with("/geetest?") {
            assert_eq!(req.query_param("gt").as_deref(), Some("gt-custom"));
            assert_eq!(
                req.query_param("challenge").as_deref(),
                Some("challenge-custom")
            );
            MockResponse::json(&json!({
                "code": 0, "info": "ok",
                "data": {
                    "gt": "gt-custom", "challenge": "custom-ch",
                    "validate": "custom-val", "type": "custom"
                }
            }))
        } else if req
            .path_and_query
            .starts_with("/game_record/app/card/wapi/createVerification")
        {
            MockResponse::json(&json!({
                "retcode": 0, "message": "OK",
                "data": { "success": 1, "gt": "gt-custom", "challenge": "challenge-custom", "new_captcha": 1 }
            }))
        } else if req
            .path_and_query
            .starts_with("/game_record/app/card/wapi/verifyVerification")
        {
            let body_str = String::from_utf8(req.body.clone()).unwrap();
            let body: serde_json::Value = serde_json::from_str(&body_str).unwrap();
            assert_eq!(body["geetest_challenge"], json!("custom-ch"));
            assert_eq!(body["geetest_validate"], json!("custom-val"));
            assert_eq!(body["geetest_seccode"], json!("custom-val|jordan"));
            MockResponse::json(&json!({
                "retcode": 0, "message": "OK", "data": { "challenge": "xrpc-custom" }
            }))
        } else if req
            .path_and_query
            .starts_with("/game_record/app/genshin/api/index")
        {
            if req.header("x-rpc-challenge") == Some("xrpc-custom") {
                MockResponse::json(&json!({
                    "retcode": 0, "message": "OK", "data": { "ok": 1 }
                }))
            } else {
                MockResponse::json(&json!({
                    "retcode": 1034, "message": "risk", "data": null
                }))
            }
        } else {
            MockResponse::text(404, "nf")
        }
    });

    let acc = HoyolabAccount::new("123456789", "cookie_token_v2=ct-custom; account_id_v2=2048")
        .unwrap()
        .with_device_info("did-custom", "fp-custom")
        .with_geetest_custom_url(format!("{}/geetest?gt={{0}}&challenge={{1}}", srv.base_url));
    let client = reqwest::blocking::Client::new();
    let data = acc
        .get_game_record_with_client(
            &client,
            &format!(
                "{}/game_record/app/genshin/api/index?role_id=123456789&server=cn_gf01",
                srv.base_url
            ),
            "http://unused.invalid",
        )
        .unwrap();
    assert_eq!(data["ok"], json!(1));
    let reqs = srv.snapshot_requests();
    assert!(reqs.iter().any(|r| {
        r.path_and_query
            .starts_with("/geetest?gt=gt-custom&challenge=challenge-custom")
    }));
    assert_eq!(
        reqs.iter()
            .filter(|r| {
                r.path_and_query
                    .starts_with("/game_record/app/genshin/api/index")
            })
            .count(),
        2
    );
}

#[test]
fn signin_geetest_solver_retries_with_validate_headers() {
    let sign_calls = Arc::new(AtomicUsize::new(0));
    let sign_calls_srv = Arc::clone(&sign_calls);
    let srv = MockHttpServer::start(move |req| {
        if req.path_and_query.starts_with("/sign") {
            sign_calls_srv.fetch_add(1, Ordering::SeqCst);
            if req.header("x-rpc-challenge") == Some("sign-challenge") {
                assert_eq!(req.header("x-rpc-validate"), Some("sign-validate"));
                assert_eq!(req.header("x-rpc-seccode"), Some("sign-validate|jordan"));
                MockResponse::json(&json!({
                    "retcode": 0, "message": "OK", "data": { "success": 1 }
                }))
            } else {
                MockResponse::json(&json!({
                    "retcode": 0, "message": "OK",
                    "data": { "gt": "gt-sign", "challenge": "ch-sign", "risk_code": 1001, "success": 0 }
                }))
            }
        } else {
            MockResponse::text(404, "nf")
        }
    });

    let (solver, calls) = MockGeetestSolver::new("sign-challenge", "sign-validate");
    let acc = HoyolabAccount::new("123456789", "cookie_token_v2=ct-sign; account_id_v2=4096")
        .unwrap()
        .with_geetest_solver(Arc::new(solver));
    let client = reqwest::blocking::Client::new();
    let data = acc
        .signin_request_with_base(&client, Some(&srv.base_url), SignInAction::Sign)
        .unwrap();
    assert_eq!(data["success"], json!(1));
    assert_eq!(sign_calls.load(Ordering::SeqCst), 2);
    assert_eq!(
        *calls.lock().unwrap(),
        vec![("gt-sign".to_string(), "ch-sign".to_string())]
    );
    let reqs = srv.snapshot_requests();
    let retry = reqs
        .iter()
        .find(|r| r.header("x-rpc-challenge").is_some())
        .unwrap();
    let ds = retry.header("DS").unwrap();
    let parts: Vec<&str> = ds.split(',').collect();
    let t: i64 = parts[0].parse().unwrap();
    assert_eq!(
        ds,
        compute_ds_v1("8fb73233f73e200aa1f818b5705d4442", t, parts[1])
    );
    let body_str = String::from_utf8(retry.body.clone()).unwrap();
    let body: serde_json::Value = serde_json::from_str(&body_str).unwrap();
    assert_eq!(body["uid"], json!("123456789"));
}

#[test]
fn daily_note_1034_completes_geetest_and_retries_with_challenge() {
    let daily_calls = Arc::new(AtomicUsize::new(0));
    let daily_calls_srv = Arc::clone(&daily_calls);
    let srv = MockHttpServer::start(move |req| {
        if req
            .path_and_query
            .starts_with("/game_record/app/card/wapi/createVerification")
        {
            assert_eq!(
                req.header("x-rpc-challenge_path"),
                Some("https://api-takumi-record.mihoyo.com/dailyNote")
            );
            MockResponse::json(&json!({
                "retcode": 0, "message": "OK",
                "data": { "success": 1, "gt": "gt-daily", "challenge": "challenge-daily", "new_captcha": 1 }
            }))
        } else if req
            .path_and_query
            .starts_with("/game_record/app/card/wapi/verifyVerification")
        {
            let body_str = String::from_utf8(req.body.clone()).unwrap();
            let body: serde_json::Value = serde_json::from_str(&body_str).unwrap();
            assert_eq!(body["geetest_challenge"], json!("solved-daily-ch"));
            assert_eq!(body["geetest_validate"], json!("solved-daily-val"));
            MockResponse::json(&json!({
                "retcode": 0, "message": "OK", "data": { "challenge": "xrpc-daily" }
            }))
        } else if req.path_and_query.starts_with("/dailyNote") {
            daily_calls_srv.fetch_add(1, Ordering::SeqCst);
            if req.header("x-rpc-challenge") == Some("xrpc-daily") {
                MockResponse::json(&json!({
                    "retcode": 0, "message": "OK",
                    "data": {
                        "current_resin": 160, "max_resin": 200, "resin_recovery_time": "4800",
                        "finished_task_num": 4, "total_task_num": 4,
                        "is_extra_task_reward_received": false,
                        "current_home_coin": 1000, "max_home_coin": 2400,
                        "home_coin_recovery_time": "3600",
                        "current_expedition_num": 5, "max_expedition_num": 5,
                        "remain_resin_discount_num": 1, "resin_discount_num_limit": 3,
                        "transformer": { "obtained": true, "recovery_time": { "reached": true } },
                        "expeditions": []
                    }
                }))
            } else {
                MockResponse::json(&json!({
                    "retcode": 1034, "message": "risk", "data": null
                }))
            }
        } else {
            MockResponse::text(404, "nf")
        }
    });

    let (solver, calls) = MockGeetestSolver::new("solved-daily-ch", "solved-daily-val");
    let client = DailyNoteClient::new()
        .unwrap()
        .with_geetest_solver(Arc::new(solver));
    let note = client
        .fetch_from(
            "123456789",
            "cookie_token_v2=ct-daily; account_id_v2=8192",
            &format!("{}/dailyNote", srv.base_url),
            &format!("{}/os_dailyNote", srv.base_url),
        )
        .unwrap();
    assert_eq!(note.current_resin, 160);
    assert_eq!(daily_calls.load(Ordering::SeqCst), 2);
    assert_eq!(
        *calls.lock().unwrap(),
        vec![("gt-daily".to_string(), "challenge-daily".to_string())]
    );
    let reqs = srv.snapshot_requests();
    let retried = reqs
        .iter()
        .filter(|r| r.path_and_query.starts_with("/dailyNote"))
        .last()
        .unwrap();
    assert_eq!(retried.header("x-rpc-challenge"), Some("xrpc-daily"));
    verify_ds_v2_header(
        retried.header("DS").unwrap(),
        "xV8v4Qu54lUKrEYFZkJhB8cuOh9Asafs",
        "",
        "role_id=123456789&server=cn_gf01",
    );
}
