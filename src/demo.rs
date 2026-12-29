use chrono::{Duration, FixedOffset, TimeZone, Utc};
use rand::rngs::StdRng;
use rand::{Rng, SeedableRng};

use crate::dailynote::{DailyNote, ExpeditionInfo, TransformerInfo};
use crate::models::{GachaItem, Quality};

/// 生成确定种子的演示祈愿记录，仅供 `--demo` / `--shots` 临时数据库与测试使用，不得写入真实用户祈愿库。
pub fn sample_gacha_items(uid: &str) -> Vec<GachaItem> {
    let tz = FixedOffset::east_opt(8 * 3600).unwrap();
    let base = tz.with_ymd_and_hms(2025, 6, 1, 10, 0, 0).single().unwrap();
    let end = Utc::now().with_timezone(&tz);
    let mut rng = StdRng::seed_from_u64(20261224);

    let five_stars_301: [&str; 12] = [
        "胡桃",
        "芙宁娜",
        "那维莱特",
        "钟离",
        "雷电将军",
        "纳西妲",
        "枫原万叶",
        "夜兰",
        "仆人",
        "玛薇卡",
        "丝柯克",
        "火神",
    ];
    let standard_names = ["琴", "迪卢克", "七七", "莫娜", "刻晴", "提纳里", "迪希雅"];
    let four_stars = [
        ("香菱", false),
        ("行秋", false),
        ("班尼特", false),
        ("久岐忍", false),
        ("菲谢尔", false),
        ("砂糖", false),
        ("鹿野院平藏", false),
        ("夏洛蒂", false),
        ("匣里灭辰", true),
        ("祭礼剑", true),
        ("西风长枪", true),
        ("流浪乐章", true),
        ("绝弦", true),
        ("弓藏", true),
        ("雨裁", true),
        ("钟剑", true),
    ];
    let three_weapons = [
        "冷刃",
        "黎明神剑",
        "讨龙英杰谭",
        "弹弓",
        "黑缨枪",
        "飞天御剑",
        "神射手之誓",
        "以理服人",
        "铁影阔剑",
        "沐浴龙血的剑",
        "鸦羽弓",
        "反曲弓",
    ];

    let mut out = Vec::new();
    let mut next_id: i64 = 1_720_000_000_000_000_000;

    let banners: [(u32, &str, i32, &[&str]); 3] = [
        (301, "角色", 90, &five_stars_301),
        (
            302,
            "武器",
            80,
            &[
                "护摩之杖",
                "静水流涌之辉",
                "万世流涌大典",
                "赤沙之杖",
                "薙草之稻光",
                "雾切之回光",
            ],
        ),
        (
            200,
            "常驻",
            90,
            &["琴", "迪卢克", "七七", "莫娜", "刻晴", "和璞鸢", "天空之翼"],
        ),
    ];

    for (qtype, itype, hard, pool5) in banners {
        let mut pity5 = 0i32;
        let mut pity4 = 0i32;
        let target_total = if qtype == 200 { 280 } else { 620 };
        let mut t = base + Duration::days((qtype as i64) % 5);
        let mut up_guarantee = false;

        for _ in 0..target_total {
            if t >= end {
                break;
            }
            pity5 += 1;
            pity4 += 1;
            // 模拟真实软保底分布
            let is_five =
                pity5 >= hard || (pity5 >= 74 && rng.gen_bool(0.45)) || rng.gen_bool(0.007);
            let is_four = !is_five && (pity4 >= 10 || rng.gen_bool(0.055));

            if is_five {
                let name = if qtype != 200 && rng.gen_bool(if up_guarantee { 1.0 } else { 0.52 }) {
                    up_guarantee = false;
                    pool5[rng.gen_range(0..pool5.len().min(6))]
                } else {
                    if qtype != 200 {
                        up_guarantee = true;
                    }
                    if qtype == 302 {
                        ["阿莫斯之弓", "天空之脊", "风鹰剑"][rng.gen_range(0..3)]
                    } else {
                        standard_names[rng.gen_range(0..standard_names.len())]
                    }
                };
                next_id += rng.gen_range(500_000_000_000..2_000_000_000_000i64);
                out.push(GachaItem {
                    id: next_id,
                    uid: uid.to_string(),
                    gacha_type: qtype,
                    query_type: qtype,
                    item_id: 0,
                    name: name.to_string(),
                    item_type: itype.to_string(),
                    quality: Quality::Five,
                    time: t,
                    is_up_override: None,
                });
                pity5 = 0;
                pity4 = 0;
            } else if is_four {
                let &(name, weapon) = &four_stars[rng.gen_range(0..four_stars.len())];
                next_id += rng.gen_range(500_000_000_000..2_000_000_000_000i64);
                out.push(GachaItem {
                    id: next_id,
                    uid: uid.to_string(),
                    gacha_type: qtype,
                    query_type: qtype,
                    item_id: 0,
                    name: name.to_string(),
                    item_type: if weapon { "武器" } else { "角色" }.to_string(),
                    quality: Quality::Four,
                    time: t,
                    is_up_override: None,
                });
                pity4 = 0;
            } else {
                let name = three_weapons[rng.gen_range(0..three_weapons.len())];
                next_id += rng.gen_range(500_000_000_000..2_000_000_000_000i64);
                out.push(GachaItem {
                    id: next_id,
                    uid: uid.to_string(),
                    gacha_type: qtype,
                    query_type: qtype,
                    item_id: 0,
                    name: name.to_string(),
                    item_type: "武器".to_string(),
                    quality: Quality::Three,
                    time: t,
                    is_up_override: None,
                });
            }
            t = t + Duration::minutes(rng.gen_range(1..4000));
        }
    }

    // 确保最后一条是近期记录，统计面板时间跨度自然
    out.sort_by_key(|i| i.id);
    for (idx, it) in out.iter_mut().enumerate() {
        // 修正 item_id：角色 8 位，武器 5 位
        it.item_id = if it.item_type == "角色" {
            10000000 + (idx as u32 % 999)
        } else {
            11000 + (idx as u32 % 899)
        };
    }
    out
}

pub fn sample_daily_note(uid: &str) -> DailyNote {
    DailyNote {
        uid: uid.to_string(),
        fetched_at: Utc::now(),
        current_resin: 148,
        max_resin: 200,
        resin_recovery_seconds: 52 * 60 + 20,
        current_home_coin: 6420,
        max_home_coin: 10000,
        home_coin_recovery_seconds: 39500,
        finished_task_num: 4,
        total_task_num: 4,
        extra_task_reward_received: false,
        current_expedition_num: 4,
        max_expedition_num: 5,
        remain_resin_discount: 1,
        resin_discount_limit: 3,
        transformer: TransformerInfo {
            obtained: true,
            reached: false,
            recovery_seconds: 2 * 86400 + 5 * 3600,
            obtain_num: 0,
        },
        expeditions: vec![
            ExpeditionInfo {
                status: "Finished".into(),
                remaining_time: 0,
            },
            ExpeditionInfo {
                status: "Finished".into(),
                remaining_time: 0,
            },
            ExpeditionInfo {
                status: "Ongoing".into(),
                remaining_time: 3200,
            },
            ExpeditionInfo {
                status: "Ongoing".into(),
                remaining_time: 6400,
            },
            ExpeditionInfo {
                status: "Ongoing".into(),
                remaining_time: 1900,
            },
        ],
        is_demo: true,
        partial: false,
    }
}
