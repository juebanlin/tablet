//! GUI 版本信息 / GitHub 自更新 / 资源下载 / Skill 文档同步。
//!
//! 只在 Tauri GUI 使用：网络与文件替换都放 Rust 后端，前端只负责触发与展示。
//!
//! 两条下载路径严格分开：
//! - 「更新本程序」：查最新 release，只选当前平台当前 GUI 资产，下载校验后等用户确认重启；
//! - 「当前版本下载」：查**当前运行版本**对应的 release tag，下载配套的 CLI / 其他平台
//!   资产与 `skills/tablet` 文档，只保存到用户选的目录，不安装、不替换。
//!
//! Windows 运行中的 exe 不能覆盖，只能在退出后由 helper 脚本替换；helper 会等旧
//! PID 退出，因此工作区 `.data/tablet.lock` 也能先释放。

use std::collections::HashMap;
use std::fs::{self, File};
use std::io::{Read, Write};
use std::path::{Component, Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::Duration;

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

pub const REPO: &str = "juebanlin/tablet";
pub const RELEASES_URL: &str = "https://github.com/juebanlin/tablet/releases";

const API_BASE: &str = "https://api.github.com";
const RAW_BASE: &str = "https://raw.githubusercontent.com";
const MAX_UPDATE_SIZE: u64 = 300 * 1024 * 1024;
const MAX_SKILL_FILE: u64 = 2 * 1024 * 1024;
const MAX_SKILL_TOTAL: u64 = 16 * 1024 * 1024;
const MAX_CHECKSUMS_SIZE: u64 = 1024 * 1024;

/// 当前构建的发布形态。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReleaseForm {
    Portable,
    Deb,
    AppBundle,
    Legacy,
    Unknown,
}

impl ReleaseForm {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Portable => "portable",
            Self::Deb => "deb",
            Self::AppBundle => "app-bundle",
            Self::Legacy => "legacy",
            Self::Unknown => "unknown",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Portable => "便携版",
            Self::Deb => "系统包（deb）",
            Self::AppBundle => "Tablet.app",
            Self::Legacy => "Windows 兼容包",
            Self::Unknown => "未知",
        }
    }
}

#[derive(Serialize, Clone)]
pub struct AppInfo {
    pub version: &'static str,
    pub build_time: &'static str,
    pub target: &'static str,
    pub os: &'static str,
    pub arch: &'static str,
    pub profile: &'static str,
    pub channel: &'static str,
    pub release_form: &'static str,
    pub release_form_label: &'static str,
    pub exe_path: String,
    pub workdir: String,
    pub update_supported: bool,
    pub unsupported_reason: Option<String>,
    pub repo: &'static str,
    pub releases_url: &'static str,
}

#[derive(Serialize, Clone)]
pub struct UpdateAssetInfo {
    pub name: String,
    pub size: u64,
}

#[derive(Serialize, Clone)]
pub struct UpdateCheck {
    pub current: String,
    pub latest: String,
    pub latest_tag: String,
    pub newer: bool,
    pub prerelease: bool,
    pub published_at: String,
    pub notes: String,
    pub asset: Option<UpdateAssetInfo>,
    pub checksum_available: bool,
    pub update_supported: bool,
    pub unsupported_reason: Option<String>,
}

#[derive(Serialize, Clone)]
pub struct AssetInfo {
    pub name: String,
    pub size: u64,
    /// gui / cli / deb / dmg / app / legacy / checksums / other
    pub kind: &'static str,
    /// windows / linux / macos / any
    pub platform: &'static str,
    /// x64 / arm64 / universal / ""
    pub arch: &'static str,
    /// 是否是「当前程序」对应的 GUI 资产。
    pub is_current_gui: bool,
}

#[derive(Serialize, Clone)]
pub struct ReleaseAssets {
    pub tag: String,
    pub version: String,
    pub prerelease: bool,
    pub published_at: String,
    pub notes: String,
    pub assets: Vec<AssetInfo>,
    pub checksums_available: bool,
}

#[derive(Serialize, Clone)]
pub struct PendingUpdateInfo {
    pub tag: String,
    pub version: String,
    pub size: u64,
    pub new_path: String,
}

#[derive(Serialize, Clone)]
pub struct AssetDownloadResult {
    pub name: String,
    pub path: String,
    pub size: u64,
    /// SHA256SUMS 存在且通过校验时为 true；旧 release 没有校验文件时为 false。
    pub verified: bool,
}

#[derive(Serialize, Clone)]
pub struct SkillSyncResult {
    pub tag: String,
    pub dir: String,
    pub files: Vec<String>,
}

/// 下载/同步进度。phase = update / asset / skill。
#[derive(Serialize, Clone)]
pub struct Progress {
    pub phase: &'static str,
    pub downloaded: u64,
    pub total: Option<u64>,
    pub file: Option<String>,
    pub index: Option<usize>,
    pub count: Option<usize>,
}

#[derive(Debug, Clone)]
pub struct ReleaseAsset {
    pub name: String,
    pub download_url: String,
    pub size: u64,
}

#[derive(Debug, Clone)]
pub struct ReleaseInfo {
    pub tag: String,
    pub version: String,
    pub prerelease: bool,
    pub published_at: String,
    pub notes: String,
    pub assets: Vec<ReleaseAsset>,
}

impl ReleaseInfo {
    fn checksums_url(&self) -> Option<String> {
        self.assets
            .iter()
            .find(|a| a.name == "SHA256SUMS")
            .map(|a| a.download_url.clone())
    }
}

#[derive(Clone)]
pub struct Candidate {
    pub release: ReleaseInfo,
    pub asset: Option<ReleaseAsset>,
    pub check: UpdateCheck,
}

#[derive(Debug, Clone)]
pub struct PendingUpdate {
    pub new_path: PathBuf,
    pub target_exe: PathBuf,
    pub workdir: PathBuf,
    pub tag: String,
    pub version: String,
    pub size: u64,
}

/// 一次 GUI check / 资源列表 / 待重启更新的内存状态。
///
/// 下载与重启只使用这里保存的候选，前端不能传任意 URL/路径进来。
#[derive(Default)]
pub struct UpdaterState {
    /// 本次「检查更新」的候选（更新页）。
    pub candidate: Option<Candidate>,
    /// 当前运行版本对应的 release（下载页）。
    pub current_release: Option<ReleaseInfo>,
    pub pending: Option<PendingUpdate>,
}

// ── 本机版本 / 发布类型 ──────────────────────────────────────

