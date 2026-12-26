//! 米游社每日签到与签到奖励查询（复刻原版 SignInService）。
//!
//! 复用 `HoyolabAccount::signin_request`（Gen1 DS + LK2 盐 + CookieToken），
//! 处理已签到幂等、Geetest 风险码拦截提示与签到奖励预览。

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::error::{AppError, AppResult};
use crate::hoyolab::{HoyolabAccount, SignInAction};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SignInAward {
    pub day: i32,
    pub name: String,
    pub count: i32,
    pub icon: String,
    pub received: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SignInStatus {
    pub uid: String,
    pub total_sign_day: i32,
    pub today_is_sign: bool,
    pub month: String,
    pub awards: Vec<SignInAward>,
    pub resign_available: i32,
    pub message: String,
    pub is_demo: bool,
}

fn as_i64(v: Option<&Value>) -> i64 {
    match v {
        Some(Value::Number(n)) => n.as_i64().unwrap_or(0),
        Some(Value::String(s)) => s.trim().parse().unwrap_or(0),
        _ => 0,
    }
}

pub fn query_sign_in(acc: &HoyolabAccount) -> AppResult<SignInStatus> {
    query_sign_in_with_base(acc, None)
}

pub fn query_sign_in_with_base(
    acc: &HoyolabAccount,
    base: Option<&str>,
) -> AppResult<SignInStatus> {
    let client = acc.client()?;
    let info = acc.signin_request_with_base(&client, base, SignInAction::Info)?;
    let total_sign_day = as_i64(info.get("total_sign_day")) as i32;
    let today_is_sign = info
        .get("is_sign")
        .and_then(|v| v.as_bool())
        .unwrap_or(false);
    let month = info
        .get("month")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();

    // 奖励列表来自 Home 接口（失败不阻断核心状态显示）
    let mut awards = Vec::new();
    if let Ok(home) = acc.signin_request_with_base(&client, base, SignInAction::Home) {
        if let Some(arr) = home.get("awards").and_then(|v| v.as_array()) {
            for (idx, item) in arr.iter().enumerate() {
                let name = item
                    .get("name")
                    .and_then(|v| v.as_str())
                    .unwrap_or("奖励")
                    .to_string();
                let count = as_i64(item.get("cnt").or_else(|| item.get("count"))) as i32;
                let icon = item
                    .get("icon")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .to_string();
                let day = (idx + 1) as i32;
                awards.push(SignInAward {
                    day,
                    name,
                    count: if count > 0 { count } else { 1 },
                    icon,
                    received: day <= total_sign_day,
                });
            }
        }
    }

    Ok(SignInStatus {
        uid: acc.uid.clone(),
        total_sign_day,
        today_is_sign,
        month,
        awards,
        resign_available: 0,
        message: if today_is_sign {
            "今日已签到".to_string()
        } else {
            "今日尚未签到".to_string()
        },
        is_demo: false,
    })
}

pub fn perform_sign_in(acc: &HoyolabAccount) -> AppResult<(SignInStatus, String)> {
    perform_sign_in_with_base(acc, None)
}

pub fn perform_sign_in_with_base(
    acc: &HoyolabAccount,
    base: Option<&str>,
) -> AppResult<(SignInStatus, String)> {
    let client = acc.client()?;
    let pre = query_sign_in_with_base(acc, base)?;
    if pre.today_is_sign {
        return Ok((pre, "今日已签到，无需重复领取".to_string()));
    }

    let res = acc.signin_request_with_base(&client, base, SignInAction::Sign)?;
    let gt = res.get("gt").and_then(|v| v.as_str()).unwrap_or("");
    let challenge = res.get("challenge").and_then(|v| v.as_str()).unwrap_or("");
    let risk_code = as_i64(res.get("risk_code"));
    let success = as_i64(res.get("success"));

    if !gt.is_empty() || !challenge.is_empty() || risk_code != 0 || (success != 0 && success != 1) {
        return Err(AppError::Api {
            code: risk_code as i32,
            msg: format!(
                "触发米游社 Geetest 安全验证（RiskCode {risk_code}）：请在浏览器登录米游社完成一次手动签到或人机验证后再试"
            ),
        });
    }

    // 签到请求后稍作延迟再查询最新天数（米游社部分节点异步刷新）
    if base.is_none() {
        std::thread::sleep(std::time::Duration::from_millis(500));
    }
    let mut after = query_sign_in_with_base(acc, base)?;
    let msg = if after.today_is_sign {
        "签到成功！原石与每日奖励已发放到游戏邮箱".to_string()
    } else {
        "已提交签到请求，请稍后刷新查看（如未生效请检查是否触发风控）".to_string()
    };
    after.message = msg.clone();
    Ok((after, msg))
}

pub fn demo_sign_in() -> SignInStatus {
    let templates: [(&str, i32); 30] = [
        ("原石", 60),
        ("冒险家的经验", 5),
        ("精锻用魔矿", 4),
        ("摩拉", 20000),
        ("原石", 60),
        ("大英雄的经验", 3),
        ("精锻用良矿", 6),
        ("摩拉", 20000),
        ("北陆原胚之匣", 1),
        ("原石", 100),
        ("原石", 60),
        ("冒险家的经验", 5),
        ("精锻用魔矿", 4),
        ("摩拉", 20000),
        ("脆弱树脂", 1),
        ("原石", 60),
        ("大英雄的经验", 3),
        ("精锻用良矿", 6),
        ("摩拉", 20000),
        ("相遇之缘", 1),
        ("原石", 60),
        ("冒险家的经验", 5),
        ("精锻用魔矿", 4),
        ("摩拉", 20000),
        ("脆弱树脂", 1),
        ("原石", 60),
        ("大英雄的经验", 4),
        ("摩拉", 20000),
        ("纠缠之缘", 1),
        ("原石", 100),
    ];
    let awards = templates
        .iter()
        .enumerate()
        .map(|(i, (name, cnt))| {
            let day = (i + 1) as i32;
            SignInAward {
                day,
                name: name.to_string(),
                count: *cnt,
                icon: String::new(),
                received: day <= 22,
            }
        })
        .collect();

    SignInStatus {
        uid: "123456789".into(),
        total_sign_day: 22,
        today_is_sign: true,
        month: chrono::Local::now().format("%m").to_string(),
        awards,
        resign_available: 2,
        message: "今日已签到（演示数据）".into(),
        is_demo: true,
    }
}
