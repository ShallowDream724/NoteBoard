//! Selects releases and their installer metadata using the app version and release channel.
use super::staging::{self, Installer};
use serde::{Deserialize, Serialize};
use std::time::Duration;

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
#[serde(rename_all = "camelCase")]
pub struct UpdateCheckResult {
    // 当前运行程序版本号
    pub current_version: String,
    // 远程 GitHub 最新发布版本号
    pub latest_version: String,
    // Release 标题名称
    pub release_name: Option<String>,
    // Release 页面 URL
    pub release_url: String,
    // 发布时间 ISO8601 字符串
    pub published_at: Option<String>,
    // 是否检测到可用新版本
    pub update_available: bool,
    // 安装包文件名（如 NoteBoard_0.2.0_x64-setup.exe）
    pub installer_asset_name: Option<String>,
    // 安装包直接下载链接
    pub installer_download_url: Option<String>,
    // 安装包文件大小（字节数）
    pub installer_size: Option<u64>,
    // Release 更新日志正文说明
    pub release_body: Option<String>,
}

// GitHub Release 响应实体定义
#[derive(Debug, Deserialize)]
struct GitHubReleaseResponse {
    tag_name: String,
    name: Option<String>,
    html_url: String,
    published_at: Option<String>,
    body: Option<String>,
    #[serde(default)]
    assets: Vec<GitHubReleaseAsset>,
    #[serde(default)]
    draft: bool,
    #[serde(default)]
    prerelease: bool,
}

#[derive(Deserialize)]
#[serde(untagged)]
enum ReleaseFeed {
    Latest(GitHubReleaseResponse),
    List(Vec<GitHubReleaseResponse>),
}

// GitHub Release 单个资产定义
#[derive(Debug, Deserialize)]
struct GitHubReleaseAsset {
    name: String,
    browser_download_url: String,
    size: Option<u64>,
    digest: Option<String>,
}

// HTTP 连接建立超时限制（8秒快速失败）
const UPDATE_HTTP_CONNECT_TIMEOUT: Duration = Duration::from_secs(8);
// HTTP 数据分块读取超时限制（40秒提升慢速网络容忍度）
const UPDATE_HTTP_READ_TIMEOUT: Duration = Duration::from_secs(40);
// Metadata checks are small and interactive; installer downloads keep their own budget.
const UPDATE_CHECK_ATTEMPT_TIMEOUT: Duration = Duration::from_secs(6);
const UPDATE_CHECK_TOTAL_TIMEOUT: Duration = Duration::from_secs(12);
// GitHub 仓库与 API 默认地址
pub const GITHUB_REPO_URL: &str = "https://github.com/ShallowDream724/NoteBoard";
const GITHUB_RELEASE_API_URL: &str =
    "https://api.github.com/repos/ShallowDream724/NoteBoard/releases/latest";
const GITHUB_PRERELEASE_API_URL: &str =
    "https://api.github.com/repos/ShallowDream724/NoteBoard/releases?per_page=100";

/// GitHub 标签可带 v 前缀；保留预发布标识参与 SemVer 优先级比较。
fn parse_release_version(version: &str) -> Option<semver::Version> {
    let trimmed = version.trim();
    let normalized = trimmed
        .strip_prefix('v')
        .or_else(|| trimmed.strip_prefix('V'))
        .unwrap_or(trimmed);
    semver::Version::parse(normalized).ok()
}

/// 比较版本号大小，判断远程版本是否高于当前版本
fn is_newer_version(latest: &str, current: &str) -> bool {
    let Some(latest_version) = parse_release_version(latest) else {
        return false;
    };
    let Some(current_version) = parse_release_version(current) else {
        return false;
    };
    // Build metadata identifies a build, but does not make it an upgrade.
    latest_version.cmp_precedence(&current_version).is_gt()
}

fn accepts_prereleases(current: &str) -> bool {
    parse_release_version(current).is_some_and(|version| !version.pre.is_empty())
}