pub fn app_info(workdir: &Path) -> AppInfo {
    let exe = current_exe().unwrap_or_default();
    let form = release_form(&exe, tablet_core::crash::BUILD_TARGET);
    let profile = build_profile();
    let unsupported = update_unsupported(profile, form);
    AppInfo {
        version: env!("CARGO_PKG_VERSION"),
        build_time: tablet_core::crash::BUILD_TIME,
        target: tablet_core::crash::BUILD_TARGET,
        os: std::env::consts::OS,
        arch: std::env::consts::ARCH,
        profile,
        channel: if env!("CARGO_PKG_VERSION").contains('-') {
            "prerelease"
        } else {
            "stable"
        },
        release_form: form.as_str(),
        release_form_label: form.label(),
        exe_path: exe.display().to_string(),
        workdir: workdir.display().to_string(),
        update_supported: unsupported.is_none(),
        unsupported_reason: unsupported,
        repo: REPO,
        releases_url: RELEASES_URL,
    }
}

pub fn build_profile() -> &'static str {
    if cfg!(debug_assertions) {
        "debug"
    } else {
        "release"
    }
}

/// 判断当前 exe 的发布形态。路径来自 `current_exe()`，target 来自构建期。
pub fn release_form(exe: &Path, target: &str) -> ReleaseForm {
    if target.contains("win7") {
        return ReleaseForm::Legacy;
    }
    let exe = exe.to_string_lossy().replace('\\', "/");
    if cfg!(target_os = "linux")
        && (exe.starts_with("/usr/bin/")
            || exe.starts_with("/usr/lib/")
            || exe.starts_with("/usr/local/bin/"))
    {
        return ReleaseForm::Deb;
    }
    if cfg!(target_os = "macos") && exe.contains(".app/Contents/MacOS/") {
        return ReleaseForm::AppBundle;
    }
    if cfg!(any(
        target_os = "windows",
        target_os = "linux",
        target_os = "macos"
    )) {
        ReleaseForm::Portable
    } else {
        ReleaseForm::Unknown
    }
}

fn update_unsupported(profile: &str, form: ReleaseForm) -> Option<String> {
    match (profile, form) {
        ("debug", _) => Some("开发构建不支持自动替换，请使用正式发布包或手动下载。".into()),
        (_, ReleaseForm::Deb) => Some("deb 安装请使用包管理器更新，或手动下载新的 .deb。".into()),
        (_, ReleaseForm::Legacy) => {
            Some("Windows 兼容包不支持自动更新，请手动下载新的 legacy zip。".into())
        }
        (_, ReleaseForm::Unknown) => Some("当前平台不支持自动更新，请手动下载。".into()),
        _ => None,
    }
}

/// 只选当前平台当前 GUI 的 release 资产；CLI / 其他平台一律不进自更新路径。
pub fn gui_asset_name(version_or_tag: &str, target: &str) -> Option<String> {
    let ver = version_or_tag.trim_start_matches('v');
    if target.contains("win7") {
        return None;
    }
    if target.contains("windows") && target.contains("x86_64") {
        return Some(format!("tablet-{ver}-windows10-1803-x64.exe"));
    }
    if target.contains("linux") && target.contains("x86_64") && !target.contains("musl") {
        return Some(format!("tablet-{ver}-linux22.04-x64"));
    }
    if target.contains("apple-darwin") {
        return Some(format!("tablet-{ver}-macos10.15-universal"));
    }
    None
}

// ── 版本 / 校验 / 路径的纯逻辑（可单测）──────────────────────

/// 接受 `4.0` / `v4.0` / `4.0.0-beta.1`；缺的段补 0。
pub fn parse_version(text: &str) -> Result<semver::Version, String> {
    let text = text.trim().trim_start_matches(['v', 'V']);
    let (base, suffix) = match text.split_once('-') {
        Some((b, s)) => (b, Some(s)),
        None => (text, None),
    };
    if base.is_empty() || !base.chars().all(|c| c.is_ascii_digit() || c == '.') {
        return Err(format!("无法解析版本号: {text}"));
    }
    let mut parts: Vec<&str> = base.split('.').collect();
    while parts.len() < 3 {
        parts.push("0");
    }
    let normalized = if parts.len() == 3 {
        parts.join(".")
    } else {
        return Err(format!("无法解析版本号: {text}"));
    };
    let normalized = match suffix {
        Some(s) => format!("{normalized}-{s}"),
        None => normalized,
    };
    semver::Version::parse(&normalized).map_err(|e| format!("无法解析版本号 {text}: {e}"))
}

/// 解析 `sha256sum` 输出；兼容 `*filename` 与多空格。
pub fn parse_sha256sums(text: &str) -> HashMap<String, String> {
    let mut out = HashMap::new();
    for line in text.lines() {
        let mut parts = line.split_whitespace();
        let (Some(hash), Some(name)) = (parts.next(), parts.next()) else {
            continue;
        };
        if hash.len() == 64 && hash.chars().all(|c| c.is_ascii_hexdigit()) {
            out.insert(
                name.trim_start_matches('*').to_string(),
                hash.to_ascii_lowercase(),
            );
        }
    }
    out
}

/// GitHub tree 里取 `skills/tablet/**` 的相对路径；拒绝绝对路径和 `..`。
pub fn skill_paths_from_tree(json: &serde_json::Value) -> Result<Vec<String>, String> {
    if json
        .get("truncated")
        .and_then(|v| v.as_bool())
        .unwrap_or(false)
    {
        return Err("GitHub tree 结果被截断".into());
    }
    let entries = json
        .get("tree")
        .and_then(|v| v.as_array())
        .ok_or_else(|| "GitHub tree 响应缺少 tree".to_string())?;
    let mut paths = Vec::new();
    for entry in entries {
        if entry.get("type").and_then(|v| v.as_str()) != Some("blob") {
            continue;
        }
        let Some(path) = entry.get("path").and_then(|v| v.as_str()) else {
            continue;
        };
        let Some(rel) = path.strip_prefix("skills/tablet/") else {
            continue;
        };
        if safe_rel_path(rel).is_some() {
            paths.push(rel.to_string());
        }
    }
    paths.sort();
    paths.dedup();
    Ok(paths)
}

/// 相对路径安全检查：只能是普通组件，不能有 `..` / 绝对路径 / 盘符。
pub fn safe_rel_path(rel: &str) -> Option<PathBuf> {
    let path = Path::new(rel);
    if path.is_absolute() {
        return None;
    }
    let mut out = PathBuf::new();
    for component in path.components() {
        match component {
            Component::Normal(part) if !part.is_empty() => out.push(part),
            _ => return None,
        }
    }
    if out.as_os_str().is_empty() {
        None
    } else {
        Some(out)
    }
}

