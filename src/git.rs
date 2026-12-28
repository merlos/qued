//! Local, user-driven source control. No shell interpolation or agent capabilities.
use crate::{
    app::{App, Focus, Level},
    document::{Document, next, previous},
};
use anyhow::{Context, Result, bail};
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers, MouseButton, MouseEvent, MouseEventKind};
use ratatui::layout::Rect;
use std::{
    collections::BTreeSet,
    ffi::OsString,
    io::Read,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::mpsc::{self, Receiver},
    time::{Duration, Instant},
};

pub const KEYS: &[(&str, &str, &str)] = &[
    (
        "Show Git",
        "Ctrl+Shift+G",
        "Reveal Git and focus changed files.",
    ),
    (
        "Sidebar focus area",
        "F6",
        "Cycle tabs, list, commit composer and bottom controls.",
    ),
    (
        "Sidebar tabs / controls",
        "Left / Right",
        "Select a tab or bottom control when focused.",
    ),
    (
        "Navigate changes",
        "Up / Down / Home / End / PageUp / PageDown",
        "Move through sections and files.",
    ),
    (
        "Expand / collapse",
        "Right / Left",
        "Expand or collapse a change section.",
    ),
    (
        "Range selection",
        "Shift+Up / Shift+Down",
        "Select files within the current section.",
    ),
    ("Toggle selection", "Ctrl+Space", "Toggle the current file."),
    (
        "Stage / unstage",
        "Space",
        "Act on selected files in the current section; section headers toggle expansion.",
    ),
    (
        "Open diff",
        "Enter",
        "Open/refresh a read-only filename (diff) tab; retain other tabs. Enter on a header toggles expansion.",
    ),
    (
        "Commit",
        "Ctrl+Enter",
        "Commit staged changes from the composer; with none staged, ask to save repository buffers, stage all and commit. Cancel is the default.",
    ),
    (
        "Message newline",
        "Enter",
        "Insert a newline in the commit message.",
    ),
    (
        "Message editing",
        "Arrows / Home / End / Shift+arrows / Ctrl+A/C/X/V/Z/Y",
        "Edit Unicode text with visual-row navigation, selection, clipboard and undo/redo. Soft-wrap and grow the box, then scroll.",
    ),
    (
        "Refresh status",
        "F5",
        "Refresh local status without fetching, pulling or pushing.",
    ),
    (
        "Actions",
        "Shift+F10 / right-click",
        "Open file, section or repository actions.",
    ),
    (
        "Clear / leave",
        "Escape",
        "Close menu/diff, clear selection, or return to editor; retain message draft.",
    ),
    (
        "Diff view",
        "v / clickable ▤ label / Shift+F10 (diff focus)",
        "Cycle Auto, Inline and Side-by-side; the view menu also offers Raw. Auto uses side-by-side at 120 diff columns.",
    ),
    (
        "Diff changes",
        "n / p (diff focus)",
        "Jump to next/previous change in complete-file inline/side-by-side views.",
    ),
    (
        "Diff scrolling",
        "Arrows / PageUp / PageDown / Home / End / wheel",
        "Scroll the complete read-only versions with source-preserving wrapping.",
    ),
];

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub enum SidebarTab {
    #[default]
    Files,
    Git,
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub enum Area {
    Tabs,
    #[default]
    List,
    Composer,
    Controls,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Change {
    pub path: PathBuf,
    pub original: Option<PathBuf>,
    pub index: char,
    pub worktree: char,
    pub conflict: bool,
}

impl Change {
    pub fn staged(&self) -> bool {
        !self.conflict && !matches!(self.index, ' ' | '?')
    }
    pub fn unstaged(&self) -> bool {
        self.conflict || !matches!(self.worktree, ' ')
    }
}

#[derive(Clone, Debug)]
pub struct Snapshot {
    pub root: PathBuf,
    pub branch: String,
    pub upstream: Option<String>,
    pub ahead: usize,
    pub behind: usize,
    pub changes: Vec<Change>,
    pub branches: Vec<String>,
    pub remotes: Vec<String>,
    pub operation: Option<&'static str>,
    pub unborn: bool,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Row {
    Header(bool),
    File(usize, bool),
}

pub use crate::git_diff::Diff;

#[derive(Clone)]
pub enum Operation {
    Refresh,
    Stage(Vec<PathBuf>),
    Unstage(Vec<PathBuf>),
    Diff(PathBuf, bool),
    Commit(String),
    StageAndCommit(PathBuf, String),
    Switch(String),
    Create(String),
    Fetch,
    Pull,
    Push,
    Publish(String),
    Sync,
}

impl Operation {
    pub fn label(&self) -> &'static str {
        match self {
            Self::Refresh => "Refreshing status",
            Self::Stage(_) => "Staging",
            Self::Unstage(_) => "Unstaging",
            Self::Diff(..) => "Loading diff",
            Self::Commit(_) => "Committing",
            Self::StageAndCommit(..) => "Staging all and committing",
            Self::Switch(_) | Self::Create(_) => "Switching branch",
            Self::Fetch => "Fetching",
            Self::Pull => "Pulling",
            Self::Push | Self::Publish(_) => "Pushing",
            Self::Sync => "Syncing: fetch → pull → push",
        }
    }
    pub fn changes_worktree(&self) -> bool {
        matches!(
            self,
            Self::Switch(_)
                | Self::Create(_)
                | Self::Pull
                | Self::Sync
                | Self::Commit(_)
                | Self::StageAndCommit(..)
        )
    }
    pub fn mutates(&self) -> bool {
        !matches!(self, Self::Refresh | Self::Diff(..))
    }
}

pub struct Outcome {
    operation: Operation,
    result: Result<Option<Diff>>,
    snapshot: Result<Snapshot>,
    files: Vec<(uuid::Uuid, u64, Result<Document>)>,
}

#[derive(Clone)]
pub enum MenuAction {
    Stage,
    Unstage,
    StageAll,
    UnstageAll,
    Open,
    Commit,
    Fetch,
    Pull,
    Push,
    Sync,
    Branches,
    Create,
    Switch(String),
    Publish(String),
    PublishMenu,
    DiffView(crate::git_diff::View),
    SaveStageCommit(PathBuf, String),
    Cancel,
}

pub struct Menu {
    pub title: String,
    pub items: Vec<(String, MenuAction)>,
    pub selected: usize,
    pub scroll: usize,
    pub query: String,
    pub searchable: bool,
    pub area: Rect,
}

impl Menu {
    pub fn filtered(&self) -> Vec<(String, MenuAction)> {
        self.items
            .iter()
            .filter(|(label, _)| label.to_lowercase().contains(&self.query.to_lowercase()))
            .cloned()
            .collect()
    }
}

pub struct BranchPrompt {
    pub input: String,
    pub cursor: usize,
    pub area: Rect,
}

pub struct State {
    pub tab: SidebarTab,
    pub area: Area,
    pub snapshot: Option<Snapshot>,
    pub error: Option<String>,
    pub job: Option<Receiver<Outcome>>,
    pub running: Option<Operation>,
    pub queued: Option<Operation>,
    pub refresh_pending: bool,
    pub last_refresh: Instant,
    pub selected: usize,
    pub scroll: usize,
    pub anchor: Option<usize>,
    pub marked: BTreeSet<PathBuf>,
    pub staged_open: bool,
    pub changes_open: bool,
    pub message: Document,
    pub control: usize,
    pub diff: Option<Diff>,
    pub diff_view: crate::git_diff::View,
    pub diff_view_area: Rect,
    pub menu: Option<Menu>,
    pub branch_prompt: Option<BranchPrompt>,
    pub tab_areas: [Rect; 2],
    pub row_areas: Vec<(Rect, usize, Rect)>,
    pub composer_area: Rect,
    pub composer_scroll: usize,
    pub commit_area: Rect,
    pub control_areas: Vec<Rect>,
    pub hovered_control: Option<usize>,
    pub follow_selection: bool,
}

impl Default for State {
    fn default() -> Self {
        Self {
            tab: SidebarTab::Files,
            area: Area::List,
            snapshot: None,
            error: None,
            job: None,
            running: None,
            queued: None,
            refresh_pending: false,
            last_refresh: Instant::now(),
            selected: 0,
            scroll: 0,
            anchor: None,
            marked: BTreeSet::new(),
            staged_open: true,
            changes_open: true,
            message: Document::default(),
            control: 0,
            diff: None,
            diff_view: crate::git_diff::View::Auto,
            diff_view_area: Rect::default(),
            menu: None,
            branch_prompt: None,
            tab_areas: [Rect::default(); 2],
            row_areas: Vec::new(),
            composer_area: Rect::default(),
            composer_scroll: 0,
            commit_area: Rect::default(),
            control_areas: Vec::new(),
            hovered_control: None,
            follow_selection: true,
        }
    }
}

impl State {
    pub fn rows(&self) -> Vec<Row> {
        let mut rows = Vec::new();
        for staged in [true, false] {
            rows.push(Row::Header(staged));
            if if staged {
                self.staged_open
            } else {
                self.changes_open
            } && let Some(snapshot) = &self.snapshot
            {
                rows.extend(
                    snapshot
                        .changes
                        .iter()
                        .enumerate()
                        .filter(|(_, change)| {
                            if staged {
                                change.staged()
                            } else {
                                change.unstaged()
                            }
                        })
                        .map(|(index, _)| Row::File(index, staged)),
                );
            }
        }
        rows
    }

    pub fn clear_hitboxes(&mut self) {
        self.tab_areas = [Rect::default(); 2];
        self.row_areas.clear();
        self.composer_area = Rect::default();
        self.commit_area = Rect::default();
        self.control_areas.clear();
        self.diff_view_area = Rect::default();
        if let Some(menu) = &mut self.menu {
            menu.area = Rect::default();
        }
    }
}

// Git -z paths must never be trimmed or used as shell strings.
#[cfg(unix)]
fn path_from_bytes(bytes: &[u8]) -> PathBuf {
    use std::os::unix::ffi::OsStringExt;
    PathBuf::from(OsString::from_vec(bytes.to_vec()))
}
#[cfg(not(unix))]
fn path_from_bytes(bytes: &[u8]) -> PathBuf {
    PathBuf::from(String::from_utf8_lossy(bytes).into_owned())
}

pub fn parse_status(bytes: &[u8]) -> Result<Vec<Change>> {
    let mut fields = bytes.split(|b| *b == 0).peekable();
    let mut changes = Vec::new();
    while let Some(field) = fields.next() {
        if field.is_empty() {
            continue;
        }
        if field.len() < 4 || field[2] != b' ' {
            bail!("Invalid Git status record");
        }
        let index = field[0] as char;
        let worktree = field[1] as char;
        let path = path_from_bytes(&field[3..]);
        validate_path(&path)?;
        let original = if matches!(index, 'R' | 'C') || matches!(worktree, 'R' | 'C') {
            let original = path_from_bytes(fields.next().context("Missing rename source")?);
            validate_path(&original)?;
            Some(original)
        } else {
            None
        };
        let conflict = matches!(
            (index, worktree),
            ('D', 'D')
                | ('A', 'U')
                | ('U', 'D')
                | ('U', 'A')
                | ('D', 'U')
                | ('A', 'A')
                | ('U', 'U')
        );
        changes.push(Change {
            path,
            original,
            index,
            worktree,
            conflict,
        });
    }
    Ok(changes)
}

fn validate_path(path: &Path) -> Result<()> {
    if path.as_os_str().is_empty()
        || path.is_absolute()
        || path.components().any(|part| {
            !matches!(
                part,
                std::path::Component::Normal(_) | std::path::Component::CurDir
            )
        })
    {
        bail!("Git returned an unsafe path");
    }
    Ok(())
}

const OUTPUT_LIMIT: usize = 4 * 1024 * 1024;

fn read_bounded(mut reader: impl Read) -> std::io::Result<Vec<u8>> {
    let mut output = Vec::new();
    let mut buffer = [0; 8192];
    loop {
        let size = reader.read(&mut buffer)?;
        if size == 0 {
            break;
        }
        if output.len() <= OUTPUT_LIMIT {
            let remaining = (OUTPUT_LIMIT + 1).saturating_sub(output.len());
            output.extend_from_slice(&buffer[..size.min(remaining)]);
        }
    }
    Ok(output)
}

fn command(root: &Path, args: &[OsString]) -> Result<Vec<u8>> {
    command_with_timeout(root, args, Duration::from_secs(120))
}

fn command_with_timeout(root: &Path, args: &[OsString], timeout: Duration) -> Result<Vec<u8>> {
    let mut builder = Command::new("git");
    builder
        .arg("--no-pager")
        .arg("--no-optional-locks")
        .arg("-C")
        .arg(root)
        .args(args)
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("GCM_INTERACTIVE", "never")
        .env("GIT_LITERAL_PATHSPECS", "1")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        builder.process_group(0);
    }
    let mut child = builder
        .spawn()
        .context("Git is unavailable; install git and retry")?;
    let stdout = child.stdout.take().context("Cannot capture Git output")?;
    let stderr = child.stderr.take().context("Cannot capture Git errors")?;
    let (out_sender, out_receiver) = mpsc::channel();
    let (err_sender, err_receiver) = mpsc::channel();
    std::thread::spawn(move || {
        let _ = out_sender.send(read_bounded(stdout));
    });
    std::thread::spawn(move || {
        let _ = err_sender.send(read_bounded(stderr));
    });
    let start = Instant::now();
    let status = loop {
        if let Some(status) = child.try_wait()? {
            break status;
        }
        if start.elapsed() > timeout {
            stop_process(&mut child);
            bail!("Git operation timed out; check repository state before retrying");
        }
        std::thread::sleep(Duration::from_millis(20));
    };
    let deadline = timeout;
    let stdout = match out_receiver.recv_timeout(deadline.saturating_sub(start.elapsed())) {
        Ok(output) => output?,
        Err(_) => {
            stop_process(&mut child);
            bail!("Git output timed out; inspect repository state");
        }
    };
    let stderr = match err_receiver.recv_timeout(deadline.saturating_sub(start.elapsed())) {
        Ok(output) => output?,
        Err(_) => {
            stop_process(&mut child);
            bail!("Git output timed out; inspect repository state");
        }
    };
    if stdout.len() > OUTPUT_LIMIT {
        bail!("Git output exceeds the 4 MiB limit");
    }
    if !status.success() {
        // Do not expose remote URLs, credentials, hook output, or document text.
        let error = String::from_utf8_lossy(&stderr).to_lowercase();
        let hint = if error.contains("not a git repository") {
            "Not inside a Git repository"
        } else if error.contains("dubious ownership") {
            "Git rejected repository ownership; review its safe.directory configuration outside Qued"
        } else if error.contains("authentication")
            || error.contains("permission denied")
            || error.contains("could not read username")
        {
            "Git authentication failed; configure Git/SSH credentials outside Qued"
        } else if error.contains("would be overwritten") || error.contains("local changes") {
            "Git refused to overwrite local changes; commit or handle them before switching/pulling"
        } else if error.contains("fast-forward") || error.contains("diverg") {
            "Branches diverged; resolve with an explicit merge/rebase outside Qued (no changes discarded)"
        } else if error.contains("index.lock") {
            "Git index is locked; wait for the other Git operation"
        } else if error.contains("identity unknown")
            || error.contains("unable to auto-detect email")
        {
            "Configure Git user.name and user.email before committing"
        } else if error.contains("signing failed") || error.contains("gpg failed") {
            "Commit signing failed; check your Git signing configuration"
        } else {
            "Git operation failed; inspect Git authentication, hooks and repository state outside Qued"
        };
        bail!("{hint}");
    }
    Ok(stdout)
}

fn stop_process(child: &mut std::process::Child) {
    #[cfg(unix)]
    {
        // Every Git command starts its own process group. Terminate hooks/credential
        // helpers as well as Git so timed-out children cannot change files later.
        // SAFETY: the negative, positive child PID identifies only that new group.
        if let Ok(pid) = i32::try_from(child.id()) {
            unsafe {
                libc::kill(-pid, libc::SIGKILL);
            }
        }
    }
    #[cfg(windows)]
    {
        let _ = Command::new("taskkill")
            .args(["/PID", &child.id().to_string(), "/T", "/F"])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
    }
    let _ = child.kill();
    let _ = child.wait();
}

fn run(root: &Path, args: &[&str]) -> Result<Vec<u8>> {
    command(root, &args.iter().map(OsString::from).collect::<Vec<_>>())
}

fn text(root: &Path, args: &[&str]) -> Result<String> {
    Ok(String::from_utf8(run(root, args)?)
        .context("Git returned non-UTF-8 metadata")?
        .trim_end_matches(['\r', '\n'])
        .to_owned())
}

pub fn snapshot(launch: &Path) -> Result<Snapshot> {
    let root_bytes = run(launch, &["rev-parse", "--show-toplevel"])?;
    // Git for Windows reports long-name, forward-slash paths, while Document
    // uses canonical paths (including verbatim prefixes and expanded 8.3 names).
    // Use the same root identity for buffer guards, diffs and post-switch reloads.
    let root = path_from_bytes(root_bytes.strip_suffix(b"\n").unwrap_or(&root_bytes))
        .canonicalize()
        .context("Cannot resolve Git repository root")?;
    let changes = parse_status(&run(
        &root,
        &["status", "--porcelain=v1", "-z", "--untracked-files=all"],
    )?)?;
    let branch = text(&root, &["symbolic-ref", "--quiet", "--short", "HEAD"])
        .unwrap_or_else(|_| "Detached HEAD".into());
    let unborn = run(&root, &["rev-parse", "--verify", "HEAD"]).is_err();
    let upstream = text(
        &root,
        &[
            "rev-parse",
            "--abbrev-ref",
            "--symbolic-full-name",
            "@{upstream}",
        ],
    )
    .ok();
    let (ahead, behind) = if upstream.is_some() {
        let counts = text(
            &root,
            &["rev-list", "--left-right", "--count", "HEAD...@{upstream}"],
        )?;
        let mut counts = counts.split_whitespace();
        (
            counts.next().and_then(|n| n.parse().ok()).unwrap_or(0),
            counts.next().and_then(|n| n.parse().ok()).unwrap_or(0),
        )
    } else {
        (0, 0)
    };
    let branches = text(
        &root,
        &["for-each-ref", "--format=%(refname:short)", "refs/heads/"],
    )?
    .lines()
    .map(str::to_owned)
    .collect();
    let remotes = text(&root, &["remote"])?
        .lines()
        .map(str::to_owned)
        .collect();
    let git_dir_bytes = run(&root, &["rev-parse", "--absolute-git-dir"])?;
    let git_dir = path_from_bytes(git_dir_bytes.strip_suffix(b"\n").unwrap_or(&git_dir_bytes));
    let operation = if git_dir.join("MERGE_HEAD").exists() {
        Some("Merge in progress")
    } else if git_dir.join("rebase-merge").exists() || git_dir.join("rebase-apply").exists() {
        Some("Rebase in progress")
    } else if git_dir.join("CHERRY_PICK_HEAD").exists() {
        Some("Cherry-pick in progress")
    } else if git_dir.join("REVERT_HEAD").exists() {
        Some("Revert in progress")
    } else {
        None
    };
    Ok(Snapshot {
        root,
        branch,
        upstream,
        ahead,
        behind,
        changes,
        branches,
        remotes,
        operation,
        unborn,
    })
}

fn paths_command(root: &Path, prefix: &[&str], paths: &[PathBuf]) -> Result<()> {
    if paths.is_empty() {
        bail!("No files selected");
    }
    let mut args = prefix.iter().map(OsString::from).collect::<Vec<_>>();
    args.push("--".into());
    for path in paths {
        validate_path(path)?;
        args.push(path.as_os_str().to_owned());
    }
    command(root, &args)?;
    Ok(())
}

fn push_current(current: &Snapshot) -> Result<()> {
    if current.upstream.is_none() || current.branch == "Detached HEAD" {
        bail!("No upstream; publish a local branch first");
    }
    let remote = text(
        &current.root,
        &[
            "config",
            "--get",
            &format!("branch.{}.remote", current.branch),
        ],
    )?;
    let target = text(
        &current.root,
        &[
            "config",
            "--get",
            &format!("branch.{}.merge", current.branch),
        ],
    )?;
    if !target.starts_with("refs/heads/") || !(remote == "." || current.remotes.contains(&remote)) {
        bail!("Invalid upstream configuration; inspect Git branch tracking outside Qued");
    }
    run(&current.root, &["check-ref-format", &target])?;
    let refspec = format!("HEAD:{target}");
    // An explicit non-forced refspec overrides matching/+refspec/mirror defaults.
    run(
        &current.root,
        &[
            "push",
            "--no-force",
            "--no-mirror",
            "--no-follow-tags",
            "--",
            &remote,
            &refspec,
        ],
    )?;
    Ok(())
}

enum Version {
    Text(String),
    Summary(String),
}

fn decode_version(bytes: Vec<u8>) -> Version {
    match String::from_utf8(bytes) {
        Ok(text) if !text.contains('\0') => Version::Text(text),
        _ => Version::Summary("Binary or non-UTF-8 file; no text preview.".into()),
    }
}

fn blob_version(root: &Path, oid: &str) -> Result<Version> {
    if text(root, &["cat-file", "-t", oid])? != "blob" {
        return Ok(Version::Summary(
            "Submodule or non-file object; inspect externally.".into(),
        ));
    }
    let size: usize = text(root, &["cat-file", "-s", oid])?.parse()?;
    if size > crate::git_diff::MAX_DETAIL_BYTES {
        return Ok(Version::Summary(
            "File is too large for a complete diff (1 MiB combined limit).".into(),
        ));
    }
    Ok(decode_version(run(root, &["cat-file", "blob", oid])?))
}

fn head_version(root: &Path, path: &Path, absent: bool) -> Result<Version> {
    if absent {
        return Ok(Version::Text(String::new()));
    }
    let head = text(root, &["rev-parse", "--verify", "HEAD"])?;
    let output = command(
        root,
        &[
            "ls-tree".into(),
            "-z".into(),
            head.into(),
            "--".into(),
            path.as_os_str().to_owned(),
        ],
    )?;
    let metadata = output
        .split(|byte| *byte == b'\t')
        .next()
        .context("Missing HEAD file metadata")?;
    let fields = std::str::from_utf8(metadata)?
        .split_whitespace()
        .collect::<Vec<_>>();
    if fields.len() != 3 {
        bail!("HEAD file changed or is unavailable; refresh and retry");
    }
    if fields[0] == "120000" {
        return Ok(Version::Summary(
            "Symbolic link changed; inspect link metadata externally.".into(),
        ));
    }
    blob_version(root, fields[2])
}

fn index_version(root: &Path, path: &Path, absent: bool) -> Result<Version> {
    if absent {
        return Ok(Version::Text(String::new()));
    }
    let output = command(
        root,
        &[
            "ls-files".into(),
            "--stage".into(),
            "-z".into(),
            "--".into(),
            path.as_os_str().to_owned(),
        ],
    )?;
    for record in output.split(|byte| *byte == 0).filter(|r| !r.is_empty()) {
        let metadata = record
            .split(|byte| *byte == b'\t')
            .next()
            .context("Invalid index record")?;
        let fields = std::str::from_utf8(metadata)?
            .split_whitespace()
            .collect::<Vec<_>>();
        if fields.len() != 3 {
            bail!("Invalid index record");
        }
        if fields[2] != "0" {
            continue;
        }
        if fields[0] == "120000" {
            return Ok(Version::Summary(
                "Symbolic link changed; inspect link metadata externally.".into(),
            ));
        }
        return blob_version(root, fields[1]);
    }
    bail!("Index changed while opening the diff; refresh and retry")
}

fn disk_version(root: &Path, path: &Path, deleted: bool) -> Result<Version> {
    if deleted {
        return Ok(Version::Text(String::new()));
    }
    let path = root.join(path);
    let metadata = std::fs::symlink_metadata(&path)?;
    if !metadata.is_file() {
        return Ok(Version::Summary(
            "Symbolic link or non-regular file; inspect externally.".into(),
        ));
    }
    if metadata.len() > crate::git_diff::MAX_DETAIL_BYTES as u64 {
        return Ok(Version::Summary(
            "File is too large for a complete diff (1 MiB combined limit).".into(),
        ));
    }
    let mut options = std::fs::OpenOptions::new();
    options.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.custom_flags(libc::O_NOFOLLOW);
    }
    let mut bytes = Vec::new();
    options
        .open(path)?
        .take(crate::git_diff::MAX_DETAIL_BYTES as u64 + 1)
        .read_to_end(&mut bytes)?;
    if bytes.len() > crate::git_diff::MAX_DETAIL_BYTES {
        return Ok(Version::Summary(
            "File grew beyond the complete diff size limit; refresh or inspect externally.".into(),
        ));
    }
    Ok(decode_version(bytes))
}

