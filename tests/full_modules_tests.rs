//! 新增功能模块综合测试：元数据图鉴、圣遗物评分公式、UIAF/UIIF 交换格式、Yae Protobuf 解析与字段推断、原生插件 ABI 加载。

use rusqlite::Connection;
use snap_ana::interchange::{
    export_uiaf, export_uiif_from_inventory, import_uiaf, import_uiif, list_achievement_archives,
    merge_achievement_items, save_achievement_archive, save_material_counts, AchievementArchive,
    AchievementRecord,
};
use snap_ana::metadata::MetadataStore;
use snap_ana::reliquary_score::{
    parse_prop_name, parse_value_text, score_recommended, score_with_weights, ReliquaryProp,
    ReliquaryScoreConfig,
};

#[test]
fn embedded_metadata_loads_expected_counts_and_stats() {
    // 角色生日元数据（来自 genshin-db birthdaymmdd）
    let store = snap_ana::metadata::MetadataStore::get();
    assert!(store
        .avatars_with_birthday(7, 15)
        .iter()
        .any(|a| a.name == "胡桃"));
    assert!(store
        .avatars_with_birthday(12, 22)
        .iter()
        .any(|a| a.name == "安娜丝塔夏"));
    assert!(store.avatars_with_birthday(7, 16).is_empty());
    let store = MetadataStore::get();
    assert!(
        store.avatars().len() >= 120,
        "expected ~128 embedded avatars, got {}",
        store.avatars().len()
    );
    assert!(
        store.weapons().len() >= 250,
        "expected ~259 embedded weapons"
    );
    assert!(store.reliquary_sets().len() >= 60);
    assert!(store.materials().len() >= 900);
    assert!(store.achievements().len() >= 1500);

    // 胡桃 ID 是 10000046
    let hutao = store
        .avatar_by_id(10000046)
        .expect("hutao must exist in metadata");
    assert_eq!(hutao.name, "胡桃");
    assert_eq!(hutao.rarity, 5);
    assert_eq!(store.weapon_name_by_id(13501), "护摩之杖");

    // 升级曲线：胡桃 90 级基础生命应在 15000 左右，90 级比 1 级显著增长
    let base_1 = store.avatar_base_stats_by_id(10000046, 1, 0).unwrap();
    let base_90 = store.avatar_base_stats_by_id(10000046, 90, 6).unwrap();
    assert!(
        base_90.0 > base_1.0 * 5.0,
        "level 90 HP {} should be much larger than level 1 HP {}",
        base_90.0,
        base_1.0
    );
    // 官方胡桃 90 级满突破白字生命值 15552、基础攻击力 106、暴伤加成 38.4%
    assert!(
        (base_90.0 - 15552.0).abs() < 2.0,
        "hutao lv90 HP expected ~15552, got {}",
        base_90.0
    );
    assert!(
        (base_90.1 - 106.0).abs() < 2.0,
        "hutao lv90 ATK expected ~106, got {}",
        base_90.1
    );
    assert!(
        (base_90.3 - 0.384).abs() < 1e-3,
        "hutao lv90 crit dmg bonus expected 0.384, got {}",
        base_90.3
    );
}

