//! 游戏官方公告与前瞻直播兑换码（复刻原版 AnnouncementService，无需 Cookie 即可拉取）。

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::error::{AppError, AppResult};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AnnouncementItem {
    pub id: i64,
    pub title: String,
    pub subtitle: String,
    pub banner: String,
    pub type_label: String,
    pub tag_label: String,
    pub start_time: String,
    pub end_time: String,
    pub type_id: i32,
}

fn clean_region(region: &str, is_oversea: bool) -> &'static str {
    let r = region.trim();
    if is_oversea {
        match r {
            "os_usa" | "os_euro" | "os_asia" | "os_cht" => {
                // 保持 'static 引用
                match r {
                    "os_usa" => "os_usa",
                    "os_euro" => "os_euro",
                    "os_cht" => "os_cht",
                    _ => "os_asia",
                }
            }
            _ => "os_asia",
        }
    } else {
        match r {
            "cn_qd01" => "cn_qd01",
            _ => "cn_gf01",
        }
    }
}

fn base_url(is_oversea: bool) -> &'static str {
    if is_oversea {
        "https://sg-hk4e-api.hoyoverse.com/common/hk4e_global/announcement/api/"
    } else {
        "https://hk4e-ann-api.mihoyo.com/common/hk4e_cn/announcement/api/"
    }
}

fn biz_param(is_oversea: bool) -> &'static str {
    if is_oversea {
        "hk4e_global"
    } else {
        "hk4e_cn"
    }
}

fn ann_query(region: &str, is_oversea: bool) -> String {
    let biz = biz_param(is_oversea);
    let reg = clean_region(region, is_oversea);
    format!("game=hk4e&game_biz={biz}&lang=zh-cn&bundle_id={biz}&platform=pc&region={reg}&level=55&uid=100000000")
}

pub fn fetch_announcements(region: &str, is_oversea: bool) -> AppResult<Vec<AnnouncementItem>> {
    fetch_announcements_from(region, is_oversea, base_url(is_oversea))
}

pub fn fetch_announcements_from(
    region: &str,
    is_oversea: bool,
    base: &str,
) -> AppResult<Vec<AnnouncementItem>> {
    let client = reqwest::blocking::Client::builder()
        .timeout(std::time::Duration::from_secs(15))
        .user_agent("Mozilla/5.0 (Windows NT 10.0; Win64; x64)")
        .build()?;
    let url = format!(
        "{}/getAnnList?{}",
        base.trim_end_matches('/'),
        ann_query(region, is_oversea)
    );
    let resp = client.get(&url).send()?;
    let json: Value = resp.json()?;
    let retcode = json.get("retcode").and_then(|v| v.as_i64()).unwrap_or(-999);
    if retcode != 0 {
        return Err(AppError::Api {
            code: retcode as i32,
            msg: json
                .get("message")
                .and_then(|m| m.as_str())
                .unwrap_or("获取公告失败")
                .to_string(),
        });
    }

    let data = &json["data"];
    let mut out = Vec::new();
    if let Some(groups) = data.get("list").and_then(|v| v.as_array()) {
        for group in groups {
            let group_type_id = group.get("type_id").and_then(|v| v.as_i64()).unwrap_or(0) as i32;
            let group_label = group
                .get("type_label")
                .and_then(|v| v.as_str())
                .unwrap_or("公告")
                .to_string();
            if let Some(items) = group.get("list").and_then(|v| v.as_array()) {
                for it in items {
                    let id_str = it
                        .get("ann_id")
                        .and_then(|v| v.as_str())
                        .unwrap_or("0")
                        .to_string();
                    let id_num = it.get("ann_id").and_then(|v| v.as_i64()).unwrap_or(0);
                    let id = if id_num != 0 {
                        id_num
                    } else {
                        id_str.parse().unwrap_or(0)
                    };
                    let label = it
                        .get("type_label")
                        .and_then(|v| v.as_str())
                        .filter(|s| !s.is_empty())
                        .unwrap_or(&group_label)
                        .to_string();
                    let t_str = it.get("type").and_then(|v| v.as_str()).unwrap_or("");
                    let t_num = it.get("type").and_then(|v| v.as_i64()).unwrap_or(0) as i32;
                    let type_id = if t_num != 0 {
                        t_num
                    } else {
                        t_str.parse().unwrap_or(group_type_id)
                    };
                    out.push(AnnouncementItem {
                        id,
                        title: it
                            .get("title")
                            .and_then(|v| v.as_str())
                            .unwrap_or("")
                            .to_string(),
                        subtitle: it
                            .get("subtitle")
                            .and_then(|v| v.as_str())
                            .unwrap_or("")
                            .to_string(),
                        banner: it
                            .get("banner")
                            .and_then(|v| v.as_str())
                            .unwrap_or("")
                            .to_string(),
                        type_label: label,
                        tag_label: it
                            .get("tag_label")
                            .and_then(|v| v.as_str())
                            .unwrap_or("")
                            .to_string(),
                        start_time: it
                            .get("start_time")
                            .and_then(|v| v.as_str())
                            .unwrap_or("")
                            .to_string(),
                        end_time: it
                            .get("end_time")
                            .and_then(|v| v.as_str())
                            .unwrap_or("")
                            .to_string(),
                        type_id,
                    });
                }
            }
        }
    }
    out.sort_by(|a, b| b.start_time.cmp(&a.start_time));
    Ok(out)
}

