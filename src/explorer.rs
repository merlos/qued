//! Launch-rooted lazy tree and user-initiated file operations.
//! File clipboard state is intentionally independent of the text clipboard.
use anyhow::{Context, Result, bail};
use cap_std::{ambient_authority, fs::Dir};
use std::{
    collections::{BTreeMap, BTreeSet},
    io,
    path::{Component, Path, PathBuf},
};

pub const KEYS: &[(&str, &str, &str)] = &[
    (
        "navigate",
        "Up / Down / Home / End / PageUp / PageDown",
        "Move between visible entries.",
    ),
    (
        "expand",
        "Right",
        "Expand a folder or select its first child.",
    ),
    (
        "collapse / parent",
        "Left / Backspace",
        "Collapse a folder or select its parent.",
    ),
    (
        "open / toggle",
        "Enter",
        "Open the current file or toggle a folder.",
    ),
    (
        "range selection",
        "Shift+Up / Shift+Down",
        "Extend selection across visible entries.",
    ),
    (
        "toggle selection",
        "Ctrl+Space",
        "Toggle the current entry.",
    ),
    ("select all", "Ctrl+A", "Select all visible entries."),
    (
        "copy / cut / paste",
        "Ctrl+C / Ctrl+X / Ctrl+V",
        "Use the separate internal file clipboard.",
    ),
    (
        "duplicate",
        "Ctrl+D",
        "Create a uniquely named sibling copy.",
    ),
    ("rename", "F2", "Rename one selected entry."),
    (
        "delete",
        "Delete",
        "Confirm permanent recursive deletion; Cancel is default.",
    ),
    ("new folder", "Ctrl+Shift+N", "Enter a new folder name."),
    ("refresh", "F5", "Refresh the tree and Git badges."),
    (
        "context menu",
        "Shift+F10 / right-click",
        "Open file actions; arrows/Enter choose, Escape closes.",
    ),
    (
        "clear / leave",
        "Escape",
        "Clear multi-selection, otherwise focus the editor.",
    ),
    (
        "mouse selection",
        "Click / Ctrl+click / Shift+click",
        "Select one, toggle, or select a range.",
    ),
    (
        "mouse open / expand",
        "Double-click / click folder arrow",
        "Open a file or toggle folder expansion.",
    ),
    (
        "mouse scroll",
        "Wheel",
        "Scroll the tree without changing selection.",
    ),
];

pub struct Entry {
    pub path: PathBuf,
    pub name: String,
    pub directory: bool,
    pub depth: usize,
}

pub struct Explorer {
    pub path: PathBuf,
    pub entries: Vec<Entry>,
    pub selected: usize,
    pub scroll: usize,
    pub expanded: BTreeSet<PathBuf>,
    pub marked: BTreeSet<PathBuf>,
    pub anchor: Option<PathBuf>,
    pub follow_selection: bool,
    children: BTreeMap<PathBuf, Vec<Entry>>,
}

impl Explorer {
    pub fn load(path: PathBuf) -> Result<Self> {
        Self::load_sidebar(path)
    }

    pub fn load_sidebar(path: PathBuf) -> Result<Self> {
        let path = path.canonicalize()?;
        let children = read_children(&path, &path)?;
        let mut tree = Self {
            path: path.clone(),
            entries: vec![],
            selected: 0,
            scroll: 0,
            expanded: BTreeSet::new(),
            marked: BTreeSet::new(),
            anchor: None,
            follow_selection: true,
            children: BTreeMap::from([(path, children)]),
        };
        tree.rebuild(None);
        Ok(tree)
    }

    fn rebuild(&mut self, selected: Option<PathBuf>) {
        fn append(tree: &Explorer, parent: &Path, depth: usize, out: &mut Vec<Entry>) {
            if let Some(children) = tree.children.get(parent) {
                for child in children {
                    out.push(Entry {
                        path: child.path.clone(),
                        name: child.name.clone(),
                        directory: child.directory,
                        depth,
                    });
                    if tree.expanded.contains(&child.path) {
                        append(tree, &child.path, depth + 1, out);
                    }
                }
            }
        }
        let mut entries = vec![];
        append(self, &self.path, 0, &mut entries);
        self.entries = entries;
        self.follow_selection = true;
        self.selected = selected
            .and_then(|path| self.entries.iter().position(|e| e.path == path))
            .unwrap_or(self.selected)
            .min(self.entries.len().saturating_sub(1));
        // Collapsed or removed entries must never remain invisible operation targets.
        self.marked
            .retain(|path| self.entries.iter().any(|e| &e.path == path));
        if self
            .anchor
            .as_ref()
            .is_some_and(|path| !self.entries.iter().any(|e| &e.path == path))
        {
            self.anchor = None;
        }
    }

    pub fn current(&self) -> Option<&Entry> {
        self.entries.get(self.selected)
    }

    pub fn expand(&mut self) -> Result<()> {
        let Some(entry) = self.current().filter(|e| e.directory) else {
            return Ok(());
        };
        let path = entry.path.clone();
        if self.expanded.contains(&path) {
            if self
                .entries
                .get(self.selected + 1)
                .is_some_and(|e| e.path.starts_with(&path))
            {
                self.select(self.selected + 1, false, false);
            }
        } else {
            // Reload on expansion, not on every render.
            self.children
                .insert(path.clone(), read_children(&self.path, &path)?);
            self.expanded.insert(path.clone());
            self.rebuild(Some(path));
        }
        Ok(())
    }

    pub fn collapse(&mut self) {
        let Some(entry) = self.current() else { return };
        let path = entry.path.clone();
        if self.expanded.remove(&path) {
            self.rebuild(Some(path));
        } else if let Some(parent) = path.parent()
            && let Some(index) = self.entries.iter().position(|e| e.path == parent)
        {
            self.select(index, false, false);
        }
    }

    pub fn toggle(&mut self) -> Result<()> {
        if self
            .current()
            .is_some_and(|e| self.expanded.contains(&e.path))
        {
            self.collapse();
            Ok(())
        } else {
            self.expand()
        }
    }

