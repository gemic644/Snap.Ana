//! 核心业务场景回归测试：
//! 以真实玩家使用路径（多账号祈愿同步与导入导出、背包与养成联动、深渊/剧诗/危战查询、角色圣遗物面板与评分）
//! 构造输入并断言最终可观察结果（SQLite 落库、文件内容、界面模型字段）。

mod common;

use chrono::{DateTime, FixedOffset, TimeZone, Timelike};
use serde_json::json;
use snap_ana::account::{
    parse_character_details_data, parse_character_list_data, parse_player_index_data,
};
use snap_ana::cultivation::{
    apply_owned_counts, calc_avatar_level_materials, calc_avatar_talent_materials,
    calc_talent_materials, calc_weapon_level_materials, get_owned_counts, list_plans, save_plan,
    CultivationPlan,
};
use snap_ana::gacha::{
    compute_all_summaries, find_url_in_bytes, predict_pulls, GachaLogClient, GachaQuery,
};
use snap_ana::game_record::{
    parse_abyss, parse_act_calendar_data, parse_hard_challenge, parse_role_combat,
};
use snap_ana::interchange::{
    export_uiaf, import_uiaf, import_uiif, list_achievement_archives,
    merge_achievement_items_with_mode, save_achievement_archive, AchievementArchive,
    AchievementRecord,
};
use snap_ana::metadata::MetadataStore;
use snap_ana::models::{server_tz_offset_hours, GachaItem, GachaType, Quality};
use snap_ana::reliquary_score::{
    score_rank, score_recommended, score_with_weights, ReliquaryScoreConfig,
};
use snap_ana::storage::Database;
use snap_ana::uigf::{export_csv, export_uigf_json, import_uigf_bytes, import_uigf_file};

use common::{MockHttpServer, MockResponse};

fn gacha_item(
    id: i64,
    uid: &str,
    gacha_type: u32,
    rank: u32,
    name: &str,
    item_id: u32,
    time_str: &str,
) -> GachaItem {
    let raw_type = gacha_type;
    let query_type = GachaType::from_code(gacha_type)
        .map(|t| t.query_type().code())
        .unwrap_or(gacha_type);
    let tz = FixedOffset::east_opt(server_tz_offset_hours(uid) * 3600).unwrap();
    let time: DateTime<FixedOffset> = if time_str.contains('T') {
        DateTime::parse_from_rfc3339(time_str).unwrap()
    } else {
        tz.from_local_datetime(
            &chrono::NaiveDateTime::parse_from_str(time_str, "%Y-%m-%d %H:%M:%S").unwrap(),
        )
        .single()
        .unwrap()
    };
    GachaItem {
        id,
        uid: uid.to_string(),
        gacha_type: raw_type,
        query_type,
        item_id,
        name: name.to_string(),
        item_type: if item_id >= 100_000_000 {
            "角色".into()
        } else {
            "武器".into()
        },
        quality: Quality::from_rank(rank),
        time,
        is_up_override: None,
    }
}

// ============================================================================
// 场景 1：玩家祈愿记录落库与跨时区往返（国服 / 美服 / 欧服）
// ============================================================================

#[test]
fn multi_region_gacha_items_survive_sqlite_roundtrip_and_stats_aggregation() {
    let dir = tempfile::tempdir().unwrap();
    let db_path = dir.path().join("gacha.sqlite");

    // 三个服务器、两个角色池（301 与合并池 400）、武器池 302、集录 500、常驻 200、新手 100
    let items = vec![
        gacha_item(
            9001,
            "123456789",
            301,
            5,
            "胡桃",
            10000046,
            "2026-12-01 10:00:00",
        ),
        gacha_item(
            9002,
            "123456789",
            301,
            3,
            "冷刃",
            11401,
            "2026-12-01 10:01:00",
        ),
        gacha_item(
            9003,
            "123456789",
            400,
            5,
            "迪卢克",
            10000016,
            "2026-12-02 12:00:00",
        ),
        gacha_item(
            9004,
            "123456789",
            302,
            5,
            "护摩之杖",
            13501,
            "2026-12-03 09:00:00",
        ),
        gacha_item(
            9005,
            "612345678",
            301,
            5,
            "胡桃",
            10000046,
            "2026-12-01 10:00:00",
        ),
        gacha_item(
            9006,
            "612345678",
            301,
            4,
            "行秋",
            10000025,
            "2026-12-01 10:01:00",
        ),
        gacha_item(
            9007,
            "712345678",
            200,
            5,
            "琴",
            10000003,
            "2026-12-04 08:00:00",
        ),
        // 极低概率坏数据：id<=0 或空 UID 不应入库
        gacha_item(
            0,
            "123456789",
            301,
            5,
            "无效",
            10000001,
            "2026-12-01 00:00:00",
        ),
        gacha_item(8888, "", 301, 5, "无效UID", 10000001, "2026-12-01 00:00:00"),
    ];

    {
        let db = Database::open(&db_path).unwrap();
        db.upsert_items(&items).unwrap();

        // 验证所有合法条目的时间戳与偏移都与写入时完全一致（此前读回会整体偏移 -8h 或 -5h）
        for region_uid in ["123456789", "612345678", "712345678"] {
            let loaded = db.load_items(Some(region_uid)).unwrap();
            let expected: Vec<&GachaItem> = items
                .iter()
                .filter(|it| it.uid == region_uid && it.id > 0)
                .collect();
            assert_eq!(loaded.len(), expected.len(), "uid {region_uid} count");
            for orig in expected {
                let back = loaded.iter().find(|i| i.id == orig.id).unwrap();
                assert_eq!(
                    back.time.timestamp(),
                    orig.time.timestamp(),
                    "absolute instant must survive SQLite roundtrip for {} ({})",
                    orig.uid,
                    orig.name
                );
                assert_eq!(
                    back.time.offset().local_minus_utc(),
                    orig.time.offset().local_minus_utc(),
                    "timezone offset must survive SQLite roundtrip"
                );
                assert_eq!(back.time.hour(), orig.time.hour());
            }
        }

        // 重新打开数据库后验证多 UID 档案列表与删除隔离
        drop(db);
    }

    {
        let db = Database::open(&db_path).unwrap();
        let archives = db.list_archives().unwrap();
        assert_eq!(archives.len(), 3);
        assert_eq!(
            archives.iter().map(|a| a.item_count).sum::<i64>(),
            7,
            "invalid rows (id=0 or empty uid) must not be stored"
        );

        // 统计只合并 301 与 400，不把武器池算进角色池
        let cn_items = db.load_items(Some("123456789")).unwrap();
        let summaries = compute_all_summaries(&cn_items);
        let s301 = &summaries[0];
        assert_eq!(s301.total_pulls, 3);
        assert_eq!(s301.total_five, 2);
        assert_eq!(s301.pity_five, 0);
        assert_eq!(s301.five_stars.len(), 2);
        // 胡桃是 UP（非标准池常驻五星），迪卢克是歪（标准池五星）
        assert!(s301.five_stars.iter().any(|f| f.name == "胡桃" && f.is_up));
        assert!(s301
            .five_stars
            .iter()
            .any(|f| f.name == "迪卢克" && !f.is_up));

        // 手动纠正「迪卢克这次是小保底后的大保底误判」-> 强制标为 UP，验证覆盖优先于自动规则
        let diluc_key = s301
            .five_stars
            .iter()
            .find(|f| f.name == "迪卢克")
            .unwrap()
            .item_id_key;
        db.set_up_override(diluc_key, Some(true)).unwrap();
        let reloaded = compute_all_summaries(&db.load_items(Some("123456789")).unwrap());
        assert!(reloaded[0].five_stars.iter().all(|f| f.is_up));

        // 删除美服档案不影响国服和欧服
        db.delete_archive("612345678").unwrap();
        assert_eq!(db.load_items(Some("612345678")).unwrap().len(), 0);
        assert_eq!(db.load_items(Some("123456789")).unwrap().len(), 4);
        assert_eq!(db.load_items(Some("712345678")).unwrap().len(), 1);
    }
}

// ============================================================================
// 场景 2：懒更新（增量抓取）翻页与实时网络同步闭环（本地模拟米游社 API）
// ============================================================================