pub fn fetch_announcement_html(ann_id: i64, region: &str, is_oversea: bool) -> AppResult<String> {
    fetch_announcement_html_from(ann_id, region, is_oversea, base_url(is_oversea))
}

pub fn fetch_announcement_html_from(
    ann_id: i64,
    region: &str,
    is_oversea: bool,
    base: &str,
) -> AppResult<String> {
    let client = reqwest::blocking::Client::builder()
        .timeout(std::time::Duration::from_secs(15))
        .user_agent("Mozilla/5.0 (Windows NT 10.0; Win64; x64)")
        .build()?;
    let url = format!(
        "{}/getAnnContent?{}&ann_id={ann_id}",
        base.trim_end_matches('/'),
        ann_query(region, is_oversea)
    );
    let resp = client.get(&url).send()?;
    let json: Value = resp.json()?;
    let retcode = json.get("retcode").and_then(|v| v.as_i64()).unwrap_or(-999);
    if retcode != 0 {
        return Err(AppError::Api {
            code: retcode as i32,
            msg: json
                .get("message")
                .and_then(|m| m.as_str())
                .unwrap_or("获取公告正文失败")
                .to_string(),
        });
    }
    let data = json.get("data");
    // 现网 getAnnContent 忽略 ann_id，返回 data.list 全量公告正文，需要按 ann_id 匹配；
    // 部分渠道/旧格式仍返回 data.content，优先兼容。
    if let Some(content) = data
        .and_then(|d| d.get("content"))
        .and_then(|c| c.as_str())
        .filter(|c| !c.is_empty())
    {
        return Ok(content.to_string());
    }
    if let Some(items) = data.and_then(|d| d.get("list")).and_then(|v| v.as_array()) {
        for it in items {
            let id = it
                .get("ann_id")
                .and_then(|v| v.as_i64())
                .or_else(|| {
                    it.get("ann_id")
                        .and_then(|v| v.as_str())
                        .and_then(|s| s.parse::<i64>().ok())
                })
                .unwrap_or(0);
            if id == ann_id {
                return Ok(it
                    .get("content")
                    .and_then(|c| c.as_str())
                    .unwrap_or("")
                    .to_string());
            }
        }
        return Err(AppError::Parse(format!(
            "公告正文列表中没有 ann_id={ann_id}"
        )));
    }
    Err(AppError::Parse("公告正文响应缺少 content/list 字段".into()))
}

/// 轻量 HTML 转纯文本：移除 script/style，把常见块级标签转换为换行，解码常见实体。
pub fn html_to_text(html: &str) -> String {
    // 先去掉 script 和 style 块
    let mut s = String::with_capacity(html.len());
    let mut rest = html;
    loop {
        let lower = rest.to_lowercase();
        let script_pos = lower.find("<script").and_then(|sp| {
            lower[sp..]
                .find("</script>")
                .map(|ep| (sp, sp + ep + "</script>".len()))
        });
        let style_pos = lower.find("<style").and_then(|sp| {
            lower[sp..]
                .find("</style>")
                .map(|ep| (sp, sp + ep + "</style>".len()))
        });
        let next = match (script_pos, style_pos) {
            (Some(a), Some(b)) => Some(if a.0 < b.0 { a } else { b }),
            (Some(a), None) => Some(a),
            (None, Some(b)) => Some(b),
            (None, None) => None,
        };
        match next {
            Some((start, end)) => {
                s.push_str(&rest[..start]);
                rest = &rest[end..];
            }
            None => {
                s.push_str(rest);
                break;
            }
        }
    }

    let mut out = String::new();
    let mut chars = s.chars().peekable();
    while let Some(ch) = chars.next() {
        if ch == '<' {
            let mut tag = String::new();
            for c in chars.by_ref() {
                if c == '>' {
                    break;
                }
                tag.push(c);
            }
            let tag_l = tag.trim().to_lowercase();
            let block = tag_l.starts_with("p")
                || tag_l.starts_with("br")
                || tag_l.starts_with("div")
                || tag_l.starts_with("li")
                || tag_l.starts_with("tr")
                || tag_l.starts_with("h1")
                || tag_l.starts_with("h2")
                || tag_l.starts_with("h3")
                || tag_l.starts_with("h4");
            if block {
                out.push('\n');
            }
        } else if ch == '&' {
            let mut ent = String::new();
            for c in chars.by_ref() {
                if c == ';' {
                    break;
                }
                if ent.len() > 12 {
                    break;
                }
                ent.push(c);
            }
            match ent.as_str() {
                "nbsp" => out.push(' '),
                "amp" => out.push('&'),
                "lt" => out.push('<'),
                "gt" => out.push('>'),
                "quot" => out.push('"'),
                e if e.starts_with("#") => {
                    if let Ok(code) = e[1..].parse::<u32>() {
                        if let Some(c) = char::from_u32(code) {
                            out.push(c);
                        }
                    }
                }
                _ => {
                    out.push('&');
                    out.push_str(&ent);
                    out.push(';');
                }
            }
        } else {
            out.push(ch);
        }
    }

    // 公告正文中会用转义实体包裹 `<t class="t_lc">` 时间标签，解码后需要作为标签剔除
    let out = strip_t_tags(&out);

    // 折叠连续空行
    let mut clean = String::new();
    let mut blank_count = 0;
    for line in out.lines() {
        let t = line.trim();
        if t.is_empty() {
            blank_count += 1;
            if blank_count <= 1 {
                clean.push('\n');
            }
        } else {
            blank_count = 0;
            clean.push_str(t);
            clean.push('\n');
        }
    }
    clean.trim().to_string()
}