// ── 资源分类（下载中心用）────────────────────────────────────

fn classify_asset(name: &str) -> (&'static str, &'static str, &'static str) {
    let kind = if name == "SHA256SUMS" {
        "checksums"
    } else if name.contains("windows-legacy") {
        "legacy"
    } else if name.starts_with("tablet-cli-") {
        "cli"
    } else if name.ends_with(".deb") {
        "deb"
    } else if name.ends_with(".dmg") {
        "dmg"
    } else if name.ends_with(".app.zip") {
        "app"
    } else if name.starts_with("tablet-") {
        "gui"
    } else {
        "other"
    };
    let platform = if name.contains("windows") {
        "windows"
    } else if name.contains("linux") || name.ends_with(".deb") {
        "linux"
    } else if name.contains("macos")
        || name.ends_with(".dmg")
        || name.ends_with(".app.zip")
        || name.starts_with("Tablet-")
    {
        "macos"
    } else {
        "any"
    };
    let arch = if name.contains("universal") {
        "universal"
    } else if name.contains("arm64") {
        "arm64"
    } else if name.contains("x64") || name.contains("amd64") {
        "x64"
    } else {
        ""
    };
    (kind, platform, arch)
}

fn asset_sort_key(asset: &AssetInfo) -> (u8, u8, &str) {
    let kind = match asset.kind {
        "gui" => 0,
        "cli" => 1,
        "deb" => 2,
        "dmg" => 3,
        "app" => 4,
        "legacy" => 5,
        "checksums" => 6,
        _ => 7,
    };
    let platform = match asset.platform {
        "windows" => 0,
        "linux" => 1,
        "macos" => 2,
        _ => 3,
    };
    (kind, platform, asset.name.as_str())
}

// ── 网络 ────────────────────────────────────────────────────

fn http_client() -> Result<reqwest::blocking::Client, String> {
    let mut builder = reqwest::blocking::Client::builder()
        .user_agent(format!("tablet-updater/{}", env!("CARGO_PKG_VERSION")))
        .connect_timeout(Duration::from_secs(30))
        .timeout(Duration::from_secs(600));
    if let Some(proxy) = proxy_from_env() {
        builder = builder
            .proxy(reqwest::Proxy::all(&proxy).map_err(|e| format!("代理配置无效 {proxy}: {e}"))?);
    }
    builder
        .build()
        .map_err(|e| format!("创建 HTTP 客户端失败: {e}"))
}

fn proxy_from_env() -> Option<String> {
    ["HTTPS_PROXY", "https_proxy", "HTTP_PROXY", "http_proxy"]
        .iter()
        .find_map(|key| std::env::var(key).ok())
        .filter(|v| !v.trim().is_empty())
        .map(|v| {
            if v.contains("://") {
                v
            } else {
                format!("http://{v}")
            }
        })
}

fn api_get(
    client: &reqwest::blocking::Client,
    path: &str,
) -> Result<reqwest::blocking::Response, String> {
    let url = format!("{API_BASE}{path}");
    let mut req = client
        .get(&url)
        .header("Accept", "application/vnd.github+json")
        .header("X-GitHub-Api-Version", "2022-11-28");
    if let Ok(token) = std::env::var("GITHUB_TOKEN") {
        if !token.trim().is_empty() {
            req = req.bearer_auth(token);
        }
    }
    let resp = req.send().map_err(|e| format!("请求 GitHub 失败: {e}"))?;
    if resp.status().is_success() {
        return Ok(resp);
    }
    let status = resp.status();
    let remaining = resp
        .headers()
        .get("x-ratelimit-remaining")
        .and_then(|v| v.to_str().ok())
        .unwrap_or("?")
        .to_string();
    let body = resp.text().unwrap_or_default();
    let message = serde_json::from_str::<serde_json::Value>(&body)
        .ok()
        .and_then(|v| {
            v.get("message")
                .and_then(|m| m.as_str())
                .map(str::to_string)
        })
        .unwrap_or(body);
    if status.as_u16() == 403 && remaining == "0" {
        Err(format!(
            "GitHub API 已限流（403）。请稍后重试，或设置 GITHUB_TOKEN 提高额度。{message}"
        ))
    } else {
        Err(format!("GitHub API {status}: {message}"))
    }
}

fn api_json<T: for<'de> Deserialize<'de>>(
    client: &reqwest::blocking::Client,
    path: &str,
) -> Result<T, String> {
    api_get(client, path)?
        .json::<T>()
        .map_err(|e| format!("解析 GitHub 响应失败: {e}"))
}

#[derive(Deserialize)]
struct ReleaseJson {
    tag_name: String,
    #[serde(default)]
    prerelease: bool,
    #[serde(default)]
    draft: bool,
    #[serde(default)]
    published_at: Option<String>,
    #[serde(default)]
    body: Option<String>,
    #[serde(default)]
    assets: Vec<AssetJson>,
}

#[derive(Deserialize)]
struct AssetJson {
    name: String,
    browser_download_url: String,
    #[serde(default)]
    size: u64,
}

impl ReleaseJson {
    fn into_info(self) -> ReleaseInfo {
        ReleaseInfo {
            tag: self.tag_name.clone(),
            version: self.tag_name.trim_start_matches('v').to_string(),
            prerelease: self.prerelease,
            published_at: self.published_at.unwrap_or_default(),
            notes: self.body.unwrap_or_default(),
            assets: self
                .assets
                .into_iter()
                .map(|a| ReleaseAsset {
                    name: a.name,
                    download_url: a.browser_download_url,
                    size: a.size,
                })
                .collect(),
        }
    }
}

/// 最新稳定版（或包含预发布时的最高 semver）。
pub fn fetch_release(include_prerelease: bool) -> Result<ReleaseInfo, String> {
    let client = http_client()?;
    if include_prerelease {
        let list: Vec<ReleaseJson> =
            api_json(&client, &format!("/repos/{REPO}/releases?per_page=30"))?;
        let picked = list
            .into_iter()
            .filter(|r| !r.draft)
            .max_by(|a, b| {
                let av =
                    parse_version(&a.tag_name).unwrap_or_else(|_| semver::Version::new(0, 0, 0));
                let bv =
                    parse_version(&b.tag_name).unwrap_or_else(|_| semver::Version::new(0, 0, 0));
                av.cmp(&bv)
            })
            .ok_or_else(|| "没有找到可用的 release".to_string())?;
        Ok(picked.into_info())
    } else {
        let release: ReleaseJson = api_json(&client, &format!("/repos/{REPO}/releases/latest"))?;
        Ok(release.into_info())
    }
}