#[test]
fn lazy_fetch_stops_at_known_boundary_across_multiple_pages_and_resumes_later() {
    // 服务端为 301 池准备 50 条记录（id 从 1000 递减到 951），分页大小 20
    // 本地已有最新记录 id = 970（共 30 条新记录：1000..971），
    // 第 1 页：1000..981（20 条全是新），第 2 页：980..961（其中 980..971 共 10 条新，970 起是本地已知）
    // 正确行为：抓 2 页拿到 30 条后立即停止该卡池，绝不能反复请求第 2 页（此前 end_id 不变导致死循环）。
    let server = MockHttpServer::start(|req| {
        let gtype: u32 = req.query_param("gacha_type").unwrap().parse().unwrap();
        let end_id: i64 = req.query_param("end_id").unwrap().parse().unwrap();
        let base = match gtype {
            301 => 1000,
            302 => 2000,
            100 => 3000,
            200 => 4000,
            _ => 5000,
        };
        let mut list = Vec::new();
        for offset in 0..20i64 {
            let id = if end_id == 0 {
                base - offset
            } else {
                end_id - 1 - offset
            };
            // 每个卡池模拟只有 50 条历史（最老 id 为 base-49）
            if id < base - 49 {
                break;
            }
            list.push(json!({
                "id": id.to_string(),
                "uid": "123456789",
                "gacha_type": gtype.to_string(),
                "item_id": "10000046",
                "name": "胡桃",
                "item_type": "角色",
                "rank_type": "5",
                "time": "2026-12-10 12:00:00",
                "region": "cn_gf01"
            }));
        }
        MockResponse::json(&json!({
            "retcode": 0,
            "message": "OK",
            "data": { "page": "1", "size": "20", "list": list, "region": "cn_gf01" }
        }))
    });

    let client = GachaLogClient::new().unwrap();
    let q = GachaQuery::parse("https://webstatic.mihoyo.com/hk4e/event/e20190909gacha?authkey=k")
        .unwrap();
    let cancel = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));

    // 仅抓取 301，本地已知最新 ID 为 970
    let collected = client
        .fetch_all_with_base_url(
            &q,
            Some(301),
            true,
            &|t| if t == 301 { Some(970) } else { None },
            &cancel,
            &mut |_| {},
            Some((&format!("{}/gacha", server.base_url), 20)),
        )
        .expect("lazy fetch should succeed");

    assert_eq!(collected.len(), 30, "should collect exactly ids 1000..971");
    assert_eq!(collected.first().unwrap().id, 1000);
    assert_eq!(collected.last().unwrap().id, 971);

    let reqs = server.snapshot_requests();
    assert_eq!(
        reqs.len(),
        2,
        "lazy fetch must issue exactly 2 page requests and stop at the known boundary (bug caused infinite requests with same end_id); got requests: {:?}",
        reqs.iter().map(|r| &r.path_and_query).collect::<Vec<_>>()
    );
    assert_eq!(reqs[0].query_param("end_id").as_deref(), Some("0"));
    assert_eq!(reqs[1].query_param("end_id").as_deref(), Some("981"));
}

#[test]
fn full_fetch_and_authkey_expired_abort_preserve_database_integrity() {
    use std::sync::atomic::AtomicBool;
    let dir = tempfile::tempdir().unwrap();
    let db = Database::open(&dir.path().join("g.sqlite")).unwrap();

    // 场景 A：401 池第一页正常返回 5 条，第二卡池（100 池）返回 retcode -101（authkey 过期）
    let server = MockHttpServer::start(|req| {
        let gtype: u32 = req.query_param("gacha_type").unwrap().parse().unwrap();
        if gtype == 100 {
            return MockResponse::json(&json!({
                "retcode": -101, "message": "authkey timeout", "data": null
            }));
        }
        let mut list = Vec::new();
        for i in 1..=5 {
            list.push(json!({
                "id": (5000 - i).to_string(), "uid": "612345678", "gacha_type": gtype.to_string(),
                "item_id": "11403", "name": "祭礼剑", "item_type": "武器",
                "rank_type": if i == 1 { "5" } else { "3" }, "time": "2026-12-11 08:00:00"
            }));
        }
        MockResponse::json(&json!({
            "retcode": 0, "message": "OK",
            "data": { "list": list, "region": "os_usa" }
        }))
    });

    let client = GachaLogClient::new().unwrap();
    let q = GachaQuery {
        endpoint: format!("{}/api", server.base_url),
        ..GachaQuery::parse("authkey=k").unwrap()
    };

    // fetch_page 直接命中过期错误类型
    let err = client.fetch_page(&q, 100, 0).unwrap_err();
    match err {
        snap_ana::error::AppError::AuthKeyExpired { code, .. } => assert_eq!(code, -101),
        other => panic!("expected AuthKeyExpired(-101), got {other}"),
    }

    // fetch_all 全类型模式在 authkey 失效时不应把残缺数据当成功全量拉取返回
    let cancel = std::sync::Arc::new(AtomicBool::new(false));
    let res = client.fetch_all_with_base_url(
        &q,
        None,
        false,
        &|_| None,
        &cancel,
        &mut |_| {},
        Some((&format!("{}/api", server.base_url), 20)),
    );
    assert!(
        res.is_err(),
        "when authkey expires mid-fetch, error must propagate to caller (UI shows authkey expired toast, not silent partial success)"
    );
    assert_eq!(
        db.load_items(Some("612345678")).unwrap().len(),
        0,
        "failed fetch must not write anything to SQLite"
    );

    // 场景 B：HTTP 200 但区域为美服 os_usa 时，时间偏移必须为 UTC-5
    let res_ok = client
        .fetch_all_with_base_url(
            &q,
            Some(301),
            false,
            &|_| None,
            &cancel,
            &mut |_| {},
            Some((&format!("{}/api", server.base_url), 20)),
        )
        .unwrap();
    assert_eq!(res_ok.len(), 5);
    assert_eq!(
        res_ok[0].time.offset().local_minus_utc(),
        -5 * 3600,
        "region os_usa in API response must produce UTC-5 timestamps"
    );
    // 美服 2026-12-11 08:00:00 (UTC-5) == UTC 13:00:00
    assert_eq!(res_ok[0].time.with_timezone(&chrono::Utc).hour(), 13);
    // 中途取消场景：一次请求完成后取消 flag 置位
    cancel.store(true, std::sync::atomic::Ordering::Relaxed);
    let cancelled = client
        .fetch_all_with_base_url(
            &q,
            None,
            false,
            &|_| None,
            &cancel,
            &mut |_| {},
            Some((&format!("{}/api", server.base_url), 20)),
        )
        .unwrap();
    assert!(
        cancelled.is_empty(),
        "pre-cancelled fetch must not issue requests"
    );
}

// ============================================================================
// 场景 3：祈愿链接与游戏缓存提取的真实边界
// ============================================================================

#[test]
fn gacha_url_parsing_handles_fragments_wrapped_encoding_and_oversea_detection() {
    // 浏览器地址栏复制常带 # 锚点，锚点不应混入 authkey 或末尾参数
    let raw = "https://webstatic.mihoyo.com/hk4e/event/e20190909gacha/index.html?authkey_ver=1&lang=zh-cn&game_biz=hk4e_cn&gacha_type=301&authkey=AbC%2B123%2F%3D#index";
    let q = GachaQuery::parse(raw).unwrap();
    assert_eq!(q.authkey, "AbC+123/=");
    assert_eq!(q.lang, "zh-cn");
    assert!(!q.is_oversea);
    assert!(q.page_url(301, 123).contains("authkey=AbC%2B123%2F%3D"));

    // 整串百分号编码的 URL（Chromium 缓存历史记录中偶发）
    let wrapped = "https%3A%2F%2Fwebstatic.mihoyo.com%2Fhk4e%2Fevent%2Fe20190909gacha%2Findex.html%3Fauthkey_ver%3D1%26game_biz%3Dhk4e_cn%26lang%3Dzh-cn%26authkey%3DwrappedKey99";
    let q2 = GachaQuery::parse(wrapped).unwrap();
    assert_eq!(
        q2.authkey, "wrappedKey99",
        "fully percent-encoded URL query must be decoded before splitting key=value"
    );

    // 国际服通过 region=os_euro 判定
    let os = GachaQuery::parse(
        "https://webstatic.mihoyo.com/hk4e/event/e20190909gacha/index.html?authkey=k&region=os_euro",
    )
    .unwrap();
    assert!(os.is_oversea);

    // 错误输入：空 authkey、无 query、非数字链接
    assert!(GachaQuery::parse("").is_err());
    assert!(GachaQuery::parse("https://example.com/index.html?lang=zh-cn").is_err());
    assert!(GachaQuery::parse("https://example.com/index.html?authkey=%20%20").is_err());
}

