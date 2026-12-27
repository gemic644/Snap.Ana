//! 游戏远程版本查询：米哈游启动器（HoYoPlay）`getGameBranches` 接口，无需登录。
//!
//! 只读取版本号，用于界面展示与「更新游戏 / 预下载」按钮的启用判断；
//! 修复 / 更新 / 预下载本身仍由官方启动器执行。

use std::cmp::Ordering;
use std::time::Duration;

use serde::Deserialize;

use crate::error::{AppError, AppResult};
use crate::launcher::LaunchSchemeKind;

/// 启动器接口返回的版本信息。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RemoteGameVersions {
    /// 正式分支当前版本（`main.tag`）。
    pub latest: Option<String>,
    /// 预下载分支版本（`pre_download.tag`），未开放预下载时为 `None`。
    pub predownload: Option<String>,
}

/// 远程版本的获取状态：界面据此展示「最新版本」并决定更新 / 预下载按钮是否可用。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum RemoteVersionState {
    /// 尚未获取（离线，或页面还没发起过查询）。
    #[default]
    Unknown,
    Loading,
    Loaded(RemoteGameVersions),
    Failed(String),
}

impl RemoteVersionState {
    /// 已取到的版本；未取到时为 `None`（更新 / 预下载均视为不可用）。
    pub fn loaded(&self) -> Option<&RemoteGameVersions> {
        match self {
            Self::Loaded(v) => Some(v),
            _ => None,
        }
    }
}

#[derive(Deserialize)]
struct BranchesResponse {
    retcode: i64,
    #[serde(default)]
    message: String,
    data: Option<BranchData>,
}

#[derive(Deserialize)]
struct BranchData {
    #[serde(default)]
    game_branches: Vec<GameBranch>,
}

#[derive(Deserialize)]
struct GameBranch {
    game: GameRef,
    main: Option<Branch>,
    pre_download: Option<Branch>,
}

#[derive(Deserialize)]
struct GameRef {
    id: String,
}

#[derive(Deserialize)]
struct Branch {
    tag: String,
}

/// 查询指定服务器的远程版本（阻塞网络请求，请在后台线程调用）。
pub fn fetch_remote_versions(scheme: LaunchSchemeKind) -> AppResult<RemoteGameVersions> {
    let root = scheme
        .hyp_api_root()
        .ok_or_else(|| AppError::InvalidInput("云·原神没有本地游戏版本信息".into()))?;
    fetch_remote_versions_from(scheme, root)
}

/// 使用指定接口根地址查询（测试可指向本地模拟服务器）。
pub fn fetch_remote_versions_from(
    scheme: LaunchSchemeKind,
    api_root: &str,
) -> AppResult<RemoteGameVersions> {
    let launcher_id = scheme
        .launcher_id()
        .ok_or_else(|| AppError::InvalidInput("云·原神没有本地游戏版本信息".into()))?;
    let game_id = scheme
        .game_id()
        .ok_or_else(|| AppError::InvalidInput("云·原神没有本地游戏版本信息".into()))?;
    let url = format!(
        "{}/hyp/hyp-connect/api/getGameBranches?game_ids[]={game_id}&launcher_id={launcher_id}",
        api_root.trim_end_matches('/')
    );

    let client = reqwest::blocking::Client::builder()
        .timeout(Duration::from_secs(20))
        .user_agent(format!("Snap.Ana/{}", crate::VERSION))
        .build()?;
    let resp = client.get(&url).send()?;
    if !resp.status().is_success() {
        return Err(AppError::Network(format!(
            "版本接口返回 HTTP {}",
            resp.status()
        )));
    }
    let body: BranchesResponse = resp
        .json()
        .map_err(|e| AppError::Parse(format!("解析版本接口响应失败：{e}")))?;
    if body.retcode != 0 {
        return Err(AppError::Api {
            code: body.retcode as i32,
            msg: body.message,
        });
    }
    let branch = body
        .data
        .and_then(|d| d.game_branches.into_iter().find(|b| b.game.id == game_id))
        .ok_or_else(|| AppError::InvalidInput("版本接口未返回该游戏的分支信息".into()))?;
    Ok(RemoteGameVersions {
        latest: branch.main.map(|m| m.tag),
        predownload: branch.pre_download.map(|p| p.tag),
    })
}

/// 解析 `X.Y[.Z[.W]]` 形式版本号为四段数值（缺失段按 0 计）；不是该形式时返回 `None`。
fn parse_version(text: &str) -> Option<[u64; 4]> {
    let mut out = [0u64; 4];
    let mut count = 0usize;
    for part in text.trim().split('.') {
        if count == out.len() || part.is_empty() || !part.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        out[count] = part.parse().ok()?;
        count += 1;
    }
    // 与 .NET `Version.TryParse` 一致：至少两段
    (count >= 2).then_some(out)
}

