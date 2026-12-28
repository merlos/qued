//! Complete immutable Git versions and source-preserving read-only diff layout.
use crate::app::word_wrapped_rows;
use similar::{ChangeTag, DiffTag, TextDiff};
use std::{
    ops::Range,
    path::PathBuf,
    time::{Duration, Instant},
};

pub const MAX_DETAIL_BYTES: usize = 1024 * 1024;
const MAX_LINES: usize = 20_000;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum View {
    #[default]
    Auto,
    Inline,
    SideBySide,
    Raw,
}

impl View {
    pub fn label(self) -> &'static str {
        match self {
            Self::Auto => "Auto",
            Self::Inline => "Inline",
            Self::SideBySide => "Side-by-side",
            Self::Raw => "Raw",
        }
    }
    pub fn next(self) -> Self {
        match self {
            Self::Auto => Self::Inline,
            Self::Inline => Self::SideBySide,
            Self::SideBySide | Self::Raw => Self::Auto,
        }
    }
    pub fn resolve(self, width: usize) -> Self {
        match self {
            Self::Auto if width >= 120 => Self::SideBySide,
            Self::Auto => Self::Inline,
            Self::SideBySide if width < 60 => Self::Inline,
            view => view,
        }
    }
}

#[derive(Debug)]
pub struct LogicalRow {
    pub old: Option<usize>,
    pub new: Option<usize>,
    pub changed: bool,
    pub change: Option<usize>,
    pub old_words: Vec<Range<usize>>,
    pub new_words: Vec<Range<usize>>,
}

#[derive(Clone, Debug)]
pub struct Cell {
    pub line: usize,
    pub range: Range<usize>,
    pub first: bool,
}

#[derive(Debug)]
pub struct VisualRow {
    pub logical: usize,
    pub old: Option<Cell>,
    pub new: Option<Cell>,
    pub raw: Option<String>,
}

#[derive(Debug)]
pub struct Diff {
    pub title: String,
    pub path: PathBuf,
    /// Optional raw patch, constructed from these same immutable versions.
    pub text: String,
    pub old: Vec<String>,
    pub new: Vec<String>,
    pub rows: Vec<LogicalRow>,
    pub added: usize,
    pub removed: usize,
    pub changes: usize,
    pub summary: Option<String>,
    pub scroll: usize,
    pub visual: Vec<VisualRow>,
    pub resolved: View,
    pub width: usize,
    pub digits: usize,
    anchor: Option<(usize, usize, bool)>,
    initialized: bool,
}

fn lines(text: &str) -> Vec<String> {
    text.split_inclusive('\n').map(str::to_owned).collect()
}

pub fn visible_line(line: &str) -> &str {
    let line = line.strip_suffix('\n').unwrap_or(line);
    line.strip_suffix('\r').unwrap_or(line)
}

impl Diff {
    pub fn summary(title: String, path: PathBuf, message: String) -> Self {
        Self {
            title,
            path,
            text: message.clone(),
            old: Vec::new(),
            new: Vec::new(),
            rows: Vec::new(),
            added: 0,
            removed: 0,
            changes: 0,
            summary: Some(message),
            scroll: 0,
            visual: Vec::new(),
            resolved: View::Inline,
            width: 0,
            digits: 1,
            anchor: None,
            initialized: false,
        }
    }

    pub fn between(title: String, path: PathBuf, old: &str, new: &str) -> Self {
        if old.len() + new.len() > MAX_DETAIL_BYTES
            || old.split_inclusive('\n').count() + new.split_inclusive('\n').count() > MAX_LINES
        {
            return Self::summary(title, path, "File is too large for a complete diff (1 MiB combined / 20,000 lines). Open externally to inspect.".into());
        }
        let old_lines = lines(old);
        let new_lines = lines(new);
        let diff = TextDiff::configure()
            .timeout(Duration::from_millis(300))
            .diff_lines(old, new);
        let text = diff.unified_diff().header("Before", "After").to_string();
        let mut rows = Vec::new();
        let mut added = 0;
        let mut removed = 0;
        let mut changes: usize = 0;
        let mut previous_changed = false;
        let word_deadline = Instant::now() + Duration::from_millis(300);
        for op in diff.ops() {
            let changed = op.tag() != DiffTag::Equal;
            let old_range = op.old_range();
            let new_range = op.new_range();
            if changed {
                added += new_range.len();
                removed += old_range.len();
                if !previous_changed {
                    changes += 1;
                }
            }
            previous_changed = changed;
            for offset in 0..old_range.len().max(new_range.len()) {
                let old_index = (offset < old_range.len()).then_some(old_range.start + offset);
                let new_index = (offset < new_range.len()).then_some(new_range.start + offset);
                let (old_words, new_words) = if changed {
                    match (old_index, new_index) {
                        (Some(a), Some(b)) if Instant::now() < word_deadline => {
                            word_changes(visible_line(&old_lines[a]), visible_line(&new_lines[b]))
                        }
                        (Some(a), Some(b)) => (
                            full_words(visible_line(&old_lines[a])),
                            full_words(visible_line(&new_lines[b])),
                        ),
                        (Some(a), None) => (full_words(visible_line(&old_lines[a])), Vec::new()),
                        (None, Some(b)) => (Vec::new(), full_words(visible_line(&new_lines[b]))),
                        _ => (Vec::new(), Vec::new()),
                    }
                } else {
                    (Vec::new(), Vec::new())
                };
                rows.push(LogicalRow {
                    old: old_index,
                    new: new_index,
                    changed,
                    change: changed.then_some(changes.saturating_sub(1)),
                    old_words,
                    new_words,
                });
            }
        }
        let digits = old_lines
            .len()
            .max(new_lines.len())
            .max(1)
            .to_string()
            .len();
        Self {
            title,
            path,
            text,
            old: old_lines,
            new: new_lines,
            rows,
            added,
            removed,
            changes,
            summary: None,
            scroll: 0,
            visual: Vec::new(),
            resolved: View::Inline,
            width: 0,
            digits,
            anchor: None,
            initialized: false,
        }
    }