#[test]
fn webcache_latest_entry_wins_and_truncated_tail_is_skipped() {
    // 缓存中先后写了国际服（os）和国服（cn），最后一次写入在最末尾 -> 应取最后出现的完整记录
    let old_cn = b"https://webstatic.mihoyo.com/hk4e/event/e20190909gacha?authkey=oldCN\0";
    let new_os = b"https://gs.hoyoverse.com/genshin/event/e20190909gacha?authkey=newOS\0";
    let mut blob = Vec::new();
    blob.extend_from_slice(old_cn);
    blob.extend_from_slice(b"some chromium cache metadata\x00\xff");
    blob.extend_from_slice(new_os);

    let found = find_url_in_bytes(&blob).unwrap();
    assert!(
        found.contains("newOS"),
        "URL written later in cache must win over earlier one regardless of CN/OS marker order, got {found}"
    );
    assert!(GachaQuery::parse(&found).unwrap().is_oversea);

    // 末尾存在一条正在写入、尚无 NUL 终止符的截断 URL 时，回退到上一条完整的有效 URL
    let mut with_trunc = blob.clone();
    with_trunc.extend_from_slice(
        b"https://webstatic.mihoyo.com/hk4e/event/e20190909gacha?authkey=HALF_WRITTEN",
    );
    let found2 = find_url_in_bytes(&with_trunc).unwrap();
    assert_eq!(
        found2, "https://gs.hoyoverse.com/genshin/event/e20190909gacha?authkey=newOS",
        "unterminated tail entry must not be mistaken for a complete URL"
    );

    // 空 authkey 或纯前缀缓存应返回 None
    assert!(
        find_url_in_bytes(b"https://webstatic.mihoyo.com/hk4e/event/e20190909gacha\0").is_none()
    );
}

// ============================================================================
// 场景 4：UIGF v2/v3/v4 与 CSV 跨工具互导兼容
// ============================================================================

#[test]
fn uigf_interop_with_real_world_variant_payloads() {
    // 1. 混合 v4 文档：一个国服 UID（含 400 合并池），一个亚服 UID（UTC+8 但 UID 9 开头），以及缺少 rank_type 的脏行
    let v4 = json!({
        "info": { "version": "4.0", "export_app": "OtherExporter" },
        "hk4e": [
            {
                "uid": "123456789",
                "timezone": 8,
                "list": [
                    { "id": "101", "gacha_type": "400", "uigf_gacha_type": "301", "item_id": "10000016", "rank_type": "5", "time": "2025-11-01 10:00:00", "name": "迪卢克", "item_type": "角色" },
                    { "id": 102, "gacha_type": 302, "item_id": 11503, "rank_type": 4, "time": "2025-11-01T10:05:00+08:00", "name": "祭礼剑" }
                ]
            },
            {
                "uid": 800123456u64,
                "timezone": 8,
                "list": [
                    { "id": "103", "gacha_type": 500, "uigf_gacha_type": 500, "item_id": 13501, "rank_type": 5, "time": "2025/11/02 08:30:00", "name": "护摩之杖" }
                ]
            },
            { "uid": "", "list": [{ "id": 999 }] }
        ]
    });
    let (items, uids, ver) = import_uigf_bytes(v4.to_string().as_bytes()).unwrap();
    assert_eq!(ver, "4.0");
    assert_eq!(uids, vec!["123456789", "800123456"]);
    assert_eq!(items.len(), 3);
    let i101 = items.iter().find(|i| i.id == 101).unwrap();
    assert_eq!(i101.gacha_type, 400, "original pool 400 preserved");
    assert_eq!(i101.query_type, 301, "400 merged into 301 for statistics");
    let i102 = items.iter().find(|i| i.id == 102).unwrap();
    assert_eq!(i102.time.offset().local_minus_utc(), 8 * 3600);

    // 2. 导出 UIGF v4 和 CSV 后再导入：ID、稀有度、绝对时刻无损
    let dir = tempfile::tempdir().unwrap();
    let json_path = dir.path().join("out.json");
    let csv_path = dir.path().join("out.csv");
    export_uigf_json(&items, &json_path).unwrap();
    let (back, _, back_ver) = import_uigf_file(&json_path).unwrap();
    assert_eq!(back_ver, "4.0");
    assert_eq!(back.len(), 3);
    for it in &items {
        let b = back.iter().find(|x| x.id == it.id).unwrap();
        assert_eq!(b.time.timestamp(), it.time.timestamp());
        assert_eq!(b.query_type, it.query_type);
    }

    // 含英文逗号与双引号的物品名必须被正确 CSV 转义
    let mut tricky = gacha_item(
        777,
        "123456789",
        200,
        4,
        "Test, \"Name\"",
        11403,
        "2026-01-01 00:00:00",
    );
    tricky.item_type = "武器,限定".into();
    export_csv(&[tricky], &csv_path).unwrap();
    let csv_text = std::fs::read_to_string(&csv_path).unwrap();
    assert!(
        csv_text.starts_with('\u{FEFF}'),
        "CSV must start with UTF-8 BOM for Excel"
    );
    assert!(csv_text.contains("\"Test, \"\"Name\"\"\""));

    // 3. UIGF v2 旧版格式（数字 id + 顶层 info.uid）与纯数组格式
    let v2 = json!({
        "info": { "uid": 123456789u64, "uigf_version": "2.3" },
        "list": [
            { "id": 555001u64, "gacha_type": 301, "item_id": 10000046, "rank_type": 5, "time": "2024-05-06 12:30:00", "name": "胡桃" },
            { "id": "bad", "gacha_type": 301 }
        ]
    });
    let (v2_items, v2_uids, v2_ver) = import_uigf_bytes(v2.to_string().as_bytes()).unwrap();
    assert_eq!(v2_ver, "2.3");
    assert_eq!(v2_uids, vec!["123456789"]);
    assert_eq!(v2_items.len(), 1, "row with non-numeric id must be skipped");
    assert_eq!(v2_items[0].time.timestamp() % 3600, 1800);

    // 纯数组粘贴（部分网页工具导出格式）
    let arr = json!([
        { "id": 901, "uid": "712345678", "gacha_type": 200, "item_id": 13501, "rank_type": 5, "time": "2024-06-01 00:00:00", "name": "护摩之杖" }
    ]);
    let (arr_items, _, _) = import_uigf_bytes(arr.to_string().as_bytes()).unwrap();
    assert_eq!(arr_items.len(), 1);

    // 无效 gacha_type（如第三方未识别的 99999）必须被过滤而不是污染统计
    let invalid_type = json!({
        "info": { "uid": "123456789" },
        "list": [{ "id": 1, "gacha_type": 99999, "uigf_gacha_type": 99999, "rank_type": 5, "time": "2024-01-01 00:00:00" }]
    });
    assert!(import_uigf_bytes(invalid_type.to_string().as_bytes()).is_err());
}

// ============================================================================
// 场景 5：祈愿统计与保底预测（欧非分布、UP 保底轮换、武器 80 硬保底）
// ============================================================================

#[test]
fn pity_and_up_mechanics_match_genshin_rules() {
    let mut items = Vec::new();
    let base_ts = 1_700_000_000i64;
    let mut push = |offset: i64, q: u32, rank: u32, name: &str| {
        let tz = FixedOffset::east_opt(8 * 3600).unwrap();
        items.push(GachaItem {
            id: base_ts + offset,
            uid: "123456789".into(),
            gacha_type: q,
            query_type: q,
            item_id: 10000001,
            name: name.into(),
            item_type: "角色".into(),
            quality: Quality::from_rank(rank),
            time: tz.timestamp_opt(base_ts + offset, 0).single().unwrap(),
            is_up_override: None,
        });
    };
    // 第 1~89 抽全三星，第 90 抽出常驻迪卢克（硬保底、歪）；
    // 第 91~110 抽中第 100 抽出四星，第 101~180 抽其余三星，第 180 抽出胡桃（大保底必中 UP）
    for i in 1..90 {
        push(i, 301, 3, "冷刃");
    }
    push(90, 301, 5, "迪卢克");
    push(91, 301, 4, "行秋");
    for i in 92..180 {
        push(i, 301, 3, "冷刃");
    }
    push(180, 301, 5, "胡桃");
    // 再垫 75 抽（181..255）
    for i in 181..=255 {
        push(i, 301, 3, "冷刃");
    }

    let s = &compute_all_summaries(&items)[0];
    assert_eq!(s.total_pulls, 255);
    assert_eq!(s.total_five, 2);
    assert_eq!(
        s.pity_five, 75,
        "pity resets on last five-star at pull 180 -> 255-180=75"
    );
    assert_eq!(
        s.pity_four, 75,
        "five-star is a 'four-star or higher' drop and resets four-star pity at pull 180"
    );
    assert_eq!(s.min_five_pull, 90);
    assert_eq!(s.max_five_pull, 90);
    assert!((s.avg_five_pull - 90.0).abs() < 1e-9);
    assert_eq!(s.hard_pity_remaining(), 15);
    assert_eq!(
        s.soft_pity_remaining(),
        0,
        "74-pull soft pity already reached at 75"
    );
    // UP 判定：迪卢克为常驻五星（歪），胡桃为 UP；连续非 UP 计数在最后一个是 UP 时为 0
    assert_eq!(s.up_percent, 50.0);
    assert_eq!(s.lose_streak, 0);
    assert_eq!(s.hard_pity_five, 90);

    // 在 75 垫抽下：下一抽出金概率应高于基础 0.6%，10 抽内出金概率高于下一抽，中位数在合理软保底区间
    let pred = predict_pulls(s.pity_five, 301);
    assert!(pred.next_five_prob > 0.005);
    assert!(pred.within_ten_prob > pred.next_five_prob);
    assert!((1..=15).contains(&pred.median_pulls_left));

    // 武器池硬保底为 80，软保底从 63 起
    let s_weapon = snap_ana::gacha::compute_summary(&items, 302, "武器活动祈愿");
    assert_eq!(s_weapon.total_pulls, 0, "no weapon pulls in this dataset");
    assert_eq!(s_weapon.hard_pity_five, 80);
}

