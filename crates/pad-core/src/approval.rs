//! Tool approvals: an ACP `session/request_permission` request read into a tool card model.
//!
//! The card says what the agent wants to do in plain words ("Run command", "Edit 3 files"), then
//! shows the thing itself the way it reads best: a command as a code block, files as chips with
//! their line counts, a URL or a search as one line, anything else as a few `name: value` rows.
//! Nothing is ever shown as raw JSON. The buttons follow the request's own options by their ACP
//! `kind` (`allow_once`, `allow_always`, `reject_once`, `reject_always`): Allow once, Always,
//! Deny.
//!
//! Prime Agent does not send `session/request_permission` today (docs/backend-spec.md, F1): its
//! tools run unasked. The card is wired to real requests for when it does, and the CI screenshot
//! shows it from a labelled replay fixture (tests/fixtures/acp/approvals.jsonl).

use serde_json::Value;

/// What kind of action the agent asks for (ACP `ToolKind`, plus Python cells, which Prime Agent
/// sends as `execute` with `rawInput.code`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ApprovalKind {
    Command,
    Python,
    Edit,
    Delete,
    Move,
    Read,
    Fetch,
    Search,
    Other,
}

impl ApprovalKind {
    fn from_acp(kind: &str, raw: &Value) -> Self {
        match kind {
            "execute" if raw.get("code").is_some_and(Value::is_string) && command(raw).is_none() => ApprovalKind::Python,
            "execute" => ApprovalKind::Command,
            "edit" => ApprovalKind::Edit,
            "delete" => ApprovalKind::Delete,
            "move" => ApprovalKind::Move,
            "read" => ApprovalKind::Read,
            "fetch" => ApprovalKind::Fetch,
            "search" => ApprovalKind::Search,
            _ => ApprovalKind::Other,
        }
    }

    /// Hugeicons glyph (assets/icons).
    pub fn icon(self) -> &'static str {
        match self {
            ApprovalKind::Command | ApprovalKind::Python => "terminal",
            ApprovalKind::Edit => "pencil",
            ApprovalKind::Delete => "trash-2",
            ApprovalKind::Move => "move",
            ApprovalKind::Read => "file-text",
            ApprovalKind::Fetch => "globe",
            ApprovalKind::Search => "search",
            ApprovalKind::Other => "wrench",
        }
    }
}

/// One file the request touches, with the line counts of its diff when the request carries one.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FileChip {
    pub path: String,
    pub added: Option<usize>,
    pub removed: Option<usize>,
}

impl FileChip {
    /// The file's name (the last path part).
    pub fn name(&self) -> &str {
        self.path.rsplit(['/', '\\']).find(|part| !part.is_empty()).unwrap_or(&self.path)
    }

    /// The folder part, when there is one.
    pub fn folder(&self) -> Option<&str> {
        let name = self.name();
        let folder = self.path[..self.path.len() - name.len()].trim_end_matches(['/', '\\']);
        (!folder.is_empty()).then_some(folder)
    }
}

/// What the card shows under its title.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Body {
    /// A shell command (or a Python cell) as a code block, with its working folder.
    Code { code: String, language: &'static str, cwd: Option<String> },
    /// Files as chips.
    Files(Vec<FileChip>),
    /// One line: a URL, a search query or pattern.
    Line(String),
    /// `name: value` rows from the tool's input, scalars only.
    Fields(Vec<(String, String)>),
    Nothing,
}

/// How a button answers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Choice {
    AllowOnce,
    AllowAlways,
    RejectOnce,
    RejectAlways,
}

impl Choice {
    fn from_acp(kind: &str) -> Option<Self> {
        match kind {
            "allow_once" => Some(Choice::AllowOnce),
            "allow_always" => Some(Choice::AllowAlways),
            "reject_once" => Some(Choice::RejectOnce),
            "reject_always" => Some(Choice::RejectAlways),
            _ => None,
        }
    }
}

/// One of the request's options.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ApprovalOption {
    pub id: String,
    pub name: String,
    pub choice: Option<Choice>,
}

