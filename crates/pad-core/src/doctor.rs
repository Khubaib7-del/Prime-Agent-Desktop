//! Kernel and engine diagnostics (`diagnose`) plus safe self-healing (`repair`).
//!
//! Runs real local probes on Prime Agent, `uv`, runtime/skills modification timestamps,
//! `kernel-venv`, and `~/.prime/agent` — zero network calls, zero fake statuses.

use std::{
    env,
    ffi::OsStr,
    fs,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    thread,
    time::{Duration, Instant},
};

use crate::agent;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CheckStatus {
    Ok,
    Warn,
    Error,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CheckItem {
    pub id: &'static str,
    pub label: &'static str,
    pub status: CheckStatus,
    pub detail: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DoctorReport {
    pub checks: Vec<CheckItem>,
    pub needs_repair: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RepairReport {
    pub actions: Vec<String>,
    pub doctor: DoctorReport,
}

fn home_dir() -> Option<PathBuf> {
    env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" })
        .filter(|h| !h.is_empty())
        .map(PathBuf::from)
}

fn current_exe_dir() -> Option<PathBuf> {
    env::current_exe().ok().and_then(|p| p.parent().map(Path::to_path_buf))
}

fn kernel_venv_dir(agent_dir: &Path) -> PathBuf {
    agent_dir.join("kernel-venv")
}

fn kernel_python_path(agent_dir: &Path) -> PathBuf {
    let venv = kernel_venv_dir(agent_dir);
    if cfg!(windows) {
        venv.join("Scripts").join("python.exe")
    } else {
        venv.join("bin").join("python")
    }
}

/// Parses `home = <path>` from a `pyvenv.cfg` file.
pub(crate) fn parse_pyvenv_home(pyvenv_cfg: &Path) -> Option<PathBuf> {
    let text = fs::read_to_string(pyvenv_cfg).ok()?;
    for line in text.lines() {
        let trimmed = line.trim();
        let Some((key, val)) = trimmed.split_once('=') else {
            continue;
        };
        if key.trim().eq_ignore_ascii_case("home") {
            let cleaned = val.trim().trim_matches('"').trim_matches('\'').trim();
            if !cleaned.is_empty() {
                return Some(PathBuf::from(cleaned));
            }
        }
    }
    None
}

fn broken_pyvenv_home(venv: &Path) -> Option<PathBuf> {
    let cfg = venv.join("pyvenv.cfg");
    if !cfg.is_file() {
        return None;
    }
    let home = parse_pyvenv_home(&cfg)?;
    let python = home.join(if cfg!(windows) { "python.exe" } else { "python3" });
    (!home.is_dir() || (!python.is_file() && !home.join("python").is_file())).then_some(home)
}

fn probe_kernel_python(py: &Path) -> Result<String, String> {
    let mut cmd = Command::new(py);
    cmd.args(["-c", "import sys; print(sys.version.split()[0])"])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000);
    }
    let mut child = cmd.spawn().map_err(|e| e.to_string())?;
    let deadline = Instant::now() + Duration::from_secs(3);
    loop {
        match child.try_wait() {
            Ok(Some(status)) => {
                let output = child.wait_with_output().map_err(|e| e.to_string())?;
                let stdout = String::from_utf8_lossy(&output.stdout).trim().to_owned();
                let stderr = String::from_utf8_lossy(&output.stderr).trim().to_owned();
                if status.success() && !stdout.is_empty() {
                    return Ok(stdout);
                }
                let detail = stderr
                    .lines()
                    .find(|l| !l.trim().is_empty())
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(str::to_owned)
                    .unwrap_or_else(|| format!("exit {status}"));
                return Err(detail);
            }
            Ok(None) if Instant::now() < deadline => thread::sleep(Duration::from_millis(25)),
            Ok(None) => {
                let _ = child.kill();
                let _ = child.wait();
                return Err("timed out starting python.exe".into());
            }
            Err(e) => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(e.to_string());
            }
        }
    }
}

#[cfg(windows)]
fn stop_lingering_engine_processes(engine: &Path) {
    let Some(dir) = engine.parent() else {
        return;
    };
    let escaped = dir.to_string_lossy().replace('\'', "''");
    let script = format!(
        "Get-Process prime-agent -ErrorAction SilentlyContinue | Where-Object {{ $_.Path -like '{escaped}\\*' }} | Stop-Process -Force"
    );
    let mut cmd = Command::new("powershell.exe");
    cmd.args(["-NoProfile", "-ExecutionPolicy", "Bypass", "-Command", &script])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    use std::os::windows::process::CommandExt;
    cmd.creation_flags(0x0800_0000);
    if let Ok(mut child) = cmd.spawn() {
        let deadline = Instant::now() + Duration::from_secs(3);
        loop {
            match child.try_wait() {
                Ok(Some(_)) | Err(_) => break,
                Ok(None) if Instant::now() < deadline => thread::sleep(Duration::from_millis(25)),
                Ok(None) => {
                    let _ = child.kill();
                    let _ = child.wait();
                    break;
                }
            }
        }
    }
}