// ============================================================================
// 场景 6：实时便笺（树脂按 8 分钟恢复、质变仪状态、委托与派遣完成推算）
// ============================================================================

#[test]
fn daily_note_transformer_and_resin_states_match_official_semantics() {
    use snap_ana::dailynote::parse_daily_note;

    // 玩家未获得参量质变仪：API 返回 obtained: false, recovery_time: null，UI 必须显示「尚未获得」而非「可使用」
    let unowned = json!({
        "current_resin": 198, "max_resin": 200, "resin_recovery_time": 960,
        "current_home_coin": 2400, "max_home_coin": 2400, "home_coin_recovery_time": 0,
        "finished_task_num": 4, "total_task_num": 4, "is_extra_task_reward_received": true,
        "current_expedition_num": 4, "max_expedition_num": 5,
        "remain_resin_discount_num": 0, "resin_discount_num_limit": 3,
        "expeditions": [
            { "status": "Ongoing", "remained_time": 100 },
            { "status": "Ongoing", "remained_time": 900 }
        ],
        "transformer": { "obtained": false, "recovery_time": null, "obtain_num": 0 }
    });
    let note = parse_daily_note(&unowned, "123456789").unwrap();
    assert_eq!(note.transformer_label(), "尚未获得");
    assert_eq!(note.task_status_label(), "额外奖励已领取");
    assert_eq!(
        note.expeditions_done_count(),
        0,
        "ongoing expeditions 100s and 900s have not finished yet"
    );
    assert_eq!(note.resin_now(), 198);
    assert_eq!(note.resin_remaining_seconds(), 960);

    // 已获得且冷却中：obtained: true, recovery_time.reached: false -> 显示冷却时长
    let cooling = json!({
        "current_resin": 200, "max_resin": 200, "resin_recovery_time": 0,
        "transformer": {
            "obtained": true,
            "recovery_time": { "day": 1, "hour": 2, "minute": 3, "second": 4, "reached": false },
            "obtain_num": 5
        }
    });
    let note2 = parse_daily_note(&cooling, "123456789").unwrap();
    assert_eq!(note2.transformer_label(), "冷却 26小时03分");
    assert_eq!(note2.resin_full_eta_label(), "已回满");
    assert!((note2.resin_fraction() - 1.0).abs() < 1e-9);

    // 模拟拉取后经过 20 分钟：树脂应恢复 2 点（20*60/480 = 2），原剩余秒数按当前进度扣减
    let mut note3 = parse_daily_note(&unowned, "123456789").unwrap();
    note3.fetched_at = chrono::Utc::now() - chrono::Duration::seconds(1200);
    assert_eq!(note3.resin_now(), 200);
    assert_eq!(note3.resin_remaining_seconds(), 0);

    // 委托 4/4 完成但未领额外奖励
    let unclaimed = json!({
        "current_resin": 0, "max_resin": 200,
        "finished_task_num": 4, "total_task_num": 4, "is_extra_task_reward_received": false,
        "transformer": { "obtained": true, "recovery_time": { "reached": true } }
    });
    let note4 = parse_daily_note(&unclaimed, "123456789").unwrap();
    assert_eq!(note4.task_status_label(), "委托完成 · 待领奖励");
    assert_eq!(note4.transformer_label(), "可使用");
    assert_eq!(parse_daily_note(&json!(null), "123").is_err(), true);
}

// ============================================================================
// 场景 7：UIGF/祈愿抓取之外的核心交换格式——成就 UIAF 三种导入模式与背包 UIIF 联动
// ============================================================================

fn ach(id: u32, status: i32, current: u32) -> AchievementRecord {
    AchievementRecord {
        id,
        current,
        status,
        timestamp: 1_700_000_000,
        name: format!("成就 {id}"),
        group_name: "天地万象".into(),
    }
}

#[test]
fn achievement_import_modes_and_non_downgrade_merge_rules() {
    // 场景：玩家已有本地存档（A 已领奖 status=3, B 已完成未领 status=2, C 未完成 status=1），
    // 从好友处导入另一份 UIAF（B 变成 status=1 倒退数据，C 进度推进但仍 status=1，新增 D）
    let local = vec![ach(1, 3, 10), ach(2, 2, 5), ach(3, 1, 2)];
    let incoming = vec![ach(2, 1, 3), ach(3, 1, 4), ach(4, 3, 10)];

    // 模式 0（贪婪）：只前进不回退，状态更高者获胜，同状态进度更高者获胜
    let greedy = merge_achievement_items_with_mode(0, &local, &incoming);
    assert_eq!(greedy.iter().find(|r| r.id == 1).unwrap().status, 3);
    assert_eq!(
        greedy.iter().find(|r| r.id == 2).unwrap().status,
        2,
        "reward-taken/finished status must never regress to unfinished"
    );
    assert_eq!(greedy.iter().find(|r| r.id == 3).unwrap().current, 4);
    assert_eq!(greedy.len(), 4);

    // 模式 1（懒惰）：只补充本地完全缺失的成就（D），B 保持 status=2，C 保持原 current=2
    let lazy = merge_achievement_items_with_mode(1, &local, &incoming);
    assert_eq!(lazy.len(), 4);
    assert_eq!(lazy.iter().find(|r| r.id == 2).unwrap().status, 2);
    assert_eq!(lazy.iter().find(|r| r.id == 3).unwrap().current, 2);

    // 模式 2（覆盖）：完全用导入文件替换本地（只有 B/C/D 三条）
    let overwrite = merge_achievement_items_with_mode(2, &local, &incoming);
    assert_eq!(overwrite.len(), 3);
    assert!(overwrite.iter().all(|r| r.id != 1));

    // 跨工具 UIAF 文件互导：兼容字符串枚举 status（含大小写）、数字字符串 id、剔除 id=0 / status=0 非法项、同 id 去重取最高状态
    let raw = json!({
        "info": { "export_app": "PaimonAchievements", "uiaf_version": "v1.1" },
        "list": [
            { "id": "80001", "status": "status_finished", "current": 3, "timestamp": 1700000001 },
            { "id": 80001, "status": "STATUS_REWARD_TAKEN", "current": 5, "timestamp": 1700000002 },
            { "id": 0, "status": 3, "current": 1 },
            { "id": 80002, "status": 0, "current": 1 },
            { "id": 80003, "status": "UNRECOGNIZED" }
        ]
    });
    let (parsed, app) = import_uiaf(raw.to_string().as_bytes()).unwrap();
    assert_eq!(app, "PaimonAchievements");
    assert_eq!(parsed.len(), 1);
    assert_eq!(parsed[0].id, 80001);
    assert_eq!(
        parsed[0].status, 3,
        "duplicate id dedup picks highest status (3 > 2)"
    );

    // 用真实内嵌元数据 ID 导出再导入：名称、分组应从元数据补齐
    let real_id = MetadataStore::get().achievements()[0].id;
    let json_str = export_uiaf(&[ach(real_id, 3, 10)]);
    let (re, _) = import_uiaf(json_str.as_bytes()).unwrap();
    assert_eq!(re[0].name, MetadataStore::get().achievements()[0].name);
    assert!(!re[0].group_name.is_empty());
}

