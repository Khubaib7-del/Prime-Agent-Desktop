//! `@` mentions: the workspace file index behind the composer's popover, the fuzzy ranking over
//! it, and the ACP content blocks a mention becomes when the prompt is sent.
//!
//! - [`walk`] lists the workspace the way Git sees it (`git ls-files --cached --others
//!   --exclude-standard`, so every `.gitignore`, `.git/info/exclude` and the global excludes
//!   apply) and falls back to a plain walk that honours `.gitignore` files when the folder is not
//!   a repository or Git is missing. Both stop at [`MAX_ENTRIES`]; the shell runs this on the
//!   background executor.
//! - [`rank`] scores a query against file names first, then whole paths.
//! - [`Mention::block`] follows ACP's content model: a text file small enough to embed is an
//!   embedded `resource` (only when the agent advertised `promptCapabilities.embeddedContext`),
//!   anything else is a `resource_link` with the `uri` and `name` the spec requires.

use std::{
    collections::BTreeSet,
    fs::{self, File},
    io::{BufRead, BufReader, Read},
    ops::Range,
    path::{Path, PathBuf},
    process::Stdio,
    time::{Duration, Instant},
};

use serde_json::{Value, json};
use url::Url;

/// Most entries (files and folders) the index holds; larger repositories are cut off here.
pub const MAX_ENTRIES: usize = 50_000;
/// The plain walk gives up after this long even if it is under [`MAX_ENTRIES`].
const WALK_BUDGET: Duration = Duration::from_secs(4);
/// Deepest folder level the plain walk descends into.
const MAX_DEPTH: usize = 32;
/// Largest file embedded as text; bigger files are sent as links.
pub const EMBED_LIMIT: u64 = 256 * 1024;
/// Total embedded text per prompt; mentions past it are sent as links.
pub const EMBED_BUDGET: u64 = 1024 * 1024;
/// Most mentions sent with one prompt.
pub const MAX_MENTIONS: usize = 24;
/// Folders the plain walk never enters (the fallback has no Git to tell it).
const ALWAYS_SKIP: &[&str] = &[".git", ".hg", ".svn", "node_modules", "target", ".venv", "__pycache__"];

/// One file or folder, relative to the workspace root with `/` separators.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Entry {
    pub rel: String,
    pub is_dir: bool,
}

impl Entry {
    /// The last path component.
    pub fn name(&self) -> &str {
        self.rel.rsplit('/').next().unwrap_or(&self.rel)
    }

    /// Everything before the name (`src/` for `src/main.rs`), empty at the root.
    pub fn parent(&self) -> &str {
        &self.rel[..self.rel.len() - self.name().len()]
    }

    fn depth(&self) -> usize {
        self.rel.matches('/').count()
    }
}

/// The workspace's files and folders.
#[derive(Clone, Debug, Default)]
pub struct Index {
    pub root: PathBuf,
    /// Folders first, then files, each sorted by path.
    pub entries: Vec<Entry>,
    /// The walk stopped at [`MAX_ENTRIES`] (or the time budget) before listing everything.
    pub truncated: bool,
    /// Listed by Git (`true`) or by the plain walk.
    #[cfg_attr(not(test), allow(dead_code))]
    pub git: bool,
}

/// Lists `root` up to `cap` entries. Blocking: call it off the UI thread.
pub fn walk(root: &Path, cap: usize) -> Index {
    if let Some(index) = git_walk(root, cap) {
        return index;
    }
    plain_walk(root, cap)
}

fn finish(root: &Path, files: Vec<String>, mut truncated: bool, cap: usize, git: bool) -> Index {
    let mut dirs = BTreeSet::new();
    for file in &files {
        let mut path = file.as_str();
        while let Some(slash) = path.rfind('/') {
            path = &path[..slash];
            if !dirs.insert(path.to_owned()) {
                break;
            }
        }
    }
    let mut entries: Vec<Entry> = dirs.into_iter().map(|rel| Entry { rel, is_dir: true }).collect();
    let mut files = files;
    files.sort();
    files.dedup();
    entries.extend(files.into_iter().map(|rel| Entry { rel, is_dir: false }));
    if entries.len() > cap {
        entries.truncate(cap);
        truncated = true;
    }
    Index {
        root: root.to_path_buf(),
        entries,
        truncated,
        git,
    }
}

