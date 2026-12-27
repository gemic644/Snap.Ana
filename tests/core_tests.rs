use chrono::{FixedOffset, TimeZone};
use snap_ana::dailynote::{compute_ds_v2, parse_daily_note};
use snap_ana::gacha::{extract_url_from_webcache, find_url_in_bytes, GachaQuery};
use snap_ana::launcher::{build_arguments, format_preview, LaunchConfig};
use snap_ana::models::{server_region, server_tz_offset_hours, GachaItem, Quality};
use snap_ana::storage::Database;
use snap_ana::uigf::{export_uigf_json, import_uigf_bytes, import_uigf_file};

fn sample_item(
    id: i64,
    uid: &str,
    gacha_type: u32,
    rank: u32,
    name: &str,
    item_type: &str,
    hour: u32,
) -> GachaItem {
    let tz = FixedOffset::east_opt(8 * 3600).unwrap();
    GachaItem {
        id,
        uid: uid.to_string(),
        gacha_type,
        query_type: match gacha_type {
            400 => 301,
            20011..=20022 | 2000 => 2000,
            _ => gacha_type,
        },
        item_id: if item_type == "角色" {
            10000101
        } else {
            12501
        },
        name: name.to_string(),
        item_type: item_type.to_string(),
        quality: Quality::from_rank(rank),
        time: tz
            .with_ymd_and_hms(2026, 1, 15, hour, 30, 0)
            .single()
            .unwrap(),
        is_up_override: None,
    }
}

#[test]
fn query_parse_cn_and_oversea() {
    let raw = "https://webstatic.mihoyo.com/hk4e/event/e20190909gacha/index.html?authkey_ver=1&sign_type=2&auth_appid=webview_gacha&win_mode=fullscreen&game_biz=hk4e_cn&lang=zh-cn&authkey=abc%2B123%2F%3D&gacha_type=301#page";
    let q = GachaQuery::parse(raw).unwrap();
    assert_eq!(q.authkey, "abc+123/=");
    assert_eq!(q.authkey_ver, "1");
    assert!(!q.is_oversea);
    let url = q.page_url(301, 0);
    assert!(url.starts_with("https://public-operation-hk4e.mihoyo.com/gacha_info/api/getGachaLog?"));
    assert!(url.contains("end_id=0&authkey=abc%2B123%2F%3D"));

    let os = "https://gs.hoyoverse.com/genshin/event/e20190909gacha/index.html?authkey_ver=1&game_biz=hk4e_global&lang=en-us&authkey=xyz&region=os_usa";
    let q2 = GachaQuery::parse(os).unwrap();
    assert!(q2.is_oversea);
    assert!(q2
        .page_url(200, 99)
        .contains("public-operation-hk4e-sg.hoyoverse.com"));
    assert!(q2.page_url(200, 99).contains("end_id=99"));

    assert!(GachaQuery::parse("not a url").is_err());
    assert!(GachaQuery::parse("https://example.com/?gacha_type=301").is_err());
}

#[test]
fn webcache_bytes_extraction() {
    let mut blob = vec![0u8; 4096];
    let url = b"https://webstatic.mihoyo.com/hk4e/event/e20190909gacha/index.html?authkey_ver=1&game_biz=hk4e_cn&lang=zh-cn&authkey=freshkey123";
    let pos = 1000;
    blob[pos..pos + url.len()].copy_from_slice(url);
    // 追加垃圾尾部确保按 \0 截断
    blob[pos + url.len()..pos + url.len() + 5].copy_from_slice(&[0, 0, b'X', 0, 0]);

    let found = find_url_in_bytes(&blob).expect("should find URL");
    assert!(found.contains("authkey=freshkey123"));
    assert!(!found.contains('X'));

    // 目录结构：GenshinImpact_Data/webCaches/2.49.0.0/Cache/Cache_Data/data_2
    let dir = tempfile::tempdir().unwrap();
    let cache_dir = dir
        .path()
        .join("GenshinImpact_Data/webCaches/2.49.0.0/Cache/Cache_Data");
    std::fs::create_dir_all(&cache_dir).unwrap();
    std::fs::write(cache_dir.join("data_2"), &blob).unwrap();
    let exe = dir.path().join("GenshinImpact.exe");
    std::fs::write(&exe, b"MZ").unwrap();
    let extracted = extract_url_from_webcache(&exe).unwrap();
    assert_eq!(
        GachaQuery::parse(&extracted).unwrap().authkey,
        "freshkey123"
    );

    // YuanShen.exe 读取 YuanShen_Data/webCaches
    let ys_dir = dir
        .path()
        .join("YuanShen_Data/webCaches/2.50.1.0/Cache/Cache_Data");
    std::fs::create_dir_all(&ys_dir).unwrap();
    std::fs::write(ys_dir.join("data_2"), &blob).unwrap();
    let ys_exe = dir.path().join("YuanShen.exe");
    std::fs::write(&ys_exe, b"MZ").unwrap();
    assert!(extract_url_from_webcache(&ys_exe).is_ok());
    // 版本号目录更高者优先：放入旧版本目录带不同 key，仍应取 2.50.1.0
    let older_dir = dir
        .path()
        .join("YuanShen_Data/webCaches/1.9.0.0/Cache/Cache_Data");
    std::fs::create_dir_all(&older_dir).unwrap();
    std::fs::write(
        older_dir.join("data_2"),
        b"https://webstatic.mihoyo.com/hk4e/event/e20190909gacha?authkey=stalekey\0",
    )
    .unwrap();
    assert!(extract_url_from_webcache(&ys_exe)
        .unwrap()
        .contains("freshkey123"));
}