fn release_feed_url(current: &str) -> &'static str {
    if accepts_prereleases(current) {
        GITHUB_PRERELEASE_API_URL
    } else {
        GITHUB_RELEASE_API_URL
    }
}

/// RC installations follow RCs and the eventual stable release. Stable users
/// stay on the stable channel. API order is publication order, not SemVer order.
fn select_channel_release(feed: ReleaseFeed, current: &str) -> Option<GitHubReleaseResponse> {
    let releases = match feed {
        ReleaseFeed::Latest(release) => vec![release],
        ReleaseFeed::List(releases) => releases,
    };
    let previews = accepts_prereleases(current);
    releases
        .into_iter()
        .filter_map(|release| {
            let version = parse_release_version(&release.tag_name)?;
            if release.draft || (!previews && (release.prerelease || !version.pre.is_empty())) {
                return None;
            }
            Some((version, release))
        })
        .max_by(|(a, _), (b, _)| a.cmp_precedence(b))
        .map(|(_, release)| release)
}

/// An empty latest_version means this fork has not published a release yet.
fn unpublished_release(current_version: String) -> UpdateCheckResult {
    UpdateCheckResult {
        current_version,
        latest_version: String::new(),
        release_name: None,
        release_url: format!("{GITHUB_REPO_URL}/releases"),
        published_at: None,
        update_available: false,
        installer_asset_name: None,
        installer_download_url: None,
        installer_size: None,
        release_body: None,
    }
}

/// 构建支持 Windows 系统代理的 HTTP 客户端
pub fn build_update_http_client(total_timeout: Duration) -> Result<reqwest::Client, String> {
    http_client_builder(total_timeout, true)
        .build()
        .map_err(|e| e.to_string())
}

/// 构建强制直连（忽略代理）的 HTTP 客户端，用于代理节点 403 或不可达时的降级回退
pub fn build_direct_http_client(total_timeout: Duration) -> Result<reqwest::Client, String> {
    http_client_builder(total_timeout, false)
        .build()
        .map_err(|e| e.to_string())
}

fn http_client_builder(total_timeout: Duration, use_system_proxy: bool) -> reqwest::ClientBuilder {
    let builder = reqwest::Client::builder()
        .connect_timeout(UPDATE_HTTP_CONNECT_TIMEOUT)
        .read_timeout(UPDATE_HTTP_READ_TIMEOUT)
        .timeout(total_timeout);
    if use_system_proxy {
        builder
    } else {
        builder.no_proxy()
    }
}

pub(super) fn build_release_http_client(
    total_timeout: Duration,
    use_system_proxy: bool,
    redirect_hosts: &'static [&'static str],
) -> Result<reqwest::Client, String> {
    http_client_builder(total_timeout, use_system_proxy)
        .redirect(reqwest::redirect::Policy::custom(move |attempt| {
            let url = attempt.url();
            if attempt.previous().len() >= 5
                || url.scheme() != "https"
                || url.port().is_some()
                || !url.username().is_empty()
                || url.password().is_some()
                || !url
                    .host_str()
                    .is_some_and(|host| redirect_hosts.contains(&host))
            {
                return attempt.error("Unexpected GitHub release redirect");
            }
            attempt.follow()
        }))
        .build()
        .map_err(|e| e.to_string())
}

/// 请求 GitHub Release 元数据；支持系统代理与直连双模式
async fn fetch_latest_release(
    current: &str,
    use_system_proxy: bool,
) -> Result<reqwest::Response, String> {
    let client = build_release_http_client(
        UPDATE_CHECK_ATTEMPT_TIMEOUT,
        use_system_proxy,
        &["api.github.com"],
    )?;

    client
        .get(release_feed_url(current))
        .header(reqwest::header::USER_AGENT, "NoteBoard")
        .send()
        .await
        .map_err(|err| format!("update_error:network:{err}"))
}