    pub fn refresh(&mut self) -> Result<()> {
        let selected = self.current().map(|e| e.path.clone());
        let mut children =
            BTreeMap::from([(self.path.clone(), read_children(&self.path, &self.path)?)]);
        for path in &self.expanded {
            if let Ok(entries) = read_children(&self.path, path) {
                children.insert(path.clone(), entries);
            }
        }
        self.expanded.retain(|path| children.contains_key(path));
        self.children = children;
        self.rebuild(selected);
        Ok(())
    }

    pub fn reveal(&mut self, path: &Path) -> Result<()> {
        let mut parents = vec![];
        let mut parent = path.parent();
        while let Some(p) = parent {
            if p == self.path {
                break;
            }
            if !p.starts_with(&self.path) {
                bail!("Outside the file tree");
            }
            parents.push(p.to_path_buf());
            parent = p.parent();
        }
        for parent in parents.into_iter().rev() {
            self.children
                .insert(parent.clone(), read_children(&self.path, &parent)?);
            self.expanded.insert(parent);
        }
        self.rebuild(Some(path.to_path_buf()));
        Ok(())
    }

    pub fn select(&mut self, index: usize, range: bool, toggle: bool) {
        let Some(next) = self.entries.get(index).map(|e| e.path.clone()) else {
            return;
        };
        let old = self.current().map(|e| e.path.clone());
        if range {
            let anchor = self
                .anchor
                .get_or_insert_with(|| old.unwrap_or(next.clone()))
                .clone();
            let start = self
                .entries
                .iter()
                .position(|e| e.path == anchor)
                .unwrap_or(index);
            self.marked = self.entries[start.min(index)..=start.max(index)]
                .iter()
                .map(|e| e.path.clone())
                .collect();
        } else if toggle {
            if !self.marked.remove(&next) {
                self.marked.insert(next.clone());
            }
            self.anchor = Some(next);
        } else {
            self.marked.clear();
            self.anchor = Some(next);
        }
        self.selected = index;
        self.follow_selection = true;
    }

    pub fn targets(&self) -> Vec<PathBuf> {
        let paths = if self.marked.is_empty() {
            self.current()
                .map(|e| vec![e.path.clone()])
                .unwrap_or_default()
        } else {
            self.marked.iter().cloned().collect()
        };
        // A selected folder already includes all selected descendants.
        paths
            .iter()
            .filter(|p| !paths.iter().any(|a| a != *p && p.starts_with(a)))
            .cloned()
            .collect()
    }

    pub fn destination(&self) -> PathBuf {
        self.current()
            .map(|e| {
                if e.directory {
                    e.path.clone()
                } else {
                    e.path.parent().unwrap_or(&self.path).to_path_buf()
                }
            })
            .unwrap_or_else(|| self.path.clone())
    }
}

fn read_children(root: &Path, path: &Path) -> Result<Vec<Entry>> {
    let dir = Dir::open_ambient_dir(root, ambient_authority())?;
    let relative = path.strip_prefix(root)?;
    // Never expand a symlink, including a directory replaced since the previous listing.
    let mut prefix = PathBuf::new();
    for component in relative.components() {
        if !matches!(component, Component::Normal(_)) {
            bail!("Invalid tree path");
        }
        prefix.push(component);
        if dir.symlink_metadata(&prefix)?.file_type().is_symlink() {
            bail!("Cannot expand a symbolic link");
        }
    }
    let mut entries = vec![];
    for entry in dir.read_dir(if relative.as_os_str().is_empty() {
        Path::new(".")
    } else {
        relative
    })? {
        let entry = entry?;
        entries.push(Entry {
            path: path.join(entry.file_name()),
            name: entry.file_name().to_string_lossy().into(),
            directory: entry.file_type()?.is_dir(),
            depth: 0,
        });
    }
    entries.sort_by(|a, b| {
        b.directory
            .cmp(&a.directory)
            .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
            .then_with(|| a.name.cmp(&b.name))
    });
    Ok(entries)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    Open,
    Toggle,
    Copy,
    Cut,
    Paste,
    Duplicate,
    Rename,
    Delete,
    NewFile,
    NewFolder,
    Refresh,
}

impl Action {
    pub const ALL: [Self; 11] = [
        Self::Open,
        Self::Toggle,
        Self::Copy,
        Self::Cut,
        Self::Paste,
        Self::Duplicate,
        Self::Rename,
        Self::Delete,
        Self::NewFile,
        Self::NewFolder,
        Self::Refresh,
    ];
    pub fn label(self) -> &'static str {
        match self {
            Self::Open => "Open                    Enter",
            Self::Toggle => "Expand / collapse       Left/Right",
            Self::Copy => "Copy                    Ctrl+C",
            Self::Cut => "Cut                     Ctrl+X",
            Self::Paste => "Paste                   Ctrl+V",
            Self::Duplicate => "Duplicate               Ctrl+D",
            Self::Rename => "Rename…                 F2",
            Self::Delete => "Delete permanently…     Delete",
            Self::NewFile => "New file…",
            Self::NewFolder => "New folder…             Ctrl+Shift+N",
            Self::Refresh => "Refresh                 F5",
        }
    }
}

pub struct Menu {
    pub x: u16,
    pub y: u16,
    pub selected: usize,
    pub scroll: usize,
}

pub struct Prompt {
    pub action: Action,
    pub paths: Vec<PathBuf>,
    pub input: crate::document::Document,
    pub confirm: bool,
    pub expected: BTreeMap<PathBuf, Stamp>,
}

#[derive(Clone)]
pub struct Clipboard {
    pub paths: Vec<PathBuf>,
    pub cut: bool,
    pub expected: BTreeMap<PathBuf, Stamp>,
}

pub struct Operation {
    pub root: PathBuf,
    pub action: Action,
    pub paths: Vec<PathBuf>,
    pub destination: PathBuf,
    pub name: String,
    pub cut: bool,
    pub expected: BTreeMap<PathBuf, Stamp>,
}

#[derive(Default)]
pub struct Outcome {
    pub moved: Vec<(PathBuf, PathBuf)>,
    pub deleted: Vec<PathBuf>,
    pub created: Vec<PathBuf>,
    pub error: Option<String>,
}

impl Operation {
    pub fn run(self) -> Outcome {
        let mut outcome = Outcome::default();
        if let Err(error) = self.run_inner(&mut outcome) {
            outcome.error = Some(format!("{error:#}"));
        }
        outcome
    }

