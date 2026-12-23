//! In-app updates from the repository's GitHub Releases.
//!
//! At start-up (after a few seconds) and every six hours, while "Check for updates
//! automatically" is on (Settings > General, saved in app.json), the app checks the public
//! `releases/latest` endpoint (no token) through the system `curl` using conditional
//! `If-None-Match` requests backed by a validated local metadata cache, and compares its tag with
//! this build's `CARGO_PKG_VERSION` as semver. A failed check is silent: nothing is shown in
//! the title bar, and Settings shows a sanitized plain-English reason only when the user looks.
//!
//! HTTP 403 responses are classified from sanitized headers and body evidence rather than raw
//! `curl` stderr: quota/abuse evidence is reported as rate limiting with bounded backoff, while
//! plain 403/401 responses are reported as access denied.
//!
//! When the release is newer the title bar shows an "Update" pill. Pressing it downloads
//! `PrimeAgentDesktop-Setup-x64.exe` into `%TEMP%\PrimeAgentDesktop-update\<tag>\`, with the
//! real byte count against the asset's size as the pill's progress, then checks its SHA-256
//! against the release's `SHA256SUMS.txt`. Only a verified installer becomes "Restart to
//! update": pressing that runs it with [`INSTALLER_ARGS`] (Inno Setup, silent with its progress
//! window) and quits the app; the installer starts the new version when it is done. Any
//! failure turns the pill into "Update failed · Retry", with the reason in its tooltip.
//!
//! `PRIME_DESKTOP_SCREENSHOT_UPDATE=available|downloading|ready|failed` puts a made-up v9.9.9 in
//! one of those states for CI screenshots. Debug builds only: release builds ignore it, and in
//! that mode nothing is fetched, downloaded or run.

