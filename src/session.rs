use std::{
    env, fs, io,
    path::PathBuf,
    time::{SystemTime, UNIX_EPOCH},
};

use serde::{Deserialize, Serialize};

use crate::{conversation::Turn, pane_tabs::PaneTabs, threads::Meta};

#[derive(Serialize, Deserialize)]
pub struct History {
    pub key: String,
    pub workspace: PathBuf,
    pub resume: Option<String>,
    pub turns: Vec<Turn>,
    /// The right pane's tabs for this session (files from before tabs get the default).
    #[serde(default)]
    pub pane: PaneTabs,
    /// The sidebar's name, pin, archive and unread marks (src/threads.rs).
    #[serde(default)]
    pub meta: Meta,
}

impl History {
    pub fn new(workspace: PathBuf) -> Self {
        let timestamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos();
        Self {
            key: format!("{timestamp:020}-{}", std::process::id()),
            workspace,
            resume: None,
            turns: Vec::new(),
            pane: PaneTabs::default(),
            meta: Meta::default(),
        }
    }

    pub fn read_all() -> io::Result<Vec<Self>> {
        let mut entries = match fs::read_dir(directory()?) {
            Ok(entries) => entries.collect::<io::Result<Vec<_>>>()?,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(error) => return Err(error),
        };
        entries.sort_unstable_by_key(|entry| entry.file_name());
        entries
            .into_iter()
            .filter_map(|entry| {
                let path = entry.path();
                (path.extension()? == "json").then_some(path)
            })
            .map(|path| {
                let mut history: Self = serde_json::from_slice(&fs::read(&path)?)?;
                history.key = path
                    .file_stem()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .into_owned();
                Ok(history)
            })
            .collect()
    }

    pub fn save(&self, turns: &[Turn]) -> io::Result<()> {
        #[derive(Serialize)]
        struct Stored<'a> {
            key: &'a str,
            workspace: &'a PathBuf,
            resume: &'a Option<String>,
            turns: &'a [Turn],
            pane: &'a PaneTabs,
            meta: &'a Meta,
        }
        let dir = directory()?;
        fs::create_dir_all(&dir)?;
        let target = dir.join(format!("{}.json", self.key));
        let temporary = dir.join(format!("{}.{}.tmp", self.key, std::process::id()));
        let data = serde_json::to_vec(&Stored {
            key: &self.key,
            workspace: &self.workspace,
            resume: &self.resume,
            turns,
            pane: &self.pane,
            meta: &self.meta,
        })?;
        fs::write(&temporary, data)?;
        fs::rename(temporary, target)
    }
}

impl History {
    /// Deletes this session's history file (nothing to do when it was never saved).
    pub fn delete(&self) -> io::Result<()> {
        match fs::remove_file(directory()?.join(format!("{}.json", self.key))) {
            Err(error) if error.kind() != io::ErrorKind::NotFound => Err(error),
            _ => Ok(()),
        }
    }
}

fn directory() -> io::Result<PathBuf> {
    env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .map(|dir| dir.join("Prime Agent Desktop").join("sessions"))
        .ok_or_else(|| io::Error::other("Windows local application data is unavailable."))
}