/// 检查应用更新：优先系统代理，遇到 403 或网络异常自动回退直连重试
pub async fn check_for_updates(current_version: &str) -> Result<UpdateCheckResult, String> {
    let (result, installer) = tokio::time::timeout(
        UPDATE_CHECK_TOTAL_TIMEOUT,
        check_latest_release(current_version),
    )
    .await
    .map_err(|_| "update_error:network:timeout".to_string())??;
    staging::offer(installer);
    Ok(result)
}

fn rate_limit_error(response: &reqwest::Response) -> Option<String> {
    let exhausted = response
        .headers()
        .get("x-ratelimit-remaining")
        .and_then(|value| value.to_str().ok())
        == Some("0");
    if response.status() != reqwest::StatusCode::TOO_MANY_REQUESTS
        && !(response.status() == reqwest::StatusCode::FORBIDDEN && exhausted)
    {
        return None;
    }
    let reset = response
        .headers()
        .get("x-ratelimit-reset")
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.parse::<u64>().ok());
    let reset = reset.or_else(|| {
        let seconds = response
            .headers()
            .get("retry-after")?
            .to_str()
            .ok()?
            .parse::<u64>()
            .ok()?;
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .ok()?
            .as_secs();
        Some(now.saturating_add(seconds))
    });
    Some(
        reset
            .map(|value| format!("update_error:rate_limited:{value}"))
            .unwrap_or_else(|| "update_error:rate_limited".into()),
    )
}