fn git_walk(root: &Path, cap: usize) -> Option<Index> {
    let mut child = crate::workspace::git(root)
        .args(["ls-files", "-z", "--cached", "--others", "--exclude-standard", "--deduplicate"])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    let mut reader = BufReader::new(child.stdout.take()?);
    let mut files = Vec::new();
    let mut truncated = false;
    let mut raw = Vec::new();
    loop {
        raw.clear();
        match reader.read_until(0, &mut raw) {
            Ok(0) => break,
            Ok(_) => {
                if raw.last() == Some(&0) {
                    raw.pop();
                }
                // Non-UTF-8 names cannot be typed into a mention; skip them.
                if let Ok(path) = std::str::from_utf8(&raw)
                    && !path.is_empty()
                {
                    files.push(path.to_owned());
                }
                if files.len() >= cap {
                    truncated = true;
                    break;
                }
            }
            Err(_) => break,
        }
    }
    if truncated {
        let _ = child.kill();
    }
    let status = child.wait().ok()?;
    // Not a repository (or Git failed): let the plain walk try.
    if !truncated && !status.success() {
        return None;
    }
    Some(finish(root, files, truncated, cap, true))
}

/// One `.gitignore` line, scoped to the folder it was read in.
#[derive(Clone, Debug)]
struct Rule {
    /// The folder the file was in, relative to the root (`""` or `src/`).
    base: String,
    pattern: String,
    negate: bool,
    dir_only: bool,
    /// Matches against the path from `base` rather than any name.
    anchored: bool,
}

impl Rule {
    fn parse(base: &str, line: &str) -> Option<Self> {
        let line = line.trim_end();
        if line.is_empty() || line.starts_with('#') {
            return None;
        }
        let (negate, line) = match line.strip_prefix('!') {
            Some(rest) => (true, rest),
            None => (false, line.strip_prefix('\\').unwrap_or(line)),
        };
        let (dir_only, line) = match line.strip_suffix('/') {
            Some(rest) => (true, rest),
            None => (false, line),
        };
        let anchored = line.contains('/');
        let pattern = line.trim_start_matches('/').to_owned();
        (!pattern.is_empty()).then(|| Self {
            base: base.to_owned(),
            pattern,
            negate,
            dir_only,
            anchored,
        })
    }

    fn matches(&self, rel: &str, is_dir: bool) -> bool {
        if self.dir_only && !is_dir {
            return false;
        }
        let Some(local) = rel.strip_prefix(self.base.as_str()) else {
            return false;
        };
        if self.anchored {
            glob(&self.pattern, local)
        } else {
            glob(&self.pattern, local.rsplit('/').next().unwrap_or(local))
        }
    }
}

/// `true` when `rules` ignore `rel` (the last matching rule wins, as in Git).
fn ignored(rules: &[Rule], rel: &str, is_dir: bool) -> bool {
    let mut out = false;
    for rule in rules {
        if rule.matches(rel, is_dir) {
            out = !rule.negate;
        }
    }
    out
}

/// Gitignore-style glob: `*` and `?` stay inside one path component, `**` crosses them.
pub fn glob(pattern: &str, text: &str) -> bool {
    fn go(p: &[u8], t: &[u8]) -> bool {
        match p.first() {
            None => t.is_empty(),
            Some(b'*') if p.get(1) == Some(&b'*') => {
                let mut rest = &p[2..];
                if rest.first() == Some(&b'/') {
                    // `**/x` also matches `x` at this level.
                    rest = &rest[1..];
                    if go(rest, t) {
                        return true;
                    }
                }
                (0..=t.len()).any(|i| go(rest, &t[i..]))
            }
            Some(b'*') => {
                let rest = &p[1..];
                for i in 0..=t.len() {
                    if go(rest, &t[i..]) {
                        return true;
                    }
                    if t.get(i) == Some(&b'/') {
                        break;
                    }
                }
                false
            }
            Some(b'?') => t.first().is_some_and(|c| *c != b'/') && go(&p[1..], &t[1..]),
            Some(c) => t.first() == Some(c) && go(&p[1..], &t[1..]),
        }
    }
    go(pattern.as_bytes(), text.as_bytes())
}

