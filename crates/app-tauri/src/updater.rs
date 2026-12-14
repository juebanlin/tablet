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
use std::io::{Cursor, Read, Write};
use std::path::{Component, Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::Duration;

use regex::Regex;
use serde::Serialize;
use sha2::{Digest, Sha256};

pub const REPO: &str = "juebanlin/tablet";
pub const RELEASES_URL: &str = "https://github.com/juebanlin/tablet/releases";

// 全部走 GitHub 的普通网页入口，不用 api.github.com：
// - releases.atom：最新 release 的 tag / 时间 / release notes
// - releases/expanded_assets/<tag>：资产名、大小、SHA-256
// - releases/download/<tag>/<name>：资产本体
// 这样和普通浏览器访问项目一样，不会撞未认证 REST API 的 60 次/小时限流。
const GITHUB_BASE: &str = "https://github.com/juebanlin/tablet";
const ARCHIVE_BASE: &str = "https://codeload.github.com/juebanlin/tablet/zip/refs/tags";
const MAX_UPDATE_SIZE: u64 = 300 * 1024 * 1024;
const MAX_SKILL_FILE: u64 = 2 * 1024 * 1024;
const MAX_SKILL_TOTAL: u64 = 16 * 1024 * 1024;
const MAX_CHECKSUMS_SIZE: u64 = 1024 * 1024;
const MAX_META_SIZE: u64 = 4 * 1024 * 1024;
const MAX_SKILL_ARCHIVE: u64 = 64 * 1024 * 1024;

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
    /// gui / cli / skills / deb / dmg / app / legacy / checksums / other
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
    /// 通过 SHA-256 校验时为 true（优先用 release 页面给出的 hash，其次 SHA256SUMS）。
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
    /// GitHub release 页面直接给出的 sha256（旧 release 也有）；没有时再回退到 SHA256SUMS。
    pub sha256: Option<String>,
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
    } else if name.starts_with("tablet-skills-") {
        "skills"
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
        "skills" => 2,
        "deb" => 3,
        "dmg" => 4,
        "app" => 5,
        "legacy" => 6,
        "checksums" => 7,
        _ => 8,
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

fn allowed_file_host(host: &str) -> bool {
    matches!(
        host,
        "github.com"
            | "codeload.github.com"
            | "objects.githubusercontent.com"
            | "release-assets.githubusercontent.com"
    )
}

/// 普通网页 GET：Atom / release 页面 / expanded_assets / raw 文件都用它。
fn http_get_text(
    client: &reqwest::blocking::Client,
    url: &str,
    max: u64,
) -> Result<String, String> {
    let parsed = reqwest::Url::parse(url).map_err(|e| format!("URL 不合法 {url}: {e}"))?;
    if !matches!(parsed.host_str().unwrap_or(""), "github.com") {
        return Err(format!("拒绝非 GitHub 地址: {url}"));
    }
    let resp = client
        .get(url)
        .send()
        .map_err(|e| format!("请求失败 {url}: {e}"))?;
    if !resp.status().is_success() {
        return Err(format!("请求失败 {url}: HTTP {}", resp.status()));
    }
    if let Some(host) = resp.url().host_str() {
        if !allowed_file_host(host) {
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

fn between<'a>(text: &'a str, start: &str, end: &str) -> Option<&'a str> {
    let from = text.find(start)? + start.len();
    let to = text[from..].find(end)? + from;
    Some(&text[from..to])
}

#[derive(Clone)]
struct AtomEntry {
    tag: String,
    updated: String,
    content_html: String,
}

/// 解析 `releases.atom`。Atom 是普通网页入口，不走 REST API。
fn parse_atom_entries(xml: &str) -> Vec<AtomEntry> {
    let mut out = Vec::new();
    for block in xml.split("<entry>").skip(1) {
        let block = block.split("</entry>").next().unwrap_or(block);
        let Some(tag) = between(block, "<title>", "</title>") else {
            continue;
        };
        let updated = between(block, "<updated>", "</updated>")
            .unwrap_or_default()
            .to_string();
        let content_html = between(block, "<content type=\"html\">", "</content>")
            .unwrap_or_default()
            .to_string();
        out.push(AtomEntry {
            tag: tag.trim().to_string(),
            updated,
            content_html,
        });
    }
    out
}

fn decode_entities(text: &str) -> String {
    text.replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&apos;", "'")
        .replace("&nbsp;", " ")
        .replace("&amp;", "&")
}

/// 把 release notes 的 HTML 转成可读纯文本（前端用 `<pre>` 展示）。
fn html_to_text(html: &str) -> String {
    let decoded = decode_entities(html);
    let breaks = Regex::new(r"(?i)<br\s*/?>|</p>|</li>|</tr>|</h[1-6]>").unwrap();
    let tags = Regex::new(r"<[^>]*>").unwrap();
    let text = breaks.replace_all(&decoded, "\n");
    let text = tags.replace_all(&text, "");
    text.lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .collect::<Vec<_>>()
        .join("\n")
}

fn parse_size(value: &str, unit: &str) -> u64 {
    let n: f64 = value.parse().unwrap_or(0.0);
    let factor = match unit {
        "GB" => 1024.0 * 1024.0 * 1024.0,
        "MB" => 1024.0 * 1024.0,
        "KB" => 1024.0,
        _ => 1.0,
    };
    (n * factor).round() as u64
}

/// 解析 `releases/expanded_assets/<tag>`：资产名、大小、页面直接给出的 sha256。
fn parse_assets_html(html: &str, tag: &str) -> Result<Vec<ReleaseAsset>, String> {
    let href = Regex::new(r#"href="/juebanlin/tablet/releases/download/[^"/]+/([^"]+)""#).unwrap();
    let hash = Regex::new(r"sha256:([0-9a-fA-F]{64})").unwrap();
    let size = Regex::new(r">([0-9]+(?:\.[0-9]+)?) (B|KB|MB|GB)</span>").unwrap();
    let mut seen = HashMap::new();
    for block in html.split("<li ").skip(1) {
        let Some(name) = href
            .captures(block)
            .and_then(|c| c.get(1).map(|m| m.as_str().to_string()))
        else {
            continue;
        };
        let sha256 = hash
            .captures(block)
            .and_then(|c| c.get(1).map(|m| m.as_str().to_ascii_lowercase()));
        let bytes = size
            .captures(block)
            .map(|c| {
                parse_size(
                    c.get(1).map(|m| m.as_str()).unwrap_or("0"),
                    c.get(2).map(|m| m.as_str()).unwrap_or("B"),
                )
            })
            .unwrap_or(0);
        seen.entry(name.clone()).or_insert(ReleaseAsset {
            download_url: format!("{GITHUB_BASE}/releases/download/{tag}/{name}"),
            name,
            size: bytes,
            sha256,
        });
    }
    if seen.is_empty() {
        return Err(format!("release {tag} 没有解析到资产"));
    }
    let mut assets: Vec<ReleaseAsset> = seen.into_values().collect();
    assets.sort_by(|a, b| a.name.cmp(&b.name));
    Ok(assets)
}

fn fetch_release_assets(
    client: &reqwest::blocking::Client,
    tag: &str,
) -> Result<Vec<ReleaseAsset>, String> {
    let url = format!("{GITHUB_BASE}/releases/expanded_assets/{tag}");
    let html = http_get_text(client, &url, MAX_META_SIZE)
        .map_err(|e| format!("未找到 release {tag}: {e}"))?;
    parse_assets_html(&html, tag)
}

/// 最新稳定版（或包含预发布时的最高 semver）。
pub fn fetch_release(include_prerelease: bool) -> Result<ReleaseInfo, String> {
    let client = http_client()?;
    let xml = http_get_text(
        &client,
        &format!("{GITHUB_BASE}/releases.atom"),
        MAX_META_SIZE,
    )?;
    let entries = parse_atom_entries(&xml);
    let picked = entries
        .into_iter()
        .filter(|e| {
            include_prerelease
                || parse_version(&e.tag)
                    .map(|v| v.pre.is_empty())
                    .unwrap_or(true)
        })
        .max_by(|a, b| {
            let av = parse_version(&a.tag).unwrap_or_else(|_| semver::Version::new(0, 0, 0));
            let bv = parse_version(&b.tag).unwrap_or_else(|_| semver::Version::new(0, 0, 0));
            av.cmp(&bv)
        })
        .ok_or_else(|| "没有找到可用的 release".to_string())?;
    let assets = fetch_release_assets(&client, &picked.tag)?;
    let version = parse_version(&picked.tag)?;
    Ok(ReleaseInfo {
        tag: picked.tag.clone(),
        version: picked.tag.trim_start_matches('v').to_string(),
        prerelease: !version.pre.is_empty(),
        published_at: picked.updated,
        notes: html_to_text(&picked.content_html),
        assets,
    })
}

/// 当前运行版本对应的 tag（例如 3.3.0 → v3.3.0）。
pub fn current_version_tag() -> String {
    format!("v{}", env!("CARGO_PKG_VERSION"))
}

/// 按版本号取对应 release：先试 `v<version>`，再试裸 `<version>`。
/// 用于「当前版本配套下载」，不能用 latest，否则 GUI 3.3.0 会拿到 4.0 的 CLI。
pub fn fetch_release_for_version(version: &str) -> Result<ReleaseInfo, String> {
    let client = http_client()?;
    let version = version.trim().trim_start_matches(['v', 'V']);
    let mut last_err = String::new();
    for tag in [format!("v{version}"), version.to_string()] {
        match fetch_release_assets(&client, &tag) {
            Ok(assets) => {
                let entry = http_get_text(
                    &client,
                    &format!("{GITHUB_BASE}/releases.atom"),
                    MAX_META_SIZE,
                )
                .ok()
                .and_then(|xml| parse_atom_entries(&xml).into_iter().find(|e| e.tag == tag));
                return Ok(ReleaseInfo {
                    tag: tag.clone(),
                    version: version.to_string(),
                    prerelease: !parse_version(&tag)?.pre.is_empty(),
                    published_at: entry
                        .as_ref()
                        .map(|e| e.updated.clone())
                        .unwrap_or_default(),
                    notes: entry
                        .map(|e| html_to_text(&e.content_html))
                        .unwrap_or_default(),
                    assets,
                });
            }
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
        checksum_available: asset.as_ref().and_then(|a| a.sha256.as_ref()).is_some()
            || checksums_url.is_some(),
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
        checksums_available: release.checksums_url().is_some()
            || (!release.assets.is_empty() && release.assets.iter().all(|a| a.sha256.is_some())),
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

fn http_get_bytes(
    client: &reqwest::blocking::Client,
    url: &str,
    max: u64,
) -> Result<Vec<u8>, String> {
    let parsed = reqwest::Url::parse(url).map_err(|e| format!("URL 不合法 {url}: {e}"))?;
    if !matches!(
        parsed.host_str().unwrap_or(""),
        "github.com" | "codeload.github.com"
    ) {
        return Err(format!("拒绝非 GitHub 地址: {url}"));
    }
    let resp = client
        .get(url)
        .send()
        .map_err(|e| format!("请求失败 {url}: {e}"))?;
    if !resp.status().is_success() {
        return Err(format!("请求失败 {url}: HTTP {}", resp.status()));
    }
    if let Some(host) = resp.url().host_str() {
        if !allowed_file_host(host) {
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
    let text = http_get_text(client, &url, MAX_CHECKSUMS_SIZE)?;
    let map = parse_sha256sums(&text);
    if map.is_empty() {
        return Err("SHA256SUMS 内容为空或格式不正确".into());
    }
    Ok(Some(map))
}

/// 优先使用 release 页面直接给出的 sha256；没有时回退 SHA256SUMS。
fn expected_sha256(
    client: &reqwest::blocking::Client,
    release: &ReleaseInfo,
    asset: &ReleaseAsset,
) -> Result<Option<String>, String> {
    if let Some(hash) = &asset.sha256 {
        return Ok(Some(hash.clone()));
    }
    match fetch_checksums(client, release)? {
        Some(map) => {
            Ok(Some(map.get(&asset.name).cloned().ok_or_else(|| {
                format!("SHA256SUMS 中缺少 {}", asset.name)
            })?))
        }
        None => Ok(None),
    }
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
    let expected = expected_sha256(&client, &candidate.release, asset)?;
    if expected.is_none() && !allow_unverified {
        return Err(
            "该版本未提供可用的 SHA-256。请确认风险后勾选「仍然继续」，或手动下载。".into(),
        );
    }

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
    let expected = expected_sha256(&client, release, asset)?;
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

/// 下载 tag 源码 zip，只解出 `skills/tablet/**`。这样目录里新增任何文档（尤其 `.md`）
/// 都会自动带上，不需要维护文件清单。
fn fetch_skill_archive(client: &reqwest::blocking::Client, tag: &str) -> Result<Vec<u8>, String> {
    // 新 release 会带一个只含 skills/tablet 的小 zip；没有时回退整个 tag 源码包。
    let ver = tag.trim_start_matches('v');
    let small = format!("{GITHUB_BASE}/releases/download/{tag}/tablet-skills-{ver}.zip");
    if let Ok(bytes) = http_get_bytes(client, &small, MAX_SKILL_ARCHIVE) {
        return Ok(bytes);
    }
    let url = format!("{ARCHIVE_BASE}/{tag}");
    http_get_bytes(client, &url, MAX_SKILL_ARCHIVE)
        .map_err(|e| format!("下载 {tag} 源码包失败: {e}"))
}

fn extract_skill_files(bytes: &[u8]) -> Result<Vec<(String, Vec<u8>)>, String> {
    let mut archive =
        zip::ZipArchive::new(Cursor::new(bytes)).map_err(|e| format!("解析源码 zip 失败: {e}"))?;
    let mut files = Vec::new();
    let mut total = 0u64;
    let marker = "skills/tablet/";
    for index in 0..archive.len() {
        let mut entry = archive
            .by_index(index)
            .map_err(|e| format!("读取 zip 条目失败: {e}"))?;
        if !entry.is_file() {
            continue;
        }
        let name = entry.name().replace('\\', "/");
        let Some(pos) = name.find(marker) else {
            continue;
        };
        let rel = &name[pos + marker.len()..];
        if rel.is_empty() || safe_rel_path(rel).is_none() {
            continue;
        }
        if entry.size() > MAX_SKILL_FILE {
            return Err(format!("skill 文件超过大小上限: {rel}"));
        }
        let mut buf = Vec::new();
        entry
            .read_to_end(&mut buf)
            .map_err(|e| format!("读取 {rel} 失败: {e}"))?;
        total += buf.len() as u64;
        if total > MAX_SKILL_TOTAL {
            return Err(format!(
                "skill 文档总大小超过上限（{} MB）",
                MAX_SKILL_TOTAL / 1024 / 1024
            ));
        }
        files.push((rel.to_string(), buf));
    }
    files.sort_by(|a, b| a.0.cmp(&b.0));
    files.dedup_by(|a, b| a.0 == b.0);
    if files.is_empty() {
        return Err("源码包中没有找到 skills/tablet 文档".into());
    }
    if !files.iter().any(|(rel, _)| rel == "SKILL.md") {
        return Err("skills/tablet 缺少 SKILL.md".into());
    }
    Ok(files)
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
    progress(Progress {
        phase: "skill",
        downloaded: 0,
        total: None,
        file: Some(format!("{tag} skill 包")),
        index: Some(0),
        count: None,
    });
    let archive = fetch_skill_archive(&client, &tag)?;
    let files = extract_skill_files(&archive)?;
    let count = files.len();
    let total: u64 = files.iter().map(|(_, b)| b.len() as u64).sum();
    let mut downloaded = 0u64;
    for (index, (rel, bytes)) in files.iter().enumerate() {
        downloaded += bytes.len() as u64;
        progress(Progress {
            phase: "skill",
            downloaded,
            total: Some(total),
            file: Some(rel.clone()),
            index: Some(index + 1),
            count: Some(count),
        });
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
        assert_eq!(
            classify_asset("tablet-skills-4.0.zip"),
            ("skills", "any", "")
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
    fn parses_atom_and_release_assets_html() {
        let atom = r#"<feed><entry>
            <updated>2026-12-14T06:43:57Z</updated>
            <link rel="alternate" href="https://github.com/juebanlin/tablet/releases/tag/v3.3.0"/>
            <title>v3.3.0</title>
            <content type="html">&lt;h2&gt;改动&lt;/h2&gt;&lt;p&gt;说明&lt;/p&gt;</content>
        </entry></feed>"#;
        let entries = parse_atom_entries(atom);
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].tag, "v3.3.0");
        assert_eq!(html_to_text(&entries[0].content_html), "改动\n说明");

        let html = r#"
        <li class="Box-row">
          <a href="/juebanlin/tablet/releases/download/v3.3.0/tablet-cli-3.3.0-linux-x64">x</a>
          <span>sha256:ed2e37ccb273acbca647c808f77e810aec37e5786f9497c516f24220005499fc</span>
          <span class="text-right">11.8 MB</span>
        </li>
        <li class="Box-row">
          <a href="/juebanlin/tablet/releases/download/v3.3.0/SHA256SUMS">x</a>
          <span>sha256:91f7e9029f748c570cb44399f59d929a008e9a0f7088c17417b0217957d11453</span>
          <span class="text-right">1.04 KB</span>
        </li>"#;
        let assets = parse_assets_html(html, "v3.3.0").unwrap();
        assert_eq!(assets.len(), 2);
        let sums = assets.iter().find(|a| a.name == "SHA256SUMS").unwrap();
        assert_eq!(sums.size, 1065);
        assert_eq!(
            sums.sha256.as_deref(),
            Some("91f7e9029f748c570cb44399f59d929a008e9a0f7088c17417b0217957d11453")
        );
        assert_eq!(parse_size("1.5", "MB"), 1572864);
    }

    #[test]
    fn extracts_all_skill_files_from_zip() {
        let mut buf = Vec::new();
        {
            let mut writer = zip::ZipWriter::new(Cursor::new(&mut buf));
            let options = zip::write::SimpleFileOptions::default();
            writer
                .start_file("tablet-3.3.0/skills/tablet/SKILL.md", options)
                .unwrap();
            writer.write_all(b"# skill").unwrap();
            writer
                .start_file("tablet-3.3.0/skills/tablet/references/new.md", options)
                .unwrap();
            writer.write_all(b"new doc").unwrap();
            writer
                .start_file(
                    "tablet-3.3.0/skills/tablet/references/example.tblschema",
                    options,
                )
                .unwrap();
            writer.write_all(b"schema").unwrap();
            // 小 zip（tablet-skills-<ver>.zip）直接以 skills/tablet/ 为根。
            writer
                .start_file("skills/tablet/references/another.md", options)
                .unwrap();
            writer.write_all(b"another").unwrap();
            writer.finish().unwrap();
        }
        let files = extract_skill_files(&buf).unwrap();
        assert!(files.iter().any(|(path, _)| path == "SKILL.md"));
        assert!(files.iter().any(|(path, _)| path == "references/new.md"));
        assert!(files
            .iter()
            .any(|(path, _)| path == "references/example.tblschema"));
        assert!(files
            .iter()
            .any(|(path, _)| path == "references/another.md"));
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
                sha256: None,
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