/// How a button is drawn.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tone {
    Primary,
    Plain,
    Deny,
}

/// A button on the card: its label, the option it sends and its tone.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Button {
    pub label: String,
    pub option: String,
    pub tone: Tone,
}

/// A pending request as a tool card.
#[derive(Clone, Debug, PartialEq)]
pub struct Approval {
    /// The JSON-RPC id the answer goes back to.
    pub id: Value,
    pub kind: ApprovalKind,
    /// The plain-words title ("Run command", "Edit 3 files").
    pub title: String,
    /// The agent's own title for the call, when it says more than [`Approval::title`].
    pub detail: Option<String>,
    pub body: Body,
    pub options: Vec<ApprovalOption>,
}

const MAX_FIELDS: usize = 6;
const MAX_VALUE: usize = 160;

impl Approval {
    /// Reads `params` of a `session/request_permission` request with JSON-RPC id `id`. `None` when
    /// it names no tool call or offers no options (the caller then answers "cancelled").
    pub fn from_request(id: &Value, params: &Value) -> Option<Self> {
        let tool = params.get("toolCall").filter(|tool| tool.is_object())?;
        let options: Vec<ApprovalOption> = params["options"]
            .as_array()?
            .iter()
            .filter_map(|option| {
                Some(ApprovalOption {
                    id: option["optionId"].as_str()?.to_owned(),
                    name: option["name"].as_str().unwrap_or_default().to_owned(),
                    choice: option["kind"].as_str().and_then(Choice::from_acp),
                })
            })
            .collect();
        if options.is_empty() {
            return None;
        }
        let raw = tool.get("rawInput").cloned().unwrap_or(Value::Null);
        let kind = ApprovalKind::from_acp(tool["kind"].as_str().unwrap_or_default(), &raw);
        let agent_title = tool["title"].as_str().map(str::trim).filter(|t| !t.is_empty());
        let files = files(tool, &raw);
        let body = match kind {
            ApprovalKind::Command => Body::Code {
                code: command(&raw).unwrap_or_default(),
                language: "shell",
                cwd: string_at(&raw, &["cwd", "workdir", "working_directory", "workingDirectory"]),
            },
            ApprovalKind::Python => Body::Code {
                code: raw["code"].as_str().unwrap_or_default().trim_end().to_owned(),
                language: "python",
                cwd: None,
            },
            ApprovalKind::Edit | ApprovalKind::Delete | ApprovalKind::Move | ApprovalKind::Read if !files.is_empty() => {
                Body::Files(files.clone())
            }
            ApprovalKind::Fetch => string_at(&raw, &["url", "uri", "href"]).map_or_else(|| fields(&raw), Body::Line),
            ApprovalKind::Search => {
                string_at(&raw, &["query", "pattern", "q", "search"]).map_or_else(|| fields(&raw), Body::Line)
            }
            _ => fields(&raw),
        };
        let body = match body {
            Body::Code { ref code, .. } if code.trim().is_empty() => fields(&raw),
            body => body,
        };
        let count = files.len();
        let noun = |one: &str, many: &str| match count {
            0 | 1 => one.to_owned(),
            n => format!("{many} {n} files"),
        };
        let title = match kind {
            ApprovalKind::Command => "Run command".to_owned(),
            ApprovalKind::Python => "Run Python cell".to_owned(),
            ApprovalKind::Edit => noun("Edit file", "Edit"),
            ApprovalKind::Delete => noun("Delete file", "Delete"),
            ApprovalKind::Move => "Move file".to_owned(),
            ApprovalKind::Read => noun("Read file", "Read"),
            ApprovalKind::Fetch => "Open web page".to_owned(),
            ApprovalKind::Search => "Search".to_owned(),
            ApprovalKind::Other => agent_title.unwrap_or("Use a tool").to_owned(),
        };
        let detail = agent_title
            .filter(|t| !title.to_lowercase().contains(&t.to_lowercase()))
            .filter(|_| kind != ApprovalKind::Other)
            .map(str::to_owned);
        Some(Self { id: id.clone(), kind, title, detail, body, options })
    }