/// 当前运行版本对应的 tag（例如 3.2.2 → v3.2.2）。
pub fn current_version_tag() -> String {
    format!("v{}", env!("CARGO_PKG_VERSION"))
}

/// 按版本号取对应 release：先试 `v<version>`，再试裸 `<version>`。
/// 用于「当前版本配套下载」，不能用 latest，否则 GUI 3.2.2 会拿到 4.0 的 CLI。
pub fn fetch_release_for_version(version: &str) -> Result<ReleaseInfo, String> {
    let client = http_client()?;
    let version = version.trim().trim_start_matches(['v', 'V']);
    let mut last_err = String::new();
    for tag in [format!("v{version}"), version.to_string()] {
        match api_json::<ReleaseJson>(&client, &format!("/repos/{REPO}/releases/tags/{tag}")) {
            Ok(release) => return Ok(release.into_info()),
            Err(e) if e.contains("404") => last_err = e,
            Err(e) => return Err(e),
        }
    }
    Err(format!(
        "未找到当前版本 v{version} 对应的 release（{}）。可能该版本尚未发布，或 tag 命名不同。",
        last_err
    ))
}

pub fn check_update(include_prerelease: bool) -> Result<Candidate, String> {
    let release = fetch_release(include_prerelease)?;
    let current_text = env!("CARGO_PKG_VERSION");
    let current = parse_version(current_text)?;
    let latest = parse_version(&release.tag)?;
    let asset_name = gui_asset_name(&release.tag, tablet_core::crash::BUILD_TARGET);
    let asset = asset_name
        .as_ref()
        .and_then(|name| release.assets.iter().find(|a| &a.name == name).cloned());
    let checksums_url = release.checksums_url();

    let exe = current_exe().unwrap_or_default();
    let form = release_form(&exe, tablet_core::crash::BUILD_TARGET);
    let mut reason = update_unsupported(build_profile(), form);
    if asset.is_none() && reason.is_none() {
        reason = Some(format!(
            "未找到当前平台的 GUI 资产（{}）",
            asset_name.unwrap_or_else(|| "未知".into())
        ));
    }

    let check = UpdateCheck {
        current: current_text.to_string(),
        latest: release.version.clone(),
        latest_tag: release.tag.clone(),
        newer: latest > current,
        prerelease: release.prerelease,
        published_at: release.published_at.clone(),
        notes: release.notes.clone(),
        asset: asset.as_ref().map(|a| UpdateAssetInfo {
            name: a.name.clone(),
            size: a.size,
        }),
        checksum_available: checksums_url.is_some(),
        update_supported: reason.is_none(),
        unsupported_reason: reason,
    };
    Ok(Candidate {
        release,
        asset,
        check,
    })
}

/// 当前运行版本配套的全部资产（CLI / 其他平台 / 安装包 / 校验文件）。
pub fn list_current_assets() -> Result<(ReleaseInfo, ReleaseAssets), String> {
    let release = fetch_release_for_version(env!("CARGO_PKG_VERSION"))?;
    build_assets(release)
}

fn build_assets(release: ReleaseInfo) -> Result<(ReleaseInfo, ReleaseAssets), String> {
    let current_gui = gui_asset_name(&release.tag, tablet_core::crash::BUILD_TARGET);
    let mut assets: Vec<AssetInfo> = release
        .assets
        .iter()
        .map(|a| {
            let (kind, platform, arch) = classify_asset(&a.name);
            AssetInfo {
                name: a.name.clone(),
                size: a.size,
                kind,
                platform,
                arch,
                is_current_gui: current_gui.as_deref() == Some(a.name.as_str()),
            }
        })
        .collect();
    assets.sort_by(|a, b| asset_sort_key(a).cmp(&asset_sort_key(b)));
    let ui = ReleaseAssets {
        tag: release.tag.clone(),
        version: release.version.clone(),
        prerelease: release.prerelease,
        published_at: release.published_at.clone(),
        notes: release.notes.clone(),
        assets,
        checksums_available: release.checksums_url().is_some(),
    };
    Ok((release, ui))
}

// ── 下载与校验 ──────────────────────────────────────────────

fn valid_release_url(url: &str) -> bool {
    url.starts_with("https://github.com/juebanlin/tablet/releases/download/")
}

fn allowed_download_host(host: &str) -> bool {
    matches!(
        host,
        "github.com" | "objects.githubusercontent.com" | "release-assets.githubusercontent.com"
    )
}

fn valid_raw_url(url: &str) -> bool {
    url.starts_with("https://raw.githubusercontent.com/juebanlin/tablet/")
}

fn allowed_raw_host(host: &str) -> bool {
    host == "raw.githubusercontent.com"
}

fn download_to_file(
    client: &reqwest::blocking::Client,
    url: &str,
    dest: &Path,
    max: u64,
    phase: &'static str,
    mut progress: impl FnMut(Progress),
) -> Result<(u64, String), String> {
    if !valid_release_url(url) {
        return Err(format!("拒绝非 GitHub Release 下载地址: {url}"));
    }
    let mut resp = client
        .get(url)
        .send()
        .map_err(|e| format!("下载失败: {e}"))?;
    if !resp.status().is_success() {
        return Err(format!("下载失败: HTTP {}", resp.status()));
    }
    if let Some(host) = resp.url().host_str() {
        if !allowed_download_host(host) {
            return Err(format!("下载重定向到非 GitHub 域名: {host}"));
        }
    }
    let total = resp.content_length();
    if total.unwrap_or(0) > max {
        return Err(format!("文件超过大小上限（{} MB）", max / 1024 / 1024));
    }
    let mut file = File::create(dest).map_err(|e| format!("创建临时文件失败: {e}"))?;
    let mut hasher = Sha256::new();
    let mut buf = [0u8; 64 * 1024];
    let mut downloaded = 0u64;
    loop {
        let n = resp.read(&mut buf).map_err(|e| format!("下载中断: {e}"))?;
        if n == 0 {
            break;
        }
        downloaded += n as u64;
        if downloaded > max {
            drop(file);
            let _ = fs::remove_file(dest);
            return Err(format!("文件超过大小上限（{} MB）", max / 1024 / 1024));
        }
        file.write_all(&buf[..n])
            .map_err(|e| format!("写入临时文件失败: {e}"))?;
        hasher.update(&buf[..n]);
        progress(Progress {
            phase,
            downloaded,
            total,
            file: None,
            index: None,
            count: None,
        });
    }
    file.sync_all().ok();
    Ok((downloaded, hex_digest(hasher.finalize())))
}

