//! Start-up and crash reporting. The release exe has no console (windows_subsystem), so a panic
//! or a failed window would otherwise vanish silently. Every panic is appended to
//! `%LOCALAPPDATA%\Prime Agent Desktop\crash.log` and shown in a message box.

use std::{fs, io::Write as _, path::PathBuf};

pub fn log_path() -> PathBuf {
    std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir)
        .join("Prime Agent Desktop")
        .join("crash.log")
}

pub fn append(text: &str) {
    let path = log_path();
    if let Some(dir) = path.parent() {
        let _ = fs::create_dir_all(dir);
    }
    if let Ok(mut file) = fs::OpenOptions::new().create(true).append(true).open(&path) {
        let secs = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        let _ = writeln!(file, "[unix {secs}] {text}");
    }
}

/// Tell the user something went wrong, with where the log is.
pub fn alert(text: &str) {
    let message = format!(
        "{text}\n\nDetails were saved to:\n{}",
        log_path().display()
    );
    #[cfg(windows)]
    {
        use windows_sys::Win32::UI::WindowsAndMessaging::{MB_ICONERROR, MB_OK, MessageBoxW};
        let wide = |s: &str| s.encode_utf16().chain(Some(0)).collect::<Vec<u16>>();
        let body = wide(&message);
        let title = wide("Prime Agent Desktop");
        // SAFETY: both buffers are NUL-terminated UTF-16 and live for the call.
        unsafe {
            MessageBoxW(std::ptr::null_mut(), body.as_ptr(), title.as_ptr(), MB_OK | MB_ICONERROR);
        }
    }
    #[cfg(not(windows))]
    eprintln!("{message}");
}

pub fn install() {
    append(&format!(
        "start v{} on {} {}",
        env!("CARGO_PKG_VERSION"),
        std::env::consts::OS,
        std::env::consts::ARCH
    ));
    let default = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let backtrace = std::backtrace::Backtrace::force_capture();
        append(&format!("panic: {info}\n{backtrace}"));
        alert(&format!("Prime Agent Desktop stopped unexpectedly.\n\n{info}"));
        default(info);
    }));
}

#[cfg(test)]
mod tests {
    #[test]
    fn log_lives_under_the_app_folder() {
        let path = super::log_path();
        assert!(path.ends_with("Prime Agent Desktop/crash.log") || path.ends_with("Prime Agent Desktop\\crash.log"));
    }
}