    pub fn prepare(&mut self, requested: View, width: usize) {
        let resolved = if self.summary.is_some() {
            View::Inline
        } else {
            requested.resolve(width)
        };
        if self.width == width && self.resolved == resolved && self.initialized {
            return;
        }
        if self.resolved != View::Raw
            && let Some(row) = self.visual.get(self.scroll)
        {
            let (cell, old) = if let Some(cell) = &row.new {
                (Some(cell), false)
            } else {
                (row.old.as_ref(), true)
            };
            if let Some(cell) = cell {
                self.anchor = Some((row.logical, cell.range.start, old));
            }
        }
        self.resolved = resolved;
        self.width = width;
        self.visual.clear();
        if let Some(summary) = &self.summary {
            self.visual.extend(
                word_wrapped_rows(summary, width, false)
                    .into_iter()
                    .map(|range| VisualRow {
                        logical: 0,
                        old: None,
                        new: None,
                        raw: Some(summary[range.start..range.end].into()),
                    }),
            );
        } else if resolved == View::Raw {
            for line in self.text.lines() {
                for range in word_wrapped_rows(line, width, false) {
                    self.visual.push(VisualRow {
                        logical: 0,
                        old: None,
                        new: None,
                        raw: Some(line[range.start..range.end].into()),
                    });
                }
            }
        } else {
            let text_width = if resolved == View::SideBySide {
                width.saturating_sub(1) / 2 - (self.digits + 3).min(width.saturating_sub(1) / 2)
            } else {
                width.saturating_sub(self.digits * 2 + 5)
            }
            .max(1);
            for (logical, row) in self.rows.iter().enumerate() {
                let old = row
                    .old
                    .map(|line| wrap_cell(&self.old[line], line, text_width))
                    .unwrap_or_default();
                let new = row
                    .new
                    .map(|line| wrap_cell(&self.new[line], line, text_width))
                    .unwrap_or_default();
                if resolved == View::SideBySide || !row.changed {
                    for index in 0..old.len().max(new.len()) {
                        self.visual.push(VisualRow {
                            logical,
                            old: old.get(index).cloned(),
                            new: new.get(index).cloned(),
                            raw: None,
                        });
                    }
                } else {
                    // A replacement is a complete removed line followed by its addition.
                    self.visual.extend(old.into_iter().map(|cell| VisualRow {
                        logical,
                        old: Some(cell),
                        new: None,
                        raw: None,
                    }));
                    self.visual.extend(new.into_iter().map(|cell| VisualRow {
                        logical,
                        old: None,
                        new: Some(cell),
                        raw: None,
                    }));
                }
            }
        }
        self.scroll = if !self.initialized {
            self.visual
                .iter()
                .position(|row| self.rows.get(row.logical).is_some_and(|r| r.changed))
                .unwrap_or(0)
        } else if resolved != View::Raw {
            self.anchor
                .and_then(|(logical, offset, old)| {
                    self.visual.iter().position(|row| {
                        row.logical == logical
                            && (if old { &row.old } else { &row.new })
                                .as_ref()
                                .is_some_and(|cell| {
                                    cell.range.contains(&offset)
                                        || cell.range.is_empty() && cell.range.start == offset
                                })
                    })
                })
                .unwrap_or_else(|| {
                    self.anchor
                        .and_then(|(logical, _, _)| {
                            self.visual.iter().position(|r| r.logical == logical)
                        })
                        .unwrap_or(0)
                })
        } else {
            0
        };
        self.scroll = self.scroll.min(self.visual.len().saturating_sub(1));
        self.initialized = true;
    }