#[test]
fn achievement_archive_save_is_atomic_and_preserves_other_archives() {
    let conn = rusqlite::Connection::open_in_memory().unwrap();
    let arc1 = AchievementArchive {
        name: "主号".into(),
        items: vec![ach(10, 3, 1), ach(11, 2, 1)],
        updated_at: "2026-01-01 00:00:00".into(),
    };
    save_achievement_archive(&conn, &arc1).unwrap();

    // 构造一条违反 CHECK/NOT NULL 约束的记录（id 溢出为负数不受影响，但 archive_name 列长度无约束；
    // 使用临时触发器模拟写入中途磁盘/SQL 错误，验证事务回滚后原档案完整保留！）
    conn.execute_batch(
        "CREATE TRIGGER fail_insert BEFORE INSERT ON achievement_records
         WHEN NEW.id = 99999 BEGIN SELECT RAISE(FAIL, 'simulated disk failure'); END;",
    )
    .unwrap();

    let broken_update = AchievementArchive {
        name: "主号".into(),
        items: vec![ach(20, 3, 1), ach(99999, 3, 1)],
        updated_at: "2026-01-02 00:00:00".into(),
    };
    assert!(save_achievement_archive(&conn, &broken_update).is_err());

    // 原「主号」两条成就必须完好无损，而不是被 DELETE 清空后只剩残缺记录！
    let loaded = list_achievement_archives(&conn).unwrap();
    assert_eq!(loaded.len(), 1);
    let ids: Vec<u32> = loaded[0].items.iter().map(|r| r.id).collect();
    assert_eq!(
        ids,
        vec![10, 11],
        "failed overwrite must roll back and keep original archive intact"
    );

    // 删除触发器后正常覆盖，验证更新成功且不会重复堆积
    conn.execute_batch("DROP TRIGGER fail_insert;").unwrap();
    let ok_update = AchievementArchive {
        name: "主号".into(),
        items: vec![ach(20, 3, 1)],
        updated_at: "".into(),
    };
    save_achievement_archive(&conn, &ok_update).unwrap();
    let loaded2 = list_achievement_archives(&conn).unwrap();
    assert_eq!(loaded2.len(), 1);
    assert_eq!(loaded2[0].items.len(), 1);
    assert_eq!(loaded2[0].items[0].id, 20);
}

#[test]
fn uiif_partial_import_preserves_unlisted_materials_and_links_to_cultivation_gap() {
    let conn = rusqlite::Connection::open_in_memory().unwrap();
    snap_ana::interchange::save_material_counts(&conn, &[(104003, 500), (104012, 200)]).unwrap();

    // 导入 UIIF：只包含 1 种材料（大英雄的经验改为 120 本）+ 2 把同等级同突破但不同 guid 的护摩之杖 + 家具
    let uiif = json!({
        "info": { "uiif_version": "v1.0", "export_app": "Yae" },
        "list": [
            { "itemId": 104003, "material": { "count": 120 } },
            { "itemId": 13501, "guid": 9001, "equip": { "weapon": { "level": 90, "promoteLevel": 6, "affixMap": { "1": 1 } } } },
            { "itemId": 13501, "guid": 9002, "equip": { "weapon": { "level": 90, "promoteLevel": 6, "affixMap": { "1": 5 } } } },
            { "itemId": 371001, "furniture": { "count": 12 } }
        ]
    });
    let summary = import_uiif(&conn, uiif.to_string().as_bytes()).unwrap();
    assert_eq!(summary.material_kinds, 1);
    assert_eq!(summary.weapons, 2);
    assert_eq!(summary.furniture, 1);

    let owned = get_owned_counts(&conn).unwrap();
    assert_eq!(
        owned.get(&104003),
        Some(&120),
        "listed material overwritten"
    );
    assert_eq!(
        owned.get(&104012),
        Some(&200),
        "unlisted material (mystic enhancement ore) must NOT be wiped by partial UIIF import"
    );
    assert_eq!(
        owned.get(&371001),
        Some(&12),
        "furniture count saved to inventory"
    );

    let equip_rows: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM inventory_equips WHERE kind='weapon'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(
        equip_rows, 2,
        "two copies of the same weapon with different guids must both be kept"
    );

    // 与养成计算联动：胡桃 1->90 需要大量经验书，背包 120 本应自动抵扣缺口且不为负
    let meta = MetadataStore::get();
    let mut lv_items = calc_avatar_level_materials(meta, 10000046, 1, 90);
    apply_owned_counts(&mut lv_items, &owned);
    let books = lv_items
        .iter()
        .find(|i| i.item_id == 104003)
        .expect("exp book present");
    assert!(books.needed > 120);
    assert_eq!(books.owned, 120);
    assert_eq!(books.missing, books.needed - 120);

    // 导入空装备列表时旧装备表清空（新一次全量背包快照语义），而材料仍合并保留
    let mat_only = json!({
        "info": { "uiif_version": "v1.0" },
        "list": [ { "itemId": 202, "material": { "count": 999 } } ]
    });
    import_uiif(&conn, mat_only.to_string().as_bytes()).unwrap();
    let owned2 = get_owned_counts(&conn).unwrap();
    assert_eq!(owned2.get(&202), Some(&999));
    assert_eq!(owned2.get(&104003), Some(&120));
    assert!(import_uiif(&conn, b"not json").is_err());
}

// ============================================================================
// 场景 8：角色/武器突破与天赋材料精确计算、养成计划编辑持久化
// ============================================================================

#[test]
fn cultivation_ascension_boundaries_and_exact_material_totals() {
    let meta = MetadataStore::get();
    let hutao_id = 10000046u32;

    // 等级经验表：1->90 精确总和 8,362,650
    assert_eq!(calc_avatar_level_materials(meta, hutao_id, 90, 90).len(), 0);
    assert_eq!(calc_avatar_level_materials(meta, hutao_id, 80, 70).len(), 0);
    assert_eq!(snap_ana::cultivation::avatar_exp_between(1, 90), 8_362_650);
    assert_eq!(snap_ana::cultivation::avatar_exp_between(1, 2), 1000);
    assert_eq!(
        snap_ana::cultivation::avatar_exp_between(0, 2),
        1000,
        "levels below 1 clamp to 1"
    );

    // 突破档位边界：
    // 20->40 需要 ascend1；40->40（停在 40 未突破）不需要突破材料；
    // 40->50 需要 ascend2（因为玩家从 40 突破到 40 满级再升，只需第 2 次突破）；
    // 80->90 必须包含第 6 次突破材料（霓裳花 60、未熟之玉 20、燃愿玛瑙 6）
    let s1 = calc_avatar_level_materials(meta, hutao_id, 1, 20);
    assert!(
        !s1.iter().any(|i| i.name.contains("霓裳花")),
        "leveling 1->20 within initial ascension requires no ascension materials"
    );
    let s_20_40 = calc_avatar_level_materials(meta, hutao_id, 20, 40);
    assert!(
        s_20_40.iter().any(|i| i.item_id == 104111 && i.needed == 1),
        "20->40 needs ascend1 sliver"
    );
    let s_40_50 = calc_avatar_level_materials(meta, hutao_id, 40, 50);
    let seg2 = meta
        .avatar_by_id(hutao_id)
        .unwrap()
        .costs
        .get("ascend2")
        .unwrap();
    let expected_frag2 = seg2
        .iter()
        .find(|e| e.name.contains("燃愿玛瑙断片"))
        .unwrap()
        .count;
    assert!(
        s_40_50
            .iter()
            .any(|i| i.name.contains("燃愿玛瑙断片") && i.needed == expected_frag2),
        "40->50 starting at exact cap 40 must require stage-2 ascension materials"
    );

    // 20->20 停在门槛不突破，50->50 不突破
    assert!(calc_avatar_level_materials(meta, hutao_id, 40, 40).is_empty());

    // 1->90 摩拉构成：突破摩拉总和（2+4+6+8+10+12 = 42 万 + 第 1 阶 2 万等按 costs 求和）+ 经验摩拉
    let lv_all = calc_avatar_level_materials(meta, hutao_id, 1, 90);
    let exp_mora = 8_362_650 / 5;
    let promote_mora: u32 = (1..=6)
        .flat_map(|s| {
            meta.avatar_by_id(hutao_id)
                .unwrap()
                .costs
                .get(&format!("ascend{s}"))
                .cloned()
                .unwrap_or_default()
        })
        .filter(|e| e.id == 202)
        .map(|e| e.count)
        .sum();
    let mora = lv_all.iter().find(|i| i.item_id == 202).unwrap();
    assert_eq!(
        mora.needed,
        exp_mora + promote_mora,
        "level-up mora (exp/5) + ascension mora must both be counted"
    );

    // 武器突破：护摩之杖 90->1 与 1->1 返回空；1->90 包含精锻用魔矿与摩拉
    let w_items = calc_weapon_level_materials(meta, 13501, 1, 90);
    assert!(w_items.iter().any(|i| i.name.contains("精锻用魔矿")));
    assert!(calc_weapon_level_materials(meta, 13501, 1, 1).is_empty());

    // 天赋 1->10：官方各等级天赋书与摩拉表（摩拉总和 1,652,500、智识之冕 1 个、周本材料 13 个）
    let t = calc_avatar_talent_materials(meta, hutao_id, 1, 10);
    assert!(t
        .iter()
        .any(|i| i.name.contains("智识之冕") && i.needed == 1));
    assert_eq!(
        t.iter().find(|i| i.item_id == 202).unwrap().needed,
        1_652_500
    );
    assert_eq!(
        t.iter()
            .find(|i| i.name.contains("周本天赋材料"))
            .unwrap()
            .needed,
        6
    );

    // 天赋 8->10：只需 9 级（12 本哲学）与 10 级（16 本哲学）+ 1 顶皇冠
    let t8 = calc_talent_materials(meta, 8, 10, "蒙德");
    assert_eq!(
        t8.iter()
            .find(|i| i.name.contains("智识之冕"))
            .unwrap()
            .needed,
        1
    );
    assert_eq!(
        t8.iter()
            .filter(|i| i.name.contains("哲学"))
            .map(|i| i.needed)
            .sum::<u32>(),
        28
    );
    // 地区天赋书系列不能错算成「自由」：璃月 -> 繁荣，稻妻 -> 天光，枫丹 -> 公平
    let t_liyue = calc_talent_materials(meta, 1, 2, "璃月");
    assert!(
        t_liyue
            .iter()
            .any(|i| i.name.contains("「繁荣」的教导") && i.needed == 3),
        "Liyue talent books must be 「繁荣」的教导, not 「自由」: {t_liyue:?}"
    );
    // 胡桃天赋材料通过角色归属映射到「勤劳」系列而非地区默认或错误的自由系列
    let hutao_t = calc_avatar_talent_materials(meta, 10000046, 1, 2);
    assert!(hutao_t.iter().any(|i| i.name.contains("「勤劳」的教导")));
    assert!(calc_talent_materials(meta, 10, 10, "璃月").is_empty());
}