fn plain_walk(root: &Path, cap: usize) -> Index {
    let started = Instant::now();
    let mut rules: Vec<Rule> = Vec::new();
    let mut files = Vec::new();
    let mut truncated = false;
    // Breadth first, so a cut-off index still holds the shallow files people mention most.
    let mut queue = std::collections::VecDeque::from([(root.to_path_buf(), String::new(), 0usize)]);
    'walk: while let Some((dir, rel, depth)) = queue.pop_front() {
        if let Ok(text) = fs::read_to_string(dir.join(".gitignore")) {
            rules.extend(text.lines().filter_map(|line| Rule::parse(&rel, line)));
        }
        let Ok(read) = fs::read_dir(&dir) else { continue };
        let mut children: Vec<(String, bool)> = read
            .filter_map(Result::ok)
            .filter_map(|entry| {
                let name = entry.file_name().into_string().ok()?;
                // Symlinks are listed but never followed.
                let kind = entry.file_type().ok()?;
                Some((name, kind.is_dir()))
            })
            .collect();
        children.sort();
        for (name, is_dir) in children {
            if is_dir && ALWAYS_SKIP.contains(&name.as_str()) {
                continue;
            }
            let child = format!("{rel}{name}");
            if ignored(&rules, &child, is_dir) {
                continue;
            }
            if is_dir {
                if depth < MAX_DEPTH {
                    queue.push_back((dir.join(&name), format!("{child}/"), depth + 1));
                }
            } else {
                files.push(child);
                if files.len() >= cap {
                    truncated = true;
                    break 'walk;
                }
            }
        }
        if started.elapsed() > WALK_BUDGET {
            truncated = !queue.is_empty();
            break;
        }
    }
    finish(root, files, truncated, cap, false)
}

// ── ranking ──

/// A ranked entry: its index, score and the matched character positions in `rel`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Match {
    pub index: usize,
    pub score: i32,
    pub hits: Vec<usize>,
}

/// Case-insensitive subsequence match of `query` in `text` (chars). Prefers a contiguous run,
/// then word starts. Returns the score and matched char positions.
fn subsequence(query: &[char], text: &str) -> Option<(i32, Vec<usize>)> {
    if query.is_empty() {
        return Some((0, Vec::new()));
    }
    let chars: Vec<char> = text.chars().collect();
    let lower: Vec<char> = chars.iter().map(|c| c.to_lowercase().next().unwrap_or(*c)).collect();
    let word_start = |i: usize| {
        i == 0 || matches!(chars[i - 1], '/' | '\\' | '_' | '-' | '.' | ' ') || (chars[i].is_uppercase() && chars[i - 1].is_lowercase())
    };
    // A contiguous run scores best; take the earliest word-start run, else the earliest run.
    let runs: Vec<usize> = (0..lower.len().saturating_sub(query.len() - 1))
        .filter(|&i| lower[i..i + query.len()] == *query)
        .collect();
    if let Some(&start) = runs.iter().find(|&&i| word_start(i)).or(runs.first()) {
        let mut score = 60 + 12 * query.len() as i32;
        if start == 0 {
            score += 40;
        } else if word_start(start) {
            score += 20;
        }
        if query.len() == lower.len() {
            score += 30;
        }
        return Some((score - start as i32 / 4, (start..start + query.len()).collect()));
    }
    let mut hits = Vec::with_capacity(query.len());
    let mut score = 0;
    let mut qi = 0;
    for (i, c) in lower.iter().enumerate() {
        if qi < query.len() && *c == query[qi] {
            score += if word_start(i) { 8 } else { 1 };
            if hits.last().is_some_and(|&last| last + 1 == i) {
                score += 5;
            }
            hits.push(i);
            qi += 1;
        }
    }
    (qi == query.len()).then(|| (score - (hits[hits.len() - 1] - hits[0]) as i32 / 3, hits))
}