#[test]
fn reliquary_score_matches_original_coefficients() {
    // 原版公式系数：暴击率 2.0，暴伤 1.0，精通 0.33，充能 1.1979，大攻击/大生命 1.33，大防御 1.06
    assert_eq!(parse_prop_name("暴击率"), ReliquaryProp::CritRate);
    assert_eq!(parse_prop_name("暴击伤害"), ReliquaryProp::CritDmg);
    assert_eq!(parse_prop_name("攻击力%"), ReliquaryProp::AttackPercent);
    assert_eq!(parse_value_text("3.9%"), Some(3.9));
    assert_eq!(parse_value_text("+19"), Some(19.0));

    let cfg = ReliquaryScoreConfig::preset("纯双爆");
    // 7.8% 暴伤 (×1) + 3.9% 暴击 (×2) = 7.8 + 7.8 = 15.6 分
    let s = score_with_weights(
        &[
            ("暴击伤害".into(), "7.8%".into()),
            ("暴击率".into(), "3.9%".into()),
        ],
        &cfg,
    );
    assert!((s - 15.6).abs() < 1e-6, "expected 15.6 got {s}");

    // 默认预设：20% 大攻击 * 0.2 * 1.33 = 5.32 分
    let def_cfg = ReliquaryScoreConfig::default();
    let s2 = score_with_weights(&[("攻击力%".into(), "20%".into())], &def_cfg);
    assert!((s2 - 20.0 * 1.33 * 0.2).abs() < 1e-6);

    // 小攻击在自定义权重下恒为 0 权重
    let s3 = score_with_weights(&[("攻击力".into(), "50".into())], &def_cfg);
    assert_eq!(s3, 0.0);

    // 米游社推荐模式：非推荐非双爆词条给 0 权重
    let s4 = score_recommended(
        &[
            ("攻击力%".into(), "10%".into()),
            ("暴击率".into(), "3.9%".into()),
        ],
        &["暴击伤害".to_string()],
        true,
        true,
    );
    // 攻击不在推荐中 = 0，暴击 3.9 * 2 = 7.8
    assert!(
        (s4 - 7.8).abs() < 1e-6,
        "recommended score expected 7.8, got {s4}"
    );
}

#[test]
fn uiaf_roundtrip_and_merge_and_archive_persistence() {
    let items = vec![
        AchievementRecord {
            id: 80001,
            current: 10,
            status: 3,
            timestamp: 1_730_000_000,
            name: "测试成就".into(),
            group_name: "天地万象".into(),
        },
        AchievementRecord {
            id: 80002,
            current: 2,
            status: 1,
            timestamp: 0,
            name: "未达成".into(),
            group_name: "挑战".into(),
        },
    ];
    let json = export_uiaf(&items);
    assert!(json.contains("\"uiaf_version\": \"v1.1\""));
    let (back, app) = import_uiaf(json.as_bytes()).unwrap();
    assert_eq!(app, "Snap.Ana");
    assert_eq!(back.len(), 2);
    assert_eq!(back[0].id, 80001);
    assert_eq!(back[0].status, 3);

    // 合并保护已领取状态不被低状态覆盖
    let merged = merge_achievement_items(
        &items,
        &[AchievementRecord {
            status: 1,
            ..items[0].clone()
        }],
    );
    let m0 = merged.iter().find(|m| m.id == 80001).unwrap();
    assert_eq!(
        m0.status, 3,
        "reward-taken status must not downgrade on merge"
    );

    // 兼容字符串 status 读取
    let str_json = r#"{"info":{"uiaf_version":"v1.1"},"list":[{"id":80003,"current":5,"status":"STATUS_FINISHED","timestamp":100}]}"#;
    let (str_items, _) = import_uiaf(str_json.as_bytes()).unwrap();
    assert_eq!(str_items[0].status, 2);

    let conn = Connection::open_in_memory().unwrap();
    let arc = AchievementArchive {
        name: "主号".into(),
        items: back,
        updated_at: "2026-12-25 00:00:00".into(),
    };
    save_achievement_archive(&conn, &arc).unwrap();
    let loaded = list_achievement_archives(&conn).unwrap();
    assert_eq!(loaded.len(), 1);
    assert_eq!(loaded[0].items.len(), 2);
}