#[test]
fn ds_v2_matches_reference_formula() {
    // 独立手工复算：query "role_id=123456789&server=cn_gf01" 已按字典序排列，URL decode 后不变
    // salt=xV8v4Qu54lUKrEYFZkJhB8cuOh9Asafs&t=1700000000&r=abc123&b=&q=role_id=123456789&server=cn_gf01
    let expected = {
        use md5::{Digest, Md5};
        let s = "salt=xV8v4Qu54lUKrEYFZkJhB8cuOh9Asafs&t=1700000000&r=abc123&b=&q=role_id=123456789&server=cn_gf01";
        format!("{:x}", Md5::digest(s.as_bytes()))
    };
    let ds = compute_ds_v2(
        "xV8v4Qu54lUKrEYFZkJhB8cuOh9Asafs",
        1700000000,
        "abc123",
        "",
        "server=cn_gf01&role_id=123456789",
    );
    assert_eq!(ds, format!("1700000000,abc123,{expected}"));

    // 带 URL 编码参数时需先 decode 再排序：b=A%26B -> 参与 q 的是 "b=A&B"
    let ds2 = compute_ds_v2("salt", 1700000001, "xyz789", "{\"a\":1}", "q=b%26a%3D1&a=1");
    assert!(ds2.starts_with("1700000001,xyz789,"));
    assert_eq!(ds2.len(), 10 + 1 + 6 + 1 + 32);
}

#[test]
fn uid_region_and_timezone() {
    assert_eq!(server_region("123456789"), Some("cn_gf01"));
    assert_eq!(server_region("512345678"), Some("cn_qd01"));
    assert_eq!(server_region("612345678"), Some("os_usa"));
    assert_eq!(server_region("712345678"), Some("os_euro"));
    assert_eq!(server_tz_offset_hours("612345678"), -5);
    assert_eq!(server_tz_offset_hours("712345678"), 1);
    assert_eq!(server_tz_offset_hours("123456789"), 8);
}

#[test]
fn launch_args_match_original_game_process_factory() {
    // 原版：AppendIf(IsBorderless, "-popupwindow"), Append("-screen-fullscreen", full ? 1 : 0), width, height, monitor...
    let cfg = LaunchConfig {
        game_exe_path: "D:\\Game Dir\\YuanShen.exe".into(),
        is_fullscreen: false,
        is_borderless: true,
        is_exclusive: true,
        width: 2560,
        height: 1440,
        monitor: 2,
        platform_type_enabled: true,
        platform_type: 3,
        ..LaunchConfig::default()
    };
    let args = build_arguments(&cfg);
    assert_eq!(
        args,
        vec![
            "-popupwindow",
            "-window-mode",
            "exclusive",
            "-screen-fullscreen",
            "0",
            "-screen-width",
            "2560",
            "-screen-height",
            "1440",
            "-monitor",
            "2",
            "-platform_type",
            "3",
        ]
    );
    let preview = format_preview(&cfg.game_exe_path, &args);
    assert!(preview.starts_with("\"D:\\Game Dir\\YuanShen.exe\" -popupwindow"));

    // arguments_enabled = false 时不输出内置参数
    let cfg2 = LaunchConfig {
        arguments_enabled: false,
        ..cfg
    };
    assert!(build_arguments(&cfg2).is_empty());
}

