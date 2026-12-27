//! 深境螺旋往期排期与本地缓存的回归测试。

use chrono::{DateTime, FixedOffset, TimeZone};
use serde_json::json;
use snap_ana::game_record::{
    parse_abyss, spiral_abyss_schedule, spiral_abyss_schedule_id_for, spiral_abyss_schedules,
};
use snap_ana::storage::Database;

fn tz() -> FixedOffset {
    FixedOffset::east_opt(8 * 3600).unwrap()
}

fn dt(y: i32, m: u32, d: u32, h: u32, min: u32) -> DateTime<FixedOffset> {
    tz().with_ymd_and_hms(y, m, d, h, min, 0).single().unwrap()
}

#[test]
fn spiral_abyss_schedules_follow_game_reset_cadence() {
    // 2020-07-01 04:00 为第 1 期，早期每半月一期
    assert_eq!(spiral_abyss_schedule_id_for(dt(2020, 7, 1, 4, 0)), 1);
    assert_eq!(spiral_abyss_schedule_id_for(dt(2020, 7, 1, 3, 59)), 1);
    assert_eq!(spiral_abyss_schedule_id_for(dt(2020, 7, 16, 4, 0)), 2);
    assert_eq!(spiral_abyss_schedule_id_for(dt(2024, 6, 1, 4, 0)), 95);

    // 2024-06-16 04:00 为第 96 期，此后每月 16 日 04:00 一期
    assert_eq!(spiral_abyss_schedule_id_for(dt(2024, 6, 16, 3, 59)), 95);
    assert_eq!(spiral_abyss_schedule_id_for(dt(2024, 6, 16, 4, 0)), 96);
    assert_eq!(spiral_abyss_schedule_id_for(dt(2024, 7, 1, 12, 0)), 96);
    assert_eq!(spiral_abyss_schedule_id_for(dt(2024, 7, 16, 4, 0)), 97);
    assert_eq!(spiral_abyss_schedule_id_for(dt(2026, 11, 16, 4, 0)), 125);
    assert_eq!(spiral_abyss_schedule_id_for(dt(2027, 1, 16, 4, 0)), 127);

    let s1 = spiral_abyss_schedule(1);
    assert_eq!(s1.start_time, "2020-07-01 04:00");
    assert_eq!(s1.end_time, "2020-07-16 03:59");
    let s96 = spiral_abyss_schedule(96);
    assert_eq!(s96.start_time, "2024-06-16 04:00");
    assert_eq!(s96.end_time, "2024-07-16 03:59");
    let s125 = spiral_abyss_schedule(125);
    assert_eq!(s125.start_time, "2026-11-16 04:00");
    assert_eq!(s125.end_time, "2026-12-16 03:59");

    let schedules = spiral_abyss_schedules(dt(2026, 12, 27, 12, 0));
    assert_eq!(schedules.len(), 126);
    assert_eq!(schedules.first().unwrap().schedule_id, 1);
    let last = schedules.last().unwrap();
    assert_eq!(last.schedule_id, 126);
    assert_eq!(last.start_time, "2026-12-16 04:00");
    assert_eq!(last.end_time, "2027-01-16 03:59");
}

#[test]
fn parse_abyss_reads_schedule_id_and_cache_is_per_uid() {
    let report = parse_abyss(
        &json!({
            "schedule_id": 125,
            "start_time": 1763236800i64,
            "end_time": 1765828800i64,
            "total_battle_times": 12,
            "total_win_times": 10,
            "max_floor": "12-3",
            "total_star": 33,
            "floors": []
        }),
        2,
    )
    .unwrap();
    assert_eq!(report.schedule_id, 125);
    assert_eq!(report.total_star, 33);

    let older = parse_abyss(
        &json!({
            "schedule_id": 124,
            "total_star": 30,
            "floors": []
        }),
        1,
    )
    .unwrap();

    let db = Database::in_memory().unwrap();
    db.save_spiral_abyss_report("100000001", &report).unwrap();
    db.save_spiral_abyss_report("100000001", &older).unwrap();
    db.save_spiral_abyss_report("100000002", &older).unwrap();

    let loaded = db.load_spiral_abyss_reports("100000001").unwrap();
    assert_eq!(
        loaded.iter().map(|r| r.schedule_id).collect::<Vec<_>>(),
        vec![124, 125]
    );
    assert_eq!(loaded[1].total_star, 33);

    let other = db.load_spiral_abyss_reports("100000002").unwrap();
    assert_eq!(other.len(), 1);
    assert_eq!(other[0].schedule_id, 124);
    assert!(db.load_spiral_abyss_reports("").unwrap().is_empty());
}