fn read_text_limited(
    client: &reqwest::blocking::Client,
    url: &str,
    max: u64,
    raw: bool,
) -> Result<String, String> {
    let valid = if raw {
        valid_raw_url(url)
    } else {
        valid_release_url(url)
    };
    if !valid {
        return Err(format!("拒绝非 GitHub 地址: {url}"));
    }
    let resp = client
        .get(url)
        .send()
        .map_err(|e| format!("请求失败: {e}"))?;
    if !resp.status().is_success() {
        return Err(format!("请求失败: HTTP {}", resp.status()));
    }
    if let Some(host) = resp.url().host_str() {
        let ok = if raw {
            allowed_raw_host(host)
        } else {
            allowed_download_host(host)
        };
        if !ok {
            return Err(format!("重定向到非 GitHub 域名: {host}"));
        }
    }
    if resp.content_length().unwrap_or(0) > max {
        return Err("响应超过大小上限".into());
    }
    let mut buf = Vec::new();
    resp.take(max + 1)
        .read_to_end(&mut buf)
        .map_err(|e| format!("读取响应失败: {e}"))?;
    if buf.len() as u64 > max {
        return Err("响应超过大小上限".into());
    }
    String::from_utf8(buf).map_err(|e| format!("响应不是 UTF-8: {e}"))
}

fn read_bytes_limited(
    client: &reqwest::blocking::Client,
    url: &str,
    max: u64,
) -> Result<Vec<u8>, String> {
    if !valid_raw_url(url) {
        return Err(format!("拒绝非 GitHub raw 地址: {url}"));
    }
    let resp = client
        .get(url)
        .send()
        .map_err(|e| format!("请求失败 {url}: {e}"))?;
    if !resp.status().is_success() {
        return Err(format!("请求失败 {url}: HTTP {}", resp.status()));
    }
    if let Some(host) = resp.url().host_str() {
        if !allowed_raw_host(host) {
            return Err(format!("重定向到非 GitHub 域名: {host}"));
        }
    }
    if resp.content_length().unwrap_or(0) > max {
        return Err("文件超过大小上限".into());
    }
    let mut buf = Vec::new();
    resp.take(max + 1)
        .read_to_end(&mut buf)
        .map_err(|e| format!("读取响应失败: {e}"))?;
    if buf.len() as u64 > max {
        return Err("文件超过大小上限".into());
    }
    Ok(buf)
}

fn fetch_checksums(
    client: &reqwest::blocking::Client,
    release: &ReleaseInfo,
) -> Result<Option<HashMap<String, String>>, String> {
    let Some(url) = release.checksums_url() else {
        return Ok(None);
    };
    let text = read_text_limited(client, &url, MAX_CHECKSUMS_SIZE, false)?;
    let map = parse_sha256sums(&text);
    if map.is_empty() {
        return Err("SHA256SUMS 内容为空或格式不正确".into());
    }
    Ok(Some(map))
}

fn hex_digest(bytes: impl AsRef<[u8]>) -> String {
    bytes.as_ref().iter().map(|b| format!("{b:02x}")).collect()
}

fn current_exe() -> Result<PathBuf, String> {
    std::env::current_exe().map_err(|e| format!("无法获取当前程序路径: {e}"))
}

fn ensure_dir_writable(dir: &Path) -> Result<(), String> {
    fs::create_dir_all(dir).map_err(|e| format!("创建目录失败 {}: {e}", dir.display()))?;
    let probe = dir.join(format!(".tablet-write-test-{}", std::process::id()));
    File::create(&probe)
        .and_then(|_| fs::remove_file(&probe))
        .map_err(|e| format!("目录不可写 {}: {e}", dir.display()))
}

pub fn stage_update(
    candidate: &Candidate,
    workdir: &Path,
    allow_unverified: bool,
    mut progress: impl FnMut(Progress),
) -> Result<PendingUpdate, String> {
    let asset = candidate
        .asset
        .as_ref()
        .ok_or_else(|| "当前平台没有可用的 GUI 更新资产".to_string())?;
    if !candidate.check.update_supported {
        return Err(candidate
            .check
            .unsupported_reason
            .clone()
            .unwrap_or_else(|| "当前构建不支持自动更新".into()));
    }
    if Path::new(&asset.name).file_name().and_then(|v| v.to_str()) != Some(asset.name.as_str()) {
        return Err(format!("更新资产名不合法: {}", asset.name));
    }
    let target_exe = current_exe()?;
    let exe_dir = target_exe
        .parent()
        .ok_or_else(|| "无法定位当前程序目录".to_string())?;
    let update_dir = exe_dir.join(".tablet-update");
    ensure_dir_writable(&update_dir)?;

    let client = http_client()?;
    let checksums = fetch_checksums(&client, &candidate.release)?;
    let expected = match &checksums {
        Some(map) => Some(
            map.get(&asset.name)
                .cloned()
                .ok_or_else(|| format!("SHA256SUMS 中缺少 {}", asset.name))?,
        ),
        None if !allow_unverified => {
            return Err(
                "该版本未提供 SHA256SUMS。请确认风险后勾选「仍然继续」，或手动下载。".into(),
            )
        }
        None => None,
    };

    let new_path = update_dir.join(&asset.name);
    let _ = fs::remove_file(&new_path);
    let (size, hash) = download_to_file(
        &client,
        &asset.download_url,
        &new_path,
        MAX_UPDATE_SIZE,
        "update",
        &mut progress,
    )?;
    if let Some(ref expected) = expected {
        if &hash != expected {
            let _ = fs::remove_file(&new_path);
            return Err(format!(
                "SHA-256 校验失败：期望 {expected}，实际 {hash}。已删除下载文件。"
            ));
        }
    }
    Ok(PendingUpdate {
        new_path,
        target_exe,
        workdir: workdir.to_path_buf(),
        tag: candidate.release.tag.clone(),
        version: candidate.release.version.clone(),
        size,
    })
}

pub fn info_for_pending(pending: &PendingUpdate) -> PendingUpdateInfo {
    PendingUpdateInfo {
        tag: pending.tag.clone(),
        version: pending.version.clone(),
        size: pending.size,
        new_path: pending.new_path.display().to_string(),
    }
}