async fn check_latest_release(
    current_version: &str,
) -> Result<(UpdateCheckResult, Option<Installer>), String> {
    let current_version = current_version.to_owned();
    let release_url = GITHUB_REPO_URL.to_string();

    // 首次走系统代理；若代理不可达或返回 403，则自动回退直连重试
    let (mut response, used_direct) = match fetch_latest_release(&current_version, true).await {
        Ok(response) => (response, false),
        Err(_) => (fetch_latest_release(&current_version, false).await?, true),
    };
    if let Some(error) = rate_limit_error(&response) {
        return Err(error);
    }
    if response.status() == reqwest::StatusCode::FORBIDDEN && !used_direct {
        response = fetch_latest_release(&current_version, false).await?;
    }

    if let Some(error) = rate_limit_error(&response) {
        return Err(error);
    }

    // 处理 403 限流或拒绝访问
    if response.status() == reqwest::StatusCode::FORBIDDEN {
        return Err("update_error:forbidden".to_string());
    }

    if response.status() == reqwest::StatusCode::NOT_FOUND {
        return Ok((unpublished_release(current_version), None));
    }

    let feed = response
        .error_for_status()
        .map_err(|err| format!("update_error:http_status:{err}"))?
        .json::<ReleaseFeed>()
        .await
        .map_err(|err| format!("update_error:parse:{err}"))?;
    let Some(release) = select_channel_release(feed, &current_version) else {
        return Ok((unpublished_release(current_version), None));
    };

    let latest_version = parse_release_version(&release.tag_name)
        .expect("release selection requires a valid version")
        .to_string();
    let update_available = is_newer_version(&release.tag_name, &current_version);
    let installer = if update_available && cfg!(all(windows, target_arch = "x86_64")) {
        release.assets.iter().find_map(|asset| {
            Installer::from_release(
                &latest_version,
                &release.tag_name,
                &asset.name,
                &asset.browser_download_url,
                asset.size?,
                asset.digest.as_deref()?,
            )
        })
    } else {
        None
    };

    let result = UpdateCheckResult {
        current_version,
        latest_version,
        release_name: release.name,
        release_url: if release.html_url.is_empty() {
            release_url
        } else {
            release.html_url
        },
        published_at: release.published_at,
        update_available,
        installer_asset_name: installer.as_ref().map(|asset| asset.name.clone()),
        installer_download_url: installer.as_ref().map(|asset| asset.url.to_string()),
        installer_size: installer.as_ref().map(|asset| asset.size),
        release_body: release.body,
    };
    Ok((result, installer))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn release(tag: &str, prerelease: bool, draft: bool) -> GitHubReleaseResponse {
        GitHubReleaseResponse {
            tag_name: tag.into(),
            name: None,
            html_url: String::new(),
            published_at: None,
            body: None,
            assets: vec![],
            draft,
            prerelease,
        }
    }

    #[test]
    fn rc_channel_finds_published_previews_without_a_stable_release() {
        assert!(release_feed_url("1.0.0-rc.2").ends_with("releases?per_page=100"));
        assert!(release_feed_url("1.0.0").ends_with("releases/latest"));
        let feed = ReleaseFeed::List(vec![
            release("v1.0.0-rc.3", true, false),
            release("v1.0.0-rc.10", true, false),
            release("v2.0.0", false, true),
            release("broken", false, false),
        ]);
        let found = select_channel_release(feed, "1.0.0-rc.2").unwrap();
        assert_eq!(found.tag_name, "v1.0.0-rc.10");
        assert!(is_newer_version(&found.tag_name, "1.0.0-rc.2"));
    }

    #[test]
    fn stable_channel_excludes_previews_and_rc_can_graduate_to_stable() {
        let feed = || {
            ReleaseFeed::List(vec![
                release("v1.0.0-rc.10", true, false),
                release("v1.0.0", false, false),
            ])
        };
        assert_eq!(
            select_channel_release(feed(), "1.0.0-rc.2")
                .unwrap()
                .tag_name,
            "v1.0.0"
        );
        assert_eq!(
            select_channel_release(feed(), "0.9.0").unwrap().tag_name,
            "v1.0.0"
        );
        assert!(
            select_channel_release(
                ReleaseFeed::List(vec![release("v2.0.0-rc.1", true, false)]),
                "1.0.0"
            )
            .is_none()
        );
        assert!(select_channel_release(ReleaseFeed::List(vec![]), "1.0.0-rc.2").is_none());
    }

    #[test]
    fn stable_release_updates_same_number_prerelease() {
        for current in [
            "1.0.0-alpha",
            "1.0.0-beta.2",
            "1.0.0-rc.1",
            "1.0.0-rc.2+local",
        ] {
            assert!(is_newer_version("v1.0.0", current), "{current}");
            assert!(!is_newer_version(current, "1.0.0"), "{current}");
        }
        assert!(!is_newer_version("v1.0.0", "1.0.0"));
    }

    #[test]
    fn release_precedence_handles_numeric_identifiers_and_build_metadata() {
        for (latest, current, expected) in [
            (" V1.0.1 ", "1.0.0", true),
            ("1.0.0-rc.10", "1.0.0-rc.2", true),
            ("1.0.0-rc.2", "1.0.0-rc.10", false),
            ("1.0.0", "1.0.1-rc.1", false),
            ("1.0.0+build.2", "1.0.0+build.1", false),
            ("1.0.0-rc.2+build.2", "1.0.0-rc.2+build.1", false),
        ] {
            assert_eq!(
                is_newer_version(latest, current),
                expected,
                "{latest} vs {current}"
            );
        }
    }

    #[test]
    fn malformed_release_versions_do_not_offer_updates() {
        for invalid in [
            "",
            "1.0",
            "1.0.0-",
            "1.0.0-rc.01",
            "release-1.0.1",
            "1.0.1garbage",
        ] {
            assert!(!is_newer_version(invalid, "1.0.0-rc.1"), "{invalid}");
            assert!(!is_newer_version("1.0.0", invalid), "{invalid}");
        }
    }

    #[test]
    fn unpublished_fork_has_no_download_or_fake_latest_version() {
        let result = unpublished_release("0.3.5".into());
        assert!(!result.update_available);
        assert!(result.latest_version.is_empty());
        assert!(result.installer_download_url.is_none());
        assert_eq!(result.release_url, format!("{GITHUB_REPO_URL}/releases"));
    }
}