fn load_diff(current: &Snapshot, path: &Path, staged: bool) -> Result<Diff> {
    validate_path(path)?;
    let change = current
        .changes
        .iter()
        .find(|c| c.path == path && if staged { c.staged() } else { c.unstaged() })
        .context("File status changed; refresh and retry")?;
    let title = format!(
        "{} · {} (read-only)",
        path.display(),
        if staged {
            "Staged · will be committed"
        } else if change.conflict {
            "Conflicts · Before is HEAD"
        } else {
            "Unstaged · not yet staged"
        }
    );
    let old = if staged || change.conflict {
        head_version(
            &current.root,
            if staged {
                change.original.as_deref().unwrap_or(path)
            } else {
                path
            },
            current.unborn || change.index == 'A',
        )?
    } else {
        index_version(&current.root, path, change.index == '?')?
    };
    let new = if staged {
        index_version(&current.root, path, change.index == 'D')?
    } else {
        disk_version(&current.root, path, change.worktree == 'D')?
    };
    let absolute = current.root.join(path);
    Ok(match (old, new) {
        (Version::Text(old), Version::Text(new)) => Diff::between(title, absolute, &old, &new),
        (Version::Summary(message), _) | (_, Version::Summary(message)) => {
            Diff::summary(title, absolute, message)
        }
    })
}