/// 下载中心：任意资产保存到用户选的目录，不安装。
pub fn download_release_asset(
    release: &ReleaseInfo,
    name: &str,
    dir: &Path,
    mut progress: impl FnMut(Progress),
) -> Result<AssetDownloadResult, String> {
    if Path::new(name).file_name().and_then(|v| v.to_str()) != Some(name) {
        return Err("资产名不合法".into());
    }
    let asset = release
        .assets
        .iter()
        .find(|a| a.name == name)
        .ok_or_else(|| format!("release 中没有资产 {name}"))?;
    fs::create_dir_all(dir).map_err(|e| format!("创建目录失败 {}: {e}", dir.display()))?;

    let client = http_client()?;
    let checksums = fetch_checksums(&client, release)?;
    let expected = match &checksums {
        Some(map) => Some(
            map.get(name)
                .cloned()
                .ok_or_else(|| format!("SHA256SUMS 中缺少 {name}"))?,
        ),
        None => None,
    };
    let dest = dir.join(name);
    let tmp = dir.join(format!(".{name}.part-{}", std::process::id()));
    let _ = fs::remove_file(&tmp);
    let (size, hash) = download_to_file(
        &client,
        &asset.download_url,
        &tmp,
        MAX_UPDATE_SIZE,
        "asset",
        &mut progress,
    )?;
    if let Some(ref expected) = expected {
        if &hash != expected {
            let _ = fs::remove_file(&tmp);
            return Err(format!(
                "SHA-256 校验失败：期望 {expected}，实际 {hash}。已删除下载文件。"
            ));
        }
    }
    if let Err(e) = fs::rename(&tmp, &dest) {
        // Windows 某些场景下 rename 不覆盖旧文件；删掉再试一次。
        if dest.exists() {
            let _ = fs::remove_file(&dest);
            fs::rename(&tmp, &dest).map_err(|e2| {
                let _ = fs::remove_file(&tmp);
                format!("保存文件失败 {}: {e} / {e2}", dest.display())
            })?;
        } else {
            let _ = fs::remove_file(&tmp);
            return Err(format!("保存文件失败 {}: {e}", dest.display()));
        }
    }
    Ok(AssetDownloadResult {
        name: name.to_string(),
        path: dest.display().to_string(),
        size,
        verified: expected.is_some(),
    })
}

// ── Skill 文档同步 ──────────────────────────────────────────

#[derive(Deserialize)]
struct ContentEntry {
    name: String,
    path: String,
    #[serde(rename = "type")]
    kind: String,
}

fn tree_skill_paths(client: &reqwest::blocking::Client, tag: &str) -> Result<Vec<String>, String> {
    let json: serde_json::Value = api_json(
        client,
        &format!("/repos/{REPO}/git/trees/{tag}?recursive=1"),
    )?;
    skill_paths_from_tree(&json)
}

fn contents_skill_paths(
    client: &reqwest::blocking::Client,
    tag: &str,
    rel_dir: &str,
    out: &mut Vec<String>,
) -> Result<(), String> {
    let dir_path = if rel_dir.is_empty() {
        "skills/tablet".to_string()
    } else {
        format!("skills/tablet/{rel_dir}")
    };
    let entries: Vec<ContentEntry> = api_json(
        client,
        &format!("/repos/{REPO}/contents/{dir_path}?ref={tag}"),
    )?;
    for entry in entries {
        match entry.kind.as_str() {
            "file" => {
                let Some(rel) = entry.path.strip_prefix("skills/tablet/") else {
                    continue;
                };
                if safe_rel_path(rel).is_some() {
                    out.push(rel.to_string());
                }
            }
            "dir" => {
                let sub = if rel_dir.is_empty() {
                    entry.name.clone()
                } else {
                    format!("{rel_dir}/{}", entry.name)
                };
                contents_skill_paths(client, tag, &sub, out)?;
            }
            _ => {}
        }
    }
    Ok(())
}

pub fn sync_skills(
    tag: Option<&str>,
    dir: &Path,
    mut progress: impl FnMut(Progress),
) -> Result<SkillSyncResult, String> {
    // 默认取当前运行版本的 tag：下载页的 skill 文档必须和当前 GUI/CLI 配套，
    // 而不是一律拿最新版本文档。
    let tag = match tag.map(str::trim).filter(|t| !t.is_empty()) {
        Some(t) => t.to_string(),
        None => current_version_tag(),
    };
    if !tag
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'))
    {
        return Err(format!("tag 不合法: {tag}"));
    }
    let client = http_client()?;
    let mut rel_paths = tree_skill_paths(&client, &tag).or_else(|_| {
        let mut out = Vec::new();
        contents_skill_paths(&client, &tag, "", &mut out)?;
        out.sort();
        out.dedup();
        Ok::<_, String>(out)
    })?;
    if rel_paths.is_empty() {
        return Err(format!("{tag} 中没有找到 skills/tablet 文档"));
    }
    if !rel_paths.iter().any(|p| p == "SKILL.md") {
        return Err(format!("{tag} 的 skills/tablet 缺少 SKILL.md"));
    }
    rel_paths.sort();
    rel_paths.dedup();

    let count = rel_paths.len();
    let mut files = Vec::with_capacity(count);
    let mut total = 0u64;
    for (index, rel) in rel_paths.iter().enumerate() {
        let url = format!("{RAW_BASE}/{REPO}/{tag}/skills/tablet/{rel}");
        let bytes = read_bytes_limited(&client, &url, MAX_SKILL_FILE)
            .map_err(|e| format!("下载 {rel} 失败: {e}"))?;
        total += bytes.len() as u64;
        if total > MAX_SKILL_TOTAL {
            return Err(format!(
                "skill 文档总大小超过上限（{} MB）",
                MAX_SKILL_TOTAL / 1024 / 1024
            ));
        }
        progress(Progress {
            phase: "skill",
            downloaded: total,
            total: None,
            file: Some(rel.clone()),
            index: Some(index + 1),
            count: Some(count),
        });
        files.push((rel.clone(), bytes));
    }

    if dir.exists() && !dir.is_dir() {
        return Err(format!("目标路径不是目录: {}", dir.display()));
    }
    fs::create_dir_all(dir).map_err(|e| format!("创建目录失败 {}: {e}", dir.display()))?;
    for (rel, bytes) in &files {
        let rel_path = safe_rel_path(rel).ok_or_else(|| format!("非法文件路径: {rel}"))?;
        write_atomic(&dir.join(rel_path), bytes)?;
    }
    Ok(SkillSyncResult {
        tag,
        dir: dir.display().to_string(),
        files: files.into_iter().map(|(rel, _)| rel).collect(),
    })
}