/// 比较 `X.Y[.Z[.W]]` 形式版本号；任一无法解析时返回 `None`（视为无法比较，不启用更新 / 预下载）。
pub fn compare_versions(a: &str, b: &str) -> Option<Ordering> {
    Some(parse_version(a)?.cmp(&parse_version(b)?))
}

/// 推断本地安装版本（与原版 `GameInstallationInfo.InstalledVersion` 的规则一致）：
/// 两个来源一致、或其中一个缺失时取有效值；两者冲突或任一存在但无法解析时为 `None`，
/// 此时不应据此判断是否有更新。
pub fn infer_installed_version(config: Option<&str>, script: Option<&str>) -> Option<String> {
    let config = config.map(str::trim);
    let script = script.map(str::trim);
    match (
        config.and_then(parse_version),
        script.and_then(parse_version),
    ) {
        (Some(c), Some(s)) => (c == s).then(|| config.unwrap_or_default().to_string()),
        (Some(_), None) if script.is_none() => config.map(str::to_string),
        (None, Some(_)) if config.is_none() => script.map(str::to_string),
        _ => None,
    }
}

impl RemoteGameVersions {
    /// 是否存在可用的游戏更新（与原版 `IsUpdateAvailable` 一致：本地与最新版本均可解析且本地更低）。
    pub fn has_update(&self, local: Option<&str>) -> bool {
        self.is_newer_than(local, self.latest.as_deref())
    }

    /// 是否开放预下载（与原版 `IsPredownloadButtonEnabled` 的版本条件一致：本地低于预下载版本）。
    pub fn has_predownload(&self, local: Option<&str>) -> bool {
        self.is_newer_than(local, self.predownload.as_deref())
    }

    fn is_newer_than(&self, local: Option<&str>, remote: Option<&str>) -> bool {
        matches!((local, remote), (Some(l), Some(r)) if compare_versions(l, r) == Some(Ordering::Less))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn versions(latest: Option<&str>, predownload: Option<&str>) -> RemoteGameVersions {
        RemoteGameVersions {
            latest: latest.map(str::to_string),
            predownload: predownload.map(str::to_string),
        }
    }

    #[test]
    fn compares_dotted_versions_numerically() {
        assert_eq!(compare_versions("7.3.0", "7.4.0"), Some(Ordering::Less));
        assert_eq!(compare_versions("7.10.0", "7.9.0"), Some(Ordering::Greater));
        assert_eq!(compare_versions("7.3.0", "7.3.0"), Some(Ordering::Equal));
        assert_eq!(compare_versions("7.3", "7.3.0"), Some(Ordering::Equal));
        assert_eq!(
            compare_versions("7.3.0.1", "7.3.0"),
            Some(Ordering::Greater)
        );
        assert_eq!(compare_versions("7", "7.0.0"), None);
        assert_eq!(compare_versions("", "7.3.0"), None);
        assert_eq!(compare_versions("7.3.0-beta", "7.3.0"), None);
        assert_eq!(compare_versions("7.3.0", "7.3.0.0.1"), None);
    }

    #[test]
    fn availability_requires_both_versions_and_a_lower_local_one() {
        assert!(versions(Some("7.4.0"), None).has_update(Some("7.3.0")));
        assert!(!versions(Some("7.4.0"), None).has_update(Some("7.4.0")));
        assert!(!versions(Some("7.4.0"), None).has_update(Some("7.5.0")));
        assert!(!versions(Some("7.4.0"), None).has_update(None));
        assert!(!versions(None, None).has_update(Some("7.3.0")));

        assert!(versions(None, Some("7.4.0")).has_predownload(Some("7.3.0")));
        assert!(!versions(None, Some("7.4.0")).has_predownload(Some("7.4.0")));
        assert!(!versions(None, None).has_predownload(Some("7.3.0")));
    }

    #[test]
    fn installed_version_needs_consistent_sources() {
        assert_eq!(
            infer_installed_version(Some("7.3.0"), Some("7.3.0")).as_deref(),
            Some("7.3.0")
        );
        assert_eq!(
            infer_installed_version(Some("7.3.0"), None).as_deref(),
            Some("7.3.0")
        );
        assert_eq!(
            infer_installed_version(None, Some("7.3.0")).as_deref(),
            Some("7.3.0")
        );
        // 两个来源冲突、或存在但无法解析：不能当作本地版本
        assert_eq!(infer_installed_version(Some("7.3.0"), Some("7.2.0")), None);
        assert_eq!(infer_installed_version(Some("7.3.0"), Some("bad")), None);
        assert_eq!(infer_installed_version(Some("bad"), Some("7.3.0")), None);
        assert_eq!(infer_installed_version(None, None), None);
    }
}
