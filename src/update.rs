//! In-app updates from the repository's GitHub Releases.
//!
//! At start-up (after a few seconds) and every six hours, while "Check for updates
//! automatically" is on (Settings > General, saved in app.json), the app reads the public
//! `releases/latest` endpoint (no token) through the system `curl`, and compares its tag with
//! this build's `CARGO_PKG_VERSION` as semver. A failed check is silent: nothing is shown in
//! the title bar, and Settings says why only when the user looks.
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
    fs,
    io::{self, Read as _},
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    time::{Duration, SystemTime},
};

use gpui::{Context, Task};
use semver::Version;
use serde::Deserialize;
use sha2::{Digest, Sha256};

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
const SCREENSHOT_ENV: &str = "PRIME_DESKTOP_SCREENSHOT_UPDATE";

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

#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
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

/// Reads GitHub's `releases/latest` answer.
pub fn parse_latest(json: &str) -> Result<Release, String> {
    let latest: Latest = serde_json::from_str(json).map_err(|error| format!("unreadable release ({error})"))?;
    if latest.draft || latest.prerelease {
        return Err("the latest release is a draft or pre-release".into());
    }
    let version = parse_version(&latest.tag_name).ok_or_else(|| format!("release tag {} is not a version", latest.tag_name))?;
    let find = |name: &str| latest.assets.iter().find(|asset| asset.name == name).cloned();
    let installer = find(INSTALLER).ok_or_else(|| format!("{} has no {INSTALLER}", latest.tag_name))?;
    Ok(Release { sums: find(SUMS), tag: latest.tag_name, version, installer })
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
        self.schedule = (self.auto && !self.screenshot).then(|| {
            cx.spawn(async move |this, cx| {
                cx.background_executor().timer(FIRST_CHECK).await;
                loop {
                    if this.update(cx, |updater, cx| updater.check(cx)).is_err() {
                        break;
                    }
                    cx.background_executor().timer(CHECK_EVERY).await;
                }
            })
        });
    }

    /// Asks GitHub for the latest release (Settings' "Check for updates", and the schedule).
    pub fn check(&mut self, cx: &mut Context<Self>) {
        if self.checking || self.screenshot || matches!(self.status, Status::Downloading { .. }) {
            return;
        }
        self.checking = true;
        cx.notify();
        let fetch = cx.background_executor().spawn(async move { fetch_latest() });
        cx.spawn(async move |this, cx| {
            let result = fetch.await;
            let _ = this.update(cx, |updater, cx| {
                updater.checking = false;
                updater.last_checked = Some(SystemTime::now());
                let current = updater.current.clone();
                updater.status.checked(result, &current);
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
                        Err(error) => return Err(format!("curl failed ({error})")),
                    }
                };
                if !status.success() {
                    return Err(curl_error(&mut child, "the download failed"));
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
                        let text = fetch_text(&sums.browser_download_url, "*/*")?;
                        let expected = sum_for(&text, INSTALLER).ok_or_else(|| format!("{SUMS} has no line for {INSTALLER}"))?;
                        let actual = sha256_file(&part).map_err(|error| format!("could not read the download ({error})"))?;
                        if actual != expected {
                            let _ = fs::remove_file(&part);
                            return Err("the download's SHA-256 does not match SHA256SUMS.txt".into());
                        }
                        let _ = fs::remove_file(&path);
                        fs::rename(&part, &path).map_err(|error| format!("could not save the installer ({error})"))?;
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

fn curl_command() -> Command {
    let mut command = Command::new(crate::provider_test::curl());
    command.args(["--silent", "--show-error", "--fail", "--location", "--user-agent", concat!("PrimeAgentDesktop/", env!("CARGO_PKG_VERSION"))]);
    command.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    }
    command
}

fn fetch_text(url: &str, accept: &str) -> Result<String, String> {
    let output = curl_command()
        .args(["--max-time", &CHECK_TIMEOUT_S.to_string(), "--header", &format!("Accept: {accept}"), url])
        .output()
        .map_err(|error| format!("could not start curl ({error})"))?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr).trim().to_owned();
        return Err(if stderr.is_empty() { "the request failed".into() } else { stderr });
    }
    String::from_utf8(output.stdout).map_err(|_| "the answer is not text".into())
}

fn fetch_latest() -> Result<Release, String> {
    parse_latest(&fetch_text(LATEST_URL, "application/vnd.github+json")?)
}

fn start_download(url: &str, to: &Path) -> Result<Child, String> {
    curl_command()
        .args(["--retry", "2", "--output"])
        .arg(to)
        .arg(url)
        .stdout(Stdio::null())
        .spawn()
        .map_err(|error| format!("could not start curl ({error})"))
}

fn curl_error(child: &mut Child, fallback: &str) -> String {
    let mut text = String::new();
    if let Some(mut stderr) = child.stderr.take() {
        let _ = stderr.read_to_string(&mut text);
    }
    let text = text.trim();
    if text.is_empty() { fallback.into() } else { text.into() }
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

    fn release(tag: &str) -> Release {
        Release {
            tag: tag.into(),
            version: parse_version(tag).unwrap(),
            installer: Asset { name: INSTALLER.into(), size: 1000, browser_download_url: "https://x/setup.exe".into() },
            sums: None,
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
    fn latest_release_parses() {
        let json = r#"{"tag_name":"v1.2.0","draft":false,"prerelease":false,"assets":[
            {"name":"PrimeAgentDesktop-windows-x64.zip","size":5,"browser_download_url":"https://g/zip"},
            {"name":"PrimeAgentDesktop-Setup-x64.exe","size":123,"browser_download_url":"https://g/setup"},
            {"name":"SHA256SUMS.txt","size":200,"browser_download_url":"https://g/sums"}]}"#;
        let r = parse_latest(json).unwrap();
        assert_eq!(r.tag, "v1.2.0");
        assert_eq!(r.version, Version::new(1, 2, 0));
        assert_eq!(r.installer.size, 123);
        assert_eq!(r.sums.unwrap().browser_download_url, "https://g/sums");
        assert!(parse_latest(r#"{"tag_name":"v1.2.0","assets":[]}"#).unwrap_err().contains(INSTALLER));
        assert!(parse_latest("not json").is_err());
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