/// Ranks `entries` for `query`, best first, at most `limit`. A match in the file name beats a
/// match spread over the path; shallower and shorter paths break ties. An empty query lists the
/// top of the tree (folders, then files) in order.
pub fn rank(entries: &[Entry], query: &str, limit: usize) -> Vec<Match> {
    let query: Vec<char> = query
        .chars()
        .filter(|c| !c.is_whitespace())
        .map(|c| if c == '\\' { '/' } else { c })
        .flat_map(char::to_lowercase)
        .collect();
    if query.is_empty() {
        let mut shallow: Vec<(usize, usize)> = entries.iter().enumerate().map(|(i, e)| (e.depth(), i)).collect();
        shallow.sort_by_key(|&(depth, i)| (depth, !entries[i].is_dir, i));
        return shallow
            .into_iter()
            .take(limit)
            .map(|(_, index)| Match { index, score: 0, hits: Vec::new() })
            .collect();
    }
    let has_slash = query.contains(&'/');
    let trimmed: Vec<char> = {
        let mut q = query.clone();
        while q.last() == Some(&'/') {
            q.pop();
        }
        q
    };
    let mut out: Vec<Match> = Vec::new();
    for (index, entry) in entries.iter().enumerate() {
        let name = entry.name();
        let name_offset = entry.rel.chars().count() - name.chars().count();
        let by_name = (!has_slash)
            .then(|| subsequence(&query, name))
            .flatten()
            .map(|(score, hits)| (score + 100, hits.into_iter().map(|h| h + name_offset).collect::<Vec<_>>()));
        let by_path = || {
            let q = if entry.is_dir && has_slash { &trimmed } else { &query };
            subsequence(q, &entry.rel)
        };
        let Some((score, hits)) = by_name.or_else(by_path) else { continue };
        let penalty = entry.depth() as i32 * 2 + entry.rel.len() as i32 / 12;
        out.push(Match {
            index,
            score: score - penalty,
            hits,
        });
    }
    out.sort_by(|a, b| {
        b.score
            .cmp(&a.score)
            .then(entries[a.index].rel.len().cmp(&entries[b.index].rel.len()))
            .then(a.index.cmp(&b.index))
    });
    out.truncate(limit);
    out
}

// ── mentions ──

/// A file or folder the draft mentions.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Mention {
    pub path: PathBuf,
    pub rel: String,
    pub is_dir: bool,
}

impl Mention {
    pub fn new(root: &Path, entry: &Entry) -> Self {
        let path = entry.rel.split('/').fold(root.to_path_buf(), |path, part| path.join(part));
        Self {
            path,
            rel: entry.rel.clone(),
            is_dir: entry.is_dir,
        }
    }

    /// What the draft shows: `@src/main.rs`, `@src/` for a folder.
    pub fn token(&self) -> String {
        if self.is_dir {
            format!("@{}/", self.rel)
        } else {
            format!("@{}", self.rel)
        }
    }

    fn uri(&self) -> Option<String> {
        let url = if self.is_dir {
            Url::from_directory_path(&self.path)
        } else {
            Url::from_file_path(&self.path)
        };
        url.ok().map(String::from)
    }