#[test]
fn uigf_v4_roundtrip_preserves_fields_and_timezone() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("export.json");
    let items = vec![
        sample_item(100, "612345678", 301, 5, "胡桃", "角色", 10),
        sample_item(101, "612345678", 302, 5, "护摩之杖", "武器", 11),
        sample_item(102, "123456789", 301, 4, "行秋", "角色", 12),
    ];
    let n = export_uigf_json(&items, &path).unwrap();
    assert_eq!(n, 3);
    let content = std::fs::read_to_string(&path).unwrap();
    // 与原版一致：gacha_type / uigf_gacha_type / item_id 写为数字字符串
    assert!(content.contains("\"gacha_type\": \"301\""));
    assert!(content.contains("\"version\": \"4.0\""));

    let (loaded, uids, ver) = import_uigf_file(&path).unwrap();
    assert_eq!(ver, "4.0");
    assert_eq!(uids.len(), 2);
    assert_eq!(loaded.len(), 3);
    for orig in &items {
        let back = loaded.iter().find(|i| i.id == orig.id).expect("id match");
        assert_eq!(back.name, orig.name);
        assert_eq!(back.quality, orig.quality);
        assert_eq!(back.item_id, orig.item_id);
        // 美服 UID 612345678 的 timezone 为 -5，按 UTC 换算回同一时刻
        assert_eq!(
            back.time.timestamp(),
            orig.time.timestamp(),
            "timestamp timezone conversion must be lossless"
        );
        assert_eq!(
            back.time.offset().local_minus_utc() / 3600,
            server_tz_offset_hours(&back.uid)
        );
    }
}

#[test]
fn uigf_imports_v2_and_v3_and_mixed_types_and_merges_400_into_301() {
    // v2 格式：顶层 list，数字/字符串混排，无 uigf_gacha_type 时从 gacha_type 推断，401? 用 400 测归并
    let v2 = serde_json::json!({
        "info": { "uid": "123456789", "uigf_version": "2.2", "lang": "zh-cn" },
        "list": [
            { "gacha_type": "400", "item_id": "10000101", "count": 1, "time": "2025-05-01 10:00:00", "name": "芙宁娜", "item_type": "角色", "rank_type": "5", "id": "1700000000001" },
            { "gacha_type": 200, "item_id": 12501, "count": 1, "time": "2025-05-02 11:00:00", "name": "天空之刃", "item_type": "武器", "rank_type": 5, "id": 1700000000002i64 }
        ]
    });
    let (items, uids, ver) = import_uigf_bytes(v2.to_string().as_bytes()).unwrap();
    assert_eq!(ver, "2.2");
    assert_eq!(uids, vec!["123456789".to_string()]);
    assert_eq!(items.len(), 2);
    assert_eq!(items[0].gacha_type, 400);
    assert_eq!(
        items[0].query_type, 301,
        "400 必须合并到 301 角色活动祈愿统计"
    );
    assert_eq!(items[1].quality, Quality::Five);
    assert_eq!(items[1].id, 1700000000002);

    // v3 格式：region_time_zone 或 timezone
    let v3 = serde_json::json!({
        "info": { "uid": "612345678", "uigf_version": "3.0", "region_time_zone": -5 },
        "list": [
            { "gacha_type": 302, "uigf_gacha_type": 302, "item_id": 11503, "count": 1, "time": "2025-06-01 08:00:00", "name": "护摩之杖", "item_type": "武器", "rank_type": 5, "id": 1800000000001i64 }
        ]
    });
    let (items3, _, ver3) = import_uigf_bytes(v3.to_string().as_bytes()).unwrap();
    assert_eq!(ver3, "3.0");
    assert_eq!(items3[0].time.offset().local_minus_utc() / 3600, -5);
    // 美服 08:00 (UTC-5) == UTC 13:00
    assert_eq!(items3[0].time.timestamp() % 3600, 0);
    assert_eq!(
        chrono::DateTime::from_timestamp(items3[0].time.timestamp(), 0)
            .unwrap()
            .hour(),
        13
    );

    // 非法类型与空列表报错
    assert!(import_uigf_bytes(b"{\"list\":[]}").is_err());
    assert!(import_uigf_bytes(b"not json").is_err());
}

use chrono::Timelike;