fn probe_engine_version(engine: &Path) -> Option<String> {
    let mut cmd = Command::new(engine);
    cmd.arg("--version")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000);
    }
    let mut child = cmd.spawn().ok()?;
    let deadline = Instant::now() + Duration::from_secs(3);
    loop {
        match child.try_wait() {
            Ok(Some(status)) => {
                let output = child.wait_with_output().ok()?;
                let stdout = String::from_utf8_lossy(&output.stdout).trim().to_owned();
                let stderr = String::from_utf8_lossy(&output.stderr).trim().to_owned();
                if status.success() && !stdout.is_empty() {
                    return Some(stdout);
                }
                if !stderr.is_empty() {
                    return Some(format!("exited with error: {stderr}"));
                }
                return Some(format!("exited ({status})"));
            }
            Ok(None) if Instant::now() < deadline => thread::sleep(Duration::from_millis(25)),
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return Some("timed out checking --version".into());
            }
        }
    }
}

fn is_dir_writable(dir: &Path) -> bool {
    if !dir.is_dir() {
        return false;
    }
    let probe = dir.join(format!(".pad-write-probe-{}", std::process::id()));
    match fs::write(&probe, b"") {
        Ok(()) => {
            let _ = fs::remove_file(&probe);
            true
        }
        Err(_) => false,
    }
}

/// Runs all 5 real local health checks using the app's live environment.
pub fn diagnose() -> DoctorReport {
    let exe_dir = current_exe_dir();
    let engine = agent::executable_path();
    let home = home_dir();
    let path_var = env::var_os("PATH");
    let agent_dir = agent::default_agent_dir();
    diagnose_with(
        exe_dir.as_deref(),
        &engine,
        home.as_deref(),
        path_var.as_deref(),
        agent_dir.as_deref(),
        true,
    )
}