fn write_atomic(path: &Path, bytes: &[u8]) -> Result<(), String> {
    let parent = path
        .parent()
        .ok_or_else(|| format!("无法确定父目录: {}", path.display()))?;
    fs::create_dir_all(parent).map_err(|e| format!("创建目录失败 {}: {e}", parent.display()))?;
    let file_name = path
        .file_name()
        .and_then(|v| v.to_str())
        .ok_or_else(|| format!("文件名不合法: {}", path.display()))?;
    let tmp = parent.join(format!(".{file_name}.tmp-{}", std::process::id()));
    {
        let mut f =
            File::create(&tmp).map_err(|e| format!("创建文件失败 {}: {e}", tmp.display()))?;
        f.write_all(bytes)
            .map_err(|e| format!("写入文件失败 {}: {e}", tmp.display()))?;
        f.sync_all().ok();
    }
    if let Err(e) = fs::rename(&tmp, path) {
        // Windows 某些场景下 rename 不覆盖旧文件；删掉再试一次。
        if path.exists() {
            let _ = fs::remove_file(path);
            fs::rename(&tmp, path).map_err(|e2| {
                let _ = fs::remove_file(&tmp);
                format!("保存文件失败 {}: {e} / {e2}", path.display())
            })?;
        } else {
            let _ = fs::remove_file(&tmp);
            return Err(format!("保存文件失败 {}: {e}", path.display()));
        }
    }
    Ok(())
}

// ── 退出后替换 exe 的 helper ─────────────────────────────────