fn execute(launch: &Path, operation: &Operation) -> Result<Option<Diff>> {
    let current = snapshot(launch)?;
    let root = &current.root;
    match operation {
        Operation::Refresh => {}
        Operation::Stage(paths) => paths_command(root, &["add", "-A"], paths)?,
        Operation::Unstage(paths) => {
            if current.unborn {
                // Force only removal from the unborn index, never the working tree.
                // This also unstages newly added files edited again after staging.
                paths_command(root, &["rm", "--cached", "-r", "-f"], paths)?;
            } else {
                paths_command(root, &["restore", "--staged"], paths)?;
            }
        }
        Operation::Diff(path, staged) => {
            return Ok(Some(load_diff(&current, path, *staged)?));
        }
        Operation::Commit(message) => {
            if message.trim().is_empty() {
                bail!("Enter a commit message");
            }
            if current.changes.iter().any(|c| c.conflict) {
                bail!("Resolve conflicts before committing");
            }
            if !current.changes.iter().any(Change::staged) {
                bail!("No staged changes to commit");
            }
            command(root, &["commit".into(), "-m".into(), message.into()])?;
        }
        Operation::StageAndCommit(expected_root, message) => {
            if root != expected_root {
                bail!("Repository changed; retry the commit");
            }
            if current.changes.iter().any(|c| c.conflict) {
                bail!("Resolve conflicts before staging and committing");
            }
            if current.changes.iter().any(Change::staged) {
                bail!("Staged changes appeared since confirmation; review them and retry");
            }
            let paths: Vec<PathBuf> = current
                .changes
                .iter()
                .flat_map(|change| {
                    std::iter::once(change.path.clone()).chain(change.original.clone())
                })
                .collect();
            if paths.is_empty() {
                bail!("No changes to stage and commit");
            }
            paths_command(root, &["add", "-A"], &paths)?;
            // Recheck staging/conflicts before committing. On failure, retain the
            // message and staged files; never roll back users' saves or index.
            execute(root, &Operation::Commit(message.clone()))?;
        }
        Operation::Switch(branch) => {
            run(root, &["switch", "--", branch])?;
        }
        Operation::Create(branch) => {
            if branch.starts_with('-') {
                bail!("Invalid branch name");
            }
            run(root, &["check-ref-format", "--branch", branch])?;
            run(root, &["switch", "-c", branch])?;
        }
        Operation::Fetch => {
            run(root, &["fetch"])?;
        }
        Operation::Pull => {
            if current.upstream.is_none() {
                bail!("No upstream; publish this branch first");
            }
            run(
                root,
                &[
                    "-c",
                    "pull.rebase=false",
                    "pull",
                    "--ff-only",
                    "--no-autostash",
                ],
            )?;
        }
        Operation::Push => {
            push_current(&current)?;
        }
        Operation::Publish(remote) => {
            if !current.remotes.contains(remote)
                || current.branch == "Detached HEAD"
                || current.unborn
            {
                bail!("Choose an existing remote and a branch with a commit");
            }
            let refspec = format!("HEAD:refs/heads/{}", current.branch);
            run(
                root,
                &[
                    "push",
                    "--no-force",
                    "--no-mirror",
                    "--no-follow-tags",
                    "--set-upstream",
                    "--",
                    remote,
                    &refspec,
                ],
            )?;
        }
        Operation::Sync => {
            if current.upstream.is_none() {
                bail!("No upstream; publish this branch first");
            }
            run(root, &["fetch"])?;
            run(
                root,
                &[
                    "-c",
                    "pull.rebase=false",
                    "pull",
                    "--ff-only",
                    "--no-autostash",
                ],
            )?;
            push_current(&current)?;
        }
    }
    Ok(None)
}

impl App {
    pub fn show_git(&mut self) {
        self.sidebar_visible = true;
        self.focus = Focus::Files;
        self.git.tab = SidebarTab::Git;
        self.git.area = Area::List;
        self.refresh_git_status();
        self.save_ui_state();
    }

    pub fn start_git(&mut self, operation: Operation) {
        if self.file_job.is_some() {
            self.notify(
                Level::Warning,
                "Wait for the file operation before using Git",
            );
            return;
        }
        if self.git.job.is_some() {
            if matches!(operation, Operation::Refresh) {
                self.git.refresh_pending = true;
            } else if matches!(self.git.running, Some(Operation::Refresh))
                && self.git.queued.is_none()
            {
                self.notify(
                    Level::Info,
                    format!("{} queued after status refresh", operation.label()),
                );
                self.git.queued = Some(operation);
            } else {
                self.notify(Level::Warning, "A Git operation is already running");
            }
            return;
        }
        if operation.changes_worktree() {
            self.save_active_tab();
            if self.busy()
                || self.tabs.iter().any(|tab| {
                    tab.document.unsaved_changes() || tab.review.is_some() || tab.proposal.is_some()
                })
            {
                self.notify(Level::Warning, "Save unsaved buffers and finish edit review/agent work before this Git operation");
                return;
            }
        }
        let launch = self.launch_root.clone();
        self.save_active_tab();
        let files = if operation.changes_worktree() {
            self.tabs
                .iter()
                .filter_map(|tab| {
                    tab.document
                        .path
                        .clone()
                        .map(|path| (tab.id, tab.document.revision, path))
                })
                .collect::<Vec<_>>()
        } else {
            Vec::new()
        };
        let work = operation.clone();
        let (sender, receiver) = mpsc::channel();
        self.git.last_refresh = Instant::now();
        self.git.job = Some(receiver);
        self.git.running = Some(operation);
        std::thread::spawn(move || {
            let result = if matches!(work, Operation::Refresh) {
                Ok(None)
            } else {
                execute(&launch, &work)
            };
            let snapshot = snapshot(&launch);
            let files = files
                .into_iter()
                .filter(|(_, _, path)| snapshot.as_ref().is_ok_and(|s| path.starts_with(&s.root)))
                .map(|(id, revision, path)| (id, revision, Document::open(&path)))
                .collect();
            let _ = sender.send(Outcome {
                operation: work,
                result,
                snapshot,
                files,
            });
        });
    }

    pub fn poll_git(&mut self) -> bool {
        let Some(receiver) = &self.git.job else {
            if self.sidebar_visible && self.git.last_refresh.elapsed() > Duration::from_secs(3) {
                self.start_git(Operation::Refresh);
                return true;
            }
            return false;
        };
        let outcome = match receiver.try_recv() {
            Ok(outcome) => outcome,
            Err(mpsc::TryRecvError::Empty) => return false,
            Err(mpsc::TryRecvError::Disconnected) => {
                self.git.job = None;
                self.git.running = None;
                self.git.queued = None;
                self.git.refresh_pending = false;
                self.notify(
                    Level::Error,
                    "Git worker stopped; refresh and inspect repository state",
                );
                return true;
            }
        };
        self.git.job = None;
        self.git.running = None;
        self.git.last_refresh = Instant::now();
        match outcome.snapshot {
            Ok(snapshot) => {
                self.git.error = None;
                self.git_status.clear();
                for change in &snapshot.changes {
                    if let Ok(relative) = snapshot
                        .root
                        .join(&change.path)
                        .strip_prefix(&self.launch_root)
                    {
                        let badge = if change.conflict {
                            "U".into()
                        } else if change.index == '?' {
                            "?".into()
                        } else {
                            let status = if change.index != ' ' {
                                change.index
                            } else {
                                change.worktree
                            };
                            status.to_string()
                        };
                        self.git_status
                            .insert(relative.to_string_lossy().replace('\\', "/"), badge);
                    }
                }
                self.git
                    .marked
                    .retain(|path| snapshot.changes.iter().any(|c| &c.path == path));
                self.git.snapshot = Some(snapshot);
                self.git.selected = self
                    .git
                    .selected
                    .min(self.git.rows().len().saturating_sub(1));
            }
            Err(error) => {
                self.git.snapshot = None;
                self.git_status.clear();
                self.git.error = Some(error.to_string());
            }
        }
        match outcome.result {
            Ok(Some(diff)) => {
                let staged = matches!(outcome.operation, Operation::Diff(_, true));
                self.open_diff_tab(diff, staged);
            }
            Ok(None) => {
                if let Operation::Commit(message) | Operation::StageAndCommit(_, message) =
                    &outcome.operation
                    && self.git.message.text == *message
                {
                    self.git.message = Document::default();
                }
                if outcome.operation.mutates() {
                    self.notify(
                        Level::Success,
                        format!("{} complete", outcome.operation.label()),
                    );
                }
            }
            Err(error) => {
                self.notify(Level::Error, error.to_string());
            }
        }
        if outcome.operation.changes_worktree() {
            self.reconcile_git_files(outcome.files);
        }
        if let Some(operation) = self.git.queued.take() {
            self.git.refresh_pending = false;
            self.start_git(operation);
        } else if self.git.refresh_pending {
            self.git.refresh_pending = false;
            self.start_git(Operation::Refresh);
        }
        true
    }