/// Runs all 5 real local health checks against explicit paths (tested).
pub fn diagnose_with(
    exe_dir: Option<&Path>,
    engine: &Path,
    home: Option<&Path>,
    path_var: Option<&OsStr>,
    agent_dir: Option<&Path>,
    probe_version: bool,
) -> DoctorReport {
    let mut checks = Vec::with_capacity(5);
    let mut needs_repair = false;

    // 1. Prime Agent executable.
    let engine_found = engine.is_file();
    let engine_check = if engine_found {
        let ver = if probe_version {
            probe_engine_version(engine)
        } else {
            None
        };
        let detail = match ver {
            Some(v) => format!("{v} · {}", engine.display()),
            None => format!("Found · {}", engine.display()),
        };
        CheckItem {
            id: "engine",
            label: "Prime Agent",
            status: CheckStatus::Ok,
            detail,
        }
    } else {
        needs_repair = true;
        CheckItem {
            id: "engine",
            label: "Prime Agent",
            status: CheckStatus::Error,
            detail: format!("Missing executable: {}", engine.display()),
        }
    };
    checks.push(engine_check);

    // 2. `uv` package runner visibility (PATH, ~/.local/bin, bundled uv/).
    let engine_dir = engine.parent();
    let on_path = agent::has_uv_on_path(path_var);
    let in_local_bin = agent::local_bin_uv(home);
    let bundled = agent::find_bundled_uv(exe_dir, engine_dir);
    let uv_check = if let Some(local) = in_local_bin.as_ref().filter(|_| !on_path) {
        CheckItem {
            id: "uv",
            label: "uv package runner",
            status: CheckStatus::Ok,
            detail: format!("Ready for daemon workers · {}", local.display()),
        }
    } else if on_path {
        CheckItem {
            id: "uv",
            label: "uv package runner",
            status: CheckStatus::Ok,
            detail: "Found on PATH.".into(),
        }
    } else if let Some(b) = bundled {
        needs_repair = true;
        CheckItem {
            id: "uv",
            label: "uv package runner",
            status: CheckStatus::Warn,
            detail: format!(
                "Bundled at {} only; click Repair kernel to install ~/.local/bin copy for detached daemon workers.",
                b.display()
            ),
        }
    } else {
        needs_repair = true;
        CheckItem {
            id: "uv",
            label: "uv package runner",
            status: CheckStatus::Error,
            detail: "Missing from PATH, ~/.local/bin, and bundled uv\\ folder.".into(),
        }
    };
    checks.push(uv_check);

    // 3. Runtime & built-in skills timestamps.
    let ts_check = if !engine_found {
        CheckItem {
            id: "timestamps",
            label: "Runtime & skills files",
            status: CheckStatus::Warn,
            detail: "Skipped (Prime Agent executable missing).".into(),
        }
    } else {
        let stale = agent::count_stale_runtime_timestamps(engine);
        if stale == 0 {
            CheckItem {
                id: "timestamps",
                label: "Runtime & skills files",
                status: CheckStatus::Ok,
                detail: "Runtime and built-in skills timestamps are valid.".into(),
            }
        } else {
            needs_repair = true;
            CheckItem {
                id: "timestamps",
                label: "Runtime & skills files",
                status: CheckStatus::Warn,
                detail: format!("{stale} file(s) have pre-1970 timestamps (breaks uv). Click Repair kernel."),
            }
        }
    };
    checks.push(ts_check);

    // 4. Python kernel environment.
    let kernel_check = match agent_dir {
        Some(dir) => {
            let py = kernel_python_path(dir);
            let venv = kernel_venv_dir(dir);
            if probe_version && agent::redirection_guard_enforced() {
                needs_repair = true;
                CheckItem {
                    id: "kernel",
                    label: "Python kernel",
                    status: CheckStatus::Error,
                    detail: "Windows RedirectionGuard is active on this process (usually from an installer launch), which blocks uv's Python junction. Close the app completely and reopen it from the Start Menu.".into(),
                }
            } else if py.is_file() {
                if let Some(missing_home) = broken_pyvenv_home(&venv) {
                    needs_repair = true;
                    CheckItem {
                        id: "kernel",
                        label: "Python kernel",
                        status: CheckStatus::Error,
                        detail: format!(
                            "Broken uv Python target in pyvenv.cfg ({}). Click Repair kernel.",
                            missing_home.display()
                        ),
                    }
                } else if probe_version {
                    match probe_kernel_python(&py) {
                        Ok(ver) => CheckItem {
                            id: "kernel",
                            label: "Python kernel",
                            status: CheckStatus::Ok,
                            detail: format!("Ready · Python {ver} · {}", py.display()),
                        },
                        Err(err) => {
                            needs_repair = true;
                            CheckItem {
                                id: "kernel",
                                label: "Python kernel",
                                status: CheckStatus::Error,
                                detail: format!("Python kernel failed to start ({err}). Click Repair kernel."),
                            }
                        }
                    }
                } else {
                    CheckItem {
                        id: "kernel",
                        label: "Python kernel",
                        status: CheckStatus::Ok,
                        detail: format!("Ready · {}", py.display()),
                    }
                }
            } else if venv.is_dir() {
                CheckItem {
                    id: "kernel",
                    label: "Python kernel",
                    status: CheckStatus::Ok,
                    detail: format!("Ready · {}", py.display()),
                }
            } else if venv.is_dir() {
                needs_repair = true;
                CheckItem {
                    id: "kernel",
                    label: "Python kernel",
                    status: CheckStatus::Warn,
                    detail: format!(
                        "Incomplete kernel-venv at {}; click Repair kernel to clean up.",
                        venv.display()
                    ),
                }
            } else {
                CheckItem {
                    id: "kernel",
                    label: "Python kernel",
                    status: CheckStatus::Ok,
                    detail: "Not built yet (initializes automatically on first Python tool run).".into(),
                }
            }
        }
        None => {
            needs_repair = true;
            CheckItem {
                id: "kernel",
                label: "Python kernel",
                status: CheckStatus::Error,
                detail: "Cannot locate ~/.prime/agent directory.".into(),
            }
        }
    };
    checks.push(kernel_check);

    // 5. Agent folder writability.
    let folder_check = match agent_dir {
        Some(dir) if dir.is_dir() => {
            if is_dir_writable(dir) {
                CheckItem {
                    id: "agent_dir",
                    label: "Agent folder",
                    status: CheckStatus::Ok,
                    detail: format!("Writable · {}", dir.display()),
                }
            } else {
                needs_repair = true;
                CheckItem {
                    id: "agent_dir",
                    label: "Agent folder",
                    status: CheckStatus::Error,
                    detail: format!("Not writable: {}", dir.display()),
                }
            }
        }
        Some(dir) => CheckItem {
            id: "agent_dir",
            label: "Agent folder",
            status: CheckStatus::Ok,
            detail: format!("Will be created at {}", dir.display()),
        },
        None => {
            needs_repair = true;
            CheckItem {
                id: "agent_dir",
                label: "Agent folder",
                status: CheckStatus::Error,
                detail: "USERPROFILE / HOME is not set.".into(),
            }
        }
    };
    checks.push(folder_check);

    DoctorReport { checks, needs_repair }
}