    /// The ACP content block for this mention. `embed` is the agent's
    /// `promptCapabilities.embeddedContext`; `budget` is the embedded text left for this prompt
    /// and shrinks by what this block embeds.
    pub fn block(&self, embed: bool, budget: &mut u64) -> Option<Value> {
        let uri = self.uri()?;
        let name = if self.is_dir { format!("{}/", self.rel) } else { self.rel.clone() };
        if !self.is_dir && embed && let Some(text) = read_text(&self.path, EMBED_LIMIT.min(*budget)) {
            *budget -= text.len() as u64;
            return Some(json!({
                "type": "resource",
                "resource": { "uri": uri, "mimeType": "text/plain", "text": text }
            }));
        }
        let mut link = json!({ "type": "resource_link", "uri": uri, "name": name });
        if self.is_dir {
            link["mimeType"] = json!("inode/directory");
        } else if let Ok(meta) = fs::metadata(&self.path) {
            link["size"] = json!(meta.len());
        }
        Some(link)
    }
}

/// The file as UTF-8 text when it is at most `limit` bytes and has no NUL bytes.
fn read_text(path: &Path, limit: u64) -> Option<String> {
    let file = File::open(path).ok()?;
    if !file.metadata().ok()?.is_file() {
        return None;
    }
    let mut bytes = Vec::new();
    file.take(limit + 1).read_to_end(&mut bytes).ok()?;
    if bytes.len() as u64 > limit {
        return None;
    }
    String::from_utf8(bytes).ok().filter(|text| !text.contains('\0'))
}

/// Byte ranges of each mention token in `text` that stands as its own word (start of text or
/// after whitespace; end of text, whitespace or closing punctuation after it).
pub fn ranges(text: &str, tokens: &[String]) -> Vec<Range<usize>> {
    let mut out: Vec<Range<usize>> = Vec::new();
    for token in tokens {
        if token.is_empty() {
            continue;
        }
        for (start, _) in text.match_indices(token.as_str()) {
            let end = start + token.len();
            let before_ok = text[..start].chars().next_back().is_none_or(char::is_whitespace);
            let after_ok = text[end..]
                .chars()
                .next()
                .is_none_or(|c| c.is_whitespace() || matches!(c, ',' | '.' | ';' | ':' | ')' | '!' | '?'));
            if before_ok && after_ok && !out.iter().any(|r| r.start < end && start < r.end) {
                out.push(start..end);
            }
        }
    }
    out.sort_by_key(|r| r.start);
    out
}

/// The mentions `text` still contains, in the order they appear, each once, at most
/// [`MAX_MENTIONS`].
pub fn referenced<'a>(text: &str, mentions: &'a [Mention]) -> Vec<&'a Mention> {
    let mut found: Vec<(usize, &Mention)> = mentions
        .iter()
        .filter_map(|m| ranges(text, &[m.token()]).first().map(|r| (r.start, m)))
        .collect();
    found.sort_by_key(|(start, _)| *start);
    let mut seen = BTreeSet::new();
    found
        .into_iter()
        .filter(|(_, m)| seen.insert(m.token()))
        .map(|(_, m)| m)
        .take(MAX_MENTIONS)
        .collect()
}

