use std::{
    env,
    fs::File,
    io::{self, Read},
    path::{Path, PathBuf},
    process::{Command, Stdio},
};

use base64::{Engine as _, engine::general_purpose::STANDARD};
use serde_json::{Value, json};
use url::Url;

pub const MAX_ATTACHMENTS: usize = 8;
const TEXT_LIMIT: u64 = 256 * 1024;
const IMAGE_LIMIT: u64 = 5 * 1024 * 1024;
const DIFF_LIMIT: u64 = 96 * 1024;

pub struct Attachment {
    pub path: PathBuf,
    pub name: String,
    #[allow(dead_code)]
    pub size: usize,
    pub content: Value,
}

impl Attachment {
    pub fn read(path: PathBuf) -> Result<Self, String> {
        let name = path
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned();
        let result = (|| {
            let mime = match path
                .extension()
                .and_then(|ext| ext.to_str())
                .unwrap_or_default()
                .to_ascii_lowercase()
                .as_str()
            {
                "png" => Some("image/png"),
                "jpg" | "jpeg" => Some("image/jpeg"),
                "webp" => Some("image/webp"),
                "gif" => Some("image/gif"),
                _ => None,
            };
            let limit = if mime.is_some() {
                IMAGE_LIMIT
            } else {
                TEXT_LIMIT
            };
            let file = File::open(&path)?;
            if !file.metadata()?.is_file() {
                return Err(io::Error::other("Choose a regular file."));
            }
            let mut bytes = Vec::new();
            file.take(limit + 1).read_to_end(&mut bytes)?;
            if bytes.len() as u64 > limit {
                return Err(io::Error::other(if mime.is_some() {
                    "Images must be 5 MB or smaller."
                } else {
                    "Text files must be 256 KB or smaller."
                }));
            }
            let uri = Url::from_file_path(&path)
                .map_err(|_| io::Error::other("This file path is unsupported."))?
                .to_string();
            let size = bytes.len();
            let content = if let Some(mime) = mime {
                json!({"type":"image","uri":uri,"mimeType":mime,"data":STANDARD.encode(bytes)})
            } else {
                let text = String::from_utf8(bytes)
                    .ok()
                    .filter(|text| !text.contains('\0'))
                    .ok_or_else(|| io::Error::other("Choose a UTF-8 text file or an image."))?;
                json!({"type":"resource","resource":{"uri":uri,"mimeType":"text/plain","text":text}})
            };
            Ok((size, content))
        })();
        result
            .map(|(size, content)| Self {
                path,
                name: name.clone(),
                size,
                content,
            })
            .map_err(|error: io::Error| format!("{name} · {error}"))
    }
}

#[derive(Clone, PartialEq, Eq)]
pub struct Change {
    pub path: PathBuf,
    pub status: String,
    source: Option<PathBuf>,
}

pub struct Changes {
    root: PathBuf,
    pub files: Vec<Change>,
}

impl Changes {
    pub fn read(workspace: &Path) -> Result<Self, String> {
        let root = output(git(workspace).args(["rev-parse", "--show-toplevel"]))?;
        let root = PathBuf::from(root.trim_end_matches(['\r', '\n']));
        let status = output(git(&root).args([
            "status",
            "--porcelain=v1",
            "-z",
            "--untracked-files=all",
            "--ignore-submodules=dirty",
        ]))?;
        Ok(Self {
            root,
            files: parse_status(&status),
        })
    }

    pub fn diff(&self, change: &Change) -> Result<String, String> {
        if change.status == "??" {
            let file = File::open(self.root.join(&change.path)).map_err(|err| err.to_string())?;
            let mut bytes = Vec::new();
            file.take(DIFF_LIMIT + 1)
                .read_to_end(&mut bytes)
                .map_err(|err| err.to_string())?;
            if bytes.contains(&0) || std::str::from_utf8(&bytes).is_err() {
                return Ok("Binary file".into());
            }
            let truncated = bytes.len() as u64 > DIFF_LIMIT;
            let text = String::from_utf8_lossy(&bytes);
            let mut diff = format!("+++ {}\n", change.path.display());
            for line in text.lines() {
                diff.push('+');
                diff.push_str(line);
                diff.push('\n');
                if diff.len() as u64 > DIFF_LIMIT {
                    break;
                }
            }
            if truncated {
                diff.push_str("… Preview limit reached");
            }
            return Ok(diff);
        }
        let args = ["diff", "--no-ext-diff", "--no-textconv", "--no-color"];
        let mut patches = Vec::new();
        for staged in [true, false] {
            let mut command = git(&self.root);
            command.args(args);
            if staged {
                command.arg("--cached");
            }
            command.arg("--").arg(&change.path);
            if let Some(source) = &change.source {
                command.arg(source);
            }
            let diff = preview(&mut command)?;
            if !diff.is_empty() {
                patches.push(format!(
                    "{}\n{diff}",
                    if staged { "Staged" } else { "Working tree" }
                ));
            }
        }
        Ok(patches.join("\n"))
    }
}

