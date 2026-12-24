use std::collections::BTreeMap;

use crate::models::{is_standard_five_star, GachaItem, Quality, SUMMARY_TYPES};

#[derive(Debug, Clone, PartialEq)]
pub struct FiveStarRecord {
    pub item_id: u32,
    pub name: String,
    pub pull: i32,
    /// 手动纠正优先，否则按常驻五星名单自动推断。
    pub is_up: bool,
    pub is_override: bool,
    pub time_label: String,
    pub item_id_key: i64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct WishSummary {
    pub query_type: u32,
    pub name: &'static str,
    pub total_pulls: i32,
    pub total_five: i32,
    pub total_four: i32,
    pub total_three: i32,
    pub pity_five: i32,
    pub pity_four: i32,
    pub hard_pity_five: i32,
    pub hard_pity_four: i32,
    pub min_five_pull: i32,
    pub max_five_pull: i32,
    pub avg_five_pull: f64,
    pub avg_up_five_pull: f64,
    pub avg_four_pull: f64,
    pub five_percent: f64,
    pub four_percent: f64,
    pub three_percent: f64,
    pub from_label: String,
    pub to_label: String,
    pub five_stars: Vec<FiveStarRecord>,
    /// UP 五星占全部五星的百分比。
    pub up_percent: f64,
    /// 连歪次数（用于捕获明光/大保底提示文案）。
    pub lose_streak: i32,
}

impl WishSummary {
    pub fn hard_pity_remaining(&self) -> i32 {
        (self.hard_pity_five - self.pity_five).max(0)
    }