    pub fn scroll_by(&mut self, delta: isize) {
        self.scroll = self
            .scroll
            .saturating_add_signed(delta)
            .min(self.visual.len().saturating_sub(1));
    }

    pub fn current_change(&self) -> usize {
        let logical = self.visual.get(self.scroll).map_or(0, |r| r.logical);
        self.rows
            .iter()
            .take(logical + 1)
            .filter_map(|r| r.change)
            .next_back()
            .map_or(usize::from(self.changes > 0), |c| c + 1)
    }

    pub fn navigate(&mut self, forward: bool) {
        if self.resolved == View::Raw || self.changes == 0 {
            return;
        }
        let mut starts = Vec::new();
        let mut previous = None;
        for (index, visual) in self.visual.iter().enumerate() {
            let change = self.rows[visual.logical].change;
            if let Some(change) = change
                && previous != Some(change)
            {
                starts.push(index);
                previous = Some(change);
            }
        }
        self.scroll = if forward {
            starts
                .iter()
                .copied()
                .find(|row| *row > self.scroll)
                .unwrap_or(starts[0])
        } else {
            starts
                .iter()
                .copied()
                .rev()
                .find(|row| *row < self.scroll)
                .unwrap_or(*starts.last().unwrap())
        };
    }
}

fn wrap_cell(text: &str, line: usize, width: usize) -> Vec<Cell> {
    word_wrapped_rows(visible_line(text), width, true)
        .into_iter()
        .enumerate()
        .map(|(index, range)| Cell {
            line,
            range: range.start..range.end,
            first: index == 0,
        })
        .collect()
}

fn word_changes(old: &str, new: &str) -> (Vec<Range<usize>>, Vec<Range<usize>>) {
    if old.len() + new.len() > 8192 {
        return (full_words(old), full_words(new));
    }
    let diff = TextDiff::configure()
        .timeout(Duration::from_millis(5))
        .diff_words(old, new);
    let mut offsets = [0, 0];
    let mut ranges = [Vec::new(), Vec::new()];
    for change in diff.iter_all_changes() {
        for side in 0..2 {
            if (side == 0 && change.tag() == ChangeTag::Insert)
                || (side == 1 && change.tag() == ChangeTag::Delete)
            {
                continue;
            }
            let end = offsets[side] + change.value().len();
            if change.tag() != ChangeTag::Equal {
                ranges[side].push(offsets[side]..end);
            }
            offsets[side] = end;
        }
    }
    let [old, new] = ranges;
    (old, new)
}

fn full_words(text: &str) -> Vec<Range<usize>> {
    std::iter::once(0..text.len()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn full_context_line_numbers_words_and_navigation() {
        let mut diff = Diff::between(
            "test".into(),
            "test".into(),
            "first\nold word\nmiddle\nold end\nlast\n",
            "first\nnew word\nmiddle\nnew end\nlast\n",
        );
        assert_eq!((diff.added, diff.removed, diff.changes), (2, 2, 2));
        assert_eq!(diff.rows.len(), 5);
        assert_eq!(&diff.old[1][diff.rows[1].old_words[0].clone()], "old");
        diff.prepare(View::Inline, 80);
        assert_eq!(diff.visual.len(), 7);
        assert_eq!(diff.scroll, 1);
        diff.navigate(true);
        assert_eq!(diff.current_change(), 2);
        let logical = diff.visual[diff.scroll].logical;
        diff.prepare(View::SideBySide, 140);
        assert_eq!(diff.visual[diff.scroll].logical, logical);
        assert_eq!(diff.visual.len(), 5);
        diff.prepare(View::SideBySide, 40);
        assert_eq!(diff.resolved, View::Inline);
        diff.prepare(View::SideBySide, 140);
        assert_eq!(diff.resolved, View::SideBySide);
        diff.scroll = 0;
        assert_eq!(
            diff.new[diff.visual[0].new.as_ref().unwrap().line],
            "first\n"
        );
    }
    #[test]
    fn new_deleted_empty_crlf_and_unicode_are_source_preserving() {
        for (old, new) in [
            ("", "界e\u{301}👩‍💻\r\nlast"),
            ("removed\n", ""),
            ("", ""),
            ("a\n", "a"),
        ] {
            let mut diff = Diff::between("test".into(), "test".into(), old, new);
            assert_eq!(diff.old.concat(), old);
            assert_eq!(diff.new.concat(), new);
            diff.prepare(View::Inline, 15);
            for row in &diff.visual {
                for (cell, lines) in [(&row.old, &diff.old), (&row.new, &diff.new)] {
                    if let Some(cell) = cell {
                        assert!(
                            lines[cell.line].is_char_boundary(cell.range.start)
                                && lines[cell.line].is_char_boundary(cell.range.end)
                        );
                    }
                }
            }
        }
        assert_eq!(View::Auto.resolve(119), View::Inline);
        assert_eq!(View::Auto.resolve(120), View::SideBySide);
    }
}