pub(crate) fn git(root: &Path) -> Command {
    let mut command = Command::new(git_executable());
    command
        .current_dir(root)
        .arg("--literal-pathspecs")
        .env("LC_ALL", "C")
        .env("GIT_OPTIONAL_LOCKS", "0");
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x0800_0000);
    }
    command
}

pub(crate) fn git_executable() -> PathBuf {
    if !cfg!(windows) {
        return "git".into();
    }
    let path = env::var_os("PATH").unwrap_or_default();
    let installed = [
        ("ProgramFiles", "Git/cmd/git.exe"),
        ("ProgramW6432", "Git/cmd/git.exe"),
        ("LOCALAPPDATA", "Programs/Git/cmd/git.exe"),
    ];
    env::split_paths(&path)
        .map(|dir| dir.join("git.exe"))
        .chain(installed.into_iter().filter_map(|(variable, relative)| {
            env::var_os(variable).map(|dir| PathBuf::from(dir).join(relative))
        }))
        .find(|file| file.is_file())
        .unwrap_or_else(|| "git.exe".into())
}

fn output(command: &mut Command) -> Result<String, String> {
    let result = command.output().map_err(|error| {
        if error.kind() == io::ErrorKind::NotFound {
            "Git is unavailable or the workspace folder no longer exists.".into()
        } else {
            error.to_string()
        }
    })?;
    if result.status.success() {
        String::from_utf8(result.stdout)
            .map_err(|_| "Git returned an unsupported path encoding.".into())
    } else {
        let error = String::from_utf8_lossy(&result.stderr);
        Err(if error.contains("not a git repository") {
            "This folder is outside a Git repository.".into()
        } else {
            error.trim().into()
        })
    }
}

fn preview(command: &mut Command) -> Result<String, String> {
    let mut child = command
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|error| error.to_string())?;
    let mut bytes = Vec::new();
    let read = child
        .stdout
        .take()
        .expect("piped stdout")
        .take(DIFF_LIMIT + 1)
        .read_to_end(&mut bytes);
    let truncated = bytes.len() as u64 > DIFF_LIMIT;
    if truncated || read.is_err() {
        let _ = child.kill();
    }
    let status = child.wait().map_err(|error| error.to_string())?;
    read.map_err(|error| error.to_string())?;
    if truncated {
        bytes.truncate(DIFF_LIMIT as usize);
        return Ok(format!(
            "{}\n… Preview limit reached",
            String::from_utf8_lossy(&bytes)
        ));
    }
    if !status.success() {
        return Err("Git could not read the patch.".into());
    }
    Ok(String::from_utf8_lossy(&bytes).into_owned())
}

fn parse_status(status: &str) -> Vec<Change> {
    let mut entries = status.split_terminator('\0');
    let mut files = Vec::new();
    while let Some(entry) = entries.next() {
        let Some((status, path)) = entry.get(..2).zip(entry.get(3..)) else {
            continue;
        };
        let source = if status.contains(['R', 'C']) {
            entries.next().map(PathBuf::from)
        } else {
            None
        };
        files.push(Change {
            path: path.into(),
            status: status.into(),
            source,
        });
    }
    files
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn status_preserves_rename_and_literal_paths() {
        let changes = parse_status("R  new name.rs\0old name.rs\0?? [notes].txt\0 M src/app.rs\0");
        assert_eq!(changes.len(), 3);
        assert_eq!(changes[0].path, Path::new("new name.rs"));
        assert_eq!(changes[0].source.as_deref(), Some(Path::new("old name.rs")));
        assert_eq!(changes[1].path, Path::new("[notes].txt"));
        assert_eq!(changes[2].status, " M");
    }
}