    fn reconcile_git_files(&mut self, files: Vec<(uuid::Uuid, u64, Result<Document>)>) {
        self.save_active_tab();
        let mut failed = false;
        for (id, revision, disk) in files {
            let Some(index) = self.tabs.iter().position(|tab| tab.id == id) else {
                continue;
            };
            let tab = &mut self.tabs[index];
            if tab.document.revision != revision
                || tab.document.unsaved_changes()
                || tab.review.is_some()
                || tab.proposal.is_some()
            {
                failed = true;
                continue;
            }
            match disk.and_then(|disk| tab.document.adopt_disk_snapshot(disk)) {
                Ok(true) if index == self.active_tab => {
                    self.document = tab.document.clone();
                    self.follow_editor = true;
                    self.attachment = None;
                }
                Ok(_) => {}
                Err(_) => failed = true,
            }
        }
        if failed {
            self.notify(Level::Warning, "Git changed or removed an open file that could not be reloaded. Its buffer is preserved; save guards still apply");
        }
    }

    pub fn git_worktree_busy(&self) -> bool {
        self.git
            .running
            .as_ref()
            .is_some_and(Operation::changes_worktree)
    }

    pub fn git_mutating(&self) -> bool {
        self.git.running.as_ref().is_some_and(Operation::mutates)
            || self.git.queued.as_ref().is_some_and(Operation::mutates)
    }

    fn git_targets(&self, staged: bool, all: bool) -> Vec<PathBuf> {
        let Some(snapshot) = &self.git.snapshot else {
            return Vec::new();
        };
        let selected = self.git.rows().get(self.git.selected).copied();
        let mut paths = BTreeSet::new();
        for (index, change) in snapshot.changes.iter().enumerate() {
            if (if staged {
                change.staged()
            } else {
                change.unstaged()
            }) && (all
                || if self.git.marked.is_empty() {
                    selected == Some(Row::File(index, staged))
                } else {
                    self.git.marked.contains(&change.path)
                })
            {
                paths.insert(change.path.clone());
                if let Some(original) = &change.original {
                    paths.insert(original.clone());
                }
            }
        }
        paths.into_iter().collect()
    }

    fn git_stage(&mut self, staged: bool, all: bool) {
        let paths = self.git_targets(staged, all);
        if paths.is_empty() {
            self.notify(Level::Warning, "No files selected in this section");
            return;
        }
        self.save_active_tab();
        if !staged
            && let Some(snapshot) = &self.git.snapshot
            && self.tabs.iter().any(|tab| {
                tab.document.unsaved_changes()
                    && tab.document.path.as_ref().is_some_and(|path| {
                        paths
                            .iter()
                            .any(|relative| snapshot.root.join(relative) == *path)
                    })
            })
        {
            self.notify(
                Level::Warning,
                "Save selected files first: Git stages saved disk content, not unsaved buffers",
            );
            return;
        }
        self.start_git(if staged {
            Operation::Unstage(paths)
        } else {
            Operation::Stage(paths)
        });
    }

    pub fn git_commit_enabled(&self) -> bool {
        !self.git.message.text.trim().is_empty()
            && (self.git.job.is_none() || matches!(self.git.running, Some(Operation::Refresh)))
            && self.git.queued.is_none()
            && self
                .git
                .snapshot
                .as_ref()
                .is_some_and(|s| !s.changes.iter().any(|c| c.conflict))
    }

    pub fn git_commit(&mut self) {
        if !self.git_commit_enabled() {
            self.notify(
                Level::Warning,
                "Enter a message and stage changes; resolve conflicts before committing",
            );
        } else {
            let snapshot = self.git.snapshot.as_ref().unwrap();
            if snapshot.changes.iter().any(Change::staged) {
                self.start_git(Operation::Commit(self.git.message.text.clone()));
            } else {
                let root = snapshot.root.clone();
                let message = self.git.message.text.clone();
                self.set_git_menu(
                    "No staged changes · Save & stage all?",
                    vec![
                        ("Cancel".into(), MenuAction::Cancel),
                        (
                            "Save open repository files, stage all & commit".into(),
                            MenuAction::SaveStageCommit(root, message),
                        ),
                    ],
                    false,
                );
            }
        }
    }

    fn git_save_stage_commit(&mut self, root: PathBuf, message: String) {
        if !self.git_commit_enabled() || self.git.snapshot.as_ref().is_none_or(|s| s.root != root) {
            self.notify(Level::Warning, "Git state changed; retry the commit");
            return;
        }
        self.save_active_tab();
        if self.busy()
            || self
                .tabs
                .iter()
                .any(|tab| tab.review.is_some() || tab.proposal.is_some())
        {
            self.notify(
                Level::Warning,
                "Finish agent work and edit review before saving and staging",
            );
            return;
        }
        // Preflight every dirty tab before saving any. Never silently save an
        // unnamed or outside-repository buffer, or overwrite external changes.
        if self.tabs.iter().any(|tab| {
            tab.document.unsaved_changes()
                && tab
                    .document
                    .path
                    .as_ref()
                    .is_none_or(|path| !path.starts_with(&root))
        }) {
            self.notify(
                Level::Warning,
                "Save unnamed or outside-repository buffers separately first",
            );
            return;
        }
        for index in 0..self.tabs.len() {
            if self.tabs[index].diff_key.is_some() || !self.tabs[index].document.unsaved_changes() {
                continue;
            }
            let result = if index == self.active_tab {
                self.document.save(None)
            } else {
                self.tabs[index].document.save(None)
            };
            if let Err(error) = result {
                self.notify(
                    Level::Error,
                    format!("Save failed; nothing staged or committed: {error:#}"),
                );
                self.save_active_tab();
                return;
            }
        }
        self.save_active_tab();
        self.start_git(Operation::StageAndCommit(root, message));
    }

    pub fn sidebar_key(&mut self, key: KeyEvent) {
        if key.code == KeyCode::F(5) {
            if self.git.tab == SidebarTab::Files && self.git.area == Area::List {
                self.explorer_key(key);
            } else {
                self.refresh_git_status();
            }
            return;
        }
        if key.code == KeyCode::F(10)
            && key.modifiers.contains(KeyModifiers::SHIFT)
            && (self.git.tab == SidebarTab::Git || self.git.area == Area::Controls)
        {
            self.git_actions_menu();
            return;
        }
        if key.code == KeyCode::F(6) {
            self.git.area = match self.git.area {
                Area::Tabs => Area::List,
                Area::List if self.git.tab == SidebarTab::Git => Area::Composer,
                Area::List => Area::Controls,
                Area::Composer => Area::Controls,
                Area::Controls => Area::Tabs,
            };
            return;
        }
        if self.git.area == Area::Tabs {
            match key.code {
                KeyCode::Left => {
                    self.git.tab = SidebarTab::Files;
                }
                KeyCode::Right => {
                    self.git.tab = SidebarTab::Git;
                    self.refresh_git_status();
                }
                KeyCode::Enter | KeyCode::Down => self.git.area = Area::List,
                KeyCode::Esc => self.focus = Focus::Editor,
                _ => {}
            }
            return;
        }
        if self.git.area == Area::Controls {
            match key.code {
                KeyCode::Left => self.git.control = self.git.control.saturating_sub(1),
                KeyCode::Right => self.git.control = (self.git.control + 1).min(3),
                KeyCode::Enter => self.git_control(self.git.control),
                KeyCode::F(10) if key.modifiers.contains(KeyModifiers::SHIFT) => {
                    self.git_actions_menu()
                }
                KeyCode::Esc => self.focus = Focus::Editor,
                _ => {}
            }
            return;
        }
        if self.git.tab == SidebarTab::Files {
            self.explorer_key(key);
            return;
        }
        if self.git.area == Area::Composer {
            if key.code == KeyCode::Esc {
                self.git.area = Area::List;
                return;
            }
            if key.code == KeyCode::Enter && key.modifiers.contains(KeyModifiers::CONTROL) {
                self.git_commit();
                return;
            }
            if matches!(
                key.code,
                KeyCode::Up | KeyCode::Down | KeyCode::Home | KeyCode::End
            ) && !key.modifiers.contains(KeyModifiers::CONTROL)
            {
                let rows = crate::app::composer_rows(
                    &self.git.message.text,
                    usize::from(self.git.composer_area.width).max(1),
                );
                let (row, column) = message_cursor(&self.git.message, &rows);
                let target = match key.code {
                    KeyCode::Up => crate::app::composer_position_at_display(
                        &self.git.message.text,
                        rows[row.saturating_sub(1)],
                        column,
                    ),
                    KeyCode::Down => crate::app::composer_position_at_display(
                        &self.git.message.text,
                        rows[(row + 1).min(rows.len() - 1)],
                        column,
                    ),
                    KeyCode::Home => rows[row].start,
                    _ => rows[row].end,
                };
                self.git
                    .message
                    .move_to(target, key.modifiers.contains(KeyModifiers::SHIFT));
            } else {
                edit_input(&mut self.git.message, key, &mut self.clipboard);
            }
            return;
        }
        if self.git.snapshot.is_none() {
            if key.code == KeyCode::Esc {
                self.focus = Focus::Editor;
            }
            return;
        }
        let rows = self.git.rows();
        let max = rows.len().saturating_sub(1);
        let old = self.git.selected;
        let selected = match key.code {
            KeyCode::Up => Some(old.saturating_sub(1)),
            KeyCode::Down => Some((old + 1).min(max)),
            KeyCode::Home => Some(0),
            KeyCode::End => Some(max),
            KeyCode::PageUp => Some(old.saturating_sub(10)),
            KeyCode::PageDown => Some((old + 10).min(max)),
            _ => None,
        };
        if let Some(selected) = selected {
            self.git_select(selected, key.modifiers.contains(KeyModifiers::SHIFT), false);
            return;
        }
        match key.code {
            KeyCode::F(5) => self.refresh_git_status(),
            KeyCode::F(10) if key.modifiers.contains(KeyModifiers::SHIFT) => {
                self.git_actions_menu()
            }
            KeyCode::Char(' ') if key.modifiers.contains(KeyModifiers::CONTROL) => {
                self.git_select(old, false, true)
            }
            KeyCode::Char(' ') | KeyCode::Enter => match rows.get(old).copied() {
                Some(Row::Header(staged)) => self.git_toggle(staged),
                Some(Row::File(index, staged)) if key.code == KeyCode::Enter => {
                    if let Some(snapshot) = &self.git.snapshot {
                        self.start_git(Operation::Diff(
                            snapshot.changes[index].path.clone(),
                            staged,
                        ));
                    }
                }
                Some(Row::File(_, staged)) => self.git_stage(staged, false),
                None => {}
            },
            KeyCode::Left | KeyCode::Right => {
                if let Some(row) = rows.get(old) {
                    let staged = match row {
                        Row::Header(staged) | Row::File(_, staged) => *staged,
                    };
                    let open = key.code == KeyCode::Right;
                    if staged {
                        self.git.staged_open = open;
                    } else {
                        self.git.changes_open = open;
                    }
                    if !open {
                        self.git.selected = self
                            .git
                            .rows()
                            .iter()
                            .position(|r| *r == Row::Header(staged))
                            .unwrap_or(0);
                        self.git.marked.clear();
                    }
                }
            }
            KeyCode::Esc => {
                if self.git.marked.is_empty() {
                    self.focus = Focus::Editor;
                } else {
                    self.git.marked.clear();
                    self.git.anchor = None;
                }
            }
            _ => {}
        }
    }

    fn git_toggle(&mut self, staged: bool) {
        if staged {
            self.git.staged_open = !self.git.staged_open;
        } else {
            self.git.changes_open = !self.git.changes_open;
        }
        self.git.marked.clear();
        self.git.anchor = None;
    }