/// Repairs runtime/skills timestamps, daemon `uv` visibility, and optionally resets `kernel-venv`.
pub fn repair(reset_kernel_venv: bool) -> RepairReport {
    let exe_dir = current_exe_dir();
    let engine = agent::executable_path();
    let home = home_dir();
    let path_var = env::var_os("PATH");
    let agent_dir = agent::default_agent_dir();
    repair_with(
        exe_dir.as_deref(),
        &engine,
        home.as_deref(),
        path_var.as_deref(),
        agent_dir.as_deref(),
        reset_kernel_venv,
        true,
    )
}

/// Explicit-path implementation of [`repair`] (tested).
pub fn repair_with(
    exe_dir: Option<&Path>,
    engine: &Path,
    home: Option<&Path>,
    path_var: Option<&OsStr>,
    agent_dir: Option<&Path>,
    reset_kernel_venv: bool,
    probe_version: bool,
) -> RepairReport {
    let mut actions = Vec::new();

    if engine.is_file() {
        let fixed = agent::sanitize_runtime_timestamps(engine);
        if fixed > 0 {
            actions.push(format!("Fixed {fixed} pre-1970 runtime/skills timestamp(s)."));
        }
    }

    if !agent::has_uv_on_path(path_var) && agent::local_bin_uv(home).is_none() {
        if let Some(installed) = agent::ensure_daemon_uv(exe_dir, engine.parent(), home, path_var) {
            actions.push(format!("Installed bundled uv for daemon workers at {}.", installed.display()));
        }
    }

    if let Some(dir) = agent_dir {
        let venv = kernel_venv_dir(dir);
        let py = kernel_python_path(dir);
        let incomplete = venv.is_dir() && !py.is_file();
        let broken_home = py.is_file() && broken_pyvenv_home(&venv).is_some();
        let broken_probe = probe_version && py.is_file() && probe_kernel_python(&py).is_err();
        if (reset_kernel_venv || incomplete || broken_home || broken_probe) && venv.is_dir() {
            #[cfg(windows)]
            if probe_version {
                stop_lingering_engine_processes(engine);
            }
            match fs::remove_dir_all(&venv) {
                Ok(()) => actions.push(format!("Removed stale kernel environment at {}.", venv.display())),
                Err(err) => actions.push(format!("Could not remove {}: {err}", venv.display())),
            }
        }
    }

    let doctor = diagnose_with(exe_dir, engine, home, path_var, agent_dir, probe_version);
    RepairReport { actions, doctor }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, SystemTime};

    fn scratch(name: &str) -> PathBuf {
        let dir = env::temp_dir().join(format!("pad-doctor-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn touch(path: &Path) {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, b"stub").unwrap();
    }

    fn check<'a>(report: &'a DoctorReport, id: &str) -> &'a CheckItem {
        report.checks.iter().find(|c| c.id == id).unwrap()
    }

    #[test]
    fn diagnose_reports_missing_engine_and_uv() {
        let root = scratch("missing");
        let missing_engine = root.join("missing-prime-agent.exe");
        let empty_path = env::join_paths([root.join("empty-path")]).unwrap();
        let report = diagnose_with(
            Some(&root),
            &missing_engine,
            Some(&root),
            Some(&empty_path),
            None,
            false,
        );
        assert!(report.needs_repair);
        assert_eq!(check(&report, "engine").status, CheckStatus::Error);
        assert_eq!(check(&report, "uv").status, CheckStatus::Error);
        assert_eq!(check(&report, "agent_dir").status, CheckStatus::Error);
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn diagnose_and_repair_fix_stale_skill_timestamps_and_bundled_uv() {
        let root = scratch("repair");
        let app_dir = root.join("app");
        let engine = app_dir.join("prime-agent").join(if cfg!(windows) { "prime-agent.exe" } else { "prime-agent" });
        let skill = app_dir.join("prime-agent").join("skills").join("compact").join("pyproject.toml");
        let bundled_uv = app_dir.join("uv").join(if cfg!(windows) { "uv.exe" } else { "uv" });
        let home = root.join("home");
        let agent_dir = home.join(".prime").join("agent");
        let empty_path = env::join_paths([root.join("empty-path")]).unwrap();

        touch(&engine);
        touch(&skill);
        touch(&bundled_uv);
        fs::create_dir_all(&agent_dir).unwrap();

        // Force pre-epoch timestamp on skill file when supported by OS.
        let stale = SystemTime::UNIX_EPOCH
            .checked_sub(Duration::from_secs(3600))
            .unwrap_or(SystemTime::UNIX_EPOCH);
        #[cfg(windows)]
        let touched_stale = {
            use std::os::windows::fs::OpenOptionsExt;
            fs::OpenOptions::new()
                .access_mode(0x0100)
                .open(&skill)
                .and_then(|f| f.set_modified(stale))
                .is_ok()
        };
        #[cfg(not(windows))]
        let touched_stale = fs::OpenOptions::new()
            .write(true)
            .open(&skill)
            .and_then(|f| f.set_modified(stale))
            .is_ok();

        let before = diagnose_with(
            Some(&app_dir),
            &engine,
            Some(&home),
            Some(&empty_path),
            Some(&agent_dir),
            false,
        );
        assert!(before.needs_repair);
        assert_eq!(check(&before, "uv").status, CheckStatus::Warn);
        if touched_stale {
            assert_eq!(check(&before, "timestamps").status, CheckStatus::Warn);
        }

        let repaired = repair_with(
            Some(&app_dir),
            &engine,
            Some(&home),
            Some(&empty_path),
            Some(&agent_dir),
            false,
            false,
        );
        assert!(!repaired.doctor.needs_repair);
        assert_eq!(check(&repaired.doctor, "uv").status, CheckStatus::Ok);
        assert_eq!(check(&repaired.doctor, "timestamps").status, CheckStatus::Ok);
        assert!(home.join(".local").join("bin").join(if cfg!(windows) { "uv.exe" } else { "uv" }).is_file());
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn diagnose_recognizes_healthy_kernel_venv_and_repair_resets_when_requested() {
        let root = scratch("kernel");
        let app_dir = root.join("app");
        let engine = app_dir.join(if cfg!(windows) { "prime-agent.exe" } else { "prime-agent" });
        let home = root.join("home");
        let agent_dir = home.join(".prime").join("agent");
        let path_dir = root.join("bin");
        let path_uv = path_dir.join(if cfg!(windows) { "uv.exe" } else { "uv" });

        touch(&engine);
        touch(&path_uv);
        touch(&kernel_python_path(&agent_dir));
        let path_var = env::join_paths([&path_dir]).unwrap();

        let healthy = diagnose_with(
            Some(&app_dir),
            &engine,
            Some(&home),
            Some(&path_var),
            Some(&agent_dir),
            false,
        );
        assert!(!healthy.needs_repair);
        assert_eq!(check(&healthy, "kernel").status, CheckStatus::Ok);

        let reset = repair_with(
            Some(&app_dir),
            &engine,
            Some(&home),
            Some(&path_var),
            Some(&agent_dir),
            true,
            false,
        );
        assert!(!kernel_venv_dir(&agent_dir).exists());
        assert!(!reset.actions.is_empty());
        assert!(!reset.doctor.needs_repair);
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn diagnose_and_repair_detect_broken_pyvenv_home() {
        let root = scratch("broken-pyvenv");
        let app_dir = root.join("app");
        let engine = app_dir.join(if cfg!(windows) { "prime-agent.exe" } else { "prime-agent" });
        let home = root.join("home");
        let agent_dir = home.join(".prime").join("agent");
        let path_dir = root.join("bin");
        let path_uv = path_dir.join(if cfg!(windows) { "uv.exe" } else { "uv" });
        let venv = kernel_venv_dir(&agent_dir);
        let missing_python = root.join("missing-cpython-3.11");

        touch(&engine);
        touch(&path_uv);
        touch(&kernel_python_path(&agent_dir));
        fs::write(
            venv.join("pyvenv.cfg"),
            format!("home = {}\nimplementation = CPython\n", missing_python.display()),
        )
        .unwrap();
        let path_var = env::join_paths([&path_dir]).unwrap();

        let before = diagnose_with(
            Some(&app_dir),
            &engine,
            Some(&home),
            Some(&path_var),
            Some(&agent_dir),
            false,
        );
        assert!(before.needs_repair);
        assert_eq!(check(&before, "kernel").status, CheckStatus::Error);
        assert!(check(&before, "kernel").detail.contains("pyvenv.cfg"));

        let after = repair_with(
            Some(&app_dir),
            &engine,
            Some(&home),
            Some(&path_var),
            Some(&agent_dir),
            false,
            false,
        );
        assert!(!venv.exists());
        assert!(!after.doctor.needs_repair);
        assert_eq!(check(&after.doctor, "kernel").status, CheckStatus::Ok);
        let _ = fs::remove_dir_all(&root);
    }
}