/// The content blocks for the mentions in `text`, ready to follow the prompt's text block.
pub fn blocks(text: &str, mentions: &[Mention], embed: bool) -> Vec<Value> {
    let mut budget = EMBED_BUDGET;
    referenced(text, mentions)
        .into_iter()
        .filter_map(|m| m.block(embed, &mut budget))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::process::Command;

    fn entries(paths: &[&str]) -> Vec<Entry> {
        let files: Vec<String> = paths.iter().map(|p| p.to_string()).collect();
        finish(Path::new("/w"), files, false, usize::MAX, false).entries
    }

    fn ranked<'a>(all: &'a [Entry], query: &str) -> Vec<&'a str> {
        rank(all, query, 10).into_iter().map(|m| all[m.index].rel.as_str()).collect()
    }

    fn temp(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("pad-mention-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn touch(root: &Path, rel: &str, body: &str) {
        let path = root.join(rel);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, body).unwrap();
    }

    #[test]
    fn folders_come_from_file_paths() {
        let all = entries(&["src/shell.rs", "src/ui/row.rs", "README.md"]);
        let listed: Vec<(&str, bool)> = all.iter().map(|e| (e.rel.as_str(), e.is_dir)).collect();
        assert_eq!(
            listed,
            [("src", true), ("src/ui", true), ("README.md", false), ("src/shell.rs", false), ("src/ui/row.rs", false)]
        );
        assert_eq!(all[4].name(), "row.rs");
        assert_eq!(all[4].parent(), "src/ui/");
    }

    #[test]
    fn name_matches_beat_path_matches() {
        let all = entries(&["src/shell.rs", "docs/shell-notes/plan.md", "assets/brand/shield.svg", "src/sh/x.rs"]);
        assert_eq!(ranked(&all, "shell")[0], "src/shell.rs");
        // Subsequence across the name.
        assert_eq!(ranked(&all, "shd")[0], "assets/brand/shield.svg");
        // A slash searches the path.
        assert_eq!(ranked(&all, "docs/pl"), ["docs/shell-notes/plan.md"]);
        assert!(ranked(&all, "zzz").is_empty());
    }

    #[test]
    fn prefix_and_shallow_paths_win_ties() {
        let all = entries(&["a/b/c/main.rs", "src/main.rs", "src/domain.rs"]);
        assert_eq!(ranked(&all, "main"), ["src/main.rs", "a/b/c/main.rs", "src/domain.rs"]);
        assert_eq!(ranked(&all, "MAIN")[0], "src/main.rs");
    }

    #[test]
    fn hits_point_into_the_full_path() {
        let all = entries(&["src/shell.rs"]);
        let m = &rank(&all, "she", 5)[0];
        let shell = all.iter().position(|e| e.rel == "src/shell.rs").unwrap();
        assert_eq!(m.index, shell);
        assert_eq!(m.hits, [4, 5, 6]);
    }

    #[test]
    fn empty_query_lists_the_top_of_the_tree() {
        let all = entries(&["src/a.rs", "Cargo.toml", "docs/x/y.md"]);
        assert_eq!(ranked(&all, ""), ["docs", "src", "Cargo.toml", "docs/x", "src/a.rs", "docs/x/y.md"]);
    }

    #[test]
    fn folders_match_with_a_trailing_slash() {
        let all = entries(&["src/ui/row.rs", "src/main.rs"]);
        assert_eq!(ranked(&all, "src/ui/")[0], "src/ui");
    }

    #[test]
    fn globs_follow_gitignore() {
        assert!(glob("*.log", "build.log"));
        assert!(!glob("*.log", "logs/build.txt"));
        assert!(!glob("a/*.rs", "a/b/c.rs"));
        assert!(glob("a/**/c.rs", "a/b/x/c.rs"));
        assert!(glob("a/**/c.rs", "a/c.rs"));
        assert!(glob("**/gen", "x/y/gen"));
        assert!(glob("fo?", "foo"));
    }

    #[test]
    fn plain_walk_honours_gitignore_and_caps() {
        let root = temp("plain");
        touch(&root, ".gitignore", "*.log\n/build/\n!keep.log\n# comment\n");
        touch(&root, "src/main.rs", "fn main() {}");
        touch(&root, "src/.gitignore", "gen/\n");
        touch(&root, "src/gen/out.rs", "");
        touch(&root, "app.log", "");
        touch(&root, "keep.log", "");
        touch(&root, "build/x.o", "");
        touch(&root, "docs/build/page.md", "");
        touch(&root, "node_modules/pkg/index.js", "");
        let index = plain_walk(&root, MAX_ENTRIES);
        let files: Vec<&str> = index.entries.iter().filter(|e| !e.is_dir).map(|e| e.rel.as_str()).collect();
        assert_eq!(files, [".gitignore", "docs/build/page.md", "keep.log", "src/.gitignore", "src/main.rs"]);
        assert!(!index.truncated);
        let capped = plain_walk(&root, 2);
        assert!(capped.truncated);
        assert_eq!(capped.entries.iter().filter(|e| !e.is_dir).count(), 2);
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn git_walk_uses_the_repositorys_ignores() {
        let root = temp("git");
        let git_ok = Command::new("git").arg("init").arg("-q").current_dir(&root).status().is_ok_and(|s| s.success());
        if !git_ok {
            eprintln!("git unavailable; skipping");
            return;
        }
        touch(&root, ".gitignore", "secret/\n");
        touch(&root, "src/lib.rs", "");
        touch(&root, "secret/key.txt", "");
        let index = walk(&root, MAX_ENTRIES);
        assert!(index.git);
        let rels: Vec<&str> = index.entries.iter().map(|e| e.rel.as_str()).collect();
        assert_eq!(rels, ["src", ".gitignore", "src/lib.rs"]);
        let capped = walk(&root, 1);
        assert!(capped.truncated);
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn tokens_and_ranges() {
        let file = Mention { path: "/w/src/main.rs".into(), rel: "src/main.rs".into(), is_dir: false };
        let dir = Mention { path: "/w/src".into(), rel: "src".into(), is_dir: true };
        assert_eq!(file.token(), "@src/main.rs");
        assert_eq!(dir.token(), "@src/");
        let tokens = [file.token(), dir.token()];
        let text = "see @src/main.rs, and @src/ but not x@src/main.rs or @src/main.rsx";
        assert_eq!(ranges(text, &tokens), [4..16, 22..27]);
    }

    #[test]
    fn referenced_mentions_keep_text_order_and_drop_deleted_ones() {
        let a = Mention { path: "/w/a.rs".into(), rel: "a.rs".into(), is_dir: false };
        let b = Mention { path: "/w/b.rs".into(), rel: "b.rs".into(), is_dir: false };
        let c = Mention { path: "/w/c.rs".into(), rel: "c.rs".into(), is_dir: false };
        let all = [a.clone(), b.clone(), c, a.clone()];
        let found: Vec<&str> = referenced("@b.rs then @a.rs and @a.rs", &all).iter().map(|m| m.rel.as_str()).collect();
        assert_eq!(found, ["b.rs", "a.rs"]);
    }

    #[test]
    fn blocks_follow_the_acp_content_model() {
        let root = temp("blocks");
        touch(&root, "notes.md", "hello");
        touch(&root, "bin.dat", "a\0b");
        let index = finish(&root, vec!["notes.md".into(), "bin.dat".into()], false, MAX_ENTRIES, false);
        let mention = |rel: &str| Mention::new(&root, index.entries.iter().find(|e| e.rel == rel).unwrap());
        let notes = mention("notes.md");
        let bin = mention("bin.dat");
        let folder = Mention { path: root.clone(), rel: "docs".into(), is_dir: true };
        let notes_uri = Url::from_file_path(root.join("notes.md")).unwrap().to_string();

        let mut budget = EMBED_BUDGET;
        let embedded = notes.block(true, &mut budget).unwrap();
        assert_eq!(
            embedded,
            json!({"type":"resource","resource":{"uri":notes_uri,"mimeType":"text/plain","text":"hello"}})
        );
        assert_eq!(budget, EMBED_BUDGET - 5);

        // No embeddedContext capability: a link with the spec's required uri and name.
        let linked = notes.block(false, &mut budget).unwrap();
        assert_eq!(linked, json!({"type":"resource_link","uri":notes_uri,"name":"notes.md","size":5}));

        // Binary files and folders are always links.
        assert_eq!(bin.block(true, &mut budget).unwrap()["type"], "resource_link");
        let dir = folder.block(true, &mut budget).unwrap();
        assert_eq!(dir["type"], "resource_link");
        assert_eq!(dir["name"], "docs/");
        assert_eq!(dir["mimeType"], "inode/directory");
        assert!(dir["uri"].as_str().unwrap().ends_with('/'));

        // An exhausted budget turns text into links too.
        let mut empty = 0;
        assert_eq!(notes.block(true, &mut empty).unwrap()["type"], "resource_link");

        let sent = blocks("look at @notes.md", &[notes, bin], true);
        assert_eq!(sent.len(), 1);
        assert_eq!(sent[0]["type"], "resource");
        fs::remove_dir_all(root).unwrap();
    }
}