    pub fn soft_pity_remaining(&self) -> i32 {
        // 角色/集录软保底约从 74 抽起，武器从 63 抽起
        let soft_start = if self.query_type == 302 { 63 } else { 74 };
        (soft_start - self.pity_five).max(0)
    }
}

#[derive(Debug, Clone, Default)]
pub struct Prediction {
    pub next_five_prob: f64,
    pub most_likely_pulls_left: i32,
    pub most_likely_prob: f64,
    /// 累计 50% 概率出金还需要多少抽（中位数剩余抽数）
    pub median_pulls_left: i32,
    /// 在 10 抽内出金的概率
    pub within_ten_prob: f64,
}

/// 按原神的软保底分布模型计算条件出金概率。
/// 在获取真实社区分布数据之前，使用公示基础概率 0.6%（角色）/0.7%（武器）+ 软保底递增模型。
pub fn predict_pulls(pity: i32, query_type: u32) -> Prediction {
    let threshold = if query_type == 302 { 80 } else { 90 };
    let soft_start = if query_type == 302 { 63 } else { 74 };
    let base = if query_type == 302 { 0.007 } else { 0.006 };

    // f[i] = 在第 i+1 抽首次出金的边际概率（未归一化截断密度）
    let mut marginal = vec![0.0_f64; threshold as usize];
    let mut survive = 1.0_f64;
    for i in 0..threshold as usize {
        let pull_no = i as i32 + 1;
        let p = if pull_no >= threshold {
            1.0
        } else if pull_no < soft_start {
            base
        } else {
            // 软保底区间线性爬升至 100%，与原神实际抽卡体验吻合
            let t = (pull_no - soft_start + 1) as f64 / (threshold - soft_start + 1) as f64;
            (base + (1.0 - base) * t.powf(1.35)).min(1.0)
        };
        let exact = survive * p;
        marginal[i] = exact;
        survive *= 1.0 - p;
    }

    let start = pity.clamp(0, threshold - 1) as usize;
    let rem = &marginal[start..];
    let total: f64 = rem.iter().sum();
    if total <= 0.0 {
        return Prediction::default();
    }
    let cond: Vec<f64> = rem.iter().map(|v| v / total).collect();
    let next_five_prob = cond[0];
    let (max_idx, &max_val) = cond
        .iter()
        .enumerate()
        .max_by(|a, b| a.1.partial_cmp(b.1).unwrap_or(std::cmp::Ordering::Equal))
        .unwrap_or((0, &0.0));
    let mut cum = 0.0;
    let mut median = cond.len() as i32;
    for (idx, p) in cond.iter().enumerate() {
        cum += p;
        if cum >= 0.5 {
            median = idx as i32 + 1;
            break;
        }
    }
    let within_ten: f64 = cond.iter().take(10).sum();
    Prediction {
        next_five_prob,
        most_likely_pulls_left: max_idx as i32 + 1,
        most_likely_prob: max_val,
        median_pulls_left: median,
        within_ten_prob: within_ten,
    }
}

/// 判断某条记录是否属于指定的汇总卡池（`301` 汇总合并 `301` 与 `400`；`2000` 汇总合并所有千星活动池）。
pub fn matches_summary(item: &GachaItem, summary_code: u32) -> bool {
    match summary_code {
        301 => matches!(item.query_type, 301),
        302 => matches!(item.query_type, 302),
        500 => matches!(item.query_type, 500),
        200 => matches!(item.query_type, 200),
        100 => matches!(item.query_type, 100),
        1000 => item.query_type == 1000,
        2000 => {
            matches!(item.query_type, 2000 | 20011 | 20012 | 20021 | 20022)
                || item.gacha_type == 2000
                || (20011..=20022).contains(&item.gacha_type)
        }
        _ => false,
    }
}

pub fn compute_summary(items: &[GachaItem], summary_code: u32, name: &'static str) -> WishSummary {
    let mut filtered: Vec<&GachaItem> = items
        .iter()
        .filter(|it| matches_summary(it, summary_code))
        .collect();
    filtered.sort_by_key(|it| (it.id, it.time.timestamp_millis()));

    let hard_pity_five = if summary_code == 302 { 80 } else { 90 };
    let hard_pity_four = if summary_code >= 1000 { 90 } else { 10 };

    let mut last_five = 0;
    let mut last_four = 0;
    let mut five_pulls: Vec<i32> = Vec::new();
    let mut four_pulls: Vec<i32> = Vec::new();
    let mut five_stars: Vec<FiveStarRecord> = Vec::new();

    let mut total_five = 0;
    let mut total_four = 0;
    let mut total_three = 0;
    let mut min_five = i32::MAX;

    for item in &filtered {
        last_five += 1;
        last_four += 1;
        match item.quality {
            Quality::Five => {
                total_five += 1;
                five_pulls.push(last_five);
                min_five = min_five.min(last_five);
                let auto_up = !is_standard_five_star(&item.name);
                let (is_up, is_override) = match item.is_up_override {
                    Some(v) => (v, true),
                    None => (auto_up, false),
                };
                five_stars.push(FiveStarRecord {
                    item_id: item.item_id,
                    name: item.name.clone(),
                    pull: last_five,
                    is_up,
                    is_override,
                    time_label: item.time.format("%Y-%m-%d %H:%M").to_string(),
                    item_id_key: item.id,
                });
                last_five = 0;
                last_four = 0;
            }
            Quality::Four => {
                total_four += 1;
                four_pulls.push(last_four);
                last_four = 0;
            }
            Quality::Three => {
                total_three += 1;
            }
            Quality::Unknown => {
                // 与原版一致：未知稀有度记录不重置计数器，仅列出提示
            }
        }
    }

    let avg = |v: &[i32]| {
        if v.is_empty() {
            0.0
        } else {
            v.iter().sum::<i32>() as f64 / v.len() as f64
        }
    };
    let up_five_pulls: Vec<i32> = {
        // 按大保底周期统计 UP 抽数
        let mut cycle = 0;
        let mut out = Vec::new();
        for it in &filtered {
            cycle += 1;
            if it.quality == Quality::Five {
                let is_up = item_up(it);
                if is_up {
                    out.push(cycle);
                }
                cycle = 0;
            }
        }
        out
    };

    let up_count = five_stars.iter().filter(|f| f.is_up).count();
    let mut lose_streak = 0;
    for f in five_stars.iter().rev() {
        if f.is_up {
            break;
        }
        lose_streak += 1;
    }

    let total = filtered.len() as i32;
    let pct = |n: i32| {
        if total == 0 {
            0.0
        } else {
            n as f64 * 100.0 / total as f64
        }
    };
    let from_label = filtered
        .first()
        .map(|i| i.time.format("%Y-%m-%d").to_string())
        .unwrap_or_default();
    let to_label = filtered
        .last()
        .map(|i| i.time.format("%Y-%m-%d").to_string())
        .unwrap_or_default();

    WishSummary {
        query_type: summary_code,
        name,
        total_pulls: total,
        total_five,
        total_four,
        total_three,
        pity_five: last_five,
        pity_four: last_four,
        hard_pity_five,
        hard_pity_four,
        min_five_pull: if total_five == 0 { 0 } else { min_five },
        max_five_pull: five_pulls.iter().copied().max().unwrap_or(0),
        avg_five_pull: avg(&five_pulls),
        avg_up_five_pull: avg(&up_five_pulls),
        avg_four_pull: avg(&four_pulls),
        five_percent: pct(total_five),
        four_percent: pct(total_four),
        three_percent: pct(total_three),
        from_label,
        to_label,
        five_stars,
        up_percent: if total_five == 0 {
            0.0
        } else {
            up_count as f64 * 100.0 / total_five as f64
        },
        lose_streak,
    }
}

fn item_up(item: &GachaItem) -> bool {
    item.is_up_override
        .unwrap_or_else(|| !is_standard_five_star(&item.name))
}

pub fn compute_all_summaries(items: &[GachaItem]) -> Vec<WishSummary> {
    SUMMARY_TYPES
        .iter()
        .map(|(code, name)| compute_summary(items, *code, name))
        .collect()
}

/// 稀有度抽数曲线（每个五星的累计出金抽数），供画布折线图使用。
pub fn pity_history_points(summary: &WishSummary) -> Vec<(i32, bool)> {
    summary
        .five_stars
        .iter()
        .map(|f| (f.pull, f.is_up))
        .collect()
}

/// 按自然月聚合抽数，用于月度抽卡热力图/柱状图。
pub fn monthly_pull_counts(items: &[GachaItem]) -> Vec<(String, i32)> {
    let mut map: BTreeMap<String, i32> = BTreeMap::new();
    for it in items {
        let key = it.time.format("%Y-%m").to_string();
        *map.entry(key).or_insert(0) += 1;
    }
    map.into_iter().collect()
}