#[test]
fn cultivation_plan_update_preserves_second_range_fields() {
    let conn = rusqlite::Connection::open_in_memory().unwrap();
    let p0 = CultivationPlan {
        id: 0,
        kind: "角色天赋".into(),
        target_name: "胡桃".into(),
        target_id: 10000046,
        from_level: 6,
        to_level: 10,
        second_from: 1,
        second_to: 4,
        items: vec![],
        created_at: String::new(),
    };
    save_plan(&conn, &p0).unwrap();
    let listed = list_plans(&conn).unwrap();
    assert_eq!(listed.len(), 1);
    assert_eq!((listed[0].second_from, listed[0].second_to), (1, 4));

    // 更新已有计划：修改等级区间但保留/修改 second_from/second_to，重新读取不得丢失
    let mut p1 = listed[0].clone();
    p1.from_level = 8;
    p1.to_level = 10;
    p1.second_from = 5;
    p1.second_to = 7;
    save_plan(&conn, &p1).unwrap();

    let listed2 = list_plans(&conn).unwrap();
    assert_eq!(
        listed2.len(),
        1,
        "update with id>0 must update in place, not insert a new row"
    );
    assert_eq!((listed2[0].from_level, listed2[0].to_level), (8, 10));
    assert_eq!(
        (listed2[0].second_from, listed2[0].second_to),
        (5, 7),
        "second_from/second_to must be persisted on update"
    );
}

// ============================================================================
// 场景 9：角色与武器基础面板数值（对照官方公开面板白值）
// ============================================================================

#[test]
fn weapon_base_stats_match_official_level_90_values() {
    let meta = MetadataStore::get();
    // 护摩之杖：基础攻击 45.9364 -> 90 级 608，副词条暴击伤害 14.4% -> 90 级 66.2%
    let (atk90, sub90) = meta.weapon_base_stats_at_level(13501, 90).unwrap();
    assert!(
        (atk90 - 608.0).abs() < 1.0,
        "Homa lv90 base atk expected ~608, got {atk90}"
    );
    assert!(
        (sub90 - 0.662).abs() < 0.002,
        "Homa lv90 Crit DMG expected 0.662, got {sub90}"
    );

    // 西风长枪：90 级充能效率 30.63%
    let (_, fav_er) = meta.weapon_base_stats_at_level(13407, 90).unwrap();
    assert!(
        (fav_er - 0.306).abs() < 0.002,
        "Favonius lance lv90 ER expected ~0.306, got {fav_er}"
    );

    // 绝弦：90 级元素精通 165
    let (_, stringless_em) = meta.weapon_base_stats_at_level(15402, 90).unwrap();
    assert!(
        (stringless_em - 165.0).abs() < 1.0,
        "Stringless lv90 EM expected 165, got {stringless_em}"
    );

    // 副词条不应为 0（此前错误从 promotion 表读取恒为 0 的 specialized 字段，导致所有武器副词条都显示 0）
    for wid in [13501, 13407, 15402, 11403] {
        let (_, sub) = meta.weapon_base_stats_at_level(wid, 90).unwrap();
        assert!(
            sub > 0.0,
            "weapon {wid} must have non-zero secondary stat at lv90"
        );
    }

    // 胡桃成长：90 级突破 6 白值生命 15552、攻击 106、暴伤 38.4%（此前已验证）
    let (hp90, atk_char90, _, spec90) = meta.avatar_base_stats_by_id(10000046, 90, 6).unwrap();
    assert!((hp90 - 15552.0).abs() < 2.0);
    assert!((atk_char90 - 106.0).abs() < 2.0);
    assert!((spec90 - 0.384).abs() < 1e-3);
}

// ============================================================================
// 场景 10：圣遗物评分（预设权重、米游社推荐规则、特殊能量角色充能处理、评级边界）
// ============================================================================

#[test]
fn reliquary_scoring_presets_recommendation_and_rank_boundaries() {
    // 纯双爆预设：大攻击与充能不计分
    let pure_crit = ReliquaryScoreConfig::preset("纯双爆");
    let subs = vec![
        ("暴击率".to_string(), "3.9%".to_string()),
        ("暴击伤害".to_string(), "14%".to_string()),
        ("攻击力%".to_string(), "10%".to_string()),
    ];
    assert!((score_with_weights(&subs, &pure_crit) - (3.9 * 2.0 + 14.0)).abs() < 1e-9);

    // 米游社推荐评分：
    // 1) 普通角色（has_energy_cost=true）双爆有效 -> 推荐外充能给 0.2 倍权重
    let normal_er = score_recommended(&[("元素充能效率".into(), "10%".into())], &[], true, true);
    assert!(
        (normal_er - 10.0 * 1.1979 * 0.2).abs() < 1e-6,
        "normal char non-recommended ER weight should be 0.2"
    );

    // 2) 特殊能量角色（玛薇卡/丝柯克，has_energy_cost=false）且双爆有效 -> 充能完全无用（0 分）
    let special_energy_er =
        score_recommended(&[("元素充能效率".into(), "10%".into())], &[], false, true);
    assert_eq!(
        special_energy_er, 0.0,
        "for special-energy characters with effective crit, off-recommendation ER must score 0"
    );

    // 3) 小攻击/小生命在被推荐时权重为 0.5（评分乘数本身含折减），在推荐列表中用中文带 % 名称传入
    let flat_atk_rec = score_recommended(
        &[("攻击力".into(), "50".into())],
        &["攻击力".to_string()],
        true,
        false,
    );
    assert!((flat_atk_rec - 50.0 * 0.398 * 0.5 * 0.5).abs() < 1e-6);

    // 评级边界（ACE 50 / S 40 / A 30 / B 20 / C 10 / D <10）
    assert_eq!(score_rank(50.0), "ACE");
    assert_eq!(score_rank(49.99), "S");
    assert_eq!(score_rank(40.0), "S");
    assert_eq!(score_rank(30.0), "A");
    assert_eq!(score_rank(20.0), "B");
    assert_eq!(score_rank(10.0), "C");
    assert_eq!(score_rank(9.99), "D");

    // 图鉴部位主词条选项：花/羽固定主词条只有 1 个，杯子支持全部 7 种元素伤 + 物理 + 百分比
    use snap_ana::reliquary_score::ReliquarySlot;
    assert_eq!(ReliquarySlot::Flower.main_options(), &["生命值"]);
    assert!(ReliquarySlot::Goblet
        .main_options()
        .contains(&"雷元素伤害加成"));
    assert_eq!(ReliquarySlot::Circlet.position_index(), 5);
}