    fn git_select(&mut self, selected: usize, range: bool, toggle: bool) {
        self.git.follow_selection = true;
        let rows = self.git.rows();
        let old = self.git.selected;
        self.git.selected = selected.min(rows.len().saturating_sub(1));
        let Some(Row::File(index, staged)) = rows.get(self.git.selected).copied() else {
            self.git.marked.clear();
            self.git.anchor = None;
            return;
        };
        let Some(snapshot) = &self.git.snapshot else {
            return;
        };
        let same_section = rows
            .get(old)
            .is_some_and(|r| matches!(r, Row::File(_, s) if *s == staged));
        if !same_section {
            self.git.marked.clear();
            self.git.anchor = None;
        }
        if toggle {
            let path = snapshot.changes[index].path.clone();
            if !self.git.marked.remove(&path) {
                self.git.marked.insert(path);
            }
            self.git.anchor = Some(self.git.selected);
        } else if range {
            let anchor = *self.git.anchor.get_or_insert(old);
            self.git.marked.clear();
            for row in rows
                .iter()
                .take(anchor.max(selected) + 1)
                .skip(anchor.min(selected))
            {
                if let Row::File(index, s) = row
                    && *s == staged
                {
                    self.git
                        .marked
                        .insert(snapshot.changes[*index].path.clone());
                }
            }
        } else {
            self.git.marked.clear();
            self.git.anchor = Some(self.git.selected);
        }
    }

    pub fn git_control(&mut self, control: usize) {
        match control {
            0 => self.git_branches_menu(),
            1 => self.start_git(Operation::Pull),
            2 => {
                if self
                    .git
                    .snapshot
                    .as_ref()
                    .is_some_and(|s| s.upstream.is_none())
                {
                    self.git_publish_menu();
                } else {
                    self.start_git(Operation::Push);
                }
            }
            3 => self.start_git(Operation::Sync),
            _ => {}
        }
    }

    fn set_git_menu(&mut self, title: &str, items: Vec<(String, MenuAction)>, searchable: bool) {
        self.git.menu = Some(Menu {
            title: title.into(),
            items,
            selected: 0,
            scroll: 0,
            query: String::new(),
            searchable,
            area: Rect::default(),
        });
    }

    pub fn git_actions_menu(&mut self) {
        let mut items = Vec::new();
        if let Some(row) = self.git.rows().get(self.git.selected).copied()
            && self.git.tab == SidebarTab::Git
            && self.git.area == Area::List
        {
            match row {
                Row::File(_, true) => items.push(("Unstage selected".into(), MenuAction::Unstage)),
                Row::File(_, false) => items.push(("Stage selected".into(), MenuAction::Stage)),
                Row::Header(true) => items.push(("Unstage all".into(), MenuAction::UnstageAll)),
                Row::Header(false) => items.push(("Stage all".into(), MenuAction::StageAll)),
            }
            if matches!(row, Row::File(..)) {
                items.push(("Open editable file".into(), MenuAction::Open));
            }
        }
        items.extend([
            ("Commit staged".into(), MenuAction::Commit),
            (
                "Fetch (update remote information)".into(),
                MenuAction::Fetch,
            ),
            ("Pull (fast-forward only)".into(), MenuAction::Pull),
            ("Push / publish branch".into(), MenuAction::Push),
            ("Sync (fetch → pull → push)".into(), MenuAction::Sync),
            ("Branch actions…".into(), MenuAction::Branches),
        ]);
        self.set_git_menu("Git actions", items, false);
    }

    pub fn git_branches_menu(&mut self) {
        let Some(snapshot) = &self.git.snapshot else {
            self.notify(Level::Warning, "No Git repository is available");
            return;
        };
        let mut items = vec![
            ("Create branch…".into(), MenuAction::Create),
            ("Publish branch…".into(), MenuAction::PublishMenu),
        ];
        items.extend(snapshot.branches.iter().map(|branch| {
            (
                format!(
                    "Switch to {branch}{}",
                    if *branch == snapshot.branch {
                        " (current)"
                    } else {
                        ""
                    }
                ),
                MenuAction::Switch(branch.clone()),
            )
        }));
        self.set_git_menu("Branch · type to filter", items, true);
    }

