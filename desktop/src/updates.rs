//! Update checks. Nothing is ever downloaded or executed: the check reads the
//! latest release tag and the interface offers to open the release page.

use crate::brand;

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum UpdateStatus {
    #[default]
    NotChecked,
    Checking,
    UpToDate,
    Available(String),
    Failed(String),
}

impl UpdateStatus {
    pub fn describe(&self) -> String {
        match self {
            UpdateStatus::NotChecked => "Not checked yet".into(),
            UpdateStatus::Checking => "Checking\u{2026}".into(),
            UpdateStatus::UpToDate => format!("You have the latest version ({})", brand::APP_VERSION),
            UpdateStatus::Available(version) => format!("Version {version} is available"),
            UpdateStatus::Failed(reason) => format!("Could not check: {reason}"),
        }
    }
}

/// Parses `major.minor.patch` with an optional leading `v`; pre-release suffixes are ignored.
pub fn parse_version(text: &str) -> Option<(u32, u32, u32)> {
    let text = text.trim().trim_start_matches(['v', 'V']);
    let core = text.split(['-', '+']).next()?;
    let mut parts = core.split('.');
    let version = (parts.next()?.parse().ok()?, parts.next()?.parse().ok()?, parts.next()?.parse().ok()?);
    parts.next().is_none().then_some(version)
}

pub fn is_newer(latest: &str, current: &str) -> bool {
    match (parse_version(latest), parse_version(current)) {
        (Some(latest), Some(current)) => latest > current,
        _ => false,
    }
}

/// Interprets the GitHub "latest release" API response.
pub fn status_from_release_json(body: &str) -> UpdateStatus {
    let tag =
        serde_json::from_str::<serde_json::Value>(body).ok().and_then(|v| v.get("tag_name").and_then(|t| t.as_str()).map(str::to_owned));
    match tag {
        Some(tag) if parse_version(&tag).is_none() => UpdateStatus::Failed("unrecognised version tag".into()),
        Some(tag) if is_newer(&tag, brand::APP_VERSION) => UpdateStatus::Available(tag.trim_start_matches(['v', 'V']).to_owned()),
        Some(_) => UpdateStatus::UpToDate,
        None => UpdateStatus::Failed("no release information found".into()),
    }
}

pub fn release_api_path() -> String {
    format!("/repos/{}/{}/releases/latest", brand::GITHUB_OWNER, brand::GITHUB_REPO)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compares_versions() {
        assert!(is_newer("v1.2.10", "1.2.9"));
        assert!(is_newer("2.0.0", "1.99.99"));
        assert!(!is_newer("1.0.0", "1.0.0"));
        assert!(!is_newer("garbage", "1.0.0"));
        assert_eq!(parse_version("v1.2.3-beta.1"), Some((1, 2, 3)));
        assert_eq!(parse_version("1.2"), None);
    }

    #[test]
    fn reads_release_json() {
        assert_eq!(status_from_release_json(r#"{"tag_name":"v999.0.0"}"#), UpdateStatus::Available("999.0.0".into()));
        assert_eq!(status_from_release_json(r#"{"tag_name":"v0.0.1"}"#), UpdateStatus::UpToDate);
        assert!(matches!(status_from_release_json("not json"), UpdateStatus::Failed(_)));
    }
}