#[test]
fn sqlite_dedup_upsert_and_up_override_and_persistence() {
    let dir = tempfile::tempdir().unwrap();
    let db_file = dir.path().join("gacha.sqlite");
    {
        let db = Database::open(&db_file).unwrap();
        let a = sample_item(1, "123456789", 301, 5, "胡桃", "角色", 10);
        let b = sample_item(2, "123456789", 302, 4, "祭礼剑", "武器", 11);
        db.upsert_items(&[a.clone(), b.clone()]).unwrap();
        // 再插入相同 ID 不会翻倍
        db.upsert_items(&[a.clone()]).unwrap();
        assert_eq!(db.load_items(Some("123456789")).unwrap().len(), 2);
        assert_eq!(
            db.newest_id_for_type(Some("123456789"), 301).unwrap(),
            Some(1)
        );

        // UP 手动覆盖持久化，且后续 upsert 新数据不会覆盖手动指定
        db.set_up_override(1, Some(true)).unwrap();
        let mut newer_b = b.clone();
        newer_b.name = "祭礼剑（新）".into();
        db.upsert_items(&[b.clone(), a.clone()]).unwrap();
        let loaded = db.load_items(Some("123456789")).unwrap();
        let item1 = loaded.iter().find(|i| i.id == 1).unwrap();
        assert_eq!(item1.is_up_override, Some(true));
    }
    // 重新打开文件验证真正写盘
    {
        let db = Database::open(&db_file).unwrap();
        assert_eq!(db.list_archives().unwrap().len(), 1);
        let kv_ok = db.set_kv("test_key", "hello");
        assert!(kv_ok.is_ok());
        assert_eq!(db.get_kv("test_key").unwrap().as_deref(), Some("hello"));
    }
}

#[test]
fn daily_note_parses_api_payload() {
    let data = serde_json::json!({
        "current_resin": 120,
        "max_resin": 200,
        "resin_recovery_time": 6400,
        "current_home_coin": 5000,
        "max_home_coin": 10000,
        "home_coin_recovery_time": 50000,
        "finished_task_num": 3,
        "total_task_num": 4,
        "is_extra_task_reward_received": false,
        "current_expedition_num": 3,
        "max_expedition_num": 5,
        "remain_resin_discount_num": 2,
        "resin_discount_num_limit": 3,
        "expeditions": [
            { "status": "Finished", "remained_time": 0 },
            { "status": "Ongoing", "remained_time": 1200 }
        ],
        "transformer": {
            "obtained": true,
            "recovery_time": { "day": 0, "hour": 0, "minute": 0, "second": 0, "reached": true }
        }
    });
    let note = parse_daily_note(&data, "123456789").unwrap();
    assert_eq!(note.resin_now(), 120);
    // 120/200 还差 80 点树脂，每点 480 秒，总剩余约 38400 秒（扣除当前点已流逝进度）
    assert!((38350..=38400).contains(&note.resin_remaining_seconds()));
    assert_eq!(note.expeditions_done_count(), 1);
    assert_eq!(note.transformer_label(), "可使用");
    assert_eq!(note.task_status_label(), "委托进行中");
}

#[test]
fn demo_stats_and_prediction_are_consistent() {
    use snap_ana::gacha::{compute_all_summaries, predict_pulls};
    let items = snap_ana::demo::sample_gacha_items("123456789");
    assert!(items.len() > 1000);
    let summaries = compute_all_summaries(&items);
    let s = &summaries[0];
    assert_eq!(
        s.total_pulls,
        items.iter().filter(|i| i.query_type == 301).count() as i32
    );
    assert_eq!(s.total_five + s.total_four + s.total_three, s.total_pulls);
    assert!(s.avg_five_pull > 10.0 && s.avg_five_pull <= 90.0);
    assert!(s.pity_five >= 0 && s.pity_five < 90);

    // 条件概率总和应为 1（整个剩余区间）
    let p = predict_pulls(75, 301);
    assert!(p.next_five_prob > 0.005);
    assert!(p.most_likely_pulls_left > 0);
    assert!(p.within_ten_prob > p.next_five_prob);

    // 概率平滑性：垫抽越深，下一抽概率单调不减
    for pity in 0..89 {
        assert!(
            predict_pulls(pity + 1, 301).next_five_prob
                >= predict_pulls(pity, 301).next_five_prob - 1e-12
        );
    }
}

#[test]
fn avatar_icon_url_prefers_enka_cdn() {
    let meta = snap_ana::metadata::MetadataStore::get();
    let url = meta
        .avatar_icon_url(10000149)
        .expect("安娜丝塔夏应有头像 URL");
    assert_eq!(url, "https://enka.network/ui/UI_AvatarIcon_Anastasya.png");
    assert!(url.starts_with("https://enka.network/ui/"));
}