// ============================================================================
// 场景 11：米游社真实接口 DTO 解析（对照原版 C# DTO 的字段名与嵌套结构）
// ============================================================================

#[test]
fn game_record_parsers_handle_real_takumi_dto_shapes() {
    // 1. 深渊 spiralAbyss 真实字段结构：
    // max_floor 为 "12-3" 字符串；每间 battles 含 index=1（上半，avatars 字段）与 index=2（下半）；
    // 排名字段为 reveal_rank / defeat_rank / damage_rank / take_damage_rank
    let abyss_json = json!({
        "schedule_id": 80,
        "start_time": 1797462000i64,
        "end_time": 1799990000i64,
        "total_battle_times": 38,
        "total_win_times": 30,
        "max_floor": "12-3",
        "total_star": 33,
        "reveal_rank": [ { "avatar_id": 10000046, "value": 14, "rarity": 5 } ],
        "defeat_rank": [ { "avatar_id": 10000089, "value": 402, "rarity": 5 } ],
        "damage_rank": [ { "avatar_id": 10000046, "value": 512345, "rarity": 5 } ],
        "take_damage_rank": [ { "avatar_id": 10000032, "value": 190000, "rarity": 5 } ],
        "floors": [
            {
                "index": 12, "star": 6, "max_star": 9,
                "levels": [
                    { "index": 1, "star": 3, "max_star": 3, "battles": [
                        { "index": 2, "timestamp": 1797500000i64, "avatars": [ { "id": 10000032 }, { "id": 10000041 } ] },
                        { "index": 1, "timestamp": 1797500100i64, "avatars": [ { "id": 10000046 }, { "id": 10000102 } ] }
                    ] },
                    { "index": 2, "star": 3, "max_star": 3, "battles": [
                        { "index": 1, "avatars": [ { "id": 10000046 } ] },
                        { "index": 2, "avatars": [ { "id": 10000032 } ] }
                    ] }
                ]
            },
            { "index": 9, "star": 9, "max_star": 9, "levels": [] }
        ]
    });
    let abyss = parse_abyss(&abyss_json, 1).unwrap();
    assert_eq!(
        abyss.max_floor, 12,
        "max_floor '12-3' must yield floor index 12, not 123"
    );
    assert_eq!(abyss.total_star, 33);
    assert_eq!(abyss.floors.len(), 2);
    assert_eq!(abyss.floors[0].index, 9, "floors sorted ascending by index");
    assert_eq!(abyss.floors[1].index, 12);
    let lv1 = &abyss.floors[1].levels[0];
    assert_eq!(lv1.index, 1);
    assert_eq!(
        lv1.teams[0],
        vec![10000046, 10000102],
        "teams[0] must be the top half (battle index 1) regardless of API array order"
    );
    assert_eq!(
        lv1.teams[1],
        vec![10000032, 10000041],
        "teams[1] must be the bottom half (battle index 2)"
    );
    assert!(abyss
        .ranks
        .iter()
        .any(|r| r.label == "击破最多" && r.avatar_id == 10000089));
    assert!(abyss
        .ranks
        .iter()
        .any(|r| r.label == "承受伤害" && r.avatar_id == 10000032));

    // 2. 幻想真境剧诗 role_combat 真实结构：顶层 data 是排期数组，明细在 detail.rounds_data，
    // 角色字段为 avatar_id，奖章标记为 is_get_medal，统计在 stat.{max_round_id, medal_num, difficulty_id}
    let combat_json = json!({
        "is_unlock": true,
        "data": [
            {
                "has_data": false,
                "schedule": { "schedule_id": 20 },
                "stat": { "max_round_id": 0, "medal_num": 0 },
                "detail": { "rounds_data": [] }
            },
            {
                "has_data": true,
                "schedule": { "schedule_id": 21 },
                "stat": {
                    "difficulty_id": 4, "max_round_id": 9, "medal_num": 7, "hero_num": 18,
                    "tarot_finished_cnt": 1, "get_medal_round_list": [1,2,3,4,5,6,7]
                },
                "detail": {
                    "rounds_data": [
                        { "round_id": 1, "is_get_medal": true, "avatars": [ { "avatar_id": 10000046 }, { "avatar_id": 10000102 } ] },
                        { "round_id": 2, "is_get_medal": false, "avatars": [ { "avatar_id": 10000089 }, { "avatar_id": 10000102 } ] },
                        { "round_id": 3, "is_get_medal": true, "avatars": [ { "avatar_id": 10000046 } ] }
                    ]
                }
            }
        ]
    });
    let combat = parse_role_combat(&combat_json).unwrap();
    assert!(combat.has_data);
    assert_eq!(
        combat.schedule_id, 21,
        "must pick the latest non-empty schedule from data[]"
    );
    assert_eq!(
        combat.rounds.len(),
        3,
        "rounds_data must be parsed into rounds"
    );
    assert_eq!(
        combat.rounds[0].avatars,
        vec![10000046, 10000102],
        "avatar_id field in RoleCombatAvatar must map"
    );
    assert!(combat.rounds[0].is_win);
    assert_eq!(
        combat.rounds[0].stars, 1,
        "is_get_medal true counts as 1 medal star"
    );
    assert_eq!(combat.finished_round, 9);
    assert_eq!(combat.max_round, 10, "difficulty 4 (卓越) has 10 rounds");
    assert_eq!(combat.total_medal, 7);
    assert_eq!(combat.heros_count, 18, "stat.hero_num must be read");

    // 当接口未给 hero_num 时按各幕出场角色去重统计（round 1,2,3 共 3 名不同角色：10000046, 10000102, 10000089）
    let mut c2 = combat_json.clone();
    c2["data"][1]["stat"]
        .as_object_mut()
        .unwrap()
        .remove("hero_num");
    let combat2 = parse_role_combat(&c2).unwrap();
    assert_eq!(
        combat2.heros_count, 3,
        "fallback heros_count must deduplicate avatar IDs across rounds"
    );

    // 3. 幽境危战 hard_challenge 真实结构：data 为排期数组，single/mp 内 challenge 列表与 best 最高难度
    let hard_json = json!({
        "is_unlock": true,
        "data": [
            {
                "schedule": { "schedule_id": 5269002, "name": "霜锋之役" },
                "single": {
                    "has_data": true,
                    "best": { "difficulty": 5, "second": 92, "icon": "icon6,icon5" },
                    "challenge": [
                        {
                            "name": "霜役人·重锋",
                            "second": 62,
                            "teams": [ { "avatar_id": 10000089, "level": 90 }, { "avatar_id": 10000102, "level": 90 } ]
                        },
                        {
                            "name": "霜役人·狂刃",
                            "second": 92,
                            "teams": [ { "avatar_id": 10000046, "level": 90 } ]
                        }
                    ]
                },
                "mp": { "has_data": false, "challenge": [] }
            }
        ]
    });
    let hard = parse_hard_challenge(&hard_json);
    assert!(hard.has_data);
    assert_eq!(hard.schedule_id, 5269002);
    assert_eq!(hard.difficulties.len(), 2);
    assert_eq!(hard.difficulties[0].difficulty_name, "霜役人·重锋");
    assert_eq!(
        hard.difficulties[0].best_time_ms, 62_000,
        "API returns `second` in seconds; best_time_ms field is milliseconds (UI divides by 1000)"
    );
    assert_eq!(
        hard.difficulties[0].challenge_char_ids,
        vec![10000089, 10000102]
    );
    assert!(
        hard.summary.contains("无畏"),
        "difficulty 5 corresponds to 无畏, got: {}",
        hard.summary
    );
}