    /// Allow once (primary), Always, Deny: one button per answer the request offers, by kind.
    /// Options without a known kind keep their own names, after those.
    pub fn buttons(&self) -> Vec<Button> {
        let find = |choice: Choice| self.options.iter().find(|o| o.choice == Some(choice));
        let mut buttons = Vec::new();
        if let Some(o) = find(Choice::AllowOnce) {
            buttons.push(Button { label: "Allow once".into(), option: o.id.clone(), tone: Tone::Primary });
        }
        if let Some(o) = find(Choice::AllowAlways) {
            let tone = if buttons.is_empty() { Tone::Primary } else { Tone::Plain };
            buttons.push(Button { label: "Always".into(), option: o.id.clone(), tone });
        }
        if let Some(o) = find(Choice::RejectOnce).or_else(|| find(Choice::RejectAlways)) {
            buttons.push(Button { label: "Deny".into(), option: o.id.clone(), tone: Tone::Deny });
        }
        for option in self.options.iter().filter(|o| o.choice.is_none()) {
            let tone = if buttons.is_empty() { Tone::Primary } else { Tone::Plain };
            let label = if option.name.is_empty() { option.id.clone() } else { option.name.clone() };
            buttons.push(Button { label, option: option.id.clone(), tone });
        }
        buttons
    }
}

/// The command a shell call runs: `command` / `cmd` as a string, or an argv array joined.
fn command(raw: &Value) -> Option<String> {
    ["command", "cmd", "script"].iter().find_map(|key| match &raw[key] {
        Value::String(s) if !s.trim().is_empty() => Some(s.trim_end().to_owned()),
        Value::Array(parts) if !parts.is_empty() => Some(
            parts
                .iter()
                .map(|part| match part.as_str() {
                    Some(s) if s.contains(char::is_whitespace) => format!("\"{s}\""),
                    Some(s) => s.to_owned(),
                    None => part.to_string(),
                })
                .collect::<Vec<_>>()
                .join(" "),
        ),
        _ => None,
    })
}

fn string_at(raw: &Value, keys: &[&str]) -> Option<String> {
    keys.iter()
        .find_map(|key| raw[key].as_str().map(str::trim).filter(|s| !s.is_empty()).map(str::to_owned))
}

/// Files from `diff` content, `locations` and path-like `rawInput` keys, each once, with line
/// counts from diffs.
fn files(tool: &Value, raw: &Value) -> Vec<FileChip> {
    let mut chips: Vec<FileChip> = Vec::new();
    let mut add = |path: &str, counts: Option<(usize, usize)>| {
        let path = path.trim();
        if path.is_empty() {
            return;
        }
        match chips.iter_mut().find(|chip| chip.path == path) {
            Some(chip) => {
                if let Some((added, removed)) = counts {
                    chip.added = Some(chip.added.unwrap_or(0) + added);
                    chip.removed = Some(chip.removed.unwrap_or(0) + removed);
                }
            }
            None => chips.push(FileChip {
                path: path.to_owned(),
                added: counts.map(|c| c.0),
                removed: counts.map(|c| c.1),
            }),
        }
    };
    for part in tool["content"].as_array().into_iter().flatten() {
        if part["type"].as_str() == Some("diff")
            && let Some(path) = part["path"].as_str()
        {
            let old = part["oldText"].as_str().unwrap_or_default();
            let new = part["newText"].as_str().unwrap_or_default();
            add(path, Some(line_counts(old, new)));
        }
    }
    for location in tool["locations"].as_array().into_iter().flatten() {
        if let Some(path) = location["path"].as_str() {
            add(path, None);
        }
    }
    for key in ["path", "file_path", "filePath", "file", "source", "destination", "target"] {
        if let Some(path) = raw[key].as_str() {
            add(path, None);
        }
    }
    for key in ["paths", "files"] {
        for path in raw[key].as_array().into_iter().flatten().filter_map(Value::as_str) {
            add(path, None);
        }
    }
    chips
}