/// 生成并启动 helper：等旧 PID 退出 → 替换当前 exe → 启动新进程。
///
/// 必须在用户点「立即重启」后调用；helper 自己会先等本进程退出，所以工作区锁
/// 已经释放，新进程不会撞锁。
pub fn spawn_apply_helper(pending: &PendingUpdate, pid: u32) -> Result<(), String> {
    let update_dir = pending
        .new_path
        .parent()
        .ok_or_else(|| "更新文件目录无效".to_string())?;
    #[cfg(windows)]
    {
        let script = update_dir.join("apply-update.ps1");
        let body = r#"param([int]$TargetPid, [string]$TargetExe, [string]$NewExe, [string]$WorkDir)
$ErrorActionPreference = 'Stop'
$log = Join-Path $PSScriptRoot 'apply-update.log'
try {
  $deadline = (Get-Date).AddSeconds(60)
  while (Get-Process -Id $TargetPid -ErrorAction SilentlyContinue) {
    if ((Get-Date) -gt $deadline) { throw '等待旧进程退出超时' }
    Start-Sleep -Milliseconds 200
  }
  $old = "$TargetExe.old-$TargetPid"
  Move-Item -LiteralPath $TargetExe -Destination $old -Force
  try {
    Move-Item -LiteralPath $NewExe -Destination $TargetExe -Force
  } catch {
    Move-Item -LiteralPath $old -Destination $TargetExe -Force
    throw
  }
  Start-Process -FilePath $TargetExe -WorkingDirectory $WorkDir
  Start-Sleep -Seconds 2
  Remove-Item -LiteralPath $old -Force -ErrorAction SilentlyContinue
} catch {
  ($_ | Out-String) | Out-File -FilePath $log -Append -Encoding utf8
  exit 1
} finally {
  Remove-Item -LiteralPath $PSCommandPath -Force -ErrorAction SilentlyContinue
}
"#;
        fs::write(&script, body).map_err(|e| format!("写入更新脚本失败: {e}"))?;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        use std::os::windows::process::CommandExt;
        Command::new("powershell.exe")
            .args([
                "-NoProfile",
                "-NonInteractive",
                "-WindowStyle",
                "Hidden",
                "-ExecutionPolicy",
                "Bypass",
                "-File",
            ])
            .arg(&script)
            .arg(pid.to_string())
            .arg(&pending.target_exe)
            .arg(&pending.new_path)
            .arg(&pending.workdir)
            .creation_flags(CREATE_NO_WINDOW)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|e| format!("启动更新脚本失败: {e}"))?;
    }
    #[cfg(unix)]
    {
        let script = update_dir.join("apply-update.sh");
        let body = r#"#!/bin/sh
pid="$1"; target="$2"; new="$3"; dir="$4"
n=0
while kill -0 "$pid" 2>/dev/null; do
  n=$((n + 1))
  [ "$n" -gt 300 ] && exit 1
  sleep 0.2
done
old="$target.old-$pid"
mv -f "$target" "$old" || exit 1
if mv -f "$new" "$target"; then
  chmod +x "$target"
  (cd "$dir" && "$target" >/dev/null 2>&1 &)
  sleep 1
  rm -f "$old"
else
  mv -f "$old" "$target"
fi
rm -f "$0"
"#;
        fs::write(&script, body).map_err(|e| format!("写入更新脚本失败: {e}"))?;
        Command::new("sh")
            .arg(&script)
            .arg(pid.to_string())
            .arg(&pending.target_exe)
            .arg(&pending.new_path)
            .arg(&pending.workdir)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|e| format!("启动更新脚本失败: {e}"))?;
    }
    #[cfg(not(any(windows, unix)))]
    {
        let _ = (update_dir, pid);
        return Err("当前平台不支持自动重启更新".into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_short_and_prefixed_versions() {
        assert_eq!(parse_version("4.0").unwrap(), semver::Version::new(4, 0, 0));
        assert_eq!(
            parse_version("v4.0").unwrap(),
            semver::Version::new(4, 0, 0)
        );
        assert_eq!(
            parse_version("3.2.2").unwrap(),
            semver::Version::new(3, 2, 2)
        );
        let pre = parse_version("4.0.0-beta.1").unwrap();
        assert_eq!(pre.major, 4);
        assert!(!pre.pre.is_empty());
        assert!(parse_version("4.0").unwrap() > parse_version("3.9.9").unwrap());
    }

    #[test]
    fn picks_current_gui_asset_only() {
        assert_eq!(
            gui_asset_name("v4.0", "x86_64-pc-windows-msvc").as_deref(),
            Some("tablet-4.0-windows10-1803-x64.exe")
        );
        assert_eq!(
            gui_asset_name("v4.0", "x86_64-unknown-linux-gnu").as_deref(),
            Some("tablet-4.0-linux22.04-x64")
        );
        assert_eq!(
            gui_asset_name("v4.0", "aarch64-apple-darwin").as_deref(),
            Some("tablet-4.0-macos10.15-universal")
        );
        assert_eq!(gui_asset_name("v4.0", "x86_64-win7-windows-msvc"), None);
        assert_eq!(gui_asset_name("v4.0", "x86_64-unknown-linux-musl"), None);
    }

    #[test]
    fn classifies_release_assets() {
        assert_eq!(
            classify_asset("tablet-cli-4.0-linux-musl-x64"),
            ("cli", "linux", "x64")
        );
        assert_eq!(
            classify_asset("tablet-4.0-windows10-1803-x64.exe"),
            ("gui", "windows", "x64")
        );
        assert_eq!(classify_asset("SHA256SUMS"), ("checksums", "any", ""));
        assert_eq!(
            classify_asset("tablet_4.0_amd64.deb"),
            ("deb", "linux", "x64")
        );
        assert_eq!(classify_asset("Tablet-4.0.dmg"), ("dmg", "macos", ""));
        assert_eq!(classify_asset("Tablet-4.0.app.zip"), ("app", "macos", ""));
    }

    #[test]
    fn parses_sha256sums_file() {
        let map = parse_sha256sums(
            "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef  tablet.exe\n\
             ABCDEF0123456789ABCDEF0123456789ABCDEF0123456789ABCDEF0123456789 *tablet-cli\n",
        );
        assert_eq!(
            map.get("tablet.exe").unwrap(),
            "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef"
        );
        assert_eq!(
            map.get("tablet-cli").unwrap(),
            "abcdef0123456789abcdef0123456789abcdef0123456789abcdef0123456789"
        );
    }

    #[test]
    fn rejects_path_traversal_in_tree() {
        let json = serde_json::json!({
            "truncated": false,
            "tree": [
                {"path": "skills/tablet/SKILL.md", "type": "blob"},
                {"path": "skills/tablet/references/cli.md", "type": "blob"},
                {"path": "skills/tablet/../secret", "type": "blob"},
                {"path": "skills/tablet/references", "type": "tree"},
                {"path": "src/main.rs", "type": "blob"}
            ]
        });
        let paths = skill_paths_from_tree(&json).unwrap();
        assert_eq!(
            paths,
            vec!["SKILL.md".to_string(), "references/cli.md".to_string()]
        );
        assert!(safe_rel_path("../x").is_none());
        assert!(safe_rel_path("/etc/passwd").is_none());
    }

    #[test]
    #[ignore = "需要网络：查当前版本 release 与资产列表"]
    fn network_current_release_smoke() {
        let (release, ui) = list_current_assets().unwrap();
        assert_eq!(release.tag, current_version_tag());
        assert!(ui.assets.iter().any(|a| a.kind == "cli"));
        assert!(ui.assets.iter().any(|a| a.name.starts_with("tablet-cli-")));
    }

    #[test]
    #[ignore = "需要网络：查最新 release"]
    fn network_latest_release_smoke() {
        let candidate = check_update(false).unwrap();
        assert!(!candidate.check.latest.is_empty());
        assert!(!candidate.release.tag.is_empty());
    }

    #[test]
    #[ignore = "需要网络：下载当前版本的一个 CLI 资产"]
    fn network_download_asset_smoke() {
        let (release, ui) = list_current_assets().unwrap();
        let name = ui
            .assets
            .iter()
            .find(|a| a.kind == "cli" && a.name.contains("linux-musl"))
            .map(|a| a.name.clone())
            .unwrap();
        let dir = std::env::temp_dir().join(format!("tablet-asset-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let result = download_release_asset(&release, &name, &dir, |_| {}).unwrap();
        assert!(result.size > 0);
        assert!(Path::new(&result.path).is_file());
        // 旧 release 没有 SHA256SUMS 时允许未校验；有则必须校验通过。
        assert_eq!(result.verified, ui.checksums_available);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    #[ignore = "需要网络：按当前 tag 拉取 skill 文档"]
    fn network_sync_skills_smoke() {
        let dir = std::env::temp_dir().join(format!("tablet-skill-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let result = sync_skills(Some(&current_version_tag()), &dir, |_| {}).unwrap();
        assert!(result.files.iter().any(|f| f == "SKILL.md"));
        assert!(dir.join("SKILL.md").is_file());
        assert!(dir.join("references/cli.md").is_file());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn builds_current_release_asset_list() {
        let release = ReleaseInfo {
            tag: "v3.2.2".into(),
            version: "3.2.2".into(),
            prerelease: false,
            published_at: "2026-12-01T00:00:00Z".into(),
            notes: String::new(),
            assets: [
                "tablet-3.2.2-windows10-1803-x64.exe",
                "tablet-cli-3.2.2-windows-x64.exe",
                "tablet-cli-3.2.2-linux-musl-x64",
                "tablet-3.2.2-linux22.04-x64",
                "tablet-3.2.2-macos10.15-universal",
                "tablet-cli-3.2.2-macos10.15-universal",
                "tablet_3.2.2_amd64.deb",
                "Tablet-3.2.2.dmg",
                "Tablet-3.2.2.app.zip",
                "tablet-3.2.2-windows-legacy-win7-win10lt1803-x64.zip",
                "SHA256SUMS",
            ]
            .into_iter()
            .map(|name| ReleaseAsset {
                name: name.into(),
                download_url: format!(
                    "https://github.com/juebanlin/tablet/releases/download/v3.2.2/{name}"
                ),
                size: 1,
            })
            .collect(),
        };
        let (_, ui) = build_assets(release).unwrap();
        let find = |name: &str| ui.assets.iter().find(|a| a.name == name).unwrap();
        assert_eq!(find("tablet-cli-3.2.2-linux-musl-x64").kind, "cli");
        assert_eq!(find("tablet_3.2.2_amd64.deb").platform, "linux");
        assert_eq!(find("Tablet-3.2.2.dmg").platform, "macos");
        assert_eq!(find("Tablet-3.2.2.app.zip").kind, "app");
        assert!(find("tablet-3.2.2-windows10-1803-x64.exe").is_current_gui);
        assert!(!find("tablet-cli-3.2.2-windows-x64.exe").is_current_gui);
        assert!(ui.checksums_available);
    }

    #[test]
    fn detects_release_forms() {
        assert_eq!(
            release_form(Path::new("C:/apps/tablet.exe"), "x86_64-pc-windows-msvc"),
            ReleaseForm::Portable
        );
        assert_eq!(
            release_form(Path::new("C:/apps/tablet.exe"), "x86_64-win7-windows-msvc"),
            ReleaseForm::Legacy
        );
        #[cfg(target_os = "linux")]
        assert_eq!(
            release_form(Path::new("/usr/bin/tablet"), "x86_64-unknown-linux-gnu"),
            ReleaseForm::Deb
        );
        #[cfg(target_os = "macos")]
        assert_eq!(
            release_form(
                Path::new("/Applications/Tablet.app/Contents/MacOS/tablet"),
                "x86_64-apple-darwin"
            ),
            ReleaseForm::AppBundle
        );
    }
}
