use super::version::{ReleaseChannel, ReleaseVersion};
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(default)]
pub struct GithubReleaseAsset {
    pub name: String,
    pub browser_download_url: String,
}

#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(default)]
pub struct GithubRelease {
    pub tag_name: String,
    pub html_url: String,
    pub body: Option<String>,
    #[serde(rename = "prerelease")]
    pub is_prerelease: bool,
    #[serde(rename = "draft")]
    pub is_draft: bool,
    pub assets: Vec<GithubReleaseAsset>,
}

#[must_use]
pub fn select(releases: &[GithubRelease], current: ReleaseVersion) -> Option<&GithubRelease> {
    if current.channel() == ReleaseChannel::Dev {
        return None;
    }
    let mut best = None;
    let mut best_version = current;
    for release in releases {
        if release.is_draft
            || (current.channel() == ReleaseChannel::Stable && release.is_prerelease)
        {
            continue;
        }
        let Some(version) = ReleaseVersion::parse(Some(&release.tag_name)) else {
            continue;
        };
        if version.channel() == ReleaseChannel::Dev
            || (current.channel() == ReleaseChannel::Stable
                && version.channel() != ReleaseChannel::Stable)
            || version <= best_version
        {
            continue;
        }
        best = Some(release);
        best_version = version;
    }
    best
}