/// Lines added and removed between `old` and `new`, by a longest-common-subsequence line diff
/// (quadratic, so very long texts fall back to counting lines not shared).
pub fn line_counts(old: &str, new: &str) -> (usize, usize) {
    let a: Vec<&str> = if old.is_empty() { Vec::new() } else { old.lines().collect() };
    let b: Vec<&str> = if new.is_empty() { Vec::new() } else { new.lines().collect() };
    if a.len().saturating_mul(b.len()) > 4_000_000 {
        let mut pool: std::collections::HashMap<&str, isize> = std::collections::HashMap::new();
        for line in &a {
            *pool.entry(line).or_default() += 1;
        }
        let mut common = 0;
        for line in &b {
            if let Some(n) = pool.get_mut(line)
                && *n > 0
            {
                *n -= 1;
                common += 1;
            }
        }
        return (b.len() - common, a.len() - common);
    }
    let mut row = vec![0usize; b.len() + 1];
    for x in &a {
        let mut diagonal = 0;
        for (j, y) in b.iter().enumerate() {
            let up = row[j + 1];
            row[j + 1] = if x == y { diagonal + 1 } else { up.max(row[j]) };
            diagonal = up;
        }
    }
    let common = row[b.len()];
    (b.len() - common, a.len() - common)
}

/// `name: value` rows for the input's scalar fields; nested values are summarised, never dumped.
fn fields(raw: &Value) -> Body {
    let Some(object) = raw.as_object() else {
        return match raw {
            Value::String(s) if !s.trim().is_empty() => Body::Line(clip(s.trim())),
            _ => Body::Nothing,
        };
    };
    let rows: Vec<(String, String)> = object
        .iter()
        .filter_map(|(key, value)| {
            let text = match value {
                Value::Null => return None,
                Value::String(s) => clip(s.trim()),
                Value::Bool(b) => if *b { "yes" } else { "no" }.to_owned(),
                Value::Number(n) => n.to_string(),
                Value::Array(items) => match items.len() {
                    1 => "1 item".to_owned(),
                    n => format!("{n} items"),
                },
                Value::Object(map) => match map.len() {
                    1 => "1 field".to_owned(),
                    n => format!("{n} fields"),
                },
            };
            Some((humanize(key), text))
        })
        .take(MAX_FIELDS)
        .collect();
    if rows.is_empty() { Body::Nothing } else { Body::Fields(rows) }
}

fn clip(s: &str) -> String {
    let first = s.lines().next().unwrap_or_default();
    let more = s.lines().nth(1).is_some();
    let mut out: String = first.chars().take(MAX_VALUE).collect();
    if more || first.chars().count() > MAX_VALUE {
        out.push('…');
    }
    out
}

/// `file_path` / `filePath` → `File path`.
fn humanize(key: &str) -> String {
    let mut words = String::new();
    let mut prev_lower = false;
    for c in key.chars() {
        if c == '_' || c == '-' {
            words.push(' ');
            prev_lower = false;
        } else if c.is_uppercase() && prev_lower {
            words.push(' ');
            words.extend(c.to_lowercase());
            prev_lower = false;
        } else {
            words.push(c);
            prev_lower = c.is_lowercase();
        }
    }
    let mut chars = words.trim().chars();
    match chars.next() {
        Some(first) => first.to_uppercase().chain(chars.flat_map(char::to_lowercase)).collect(),
        None => String::new(),
    }
}

/// Which pending request the card shows when there are several (the pager's page).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Pager {
    page: usize,
}

impl Pager {
    /// The page to show for `len` pending requests.
    pub fn page(self, len: usize) -> usize {
        self.page.min(len.saturating_sub(1))
    }

    pub fn next(&mut self, len: usize) {
        if len > 0 {
            self.page = (self.page(len) + 1).min(len - 1);
        }
    }

    pub fn previous(&mut self, len: usize) {
        self.page = self.page(len).saturating_sub(1);
    }

    /// After the request at `index` was answered and removed (`len` left): stay on the same
    /// request if it was another one, else show the one that slid into its place.
    pub fn removed(&mut self, index: usize, len: usize) {
        if index < self.page {
            self.page -= 1;
        }
        self.page = self.page(len);
    }