    fn run_inner(&self, out: &mut Outcome) -> Result<()> {
        let dir = Dir::open_ambient_dir(&self.root, ambient_authority())?;
        let relative = |path: &Path| -> Result<PathBuf> {
            let relative = path
                .strip_prefix(&self.root)
                .context("Outside the launch directory")?;
            if relative.as_os_str().is_empty()
                || relative
                    .components()
                    .any(|c| !matches!(c, Component::Normal(_)))
            {
                bail!("Invalid operation path");
            }
            // Intermediate symlinks are not file-management destinations.
            let mut prefix = PathBuf::new();
            let parts = relative.components().collect::<Vec<_>>();
            for part in &parts[..parts.len() - 1] {
                prefix.push(part);
                if dir.symlink_metadata(&prefix)?.file_type().is_symlink() {
                    bail!("Cannot operate through a symbolic link");
                }
            }
            Ok(relative.to_path_buf())
        };
        if matches!(
            self.action,
            Action::NewFile | Action::NewFolder | Action::Rename
        ) {
            validate_name(&self.name)?;
        }
        if matches!(self.action, Action::NewFile | Action::NewFolder) {
            let target = self.destination.join(&self.name);
            let rel = relative(&target)?;
            if self.action == Action::NewFolder {
                dir.create_dir(&rel)?;
            } else {
                dir.open_with(
                    &rel,
                    cap_std::fs::OpenOptions::new().write(true).create_new(true),
                )?;
            }
            out.created.push(target);
            return Ok(());
        }
        // Validate all targets/collisions before starting a batch.
        let mut pairs = vec![];
        let mut destinations = BTreeSet::new();
        for path in &self.paths {
            let src = relative(path)?;
            let stamp = Stamp::from(
                &dir.symlink_metadata(&src)
                    .context("Source no longer exists")?,
            );
            if self
                .expected
                .get(path)
                .is_some_and(|expected| expected != &stamp)
            {
                bail!(
                    "Source changed since selection; select/copy it again: {}",
                    path.display()
                );
            }
            if self.action == Action::Delete {
                pairs.push((path.clone(), src, None));
                continue;
            }
            let dest = match self.action {
                Action::Rename => path.with_file_name(&self.name),
                Action::Duplicate => unique_copy(&dir, &self.root, path)?,
                _ => self
                    .destination
                    .join(path.file_name().context("Missing filename")?),
            };
            let dst = relative(&dest)?;
            if dest == *path || dest.starts_with(path) {
                bail!("Cannot copy or move a folder into itself");
            }
            match dir.symlink_metadata(&dst) {
                Ok(_) => bail!("Destination already exists: {}", dest.display()),
                Err(e) if e.kind() == io::ErrorKind::NotFound => {}
                Err(e) => return Err(e.into()),
            }
            if !destinations.insert(dest.clone()) {
                bail!("Duplicate destination in selection");
            }
            pairs.push((path.clone(), src, Some((dest, dst))));
        }
        for (path, src, destination) in pairs {
            let stamp = Stamp::from(&dir.symlink_metadata(&src)?);
            if self
                .expected
                .get(&path)
                .is_some_and(|expected| expected != &stamp)
            {
                bail!("Source changed before operation: {}", path.display());
            }
            if let Some((dest, dst)) = destination {
                let before = fingerprint(&dir, &src, 0)?;
                // Exclusive creation at every level prevents accidental replacement.
                if let Err(error) = copy_entry(&dir, &src, &dst, 0) {
                    if dir.symlink_metadata(&dst).is_ok() {
                        out.created.push(dest);
                    }
                    return Err(error
                        .context("Copy failed; source retained, destination may be incomplete"));
                }
                if self.cut || self.action == Action::Rename {
                    if fingerprint(&dir, &src, 0)? != before {
                        out.created.push(dest);
                        bail!("Source changed during copy; both copies retained");
                    }
                    if let Err(error) = remove_entry(&dir, &src) {
                        out.created.push(dest);
                        return Err(error.context(
                            "Copy completed but source removal failed; both copies retained",
                        ));
                    }
                    out.moved.push((path, dest));
                } else {
                    out.created.push(dest);
                }
            } else {
                remove_entry(&dir, &src)?;
                out.deleted.push(path);
            }
        }
        Ok(())
    }
}

pub fn validate_name(name: &str) -> Result<()> {
    if name.trim().is_empty()
        || name == "."
        || name == ".."
        || name.contains(['/', '\\', '\0'])
        || name.chars().any(char::is_control)
    {
        bail!("Enter a filename, not a path");
    }
    Ok(())
}

fn unique_copy(dir: &Dir, root: &Path, path: &Path) -> Result<PathBuf> {
    let stem = path
        .file_stem()
        .context("Missing filename")?
        .to_string_lossy();
    let extension = if dir.symlink_metadata(path.strip_prefix(root)?)?.is_dir() {
        String::new()
    } else {
        path.extension()
            .map(|e| format!(".{}", e.to_string_lossy()))
            .unwrap_or_default()
    };
    let stem = if extension.is_empty() {
        path.file_name().unwrap().to_string_lossy()
    } else {
        stem
    };
    for n in 1..=10_000 {
        let suffix = if n == 1 {
            " copy".into()
        } else {
            format!(" copy {n}")
        };
        let dest = path.with_file_name(format!("{stem}{suffix}{extension}"));
        match dir.symlink_metadata(dest.strip_prefix(root)?) {
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(dest),
            Err(e) => return Err(e.into()),
            Ok(_) => {}
        }
    }
    bail!("No available duplicate filename")
}