#[test]
fn uiif_material_import_updates_inventory_and_roundtrips() {
    let conn = Connection::open_in_memory().unwrap();
    let uiif = r#"{
        "info": { "uiif_version": "v1.0", "export_app": "test" },
        "list": [
            { "itemId": 104003, "material": { "count": 120 } },
            { "itemId": 202, "material": { "count": 500000 } },
            { "itemId": 13501, "equip": { "weapon": { "level": 90, "promoteLevel": 6, "affixMap": { "1": 1 } } } }
        ]
    }"#;
    let summary = import_uiif(&conn, uiif.as_bytes()).unwrap();
    assert_eq!(summary.material_kinds, 2);
    assert_eq!(summary.weapons, 1);

    let owned = snap_ana::cultivation::get_owned_counts(&conn).unwrap();
    assert_eq!(owned.get(&104003).copied(), Some(120));
    assert_eq!(owned.get(&202).copied(), Some(500_000));

    // 导出再导入仍然保持相同库存
    let exported = export_uiif_from_inventory(&conn).unwrap();
    import_uiif(&conn, exported.as_bytes()).unwrap();
    assert_eq!(
        snap_ana::cultivation::get_owned_counts(&conn)
            .unwrap()
            .get(&104003)
            .copied(),
        Some(120)
    );

    save_material_counts(&conn, &[(104003, 200)]).unwrap();
    assert_eq!(
        snap_ana::cultivation::get_owned_counts(&conn)
            .unwrap()
            .get(&104003)
            .copied(),
        Some(200)
    );
}

// ---- 手写 Protobuf 字节测试 Yae 解析器 ----

fn write_varint(out: &mut Vec<u8>, mut v: u64) {
    while v >= 0x80 {
        out.push(((v & 0x7F) | 0x80) as u8);
        v >>= 7;
    }
    out.push(v as u8);
}

fn tag(out: &mut Vec<u8>, field: u32, wire: u8) {
    write_varint(out, ((field as u64) << 3) | wire as u64);
}

fn sub_msg(field: u32, body: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    tag(&mut out, field, 2);
    write_varint(&mut out, body.len() as u64);
    out.extend_from_slice(body);
    out
}

#[test]
fn yae_achievement_parser_infers_obfuscated_fields_correctly() {
    // 打乱字段编号：id=13, status=4, current=7, total_target=21, timestamp=19
    // status=3 的条目里 current(7)=15 > target(21)=10（数值较大的字段为 current），时间戳字段只在 status==3 时出现且计数相等
    let mut packet = Vec::new();
    for i in 0..60u32 {
        let mut entry = Vec::new();
        tag(&mut entry, 13, 0);
        write_varint(&mut entry, 80000 + i as u64);
        let is_done = i % 2 == 0;
        tag(&mut entry, 4, 0);
        write_varint(&mut entry, if is_done { 3 } else { 1 });
        tag(&mut entry, 7, 0);
        write_varint(&mut entry, if is_done { 15 } else { 6 });
        tag(&mut entry, 21, 0);
        write_varint(&mut entry, 10);
        if is_done {
            tag(&mut entry, 19, 0);
            write_varint(&mut entry, 1_700_000_000 + i as u64);
        }
        packet.extend_from_slice(&sub_msg(1, &entry));
    }

    let parsed = snap_ana::yae::parser::parse_achievement_packet(&packet, None);
    assert_eq!(parsed.len(), 60, "should parse all 60 achievement entries");
    assert_eq!(parsed[0].0, 80000);
    assert_eq!(parsed[0].2, 3);
    assert_eq!(parsed[0].1, 15, "current field must map to field 7");
    assert_eq!(parsed[1].0, 80001);
    assert_eq!(parsed[1].2, 1);
    assert_eq!(parsed[1].1, 6);

    let json_str = snap_ana::yae::parser::build_uiaf_json(&parsed);
    let (re_imported, _) = import_uiaf(json_str.as_bytes()).unwrap();
    assert_eq!(re_imported.len(), 60);
}