/// 剔除转义解码后残留的 `<t ...>` / `</t>` 标签（miHoYo 公告时间标签），保留其余文字。
fn strip_t_tags(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(pos) = rest.find('<') {
        out.push_str(&rest[..pos]);
        let after = &rest[pos..];
        if let Some(close) = after.find('>') {
            let inner = after[1..close].trim_start_matches('/').trim_start();
            let name: String = inner
                .chars()
                .take_while(|c| c.is_ascii_alphanumeric())
                .collect();
            if name.eq_ignore_ascii_case("t") {
                rest = &after[close + 1..];
                continue;
            }
        }
        out.push('<');
        rest = &after[1..];
    }
    out.push_str(rest);
    out
}

pub fn fetch_livestream_codes() -> AppResult<Vec<String>> {
    let client = reqwest::blocking::Client::builder()
        .timeout(std::time::Duration::from_secs(10))
        .build()?;
    let now = chrono::Utc::now().timestamp();
    let url = format!("https://api-takumi-static.mihoyo.com/event/miyolive/refreshCode?time={now}");
    let resp = client.get(&url).send()?;
    let json: Value = resp.json()?;
    if json.get("retcode").and_then(|v| v.as_i64()) != Some(0) {
        return Ok(Vec::new());
    }
    let data = &json["data"];
    for key in ["code_list", "codes"] {
        if let Some(arr) = data.get(key).and_then(|v| v.as_array()) {
            let list: Vec<String> = arr
                .iter()
                .filter_map(|v| v.as_str().map(|s| s.to_string()))
                .filter(|s| !s.trim().is_empty())
                .collect();
            if !list.is_empty() {
                return Ok(list);
            }
        }
    }
    Ok(Vec::new())
}

pub fn demo_announcements() -> Vec<AnnouncementItem> {
    vec![
        AnnouncementItem {
            id: 22057,
            title: "「她所眷爱的世界」版本更新说明".into(),
            subtitle: "全新地区、角色与剧情开放".into(),
            banner: String::new(),
            type_label: "版本更新".into(),
            tag_label: "重要".into(),
            start_time: "2026-12-16 07:00:00".into(),
            end_time: "2027-01-27 06:00:00".into(),
            type_id: 2,
        },
        AnnouncementItem {
            id: 22058,
            title: "「活动祈愿」概率UP说明".into(),
            subtitle: "限定角色与武器祈愿开启".into(),
            banner: String::new(),
            type_label: "活动公告".into(),
            tag_label: String::new(),
            start_time: "2026-12-16 10:00:00".into(),
            end_time: "2027-01-06 17:59:00".into(),
            type_id: 3,
        },
        AnnouncementItem {
            id: 22059,
            title: "深境螺旋祝福与怪物配置更新预告".into(),
            subtitle: "第九至十二层地脉异常调整".into(),
            banner: String::new(),
            type_label: "游戏公告".into(),
            tag_label: String::new(),
            start_time: "2026-12-10 12:00:00".into(),
            end_time: String::new(),
            type_id: 1,
        },
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn html_to_text_strips_scripts_and_keeps_paragraphs() {
        let html = "<div><script>alert('x')</script><h2>标题</h2><p>第一段&nbsp;文字</p><p>第二段 &amp; 符号</p></div>";
        let txt = html_to_text(html);
        assert!(!txt.contains("alert"));
        assert!(txt.contains("标题"));
        assert!(txt.contains("第一段 文字"));
        assert!(txt.contains("第二段 & 符号"));
    }

    #[test]
    fn html_to_text_strips_escaped_t_time_tags() {
        let html = "<p>活动时间：&lt;t class=\"t_lc\" contenteditable=\"false\"&gt;<span>2026/12/28 12:00</span>&lt;/t&gt; ~ &lt;t class=\"t_lc\" contenteditable=\"false\"&gt;2027/01/15 03:59&lt;/t&gt;</p>";
        let txt = html_to_text(html);
        assert!(
            !txt.contains("<t"),
            "escaped t tags must be stripped: {txt}"
        );
        assert!(
            !txt.contains("contenteditable"),
            "tag attributes must be stripped: {txt}"
        );
        assert!(txt.contains("2026/12/28 12:00"));
        assert!(txt.contains("2027/01/15 03:59"));
    }
}