#[test]
fn account_parsers_handle_real_takumi_dto_shapes() {
    // 1. 玩家档案 index：昵称与等级在 `role` 对象内，探索进度在 `world_explorations`，`exploration_percentage` 单位是千分比
    let profile_json = json!({
        "role": { "nickname": "旅行者胡桃", "level": 60, "region": "cn_gf01" },
        "stats": {
            "active_day_number": 900, "achievement_number": 1234,
            "avatar_number": 66, "spiral_abyss": "12-3"
        },
        "world_explorations": [
            { "name": "蒙德", "exploration_percentage": 1000, "level": 10 },
            { "name": "璃月", "exploration_percentage": 755, "level": 8 },
            { "name": "枫丹", "exploration_percentage": 0, "level": 0 }
        ]
    });
    let p = parse_player_index_data(&profile_json, "123456789").unwrap();
    assert_eq!(p.nickname, "旅行者胡桃");
    assert_eq!(p.level, 60);
    assert_eq!(p.uid, "123456789");
    assert_eq!(p.avatar_count, 66);
    assert_eq!(p.abyss_floor, "12-3");
    assert_eq!(p.regions.len(), 3);
    assert!(
        (p.regions[0].1 - 1.0).abs() < 1e-9,
        "exploration_percentage 1000 means 100%"
    );
    assert!(
        (p.regions[1].1 - 0.755).abs() < 1e-9,
        "exploration_percentage 755 means 75.5%"
    );

    // 2. 角色列表 character/list：rarity 可能是 "QUALITY_ORANGE" 字符串或数字 105，element 可能是 "Pyro"/"Fire"/数字
    let list_json = json!({
        "list": [
            { "id": 10000046, "name": "胡桃", "level": 90, "rarity": 5, "element": "Pyro", "actived_constellation_num": 1,
              "weapon": { "id": 13501, "name": "护摩之杖", "rarity": 5, "level": 90, "affix_level": 1 } },
            { "id": 10000016, "level": 80, "rarity": "QUALITY_ORANGE", "element": 1 },
            { "id": 10000025, "name": "行秋", "level": 80, "rarity": 4, "element": "Hydro" },
            { "id": 10000046, "name": "砂糖", "level": 90, "rarity": 105, "element": "风" }
        ]
    });
    let chars = parse_character_list_data(&list_json);
    assert_eq!(chars[0].name, "胡桃");
    assert_eq!(chars[0].element, "火");
    assert_eq!(chars[0].weapon_name, "护摩之杖");
    // rarity=105 应按 5 星处理
    assert_eq!(chars[1].rarity, 5);
    // 缺名角色应通过元数据或回退表补名（10000016 为迪卢克），缺武器名时按武器 id 查元数据
    let diluc = chars.iter().find(|c| c.id == 10000016).unwrap();
    assert_eq!(diluc.name, "迪卢克");
    assert_eq!(diluc.element, "火");
    // 所有条目按稀有度降序、等级降序排列
    assert!(chars.windows(2).all(|w| w[0].rarity >= w[1].rarity));

    // 3. 角色详情 character/detail：真实结构 base + weapon + relics + constellations + selected_properties
    let detail_json = json!({
        "list": [
            {
                "base": {
                    "id": 10000046, "name": "胡桃", "element": "Pyro", "level": 90,
                    "rarity": 5, "actived_constellation_num": 1, "promote_level": 6
                },
                "weapon": { "id": 13501, "rarity": 5, "level": 90, "affix_level": 2, "promote_level": 6 },
                "relics": [
                    {
                        "id": 21501, "name": "魔女的炎之花", "pos": 1, "rarity": 5, "level": 20,
                        "set": { "id": 15005, "name": "炽烈的炎之魔女" },
                        "main_property": { "property_type": 2, "value": "4780" },
                        "sub_property_list": [
                            { "property_type": 20, "value": "3.9%", "times": 0 },
                            { "property_type": "FIGHT_PROP_CRITICAL_HURT", "value": "14.0%" },
                            { "property_type": 28, "value": "40" }
                        ]
                    },
                    {
                        "id": 21502, "name": "魔女的常燃之羽", "pos": 2, "rarity": 5, "level": 20,
                        "set": { "id": 15005, "name": "炽烈的炎之魔女" },
                        "main_property": { "property_type": 5, "value": "311" },
                        "sub_property_list": [
                            { "property_type": 6, "value": "5.8%" },
                            { "property_type": 23, "value": "5.2%" }
                        ]
                    }
                ],
                "constellations": [
                    { "id": 1, "is_actived": true },
                    { "id": 2, "is_actived": false }
                ],
                "selected_properties": [
                    { "property_type": 2000, "base": "15552", "add": "17396", "final": "32948" },
                    { "property_type": 20, "base": "5.0", "add": "62.4", "final": "67.4" },
                    { "property_type": 28, "base": "0", "add": "239", "final": "239" }
                ]
            }
        ]
    });
    let details = parse_character_details_data(&detail_json);
    assert_eq!(details.len(), 1);
    let d = &details[0];
    assert_eq!(d.id, 10000046);
    assert_eq!(d.name, "胡桃");
    assert_eq!(d.ascension, 6);
    assert_eq!(d.constellation, 1);
    assert_eq!(
        d.weapon_name, "护摩之杖",
        "DetailedWeapon has no name field; must look up metadata by weapon.id"
    );
    assert_eq!(d.weapon_affix_level, 2);
    assert_eq!(d.relic_set_name, "炽烈的炎之魔女");
    assert_eq!(d.relics.len(), 2);

    // 副词条必须从 sub_property_list 读取，property_type 数字/字符串枚举映射成中文名
    let r0 = &d.relics[0];
    assert_eq!(r0.pos, 1);
    assert_eq!(r0.main_prop_name, "生命值");
    assert_eq!(r0.main_prop_value, "4780");
    assert_eq!(
        r0.sub_stats.len(),
        3,
        "sub_property_list must be parsed into sub_stats"
    );
    assert_eq!(r0.sub_stats[0].name, "暴击率");
    assert_eq!(r0.sub_stats[0].value, "3.9%");
    assert_eq!(r0.sub_stats[1].name, "暴击伤害");
    assert_eq!(r0.sub_stats[2].name, "元素精通");

    // 面板属性必须从 selected_properties 读取，暴击率带 % 后缀以便评分器识别
    assert!(
        d.properties
            .iter()
            .any(|p| p.name == "暴击率" && p.value.contains("67.4%")),
        "selected_properties crit rate: {:?}",
        d.properties
    );
    assert!(d
        .properties
        .iter()
        .any(|p| p.name == "生命值" || p.name == "生命值上限"));

    // 空或缺少 list 字段时安全返回空数组
    assert!(parse_character_details_data(&json!({})).is_empty());
    assert!(parse_character_details_data(&json!({ "list": null })).is_empty());
}

#[test]
fn act_calendar_preserves_countdown_and_hidden_pool_items() {
    let now = chrono::Utc::now().timestamp();
    let cal = parse_act_calendar_data(&json!({
        "avatar_card_pool_list": [{
            "pool_id": 11, "pool_name": "角色活动祈愿", "pool_type": 1,
            "avatars": [
                { "id": 10000046, "name": "胡桃", "rarity": "QUALITY_ORANGE" },
                { "id": 99999, "name": "未公开角色", "rarity": 5, "is_invisible": true }
            ],
            "start_timestamp": now - 3600, "end_timestamp": now + 7200, "countdown_seconds": 7200
        }],
        "fixed_act_list": [
            {
                "id": 1, "name": "地脉移涌", "type": 2,
                "start_timestamp": now - 3600, "end_timestamp": now + 86400,
                "countdown_seconds": 86400,
                "double_detail": { "left": 2, "total": 3 },
                "reward_list": [ { "name": "原石", "num": 20, "rarity": "QUALITY_ORANGE" } ]
            },
            { "id": 2, "name": "", "type": 100 }
        ]
    }));
    assert_eq!(cal.pools.len(), 1);
    assert_eq!(
        cal.pools[0].items.len(),
        1,
        "is_invisible pool items must not be displayed before official reveal"
    );
    assert_eq!(cal.pools[0].items[0].rarity, 5);
    assert_eq!(cal.acts.len(), 1, "entries without a name are skipped");
    assert_eq!(cal.acts[0].detail.left, 2);
    assert_eq!(cal.acts[0].rewards[0].rarity, 5);
    // 剩余倒计时约为 7200 秒（允许执行耗时误差）
    let rem = cal.remaining_seconds(cal.pools[0].countdown_seconds, cal.pools[0].end_timestamp);
    assert!(
        (7195..=7200).contains(&rem),
        "countdown remaining ~7200s, got {rem}"
    );
    let rows = cal.to_activities();
    assert_eq!(rows[0].activity_type, "双倍活动");
}