use std::{
    env,
    fs::{self, OpenOptions},
    io::{self, Read as _, Write as _},
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    sync::atomic::{AtomicU64, Ordering},
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use gpui::{Context, Task};
use semver::Version;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use url::Url;

const LATEST_URL: &str = "https://api.github.com/repos/Khubaib7-del/Prime-Agent-Desktop/releases/latest";
/// The installer asset release.yml publishes.
pub const INSTALLER: &str = "PrimeAgentDesktop-Setup-x64.exe";
/// The checksum asset release.yml publishes (`<sha256>  <file>` per line).
pub const SUMS: &str = "SHA256SUMS.txt";
/// Inno Setup's switches: no wizard pages but its progress window (`/SILENT`), no message
/// boxes, no reboot, close apps holding its files, and `/RELAUNCH=1`, which the installer
/// script (packaging/prime-agent-desktop.iss) reads to start the new version when it is done.
pub const INSTALLER_ARGS: [&str; 6] = [
    "/SILENT",
    "/SUPPRESSMSGBOXES",
    "/NORESTART",
    "/CLOSEAPPLICATIONS",
    "/RELAUNCH=1",
    "/NOREDIRECTIONGUARD",
];
const FIRST_CHECK: Duration = Duration::from_secs(5);
const CHECK_EVERY: Duration = Duration::from_secs(6 * 60 * 60);
const POLL: Duration = Duration::from_millis(250);
const CHECK_TIMEOUT_S: u32 = 20;
const MAX_RESPONSE_BYTES: usize = 2 * 1024 * 1024;
const MAX_HEADER_VALUE_LEN: usize = 256;
const MAX_CONTENT_TYPE_LEN: usize = 128;
const CACHE_SCHEMA_VERSION: u32 = 1;
const MIN_BACKOFF_SECS: u64 = 60;
const MAX_BACKOFF_SECS: u64 = 3600;
const DEFAULT_RATE_LIMIT_BACKOFF_SECS: u64 = 15 * 60;
const SCREENSHOT_ENV: &str = "PRIME_DESKTOP_SCREENSHOT_UPDATE";
const ALLOWED_ASSET_HOSTS: &[&str] = &[
    "github.com",
    "api.github.com",
    "objects.githubusercontent.com",
    "release-assets.githubusercontent.com",
];

static TEMP_SEQ: AtomicU64 = AtomicU64::new(0);

/// This build's version.
pub fn current() -> Version {
    parse_version(env!("CARGO_PKG_VERSION")).unwrap_or_else(|| Version::new(0, 0, 0))
}

/// `v1.2.0` / `1.2.0` as semver.
pub fn parse_version(tag: &str) -> Option<Version> {
    Version::parse(tag.trim().trim_start_matches(['v', 'V'])).ok()
}

/// Whether `tag` is a strictly newer version than `current` (an unreadable tag never is).
pub fn is_newer(tag: &str, current: &Version) -> bool {
    parse_version(tag).is_some_and(|version| version > *current)
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Asset {
    pub name: String,
    #[serde(default)]
    pub size: u64,
    pub browser_download_url: String,
}

/// The latest release, as far as an update needs it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Release {
    pub tag: String,
    pub version: Version,
    pub installer: Asset,
    pub sums: Option<Asset>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct CachedRelease {
    tag: String,
    installer: Asset,
    sums: Option<Asset>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct UpdateCache {
    schema_version: u32,
    endpoint: String,
    etag: String,
    checked_at_unix: u64,
    #[serde(default)]
    release: Option<CachedRelease>,
    #[serde(default)]
    backoff_until_unix: Option<u64>,
}

#[derive(Deserialize)]
struct Latest {
    tag_name: String,
    #[serde(default)]
    draft: bool,
    #[serde(default)]
    prerelease: bool,
    #[serde(default)]
    assets: Vec<Asset>,
}

/// Validates that a release asset URL uses HTTPS (no embedded credentials) and points to an
/// allowed GitHub release host.
fn validate_asset_url(raw: &str, allow_loopback_http: bool) -> Result<(), String> {
    let parsed = Url::parse(raw).map_err(|_| "release asset URL is invalid".to_owned())?;
    if !parsed.username().is_empty() || parsed.password().is_some() {
        return Err("release asset URL must not contain credentials".into());
    }
    let host = parsed.host_str().unwrap_or("").to_ascii_lowercase();
    if host.is_empty() {
        return Err("release asset URL has no host".into());
    }
    if parsed.scheme() == "https" {
        let allowed = ALLOWED_ASSET_HOSTS.contains(&host.as_str())
            || host.ends_with(".githubusercontent.com");
        if allowed {
            return Ok(());
        }
        return Err("release asset URL host is not allowed".into());
    }
    if allow_loopback_http
        && parsed.scheme() == "http"
        && matches!(host.as_str(), "127.0.0.1" | "localhost")
    {
        return Ok(());
    }
    Err("release asset URL must use HTTPS".into())
}

fn validate_release_fields(
    tag: &str,
    installer: &Asset,
    sums: Option<&Asset>,
    allow_loopback_http: bool,
) -> Result<Release, String> {
    let version = parse_version(tag).ok_or_else(|| format!("release tag {tag} is not a version"))?;
    if installer.name != INSTALLER {
        return Err(format!("release installer asset name does not match {INSTALLER}"));
    }
    validate_asset_url(&installer.browser_download_url, allow_loopback_http)?;
    if let Some(sums_asset) = sums {
        if sums_asset.name != SUMS {
            return Err(format!("release checksum asset name does not match {SUMS}"));
        }
        validate_asset_url(&sums_asset.browser_download_url, allow_loopback_http)?;
    }
    Ok(Release {
        tag: tag.to_owned(),
        version,
        installer: installer.clone(),
        sums: sums.cloned(),
    })
}

/// Reads GitHub's `releases/latest` answer with strict HTTPS + GitHub host asset validation.
pub fn parse_latest(json: &str) -> Result<Release, String> {
    parse_latest_with_policy(json, false)
}

fn parse_latest_with_policy(json: &str, allow_loopback_http: bool) -> Result<Release, String> {
    let latest: Latest = serde_json::from_str(json).map_err(|_| "unreadable release metadata".to_owned())?;
    if latest.draft || latest.prerelease {
        return Err("the latest release is a draft or pre-release".into());
    }
    let find = |name: &str| latest.assets.iter().find(|asset| asset.name == name);
    let installer = find(INSTALLER).ok_or_else(|| format!("{} has no {INSTALLER}", latest.tag_name))?;
    validate_release_fields(&latest.tag_name, installer, find(SUMS), allow_loopback_http)
}

/// `SHA256SUMS.txt` lines (`<hash>  <name>`, or `<hash> *<name>`): lowercase hash and name.
/// Lines that are not a 64-digit hex hash and a name are skipped.
pub fn parse_sums(text: &str) -> Vec<(String, String)> {
    text.lines()
        .filter_map(|line| {
            let line = line.trim().trim_start_matches('\u{feff}');
            let (hash, name) = line.split_once(char::is_whitespace)?;
            let name = name.trim().trim_start_matches('*').trim();
            let valid = hash.len() == 64 && hash.chars().all(|c| c.is_ascii_hexdigit()) && !name.is_empty();
            valid.then(|| (hash.to_ascii_lowercase(), name.to_owned()))
        })
        .collect()
}

/// The hash `SHA256SUMS.txt` gives for `name`.
pub fn sum_for(text: &str, name: &str) -> Option<String> {
    parse_sums(text).into_iter().find(|(_, file)| file == name).map(|(hash, _)| hash)
}

/// A file's SHA-256, lowercase hex.
pub fn sha256_file(path: &Path) -> io::Result<String> {
    let mut file = fs::File::open(path)?;
    let mut hasher = Sha256::new();
    let mut buffer = vec![0u8; 1 << 16];
    loop {
        let read = file.read(&mut buffer)?;
        if read == 0 {
            break;
        }
        hasher.update(&buffer[..read]);
    }
    Ok(hasher.finalize().iter().map(|byte| format!("{byte:02x}")).collect())
}

// ── Sanitized HTTP transport, classification, cache & backoff ──

#[derive(Clone, Debug, PartialEq, Eq)]
enum RetryAfter {
    Seconds(u64),
    HttpDate(SystemTime),
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct ResponseHeaders {
    etag: Option<String>,
    retry_after: Option<RetryAfter>,
    rate_limit_limit: Option<u64>,
    rate_limit_remaining: Option<u64>,
    rate_limit_reset: Option<u64>,
    content_type: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct HttpResponse {
    status: u16,
    headers: ResponseHeaders,
    body: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum TransportError {
    CurlUnavailable,
    Offline,
    TimedOut,
    TlsError,
    ResponseTooLarge,
    NetworkError,
}

impl TransportError {
    fn from_curl_exit(code: Option<i32>) -> Self {
        match code {
            Some(6 | 7 | 52 | 56) => Self::Offline,
            Some(28) => Self::TimedOut,
            Some(35 | 51 | 60 | 77) => Self::TlsError,
            Some(63) => Self::ResponseTooLarge,
            _ => Self::NetworkError,
        }
    }

    fn message(self) -> &'static str {
        match self {
            Self::CurlUnavailable => "system network client (curl) is unavailable",
            Self::Offline => "could not reach GitHub (offline or network error)",
            Self::TimedOut => "update request timed out",
            Self::TlsError => "secure connection to GitHub failed",
            Self::ResponseTooLarge => "update server response exceeded size limit",
            Self::NetworkError => "network request failed",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum CheckError {
    RateLimited {
        retry_after: Option<Duration>,
        reset_at: Option<SystemTime>,
    },
    AccessDenied {
        status: u16,
    },
    Transport(TransportError),
    ServerError {
        status: u16,
    },
    MalformedResponse(String),
    CacheInvalid(String),
}

impl CheckError {
    fn is_rate_limited(&self) -> bool {
        matches!(self, Self::RateLimited { .. })
    }

    fn user_message(&self, now: SystemTime) -> String {
        match self {
            Self::RateLimited {
                retry_after,
                reset_at,
            } => {
                let wait = retry_after.or_else(|| reset_at.and_then(|t| t.duration_since(now).ok()));
                match wait {
                    Some(dur) => format!("GitHub rate limit reached; try again in {}", format_wait(dur)),
                    None => "GitHub rate limit reached; try again later".into(),
                }
            }
            Self::AccessDenied { status } => format!("Update server denied access (HTTP {status})"),
            Self::Transport(err) => err.message().to_owned(),
            Self::ServerError { status: 404 } => "No published release found (HTTP 404)".into(),
            Self::ServerError { status } => format!("GitHub returned HTTP {status}"),
            Self::MalformedResponse(reason) => reason.clone(),
            Self::CacheInvalid(reason) => format!("update cache error ({reason})"),
        }
    }
}

fn format_wait(dur: Duration) -> String {
    let secs = dur.as_secs().max(1);
    if secs < 90 {
        if secs == 1 {
            "1 second".into()
        } else {
            format!("{secs} seconds")
        }
    } else {
        let mins = secs.div_ceil(60);
        if mins == 1 {
            "about 1 minute".into()
        } else {
            format!("about {mins} minutes")
        }
    }
}

fn sanitize_header_value(raw: &str, max_len: usize) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty()
        || trimmed.len() > max_len
        || !trimmed.bytes().all(|b| (0x20..=0x7e).contains(&b))
    {
        return None;
    }
    Some(trimmed.to_owned())
}

fn parse_http_date_imf_fixdate(raw: &str) -> Option<SystemTime> {
    // Standard RFC 9110 IMF-fixdate: "Wed, 21 Oct 2015 07:28:00 GMT"
    let parts: Vec<&str> = raw.split_whitespace().collect();
    if parts.len() != 6 || parts[5] != "GMT" {
        return None;
    }
    let day: i64 = parts[1].parse().ok()?;
    let month: i64 = match parts[2] {
        "Jan" => 1,
        "Feb" => 2,
        "Mar" => 3,
        "Apr" => 4,
        "May" => 5,
        "Jun" => 6,
        "Jul" => 7,
        "Aug" => 8,
        "Sep" => 9,
        "Oct" => 10,
        "Nov" => 11,
        "Dec" => 12,
        _ => return None,
    };
    let year: i64 = parts[3].parse().ok()?;
    let mut hms = parts[4].split(':');
    let hour: i64 = hms.next()?.parse().ok()?;
    let minute: i64 = hms.next()?.parse().ok()?;
    let second: i64 = hms.next()?.parse().ok()?;
    if hms.next().is_some()
        || !(1..=31).contains(&day)
        || !(0..=23).contains(&hour)
        || !(0..=59).contains(&minute)
        || !(0..=60).contains(&second)
        || year < 1970
    {
        return None;
    }
    // Howard Hinnant's civil-from-days inverse for Gregorian calendar.
    let y = year - if month <= 2 { 1 } else { 0 };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let m = month;
    let doy = (153 * (m + if m > 2 { -3 } else { 9 }) + 2) / 5 + day - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146_097 + doe - 719_468;
    let secs = days.checked_mul(86_400)? + hour * 3600 + minute * 60 + second;
    if secs < 0 {
        return None;
    }
    Some(UNIX_EPOCH + Duration::from_secs(secs as u64))
}

fn parse_retry_after(raw: &str) -> Option<RetryAfter> {
    let trimmed = raw.trim();
    if let Ok(secs) = trimmed.parse::<u64>() {
        return Some(RetryAfter::Seconds(secs));
    }
    parse_http_date_imf_fixdate(trimmed).map(RetryAfter::HttpDate)
}

/// Parses `--dump-header` output, returning allowlisted sanitized headers from the **final**
/// `HTTP/...` response block only (redirect-safe).
fn parse_final_headers(raw: &str) -> ResponseHeaders {
    let mut final_block: Vec<&str> = Vec::new();
    let mut current_block: Vec<&str> = Vec::new();
    let mut saw_status = false;
    for line in raw.lines() {
        let trimmed = line.trim_end_matches('\r');
        if trimmed.starts_with("HTTP/") {
            if saw_status {
                current_block.clear();
            }
            saw_status = true;
            continue;
        }
        if !saw_status {
            continue;
        }
        if trimmed.is_empty() {
            if !current_block.is_empty() {
                final_block = std::mem::take(&mut current_block);
            }
            continue;
        }
        current_block.push(trimmed);
    }
    if !current_block.is_empty() {
        final_block = current_block;
    }

    let mut headers = ResponseHeaders::default();
    for line in final_block {
        let Some((name, val)) = line.split_once(':') else {
            continue;
        };
        let lower = name.trim().to_ascii_lowercase();
        match lower.as_str() {
            "etag" => {
                headers.etag = sanitize_header_value(val, MAX_HEADER_VALUE_LEN);
            }
            "retry-after" => {
                headers.retry_after =
                    sanitize_header_value(val, MAX_HEADER_VALUE_LEN).and_then(|v| parse_retry_after(&v));
            }
            "x-ratelimit-limit" => {
                headers.rate_limit_limit = val.trim().parse::<u64>().ok();
            }
            "x-ratelimit-remaining" => {
                headers.rate_limit_remaining = val.trim().parse::<u64>().ok();
            }
            "x-ratelimit-reset" => {
                headers.rate_limit_reset = val.trim().parse::<u64>().ok();
            }
            "content-type" => {
                let media = val.split(';').next().unwrap_or("").trim().to_ascii_lowercase();
                headers.content_type = sanitize_header_value(&media, MAX_CONTENT_TYPE_LEN);
            }
            _ => {}
        }
    }
    headers
}

fn body_indicates_rate_limit(body: &str) -> bool {
    let Ok(val) = serde_json::from_str::<serde_json::Value>(body) else {
        return false;
    };
    let Some(msg) = val.get("message").and_then(|v| v.as_str()) else {
        return false;
    };
    let lower = msg.to_ascii_lowercase();
    lower.contains("rate limit") || lower.contains("abuse detection")
}

fn classify_rate_limit_wait(headers: &ResponseHeaders, now: SystemTime) -> (Option<Duration>, Option<SystemTime>) {
    let retry_after = headers.retry_after.as_ref().and_then(|ra| match ra {
        RetryAfter::Seconds(secs) => Some(Duration::from_secs(*secs)),
        RetryAfter::HttpDate(when) => when.duration_since(now).ok(),
    });
    let reset_at = headers
        .rate_limit_reset
        .map(|epoch| UNIX_EPOCH + Duration::from_secs(epoch));
    (retry_after, reset_at)
}

fn clamp_backoff(dur: Duration) -> Duration {
    Duration::from_secs(dur.as_secs().clamp(MIN_BACKOFF_SECS, MAX_BACKOFF_SECS))
}

fn compute_rate_limit_backoff(
    retry_after: Option<Duration>,
    reset_at: Option<SystemTime>,
    now: SystemTime,
) -> Duration {
    let raw = retry_after
        .or_else(|| reset_at.and_then(|t| t.duration_since(now).ok()))
        .unwrap_or_else(|| Duration::from_secs(DEFAULT_RATE_LIMIT_BACKOFF_SECS));
    clamp_backoff(raw)
}

fn compute_failure_backoff(consecutive_failures: u32) -> Duration {
    let secs = match consecutive_failures {
        0 | 1 => 60,
        2 => 300,
        3 => 900,
        _ => MAX_BACKOFF_SECS,
    };
    clamp_backoff(Duration::from_secs(secs))
}

fn unix_secs(time: SystemTime) -> u64 {
    time.duration_since(UNIX_EPOCH).unwrap_or_default().as_secs()
}

fn default_cache_path() -> PathBuf {
    env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .map(|dir| dir.join("Prime Agent Desktop").join("update-cache.json"))
        .unwrap_or_else(|| env::temp_dir().join("PrimeAgentDesktop-update-cache.json"))
}

fn load_cache(
    path: &Path,
    endpoint: &str,
    now: SystemTime,
    allow_loopback_http: bool,
) -> (Option<(String, Release)>, Option<SystemTime>) {
    let Ok(bytes) = fs::read(path) else {
        return (None, None);
    };
    let Ok(cache) = serde_json::from_slice::<UpdateCache>(&bytes) else {
        return (None, None);
    };
    if cache.schema_version != CACHE_SCHEMA_VERSION || cache.endpoint != endpoint {
        return (None, None);
    }
    let now_s = unix_secs(now);
    let backoff = cache
        .backoff_until_unix
        .filter(|&until| until > now_s)
        .map(|until| UNIX_EPOCH + Duration::from_secs(until.min(now_s.saturating_add(MAX_BACKOFF_SECS))));
    let valid_entry = sanitize_header_value(&cache.etag, MAX_HEADER_VALUE_LEN).and_then(|etag| {
        let rel = cache.release.as_ref()?;
        let validated = validate_release_fields(
            &rel.tag,
            &rel.installer,
            rel.sums.as_ref(),
            allow_loopback_http,
        )
        .ok()?;
        Some((etag, validated))
    });
    (valid_entry, backoff)
}

fn save_cache(
    path: &Path,
    endpoint: &str,
    etag: &str,
    release: Option<&Release>,
    checked_at: SystemTime,
    backoff_until: Option<SystemTime>,
) -> io::Result<()> {
    let Some(clean_etag) = sanitize_header_value(etag, MAX_HEADER_VALUE_LEN) else {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, "invalid etag"));
    };
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let cache = UpdateCache {
        schema_version: CACHE_SCHEMA_VERSION,
        endpoint: endpoint.to_owned(),
        etag: clean_etag,
        checked_at_unix: unix_secs(checked_at),
        release: release.map(|r| CachedRelease {
            tag: r.tag.clone(),
            installer: r.installer.clone(),
            sums: r.sums.clone(),
        }),
        backoff_until_unix: backoff_until.map(unix_secs),
    };
    let bytes = serde_json::to_vec(&cache)?;
    let seq = TEMP_SEQ.fetch_add(1, Ordering::Relaxed);
    let tmp = path.with_extension(format!("json.{}.{seq}.tmp", std::process::id()));
    let res = (|| -> io::Result<()> {
        let mut file = OpenOptions::new().create_new(true).write(true).open(&tmp)?;
        file.write_all(&bytes)?;
        file.sync_all()?;
        drop(file);
        fs::rename(&tmp, path)
    })();
    if res.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    res
}

fn save_backoff_only(path: &Path, endpoint: &str, now: SystemTime, backoff_until: SystemTime) {
    let (existing, _) = load_cache(path, endpoint, now, true);
    let (etag, rel) = match existing {
        Some((etag, rel)) => (etag, Some(rel)),
        None => ("\"none\"".to_owned(), None),
    };
    let _ = save_cache(path, endpoint, &etag, rel.as_ref(), now, Some(backoff_until));
}

trait Fetcher {
    fn get(
        &self,
        url: &str,
        accept: &str,
        if_none_match: Option<&str>,
    ) -> Result<HttpResponse, TransportError>;
}

struct TempFileGuard(PathBuf);

impl Drop for TempFileGuard {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
    }
}

fn curl_config_quote(value: &str) -> Result<String, TransportError> {
    if value.contains(['\r', '\n', '\0']) {
        return Err(TransportError::NetworkError);
    }
    Ok(format!("\"{}\"", value.replace('\\', "\\\\").replace('"', "\\\"")))
}

struct CurlFetcher {
    allow_loopback_http: bool,
}

impl CurlFetcher {
    fn production() -> Self {
        Self {
            allow_loopback_http: false,
        }
    }
}

impl Fetcher for CurlFetcher {
    fn get(
        &self,
        url: &str,
        accept: &str,
        if_none_match: Option<&str>,
    ) -> Result<HttpResponse, TransportError> {
        let seq = TEMP_SEQ.fetch_add(1, Ordering::Relaxed);
        let dir = env::temp_dir();
        let hdr_guard = TempFileGuard(dir.join(format!("pad-upd-hdr-{}-{seq}.tmp", std::process::id())));
        let body_guard = TempFileGuard(dir.join(format!("pad-upd-body-{}-{seq}.tmp", std::process::id())));

        let mut config = format!("url = {}\n", curl_config_quote(url)?);
        config.push_str(&format!(
            "header = {}\n",
            curl_config_quote(&format!("Accept: {accept}"))?
        ));
        if url.starts_with("https://api.github.com/") {
            config.push_str("header = \"X-GitHub-Api-Version: 2022-11-28\"\n");
        }
        if let Some(etag) = if_none_match.and_then(|e| sanitize_header_value(e, MAX_HEADER_VALUE_LEN)) {
            config.push_str(&format!(
                "header = {}\n",
                curl_config_quote(&format!("If-None-Match: {etag}"))?
            ));
        }

        let mut command = Command::new(crate::provider_test::curl());
        command.args([
            "--silent",
            "--show-error",
            "--location",
            "--max-redirs",
            "5",
            "--max-time",
            &CHECK_TIMEOUT_S.to_string(),
            "--max-filesize",
            &MAX_RESPONSE_BYTES.to_string(),
            "--user-agent",
            concat!("PrimeAgentDesktop/", env!("CARGO_PKG_VERSION")),
            "--dump-header",
        ]);
        command.arg(&hdr_guard.0);
        command.arg("--output");
        command.arg(&body_guard.0);
        command.args(["--write-out", "%{http_code}"]);
        if !self.allow_loopback_http {
            command.args(["--proto", "=https", "--proto-redir", "=https"]);
        }
        command.args(["--config", "-"]);
        command
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            command.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
        }

        let mut child = command.spawn().map_err(|_| TransportError::CurlUnavailable)?;
        if let Some(mut stdin) = child.stdin.take() {
            let _ = stdin.write_all(config.as_bytes());
        }
        let output = child
            .wait_with_output()
            .map_err(|_| TransportError::NetworkError)?;
        if !output.status.success() {
            return Err(TransportError::from_curl_exit(output.status.code()));
        }
        let status_text = String::from_utf8_lossy(&output.stdout).trim().to_owned();
        let status = status_text
            .parse::<u16>()
            .map_err(|_| TransportError::NetworkError)?;
        if status == 0 {
            return Err(TransportError::Offline);
        }
        let headers_raw = fs::read_to_string(&hdr_guard.0).unwrap_or_default();
        let headers = parse_final_headers(&headers_raw);
        let body_bytes = fs::read(&body_guard.0).unwrap_or_default();
        if body_bytes.len() > MAX_RESPONSE_BYTES {
            return Err(TransportError::ResponseTooLarge);
        }
        let body = String::from_utf8(body_bytes).map_err(|_| TransportError::NetworkError)?;
        Ok(HttpResponse {
            status,
            headers,
            body,
        })
    }
}

struct CheckOutcome {
    result: Result<Release, CheckError>,
    backoff_until: Option<SystemTime>,
}

fn check_latest_with(
    fetcher: &impl Fetcher,
    endpoint: &str,
    cache_path: &Path,
    now: SystemTime,
    allow_loopback_http: bool,
) -> CheckOutcome {
    let (cached, _) = load_cache(cache_path, endpoint, now, allow_loopback_http);
    let initial_etag = cached.as_ref().map(|(etag, _)| etag.as_str());
    let mut resp = match fetcher.get(endpoint, "application/vnd.github+json", initial_etag) {
        Ok(r) => r,
        Err(err) => {
            return CheckOutcome {
                result: Err(CheckError::Transport(err)),
                backoff_until: None,
            };
        }
    };

    // Defensive single unconditional retry if 304 arrived with no validated cache.
    if resp.status == 304 && cached.is_none() {
        resp = match fetcher.get(endpoint, "application/vnd.github+json", None) {
            Ok(r) => r,
            Err(err) => {
                return CheckOutcome {
                    result: Err(CheckError::Transport(err)),
                    backoff_until: None,
                };
            }
        };
    }

    match resp.status {
        200 => {
            if let Some(ct) = resp.headers.content_type.as_deref()
                && !ct.contains("json")
            {
                return CheckOutcome {
                    result: Err(CheckError::MalformedResponse(
                        "update server returned unexpected non-JSON content".into(),
                    )),
                    backoff_until: None,
                };
            }
            match parse_latest_with_policy(&resp.body, allow_loopback_http) {
                Ok(release) => {
                    if let Some(etag) = resp.headers.etag.as_deref() {
                        let _ = save_cache(cache_path, endpoint, etag, Some(&release), now, None);
                    }
                    CheckOutcome {
                        result: Ok(release),
                        backoff_until: None,
                    }
                }
                Err(reason) => CheckOutcome {
                    result: Err(CheckError::MalformedResponse(reason)),
                    backoff_until: None,
                },
            }
        }
        304 => {
            if let Some((old_etag, release)) = cached {
                let etag = resp.headers.etag.unwrap_or(old_etag);
                let _ = save_cache(cache_path, endpoint, &etag, Some(&release), now, None);
                CheckOutcome {
                    result: Ok(release),
                    backoff_until: None,
                }
            } else {
                CheckOutcome {
                    result: Err(CheckError::CacheInvalid(
                        "received HTTP 304 with no valid cached release".into(),
                    )),
                    backoff_until: None,
                }
            }
        }
        429 => {
            let (retry_after, reset_at) = classify_rate_limit_wait(&resp.headers, now);
            let wait = compute_rate_limit_backoff(retry_after, reset_at, now);
            let until = now + wait;
            save_backoff_only(cache_path, endpoint, now, until);
            CheckOutcome {
                result: Err(CheckError::RateLimited {
                    retry_after: Some(wait),
                    reset_at,
                }),
                backoff_until: Some(until),
            }
        }
        403 => {
            let has_quota_evidence = resp.headers.rate_limit_remaining == Some(0)
                || resp.headers.retry_after.is_some()
                || body_indicates_rate_limit(&resp.body);
            if has_quota_evidence {
                let (retry_after, reset_at) = classify_rate_limit_wait(&resp.headers, now);
                let wait = compute_rate_limit_backoff(retry_after, reset_at, now);
                let until = now + wait;
                save_backoff_only(cache_path, endpoint, now, until);
                CheckOutcome {
                    result: Err(CheckError::RateLimited {
                        retry_after: Some(wait),
                        reset_at,
                    }),
                    backoff_until: Some(until),
                }
            } else {
                CheckOutcome {
                    result: Err(CheckError::AccessDenied { status: 403 }),
                    backoff_until: None,
                }
            }
        }
        401 => CheckOutcome {
            result: Err(CheckError::AccessDenied { status: 401 }),
            backoff_until: None,
        },
        status => CheckOutcome {
            result: Err(CheckError::ServerError { status }),
            backoff_until: None,
        },
    }
}

/// Where the update is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Status {
    /// Not checked yet.
    Idle,
    UpToDate,
    /// The last check failed (silent; Settings shows the reason).
    CheckFailed(String),
    Available(Release),
    Downloading { release: Release, received: u64, total: u64 },
    /// Downloaded and verified.
    Ready { release: Release, path: PathBuf },
    Failed { release: Release, reason: String },
}

/// What the title bar shows.
#[derive(Clone, Debug, PartialEq)]
pub enum Pill {
    Update,
    /// `fraction` is `None` when the size is unknown.
    Downloading { fraction: Option<f32>, received: u64 },
    Restart,
    Failed(String),
}

impl Status {
    pub fn pill(&self) -> Option<Pill> {
        match self {
            Status::Available(_) => Some(Pill::Update),
            Status::Downloading { received, total, .. } => Some(Pill::Downloading {
                fraction: (*total > 0).then(|| (*received as f32 / *total as f32).clamp(0., 1.)),
                received: *received,
            }),
            Status::Ready { .. } => Some(Pill::Restart),
            Status::Failed { reason, .. } => Some(Pill::Failed(reason.clone())),
            Status::Idle | Status::UpToDate | Status::CheckFailed(_) => None,
        }
    }

    /// The release on offer, if any.
    pub fn release(&self) -> Option<&Release> {
        match self {
            Status::Available(release)
            | Status::Downloading { release, .. }
            | Status::Ready { release, .. }
            | Status::Failed { release, .. } => Some(release),
            Status::Idle | Status::UpToDate | Status::CheckFailed(_) => None,
        }
    }

    /// A check finished. A download in progress or a verified installer is never replaced; a
    /// failed check never hides an update already on offer.
    pub fn checked(&mut self, result: Result<Release, String>, current: &Version) {
        if matches!(self, Status::Downloading { .. } | Status::Ready { .. }) {
            return;
        }
        *self = match result {
            Ok(release) if release.version > *current => match self {
                Status::Failed { release: failed, .. } if failed.tag == release.tag => return,
                _ => Status::Available(release),
            },
            Ok(_) => Status::UpToDate,
            Err(_) if self.release().is_some() => return,
            Err(reason) => Status::CheckFailed(reason),
        };
    }

    /// Starts (or retries) the download; the release to fetch.
    pub fn begin_download(&mut self) -> Option<Release> {
        let release = match self {
            Status::Available(release) | Status::Failed { release, .. } => release.clone(),
            _ => return None,
        };
        *self = Status::Downloading { total: release.installer.size, release: release.clone(), received: 0 };
        Some(release)
    }

    pub fn progress(&mut self, bytes: u64) {
        if let Status::Downloading { received, .. } = self {
            *received = bytes;
        }
    }

    /// The download (and its verification) finished.
    pub fn downloaded(&mut self, result: Result<PathBuf, String>) {
        if let Status::Downloading { release, .. } = self {
            let release = release.clone();
            *self = match result {
                Ok(path) => Status::Ready { release, path },
                Err(reason) => Status::Failed { release, reason },
            };
        }
    }

    /// The verified installer to run, if there is one.
    pub fn installer(&self) -> Option<&Path> {
        match self {
            Status::Ready { path, .. } => Some(path),
            _ => None,
        }
    }

    /// Running the installer failed.
    pub fn install_failed(&mut self, reason: String) {
        if let Status::Ready { release, .. } = self {
            *self = Status::Failed { release: release.clone(), reason };
        }
    }
}

/// The app's one updater (an entity the shell and Settings observe).
pub struct Updater {
    pub status: Status,
    pub checking: bool,
    pub auto: bool,
    pub last_checked: Option<SystemTime>,
    backoff_until: Option<SystemTime>,
    rate_limited_until: Option<SystemTime>,
    consecutive_failures: u32,
    current: Version,
    /// The CI screenshot state is on: nothing is fetched or run.
    screenshot: bool,
    schedule: Option<Task<()>>,
    work: Option<Task<()>>,
}

impl Updater {
    pub fn new(auto: bool, cx: &mut Context<Self>) -> Self {
        let mut updater = Self {
            status: Status::Idle,
            checking: false,
            auto,
            last_checked: None,
            backoff_until: None,
            rate_limited_until: None,
            consecutive_failures: 0,
            current: current(),
            screenshot: false,
            schedule: None,
            work: None,
        };
        if let Some(status) = screenshot_status() {
            updater.status = status;
            updater.screenshot = true;
            updater.last_checked = Some(SystemTime::now());
        } else {
            updater.reschedule(cx);
        }
        updater
    }

    /// "Check for updates automatically".
    pub fn set_auto(&mut self, auto: bool, cx: &mut Context<Self>) {
        self.auto = auto;
        self.reschedule(cx);
        cx.notify();
    }

    fn reschedule(&mut self, cx: &mut Context<Self>) {
        if !self.auto || self.screenshot {
            self.schedule = None;
            return;
        }
        let now = SystemTime::now();
        let since_last = self
            .last_checked
            .and_then(|t| now.duration_since(t).ok())
            .map(|elapsed| CHECK_EVERY.saturating_sub(elapsed));
        let wait_backoff = self
            .backoff_until
            .and_then(|until| until.duration_since(now).ok())
            .unwrap_or(Duration::ZERO);
        let initial_delay = since_last.unwrap_or(FIRST_CHECK).max(wait_backoff);
        self.schedule = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(initial_delay).await;
            loop {
                if this.update(cx, |updater, cx| updater.check_internal(true, cx)).is_err() {
                    break;
                }
                cx.background_executor().timer(CHECK_EVERY).await;
            }
        }));
    }

    /// Asks GitHub for the latest release (Settings' "Check for updates").
    pub fn check(&mut self, cx: &mut Context<Self>) {
        self.check_internal(false, cx);
    }

    fn check_internal(&mut self, scheduled: bool, cx: &mut Context<Self>) {
        if self.checking || self.screenshot || matches!(self.status, Status::Downloading { .. }) {
            return;
        }
        let now = SystemTime::now();
        if scheduled
            && let Some(until) = self.backoff_until
            && now < until
        {
            return;
        }
        if !scheduled
            && let Some(until) = self.rate_limited_until
            && let Ok(remaining) = until.duration_since(now)
            && !remaining.is_zero()
        {
            let msg = CheckError::RateLimited {
                retry_after: Some(remaining),
                reset_at: Some(until),
            }
            .user_message(now);
            let current = self.current.clone();
            self.status.checked(Err(msg), &current);
            cx.notify();
            return;
        }

        self.checking = true;
        cx.notify();
        let cache_path = default_cache_path();
        let fetch = cx.background_executor().spawn(async move {
            let now = SystemTime::now();
            // Honor persisted rate-limit backoff across restarts without issuing a request.
            let (_, persisted_backoff) = load_cache(&cache_path, LATEST_URL, now, false);
            if let Some(until) = persisted_backoff
                && now < until
            {
                let remaining = until.duration_since(now).unwrap_or_default();
                return CheckOutcome {
                    result: Err(CheckError::RateLimited {
                        retry_after: Some(remaining),
                        reset_at: Some(until),
                    }),
                    backoff_until: Some(until),
                };
            }
            check_latest_with(&CurlFetcher::production(), LATEST_URL, &cache_path, now, false)
        });
        cx.spawn(async move |this, cx| {
            let outcome = fetch.await;
            let _ = this.update(cx, |updater, cx| {
                let now = SystemTime::now();
                updater.checking = false;
                updater.last_checked = Some(now);
                let current = updater.current.clone();
                match outcome.result {
                    Ok(release) => {
                        updater.consecutive_failures = 0;
                        updater.backoff_until = None;
                        updater.rate_limited_until = None;
                        updater.status.checked(Ok(release), &current);
                    }
                    Err(err) => {
                        updater.consecutive_failures = updater.consecutive_failures.saturating_add(1);
                        let is_rl = err.is_rate_limited();
                        let wait = outcome
                            .backoff_until
                            .and_then(|u| u.duration_since(now).ok())
                            .unwrap_or_else(|| compute_failure_backoff(updater.consecutive_failures));
                        let until = now + clamp_backoff(wait);
                        updater.backoff_until = Some(until);
                        if is_rl {
                            updater.rate_limited_until = outcome.backoff_until.or(Some(until));
                        }
                        updater.status.checked(Err(err.user_message(now)), &current);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// The pill was pressed.
    pub fn press(&mut self, cx: &mut Context<Self>) {
        if self.screenshot {
            return;
        }
        if self.status.installer().is_some() {
            self.install(cx);
        } else {
            self.download(cx);
        }
    }

    fn download(&mut self, cx: &mut Context<Self>) {
        let Some(release) = self.status.begin_download() else { return };
        cx.notify();
        self.work = Some(cx.spawn(async move |this, cx| {
            let result: Result<PathBuf, String> = async {
                validate_asset_url(&release.installer.browser_download_url, false)?;
                let dir = std::env::temp_dir().join("PrimeAgentDesktop-update").join(&release.tag);
                fs::create_dir_all(&dir).map_err(|error| format!("could not make {} ({error})", dir.display()))?;
                let part = dir.join(format!("{INSTALLER}.part"));
                let _ = fs::remove_file(&part);
                let mut child = start_download(&release.installer.browser_download_url, &part)?;
                let status = loop {
                    cx.background_executor().timer(POLL).await;
                    match child.try_wait() {
                        Ok(Some(status)) => break status,
                        Ok(None) => {
                            let bytes = fs::metadata(&part).map(|m| m.len()).unwrap_or(0);
                            if this.update(cx, |u, cx| {
                                u.status.progress(bytes);
                                cx.notify();
                            })
                            .is_err()
                            {
                                let _ = child.kill();
                                return Err("the app closed".into());
                            }
                        }
                        Err(_) => return Err("the download failed".into()),
                    }
                };
                if !status.success() {
                    return Err(TransportError::from_curl_exit(status.code()).message().to_owned());
                }
                let bytes = fs::metadata(&part).map(|m| m.len()).unwrap_or(0);
                let _ = this.update(cx, |u, cx| {
                    u.status.progress(bytes);
                    cx.notify();
                });
                let sums = release.sums.clone();
                let path = dir.join(INSTALLER);
                cx.background_executor()
                    .spawn(async move {
                        let sums = sums.ok_or_else(|| format!("the release has no {SUMS} to verify the installer"))?;
                        validate_asset_url(&sums.browser_download_url, false)?;
                        let resp = CurlFetcher::production()
                            .get(&sums.browser_download_url, "*/*", None)
                            .map_err(|err| err.message().to_owned())?;
                        if resp.status != 200 {
                            return Err(format!("could not download {SUMS} (HTTP {})", resp.status));
                        }
                        let expected = sum_for(&resp.body, INSTALLER)
                            .ok_or_else(|| format!("{SUMS} has no line for {INSTALLER}"))?;
                        let actual = sha256_file(&part)
                            .map_err(|error| format!("could not read the download ({error})"))?;
                        if actual != expected {
                            let _ = fs::remove_file(&part);
                            return Err("the download's SHA-256 does not match SHA256SUMS.txt".into());
                        }
                        let _ = fs::remove_file(&path);
                        fs::rename(&part, &path)
                            .map_err(|error| format!("could not save the installer ({error})"))?;
                        Ok::<PathBuf, String>(path)
                    })
                    .await
            }
            .await;
            let _ = this.update(cx, |updater, cx| {
                updater.status.downloaded(result);
                cx.notify();
            });
        }));
    }

    fn install(&mut self, cx: &mut Context<Self>) {
        let Some(path) = self.status.installer().map(Path::to_path_buf) else { return };
        match Command::new(&path).args(INSTALLER_ARGS).spawn() {
            Ok(_) => {
                crate::crash::append(&format!("update: running {}", path.display()));
                cx.quit();
            }
            Err(error) => {
                self.status.install_failed(format!("could not start the installer ({error})"));
                cx.notify();
            }
        }
    }
}

/// The CI screenshot state (debug builds only).
fn screenshot_status() -> Option<Status> {
    if !cfg!(debug_assertions) {
        return None;
    }
    let state = std::env::var(SCREENSHOT_ENV).ok()?;
    let asset = |name: &str, size| Asset {
        name: name.into(),
        size,
        browser_download_url: format!("https://example.invalid/{name}"),
    };
    let release = Release {
        tag: "v9.9.9".into(),
        version: Version::new(9, 9, 9),
        installer: asset(INSTALLER, 100 << 20),
        sums: Some(asset(SUMS, 200)),
    };
    Some(match state.trim() {
        "available" => Status::Available(release),
        "downloading" => Status::Downloading { received: 42 << 20, total: release.installer.size, release },
        "ready" => Status::Ready { release, path: PathBuf::from(INSTALLER) },
        "failed" => Status::Failed { release, reason: "the download's SHA-256 does not match SHA256SUMS.txt".into() },
        _ => return None,
    })
}

fn start_download(url: &str, to: &Path) -> Result<Child, String> {
    let mut command = Command::new(crate::provider_test::curl());
    command.args([
        "--silent",
        "--show-error",
        "--fail",
        "--location",
        "--proto",
        "=https",
        "--proto-redir",
        "=https",
        "--retry",
        "2",
        "--user-agent",
        concat!("PrimeAgentDesktop/", env!("CARGO_PKG_VERSION")),
        "--output",
    ]);
    command.arg(to).arg("--config").arg("-");
    command
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    }
    let config = format!("url = {}\n", curl_config_quote(url).map_err(|e| e.message().to_owned())?);
    let mut child = command
        .spawn()
        .map_err(|_| TransportError::CurlUnavailable.message().to_owned())?;
    if let Some(mut stdin) = child.stdin.take() {
        let _ = stdin.write_all(config.as_bytes());
    }
    Ok(child)
}

/// How long ago the last check was, for Settings ("5 minutes ago").
pub fn checked_ago(at: SystemTime, now: SystemTime) -> String {
    let minutes = now.duration_since(at).map(|d| d.as_secs() / 60).unwrap_or(0);
    match minutes {
        0 => "just now".into(),
        1 => "1 minute ago".into(),
        m if m < 60 => format!("{m} minutes ago"),
        m if m < 120 => "1 hour ago".into(),
        m if m < 48 * 60 => format!("{} hours ago", m / 60),
        m => format!("{} days ago", m / (24 * 60)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{cell::RefCell, collections::VecDeque, net::TcpListener, thread};

    fn release(tag: &str) -> Release {
        Release {
            tag: tag.into(),
            version: parse_version(tag).unwrap(),
            installer: Asset {
                name: INSTALLER.into(),
                size: 1000,
                browser_download_url: "https://github.com/Khubaib7-del/Prime-Agent-Desktop/releases/download/v1.2.0/PrimeAgentDesktop-Setup-x64.exe".into(),
            },
            sums: None,
        }
    }

    fn sample_json(tag: &str, url: &str) -> String {
        format!(
            r#"{{"tag_name":"{tag}","draft":false,"prerelease":false,"assets":[
                {{"name":"{INSTALLER}","size":123,"browser_download_url":"{url}"}},
                {{"name":"{SUMS}","size":200,"browser_download_url":"https://github.com/Khubaib7-del/Prime-Agent-Desktop/releases/download/{tag}/{SUMS}"}}]}}"#
        )
    }

    fn scratch_cache(name: &str) -> PathBuf {
        let dir = env::temp_dir().join(format!("pad-upd-test-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir.join("update-cache.json")
    }

    struct MockFetcher {
        responses: RefCell<VecDeque<Result<HttpResponse, TransportError>>>,
        seen_etags: RefCell<Vec<Option<String>>>,
    }

    impl MockFetcher {
        fn new(items: Vec<Result<HttpResponse, TransportError>>) -> Self {
            Self {
                responses: RefCell::new(items.into()),
                seen_etags: RefCell::new(Vec::new()),
            }
        }
    }

    impl Fetcher for MockFetcher {
        fn get(
            &self,
            _url: &str,
            _accept: &str,
            if_none_match: Option<&str>,
        ) -> Result<HttpResponse, TransportError> {
            self.seen_etags
                .borrow_mut()
                .push(if_none_match.map(str::to_owned));
            self.responses.borrow_mut().pop_front().expect("mock response")
        }
    }

    #[test]
    fn versions_compare_as_semver() {
        let base = parse_version("1.1.0").unwrap();
        assert!(is_newer("v1.2.0", &base));
        assert!(is_newer("1.1.1", &base));
        assert!(is_newer("v1.10.0", &parse_version("1.9.0").unwrap()), "numeric, not text, order");
        assert!(!is_newer("v1.1.0", &base));
        assert!(!is_newer("v1.0.9", &base));
        assert!(!is_newer("v1.2.0-beta.1", &parse_version("1.2.0").unwrap()));
        assert!(is_newer("v1.2.0", &parse_version("1.2.0-rc.1").unwrap()));
        assert!(!is_newer("nightly", &base));
        assert_eq!(current(), parse_version(env!("CARGO_PKG_VERSION")).unwrap());
    }

    #[test]
    fn latest_release_parses_and_validates_asset_urls() {
        let json = r#"{"tag_name":"v1.2.0","draft":false,"prerelease":false,"assets":[
            {"name":"PrimeAgentDesktop-windows-x64.zip","size":5,"browser_download_url":"https://github.com/org/repo/releases/download/v1.2.0/a.zip"},
            {"name":"PrimeAgentDesktop-Setup-x64.exe","size":123,"browser_download_url":"https://github.com/org/repo/releases/download/v1.2.0/PrimeAgentDesktop-Setup-x64.exe"},
            {"name":"SHA256SUMS.txt","size":200,"browser_download_url":"https://objects.githubusercontent.com/sums"}]}"#;
        let r = parse_latest(json).unwrap();
        assert_eq!(r.tag, "v1.2.0");
        assert_eq!(r.version, Version::new(1, 2, 0));
        assert_eq!(r.installer.size, 123);
        assert_eq!(r.sums.unwrap().browser_download_url, "https://objects.githubusercontent.com/sums");
        assert!(parse_latest(r#"{"tag_name":"v1.2.0","assets":[]}"#).unwrap_err().contains(INSTALLER));
        assert!(parse_latest("not json").is_err());
        assert!(parse_latest(&sample_json("v1.2.0", "http://github.com/x.exe")).is_err());
        assert!(parse_latest(&sample_json("v1.2.0", "https://evil.example/x.exe")).is_err());
        assert!(parse_latest(&sample_json("v1.2.0", "https://user:pass@github.com/x.exe")).is_err());
    }

    #[test]
    fn sha256sums_parse() {
        let a = "a".repeat(64);
        let b = "B".repeat(64);
        let text = format!("\u{feff}{a}  PrimeAgentDesktop-windows-x64.zip\r\n{b} *PrimeAgentDesktop-Setup-x64.exe\n\nshort  x.exe\n");
        let sums = parse_sums(&text);
        assert_eq!(sums.len(), 2);
        assert_eq!(sum_for(&text, INSTALLER), Some("b".repeat(64)), "binary marker stripped, hash lowercased");
        assert_eq!(sum_for(&text, "PrimeAgentDesktop-windows-x64.zip"), Some(a));
        assert_eq!(sum_for(&text, "x.exe"), None);
    }

    #[test]
    fn file_hash_matches_a_known_digest() {
        let path = std::env::temp_dir().join(format!("prime-update-hash-{}", std::process::id()));
        fs::write(&path, b"abc").unwrap();
        assert_eq!(sha256_file(&path).unwrap(), "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad");
        let _ = fs::remove_file(path);
    }

    #[test]
    fn conditional_cache_handles_200_304_valid_missing_and_corrupt() {
        let cache = scratch_cache("etag");
        let now = UNIX_EPOCH + Duration::from_secs(1_700_000_000);
        let ok_url = "https://github.com/Khubaib7-del/Prime-Agent-Desktop/releases/download/v1.4.0/PrimeAgentDesktop-Setup-x64.exe";

        // 200 populates validated cache.
        let mock200 = MockFetcher::new(vec![Ok(HttpResponse {
            status: 200,
            headers: ResponseHeaders {
                etag: Some("\"v14\"".into()),
                content_type: Some("application/json".into()),
                ..ResponseHeaders::default()
            },
            body: sample_json("v1.4.0", ok_url),
        })]);
        let r = check_latest_with(&mock200, LATEST_URL, &cache, now, false)
            .result
            .unwrap();
        assert_eq!(r.tag, "v1.4.0");
        assert_eq!(*mock200.seen_etags.borrow(), vec![None]);

        // 304 with valid cache sends If-None-Match and returns cached release.
        let mock304 = MockFetcher::new(vec![Ok(HttpResponse {
            status: 304,
            headers: ResponseHeaders::default(),
            body: String::new(),
        })]);
        let r2 = check_latest_with(&mock304, LATEST_URL, &cache, now + Duration::from_secs(60), false)
            .result
            .unwrap();
        assert_eq!(r2.tag, "v1.4.0");
        assert_eq!(*mock304.seen_etags.borrow(), vec![Some("\"v14\"".into())]);

        // Corrupt cache is ignored (no stale If-None-Match); unexpected 304 retries once unconditionally.
        fs::write(&cache, b"{corrupt").unwrap();
        let mock_missing = MockFetcher::new(vec![
            Ok(HttpResponse {
                status: 304,
                headers: ResponseHeaders::default(),
                body: String::new(),
            }),
            Ok(HttpResponse {
                status: 304,
                headers: ResponseHeaders::default(),
                body: String::new(),
            }),
        ]);
        let err = check_latest_with(&mock_missing, LATEST_URL, &cache, now, false)
            .result
            .unwrap_err();
        assert!(matches!(err, CheckError::CacheInvalid(_)));
        assert_eq!(*mock_missing.seen_etags.borrow(), vec![None, None]);
        let _ = fs::remove_dir_all(cache.parent().unwrap());
    }

    #[test]
    fn distinguishes_403_rate_limit_403_access_denied_429_offline_and_malformed() {
        let cache = scratch_cache("classify");
        let now = UNIX_EPOCH + Duration::from_secs(1_700_000_000);

        // 403 WITH X-RateLimit-Remaining: 0 -> RateLimited
        let m1 = MockFetcher::new(vec![Ok(HttpResponse {
            status: 403,
            headers: ResponseHeaders {
                rate_limit_remaining: Some(0),
                rate_limit_reset: Some(1_700_000_600),
                ..ResponseHeaders::default()
            },
            body: r#"{"message":"API rate limit exceeded"}"#.into(),
        })]);
        let o1 = check_latest_with(&m1, LATEST_URL, &cache, now, false);
        assert!(matches!(o1.result, Err(CheckError::RateLimited { .. })));
        assert!(o1.backoff_until.is_some());
        assert!(o1.result.unwrap_err().user_message(now).contains("rate limit"));

        // 403 WITH rate-limit JSON body only -> RateLimited
        let m1b = MockFetcher::new(vec![Ok(HttpResponse {
            status: 403,
            headers: ResponseHeaders::default(),
            body: r#"{"message":"You have exceeded a secondary rate limit."}"#.into(),
        })]);
        assert!(matches!(
            check_latest_with(&m1b, LATEST_URL, &cache, now, false).result,
            Err(CheckError::RateLimited { .. })
        ));

        // 403 WITHOUT quota evidence -> AccessDenied (NOT rate limit!)
        let m2 = MockFetcher::new(vec![Ok(HttpResponse {
            status: 403,
            headers: ResponseHeaders::default(),
            body: "<html>blocked by proxy</html>".into(),
        })]);
        let e2 = check_latest_with(&m2, LATEST_URL, &cache, now, false)
            .result
            .unwrap_err();
        assert_eq!(e2, CheckError::AccessDenied { status: 403 });
        assert!(e2.user_message(now).contains("denied access"));

        // 429 with Retry-After -> RateLimited clamped to MAX_BACKOFF_SECS
        let m3 = MockFetcher::new(vec![Ok(HttpResponse {
            status: 429,
            headers: ResponseHeaders {
                retry_after: Some(RetryAfter::Seconds(99_999)),
                ..ResponseHeaders::default()
            },
            body: String::new(),
        })]);
        let o3 = check_latest_with(&m3, LATEST_URL, &cache, now, false);
        assert!(matches!(
            o3.result,
            Err(CheckError::RateLimited {
                retry_after: Some(d),
                ..
            }) if d == Duration::from_secs(MAX_BACKOFF_SECS)
        ));

        // Offline -> Transport, no "curl:" string
        let m4 = MockFetcher::new(vec![Err(TransportError::Offline)]);
        let e4 = check_latest_with(&m4, LATEST_URL, &cache, now, false)
            .result
            .unwrap_err();
        let msg4 = e4.user_message(now);
        assert!(!msg4.to_ascii_lowercase().contains("curl:"));

        // 200 HTML captive portal -> MalformedResponse
        let m5 = MockFetcher::new(vec![Ok(HttpResponse {
            status: 200,
            headers: ResponseHeaders {
                content_type: Some("text/html".into()),
                ..ResponseHeaders::default()
            },
            body: "<html>login</html>".into(),
        })]);
        assert!(matches!(
            check_latest_with(&m5, LATEST_URL, &cache, now, false).result,
            Err(CheckError::MalformedResponse(_))
        ));

        let _ = fs::remove_dir_all(cache.parent().unwrap());
    }

    #[test]
    fn final_header_block_handles_redirects_and_imf_fixdate() {
        let raw = "HTTP/1.1 302 Found\r\nLocation: https://example.com/next\r\nETag: \"old\"\r\n\r\nHTTP/1.1 200 OK\r\nETag: \"new\"\r\nX-RateLimit-Remaining: 59\r\nRetry-After: Wed, 21 Oct 2015 07:28:00 GMT\r\nContent-Type: application/json; charset=utf-8\r\nAuthorization: Bearer secret-must-drop\r\n\r\n";
        let h = parse_final_headers(raw);
        assert_eq!(h.etag.as_deref(), Some("\"new\""));
        assert_eq!(h.rate_limit_remaining, Some(59));
        assert_eq!(h.content_type.as_deref(), Some("application/json"));
        assert!(matches!(h.retry_after, Some(RetryAfter::HttpDate(_))));
    }

    #[test]
    fn curl_fetcher_loopback_handles_200_304_302_403_429_and_refused() {
        fn spawn_once(response: String) -> (String, thread::JoinHandle<String>) {
            let listener = TcpListener::bind("127.0.0.1:0").unwrap();
            let addr = listener.local_addr().unwrap();
            let url = format!("http://{addr}/releases/latest");
            let handle = thread::spawn(move || {
                let (mut stream, _) = listener.accept().unwrap();
                let mut buf = [0u8; 4096];
                let n = stream.read(&mut buf).unwrap_or(0);
                let req = String::from_utf8_lossy(&buf[..n]).into_owned();
                let _ = stream.write_all(response.as_bytes());
                let _ = stream.flush();
                req
            });
            (url, handle)
        }

        let fetcher = CurlFetcher {
            allow_loopback_http: true,
        };
        let cache = scratch_cache("loopback");
        let now = UNIX_EPOCH + Duration::from_secs(1_700_000_000);

        // 200 OK + ETag + JSON
        let (url_200, h_200) = spawn_once(format!(
            "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nETag: \"lb-1\"\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
            sample_json("v1.5.0", "http://127.0.0.1/setup.exe").len(),
            sample_json("v1.5.0", "http://127.0.0.1/setup.exe")
        ));
        let r_200 = check_latest_with(&fetcher, &url_200, &cache, now, true);
        let _ = h_200.join().unwrap();
        assert_eq!(r_200.result.unwrap().tag, "v1.5.0");

        // 304 sends If-None-Match on the wire.
        let (url_304, h_304) = spawn_once(
            "HTTP/1.1 304 Not Modified\r\nETag: \"lb-1\"\r\nConnection: close\r\n\r\n".into(),
        );
        // Save cache under url_304 endpoint first.
        let rel = parse_latest_with_policy(&sample_json("v1.5.0", "http://127.0.0.1/setup.exe"), true).unwrap();
        save_cache(&cache, &url_304, "\"lb-1\"", Some(&rel), now, None).unwrap();
        let r_304 = check_latest_with(&fetcher, &url_304, &cache, now, true);
        let req_304 = h_304.join().unwrap();
        assert!(req_304.to_ascii_lowercase().contains("if-none-match: \"lb-1\""));
        assert_eq!(r_304.result.unwrap().tag, "v1.5.0");

        // 403 with rate-limit header and JSON body is NOT swallowed by --fail.
        let body_403 = r#"{"message":"API rate limit exceeded"}"#;
        let (url_403, h_403) = spawn_once(format!(
            "HTTP/1.1 403 Forbidden\r\nX-RateLimit-Remaining: 0\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body_403}",
            body_403.len()
        ));
        let r_403 = check_latest_with(&fetcher, &url_403, &cache, now, true);
        let _ = h_403.join().unwrap();
        assert!(matches!(r_403.result, Err(CheckError::RateLimited { .. })));

        // 429 with Retry-After: 120.
        let (url_429, h_429) = spawn_once(
            "HTTP/1.1 429 Too Many Requests\r\nRetry-After: 120\r\nContent-Length: 0\r\nConnection: close\r\n\r\n".into(),
        );
        let r_429 = check_latest_with(&fetcher, &url_429, &cache, now, true);
        let _ = h_429.join().unwrap();
        assert!(matches!(
            r_429.result,
            Err(CheckError::RateLimited {
                retry_after: Some(d),
                ..
            }) if d == Duration::from_secs(120)
        ));

        // 302 -> 200 redirect uses final response headers.
        let listener_dest = TcpListener::bind("127.0.0.1:0").unwrap();
        let dest_addr = listener_dest.local_addr().unwrap();
        let dest_body = sample_json("v1.6.0", "http://127.0.0.1/setup.exe");
        let dest_body_clone = dest_body.clone();
        let dest_handle = thread::spawn(move || {
            let (mut s, _) = listener_dest.accept().unwrap();
            let mut b = [0u8; 2048];
            let _ = s.read(&mut b);
            let resp = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nETag: \"final-etag\"\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{dest_body_clone}",
                dest_body_clone.len()
            );
            let _ = s.write_all(resp.as_bytes());
        });
        let (url_302, h_302) = spawn_once(format!(
            "HTTP/1.1 302 Found\r\nLocation: http://{dest_addr}/real\r\nETag: \"redir-etag\"\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
        ));
        let r_302 = fetcher.get(&url_302, "application/json", None).unwrap();
        let _ = h_302.join().unwrap();
        let _ = dest_handle.join().unwrap();
        assert_eq!(r_302.status, 200);
        assert_eq!(r_302.headers.etag.as_deref(), Some("\"final-etag\""));

        // Refused port -> Transport::Offline without "curl:".
        let closed = TcpListener::bind("127.0.0.1:0").unwrap();
        let closed_addr = closed.local_addr().unwrap();
        drop(closed);
        let closed_url = format!("http://{closed_addr}/nope");
        let err = check_latest_with(&fetcher, &closed_url, &cache, now, true)
            .result
            .unwrap_err();
        assert!(matches!(err, CheckError::Transport(TransportError::Offline)));
        assert!(!err.user_message(now).to_ascii_lowercase().contains("curl:"));

        let _ = fs::remove_dir_all(cache.parent().unwrap());
    }

    #[test]
    fn state_machine_walks_check_download_install() {
        let current = parse_version("1.1.0").unwrap();
        let mut s = Status::Idle;
        assert_eq!(s.pill(), None);
        s.checked(Err("offline".into()), &current);
        assert_eq!(s, Status::CheckFailed("offline".into()));
        assert_eq!(s.pill(), None, "a failed check is silent");
        s.checked(Ok(release("v1.1.0")), &current);
        assert_eq!(s, Status::UpToDate);
        s.checked(Ok(release("v1.2.0")), &current);
        assert_eq!(s.pill(), Some(Pill::Update));
        s.checked(Err("offline".into()), &current);
        assert_eq!(s.pill(), Some(Pill::Update), "a failed re-check keeps the offer");
        assert_eq!(s.begin_download().unwrap().tag, "v1.2.0");
        assert_eq!(s.begin_download(), None, "no second download");
        s.progress(250);
        assert_eq!(s.pill(), Some(Pill::Downloading { fraction: Some(0.25), received: 250 }));
        s.checked(Ok(release("v1.3.0")), &current);
        assert!(matches!(s, Status::Downloading { .. }), "a check never interrupts a download");
        s.downloaded(Err("hash mismatch".into()));
        assert_eq!(s.pill(), Some(Pill::Failed("hash mismatch".into())));
        s.checked(Ok(release("v1.2.0")), &current);
        assert!(matches!(s, Status::Failed { .. }), "the same release stays failed until retried");
        assert!(s.begin_download().is_some(), "retry");
        s.downloaded(Ok(PathBuf::from("setup.exe")));
        assert_eq!(s.pill(), Some(Pill::Restart));
        assert_eq!(s.installer(), Some(Path::new("setup.exe")));
        s.install_failed("blocked".into());
        assert_eq!(s.pill(), Some(Pill::Failed("blocked".into())));
    }

    #[test]
    fn unknown_size_has_no_fraction() {
        let mut r = release("v2.0.0");
        r.installer.size = 0;
        let mut s = Status::Available(r);
        s.begin_download();
        s.progress(10);
        assert_eq!(s.pill(), Some(Pill::Downloading { fraction: None, received: 10 }));
    }

    #[test]
    fn installer_runs_silently_and_relaunches() {
        assert!(
            INSTALLER_ARGS.contains(&"/SILENT")
                && INSTALLER_ARGS.contains(&"/RELAUNCH=1")
                && INSTALLER_ARGS.contains(&"/NOREDIRECTIONGUARD")
        );
        let iss = include_str!("../packaging/prime-agent-desktop.iss");
        assert!(iss.contains("{param:relaunch|0}"), "the installer reads /RELAUNCH");
        assert!(iss.contains("RedirectionGuard=no"), "installer disables RedirectionGuard for uv Python junctions");
        assert!(
            iss.contains("skipifsilent runasoriginaluser"),
            "interactive postinstall relaunch drops elevation"
        );
    }

    #[test]
    fn checked_ago_reads_plainly() {
        let t = SystemTime::UNIX_EPOCH + Duration::from_secs(1_000_000);
        assert_eq!(checked_ago(t, t), "just now");
        assert_eq!(checked_ago(t, t + Duration::from_secs(5 * 60)), "5 minutes ago");
        assert_eq!(checked_ago(t, t + Duration::from_secs(3 * 3600)), "3 hours ago");
        assert_eq!(checked_ago(t, t + Duration::from_secs(3 * 86400)), "3 days ago");
    }
}