#[test]
fn yae_store_parser_reads_weapons_and_reliquaries_with_packed_lists() {
    // StoreData 顶层用 field 1 repeated Item（原版 Item 字段编号：item_id=1, guid=2, material=5, equip=6）
    // 武器 Item (item_id=13501, level=90, promote=6, affix_map key=1101 value=5)
    let mut weapon = Vec::new();
    tag(&mut weapon, 1, 0);
    write_varint(&mut weapon, 90);
    tag(&mut weapon, 3, 0);
    write_varint(&mut weapon, 6);
    let mut affix_entry = Vec::new();
    tag(&mut affix_entry, 1, 0);
    write_varint(&mut affix_entry, 1101);
    tag(&mut affix_entry, 2, 0);
    write_varint(&mut affix_entry, 5);
    weapon.extend_from_slice(&sub_msg(4, &affix_entry));

    let mut equip = Vec::new();
    equip.extend_from_slice(&sub_msg(2, &weapon));

    let mut item_w = Vec::new();
    tag(&mut item_w, 1, 0);
    write_varint(&mut item_w, 13501);
    tag(&mut item_w, 2, 0);
    write_varint(&mut item_w, 123456789);
    item_w.extend_from_slice(&sub_msg(6, &equip));

    let mut packet = sub_msg(1, &item_w);

    // 圣遗物 Item (item_id=11501, level=20, main_prop=501001, packed subs [501011, 501021])
    let mut reliq = Vec::new();
    tag(&mut reliq, 1, 0);
    write_varint(&mut reliq, 20);
    tag(&mut reliq, 4, 0);
    write_varint(&mut reliq, 501001);
    tag(&mut reliq, 5, 2); // packed varint
    write_varint(&mut reliq, 6); // 2 varints each 3 bytes
    write_varint(&mut reliq, 501011);
    write_varint(&mut reliq, 501021);

    let mut eq_r = Vec::new();
    eq_r.extend_from_slice(&sub_msg(1, &reliq));
    let mut item_r = Vec::new();
    tag(&mut item_r, 1, 0);
    write_varint(&mut item_r, 11501);
    item_r.extend_from_slice(&sub_msg(6, &eq_r));
    packet.extend_from_slice(&sub_msg(1, &item_r));

    let parsed = snap_ana::yae::parser::parse_store_items(&packet);
    assert_eq!(
        parsed.len(),
        2,
        "should find both weapon and reliquary items, got {parsed:?}"
    );
    let w = parsed
        .iter()
        .find(|p| p.item_id == 13501)
        .expect("weapon parsed");
    match &w.kind {
        snap_ana::yae::parser::ItemKind::Weapon {
            level,
            promote_level,
            affix_level,
        } => {
            assert_eq!((*level, *promote_level, *affix_level), (90, 6, 5));
        }
        other => panic!("expected weapon kind, got {other:?}"),
    }
    let r = parsed
        .iter()
        .find(|p| p.item_id == 11501)
        .expect("reliquary parsed");
    match &r.kind {
        snap_ana::yae::parser::ItemKind::Reliquary {
            level,
            main_prop_id,
            append_prop_ids,
        } => {
            assert_eq!(*level, 20);
            assert_eq!(*main_prop_id, 501001);
            assert_eq!(append_prop_ids.as_slice(), &[501011, 501021]);
        }
        other => panic!("expected reliquary kind, got {other:?}"),
    }
}

#[test]
fn native_plugin_directory_scan_and_state_toggle() {
    let dir = tempfile::tempdir().unwrap();
    let pdir = dir.path().join("hello-plugin");
    std::fs::create_dir_all(&pdir).unwrap();
    std::fs::write(
        pdir.join("manifest.json"),
        r#"{"id":"hello","name":"示例插件","version":"1.0.0","author":"test","description":"测试","entry":"hello.dll"}"#,
    )
    .unwrap();

    let plugins = snap_ana::plugins::scan_plugins(dir.path());
    assert_eq!(plugins.len(), 1);
    assert_eq!(plugins[0].manifest.name, "示例插件");

    snap_ana::plugins::set_plugin_enabled(dir.path(), "hello", false).unwrap();
    let plugins2 = snap_ana::plugins::scan_plugins(dir.path());
    assert!(
        !plugins2[0].enabled,
        "disabled state must persist to .states.json"
    );
}