    /// "2 of 3", when there is more than one.
    pub fn label(self, len: usize) -> Option<String> {
        (len > 1).then(|| format!("{} of {len}", self.page(len) + 1))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn options() -> Value {
        json!([
            {"optionId":"allow","name":"Allow","kind":"allow_once"},
            {"optionId":"always","name":"Always allow","kind":"allow_always"},
            {"optionId":"reject","name":"Reject","kind":"reject_once"}
        ])
    }

    #[test]
    fn shell_command_reads_as_a_code_block_with_its_folder() {
        let params = json!({"sessionId":"s","toolCall":{"toolCallId":"t1","title":"bash","kind":"execute",
            "rawInput":{"command":"cargo test -p cache -- --nocapture","cwd":"D:\\prime"}},"options":options()});
        let a = Approval::from_request(&json!(7), &params).unwrap();
        assert_eq!(a.kind, ApprovalKind::Command);
        assert_eq!(a.title, "Run command");
        assert_eq!(a.detail.as_deref(), Some("bash"));
        assert_eq!(
            a.body,
            Body::Code { code: "cargo test -p cache -- --nocapture".into(), language: "shell", cwd: Some("D:\\prime".into()) }
        );
        let labels: Vec<_> = a.buttons().into_iter().map(|b| (b.label, b.option, b.tone)).collect();
        assert_eq!(
            labels,
            [
                ("Allow once".to_owned(), "allow".to_owned(), Tone::Primary),
                ("Always".to_owned(), "always".to_owned(), Tone::Plain),
                ("Deny".to_owned(), "reject".to_owned(), Tone::Deny)
            ]
        );
    }

    #[test]
    fn argv_commands_join_and_quote() {
        let params = json!({"toolCall":{"kind":"execute","rawInput":{"command":["git","commit","-m","fix cache lock"]}},"options":options()});
        let a = Approval::from_request(&json!("p"), &params).unwrap();
        assert!(matches!(a.body, Body::Code { ref code, .. } if code == "git commit -m \"fix cache lock\""));
    }

    #[test]
    fn python_cells_show_their_code() {
        let params = json!({"toolCall":{"kind":"execute","title":"Python cell","rawInput":{"code":"print(1)\n"}},"options":options()});
        let a = Approval::from_request(&json!(1), &params).unwrap();
        assert_eq!(a.title, "Run Python cell");
        assert_eq!(a.detail, None);
        assert!(matches!(a.body, Body::Code { ref code, language: "python", .. } if code == "print(1)"));
    }

    #[test]
    fn edits_count_files_and_lines_from_diffs() {
        let params = json!({"toolCall":{"kind":"edit","title":"edit",
            "content":[
                {"type":"diff","path":"src/cache.rs","oldText":"a\nb\nc","newText":"a\nB\nc\nd"},
                {"type":"diff","path":"src/lib.rs","oldText":"","newText":"mod cache;"}
            ],
            "locations":[{"path":"src/cache.rs"},{"path":"tests/cache.rs"}]},
            "options":options()});
        let a = Approval::from_request(&json!(2), &params).unwrap();
        assert_eq!(a.title, "Edit 3 files");
        let Body::Files(files) = &a.body else { panic!("files") };
        assert_eq!(files.len(), 3);
        assert_eq!((files[0].added, files[0].removed), (Some(2), Some(1)));
        assert_eq!((files[1].added, files[1].removed), (Some(1), Some(0)));
        assert_eq!((files[2].added, files[2].removed), (None, None));
        assert_eq!(files[0].name(), "cache.rs");
        assert_eq!(files[0].folder(), Some("src"));
        assert_eq!(files[2].folder(), Some("tests"));
    }

    #[test]
    fn one_file_reads_singular() {
        let params = json!({"toolCall":{"kind":"edit","rawInput":{"file_path":"README.md"}},"options":options()});
        let a = Approval::from_request(&json!(3), &params).unwrap();
        assert_eq!(a.title, "Edit file");
        assert!(matches!(&a.body, Body::Files(f) if f.len() == 1 && f[0].folder().is_none()));
    }

    #[test]
    fn unknown_tools_get_rows_never_json() {
        let params = json!({"toolCall":{"kind":"other","title":"Send message",
            "rawInput":{"channelId":"C042","text":"Deploy is done\nsecond line","urgent":true,"meta":{"a":1,"b":2},"tags":["x"]}},
            "options":[{"optionId":"ok","name":"Send","kind":"allow_once"},{"optionId":"no","name":"Cancel","kind":"reject_once"}]});
        let a = Approval::from_request(&json!(4), &params).unwrap();
        assert_eq!(a.title, "Send message");
        let Body::Fields(rows) = &a.body else { panic!("fields") };
        assert!(rows.contains(&("Channel id".into(), "C042".into())));
        assert!(rows.contains(&("Text".into(), "Deploy is done…".into())));
        assert!(rows.contains(&("Urgent".into(), "yes".into())));
        assert!(rows.contains(&("Meta".into(), "2 fields".into())));
        assert!(rows.contains(&("Tags".into(), "1 item".into())));
        for (_, value) in rows {
            assert!(!value.contains('{') && !value.contains('['), "{value}");
        }
    }

    #[test]
    fn fetch_and_search_are_one_line() {
        let fetch = json!({"toolCall":{"kind":"fetch","rawInput":{"url":"https://docs.subq.ai/v1"}},"options":options()});
        let a = Approval::from_request(&json!(5), &fetch).unwrap();
        assert_eq!((a.title.as_str(), a.body.clone()), ("Open web page", Body::Line("https://docs.subq.ai/v1".into())));
        let search = json!({"toolCall":{"kind":"search","rawInput":{"pattern":"fn get"}},"options":options()});
        assert_eq!(Approval::from_request(&json!(6), &search).unwrap().body, Body::Line("fn get".into()));
    }

    #[test]
    fn requests_without_options_or_tool_are_refused() {
        assert!(Approval::from_request(&json!(1), &json!({"toolCall":{"kind":"edit"},"options":[]})).is_none());
        assert!(Approval::from_request(&json!(1), &json!({"options":options()})).is_none());
    }

    #[test]
    fn options_without_kinds_keep_their_names() {
        let params = json!({"toolCall":{"kind":"execute","rawInput":{"command":"ls"}},
            "options":[{"optionId":"a","name":"Yes"},{"optionId":"r","name":"No","kind":"reject_always"}]});
        let buttons = Approval::from_request(&json!(1), &params).unwrap().buttons();
        assert_eq!(buttons[0], Button { label: "Deny".into(), option: "r".into(), tone: Tone::Deny });
        assert_eq!(buttons[1], Button { label: "Yes".into(), option: "a".into(), tone: Tone::Plain });
    }

    #[test]
    fn line_counts_follow_a_real_diff() {
        assert_eq!(line_counts("", ""), (0, 0));
        assert_eq!(line_counts("a\nb", "a\nb"), (0, 0));
        assert_eq!(line_counts("a\nb\nc", "a\nc"), (0, 1));
        assert_eq!(line_counts("x", "y\nz"), (2, 1));
    }

    #[test]
    fn pager_pages_and_follows_removals() {
        let mut pager = Pager::default();
        assert_eq!(pager.label(1), None);
        assert_eq!(pager.label(3).as_deref(), Some("1 of 3"));
        pager.next(3);
        pager.next(3);
        pager.next(3);
        assert_eq!(pager.page(3), 2);
        pager.previous(3);
        assert_eq!(pager.label(3).as_deref(), Some("2 of 3"));
        // Answering the first one keeps the same request in view (now page 0 of 2).
        pager.removed(0, 2);
        assert_eq!(pager.page(2), 0);
        // Answering the shown last one shows the one before.
        pager.next(2);
        pager.removed(1, 1);
        assert_eq!(pager.page(1), 0);
        pager.removed(0, 0);
        assert_eq!(pager.page(0), 0);
    }
}