fn copy_entry(dir: &Dir, src: &Path, dst: &Path, depth: usize) -> Result<()> {
    if depth > 128 {
        bail!("Folder nesting exceeds 128 levels");
    }
    let meta = dir.symlink_metadata(src)?;
    // Refuse rather than dereference symlinks or special files.
    if meta.file_type().is_symlink() || !(meta.is_file() || meta.is_dir()) {
        bail!("Copy/move of symbolic links or special files is not supported");
    }
    if meta.is_dir() {
        dir.create_dir(dst)?;
        for entry in dir.read_dir(src)? {
            let name = entry?.file_name();
            copy_entry(dir, &src.join(&name), &dst.join(&name), depth + 1)?;
        }
        dir.set_permissions(dst, meta.permissions())?;
        Ok(())
    } else {
        let mut output = dir.open_with(
            dst,
            cap_std::fs::OpenOptions::new().write(true).create_new(true),
        )?;
        let mut input = dir.open(src)?;
        io::copy(&mut input, &mut output)?;
        output.sync_all()?;
        output.set_permissions(meta.permissions())?;
        Ok(())
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Stamp {
    len: u64,
    modified: Option<cap_std::time::SystemTime>,
    directory: bool,
    symlink: bool,
    #[cfg(unix)]
    identity: (u64, u64),
}

impl Stamp {
    fn from(meta: &cap_std::fs::Metadata) -> Self {
        Self {
            len: meta.len(),
            modified: meta.modified().ok(),
            directory: meta.is_dir(),
            symlink: meta.file_type().is_symlink(),
            #[cfg(unix)]
            identity: {
                use cap_std::fs::MetadataExt;
                (meta.dev(), meta.ino())
            },
        }
    }
}

fn capture(root: &Path, paths: &[PathBuf]) -> Result<BTreeMap<PathBuf, Stamp>> {
    let dir = Dir::open_ambient_dir(root, ambient_authority())?;
    paths
        .iter()
        .map(|path| {
            Ok((
                path.clone(),
                Stamp::from(&dir.symlink_metadata(path.strip_prefix(root)?)?),
            ))
        })
        .collect()
}

fn fingerprint(dir: &Dir, path: &Path, depth: usize) -> Result<BTreeMap<PathBuf, Stamp>> {
    if depth > 128 {
        bail!("Folder nesting exceeds 128 levels");
    }
    let meta = dir.symlink_metadata(path)?;
    let mut result = BTreeMap::from([(path.to_path_buf(), Stamp::from(&meta))]);
    if meta.is_dir() && !meta.file_type().is_symlink() {
        for entry in dir.read_dir(path)? {
            result.extend(fingerprint(dir, &path.join(entry?.file_name()), depth + 1)?);
        }
    }
    Ok(result)
}

fn remove_entry(dir: &Dir, path: &Path) -> Result<()> {
    let meta = dir.symlink_metadata(path)?;
    if meta.is_dir() && !meta.file_type().is_symlink() {
        dir.remove_dir_all(path)?;
    } else {
        dir.remove_file(path)?;
    }
    Ok(())
}

use crate::app::{App, Focus, Level};
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers, MouseButton, MouseEvent, MouseEventKind};

impl App {
    pub(crate) fn explorer_key(&mut self, key: KeyEvent) {
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        let shift = key.modifiers.contains(KeyModifiers::SHIFT);
        let action = match key.code {
            KeyCode::Char('c') if ctrl => Some(Action::Copy),
            KeyCode::Char('x') if ctrl => Some(Action::Cut),
            KeyCode::Char('v') if ctrl => Some(Action::Paste),
            KeyCode::Char('d') if ctrl => Some(Action::Duplicate),
            KeyCode::Char('n' | 'N') if ctrl && shift => Some(Action::NewFolder),
            KeyCode::F(2) => Some(Action::Rename),
            KeyCode::Delete => Some(Action::Delete),
            KeyCode::F(5) => Some(Action::Refresh),
            KeyCode::Enter => Some(Action::Open),
            _ => None,
        };
        if let Some(action) = action {
            self.file_action(action);
            return;
        }
        let Some(tree) = &mut self.explorer else {
            return;
        };
        let index = match key.code {
            KeyCode::Up => Some(tree.selected.saturating_sub(1)),
            KeyCode::Down => Some((tree.selected + 1).min(tree.entries.len().saturating_sub(1))),
            KeyCode::Home => Some(0),
            KeyCode::End => Some(tree.entries.len().saturating_sub(1)),
            KeyCode::PageUp => Some(tree.selected.saturating_sub(10)),
            KeyCode::PageDown => {
                Some((tree.selected + 10).min(tree.entries.len().saturating_sub(1)))
            }
            _ => None,
        };
        if let Some(index) = index {
            tree.select(index, shift, false);
        } else {
            match key.code {
                KeyCode::Right => {
                    if let Err(error) = tree.expand() {
                        self.notify(Level::Error, format!("{error:#}"));
                    }
                }
                KeyCode::Left | KeyCode::Backspace => tree.collapse(),
                KeyCode::Char('a') if ctrl => {
                    tree.marked = tree.entries.iter().map(|e| e.path.clone()).collect();
                }
                KeyCode::Char(' ') if ctrl => tree.select(tree.selected, false, true),
                KeyCode::Esc => {
                    if tree.marked.is_empty() {
                        self.focus = Focus::Editor;
                    } else {
                        tree.marked.clear();
                        tree.anchor = None;
                    }
                }
                KeyCode::F(10) if shift => {
                    self.file_menu = Some(Menu {
                        x: self.sidebar_area.x + 1,
                        y: self.sidebar_area.y + 2,
                        selected: 0,
                        scroll: 0,
                    })
                }
                _ => {}
            }
        }
    }

    pub fn file_action_enabled(&self, action: Action) -> bool {
        if self.file_job.is_some() || self.git_mutating() {
            return false;
        }
        let Some(tree) = &self.explorer else {
            return false;
        };
        match action {
            Action::Open => tree.current().is_some(),
            Action::Toggle => tree.current().is_some_and(|e| e.directory),
            Action::Rename => tree.targets().len() == 1,
            Action::Copy | Action::Cut | Action::Duplicate | Action::Delete => {
                !tree.targets().is_empty()
            }
            Action::Paste => self
                .file_clipboard
                .as_ref()
                .is_some_and(|c| !c.paths.is_empty()),
            _ => true,
        }
    }

    pub(crate) fn file_action(&mut self, action: Action) {
        self.file_menu = None;
        if !self.file_action_enabled(action) {
            return;
        }
        if matches!(action, Action::Open) {
            self.explorer_enter();
            return;
        }
        if matches!(action, Action::Toggle | Action::Refresh) {
            let tree = self.explorer.as_mut().unwrap();
            let result = if action == Action::Toggle {
                tree.toggle()
            } else {
                tree.refresh()
            };
            if let Err(error) = result {
                self.notify(Level::Error, format!("{error:#}"));
            } else if action == Action::Refresh {
                self.refresh_git_status();
                self.notify(Level::Success, "File tree refreshed");
            }
            return;
        }
        let tree = self.explorer.as_ref().unwrap();
        let paths = tree.targets();
        if matches!(action, Action::Copy | Action::Cut) {
            let expected = match capture(&self.launch_root, &paths) {
                Ok(expected) => expected,
                Err(error) => {
                    self.notify(Level::Error, format!("{error:#}"));
                    return;
                }
            };
            self.file_clipboard = Some(Clipboard {
                paths,
                cut: action == Action::Cut,
                expected,
            });
            self.notify(
                Level::Success,
                if action == Action::Cut {
                    "Files marked for cut"
                } else {
                    "Files copied to Qued's file clipboard"
                },
            );
            return;
        }
        if matches!(
            action,
            Action::Rename | Action::Delete | Action::NewFile | Action::NewFolder
        ) {
            let paths = if matches!(action, Action::NewFile | Action::NewFolder) {
                vec![tree.destination()]
            } else {
                paths
            };
            let mut input = crate::document::Document::default();
            if action == Action::Rename {
                input.insert(&paths[0].file_name().unwrap().to_string_lossy());
                input.anchor = Some(0);
            }
            let expected = if matches!(action, Action::NewFile | Action::NewFolder) {
                BTreeMap::new()
            } else {
                match capture(&self.launch_root, &paths) {
                    Ok(expected) => expected,
                    Err(error) => {
                        self.notify(Level::Error, format!("{error:#}"));
                        return;
                    }
                }
            };
            self.file_prompt = Some(Prompt {
                action,
                paths,
                input,
                confirm: false,
                expected,
            });
            self.file_click = None;
            self.notify(
                Level::Info,
                if action == Action::Delete {
                    "Choose Cancel or confirm permanent deletion"
                } else {
                    "Enter a name; Enter confirms and Escape cancels"
                },
            );
            return;
        }
        let clipboard = self.file_clipboard.clone();
        let (paths, cut, expected) = if action == Action::Paste {
            let clipboard = clipboard.unwrap();
            (clipboard.paths, clipboard.cut, clipboard.expected)
        } else {
            let expected = match capture(&self.launch_root, &paths) {
                Ok(expected) => expected,
                Err(error) => {
                    self.notify(Level::Error, format!("{error:#}"));
                    return;
                }
            };
            (paths, false, expected)
        };
        let operation = Operation {
            root: self.launch_root.clone(),
            action,
            paths,
            destination: tree.destination(),
            name: String::new(),
            cut,
            expected,
        };
        self.begin_file_operation(operation);
    }

    fn begin_file_operation(&mut self, operation: Operation) {
        if self.file_job.is_some() {
            return;
        }
        if self.busy() {
            self.notify(
                Level::Warning,
                "Cancel the active agent before changing files",
            );
            return;
        }
        self.save_active_tab();
        let mutating_sources =
            operation.cut || matches!(operation.action, Action::Rename | Action::Delete);
        if mutating_sources {
            for tab in &self.tabs {
                if tab
                    .document
                    .path
                    .as_ref()
                    .is_some_and(|path| operation.paths.iter().any(|p| path.starts_with(p)))
                {
                    if tab.document.dirty() || tab.review.is_some() || tab.proposal.is_some() {
                        self.notify(Level::Warning, "Save affected open files and resolve their review before moving or deleting them");
                        return;
                    }
                    if operation.action == Action::Delete {
                        self.notify(
                            Level::Warning,
                            "Close affected open tabs before deleting their files",
                        );
                        return;
                    }
                }
            }
        }
        let (sender, receiver) = std::sync::mpsc::channel();
        self.file_job = Some(receiver);
        self.file_prompt = None;
        self.file_click = None;
        self.notify(Level::Info, "File operation in progress…");
        if let Err(error) = std::thread::Builder::new()
            .name("qued-files".into())
            .spawn(move || {
                let _ = sender.send(operation.run());
            })
        {
            self.file_job = None;
            self.notify(
                Level::Error,
                format!("Cannot start file operation: {error}"),
            );
        }
    }

    pub fn poll_files(&mut self) -> bool {
        let Some(receiver) = &self.file_job else {
            return false;
        };
        let outcome = match receiver.try_recv() {
            Ok(outcome) => outcome,
            Err(std::sync::mpsc::TryRecvError::Empty) => return false,
            Err(std::sync::mpsc::TryRecvError::Disconnected) => Outcome {
                error: Some("File operation worker stopped".into()),
                ..Outcome::default()
            },
        };
        self.file_job = None;
        for (old, new) in &outcome.moved {
            for tab in &mut self.tabs {
                if let Some(path) = &tab.document.path
                    && let Ok(suffix) = path.strip_prefix(old)
                {
                    tab.document.path = Some(new.join(suffix));
                }
            }
            if let Some(path) = &self.document.path
                && let Ok(suffix) = path.strip_prefix(old)
            {
                self.document.path = Some(new.join(suffix));
            }
            if let Some(clipboard) = &mut self.file_clipboard {
                clipboard.paths.retain(|p| p != old);
            }
        }
        if let Some(clipboard) = &mut self.file_clipboard {
            clipboard
                .paths
                .retain(|p| !outcome.deleted.iter().any(|d| p.starts_with(d)));
        }
        let refresh = self
            .explorer
            .as_mut()
            .map(|tree| {
                tree.marked.clear();
                tree.anchor = None;
                tree.refresh()?;
                if let Some(path) = outcome
                    .created
                    .last()
                    .or_else(|| outcome.moved.last().map(|(_, p)| p))
                {
                    tree.reveal(path)?;
                }
                Ok::<_, anyhow::Error>(())
            })
            .transpose();
        self.refresh_git_status();
        if let Some(error) = outcome.error {
            self.notify(
                Level::Error,
                format!("File operation: {error}. Earlier successful items remain completed."),
            );
        } else if let Err(error) = refresh {
            self.notify(
                Level::Warning,
                format!("Operation completed; tree refresh failed: {error:#}"),
            );
        } else {
            self.notify(Level::Success, "File operation completed");
        }
        true
    }

    pub(crate) fn file_menu_key(&mut self, key: KeyEvent) {
        let menu = self.file_menu.as_mut().unwrap();
        match key.code {
            KeyCode::Esc => self.file_menu = None,
            KeyCode::Up => {
                menu.selected = (menu.selected + Action::ALL.len() - 1) % Action::ALL.len()
            }
            KeyCode::Down => menu.selected = (menu.selected + 1) % Action::ALL.len(),
            KeyCode::Enter => {
                let action = Action::ALL[menu.selected];
                if self.file_action_enabled(action) {
                    self.file_action(action);
                }
            }
            _ => {
                self.file_menu = None;
                self.explorer_key(key);
            }
        }
    }

    pub(crate) fn file_menu_mouse(&mut self, event: MouseEvent) {
        if !matches!(event.kind, MouseEventKind::Down(MouseButton::Left)) {
            return;
        }
        if self
            .file_menu_area
            .contains((event.column, event.row).into())
        {
            let index = self.file_menu.as_ref().unwrap().scroll
                + usize::from(event.row - self.file_menu_area.y);
            if let Some(action) = Action::ALL.get(index)
                && self.file_action_enabled(*action)
            {
                self.file_action(*action);
            }
        } else {
            self.file_menu = None;
        }
    }

    pub(crate) fn file_prompt_key(&mut self, key: KeyEvent) {
        if key.code == KeyCode::Esc {
            self.file_prompt = None;
            return;
        }
        let prompt = self.file_prompt.as_mut().unwrap();
        if prompt.action == Action::Delete {
            match key.code {
                KeyCode::Left | KeyCode::Up => prompt.confirm = false,
                KeyCode::Right | KeyCode::Down => prompt.confirm = true,
                KeyCode::Tab | KeyCode::BackTab => prompt.confirm = !prompt.confirm,
                KeyCode::Char('n') => self.file_prompt = None,
                KeyCode::Char('y') => {
                    prompt.confirm = true;
                    self.submit_file_prompt();
                }
                KeyCode::Enter => {
                    if prompt.confirm {
                        self.submit_file_prompt();
                    } else {
                        self.file_prompt = None;
                    }
                }
                _ => {}
            }
            return;
        }
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        let shift = key.modifiers.contains(KeyModifiers::SHIFT);
        match key.code {
            KeyCode::Enter => self.submit_file_prompt(),
            KeyCode::Left => prompt.input.left(shift),
            KeyCode::Right => prompt.input.right(shift),
            KeyCode::Home => prompt.input.move_to(0, shift),
            KeyCode::End => prompt.input.move_to(prompt.input.text.len(), shift),
            KeyCode::Backspace => prompt.input.backspace(),
            KeyCode::Delete => prompt.input.delete(),
            KeyCode::Char('a') if ctrl => {
                prompt.input.move_to(0, false);
                prompt.input.move_to(prompt.input.text.len(), true);
            }
            KeyCode::Char('v') if ctrl => {
                let text = self.clipboard.clone();
                self.file_prompt_insert(&text);
            }
            KeyCode::Char('c' | 'x') if ctrl => {
                if let Some(range) = prompt.input.selection() {
                    self.clipboard = prompt.input.text[range].to_owned();
                    if key.code == KeyCode::Char('x') {
                        prompt.input.delete();
                    }
                }
            }
            KeyCode::Char(c) if !ctrl && !key.modifiers.contains(KeyModifiers::ALT) => {
                self.file_prompt_insert(&c.to_string());
            }
            _ => {}
        }
    }

    pub(crate) fn file_prompt_insert(&mut self, text: &str) {
        if let Some(prompt) = &mut self.file_prompt
            && prompt.action != Action::Delete
            && prompt.input.text.len() + text.len() <= 4096
        {
            let text = text.chars().filter(|c| !c.is_control()).collect::<String>();
            prompt.input.insert(&text);
        }
    }

    fn submit_file_prompt(&mut self) {
        let Some(prompt) = &self.file_prompt else {
            return;
        };
        if prompt.action != Action::Delete
            && let Err(error) = validate_name(&prompt.input.text)
        {
            self.notify(Level::Error, format!("{error:#}"));
            return;
        }
        let operation = Operation {
            root: self.launch_root.clone(),
            action: prompt.action,
            paths: if matches!(prompt.action, Action::NewFile | Action::NewFolder) {
                vec![]
            } else {
                prompt.paths.clone()
            },
            destination: prompt
                .paths
                .first()
                .cloned()
                .unwrap_or_else(|| self.launch_root.clone()),
            name: prompt.input.text.clone(),
            cut: false,
            expected: prompt.expected.clone(),
        };
        self.begin_file_operation(operation);
    }

    pub(crate) fn file_prompt_mouse(&mut self, event: MouseEvent) {
        if event.kind != MouseEventKind::Down(MouseButton::Left) {
            return;
        }
        let prompt = self.file_prompt.as_mut().unwrap();
        if self
            .file_prompt_area
            .contains((event.column, event.row).into())
        {
            if prompt.action == Action::Delete {
                prompt.confirm = event.row > self.file_prompt_area.y;
                if prompt.confirm {
                    self.submit_file_prompt();
                } else {
                    self.file_prompt = None;
                }
            } else if event.row == self.file_prompt_area.y {
                self.submit_file_prompt();
            } else {
                self.file_prompt = None;
            }
        }
    }

    pub(crate) fn explorer_mouse(&mut self, event: MouseEvent) {
        self.focus = Focus::Files;
        let Some(tree) = &mut self.explorer else {
            return;
        };
        if matches!(
            event.kind,
            MouseEventKind::ScrollUp | MouseEventKind::ScrollDown
        ) {
            let height = usize::from(self.sidebar_area.height.saturating_sub(5)).max(1);
            tree.scroll = tree
                .scroll
                .saturating_add_signed(if event.kind == MouseEventKind::ScrollUp {
                    -3
                } else {
                    3
                })
                .min(tree.entries.len().saturating_sub(height));
            tree.follow_selection = false;
            return;
        }
        if !matches!(
            event.kind,
            MouseEventKind::Down(MouseButton::Left | MouseButton::Right)
        ) {
            return;
        }
        if event.row >= self.sidebar_area.bottom().saturating_sub(3) {
            return;
        }
        let index = event
            .row
            .checked_sub(self.sidebar_area.y + 2)
            .map(|r| tree.scroll + usize::from(r));
        let right = event.kind == MouseEventKind::Down(MouseButton::Right);
        if let Some(index) = index.filter(|i| *i < tree.entries.len()) {
            let path = tree.entries[index].path.clone();
            if right {
                if !tree.marked.contains(&path) {
                    tree.select(index, false, false);
                } else {
                    tree.selected = index;
                }
            } else {
                let ctrl = event.modifiers.contains(KeyModifiers::CONTROL);
                let shift = event.modifiers.contains(KeyModifiers::SHIFT);
                tree.select(index, shift, ctrl);
                let directory = tree.entries[index].directory;
                let arrow =
                    self.sidebar_area.x + 5 + (tree.entries[index].depth as u16).saturating_mul(2);
                let double = self.file_click.as_ref().is_some_and(|(p, time)| {
                    p == &path && time.elapsed() <= std::time::Duration::from_millis(400)
                });
                self.file_click = Some((path, std::time::Instant::now()));
                if !ctrl && !shift && ((directory && event.column == arrow) || double) {
                    self.file_click = None;
                    self.explorer_enter();
                }
            }
        } else if right {
            // Blank-space menu creates/pastes at the launch root.
            tree.selected = tree.entries.len();
            tree.marked.clear();
        }
        if right {
            self.file_click = None;
            self.file_menu = Some(Menu {
                x: event.column,
                y: event.row,
                selected: 0,
                scroll: 0,
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn operation(
        root: &Path,
        action: Action,
        paths: Vec<PathBuf>,
        destination: PathBuf,
    ) -> Operation {
        Operation {
            root: root.to_path_buf(),
            action,
            expected: capture(root, &paths).unwrap(),
            paths,
            destination,
            name: String::new(),
            cut: false,
        }
    }

    fn app(root: &Path) -> App {
        let mut app = App::new(None).unwrap();
        app.launch_root = root.to_path_buf();
        app.command("/files").unwrap();
        app
    }

    fn finish(app: &mut App) {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        while app.file_job.is_some() {
            assert!(std::time::Instant::now() < deadline);
            app.poll_files();
            std::thread::yield_now();
        }
    }

    #[test]
    fn lazy_tree_retains_siblings_expansion_selection_and_refreshes() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().canonicalize().unwrap();
        fs::create_dir(root.join("a")).unwrap();
        fs::create_dir(root.join("b")).unwrap();
        fs::write(root.join("a/界e\u{301}.md"), "a").unwrap();
        fs::write(root.join("b/two.md"), "b").unwrap();
        let mut tree = Explorer::load(root.clone()).unwrap();
        assert_eq!(tree.entries.len(), 2);
        tree.expand().unwrap();
        assert_eq!(tree.entries.len(), 3);
        assert_eq!(tree.entries[1].depth, 1);
        tree.select(2, false, false);
        tree.expand().unwrap();
        assert_eq!(tree.entries.len(), 4);
        tree.select(1, false, false);
        fs::write(root.join("a/new.md"), "new").unwrap();
        tree.refresh().unwrap();
        assert_eq!(tree.path, root);
        assert_eq!(tree.current().unwrap().name, "界e\u{301}.md");
        assert_eq!(tree.expanded.len(), 2);
        assert_eq!(tree.entries.len(), 5);
    }

    #[test]
    fn range_toggle_all_and_collapse_never_target_hidden_descendants() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().canonicalize().unwrap();
        fs::create_dir(root.join("folder")).unwrap();
        fs::write(root.join("folder/one"), "one").unwrap();
        fs::write(root.join("two"), "two").unwrap();
        let mut tree = Explorer::load(root.clone()).unwrap();
        tree.expand().unwrap();
        tree.select(0, false, false);
        tree.select(2, true, false);
        assert_eq!(tree.marked.len(), 3);
        assert_eq!(tree.targets(), vec![root.join("folder"), root.join("two")]);
        tree.select(2, false, true);
        assert_eq!(tree.marked.len(), 2);
        tree.selected = 0;
        tree.collapse();
        assert_eq!(tree.marked, BTreeSet::from([root.join("folder")]));
        tree.expand().unwrap();
        tree.select(1, false, false);
        tree.collapse();
        assert_eq!(tree.current().unwrap().name, "folder");
    }

    #[test]
    fn duplicate_preserves_unicode_extension_and_never_clobbers() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().canonicalize().unwrap();
        let source = root.join("界.md");
        fs::write(&source, "hello 👩‍💻\r\n").unwrap();
        for expected in ["界 copy.md", "界 copy 2.md"] {
            let outcome =
                operation(&root, Action::Duplicate, vec![source.clone()], root.clone()).run();
            assert!(outcome.error.is_none(), "{:?}", outcome.error);
            assert_eq!(outcome.created, vec![root.join(expected)]);
            assert_eq!(
                fs::read_to_string(root.join(expected)).unwrap(),
                "hello 👩‍💻\r\n"
            );
        }
        let result = operation(&root, Action::Paste, vec![source.clone()], root.clone()).run();
        assert!(result.error.is_some());
        assert_eq!(fs::read_to_string(source).unwrap(), "hello 👩‍💻\r\n");
    }

    #[test]
    fn recursive_copy_cut_and_delete_work_on_saved_files() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().canonicalize().unwrap();
        fs::create_dir_all(root.join("source/deep")).unwrap();
        fs::create_dir(root.join("destination")).unwrap();
        fs::write(root.join("source/deep/note"), "hello").unwrap();
        let mut op = operation(
            &root,
            Action::Paste,
            vec![root.join("source")],
            root.join("destination"),
        );
        op.cut = true;
        let outcome = op.run();
        assert!(outcome.error.is_none(), "{:?}", outcome.error);
        assert!(!root.join("source").exists());
        assert_eq!(
            fs::read_to_string(root.join("destination/source/deep/note")).unwrap(),
            "hello"
        );
        let outcome = operation(
            &root,
            Action::Delete,
            vec![root.join("destination/source")],
            root.clone(),
        )
        .run();
        assert!(outcome.error.is_none());
        assert!(root.join("destination").exists());
        assert!(!root.join("destination/source").exists());
    }

    #[test]
    fn changed_clipboard_sources_and_collisions_leave_originals_untouched() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().canonicalize().unwrap();
        fs::write(root.join("one"), "one").unwrap();
        fs::write(root.join("two"), "two").unwrap();
        fs::create_dir(root.join("destination")).unwrap();
        let op = operation(&root, Action::Delete, vec![root.join("one")], root.clone());
        fs::write(root.join("one"), "changed and larger").unwrap();
        assert!(op.run().error.is_some());
        assert!(root.join("one").exists());
        fs::write(root.join("destination/two"), "existing").unwrap();
        let mut op = operation(
            &root,
            Action::Paste,
            vec![root.join("one"), root.join("two")],
            root.join("destination"),
        );
        op.cut = true;
        assert!(op.run().error.is_some());
        assert!(!root.join("destination/one").exists());
        assert!(root.join("one").exists());
        assert_eq!(
            fs::read_to_string(root.join("destination/two")).unwrap(),
            "existing"
        );
    }

    #[test]
    fn invalid_names_root_deletion_and_self_descendant_moves_are_rejected() {
        for name in ["", ".", "..", "../escape", "a/b", "a\\b", "\0", "a\nb"] {
            assert!(validate_name(name).is_err(), "{name:?}");
        }
        assert!(validate_name("界 e\u{301}.md").is_ok());
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().canonicalize().unwrap();
        fs::create_dir_all(root.join("a/b")).unwrap();
        let outcome = operation(&root, Action::Paste, vec![root.join("a")], root.join("a/b")).run();
        assert!(outcome.error.is_some());
        let outcome = Operation {
            root: root.clone(),
            action: Action::Delete,
            paths: vec![root.clone()],
            destination: root.clone(),
            name: String::new(),
            cut: false,
            expected: BTreeMap::new(),
        }
        .run();
        assert!(outcome.error.is_some());
        assert!(root.exists());
    }

    #[cfg(unix)]
    #[test]
    fn symlink_directories_do_not_expand_or_escape_or_delete_their_targets() {
        use std::os::unix::fs::symlink;
        let temp = tempfile::tempdir().unwrap();
        let outside = tempfile::tempdir().unwrap();
        let root = temp.path().canonicalize().unwrap();
        fs::write(outside.path().join("private"), "private").unwrap();
        symlink(outside.path(), root.join("link")).unwrap();
        let tree = Explorer::load(root.clone()).unwrap();
        assert!(!tree.entries[0].directory);
        let mut op = operation(&root, Action::NewFile, vec![], root.join("link"));
        op.name = "created".into();
        assert!(op.run().error.is_some());
        assert!(!outside.path().join("created").exists());
        assert!(
            operation(
                &root,
                Action::Duplicate,
                vec![root.join("link")],
                root.clone()
            )
            .run()
            .error
            .is_some()
        );
        assert!(
            operation(&root, Action::Delete, vec![root.join("link")], root.clone())
                .run()
                .error
                .is_none()
        );
        assert_eq!(
            fs::read_to_string(outside.path().join("private")).unwrap(),
            "private"
        );
    }

    #[test]
    fn sidebar_clipboard_is_separate_and_delete_defaults_to_cancel() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().canonicalize().unwrap();
        fs::write(root.join("file.md"), "saved").unwrap();
        let mut app = app(&root);
        app.clipboard = "text".into();
        app.key(KeyEvent::new(KeyCode::Char('c'), KeyModifiers::CONTROL));
        assert_eq!(app.clipboard, "text");
        assert_eq!(
            app.file_clipboard.as_ref().unwrap().paths,
            vec![root.join("file.md")]
        );
        app.key(KeyEvent::new(KeyCode::Delete, KeyModifiers::NONE));
        assert!(!app.file_prompt.as_ref().unwrap().confirm);
        app.key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE));
        assert!(app.file_job.is_none());
        assert!(root.join("file.md").exists());
        app.key(KeyEvent::new(KeyCode::Delete, KeyModifiers::NONE));
        app.key(KeyEvent::new(KeyCode::Char('y'), KeyModifiers::NONE));
        assert!(app.file_job.is_some());
        app.paste("must not edit");
        assert!(app.document.text.is_empty());
        finish(&mut app);
        assert!(!root.join("file.md").exists());
    }

    #[test]
    fn rename_updates_open_tab_paths_and_dirty_delete_is_blocked() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().canonicalize().unwrap();
        fs::write(root.join("file.md"), "saved").unwrap();
        let mut app = app(&root);
        app.key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE));
        app.focus = Focus::Files;
        app.key(KeyEvent::new(KeyCode::F(2), KeyModifiers::NONE));
        app.paste("界.md");
        assert_eq!(app.file_prompt.as_ref().unwrap().input.text, "界.md");
        assert_eq!(app.document.text, "saved");
        app.key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE));
        finish(&mut app);
        assert_eq!(app.document.path, Some(root.join("界.md")));
        assert_eq!(app.tabs[app.active_tab].document.path, app.document.path);
        app.document.insert("dirty");
        app.key(KeyEvent::new(KeyCode::Delete, KeyModifiers::NONE));
        app.key(KeyEvent::new(KeyCode::Char('y'), KeyModifiers::NONE));
        assert!(app.file_job.is_none());
        assert!(app.status.contains("Save affected"));
        assert!(root.join("界.md").exists());
    }

    #[test]
    fn sidebar_shortcuts_are_documented_for_both_profiles() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().canonicalize().unwrap();
        for profile in ["vscode", "emacs"] {
            let mut app = app(&root);
            app.config.keybindings = profile.into();
            app.command("/keys").unwrap();
            let text = &app.messages.last().unwrap().text;
            for (_, key, description) in KEYS {
                assert!(text.contains(key), "{profile}: {key}");
                assert!(text.contains(description));
            }
            app.key(KeyEvent::new(
                KeyCode::Char('N'),
                KeyModifiers::CONTROL | KeyModifiers::SHIFT,
            ));
            assert_eq!(app.file_prompt.as_ref().unwrap().action, Action::NewFolder);
        }
    }

    use std::fs;
}