    fn git_publish_menu(&mut self) {
        let items = self
            .git
            .snapshot
            .as_ref()
            .map(|s| {
                s.remotes
                    .iter()
                    .map(|r| (format!("Publish to {r}"), MenuAction::Publish(r.clone())))
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default();
        if items.is_empty() {
            self.notify(
                Level::Warning,
                "No remote configured; add a remote outside Qued first",
            );
        } else {
            self.set_git_menu("Publish branch", items, false);
        }
    }

    pub fn git_menu_choose(&mut self, selected: usize) {
        let action = self
            .git
            .menu
            .as_ref()
            .and_then(|m| m.filtered().get(selected).map(|(_, a)| a.clone()));
        self.git.menu = None;
        match action {
            Some(MenuAction::Stage) => self.git_stage(false, false),
            Some(MenuAction::Unstage) => self.git_stage(true, false),
            Some(MenuAction::StageAll) => self.git_stage(false, true),
            Some(MenuAction::UnstageAll) => self.git_stage(true, true),
            Some(MenuAction::Commit) => self.git_commit(),
            Some(MenuAction::SaveStageCommit(root, message)) => {
                self.git_save_stage_commit(root, message)
            }
            Some(MenuAction::Cancel) => {}
            Some(MenuAction::Fetch) => self.start_git(Operation::Fetch),
            Some(MenuAction::Pull) => self.start_git(Operation::Pull),
            Some(MenuAction::Push) => self.git_control(2),
            Some(MenuAction::Sync) => self.start_git(Operation::Sync),
            Some(MenuAction::Branches) => self.git_branches_menu(),
            Some(MenuAction::Create) => {
                self.git.branch_prompt = Some(BranchPrompt {
                    input: String::new(),
                    cursor: 0,
                    area: Rect::default(),
                })
            }
            Some(MenuAction::Switch(branch)) => self.start_git(Operation::Switch(branch)),
            Some(MenuAction::Publish(remote)) => self.start_git(Operation::Publish(remote)),
            Some(MenuAction::PublishMenu) => self.git_publish_menu(),
            Some(MenuAction::DiffView(view)) => {
                self.git.diff_view = view;
                self.focus = Focus::Editor;
            }
            Some(MenuAction::Open) => {
                if let Some(Row::File(index, _)) = self.git.rows().get(self.git.selected)
                    && let Some(snapshot) = &self.git.snapshot
                {
                    let path = snapshot.root.join(&snapshot.changes[*index].path);
                    if path.is_file() {
                        self.request(crate::app::Pending::Open(path));
                    } else {
                        self.notify(Level::Warning, "File was deleted or is not a regular file");
                    }
                }
            }
            None => {}
        }
    }

    pub fn git_popup_key(&mut self, key: KeyEvent) {
        if let Some(prompt) = &mut self.git.branch_prompt {
            match key.code {
                KeyCode::Esc => self.git.branch_prompt = None,
                KeyCode::Enter => {
                    let branch = prompt.input.clone();
                    self.git.branch_prompt = None;
                    self.start_git(Operation::Create(branch));
                }
                KeyCode::Backspace if prompt.cursor > 0 => {
                    let start = previous(&prompt.input, prompt.cursor);
                    prompt.input.replace_range(start..prompt.cursor, "");
                    prompt.cursor = start;
                }
                KeyCode::Left => prompt.cursor = previous(&prompt.input, prompt.cursor),
                KeyCode::Right => prompt.cursor = next(&prompt.input, prompt.cursor),
                KeyCode::Home => prompt.cursor = 0,
                KeyCode::End => prompt.cursor = prompt.input.len(),
                KeyCode::Char(c)
                    if !key
                        .modifiers
                        .intersects(KeyModifiers::CONTROL | KeyModifiers::ALT)
                        && !c.is_control() =>
                {
                    self.git_popup_paste(&c.to_string())
                }
                _ => {}
            }
            return;
        }
        let Some(menu) = &mut self.git.menu else {
            return;
        };
        let max = menu.filtered().len().saturating_sub(1);
        match key.code {
            KeyCode::Esc => self.git.menu = None,
            KeyCode::Up => menu.selected = menu.selected.saturating_sub(1),
            KeyCode::Down => menu.selected = (menu.selected + 1).min(max),
            KeyCode::Home => menu.selected = 0,
            KeyCode::End => menu.selected = max,
            KeyCode::Enter => {
                let selected = menu.selected;
                self.git_menu_choose(selected);
            }
            KeyCode::Backspace if menu.searchable => {
                let start = previous(&menu.query, menu.query.len());
                menu.query.truncate(start);
                menu.selected = 0;
                menu.scroll = 0;
            }
            KeyCode::Char(c)
                if menu.searchable
                    && !key
                        .modifiers
                        .intersects(KeyModifiers::CONTROL | KeyModifiers::ALT)
                    && !c.is_control()
                    && menu.query.len() < 256 =>
            {
                menu.query.push(c);
                menu.selected = 0;
                menu.scroll = 0;
            }
            _ => {}
        }
    }

    pub fn git_popup_paste(&mut self, text: &str) {
        if let Some(prompt) = &mut self.git.branch_prompt {
            let text: String = text.chars().filter(|c| !c.is_control()).take(256).collect();
            if prompt.input.len() + text.len() <= 1024 {
                prompt.input.insert_str(prompt.cursor, &text);
                prompt.cursor += text.len();
            }
        }
    }

    pub fn git_popup_mouse(&mut self, event: MouseEvent) {
        if event.kind != MouseEventKind::Down(MouseButton::Left) {
            return;
        }
        if let Some(menu) = &self.git.menu
            && menu.area.contains((event.column, event.row).into())
        {
            let selected = menu.scroll + usize::from(event.row - menu.area.y);
            self.git_menu_choose(selected);
        }
    }

    pub fn sidebar_mouse(&mut self, event: MouseEvent) {
        let point = (event.column, event.row).into();
        let click = event.kind == MouseEventKind::Down(MouseButton::Left);
        let right = event.kind == MouseEventKind::Down(MouseButton::Right);
        if event.kind == MouseEventKind::Moved {
            self.git.hovered_control = self
                .git
                .control_areas
                .iter()
                .position(|rect| rect.contains(point));
            return;
        }
        if click || right {
            self.focus = Focus::Files;
        }
        for index in 0..2 {
            if click && self.git.tab_areas[index].contains(point) {
                self.git.tab = if index == 0 {
                    SidebarTab::Files
                } else {
                    SidebarTab::Git
                };
                self.git.area = Area::List;
                self.refresh_git_status();
                return;
            }
        }
        if let Some(index) = self
            .git
            .control_areas
            .iter()
            .position(|rect| rect.contains(point))
        {
            if !click && !right {
                return;
            }
            self.git.area = Area::Controls;
            self.git.control = index;
            if click {
                self.git_control(index);
            } else if event.kind == MouseEventKind::Down(MouseButton::Right) {
                self.git_actions_menu();
            }
            return;
        }
        if self.git.tab == SidebarTab::Files {
            self.git.area = Area::List;
            self.explorer_mouse(event);
            return;
        }
        if click && self.git.commit_area.contains(point) {
            self.git_commit();
            return;
        }
        if click && self.git.composer_area.contains(point) {
            self.git.area = Area::Composer;
            let message = &mut self.git.message;
            let rows =
                crate::app::composer_rows(&message.text, usize::from(self.git.composer_area.width));
            let row = (self.git.composer_scroll
                + usize::from(event.row - self.git.composer_area.y))
            .min(rows.len() - 1);
            let position = crate::app::composer_position_at_display(
                &message.text,
                rows[row],
                usize::from(event.column - self.git.composer_area.x),
            );
            message.move_to(position, event.modifiers.contains(KeyModifiers::SHIFT));
            return;
        }
        if matches!(
            event.kind,
            MouseEventKind::ScrollDown | MouseEventKind::ScrollUp
        ) {
            let amount = if event.kind == MouseEventKind::ScrollDown {
                3isize
            } else {
                -3
            };
            self.git.scroll = self
                .git
                .scroll
                .saturating_add_signed(amount)
                .min(self.git.rows().len().saturating_sub(1));
            self.git.follow_selection = false;
            return;
        }
        if !click && !right {
            return;
        }
        if let Some((_, index, button)) = self
            .git
            .row_areas
            .iter()
            .find(|(rect, _, _)| rect.contains(point))
            .copied()
        {
            self.git.area = Area::List;
            let marked = self.git.rows().get(index).is_some_and(|r| {
                if let Row::File(i, _) = r {
                    self.git
                        .snapshot
                        .as_ref()
                        .is_some_and(|s| self.git.marked.contains(&s.changes[*i].path))
                } else {
                    false
                }
            });
            if (right || button.contains(point)) && marked {
                self.git.selected = index;
            } else {
                self.git_select(
                    index,
                    event.modifiers.contains(KeyModifiers::SHIFT),
                    event.modifiers.contains(KeyModifiers::CONTROL),
                );
            }
            if event.kind == MouseEventKind::Down(MouseButton::Right) {
                self.git_actions_menu();
            } else if click {
                match self.git.rows().get(index).copied() {
                    Some(Row::Header(staged)) if button.contains(point) => {
                        self.git_stage(staged, true)
                    }
                    Some(Row::Header(staged)) => self.git_toggle(staged),
                    Some(Row::File(_, staged)) if button.contains(point) => {
                        self.git_stage(staged, false)
                    }
                    Some(Row::File(index, staged))
                        if !event
                            .modifiers
                            .intersects(KeyModifiers::CONTROL | KeyModifiers::SHIFT) =>
                    {
                        if let Some(snapshot) = &self.git.snapshot {
                            self.start_git(Operation::Diff(
                                snapshot.changes[index].path.clone(),
                                staged,
                            ));
                        }
                    }
                    _ => {}
                }
            }
        }
    }

    pub fn git_diff_view_menu(&mut self) {
        use crate::git_diff::View;
        self.set_git_menu(
            "Diff view · v cycles",
            [View::Auto, View::Inline, View::SideBySide, View::Raw]
                .into_iter()
                .map(|view| {
                    (
                        format!(
                            "{}{}",
                            view.label(),
                            if self.git.diff_view == view {
                                " (selected)"
                            } else {
                                ""
                            }
                        ),
                        MenuAction::DiffView(view),
                    )
                })
                .collect(),
            false,
        );
    }

    pub fn git_diff_key(&mut self, key: KeyEvent) {
        if key.modifiers.is_empty() && key.code == KeyCode::Char('v') {
            self.git.diff_view = self.git.diff_view.next();
            return;
        }
        if key.code == KeyCode::F(10) && key.modifiers.contains(KeyModifiers::SHIFT) {
            self.git_diff_view_menu();
            return;
        }
        let Some(diff) = &mut self.git.diff else {
            return;
        };
        diff.prepare(self.git.diff_view, usize::from(self.editor_area.width));
        match key.code {
            KeyCode::Esc => {
                self.close_tab_now(self.active_tab);
                self.focus = Focus::Files;
                self.git.area = Area::List;
            }
            KeyCode::Up => diff.scroll_by(-1),
            KeyCode::Down => diff.scroll_by(1),
            KeyCode::PageUp => diff.scroll_by(-10),
            KeyCode::PageDown => diff.scroll_by(10),
            KeyCode::Home => diff.scroll = 0,
            KeyCode::End => diff.scroll = diff.visual.len().saturating_sub(1),
            KeyCode::Char('n') if key.modifiers.is_empty() => diff.navigate(true),
            KeyCode::Char('p') if key.modifiers.is_empty() => diff.navigate(false),
            KeyCode::Enter if key.modifiers.is_empty() => {
                let path = diff.path.clone();
                if path.is_file() {
                    self.request(crate::app::Pending::Open(path));
                } else {
                    self.notify(
                        Level::Warning,
                        "Deleted/non-regular files cannot be opened for editing",
                    );
                }
            }
            _ => {}
        }
    }
}

pub(crate) fn message_cursor(
    message: &Document,
    rows: &[crate::app::ComposerRow],
) -> (usize, usize) {
    let row = rows
        .iter()
        .rposition(|row| row.start <= message.cursor)
        .unwrap_or(0);
    let column = crate::app::composer_display_width(
        &message.text[rows[row].start..message.cursor.min(rows[row].end)],
    );
    (row, column)
}

fn edit_input(document: &mut Document, key: KeyEvent, clipboard: &mut String) {
    let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
    let shift = key.modifiers.contains(KeyModifiers::SHIFT);
    match key.code {
        KeyCode::Char('a') if ctrl => {
            document.anchor = Some(0);
            document.cursor = document.text.len();
        }
        KeyCode::Char('c') if ctrl => {
            if let Some(range) = document.selection() {
                *clipboard = document.text[range].into();
            }
        }
        KeyCode::Char('x') if ctrl => {
            if let Some(range) = document.selection() {
                *clipboard = document.text[range.clone()].into();
                document.replace(range, "");
            }
        }
        KeyCode::Char('v') if ctrl => insert_message(document, clipboard),
        KeyCode::Char('z') if ctrl => {
            document.undo();
        }
        KeyCode::Char('y') if ctrl => {
            document.redo();
        }
        KeyCode::Left => document.left(shift),
        KeyCode::Right => document.right(shift),
        KeyCode::Up => document.vertical(-1, shift),
        KeyCode::Down => document.vertical(1, shift),
        KeyCode::Home => {
            let (row, _) = document.line_column();
            document.move_to(document.line_start(row), shift);
        }
        KeyCode::End => {
            let (row, _) = document.line_column();
            document.move_to(document.line_start(row) + document.line(row).len(), shift);
        }
        KeyCode::Backspace => document.backspace(),
        KeyCode::Delete => document.delete(),
        KeyCode::Enter => document.insert("\n"),
        KeyCode::Char(c)
            if !ctrl && !key.modifiers.contains(KeyModifiers::ALT) && !c.is_control() =>
        {
            insert_message(document, &c.to_string());
        }
        _ => {}
    }
}

pub(crate) fn insert_message(document: &mut Document, text: &str) {
    let replaced = document.selection().map_or(0, |range| range.len());
    if document.text.len().saturating_sub(replaced) + text.len() <= 16 * 1024 {
        document.insert(text);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn diff_tabs_keep_snapshots_scroll_and_editable_buffers_separate() {
        let dir = repo();
        let path = dir.path().join("first.md");
        std::fs::write(&path, "saved\n").unwrap();
        std::fs::write(dir.path().join("second.md"), "second\n").unwrap();
        let mut app = app(dir.path(), Some(&path));
        app.document.insert("unsaved ");
        let editable_id = app.tabs[0].id;
        app.start_git(Operation::Diff("first.md".into(), false));
        finish(&mut app);
        assert_eq!(app.tabs.len(), 2);
        assert!(crate::app::tab_title_for_mouse(&app.tabs[1]).contains("first.md (diff)"));
        let first_id = app.tabs[1].id;
        app.git
            .diff
            .as_mut()
            .unwrap()
            .prepare(crate::git_diff::View::Inline, 80);
        app.git.diff.as_mut().unwrap().scroll = 1;
        app.start_git(Operation::Diff("second.md".into(), false));
        finish(&mut app);
        assert_eq!(app.tabs.len(), 3);
        app.activate_tab(1);
        assert_eq!(
            app.git.diff.as_ref().unwrap().path,
            path.canonicalize().unwrap()
        );
        assert_eq!(app.git.diff.as_ref().unwrap().new.concat(), "saved\n");
        assert_eq!(app.git.diff.as_ref().unwrap().scroll, 1);
        app.key(KeyEvent::new(KeyCode::Char('s'), KeyModifiers::CONTROL));
        assert!(app.save_prompt.is_none());
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "saved\n");
        app.activate_tab(0);
        assert_eq!(app.tabs[0].id, editable_id);
        assert!(app.git.diff.is_none());
        assert_eq!(app.document.text, "unsaved saved\n");
        assert!(app.document.unsaved_changes());
        app.activate_tab(1);
        app.key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE));
        assert_eq!(app.active_tab, 0);
        assert_eq!(app.tabs[1].id, first_id);
        assert!(app.tabs[1].diff.is_some());
        assert_eq!(app.tabs.len(), 3);
        app.start_git(Operation::Diff("first.md".into(), false));
        finish(&mut app);
        assert_eq!(app.tabs.len(), 3);
        assert_eq!(app.active_tab, 1);
        app.close_tab_now(2);
        assert!(app.git.diff.is_some());
        app.key(KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE));
        assert_eq!(app.tabs.len(), 1);
        assert!(app.git.diff.is_none());
        assert_eq!(app.document.text, "unsaved saved\n");
    }

    #[test]
    fn commit_without_staging_requires_confirmation_and_saves_all_repo_buffers() {
        let dir = repo();
        let path = dir.path().join("first.md");
        let second = dir.path().join("second.md");
        std::fs::write(&path, "base\n").unwrap();
        std::fs::write(&second, "base\n").unwrap();
        git(dir.path(), &["add", "."]);
        git(dir.path(), &["commit", "-m", "base"]);
        let mut app = app(dir.path(), Some(&path));
        app.document.insert("first ");
        app.request(crate::app::Pending::Open(second.clone()));
        // Opening while dirty uses the existing discard/save confirmation; keep
        // the first buffer unchanged in memory and open a second editable tab.
        app.pending = None;
        app.add_tab();
        app.request(crate::app::Pending::Open(second.clone()));
        app.document.insert("second ");
        app.git.message.insert("save and stage\n\nbody");
        app.git_commit();
        assert!(app.git.menu.is_some() && app.git.job.is_none());
        app.git_menu_choose(0); // Cancel is the safe default.
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "base\n");
        assert!(text(dir.path(), &["diff", "--cached"]).unwrap().is_empty());
        app.git_commit();
        app.git_menu_choose(1);
        finish(&mut app);
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "first base\n");
        assert_eq!(std::fs::read_to_string(&second).unwrap(), "second base\n");
        assert_eq!(
            text(dir.path(), &["show", "HEAD:first.md"]).unwrap(),
            "first base"
        );
        assert_eq!(
            text(dir.path(), &["show", "HEAD:second.md"]).unwrap(),
            "second base"
        );
        assert!(app.git.message.text.is_empty());
        assert!(
            text(dir.path(), &["status", "--porcelain"])
                .unwrap()
                .is_empty()
        );
    }

    #[test]
    fn save_stage_confirmation_stops_on_external_changes_and_preserves_message() {
        let dir = repo();
        let path = dir.path().join("note");
        std::fs::write(&path, "base").unwrap();
        git(dir.path(), &["add", "."]);
        git(dir.path(), &["commit", "-m", "base"]);
        let mut app = app(dir.path(), Some(&path));
        app.document.insert("local ");
        app.git.message.insert("message");
        app.git_commit();
        std::fs::write(&path, "external").unwrap();
        app.git_menu_choose(1);
        assert!(app.git.job.is_none());
        assert_eq!(app.document.text, "local base");
        assert_eq!(app.git.message.text, "message");
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "external");
        assert!(text(dir.path(), &["diff", "--cached"]).unwrap().is_empty());
        assert_eq!(
            text(dir.path(), &["log", "-1", "--format=%s"]).unwrap(),
            "base"
        );
    }

    #[test]
    fn staged_commit_does_not_offer_or_stage_unstaged_files() {
        let dir = repo();
        std::fs::write(dir.path().join("staged"), "staged").unwrap();
        std::fs::write(dir.path().join("unstaged"), "unstaged").unwrap();
        git(dir.path(), &["add", "staged"]);
        let mut app = app(dir.path(), None);
        app.git.message.insert("only staged");
        app.git_commit();
        assert!(app.git.menu.is_none());
        finish(&mut app);
        assert_eq!(
            text(dir.path(), &["ls-tree", "--name-only", "HEAD"]).unwrap(),
            "staged"
        );
        assert!(
            text(dir.path(), &["status", "--porcelain"])
                .unwrap()
                .contains("unstaged")
        );
    }

    #[test]
    fn confirmed_stage_and_commit_failure_retains_staged_changes_and_draft() {
        let dir = repo();
        std::fs::write(dir.path().join("note"), "new").unwrap();
        let hooks = dir.path().join("hooks");
        std::fs::create_dir(&hooks).unwrap();
        std::fs::write(hooks.join("pre-commit"), "#!/bin/sh\nexit 1\n").unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(
                hooks.join("pre-commit"),
                std::fs::Permissions::from_mode(0o755),
            )
            .unwrap();
        }
        git(
            dir.path(),
            &["config", "core.hooksPath", hooks.to_str().unwrap()],
        );
        let mut app = app(dir.path(), None);
        app.git.message.insert("retain me");
        app.git_commit();
        app.git_menu_choose(1);
        finish(&mut app);
        assert_eq!(app.git.message.text, "retain me");
        assert!(
            text(dir.path(), &["diff", "--cached"])
                .unwrap()
                .contains("+new")
        );
    }
    #[test]
    fn staged_and_unstaged_tabs_remain_distinct_and_reopening_refreshes_one_only() {
        let dir = repo();
        let path = dir.path().join("note");
        std::fs::write(&path, "head").unwrap();
        git(dir.path(), &["add", "."]);
        git(dir.path(), &["commit", "-m", "base"]);
        std::fs::write(&path, "index").unwrap();
        git(dir.path(), &["add", "."]);
        std::fs::write(&path, "disk").unwrap();
        let mut app = app(dir.path(), None);
        app.start_git(Operation::Diff("note".into(), true));
        finish(&mut app);
        let staged_id = app.tabs[1].id;
        app.start_git(Operation::Diff("note".into(), false));
        finish(&mut app);
        assert_eq!(app.tabs.len(), 3);
        assert_eq!(app.git.diff.as_ref().unwrap().new.concat(), "disk");
        app.activate_tab(1);
        assert_eq!(app.git.diff.as_ref().unwrap().new.concat(), "index");
        std::fs::write(&path, "later disk").unwrap();
        app.start_git(Operation::Diff("note".into(), false));
        finish(&mut app);
        assert_eq!(app.tabs.len(), 3);
        assert_eq!(app.git.diff.as_ref().unwrap().new.concat(), "later disk");
        app.activate_tab(1);
        assert_eq!(app.tabs[1].id, staged_id);
        assert_eq!(app.git.diff.as_ref().unwrap().new.concat(), "index");
        app.request_close_tab(1);
        assert_eq!(app.tabs.len(), 2);
        assert_eq!(app.git.diff.as_ref().unwrap().new.concat(), "later disk");
    }

    #[test]
    fn stage_all_confirmation_does_not_include_newly_staged_changes_without_review() {
        let dir = repo();
        std::fs::write(dir.path().join("one"), "one").unwrap();
        std::fs::write(dir.path().join("two"), "two").unwrap();
        let mut app = app(dir.path(), None);
        app.git.message.insert("draft");
        app.git_commit();
        git(dir.path(), &["add", "one"]);
        app.git_menu_choose(1);
        finish(&mut app);
        assert_eq!(app.git.message.text, "draft");
        assert_eq!(
            text(dir.path(), &["diff", "--cached", "--name-only"]).unwrap(),
            "one"
        );
        assert!(snapshot(dir.path()).unwrap().unborn);
    }

    fn git(root: &Path, args: &[&str]) {
        run(root, args).unwrap();
    }
    fn repo() -> tempfile::TempDir {
        let dir = tempfile::tempdir().unwrap();
        git(dir.path(), &["init", "-b", "main"]);
        git(dir.path(), &["config", "commit.gpgsign", "false"]);
        git(
            dir.path(),
            &["config", "core.hooksPath", "/nonexistent-qued-test-hooks"],
        );
        git(dir.path(), &["config", "user.name", "Test"]);
        git(
            dir.path(),
            &["config", "user.email", "test@example.invalid"],
        );
        dir
    }

    fn app(root: &Path, file: Option<&Path>) -> App {
        let mut app = App::new(file).unwrap();
        app.launch_root = root.canonicalize().unwrap();
        app.git.snapshot = Some(snapshot(root).unwrap());
        app.git.tab = SidebarTab::Git;
        app.focus = Focus::Files;
        app
    }

    #[test]
    fn repository_root_and_diff_paths_match_canonical_document_identity() {
        let dir = repo();
        let path = dir.path().join("note.md");
        std::fs::write(&path, "saved\n").unwrap();
        let document = Document::open(&path).unwrap();
        let current = snapshot(&dir.path().join(".")).unwrap();
        assert_eq!(current.root, dir.path().canonicalize().unwrap());
        assert_eq!(current.root.join("note.md"), document.path.clone().unwrap());
        let diff = load_diff(&current, Path::new("note.md"), false).unwrap();
        assert_eq!(diff.path, document.path.unwrap());
    }

    fn finish(app: &mut App) {
        let deadline = Instant::now() + Duration::from_secs(10);
        while app.git.job.is_some() {
            assert!(Instant::now() < deadline, "Git job did not finish");
            app.poll_git();
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    #[test]
    fn keys_focus_and_composer_are_contextual_in_both_profiles() {
        for profile in ["vscode", "emacs"] {
            let dir = repo();
            let mut app = app(dir.path(), None);
            app.bindings = crate::config::Bindings::load(profile).unwrap();
            app.git.tab = SidebarTab::Files;
            app.key(KeyEvent::new(
                KeyCode::Char('G'),
                KeyModifiers::CONTROL | KeyModifiers::SHIFT,
            ));
            assert!(app.sidebar_visible && app.git.tab == SidebarTab::Git);
            finish(&mut app);
            app.key(KeyEvent::new(KeyCode::F(6), KeyModifiers::NONE));
            assert!(app.git.area == Area::Composer);
            app.paste("界e\u{301}👩‍💻");
            app.key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE));
            app.key(KeyEvent::new(KeyCode::Char('b'), KeyModifiers::NONE));
            assert_eq!(app.git.message.text, "界e\u{301}👩‍💻\nb");
            assert!(app.document.text.is_empty() && app.composer.is_empty());
            app.key(KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE));
            assert!(app.git.area == Area::List);
            assert!(!app.git.message.text.is_empty());
            app.key(KeyEvent::new(KeyCode::F(6), KeyModifiers::NONE));
            app.key(KeyEvent::new(KeyCode::F(6), KeyModifiers::NONE));
            assert!(app.git.area == Area::Controls);
            app.key(KeyEvent::new(KeyCode::F(6), KeyModifiers::NONE));
            app.key(KeyEvent::new(KeyCode::Left, KeyModifiers::NONE));
            assert!(app.git.tab == SidebarTab::Files);
            app.command("/keys").unwrap();
            let keys = &app.messages.last().unwrap().text;
            assert!(
                keys.contains("Ctrl+Shift+G")
                    && keys.contains("Sidebar focus area")
                    && keys.contains("Refresh status")
                    && keys.contains("filename (diff)")
                    && keys.contains("Cancel is the default")
                    && keys.contains("visual-row navigation")
            );
        }
    }

    #[test]
    fn dirty_staging_and_branch_changes_are_blocked_and_headers_do_not_stage_all() {
        let dir = repo();
        let path = dir.path().join("note.md");
        std::fs::write(&path, "saved").unwrap();
        let mut app = app(dir.path(), Some(&path));
        app.document.insert("unsaved");
        app.git.selected = 2; // Staged header, Changes header, untracked file.
        app.sidebar_key(KeyEvent::new(KeyCode::Char(' '), KeyModifiers::NONE));
        assert!(app.git.job.is_none());
        assert!(app.status.contains("Save selected files"));
        app.start_git(Operation::Create("feature".into()));
        assert!(app.git.job.is_none());
        assert!(app.status.contains("Save unsaved buffers"));
        app.git.selected = 1;
        app.sidebar_key(KeyEvent::new(KeyCode::Char(' '), KeyModifiers::NONE));
        assert!(!app.git.changes_open && app.git.job.is_none());
        assert_eq!(std::fs::read_to_string(path).unwrap(), "saved");
    }

    #[test]
    fn selections_remain_within_one_section_and_unstage_never_changes_disk() {
        let dir = repo();
        for path in ["a", "b"] {
            std::fs::write(dir.path().join(path), "base").unwrap();
        }
        git(dir.path(), &["add", "."]);
        git(dir.path(), &["commit", "-m", "base"]);
        for path in ["a", "b"] {
            std::fs::write(dir.path().join(path), "staged").unwrap();
        }
        git(dir.path(), &["add", "."]);
        std::fs::write(dir.path().join("a"), "unstaged").unwrap();
        let mut app = app(dir.path(), None);
        app.git_select(1, false, false);
        app.git_select(2, true, false);
        assert_eq!(app.git.marked.len(), 2);
        app.git_select(4, true, false);
        assert_eq!(app.git.marked.len(), 1);
        app.git_stage(true, true);
        finish(&mut app);
        assert_eq!(
            std::fs::read_to_string(dir.path().join("a")).unwrap(),
            "unstaged"
        );
        assert!(
            !app.git
                .snapshot
                .as_ref()
                .unwrap()
                .changes
                .iter()
                .any(Change::staged)
        );
    }

    #[test]
    fn branch_switch_reloads_clean_tabs_and_preserves_undo_and_save_baselines() {
        let dir = repo();
        let path = dir.path().join("note");
        std::fs::write(&path, "main").unwrap();
        git(dir.path(), &["add", "."]);
        git(dir.path(), &["commit", "-m", "main"]);
        git(dir.path(), &["switch", "-c", "feature"]);
        std::fs::write(&path, "feature").unwrap();
        git(dir.path(), &["commit", "-am", "feature"]);
        git(dir.path(), &["switch", "main"]);
        let mut app = app(dir.path(), Some(&path));
        let id = app.tabs[app.active_tab].id;
        app.start_git(Operation::Switch("feature".into()));
        app.key(KeyEvent::new(KeyCode::Char('X'), KeyModifiers::NONE));
        assert_eq!(app.document.text, "main");
        finish(&mut app);
        assert_eq!(app.tabs[app.active_tab].id, id);
        assert_eq!(app.document.text, "feature");
        assert!(!app.document.unsaved_changes());
        app.document.undo();
        assert_eq!(app.document.text, "main");
        assert!(app.document.unsaved_changes());
        app.document.save(None).unwrap();
        assert_eq!(std::fs::read_to_string(path).unwrap(), "main");
    }

    #[test]
    fn read_only_diff_blocks_typing_paste_and_review_shortcuts() {
        let dir = repo();
        let mut app = app(dir.path(), None);
        app.git.diff = Some(Diff::between(
            "test".into(),
            dir.path().join("deleted"),
            "old\n",
            "new\n",
        ));
        app.focus = Focus::Editor;
        app.key(KeyEvent::new(KeyCode::Char('x'), KeyModifiers::NONE));
        app.paste("not editable");
        app.key(KeyEvent::new(KeyCode::Enter, KeyModifiers::CONTROL));
        assert!(app.document.text.is_empty() && app.git.diff.is_some());
        app.key(KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE));
        assert!(app.git.diff.is_none() && app.focus == Focus::Files);
    }

    #[test]
    fn local_remote_sync_fast_forwards_and_stops_on_divergence() {
        let dir = repo();
        let bare = tempfile::tempdir().unwrap();
        git(bare.path(), &["init", "--bare", "-b", "main"]);
        std::fs::write(dir.path().join("note"), "base").unwrap();
        git(dir.path(), &["add", "."]);
        git(dir.path(), &["commit", "-m", "base"]);
        git(
            dir.path(),
            &["remote", "add", "origin", bare.path().to_str().unwrap()],
        );
        execute(dir.path(), &Operation::Publish("origin".into())).unwrap();
        let peer = tempfile::tempdir().unwrap();
        git(
            dir.path(),
            &[
                "clone",
                bare.path().to_str().unwrap(),
                peer.path().to_str().unwrap(),
            ],
        );
        git(peer.path(), &["config", "user.name", "Test"]);
        git(
            peer.path(),
            &["config", "user.email", "test@example.invalid"],
        );
        std::fs::write(peer.path().join("note"), "remote").unwrap();
        git(peer.path(), &["commit", "-am", "remote"]);
        git(peer.path(), &["push"]);
        execute(dir.path(), &Operation::Fetch).unwrap();
        assert_eq!(snapshot(dir.path()).unwrap().behind, 1);
        assert_eq!(
            std::fs::read_to_string(dir.path().join("note")).unwrap(),
            "base"
        );
        execute(dir.path(), &Operation::Sync).unwrap();
        assert_eq!(
            std::fs::read_to_string(dir.path().join("note")).unwrap(),
            "remote"
        );
        std::fs::write(dir.path().join("local"), "local").unwrap();
        git(dir.path(), &["add", "."]);
        git(dir.path(), &["commit", "-m", "local"]);
        std::fs::write(peer.path().join("other"), "other").unwrap();
        git(peer.path(), &["add", "."]);
        git(peer.path(), &["commit", "-m", "other"]);
        git(peer.path(), &["push"]);
        let head = text(dir.path(), &["rev-parse", "HEAD"]).unwrap();
        let result = execute(dir.path(), &Operation::Sync);
        assert!(result.unwrap_err().to_string().contains("diverged"));
        assert_eq!(text(dir.path(), &["rev-parse", "HEAD"]).unwrap(), head);
        assert!(!dir.path().join("other").exists());
        let state = snapshot(dir.path()).unwrap();
        assert_eq!((state.ahead, state.behind), (1, 1));
        // User Git defaults must not turn the UI's Push into a force/mirror push.
        git(
            dir.path(),
            &["config", "remote.origin.push", "+HEAD:refs/heads/main"],
        );
        git(dir.path(), &["config", "remote.origin.mirror", "true"]);
        assert!(execute(dir.path(), &Operation::Push).is_err());
        assert_eq!(
            text(bare.path(), &["rev-parse", "main"]).unwrap(),
            text(peer.path(), &["rev-parse", "HEAD"]).unwrap()
        );
    }

    #[test]
    fn user_action_queues_behind_refresh_and_quit_waits_for_it() {
        let dir = repo();
        std::fs::write(dir.path().join("note"), "saved").unwrap();
        let mut app = app(dir.path(), None);
        app.start_git(Operation::Refresh);
        app.start_git(Operation::Stage(vec!["note".into()]));
        assert!(matches!(app.git.queued, Some(Operation::Stage(_))));
        app.request(crate::app::Pending::Quit);
        assert!(!app.quit && app.pending.is_none());
        finish(&mut app);
        assert!(app.git.snapshot.as_ref().unwrap().changes[0].staged());
        assert!(!app.git_mutating());
    }

    #[test]
    fn files_f5_still_refreshes_the_tree_and_git_status() {
        let dir = repo();
        let mut app = app(dir.path(), None);
        app.explorer =
            Some(crate::explorer::Explorer::load_sidebar(dir.path().to_owned()).unwrap());
        app.git.tab = SidebarTab::Files;
        std::fs::write(dir.path().join("new.md"), "new").unwrap();
        app.key(KeyEvent::new(KeyCode::F(5), KeyModifiers::NONE));
        assert!(
            app.explorer
                .as_ref()
                .unwrap()
                .entries
                .iter()
                .any(|entry| entry.name == "new.md")
        );
        finish(&mut app);
        assert_eq!(
            app.git.snapshot.as_ref().unwrap().changes[0].path,
            Path::new("new.md")
        );
    }

    #[test]
    fn complete_diff_reads_head_index_and_disk_independently_and_handles_renames() {
        let dir = repo();
        let name = PathBuf::from("note.md");
        let original = (0..30)
            .map(|i| format!("unchanged {i}\n"))
            .collect::<String>();
        std::fs::write(dir.path().join(&name), &original).unwrap();
        git(dir.path(), &["add", "."]);
        git(dir.path(), &["commit", "-m", "base"]);
        let staged = original.replace("unchanged 15", "staged 15");
        std::fs::write(dir.path().join(&name), &staged).unwrap();
        git(dir.path(), &["add", "."]);
        let saved = staged.replace("unchanged 25", "saved 25");
        std::fs::write(dir.path().join(&name), &saved).unwrap();
        let current = snapshot(dir.path()).unwrap();
        let a = load_diff(&current, &name, true).unwrap();
        assert_eq!(a.old.concat(), original);
        assert_eq!(a.new.concat(), staged);
        let b = load_diff(&current, &name, false).unwrap();
        assert_eq!(b.old.concat(), staged);
        assert_eq!(b.new.concat(), saved);
        assert_eq!(b.rows.len(), 30);
        std::fs::write(dir.path().join(&name), "late edit").unwrap();
        assert_eq!(b.new.concat(), saved); // Immutable even after another save.
        std::fs::write(dir.path().join(&name), &staged).unwrap();
        git(dir.path(), &["mv", "--", "note.md", "-new [note].md"]);
        let renamed = load_diff(
            &snapshot(dir.path()).unwrap(),
            Path::new("-new [note].md"),
            true,
        )
        .unwrap();
        assert_eq!(renamed.old.concat(), original);
        assert_eq!(renamed.new.concat(), staged);
    }

    #[test]
    fn complete_diff_falls_back_for_binary_symlink_and_large_files() {
        let dir = repo();
        std::fs::write(dir.path().join("binary"), b"a\0b").unwrap();
        std::fs::write(
            dir.path().join("large"),
            vec![b'x'; crate::git_diff::MAX_DETAIL_BYTES + 1],
        )
        .unwrap();
        let current = snapshot(dir.path()).unwrap();
        assert!(
            load_diff(&current, Path::new("binary"), false)
                .unwrap()
                .summary
                .unwrap()
                .contains("Binary")
        );
        assert!(
            load_diff(&current, Path::new("large"), false)
                .unwrap()
                .summary
                .unwrap()
                .contains("large")
        );
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink("binary", dir.path().join("link")).unwrap();
            assert!(
                load_diff(&snapshot(dir.path()).unwrap(), Path::new("link"), false)
                    .unwrap()
                    .summary
                    .unwrap()
                    .contains("Symbolic")
            );
        }
    }

    #[test]
    fn porcelain_preserves_paths_renames_and_conflicts() {
        let changes =
            parse_status(b"MM  spaces \0R  new\nname\0old name\0AA conflict\0?? -[literal]\0")
                .unwrap();
        assert_eq!(changes[0].path, PathBuf::from(" spaces "));
        assert!(changes[0].staged() && changes[0].unstaged());
        assert_eq!(changes[1].original.as_deref(), Some(Path::new("old name")));
        assert!(changes[2].conflict && !changes[2].staged());
        assert!(parse_status(b" M ../escape\0").is_err());
    }

    #[cfg(unix)]
    #[test]
    fn timeout_kills_git_hook_group_and_bounds_output() {
        let dir = repo();
        let start = Instant::now();
        let args = ["-c", "alias.wait=!sleep 5", "wait"].map(OsString::from);
        let error =
            command_with_timeout(dir.path(), &args, Duration::from_millis(100)).unwrap_err();
        assert!(error.to_string().contains("timed out"));
        assert!(start.elapsed() < Duration::from_secs(2));
        assert_eq!(
            read_bounded(std::io::Cursor::new(vec![b'x'; OUTPUT_LIMIT + 8192]))
                .unwrap()
                .len(),
            OUTPUT_LIMIT + 1
        );
    }

    #[cfg(unix)]
    #[test]
    fn failed_commit_keeps_draft_and_staged_content() {
        use std::os::unix::fs::PermissionsExt;
        let dir = repo();
        std::fs::write(dir.path().join("note"), "saved").unwrap();
        git(dir.path(), &["add", "."]);
        let hooks = dir.path().join("hooks");
        std::fs::create_dir(&hooks).unwrap();
        let hook = hooks.join("pre-commit");
        std::fs::write(&hook, "#!/bin/sh\nexit 1\n").unwrap();
        std::fs::set_permissions(&hook, std::fs::Permissions::from_mode(0o700)).unwrap();
        git(
            dir.path(),
            &["config", "core.hooksPath", hooks.to_str().unwrap()],
        );
        let mut app = app(dir.path(), None);
        app.git.message.insert("Keep this draft");
        app.git_commit();
        finish(&mut app);
        assert_eq!(app.git.message.text, "Keep this draft");
        assert!(app.git.snapshot.as_ref().unwrap().changes[0].staged());
        assert!(text(dir.path(), &["rev-parse", "--verify", "HEAD"]).is_err());
    }

    #[test]
    fn unborn_stage_unstage_and_commit_use_literal_paths() {
        let dir = repo();
        let path = PathBuf::from("-[note] .md");
        std::fs::write(dir.path().join(&path), "hello\n").unwrap();
        execute(dir.path(), &Operation::Stage(vec![path.clone()])).unwrap();
        assert!(snapshot(dir.path()).unwrap().changes[0].staged());
        std::fs::write(dir.path().join(&path), "edited after staging\n").unwrap();
        execute(dir.path(), &Operation::Unstage(vec![path.clone()])).unwrap();
        assert_eq!(snapshot(dir.path()).unwrap().changes[0].index, '?');
        assert_eq!(
            std::fs::read_to_string(dir.path().join(&path)).unwrap(),
            "edited after staging\n"
        );
        execute(dir.path(), &Operation::Stage(vec![path.clone()])).unwrap();
        execute(dir.path(), &Operation::Commit("First\n\nBody".into())).unwrap();
        assert!(snapshot(dir.path()).unwrap().changes.is_empty());
        std::fs::write(dir.path().join(&path), "changed\n").unwrap();
        execute(dir.path(), &Operation::Stage(vec![path.clone()])).unwrap();
        std::fs::write(dir.path().join(&path), "unstaged\n").unwrap();
        let staged = execute(dir.path(), &Operation::Diff(path.clone(), true))
            .unwrap()
            .unwrap();
        assert!(staged.text.contains("+changed") && !staged.text.contains("+unstaged"));
        execute(dir.path(), &Operation::Unstage(vec![path])).unwrap();
        assert!(!snapshot(dir.path()).unwrap().changes[0].staged());
    }

    #[test]
    fn subdirectory_discovers_whole_repository_and_branch_switch_is_safe() {
        let dir = repo();
        std::fs::create_dir(dir.path().join("sub")).unwrap();
        std::fs::write(dir.path().join("file"), "base").unwrap();
        git(dir.path(), &["add", "."]);
        git(dir.path(), &["commit", "-m", "base"]);
        execute(dir.path(), &Operation::Create("feature".into())).unwrap();
        std::fs::write(dir.path().join("file"), "feature").unwrap();
        git(dir.path(), &["commit", "-am", "feature"]);
        execute(dir.path(), &Operation::Switch("main".into())).unwrap();
        std::fs::write(dir.path().join("file"), "local").unwrap();
        assert!(execute(dir.path(), &Operation::Switch("feature".into())).is_err());
        assert_eq!(
            std::fs::read_to_string(dir.path().join("file")).unwrap(),
            "local"
        );
        assert_eq!(snapshot(&dir.path().join("sub")).unwrap().changes.len(), 1);
    }
}
