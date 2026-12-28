use crate::{
    app::{App, Focus, Level, Pending, composer_display_width, composer_rows, word_wrapped_rows},
    config::AgentMode,
    document::{display_width, grapheme_width},
};
use ratatui::{
    Frame,
    layout::{Constraint, Direction, Layout, Rect},
    style::{Color, Modifier, Style},
    text::{Line, Span},
    widgets::{Block, Borders, Clear, Padding, Paragraph},
};
use std::ops::Range;
use unicode_segmentation::UnicodeSegmentation;

const COLLAPSED_RAIL_WIDTH: u16 = 3;

pub fn draw(frame: &mut Frame, app: &mut App) {
    app.files_toggle_area = Rect::default();
    app.bot_toggle_area = Rect::default();
    app.sidebar_area = Rect::default();
    app.sidebar_divider_area = Rect::default();
    app.git.clear_hitboxes();
    app.question_buttons.clear();
    app.question_input_rows.clear();
    app.review_buttons.clear();
    app.review_row_hunks.clear();
    let area = frame.area();
    let theme = app.theme;
    frame.render_widget(
        Block::default().style(Style::default().bg(theme.bg).fg(theme.fg)),
        area,
    );
    if area.width < 30 || area.height < 10 {
        app.tab_area = Rect::default();
        app.editor_area = Rect::default();
        app.chat_area = Rect::default();
        app.composer_area = Rect::default();
        app.chat_history_area = Rect::default();
        app.chat_view_rows.clear();
        app.composer_view_rows.clear();
        frame.render_widget(
            Paragraph::new(
                wrapped(
                    "Terminal too small (minimum 30 × 10).\nResize, or Ctrl+Q to exit.",
                    usize::from(area.width),
                )
                .join("\n"),
            ),
            area,
        );
        if app.save_prompt.is_some() {
            save_prompt(frame, app);
        } else if app.pending.is_some() {
            confirmation(frame, app);
        } else if app.live.question.is_some() {
            questions(frame, app);
        } else if app.live.permission.is_some() {
            permission(frame, app);
        } else if app.connect.is_some() {
            connect(frame, app);
        } else if app.model_picker.is_some() {
            model_picker(frame, app);
        } else if app.agent_picker.is_some() {
            agent_picker(frame, app);
        } else if app.recovery_picker.is_some() {
            recovery_picker(frame, app);
        } else if app.file_prompt.is_some() {
            file_prompt(frame, app);
        } else if app.file_menu.is_some() {
            file_menu(frame, app);
        } else if app.git.menu.is_some() || app.git.branch_prompt.is_some() {
            git_popup(frame, app);
        }
        return;
    }
    // Files is outside the vertical layout so its tree/divider spans the terminal.
    let files_width = if app.sidebar_visible {
        app.sidebar_width.min((area.width / 3).max(10))
    } else {
        COLLAPSED_RAIL_WIDTH
    };
    let columns = Layout::horizontal([
        Constraint::Length(files_width),
        Constraint::Length(u16::from(app.sidebar_visible)),
        Constraint::Min(1),
    ])
    .split(area);
    if app.sidebar_visible {
        app.sidebar_area = columns[0];
        app.sidebar_divider_area = columns[1];
        if app.git.tab == crate::git::SidebarTab::Git {
            git_sidebar(frame, app);
        } else {
            explorer(frame, app);
        }
        git_sidebar_header(frame, app);
        git_bottom(frame, app);
    }
    let shell = columns[2];
    let body_width = shell.width.saturating_sub(if app.bot_visible {
        0
    } else {
        COLLAPSED_RAIL_WIDTH
    });
    let tab_height = if area.height >= 11 { 1 } else { 0 };
    let status = displayed_status_lines(app, shell.width as usize, area.height);
    let rows = Layout::vertical([
        Constraint::Length(tab_height),
        Constraint::Min(1),
        Constraint::Length(status.len() as u16 + 1),
    ])
    .split(shell);
    app.tab_area = Rect::new(rows[0].x, rows[0].y, rows[0].width, tab_height);
    tab_bar(frame, app);
    let wide = area.width >= 124;
    let main_area = Rect::new(rows[1].x, rows[1].y, body_width, rows[1].height);
    let panels = Layout::default()
        .direction(if wide || !app.bot_visible {
            Direction::Horizontal
        } else {
            Direction::Vertical
        })
        .constraints(if !app.bot_visible {
            vec![Constraint::Min(1), Constraint::Length(0)]
        } else if wide {
            let editor_width = if main_area.width >= 124 {
                82 + main_area.width.saturating_sub(124) * 2 / 3
            } else {
                (main_area.width * 2 / 3).min(main_area.width.saturating_sub(36))
            };
            vec![Constraint::Length(editor_width), Constraint::Min(1)]
        } else {
            vec![Constraint::Percentage(58), Constraint::Percentage(42)]
        })
        .split(main_area);
    app.chat_area = if app.bot_visible {
        panels[1]
    } else {
        Rect::default()
    };
    let editor_block = pane("", app.focus == Focus::Editor, app);
    app.editor_area = editor_block.inner(panels[0]);
    frame.render_widget(
        editor_block.style(Style::default().bg(theme.surface).fg(theme.fg)),
        panels[0],
    );
    if app.git.diff.is_some() {
        git_diff(frame, app);
    } else {
        editor(frame, app);
    }
    if app.bot_visible {
        chat(frame, app);
    } else {
        app.composer_area = Rect::default();
        app.chat_history_area = Rect::default();
        app.chat_view_rows.clear();
        app.composer_view_rows.clear();
    }
    let level = match app.level {
        Level::Info => ("INFO", theme.muted),
        Level::Success => ("OK", theme.green),
        Level::Warning => ("WARN", theme.yellow),
        Level::Error => ("ERROR", theme.red),
    };
    let detail = if let Some(review) = &app.review {
        format!(
            " {} · {} pending · Change {} of {} · Alt+[ / Alt+] navigate · Ctrl+Enter Keep · Ctrl+Backspace Undo",
            if app.document.unsaved_changes() {
                "UNSAVED manual adjustments"
            } else if app.document.is_temporary() {
                "TEMP SAVED · Ctrl+S filename"
            } else {
                "SAVED"
            },
            review.pending(),
            review.active + 1,
            review.hunks.len()
        )
    } else if let Some(proposal) = &app.proposal {
        format!(
            " MOCK PREVIEW: Change {} of {} · Alt+[ / Alt+] navigate · Ctrl+Enter keep · Ctrl+Backspace reject",
            proposal.active_hunk + 1,
            proposal.hunks.len()
        )
    } else {
        format!(" {}: {}", level.0, safe(&app.status))
    };
    let status = status.into_iter().map(Line::from).collect::<Vec<_>>();
    let detail = Line::styled(
        detail,
        Style::default().fg(if app.proposal.is_some() || app.review.is_some() {
            theme.yellow
        } else {
            level.1
        }),
    );
    let footer = rows[2];
    frame.render_widget(Paragraph::new(status), footer);
    if footer.height > 0 {
        frame.render_widget(
            Paragraph::new(detail),
            Rect::new(footer.x, footer.bottom() - 1, footer.width, 1),
        );
    }
    sidebar_controls(frame, app, columns[0], rows[1]);
    if app.save_prompt.is_some() {
        save_prompt(frame, app);
    } else if app.pending.is_some() {
        confirmation(frame, app);
    } else if app.live.question.is_some() {
        questions(frame, app);
    } else if app.live.permission.is_some() {
        permission(frame, app);
    } else if app.connect.is_some() {
        connect(frame, app);
    } else if app.model_picker.is_some() {
        model_picker(frame, app);
    } else if app.agent_picker.is_some() {
        agent_picker(frame, app);
    } else if app.recovery_picker.is_some() {
        recovery_picker(frame, app);
    } else if app.file_prompt.is_some() {
        file_prompt(frame, app);
    } else if app.file_menu.is_some() {
        file_menu(frame, app);
    } else if app.git.menu.is_some() || app.git.branch_prompt.is_some() {
        git_popup(frame, app);
    }
}

fn sidebar_controls(frame: &mut Frame, app: &mut App, files: Rect, body: Rect) {
    let style = Style::default().fg(app.theme.accent).bg(app.theme.bg);
    let files_arrow = Rect::new(
        if app.sidebar_visible {
            files.right() - 1
        } else {
            files.x + 1
        },
        files.y,
        1,
        1,
    );
    app.files_toggle_area = if app.sidebar_visible {
        files_arrow
    } else {
        files
    };
    if !app.sidebar_visible {
        frame.render_widget(Block::default().style(style), files);
    }
    frame.render_widget(
        Paragraph::new(if app.sidebar_visible { "«" } else { "»" }).style(style),
        files_arrow,
    );
    if app.bot_visible {
        app.bot_toggle_area = Rect::new(app.chat_area.x, app.chat_area.y, 1, 1);
        frame.render_widget(Paragraph::new("»").style(style), app.bot_toggle_area);
    } else {
        let rail = Rect::new(
            body.right() - COLLAPSED_RAIL_WIDTH,
            body.y,
            COLLAPSED_RAIL_WIDTH,
            body.height,
        );
        app.bot_toggle_area = rail;
        frame.render_widget(Block::default().style(style), rail);
        frame.render_widget(
            Paragraph::new("«").style(style),
            Rect::new(rail.x + 1, rail.y, 1, 1),
        );
        frame.render_widget(
            Paragraph::new(bot_indicator(app, 1)),
            Rect::new(rail.x + 1, rail.bottom() - 1, 1, 1),
        );
    }
}

fn bot_indicator(app: &App, width: u16) -> Line<'static> {
    let (glyph, label, color) = bot_status(app, app.active_tab);
    let label = if display_width(&format!("{glyph} {label}")) <= usize::from(width) {
        format!(" {label}")
    } else {
        String::new()
    };
    Line::from(vec![
        Span::styled(glyph, Style::default().fg(color)),
        Span::styled(label, Style::default().fg(app.theme.muted)),
    ])
}

fn bot_status(app: &App, index: usize) -> (&'static str, &'static str, Color) {
    if let Some(activity) = app.tab_activity_label(index) {
        (
            SPINNER_FRAMES[app.animation_frame % SPINNER_FRAMES.len()],
            activity,
            if activity.starts_with("Waiting") {
                app.theme.yellow
            } else {
                spinner_color(app.animation_frame)
            },
        )
    } else {
        use crate::live::BotOutcome;
        match app.tabs[index].bot_outcome {
            BotOutcome::Idle => ("○", "Idle", app.theme.muted),
            BotOutcome::Done => ("✓", "Done", app.theme.green),
            BotOutcome::MockDone => ("✓", "Done (mock)", app.theme.green),
            BotOutcome::Error => ("!", "Error", app.theme.red),
            BotOutcome::Cancelled => ("–", "Cancelled", app.theme.yellow),
        }
    }
}

fn token_count(tokens: u64, unknown: bool) -> String {
    match (tokens, unknown) {
        (0, true) => "?".into(),
        (_, true) => format!("{tokens}+?"),
        (_, false) => tokens.to_string(),
    }
}

fn file_size(bytes: usize) -> String {
    let size = bytes as f64;
    if bytes < 1_000 {
        format!("{bytes} b")
    } else if bytes < 1_000_000 {
        format!("{:.2} KB", size / 1_000.0)
    } else if bytes < 1_000_000_000 {
        format!("{:.2} MB", size / 1_000_000.0)
    } else {
        format!("{:.2} GB", size / 1_000_000_000.0)
    }
}

fn displayed_status_lines(app: &App, width: usize, height: u16) -> Vec<String> {
    let mut lines = status_lines(app, width);
    // Keep a usable editor and prompt even at the minimum terminal size.
    let tab_height = u16::from(height >= 11);
    lines.truncate(usize::from(height.saturating_sub(tab_height + 9).max(1)));
    lines
}

fn status_lines(app: &App, width: usize) -> Vec<String> {
    let name = app
        .document
        .path
        .as_ref()
        .and_then(|p| p.file_name())
        .map(|p| p.to_string_lossy().into_owned())
        .unwrap_or_else(|| "[Untitled]".into());
    // Bound long filenames so statistics cannot crowd out the editor on small screens.
    let name = safe(&name).replace(['\n', '\t'], " ");
    let mut shortened = String::new();
    for grapheme in name.graphemes(true) {
        if display_width(&shortened) + display_width(grapheme) > width / 3 {
            shortened.push('…');
            break;
        }
        shortened.push_str(grapheme);
    }
    let (row, col) = app.document.line_column();
    let stats = app.document.statistics();
    let usage = &app.live.usage;
    wrapped(
        &format!(
            " {shortened}{} · {}:{} · {} words · {} chars · {} · Tokens in {} out {}",
            if app.document.dirty() { " *" } else { "" },
            row + 1,
            col + 1,
            stats.words,
            stats.characters,
            file_size(stats.bytes),
            token_count(usage.input_tokens, usage.input_unknown),
            token_count(usage.output_tokens, usage.output_unknown),
        ),
        width,
    )
}

fn tab_title(_app: &App, tab: &crate::app::Tab) -> String {
    crate::app::tab_title_for_mouse(tab)
}

fn tab_bar(frame: &mut Frame, app: &mut App) {
    let area = app.tab_area;
    if area.width == 0 {
        return;
    }
    let theme = app.theme;
    let mut spans = Vec::<Span<'static>>::new();
    let mut x = area.x;
    for (index, tab) in app.tabs.iter().enumerate() {
        let (glyph, _, color) = bot_status(app, index);
        let title = tab_title(app, tab).replace(" ○ × ", &format!(" {glyph} × "));
        let width = unicode_width::UnicodeWidthStr::width(title.as_str()).min(32);
        let remaining = usize::from(area.width).saturating_sub(1);
        if remaining == 0 || usize::from(x.saturating_sub(area.x)) + width > remaining {
            break;
        }
        let active = index == app.active_tab;
        let style = Style::default()
            .fg(if active { theme.accent } else { theme.muted })
            .bg(if active { theme.surface } else { theme.bg })
            .add_modifier(if active {
                Modifier::BOLD
            } else {
                Modifier::empty()
            });
        let prefix = title.strip_suffix(&format!("{glyph} × ")).unwrap();
        spans.push(Span::styled(prefix.to_owned(), style));
        spans.push(Span::styled(glyph, style.fg(color)));
        spans.push(Span::styled(" × ", style));
        x = x.saturating_add(width as u16);
    }
    spans.push(Span::styled(
        " + ",
        Style::default().fg(theme.green).bg(theme.bg),
    ));
    frame.render_widget(Paragraph::new(Line::from(spans)), area);
}

fn pane(title: &str, focused: bool, app: &App) -> Block<'static> {
    Block::default()
        .padding(Padding::new(1, 1, 0, 1))
        .title(title.to_owned())
        .title_style(Style::default().fg(if focused {
            app.theme.accent
        } else {
            app.theme.muted
        }))
}

fn editor(frame: &mut Frame, app: &mut App) {
    let area = app.editor_area;
    if area.width == 0 || area.height == 0 {
        return;
    }
    if app.review.is_some() {
        review_editor(frame, app);
        return;
    }
    app.review_gutter = 0;
    app.review_view_rows.clear();
    let preview = proposal_preview(app);
    let source = preview
        .as_ref()
        .map_or(app.document.text.as_str(), |preview| preview.text.as_str());
    let syntax = &mut app.tabs[app.active_tab].syntax;
    let language = syntax.language(app.document.path.as_deref());
    syntax.update(language, source);
    syntax.poll();
    let tokens = syntax.tokens();
    // Untitled documents retain the existing Markdown-source presentation.
    let markdown = language == Some(crate::syntax::Language::Markdown)
        || (language.is_none()
            && app.document.path.is_none()
            && syntax.override_language != Some(None));
    let (row, column) = preview.as_ref().map_or_else(
        || (app.document.line_column().0, app.document.display_column()),
        |preview| line_display_position(source, preview.active_offset),
    );
    let width = usize::from(area.width).max(1);
    let height = usize::from(area.height);
    let selection = app.document.selection();
    let mut lines: Vec<Line<'static>> = vec![];
    let mut rows = vec![];
    let mut frontmatter = false;
    let mut fence = false;
    let mut offset = 0;
    for (index, raw) in source.split('\n').enumerate() {
        let text = raw.trim_end_matches('\r');
        if text == "---" && (index == 0 || frontmatter) {
            frontmatter = !frontmatter;
        }
        if text.trim_start().starts_with("```") || text.trim_start().starts_with("~~~") {
            fence = !fence;
        }
        let heading = text.starts_with('#') && text.trim_start_matches('#').starts_with(' ');
        let mut spans = vec![];
        let mut display = 0;
        let mut segment_start = 0;
        let mut bold = false;
        let mut italic = false;
        let mut inline_code = false;
        let graphemes = text.grapheme_indices(true).collect::<Vec<_>>();
        let list_marker = text.len() - text.trim_start_matches([' ', '\t']).len();
        let breaks = word_wrapped_rows(text, width, true);
        let mut breaks = breaks.iter().skip(1).peekable();
        let mut previous_star = false;
        for (n, (byte, g)) in graphemes.iter().enumerate() {
            let w = grapheme_width(g, display);
            if breaks.peek().is_some_and(|row| row.start == *byte) {
                breaks.next();
                lines.push(Line::from(std::mem::take(&mut spans)));
                rows.push((index, segment_start));
                segment_start = display;
            }
            if *g == "`" {
                inline_code = !inline_code;
            }
            let is_list_marker = *g == "*"
                && *byte == list_marker
                && graphemes
                    .get(n + 1)
                    .is_none_or(|(_, next)| matches!(*next, " " | "\t"));
            let bold_marker = matches!(*g, "*" | "_") && !is_list_marker && (bold || previous_star);
            if (*g == "*" || *g == "_") && !is_list_marker {
                if !previous_star && graphemes.get(n + 1).is_some_and(|(_, next)| next == g) {
                    bold = !bold;
                    previous_star = true;
                } else if previous_star {
                    previous_star = false;
                } else {
                    italic = !italic;
                }
            } else {
                previous_star = false;
            }
            let mut style = Style::default().fg(app.theme.fg);
            if markdown && heading {
                style = style.fg(app.theme.accent).add_modifier(Modifier::BOLD);
            } else if markdown && (frontmatter || text == "---") {
                style = style.fg(app.theme.yellow);
            } else if markdown && (fence || inline_code) {
                style = style.fg(app.theme.green);
            } else {
                if markdown && (bold || bold_marker) {
                    style = style.fg(app.theme.accent).add_modifier(Modifier::BOLD);
                }
                if markdown && italic {
                    style = style.fg(app.theme.yellow).add_modifier(Modifier::ITALIC);
                }
            }
            if let Some(syntax_style) = crate::syntax::style_at(tokens, offset + byte, app.theme) {
                style = style.patch(syntax_style);
            }
            let pending_change = preview.as_ref().is_some_and(|preview| {
                preview
                    .changed
                    .iter()
                    .any(|range| range.contains(&(offset + byte)))
            });
            if pending_change {
                style = style.fg(app.theme.green).add_modifier(Modifier::BOLD);
            } else if selection
                .as_ref()
                .is_some_and(|range| range.contains(&(offset + byte)))
            {
                style = style.bg(app.theme.selection);
            }
            let rendered = if *g == "\t" { " ".repeat(w) } else { safe(g) };
            spans.push(Span::styled(rendered, style));
            display += w;
        }
        lines.push(Line::from(spans));
        rows.push((index, segment_start));
        offset += raw.len() + 1;
    }
    let cursor_visual = rows
        .iter()
        .enumerate()
        .filter(|(_, (logical, start))| *logical == row && *start <= column)
        .map(|(visual, _)| visual)
        .next_back()
        .unwrap_or(0);
    if app.follow_editor {
        if cursor_visual < app.editor_scroll {
            app.editor_scroll = cursor_visual;
        } else if cursor_visual >= app.editor_scroll + height {
            app.editor_scroll = cursor_visual + 1 - height;
        }
    }
    app.editor_scroll = app
        .editor_scroll
        .min(lines.len().saturating_sub(height.max(1)));
    let end = (app.editor_scroll + height).min(lines.len());
    app.editor_view_rows = rows[app.editor_scroll..end].to_vec();
    frame.render_widget(
        Paragraph::new(
            lines
                .into_iter()
                .skip(app.editor_scroll)
                .take(height)
                .collect::<Vec<_>>(),
        ),
        area,
    );
    let cursor_start = rows.get(cursor_visual).map_or(0, |(_, start)| *start);
    let cursor_column = column
        .saturating_sub(cursor_start)
        .min(width.saturating_sub(1));
    if app.focus == Focus::Editor
        && app.proposal.is_none()
        && app.pending.is_none()
        && app.live.permission.is_none()
        && cursor_visual >= app.editor_scroll
        && cursor_visual < app.editor_scroll + height
    {
        frame.set_cursor_position((
            area.x + cursor_column as u16,
            area.y + (cursor_visual - app.editor_scroll) as u16,
        ));
    }
}

struct ProposalPreview {
    text: String,
    changed: Vec<Range<usize>>,
    active_offset: usize,
}

fn proposal_preview(app: &App) -> Option<ProposalPreview> {
    let proposal = app.proposal.as_ref()?;
    let mut text = app.document.text[..proposal.range.start].to_owned();
    let mut changed = vec![];
    let mut source_offset = 0;
    let mut active_offset = text.len();
    for (index, hunk) in proposal.hunks.iter().enumerate() {
        text.push_str(&proposal.original[source_offset..hunk.range.start]);
        if index == proposal.active_hunk {
            active_offset = text.len();
        }
        if hunk.included {
            let start = text.len();
            text.push_str(&hunk.replacement);
            if start < text.len() {
                changed.push(start..text.len());
            }
        } else {
            text.push_str(&hunk.original);
        }
        source_offset = hunk.range.end;
    }
    text.push_str(&proposal.original[source_offset..]);
    text.push_str(&app.document.text[proposal.range.end..]);
    Some(ProposalPreview {
        text,
        changed,
        active_offset,
    })
}

fn line_display_position(text: &str, offset: usize) -> (usize, usize) {
    let before = &text[..offset.min(text.len())];
    let row = before.bytes().filter(|byte| *byte == b'\n').count();
    let column = display_width(before.rsplit('\n').next().unwrap_or(""));
    (row, column)
}

fn diff_background(
    base: ratatui::style::Color,
    color: ratatui::style::Color,
) -> ratatui::style::Color {
    use ratatui::style::Color;
    match (base, color) {
        (Color::Rgb(r, g, b), Color::Rgb(x, y, z)) => Color::Rgb(
            ((u16::from(r) * 4 + u16::from(x)) / 5) as u8,
            ((u16::from(g) * 4 + u16::from(y)) / 5) as u8,
            ((u16::from(b) * 4 + u16::from(z)) / 5) as u8,
        ),
        _ => base,
    }
}

/// Stronger highlights for the changed words within a paired replacement line.
fn changed_words(text: &str, other: &str, added: bool) -> Vec<Range<usize>> {
    use similar::ChangeTag;
    let diff = if added {
        similar::TextDiff::from_words(other, text)
    } else {
        similar::TextDiff::from_words(text, other)
    };
    let mut offset = 0;
    let mut ranges = vec![];
    for change in diff.iter_all_changes() {
        let relevant = if added {
            change.tag() != ChangeTag::Delete
        } else {
            change.tag() != ChangeTag::Insert
        };
        if relevant {
            let end = offset + change.value().len();
            if change.tag() != ChangeTag::Equal {
                ranges.push(offset..end);
            }
            offset = end;
        }
    }
    ranges
}

fn review_editor(frame: &mut Frame, app: &mut App) {
    use similar::{ChangeTag, DiffTag, TextDiff};
    let review = app.review.as_ref().unwrap();
    let area = app.editor_area;
    // Build an old side that retains kept and manual changes; only pending edits differ.
    let mut old = app.document.text.clone();
    for hunk in review.hunks.iter().rev().filter(|h| !h.resolved) {
        old.replace_range(hunk.range.clone(), &hunk.original);
    }
    let new = &app.document.text;
    let syntax = &mut app.tabs[app.active_tab].syntax;
    let language = syntax.language(app.document.path.as_deref());
    syntax.update(language, new);
    syntax.poll();
    let tokens = syntax.tokens();
    let old_lines = old.split_inclusive('\n').collect::<Vec<_>>();
    let new_lines = new.split_inclusive('\n').collect::<Vec<_>>();
    let diff = TextDiff::from_lines(&old, new);
    let digits = old_lines
        .len()
        .max(new_lines.len())
        .max(1)
        .to_string()
        .len();
    let gutter = (digits * 2 + 4).min(usize::from(area.width).saturating_sub(1));
    app.review_gutter = gutter;
    let width = usize::from(area.width).saturating_sub(gutter).max(1);
    let context = if review.expanded {
        old_lines.len().max(new_lines.len()) + 1
    } else {
        3
    };
    let mut lines = vec![];
    let mut positions = vec![];
    let mut row_hunks = vec![];
    let mut buttons = vec![];
    let mut cursor_visual = None;
    let (cursor_row, cursor_col) = (app.document.line_column().0, app.document.display_column());
    let selection = app.document.selection();
    let mut new_offsets = vec![0];
    for line in &new_lines {
        new_offsets.push(new_offsets.last().unwrap() + line.len());
    }
    let mut previous_end = 0;
    for group in diff.grouped_ops(context) {
        let Some(first) = group.first() else {
            continue;
        };
        let last = group.last().unwrap();
        if !review.expanded && first.new_range().start > previous_end {
            lines.push(Line::styled(
                "… unchanged lines · /changes expand",
                Style::default().fg(app.theme.muted),
            ));
            positions.push(None);
            row_hunks.push(None);
        }
        lines.push(Line::styled(
            format!(
                "@@ -{},{} +{},{} @@",
                first.old_range().start + 1,
                last.old_range().end - first.old_range().start,
                first.new_range().start + 1,
                last.new_range().end - first.new_range().start
            ),
            Style::default().fg(app.theme.accent),
        ));
        positions.push(None);
        row_hunks.push(None);
        previous_end = last.new_range().end;
        for op in group {
            let offset = new_offsets[op.new_range().start];
            let hunk = (op.tag() != DiffTag::Equal)
                .then(|| {
                    review.hunks.iter().enumerate().find_map(|(index, h)| {
                        (!h.resolved && h.range.start == offset).then_some(index)
                    })
                })
                .flatten();
            if let Some(index) = hunk {
                let prefix = format!(
                    "{} Change {} · ",
                    if index == review.active { ">" } else { " " },
                    index + 1
                );
                let keep_start = display_width(&prefix);
                let undo_start = keep_start + display_width("Ctrl+Enter Keep · ");
                buttons.push((
                    lines.len(),
                    index,
                    keep_start,
                    display_width("Ctrl+Enter Keep"),
                    true,
                ));
                buttons.push((
                    lines.len(),
                    index,
                    undo_start,
                    display_width("Ctrl+Backspace Undo"),
                    false,
                ));
                lines.push(Line::styled(
                    format!(
                        "{} Change {} · Ctrl+Enter Keep · Ctrl+Backspace Undo",
                        if index == review.active { ">" } else { " " },
                        index + 1
                    ),
                    Style::default().fg(if index == review.active {
                        app.theme.yellow
                    } else {
                        app.theme.muted
                    }),
                ));
                positions.push(None);
                row_hunks.push(Some(index));
            }
            for change in diff.iter_changes(&op) {
                let raw = change.value();
                let text = raw.trim_end_matches('\n').trim_end_matches('\r');
                let tag = change.tag();
                let color = match tag {
                    ChangeTag::Delete => app.theme.red,
                    ChangeTag::Insert => app.theme.green,
                    ChangeTag::Equal => app.theme.fg,
                };
                let background = if tag == ChangeTag::Equal {
                    app.theme.surface
                } else {
                    diff_background(app.theme.surface, color)
                };
                let background = if hunk == Some(review.active) {
                    diff_background(background, app.theme.yellow)
                } else {
                    background
                };
                let row_style = Style::default().fg(color).bg(background);
                let paired = if op.tag() == DiffTag::Replace {
                    if let Some(index) = change.old_index() {
                        new_lines
                            .get(op.new_range().start + index - op.old_range().start)
                            .filter(|_| {
                                op.new_range().start + index - op.old_range().start
                                    < op.new_range().end
                            })
                    } else if let Some(index) = change.new_index() {
                        old_lines
                            .get(op.old_range().start + index - op.new_range().start)
                            .filter(|_| {
                                op.old_range().start + index - op.new_range().start
                                    < op.old_range().end
                            })
                    } else {
                        None
                    }
                } else {
                    None
                };
                let highlights = paired
                    .map(|other| {
                        changed_words(
                            text,
                            other.trim_end_matches('\n').trim_end_matches('\r'),
                            tag == ChangeTag::Insert,
                        )
                    })
                    .unwrap_or_default();
                let old_number = change
                    .old_index()
                    .map(|i| (i + 1).to_string())
                    .unwrap_or_default();
                let new_number = change
                    .new_index()
                    .map(|i| (i + 1).to_string())
                    .unwrap_or_default();
                let sign = match tag {
                    ChangeTag::Delete => "−",
                    ChangeTag::Insert => "+",
                    ChangeTag::Equal => " ",
                };
                let mut spans = vec![Span::styled(
                    format!("{old_number:>digits$} {new_number:>digits$} {sign} "),
                    if hunk == Some(review.active) {
                        row_style.fg(app.theme.yellow).add_modifier(Modifier::BOLD)
                    } else {
                        row_style
                    },
                )];
                let mut display = 0;
                let mut segment_start = 0;
                let mut segment_width = 0;
                let breaks = word_wrapped_rows(text, width, true);
                let mut breaks = breaks.iter().skip(1).peekable();
                let finish = |lines: &mut Vec<Line<'static>>,
                              positions: &mut Vec<Option<(usize, usize)>>,
                              spans: &mut Vec<Span<'static>>,
                              start: usize,
                              segment_width: usize| {
                    spans.push(Span::styled(
                        " ".repeat(width.saturating_sub(segment_width)),
                        row_style,
                    ));
                    lines.push(Line::from(std::mem::take(spans)));
                    positions.push(change.new_index().map(|row| (row, start)));
                };
                for (byte, g) in text.grapheme_indices(true) {
                    let w = grapheme_width(g, display);
                    if breaks.peek().is_some_and(|row| row.start == byte) {
                        breaks.next();
                        finish(
                            &mut lines,
                            &mut positions,
                            &mut spans,
                            segment_start,
                            segment_width,
                        );
                        row_hunks.push(hunk);
                        spans.push(Span::styled(
                            format!(
                                "{}{}",
                                if hunk == Some(review.active) {
                                    ">"
                                } else {
                                    " "
                                },
                                " ".repeat(gutter.saturating_sub(1))
                            ),
                            if hunk == Some(review.active) {
                                row_style.fg(app.theme.yellow)
                            } else {
                                row_style
                            },
                        ));
                        segment_start = display;
                        segment_width = 0;
                    }
                    let mut style = row_style;
                    // Diff foregrounds take precedence on changed/deleted rows;
                    // unchanged live rows keep programming-language colors.
                    if tag == ChangeTag::Equal
                        && let Some(index) = change.new_index()
                        && let Some(syntax_style) =
                            crate::syntax::style_at(tokens, new_offsets[index] + byte, app.theme)
                    {
                        style = style.patch(syntax_style);
                    }
                    if highlights.iter().any(|r| r.contains(&byte)) {
                        style = style
                            .bg(diff_background(background, color))
                            .add_modifier(Modifier::BOLD);
                    }
                    if let Some(index) = change.new_index()
                        && selection
                            .as_ref()
                            .is_some_and(|r| r.contains(&(new_offsets[index] + byte)))
                    {
                        style = style.bg(app.theme.selection);
                    }
                    spans.push(Span::styled(
                        if g == "\t" { " ".repeat(w) } else { safe(g) },
                        style,
                    ));
                    display += w;
                    segment_width += w;
                }
                finish(
                    &mut lines,
                    &mut positions,
                    &mut spans,
                    segment_start,
                    segment_width,
                );
                row_hunks.push(hunk);
                if !raw.ends_with('\n') && tag != ChangeTag::Equal {
                    lines.push(Line::styled(
                        "\\ No newline at end of file",
                        Style::default().fg(app.theme.muted),
                    ));
                    positions.push(None);
                    row_hunks.push(hunk);
                }
            }
        }
    }
    if lines.is_empty() {
        // All changes manually protected: keep the live document editable.
        for (row, raw) in new.split('\n').enumerate() {
            for segment in word_wrapped_rows(raw, width, true) {
                let start = display_width(&raw[..segment.start]);
                let text = crop(
                    raw,
                    start,
                    display_width(&raw[..segment.end])
                        .saturating_sub(start)
                        .min(width),
                );
                lines.push(Line::from(format!("{}{}", " ".repeat(gutter), text)));
                positions.push(Some((row, start)));
                row_hunks.push(None);
            }
        }
    } else if new.ends_with('\n') || new.is_empty() {
        lines.push(Line::from(""));
        positions.push(Some((new_lines.len(), 0)));
        row_hunks.push(None);
    }
    if review.pending() == 0 && review.hunks.iter().any(|h| h.protected) {
        // Protected changes still need an explicit save/approval affordance.
        let label = "Manual adjustments · Ctrl+Enter Keep and save";
        let wrapped = wrapped(label, usize::from(area.width));
        let action = wrapped.iter().enumerate().find_map(|(row, line)| {
            line.find("Ctrl+Enter")
                .map(|start| (row, display_width(&line[..start])))
        });
        let count = wrapped.len();
        for (row, line) in wrapped.into_iter().enumerate() {
            lines.insert(
                row,
                Line::styled(line, Style::default().fg(app.theme.yellow)),
            );
            positions.insert(row, None);
            row_hunks.insert(row, None);
        }
        for (row, ..) in &mut buttons {
            *row += count;
        }
        if let Some((row, start)) = action {
            buttons.push((
                row,
                review.active,
                start,
                display_width("Ctrl+Enter Keep and save"),
                true,
            ));
        }
    }
    for (visual, position) in positions.iter().enumerate() {
        if position.is_some_and(|(row, start)| row == cursor_row && start <= cursor_col) {
            cursor_visual = Some(visual);
        }
    }
    // Keyboard navigation into collapsed context expands it without changing the document.
    if app.follow_editor && cursor_visual.is_none() && !review.expanded {
        app.review.as_mut().unwrap().expanded = true;
        review_editor(frame, app);
        return;
    }
    let height = usize::from(area.height);
    if let Some(cursor) = cursor_visual
        && app.follow_editor
    {
        if cursor < app.editor_scroll {
            app.editor_scroll = cursor;
        } else if cursor >= app.editor_scroll + height {
            app.editor_scroll = cursor + 1 - height;
        }
    }
    app.editor_scroll = app.editor_scroll.min(lines.len().saturating_sub(height));
    let end = (app.editor_scroll + height).min(lines.len());
    app.review_view_rows = positions[app.editor_scroll..end].to_vec();
    app.review_row_hunks = row_hunks[app.editor_scroll..end].to_vec();
    app.review_buttons = buttons
        .into_iter()
        .filter_map(|(row, index, start, length, keep)| {
            if row < app.editor_scroll || row >= end || start >= usize::from(area.width) {
                return None;
            }
            Some((
                Rect::new(
                    area.x + start as u16,
                    area.y + (row - app.editor_scroll) as u16,
                    length.min(usize::from(area.width) - start) as u16,
                    1,
                ),
                index,
                keep,
            ))
        })
        .collect();
    app.editor_view_rows = app
        .review_view_rows
        .iter()
        .map(|p| p.unwrap_or((0, 0)))
        .collect();
    frame.render_widget(
        Paragraph::new(
            lines
                .into_iter()
                .skip(app.editor_scroll)
                .take(height)
                .collect::<Vec<_>>(),
        ),
        area,
    );
    if app.focus == Focus::Editor
        && app.pending.is_none()
        && app.live.permission.is_none()
        && let Some(cursor) = cursor_visual
        && cursor >= app.editor_scroll
        && cursor < end
    {
        let start = positions[cursor].unwrap().1;
        frame.set_cursor_position((
            area.x
                + (gutter + cursor_col.saturating_sub(start)).min(usize::from(area.width) - 1)
                    as u16,
            area.y + (cursor - app.editor_scroll) as u16,
        ));
    }
}

fn chat(frame: &mut Frame, app: &mut App) {
    let block = pane("", app.focus == Focus::Chat, app).padding(Padding::new(1, 1, 0, 0));
    let inside = block.inner(app.chat_area);
    frame.render_widget(block, app.chat_area);
    let composer_width = usize::from(inside.width.saturating_sub(2)).max(1);
    let composer_height = (composer_rows(&app.composer, composer_width).len() as u16 + 3)
        .clamp(4, 7)
        .min(inside.height);
    let hint_height = u16::from(inside.height > composer_height);
    let error_lines = if matches!(app.level, Level::Error) {
        wrapped(
            &format!("ERROR: {}", safe(&app.status)),
            usize::from(inside.width).max(1),
        )
    } else {
        vec![]
    };
    let error_height = error_lines.len().min(3) as u16;
    let error_height =
        error_height.min(inside.height.saturating_sub(composer_height + hint_height));
    let areas = Layout::vertical([
        Constraint::Min(0),
        Constraint::Length(error_height),
        Constraint::Length(hint_height),
        Constraint::Length(composer_height),
    ])
    .split(inside);
    let width = usize::from(areas[0].width).max(1);
    let (lines, positions) = chat_render_lines(app, width);
    let max_scroll = lines.len().saturating_sub(usize::from(areas[0].height));
    if app.follow_chat {
        app.chat_scroll = max_scroll;
    }
    app.chat_scroll = app.chat_scroll.min(max_scroll);
    if app.chat_scroll == max_scroll {
        app.follow_chat = app.message_selection.is_none();
    }
    app.chat_history_area = areas[0];
    app.chat_view_rows = positions
        .into_iter()
        .skip(app.chat_scroll)
        .take(usize::from(areas[0].height))
        .collect();
    frame.render_widget(
        Paragraph::new(lines.into_iter().skip(app.chat_scroll).collect::<Vec<_>>()),
        areas[0],
    );
    frame.render_widget(
        Paragraph::new(error_lines.join("\n")).style(Style::default().fg(app.theme.red)),
        areas[1],
    );
    let preview = if let Some(label) = app.selection_label() {
        label
    } else if let Some(a) = &app.attachment {
        format!(
            "Context: {} · {} bytes{}",
            a.label,
            a.text.len(),
            if a.revision != app.document.revision {
                " · STALE"
            } else {
                ""
            }
        )
    } else {
        "Enter submits · Ctrl+J newline · Tab focus".into()
    };
    frame.render_widget(
        Paragraph::new(preview).style(Style::default().fg(app.theme.muted)),
        areas[2],
    );
    let input = Block::default()
        // Preserve an editable row on tiny terminals; otherwise separate the
        // prompt text from its identity footer with a full blank surface row.
        .padding(Padding::new(
            1,
            1,
            u16::from(areas[3].height > 3),
            if areas[3].height > 2 { 2 } else { 1 },
        ))
        .style(Style::default().bg(app.theme.surface).fg(app.theme.fg));
    let input_area = input.inner(areas[3]);
    app.composer_area = input_area;
    frame.render_widget(input, areas[3]);
    if areas[3].height > 0 {
        let identity = Line::from(vec![
            Span::styled(safe(&app.agents[app.agent].name), speaker_style(false, app)),
            Span::styled(
                match app.agent_mode() {
                    AgentMode::Chat => " Chat",
                    AgentMode::Agent => " Agent",
                },
                Style::default().fg(app.theme.muted),
            ),
            Span::styled(
                format!(" · {}", model_label(&app.config.model)),
                Style::default().fg(app.theme.muted),
            ),
        ]);
        frame.render_widget(
            Paragraph::new(identity)
                .style(Style::default().fg(app.theme.muted).bg(app.theme.surface)),
            Rect::new(
                areas[3].x + 1,
                areas[3].bottom() - 1,
                areas[3].width.saturating_sub(2),
                1,
            ),
        );
    }
    let rows = composer_rows(&app.composer, usize::from(input_area.width).max(1));
    let cursor_row = rows
        .iter()
        .rposition(|row| row.start <= app.composer_cursor)
        .unwrap_or(0);
    let cursor_col =
        composer_display_width(&app.composer[rows[cursor_row].start..app.composer_cursor]);
    let vertical = cursor_row.saturating_sub(usize::from(input_area.height).saturating_sub(1));
    app.composer_view_rows = rows
        .iter()
        .copied()
        .skip(vertical)
        .take(usize::from(input_area.height))
        .collect();
    let selection = app.composer_selection();
    let input_lines = rows
        .iter()
        .skip(vertical)
        .map(|row| {
            let mut column = 0;
            let spans = app.composer[row.start..row.end]
                .grapheme_indices(true)
                .map(|(byte, grapheme)| {
                    let width = grapheme_width(grapheme, column);
                    column += width;
                    let style = if selection
                        .as_ref()
                        .is_some_and(|range| range.contains(&(row.start + byte)))
                    {
                        Style::default().bg(app.theme.selection)
                    } else {
                        Style::default().bg(app.theme.surface)
                    };
                    Span::styled(
                        if grapheme == "\t" {
                            " ".repeat(width.min(usize::from(input_area.width)))
                        } else {
                            safe(grapheme)
                        },
                        style,
                    )
                })
                .collect::<Vec<_>>();
            Line::from(spans)
        })
        .collect::<Vec<_>>();
    frame.render_widget(Paragraph::new(input_lines), input_area);
    if app.focus == Focus::Chat
        && app.proposal.is_none()
        && app.pending.is_none()
        && app.live.permission.is_none()
        && input_area.width > 0
        && input_area.height > 0
    {
        frame.set_cursor_position((
            input_area.x + cursor_col.min(usize::from(input_area.width.saturating_sub(1))) as u16,
            input_area.y + (cursor_row - vertical) as u16,
        ));
    }
    let choices = app.completions();
    if app.focus == Focus::Chat && !choices.is_empty() && areas[0].height > 0 {
        let height = (choices.len() as u16).min(6).min(areas[0].height);
        let popup = Rect::new(
            areas[0].x,
            areas[0].bottom() - height,
            areas[0].width,
            height,
        );
        let start = app.completion.saturating_sub(usize::from(height) - 1);
        app.popup_choice_area = popup;
        app.popup_choice_start = start;
        let suggestions = choices
            .iter()
            .enumerate()
            .skip(start)
            .take(usize::from(height))
            .map(|(i, c)| {
                Line::styled(
                    format!("{} {c}", if i == app.completion { ">" } else { " " }),
                    Style::default().fg(app.theme.accent).bg(app.theme.bg),
                )
            })
            .collect::<Vec<_>>();
        frame.render_widget(Clear, popup);
        frame.render_widget(Paragraph::new(suggestions), popup);
    }
}

const SPINNER_FRAMES: [&str; 10] = ["⠋", "⠙", "⠹", "⠸", "⠼", "⠴", "⠦", "⠧", "⠇", "⠏"];

/// Interpolate around the RGB hue wheel independently of the glyph cycle.
fn spinner_color(frame: usize) -> Color {
    let phase = frame % 120;
    let rising = ((phase % 20) * 255 / 20) as u8;
    let falling = 255 - rising;
    match phase / 20 {
        0 => Color::Rgb(255, rising, 0),
        1 => Color::Rgb(falling, 255, 0),
        2 => Color::Rgb(0, 255, rising),
        3 => Color::Rgb(0, falling, 255),
        4 => Color::Rgb(rising, 0, 255),
        _ => Color::Rgb(255, 0, falling),
    }
}

/// Display namespaces with one colon, preserving size tags within model names.
fn model_label(model: &str) -> String {
    if model == "mock" {
        "mock (offline)".into()
    } else if let Some((provider, name)) = model.split_once("::") {
        format!("{}:{}", safe(provider), safe(name))
    } else {
        safe(model)
    }
}

fn speaker_style(submitted: bool, app: &App) -> Style {
    Style::default()
        .fg(if submitted {
            app.theme.green
        } else {
            app.theme.accent
        })
        .add_modifier(Modifier::BOLD)
}

/// Color Markdown source without hiding syntax, fetching links, or interpreting
/// terminal escapes. Parser offsets let nested styles survive soft wrapping and
/// avoid treating escaped markers or intraword underscores as emphasis.
fn markdown_reply_lines(text: &str, width: usize, app: &App) -> Vec<Line<'static>> {
    use pulldown_cmark::{Event, Options, Parser, Tag};
    let text = safe(text);
    let base = Style::default().fg(app.theme.fg).bg(app.theme.bg);
    let mut highlights = Parser::new_ext(
        &text,
        Options::ENABLE_STRIKETHROUGH | Options::ENABLE_TABLES,
    )
    .into_offset_iter()
    .filter_map(|(event, range)| {
        let style = match event {
            Event::Start(Tag::Heading { .. } | Tag::Strong) => Style::default()
                .fg(app.theme.accent)
                .add_modifier(Modifier::BOLD),
            Event::Start(Tag::Emphasis) => Style::default()
                .fg(app.theme.yellow)
                .add_modifier(Modifier::ITALIC),
            Event::Start(Tag::CodeBlock(_)) | Event::Code(_) => {
                Style::default().fg(app.theme.green)
            }
            Event::Start(Tag::Link { .. } | Tag::Image { .. }) => Style::default()
                .fg(app.theme.accent)
                .add_modifier(Modifier::UNDERLINED),
            Event::Start(Tag::BlockQuote(_)) | Event::Rule => Style::default().fg(app.theme.muted),
            Event::Start(Tag::Strikethrough) => Style::default()
                .fg(app.theme.muted)
                .add_modifier(Modifier::CROSSED_OUT),
            _ => return None,
        };
        Some((range, style))
    })
    .collect::<Vec<_>>();
    // Stable ordering retains parent-before-child precedence at equal offsets.
    highlights.sort_by_key(|(range, _)| range.start);
    let mut highlights = highlights.into_iter().peekable();
    let mut active: Vec<(Range<usize>, Style)> = vec![];
    let mut lines = vec![];
    let mut offset = 0;
    let width = width.max(1);
    for raw in text.split('\n') {
        let mut spans = vec![];
        let mut column = 0;
        let breaks = composer_rows(raw, width);
        let mut breaks = breaks.iter().skip(1).peekable();
        for (byte, grapheme) in raw.grapheme_indices(true) {
            let position = offset + byte;
            while highlights
                .peek()
                .is_some_and(|(range, _)| range.start <= position)
            {
                active.push(highlights.next().unwrap());
            }
            active.retain(|(range, _)| range.end > position);
            let style = active
                .iter()
                .fold(base, |style, (_, overlay)| style.patch(*overlay));
            let mut w = grapheme_width(grapheme, column);
            if breaks.peek().is_some_and(|row| row.start == byte) {
                breaks.next();
                lines.push(Line::from(std::mem::take(&mut spans)));
                column = 0;
                w = grapheme_width(grapheme, 0);
            }
            spans.push(Span::styled(
                if grapheme == "\t" {
                    " ".repeat(w.min(width.saturating_sub(column)))
                } else if grapheme.chars().all(char::is_whitespace) && column + w > width {
                    String::new()
                } else {
                    grapheme.into()
                },
                style,
            ));
            column += w;
        }
        lines.push(Line::from(spans));
        offset += raw.len() + 1;
    }
    lines
}

#[cfg(test)]
fn chat_lines(app: &App, width: usize) -> Vec<Line<'static>> {
    chat_render_lines(app, width).0
}

fn chat_render_lines(
    app: &App,
    width: usize,
) -> (Vec<Line<'static>>, Vec<Option<crate::app::ChatRow>>) {
    let mut lines = vec![];
    let mut positions = vec![];
    for (index, message) in app.messages.iter().enumerate() {
        let submitted = message.role == "you";
        let background = if submitted {
            app.theme.surface
        } else {
            app.theme.bg
        };
        let content_width = if submitted {
            width.saturating_sub(2).max(1)
        } else {
            width
        };
        let padded = |text: String| {
            if submitted {
                let padding = width.saturating_sub(display_width(&text) + 1);
                format!(" {text}{}", " ".repeat(padding))
            } else {
                text
            }
        };
        if submitted {
            lines.push(Line::styled(
                " ".repeat(width),
                Style::default().bg(background),
            ));
        }
        let name = match message.role.as_str() {
            "you" => "You",
            "assistant" | "mock" => message
                .agent
                .as_deref()
                .unwrap_or(&app.agents[app.agent].name),
            role => role,
        };
        let heading = format!("{}:", safe(name));
        lines.extend(
            wrapped(&heading, content_width).into_iter().map(|line| {
                Line::styled(padded(line), speaker_style(submitted, app).bg(background))
            }),
        );
        if app.active_message_index() == Some(index)
            && let Some(label) = app.activity_label()
        {
            let activity = format!(
                "{} {label}... · Esc cancels",
                SPINNER_FRAMES[app.animation_frame % SPINNER_FRAMES.len()]
            );
            lines.extend(
                wrapped(&activity, width)
                    .into_iter()
                    .enumerate()
                    .map(|(row, line)| {
                        if row == 0 {
                            let glyph_end = line.chars().next().map_or(0, char::len_utf8);
                            Line::from(vec![
                                Span::styled(
                                    line[..glyph_end].to_owned(),
                                    Style::default().fg(spinner_color(app.animation_frame)),
                                ),
                                Span::styled(
                                    line[glyph_end..].to_owned(),
                                    Style::default().fg(app.theme.muted),
                                ),
                            ])
                        } else {
                            Line::styled(line, Style::default().fg(app.theme.muted))
                        }
                    }),
            );
        }
        let body_start = lines.len();
        if matches!(message.role.as_str(), "assistant" | "mock") {
            lines.extend(markdown_reply_lines(&message.text, content_width, app));
        } else {
            lines.extend(
                wrapped(&message.text, content_width)
                    .into_iter()
                    .map(|line| {
                        Line::styled(
                            padded(line),
                            Style::default().fg(app.theme.fg).bg(background),
                        )
                    }),
            );
        }
        positions.resize(body_start, None);
        let text = safe(&message.text);
        let rows = composer_rows(&text, content_width);
        for (line, row) in lines[body_start..].iter_mut().zip(rows) {
            let left = usize::from(submitted);
            if let Some(selection) = &app.message_selection
                && selection.message == index
            {
                let range =
                    selection.anchor.min(selection.cursor)..selection.anchor.max(selection.cursor);
                highlight_chat_selection(line, &text, row, left, &range, app.theme.selection);
            }
            positions.push(Some(crate::app::ChatRow {
                message: index,
                row,
                left,
            }));
        }
        if matches!(message.role.as_str(), "assistant" | "mock")
            && app.active_message_index() != Some(index)
            && let Some(model) = &message.model
        {
            let mut footer = model_label(model);
            if model != "mock" {
                let usage = message.usage.as_ref();
                let input = usage.map_or_else(
                    || "?".into(),
                    |u| token_count(u.input_tokens, u.input_unknown || u.rounds == 0),
                );
                let output = usage.map_or_else(
                    || "?".into(),
                    |u| token_count(u.output_tokens, u.output_unknown || u.rounds == 0),
                );
                let speed = usage
                    .and_then(|u| u.tokens_per_second())
                    .map_or_else(|| "?".into(), |r| format!("{r:.1}"));
                footer.push_str(&format!(" · in {input} out {output} · {speed} tk/s"));
            }
            lines.extend(wrapped(&footer, width).into_iter().map(|line| {
                Line::styled(line, Style::default().fg(app.theme.muted).bg(app.theme.bg))
            }));
        }
        if submitted {
            lines.push(Line::styled(
                " ".repeat(width),
                Style::default().bg(background),
            ));
        }
        lines.push(Line::from(""));
    }
    positions.resize(lines.len(), None);
    (lines, positions)
}

fn highlight_chat_selection(
    line: &mut Line<'static>,
    text: &str,
    row: crate::app::ComposerRow,
    left: usize,
    selection: &Range<usize>,
    color: Color,
) {
    let mut columns = vec![];
    let mut column = left;
    for (byte, grapheme) in text[row.start..row.end].grapheme_indices(true) {
        let width = grapheme_width(grapheme, column - left);
        if selection.contains(&(row.start + byte)) {
            columns.push(column..column + width);
        }
        column += width;
    }
    let mut column = 0;
    line.spans = line
        .spans
        .iter()
        .flat_map(|span| {
            span.content
                .graphemes(true)
                .map(|grapheme| {
                    let width = display_width(grapheme);
                    let selected = columns.iter().any(|range| range.contains(&column));
                    column += width;
                    Span::styled(
                        grapheme.to_owned(),
                        if selected {
                            span.style.bg(color)
                        } else {
                            span.style
                        },
                    )
                })
                .collect::<Vec<_>>()
        })
        .collect();
}

fn explorer(frame: &mut Frame, app: &mut App) {
    let block = pane(" ", app.focus == Focus::Files, app);
    let mut area = block.inner(app.sidebar_area);
    area.height = area.height.saturating_sub(2);
    frame.render_widget(block, app.sidebar_area);
    let Some(e) = app.explorer.as_mut() else {
        return;
    };
    let height = usize::from(area.height.saturating_sub(1));
    if e.follow_selection && e.selected < e.scroll {
        e.scroll = e.selected;
    }
    if e.follow_selection && height > 0 && e.selected >= e.scroll + height {
        e.scroll = e.selected + 1 - height;
    }
    let mut lines = vec![Line::styled(
        safe(&e.path.display().to_string()),
        Style::default().fg(app.theme.muted),
    )];
    for (i, entry) in e.entries.iter().enumerate().skip(e.scroll).take(height) {
        let open = app
            .tabs
            .iter()
            .any(|tab| tab.document.path.as_ref() == Some(&entry.path));
        let active = app.document.path.as_ref() == Some(&entry.path);
        let mut style = Style::default()
            .fg(if entry.directory || open {
                app.theme.accent
            } else {
                app.theme.fg
            })
            .bg(if i == e.selected || e.marked.contains(&entry.path) {
                app.theme.selection
            } else {
                app.theme.bg
            });
        if active {
            style = style.add_modifier(Modifier::BOLD);
        }
        let relative = entry
            .path
            .strip_prefix(&app.launch_root)
            .ok()
            .map(|path| path.to_string_lossy().replace('\\', "/"));
        let badge = relative
            .as_deref()
            .and_then(|path| app.git_status.get(path))
            .map(|status| format!(" {status}"))
            .unwrap_or_default();
        lines.push(Line::styled(
            format!(
                "{} {}{} {}{}{}{}",
                if i == e.selected { ">" } else { " " },
                if e.marked.contains(&entry.path) {
                    "*"
                } else {
                    " "
                },
                "  ".repeat(entry.depth),
                if entry.directory {
                    if e.expanded.contains(&entry.path) {
                        "▾"
                    } else {
                        "▸"
                    }
                } else {
                    " "
                },
                safe(&entry.name),
                if entry.directory { "/" } else { "" },
                badge
            ),
            style,
        ));
    }
    frame.render_widget(Paragraph::new(lines), area);
}

fn truncate(text: &str, width: usize) -> String {
    let mut used = 0;
    text.graphemes(true)
        .take_while(|g| {
            used += display_width(g);
            used <= width
        })
        .collect()
}

fn git_sidebar_header(frame: &mut Frame, app: &mut App) {
    use crate::git::{Area, SidebarTab};
    let rect = app.sidebar_area;
    let count = app.git.snapshot.as_ref().map_or(0, |s| s.changes.len());
    let titles = [
        "Files".to_string(),
        if rect.width < 18 {
            "Git".into()
        } else {
            format!("Git ({count})")
        },
    ];
    let mut x = rect.x + 1;
    for (index, title) in titles.into_iter().enumerate() {
        let desired = if index == 0 && rect.width < 12 {
            5
        } else {
            display_width(&title) as u16 + 1
        };
        let width = desired.min(rect.right().saturating_sub(x + 1));
        x = x.min(rect.right().saturating_sub(1));
        let area = Rect::new(x, rect.y, width, 1);
        app.git.tab_areas[index] = area;
        let selected = (index == 0) == (app.git.tab == SidebarTab::Files);
        frame.render_widget(
            Paragraph::new(title).style(
                Style::default()
                    .fg(if selected {
                        app.theme.accent
                    } else {
                        app.theme.muted
                    })
                    .bg(
                        if selected && app.focus == Focus::Files && app.git.area == Area::Tabs {
                            app.theme.selection
                        } else {
                            app.theme.bg
                        },
                    )
                    .add_modifier(if selected {
                        Modifier::BOLD
                    } else {
                        Modifier::empty()
                    }),
            ),
            area,
        );
        x = x.saturating_add(width + u16::from(rect.width >= 12));
    }
}

fn git_bottom(frame: &mut Frame, app: &mut App) {
    use crate::git::Area;
    let rect = app.sidebar_area;
    if rect.height < 3 {
        return;
    }
    let inner = Rect::new(
        rect.x + 1,
        rect.bottom() - 2,
        rect.width.saturating_sub(2),
        1,
    );
    let hint_rect = Rect::new(inner.x, inner.y - 1, inner.width, 1);
    let Some(snapshot) = &app.git.snapshot else {
        frame.render_widget(
            Paragraph::new(if app.git.job.is_some() {
                "Git: refreshing…"
            } else {
                "No Git repository"
            })
            .style(Style::default().fg(app.theme.muted)),
            inner,
        );
        return;
    };
    let focused = app.focus == Focus::Files && app.git.area == Area::Controls;
    let control = app.git.hovered_control.unwrap_or(app.git.control);
    let hint = if let Some(operation) = &app.git.running {
        format!(
            "{} {}",
            ["⠋", "⠙", "⠹", "⠸"][app.animation_frame % 4],
            operation.label()
        )
    } else if focused || app.git.hovered_control.is_some() {
        match control {
            0 => format!(
                "{} · Enter: branch actions",
                snapshot.upstream.as_deref().unwrap_or("No upstream")
            ),
            1 => format!("Pull {} commits · Enter", snapshot.behind),
            2 if snapshot.upstream.is_none() => "Publish branch · Enter".into(),
            2 => format!("Push {} commits · Enter", snapshot.ahead),
            _ => "Sync: fetch → pull → push".into(),
        }
    } else if let Some(operation) = snapshot.operation {
        operation.into()
    } else if app.git.tab == crate::git::SidebarTab::Git {
        match app.git.area {
            Area::Composer => "Ctrl+Enter Commit · F6 Tools".into(),
            Area::List => "Space ± · Enter Diff · F6 Focus".into(),
            _ => "←/→ Tabs · F6 Focus".into(),
        }
    } else {
        "F6 Focus · Shift+F10 Actions".into()
    };
    frame.render_widget(
        Paragraph::new(safe(&hint)).style(Style::default().fg(app.theme.muted)),
        hint_rect,
    );
    let pull = format!("↓{}", snapshot.behind);
    let push = if snapshot.upstream.is_none() {
        "↑?".into()
    } else {
        format!("↑{}", snapshot.ahead)
    };
    let reserved = (display_width(&pull) + display_width(&push) + 6) as u16;
    let branch_width = inner.width.saturating_sub(reserved).max(1).min(inner.width);
    let labels = [format!("{} ▾", snapshot.branch), pull, push, "⟳".into()];
    let mut x = inner.x;
    for (index, label) in labels.iter().enumerate() {
        let available = inner.right().saturating_sub(x);
        let width = if index == 0 {
            branch_width
        } else {
            (display_width(label) as u16 + 1).min(available)
        };
        let area = Rect::new(x, inner.y, width.min(available), 1);
        app.git.control_areas.push(area);
        let label = if index == 0 && display_width(label) > usize::from(width) {
            format!(
                "{}…",
                truncate(&snapshot.branch, usize::from(width.saturating_sub(1)))
            )
        } else {
            label.clone()
        };
        frame.render_widget(
            Paragraph::new(label).style(Style::default().fg(app.theme.accent).bg(
                if focused && app.git.control == index {
                    app.theme.selection
                } else {
                    app.theme.bg
                },
            )),
            area,
        );
        x = x.saturating_add(width);
    }
}

fn git_sidebar(frame: &mut Frame, app: &mut App) {
    use crate::git::{Area, Row};
    let block = pane("", app.focus == Focus::Files, app);
    let mut area = block.inner(app.sidebar_area);
    frame.render_widget(block, app.sidebar_area);
    area.height = area.height.saturating_sub(2);
    if area.height == 0 {
        return;
    }
    if let Some(error) = &app.git.error {
        frame.render_widget(
            Paragraph::new(wrapped(&safe(error), usize::from(area.width)).join("\n"))
                .style(Style::default().fg(app.theme.muted)),
            area,
        );
        return;
    }
    if app.git.snapshot.is_none() {
        frame.render_widget(
            Paragraph::new("Loading Git status…").style(Style::default().fg(app.theme.muted)),
            area,
        );
        return;
    }
    let message = &app.git.message;
    let wrapped_rows = crate::app::composer_rows(&message.text, usize::from(area.width).max(1));
    // Grow with visual lines, reserving space for the button and file list.
    let minimum = if area.height >= 9 { 3 } else { 1 };
    let maximum = usize::from(area.height.saturating_sub(4))
        .max(1)
        .min(usize::from(area.height / 2).max(1));
    let text_height = wrapped_rows.len().max(minimum).min(maximum);
    let composer_height = (text_height as u16 + 1).min(area.height);
    let composer = Rect::new(
        area.x,
        area.y,
        area.width,
        composer_height.saturating_sub(1),
    );
    app.git.composer_area = composer;
    let (row, column) = crate::git::message_cursor(message, &wrapped_rows);
    let start = row.saturating_sub(usize::from(composer.height.saturating_sub(1)));
    app.git.composer_scroll = start;
    let lines = if message.text.is_empty() {
        vec![Line::styled(
            "Commit message…",
            Style::default().fg(app.theme.muted),
        )]
    } else {
        wrapped_rows
            .iter()
            .skip(start)
            .take(usize::from(composer.height))
            .map(|row| {
                let mut column = 0;
                let selection = message.selection();
                let spans = message.text[row.start..row.end]
                    .grapheme_indices(true)
                    .map(|(byte, grapheme)| {
                        let width = grapheme_width(grapheme, column);
                        column += width;
                        let style = if selection
                            .as_ref()
                            .is_some_and(|range| range.contains(&(row.start + byte)))
                        {
                            Style::default().bg(app.theme.selection)
                        } else {
                            Style::default()
                        };
                        Span::styled(
                            if grapheme == "\t" {
                                " ".repeat(width)
                            } else {
                                safe(grapheme)
                            },
                            style,
                        )
                    })
                    .collect::<Vec<_>>();
                Line::from(spans)
            })
            .collect()
    };
    frame.render_widget(
        Paragraph::new(lines).style(Style::default().bg(app.theme.surface).fg(app.theme.fg)),
        composer,
    );
    if app.focus == Focus::Files
        && app.git.area == Area::Composer
        && composer.width > 0
        && composer.height > 0
    {
        frame.set_cursor_position((
            composer.x + column.min(usize::from(composer.width - 1)) as u16,
            composer.y + (row - start).min(usize::from(composer.height - 1)) as u16,
        ));
    }
    let commit = Rect::new(area.x, area.y + composer_height - 1, area.width, 1);
    app.git.commit_area = commit;
    frame.render_widget(
        Paragraph::new(
            if app
                .git
                .snapshot
                .as_ref()
                .is_some_and(|s| s.changes.iter().any(crate::git::Change::staged))
            {
                "[Commit staged]"
            } else {
                "[Commit]"
            },
        )
        .style(Style::default().fg(if app.git_commit_enabled() {
            app.theme.green
        } else {
            app.theme.muted
        })),
        commit,
    );
    let list = Rect::new(
        area.x,
        area.y + composer_height,
        area.width,
        area.height - composer_height,
    );
    let rows = app.git.rows();
    let height = usize::from(list.height);
    if app.git.follow_selection && app.git.selected < app.git.scroll {
        app.git.scroll = app.git.selected;
    }
    if app.git.follow_selection && height > 0 && app.git.selected >= app.git.scroll + height {
        app.git.scroll = app.git.selected + 1 - height;
    }
    for (visible, (index, row)) in rows
        .iter()
        .enumerate()
        .skip(app.git.scroll)
        .take(height)
        .enumerate()
    {
        let rect = Rect::new(list.x, list.y + visible as u16, list.width, 1);
        let button = Rect::new(
            rect.right().saturating_sub(3).max(rect.x),
            rect.y,
            3.min(rect.width),
            1,
        );
        app.git.row_areas.push((rect, index, button));
        let selected =
            app.focus == Focus::Files && app.git.area == Area::List && app.git.selected == index;
        let (label, color, marked, staged) = match row {
            Row::Header(staged) => {
                let count = app.git.snapshot.as_ref().map_or(0, |s| {
                    s.changes
                        .iter()
                        .filter(|c| if *staged { c.staged() } else { c.unstaged() })
                        .count()
                });
                let open = if *staged {
                    app.git.staged_open
                } else {
                    app.git.changes_open
                };
                (
                    format!(
                        "{} {} ({count})",
                        if open { "▾" } else { "▸" },
                        if *staged { "Staged Changes" } else { "Changes" }
                    ),
                    app.theme.accent,
                    false,
                    *staged,
                )
            }
            Row::File(index, staged) => {
                let Some(snapshot) = &app.git.snapshot else {
                    continue;
                };
                let change = &snapshot.changes[*index];
                let status = if change.conflict {
                    'U'
                } else if *staged {
                    change.index
                } else {
                    change.worktree
                };
                let dirty = app.tabs.iter().any(|tab| {
                    tab.document.unsaved_changes()
                        && tab.document.path.as_ref() == Some(&snapshot.root.join(&change.path))
                });
                let rename = change
                    .original
                    .as_ref()
                    .map_or(String::new(), |old| format!(" ← {}", old.display()));
                (
                    format!(
                        " {} {}{}{}",
                        status,
                        safe(&change.path.display().to_string()),
                        safe(&rename),
                        if dirty { " · unsaved" } else { "" }
                    ),
                    if change.conflict {
                        app.theme.yellow
                    } else if status == 'D' {
                        app.theme.red
                    } else {
                        app.theme.fg
                    },
                    app.git.marked.contains(&change.path),
                    *staged,
                )
            }
        };
        let style = Style::default().fg(color).bg(if selected || marked {
            app.theme.selection
        } else {
            app.theme.bg
        });
        frame.render_widget(Paragraph::new(label).style(style), rect);
        frame.render_widget(
            Paragraph::new(if staged { "[−]" } else { "[+]" }).style(style),
            button,
        );
    }
}

fn git_diff(frame: &mut Frame, app: &mut App) {
    use crate::git_diff::View;
    let Some(diff) = &mut app.git.diff else {
        return;
    };
    let area = app.editor_area;
    diff.prepare(app.git.diff_view, usize::from(area.width));
    app.editor_view_rows.clear();
    app.review_view_rows.clear();
    if area.is_empty() {
        return;
    }
    let label = format!(
        "[▤ {} ▾]",
        if app.git.diff_view == View::Auto {
            format!("Auto: {}", diff.resolved.label())
        } else if app.git.diff_view != diff.resolved {
            format!("{} → {}", app.git.diff_view.label(), diff.resolved.label())
        } else {
            app.git.diff_view.label().into()
        }
    );
    let button_width = (display_width(&label) as u16).min(area.width);
    let button = Rect::new(area.right() - button_width, area.y, button_width, 1);
    app.git.diff_view_area = button;
    frame.render_widget(
        Paragraph::new(safe(&diff.title)).style(Style::default().fg(app.theme.accent)),
        Rect::new(area.x, area.y, area.width - button_width, 1),
    );
    frame.render_widget(
        Paragraph::new(label).style(
            Style::default()
                .fg(app.theme.accent)
                .bg(app.theme.selection),
        ),
        button,
    );
    if area.height > 1 {
        let newline = if diff.old.last().is_some_and(|line| !line.ends_with('\n'))
            || diff.new.last().is_some_and(|line| !line.ends_with('\n'))
        {
            " · No final newline"
        } else {
            ""
        };
        let summary = if diff.summary.is_some() {
            "Text preview unavailable · Enter Open file · Esc Close".into()
        } else if diff.resolved == View::Raw {
            format!(
                "Raw patch · +{} −{}{} · v Auto · Enter Edit · Esc Close",
                diff.added, diff.removed, newline
            )
        } else {
            format!(
                "Change {} of {} · +{} −{}{} · n/p Changes · v View · Enter Edit · Esc Close",
                diff.current_change(),
                diff.changes,
                diff.added,
                diff.removed,
                newline
            )
        };
        frame.render_widget(
            Paragraph::new(summary).style(Style::default().fg(app.theme.muted)),
            Rect::new(area.x, area.y + 1, area.width, 1),
        );
    }
    let half = area.width.saturating_sub(1) / 2;
    if area.height > 2 {
        if diff.resolved == View::SideBySide {
            frame.render_widget(
                Paragraph::new("Before").style(Style::default().fg(app.theme.muted)),
                Rect::new(area.x, area.y + 2, half, 1),
            );
            frame.render_widget(
                Paragraph::new("After").style(Style::default().fg(app.theme.muted)),
                Rect::new(area.x + half + 1, area.y + 2, half, 1),
            );
        } else {
            frame.render_widget(
                Paragraph::new(if diff.resolved == View::Raw {
                    "Raw patch · v returns to Auto"
                } else {
                    "OLD  NEW · Full file · − Removed  + Added"
                })
                .style(Style::default().fg(app.theme.muted)),
                Rect::new(area.x, area.y + 2, area.width, 1),
            );
        }
    }
    for (offset, row) in diff
        .visual
        .iter()
        .skip(diff.scroll)
        .take(usize::from(area.height.saturating_sub(3)))
        .enumerate()
    {
        let y = area.y + 3 + offset as u16;
        if let Some(raw) = &row.raw {
            frame.render_widget(
                Paragraph::new(safe(raw)).style(Style::default().fg(if raw.starts_with('+') {
                    app.theme.green
                } else if raw.starts_with('-') {
                    app.theme.red
                } else {
                    app.theme.fg
                })),
                Rect::new(area.x, y, area.width, 1),
            );
            continue;
        }
        if diff.resolved == View::SideBySide {
            git_diff_line(
                frame,
                diff,
                row,
                true,
                Rect::new(area.x, y, half, 1),
                app.theme,
                false,
            );
            frame.render_widget(
                Paragraph::new("│").style(Style::default().fg(app.theme.muted)),
                Rect::new(area.x + half, y, 1, 1),
            );
            git_diff_line(
                frame,
                diff,
                row,
                false,
                Rect::new(area.x + half + 1, y, half, 1),
                app.theme,
                false,
            );
        } else {
            git_diff_line(
                frame,
                diff,
                row,
                row.new.is_none(),
                Rect::new(area.x, y, area.width, 1),
                app.theme,
                true,
            );
        }
    }
    if diff.visual.is_empty() && area.height > 3 {
        frame.render_widget(
            Paragraph::new("Empty file · no textual changes")
                .style(Style::default().fg(app.theme.muted)),
            Rect::new(area.x, area.y + 3, area.width, 1),
        );
    }
}

fn git_diff_line(
    frame: &mut Frame,
    diff: &crate::git_diff::Diff,
    row: &crate::git_diff::VisualRow,
    old: bool,
    area: Rect,
    theme: crate::config::Theme,
    inline: bool,
) {
    let cell = if old { &row.old } else { &row.new };
    let Some(cell) = cell else {
        return;
    };
    let logical = &diff.rows[row.logical];
    let text = crate::git_diff::visible_line(if old {
        &diff.old[cell.line]
    } else {
        &diff.new[cell.line]
    });
    let changed = logical.changed;
    let color = if !changed {
        theme.fg
    } else if old {
        theme.red
    } else {
        theme.green
    };
    let background = if changed {
        diff_background(theme.surface, color)
    } else {
        theme.surface
    };
    let sign = if !changed {
        " "
    } else if old {
        "−"
    } else {
        "+"
    };
    let number = |cell: &Option<crate::git_diff::Cell>| {
        cell.as_ref()
            .filter(|cell| cell.first)
            .map_or(String::new(), |cell| (cell.line + 1).to_string())
    };
    let gutter = if inline {
        format!(
            "{:>digits$} {:>digits$} {sign}  ",
            number(&row.old),
            number(&row.new),
            digits = diff.digits
        )
    } else {
        format!(
            "{:>digits$} {sign} ",
            if cell.first {
                (cell.line + 1).to_string()
            } else {
                String::new()
            },
            digits = diff.digits
        )
    };
    let remaining = usize::from(area.width).saturating_sub(display_width(&gutter));
    let mut spans = vec![Span::styled(
        gutter,
        Style::default().fg(theme.muted).bg(background),
    )];
    let words = if old {
        &logical.old_words
    } else {
        &logical.new_words
    };
    let mut column = display_width(&text[..cell.range.start]);
    let mut used = 0;
    for (offset, grapheme) in text[cell.range.clone()].grapheme_indices(true) {
        let width = grapheme_width(grapheme, column);
        if used + width > remaining {
            break;
        }
        let start = cell.range.start + offset;
        let highlighted = words
            .iter()
            .any(|range| range.start < start + grapheme.len() && range.end > start);
        let mut style = Style::default()
            .fg(color)
            .bg(if highlighted {
                diff_background(background, color)
            } else {
                background
            })
            .add_modifier(if highlighted {
                Modifier::BOLD
            } else {
                Modifier::empty()
            });
        // Diff colors and word emphasis win on every added/deleted line.
        // Unchanged context uses its own Before/After snapshot's syntax.
        if !changed && let Some(syntax) = diff.syntax_style(old, cell.line, start, theme) {
            style = style.patch(syntax);
        }
        spans.push(Span::styled(
            if grapheme == "\t" {
                " ".repeat(width)
            } else {
                safe(grapheme)
            },
            style,
        ));
        column += width;
        used += width;
    }
    frame.render_widget(
        Paragraph::new(Line::from(spans)).style(Style::default().bg(background)),
        area,
    );
}

fn git_popup(frame: &mut Frame, app: &mut App) {
    let size = frame.area();
    let width = size.width.min(64);
    if let Some(prompt) = &mut app.git.branch_prompt {
        let height = size.height.min(5);
        let rect = Rect::new(
            size.x + (size.width - width) / 2,
            size.y + (size.height - height) / 2,
            width,
            height,
        );
        let block = Block::bordered()
            .title(" Create and switch branch ")
            .style(Style::default().bg(app.theme.surface).fg(app.theme.fg));
        let inner = block.inner(rect);
        prompt.area = inner;
        frame.render_widget(Clear, rect);
        frame.render_widget(block, rect);
        let col = display_width(&prompt.input[..prompt.cursor]);
        let horizontal = col.saturating_sub(usize::from(inner.width.saturating_sub(1)));
        frame.render_widget(
            Paragraph::new(safe(&prompt.input))
                .scroll((0, horizontal.min(u16::MAX as usize) as u16)),
            inner,
        );
        if inner.width > 0 && inner.height > 0 {
            frame.set_cursor_position((
                inner.x + (col - horizontal).min(usize::from(inner.width - 1)) as u16,
                inner.y,
            ));
        }
        return;
    }
    let Some(menu) = &mut app.git.menu else {
        return;
    };
    let items = menu.filtered();
    let height = size.height.min(items.len().max(1) as u16 + 3);
    let rect = Rect::new(
        size.x + (size.width - width) / 2,
        size.y + (size.height - height) / 2,
        width,
        height,
    );
    let block = Block::bordered()
        .title(format!(" {} ", safe(&menu.title)))
        .style(Style::default().bg(app.theme.surface).fg(app.theme.fg));
    let inner = block.inner(rect);
    let list = Rect::new(
        inner.x,
        inner.y + u16::from(inner.height > 0),
        inner.width,
        inner.height.saturating_sub(1),
    );
    menu.area = list;
    let rows = usize::from(list.height);
    if menu.selected < menu.scroll {
        menu.scroll = menu.selected;
    }
    if rows > 0 && menu.selected >= menu.scroll + rows {
        menu.scroll = menu.selected + 1 - rows;
    }
    frame.render_widget(Clear, rect);
    frame.render_widget(block, rect);
    frame.render_widget(
        Paragraph::new(if menu.searchable {
            format!("Filter: {}", safe(&menu.query))
        } else {
            "↑/↓ Select · Enter · Esc Cancel".into()
        })
        .style(Style::default().fg(app.theme.muted)),
        Rect::new(inner.x, inner.y, inner.width, u16::from(inner.height > 0)),
    );
    let lines = items
        .iter()
        .enumerate()
        .skip(menu.scroll)
        .take(rows)
        .map(|(index, (label, _))| {
            Line::styled(
                safe(label),
                Style::default()
                    .fg(app.theme.fg)
                    .bg(if menu.selected == index {
                        app.theme.selection
                    } else {
                        app.theme.surface
                    }),
            )
        })
        .collect::<Vec<_>>();
    frame.render_widget(Paragraph::new(lines), list);
}

fn file_menu(frame: &mut Frame, app: &mut App) {
    use crate::explorer::Action;
    let area = frame.area();
    let enabled = Action::ALL.map(|action| app.file_action_enabled(action));
    let menu = app.file_menu.as_mut().unwrap();
    let width = area.width.min(40);
    let height = area.height.min(Action::ALL.len() as u16 + 2);
    let rect = Rect::new(
        menu.x.min(area.right().saturating_sub(width)).max(area.x),
        menu.y.min(area.bottom().saturating_sub(height)).max(area.y),
        width,
        height,
    );
    let block = Block::bordered()
        .title(" Files ")
        .style(Style::default().bg(app.theme.surface).fg(app.theme.fg));
    let inner = block.inner(rect);
    app.file_menu_area = inner;
    let rows = usize::from(inner.height);
    if rows > 0 {
        if menu.selected < menu.scroll {
            menu.scroll = menu.selected;
        }
        if menu.selected >= menu.scroll + rows {
            menu.scroll = menu.selected + 1 - rows;
        }
    }
    let lines = Action::ALL
        .iter()
        .enumerate()
        .skip(menu.scroll)
        .take(rows)
        .map(|(i, action)| {
            Line::styled(
                action.label(),
                Style::default()
                    .fg(if enabled[i] {
                        app.theme.fg
                    } else {
                        app.theme.muted
                    })
                    .bg(if i == menu.selected {
                        app.theme.selection
                    } else {
                        app.theme.surface
                    }),
            )
        })
        .collect::<Vec<_>>();
    frame.render_widget(Clear, rect);
    frame.render_widget(block, rect);
    frame.render_widget(Paragraph::new(lines), inner);
}

fn file_prompt(frame: &mut Frame, app: &mut App) {
    use crate::explorer::Action;
    let prompt = app.file_prompt.as_ref().unwrap();
    let area = frame.area();
    let width = area.width.min(72);
    let height = area.height.min(14);
    let rect = Rect::new(
        area.x + (area.width - width) / 2,
        area.y + (area.height - height) / 2,
        width,
        height,
    );
    let title = match prompt.action {
        Action::Delete => " Delete permanently ",
        Action::Rename => " Rename ",
        Action::NewFolder => " New folder ",
        _ => " New file ",
    };
    let block = Block::bordered()
        .title(title)
        .style(Style::default().bg(app.theme.surface).fg(app.theme.fg));
    let inner = block.inner(rect);
    let mut lines = vec![];
    let delete = prompt.action == Action::Delete;
    if delete {
        lines.push(Line::styled(
            "Cannot be undone. Folders include all contents.",
            Style::default().fg(app.theme.red),
        ));
    }
    for path in prompt
        .paths
        .iter()
        .take(usize::from(inner.height.saturating_sub(5)))
    {
        lines.push(Line::from(safe(
            &path
                .strip_prefix(&app.launch_root)
                .unwrap_or(path)
                .display()
                .to_string(),
        )));
    }
    if prompt.paths.len() > usize::from(inner.height.saturating_sub(5)) {
        lines.push(Line::from(format!("… {} items total", prompt.paths.len())));
    }
    let input_row = lines.len() as u16;
    if !delete {
        lines.push(Line::styled(
            safe(&prompt.input.text),
            Style::default().bg(app.theme.selection),
        ));
    }
    lines.push(Line::styled(
        safe(&app.status),
        Style::default().fg(if matches!(app.level, Level::Error | Level::Warning) {
            app.theme.red
        } else {
            app.theme.muted
        }),
    ));
    let buttons_y = inner.bottom().saturating_sub(2).max(inner.y);
    lines.truncate(usize::from(buttons_y.saturating_sub(inner.y)));
    let buttons = if delete {
        vec![
            Line::styled(
                "Cancel (Esc / n)",
                Style::default().bg(if !prompt.confirm {
                    app.theme.selection
                } else {
                    app.theme.surface
                }),
            ),
            Line::styled(
                "Delete permanently (y)",
                Style::default().fg(app.theme.red).bg(if prompt.confirm {
                    app.theme.selection
                } else {
                    app.theme.surface
                }),
            ),
        ]
    } else {
        vec![Line::from("Confirm (Enter)"), Line::from("Cancel (Esc)")]
    };
    app.file_prompt_area = Rect::new(
        inner.x,
        buttons_y,
        inner.width,
        inner.bottom().saturating_sub(buttons_y),
    );
    frame.render_widget(Clear, rect);
    frame.render_widget(block, rect);
    frame.render_widget(Paragraph::new(lines), inner);
    frame.render_widget(Paragraph::new(buttons), app.file_prompt_area);
    if !delete && input_row < buttons_y.saturating_sub(inner.y) && inner.width > 0 {
        let column = display_width(&prompt.input.text[..prompt.input.cursor]);
        frame.set_cursor_position((
            inner.x + (column as u16).min(inner.width - 1),
            inner.y + input_row,
        ));
    }
}

struct QuestionRow {
    line: Line<'static>,
    action: Option<crate::questions::Action>,
    input: Option<crate::app::ComposerRow>,
}

fn question_rows(
    rows: &mut Vec<QuestionRow>,
    text: &str,
    width: usize,
    style: Style,
    action: Option<crate::questions::Action>,
) {
    rows.extend(wrapped(text, width).into_iter().map(|text| QuestionRow {
        line: Line::styled(text, style),
        action,
        input: None,
    }));
}

fn questions(frame: &mut Frame, app: &mut App) {
    use crate::questions::{Action, Page};
    let Some(prompt) = &app.live.question else {
        return;
    };
    let state = &prompt.state;
    let area = frame.area();
    let w = area.width.min(100);
    let h = area.height.min(24);
    let popup = Rect::new(
        area.x + (area.width - w) / 2,
        area.y + (area.height - h) / 2,
        w,
        h,
    );
    let block = Block::default()
        .borders(Borders::ALL)
        .title(" Agent questions ")
        .style(Style::default().bg(app.theme.bg).fg(app.theme.fg));
    let inner = block.inner(popup);
    let body = Rect::new(
        inner.x,
        inner.y,
        inner.width,
        inner.height.saturating_sub(1),
    );
    let width = usize::from(body.width).max(1);
    let selected = state.selected_action();
    let normal = Style::default().fg(app.theme.fg);
    let muted = Style::default().fg(app.theme.muted);
    let highlight = normal.bg(app.theme.selection).add_modifier(Modifier::BOLD);
    let mut rows = Vec::new();
    question_rows(
        &mut rows,
        &format!("{} asks · answers go to {}", prompt.agent, prompt.model),
        width,
        muted,
        None,
    );
    let mut cursor_row = None;
    let mut cursor_column = 0;
    match state.page {
        Page::Question(index) => {
            let question = &state.request.questions[index];
            let header = if question.header.is_empty() {
                String::new()
            } else {
                format!(" · {}", question.header)
            };
            question_rows(
                &mut rows,
                &format!("Question {} of {}{header}", index + 1, state.drafts.len()),
                width,
                Style::default()
                    .fg(app.theme.accent)
                    .add_modifier(Modifier::BOLD),
                None,
            );
            question_rows(&mut rows, &question.question, width, normal, None);
            question_rows(&mut rows, "", width, normal, None);
            for (choice, option) in question.options.iter().enumerate() {
                let action = Action::Pick(choice);
                let mark = if state.drafts[index].choice == Some(choice) {
                    "✓"
                } else {
                    " "
                };
                question_rows(
                    &mut rows,
                    &format!("{mark} {}. {}", choice + 1, option.label),
                    width,
                    if selected == action && !state.editing {
                        highlight
                    } else {
                        normal
                    },
                    Some(action),
                );
                if !option.description.is_empty() {
                    question_rows(
                        &mut rows,
                        &format!("   {}", option.description),
                        width,
                        muted,
                        Some(action),
                    );
                }
            }
            let other = question.options.len();
            let action = Action::Pick(other);
            let mark = if state.drafts[index].choice == Some(other) {
                "✓"
            } else {
                " "
            };
            question_rows(
                &mut rows,
                &format!("{mark} {}. Other… (write your own answer)", other + 1),
                width,
                if selected == action && !state.editing {
                    highlight
                } else {
                    normal
                },
                Some(action),
            );
            let input = &state.drafts[index].input;
            if state.drafts[index].choice == Some(other) || !input.text.is_empty() {
                if state.drafts[index].choice != Some(other) {
                    question_rows(
                        &mut rows,
                        "Retained custom draft (not selected)",
                        width,
                        muted,
                        Some(Action::Input),
                    );
                }
                let input_width = width.saturating_sub(2).max(1);
                let input_rows = composer_rows(&input.text, input_width);
                let current = input_rows
                    .iter()
                    .rposition(|row| row.start <= input.cursor)
                    .unwrap_or(0);
                for (row_index, row) in input_rows.into_iter().enumerate() {
                    if row_index == current && state.editing {
                        cursor_row = Some(rows.len());
                        cursor_column =
                            2 + composer_display_width(&input.text[row.start..input.cursor]);
                    }
                    let mut spans = vec![Span::styled("> ", Style::default().fg(app.theme.accent))];
                    let mut column = 0;
                    for (byte, grapheme) in input.text[row.start..row.end].grapheme_indices(true) {
                        let absolute = row.start + byte;
                        let selected_text = input
                            .selection()
                            .is_some_and(|range| range.contains(&absolute));
                        let size = grapheme_width(grapheme, column);
                        spans.push(Span::styled(
                            if grapheme == "\t" {
                                " ".repeat(size)
                            } else {
                                safe(grapheme)
                            },
                            if selected_text {
                                normal.bg(app.theme.selection)
                            } else {
                                normal
                            },
                        ));
                        column += size;
                    }
                    rows.push(QuestionRow {
                        line: Line::from(spans),
                        action: Some(Action::Input),
                        input: Some(row),
                    });
                }
            }
            for (action, label) in [
                (
                    Action::Previous,
                    if index == 0 {
                        "Previous question (first question)"
                    } else {
                        "Previous question"
                    },
                ),
                (
                    Action::Next,
                    if state.drafts.len() == 1 {
                        "Submit answer"
                    } else if index + 1 == state.drafts.len() {
                        "Review answers"
                    } else {
                        "Next question"
                    },
                ),
            ] {
                question_rows(
                    &mut rows,
                    label,
                    width,
                    if selected == action && !state.editing {
                        highlight
                    } else {
                        normal
                    },
                    Some(action),
                );
            }
            question_rows(
                &mut rows,
                if state.editing {
                    "Enter answers · Ctrl+J newline · Tab choices · Alt+←/→ previous/next"
                } else {
                    "↑/↓ select · Enter choose · 1–4 options · Alt+←/→ previous/next · Tab controls"
                },
                width,
                muted,
                None,
            );
        }
        Page::Summary => {
            question_rows(
                &mut rows,
                "Review answers",
                width,
                Style::default()
                    .fg(app.theme.accent)
                    .add_modifier(Modifier::BOLD),
                None,
            );
            question_rows(
                &mut rows,
                "Select an answer to change it. Nothing is sent until confirmation.",
                width,
                muted,
                None,
            );
            for (index, question) in state.request.questions.iter().enumerate() {
                let action = Action::Edit(index);
                let answer = state
                    .answer(index)
                    .map(|answer| answer.answer)
                    .unwrap_or_else(|_| "Not answered".into());
                question_rows(
                    &mut rows,
                    &format!("{}. {}\n   Answer: {answer}", index + 1, question.question),
                    width,
                    if selected == action {
                        highlight
                    } else {
                        normal
                    },
                    Some(action),
                );
            }
            for (action, label) in [
                (Action::Confirm, "Confirm answers"),
                (Action::Previous, "Back to questions"),
            ] {
                question_rows(
                    &mut rows,
                    label,
                    width,
                    if selected == action {
                        highlight
                    } else {
                        normal
                    },
                    Some(action),
                );
            }
            question_rows(
                &mut rows,
                "↑/↓ or Tab select · Enter edit/confirm · Alt+← back · PgUp/PgDn scroll",
                width,
                muted,
                None,
            );
        }
    }
    if let Some(error) = &state.error {
        question_rows(
            &mut rows,
            error,
            width,
            Style::default().fg(app.theme.red),
            None,
        );
    }
    let target = if state.error.is_some() {
        rows.len().saturating_sub(1)
    } else {
        cursor_row
            .or_else(|| rows.iter().position(|row| row.action == Some(selected)))
            .unwrap_or(0)
    };
    let height = usize::from(body.height);
    app.question_scroll = app.question_scroll.min(rows.len().saturating_sub(height));
    if app.question_follow && height > 0 {
        if target < app.question_scroll {
            app.question_scroll = target;
        }
        if target >= app.question_scroll + height {
            app.question_scroll = target + 1 - height;
        }
    }
    for (index, row) in rows
        .iter()
        .enumerate()
        .skip(app.question_scroll)
        .take(height)
    {
        let y = body.y + (index - app.question_scroll) as u16;
        let hit = Rect::new(body.x, y, body.width, 1);
        if let Some(action) = row.action {
            app.question_buttons.push((hit, action));
        }
        if let Some(input) = row.input
            && body.width > 2
        {
            app.question_input_rows.push((
                Rect::new(body.x.saturating_add(2), y, body.width.saturating_sub(2), 1),
                input,
            ));
        }
    }
    frame.render_widget(Clear, popup);
    frame.render_widget(block, popup);
    frame.render_widget(
        Paragraph::new(rows.into_iter().map(|row| row.line).collect::<Vec<_>>())
            .scroll((app.question_scroll as u16, 0)),
        body,
    );
    if inner.height > 0 {
        frame.render_widget(
            Paragraph::new("Enter selects/answers · Esc cancels").style(muted),
            Rect::new(inner.x, inner.bottom().saturating_sub(1), inner.width, 1),
        );
    }
    if body.width > 0
        && height > 0
        && target >= app.question_scroll
        && target < app.question_scroll + height
    {
        frame.set_cursor_position((
            body.x + cursor_column.min(usize::from(body.width - 1)) as u16,
            body.y + (target - app.question_scroll) as u16,
        ));
    }
}

fn save_prompt(frame: &mut Frame, app: &App) {
    let Some(prompt) = &app.save_prompt else {
        return;
    };
    let area = frame.area();
    let w = area.width.min(78);
    let h = area.height.min(9);
    let popup = Rect::new(
        area.x + (area.width - w) / 2,
        area.y + (area.height - h) / 2,
        w,
        h,
    );
    let block = Block::default()
        .borders(Borders::ALL)
        .title(" Save document ")
        .style(Style::default().bg(app.theme.bg).fg(app.theme.fg));
    let inner = block.inner(popup);
    frame.render_widget(Clear, popup);
    frame.render_widget(block, popup);
    let areas = Layout::vertical([
        Constraint::Length(1),
        Constraint::Length(3),
        Constraint::Min(0),
        Constraint::Length(1),
    ])
    .split(inner);
    frame.render_widget(
        Paragraph::new("Enter a filename or path (relative to workspace)")
            .style(Style::default().fg(app.theme.accent)),
        areas[0],
    );
    let input = Block::default()
        .borders(Borders::ALL)
        .title(" Filename ")
        .border_style(Style::default().fg(app.theme.accent));
    let input_area = input.inner(areas[1]);
    frame.render_widget(input, areas[1]);
    let rows = composer_rows(&prompt.input, usize::from(input_area.width).max(1));
    let row = rows
        .iter()
        .rposition(|row| row.start <= prompt.cursor)
        .unwrap_or(0);
    frame.render_widget(
        Paragraph::new(safe(&prompt.input[rows[row].start..rows[row].end])),
        input_area,
    );
    if input_area.width > 0 && input_area.height > 0 {
        let column = composer_display_width(&prompt.input[rows[row].start..prompt.cursor]);
        frame.set_cursor_position((
            input_area.x + column.min(usize::from(input_area.width - 1)) as u16,
            input_area.y,
        ));
    }
    if let Some(error) = &prompt.error {
        frame.render_widget(
            Paragraph::new(wrapped(error, usize::from(areas[2].width)).join("\n"))
                .style(Style::default().fg(app.theme.red)),
            areas[2],
        );
    }
    frame.render_widget(
        Paragraph::new("Enter saves · Esc cancels").style(Style::default().fg(app.theme.muted)),
        areas[3],
    );
}

fn confirmation(frame: &mut Frame, app: &mut App) {
    let area = frame.area();
    let w = area.width.min(68);
    let h = area.height.min(8);
    let popup = Rect::new(
        area.x + (area.width - w) / 2,
        area.y + (area.height - h) / 2,
        w,
        h,
    );
    let overwrite = matches!(app.pending, Some(Pending::Overwrite { .. }));
    let options = if overwrite {
        [
            ("Y", "Yes — overwrite the changed file"),
            ("N / Esc", "No — cancel saving"),
            ("S", "Save as — choose another filename"),
        ]
    } else {
        [
            ("S", "Save current text and continue"),
            ("D", "Discard unsaved text; keep already-saved edits"),
            ("C / Esc", "Cancel"),
        ]
    };
    app.popup_choice_area = Rect::new(
        popup.x.saturating_add(1),
        popup.y.saturating_add(4),
        popup.width.saturating_sub(2),
        options.len() as u16,
    );
    app.popup_choice_start = 0;
    let question = match app.pending.as_ref() {
        Some(Pending::Overwrite { .. }) => {
            "File changed on disk. Do you want to overwrite it?".into()
        }
        Some(Pending::Quit) => "Leave Qued? Unsaved or pending work will be affected.".into(),
        Some(Pending::Open(_)) => {
            "Open another document? Unsaved or pending work will be affected.".into()
        }
        Some(Pending::Recover(_)) => {
            "Restore this recovery? Unsaved or pending work will be affected.".into()
        }
        Some(Pending::CloseTab(index)) => {
            let name = app
                .tabs
                .get(*index)
                .and_then(|tab| tab.document.path.as_ref())
                .and_then(|path| path.file_name())
                .and_then(|name| name.to_str())
                .unwrap_or("Untitled");
            format!("Close {name}? Unsaved or pending work will be affected.")
        }
        None => "Continue? Unsaved or pending work will be affected.".into(),
    };
    let mut lines = vec![Line::styled(
        question,
        Style::default()
            .fg(app.theme.yellow)
            .add_modifier(Modifier::BOLD),
    )];
    lines.push(Line::styled(
        "↑/↓ select · Enter choose · click an answer",
        Style::default().fg(app.theme.muted),
    ));
    lines.push(Line::default());
    lines.extend(
        options.iter().enumerate().map(|(index, (key, label))| {
            popup_option(index == app.popup_selected, key, label, app)
        }),
    );
    frame.render_widget(Clear, popup);
    frame.render_widget(
        Paragraph::new(lines)
            .block(Block::default().borders(Borders::ALL).title(" Confirm "))
            .style(Style::default().bg(app.theme.bg)),
        popup,
    );
}

fn permission(frame: &mut Frame, app: &mut App) {
    let Some(prompt) = &app.live.permission else {
        return;
    };
    let area = frame.area();
    let w = area.width.min(90);
    let h = area.height.min(10);
    let popup = Rect::new(
        area.x + (area.width - w) / 2,
        area.y + (area.height - h) / 2,
        w,
        h,
    );
    frame.render_widget(Clear, popup);
    let options = [
        ("O", "Allow once"),
        ("S", "Allow for this session"),
        ("A", "Always allow this exact target and operation"),
        ("N / Esc", "Deny"),
    ];
    app.popup_choice_area = Rect::new(
        popup.x.saturating_add(1),
        popup.y.saturating_add(5),
        popup.width.saturating_sub(2),
        options.len() as u16,
    );
    app.popup_choice_start = 0;
    let mut lines = vec![
        Line::styled(
            if prompt.target.is_web() {
                "Allow the agent to browse this URL?".into()
            } else {
                format!(
                    "Allow the agent to {} this path?",
                    prompt.target.operation()
                )
            },
            Style::default()
                .fg(app.theme.yellow)
                .add_modifier(Modifier::BOLD),
        ),
        Line::styled(
            safe(&prompt.target.location()),
            Style::default().fg(app.theme.fg),
        ),
        Line::styled(
            if prompt.target.is_web() {
                format!(
                    "Contacts website · returned data goes to {}",
                    safe(&app.config.model)
                )
            } else if prompt.target.outside_workspace() {
                format!(
                    "WARNING: outside workspace · data goes to {}",
                    safe(&app.config.model)
                )
            } else {
                format!(
                    "Inside workspace · returned data goes to {}",
                    safe(&app.config.model)
                )
            },
            Style::default().fg(if prompt.target.outside_workspace() {
                app.theme.red
            } else {
                app.theme.muted
            }),
        ),
        Line::styled(
            "↑/↓ select · Enter choose · click an answer",
            Style::default().fg(app.theme.muted),
        ),
        Line::default(),
    ];
    lines.extend(
        options.iter().enumerate().map(|(index, (key, label))| {
            popup_option(index == app.popup_selected, key, label, app)
        }),
    );
    frame.render_widget(
        Paragraph::new(lines)
            .block(
                Block::default()
                    .borders(Borders::ALL)
                    .title(if prompt.target.is_web() {
                        " Agent web permission "
                    } else {
                        " Agent file permission "
                    }),
            )
            .style(Style::default().bg(app.theme.bg)),
        popup,
    );
}

fn connect(frame: &mut Frame, app: &mut App) {
    use crate::app::{CONNECT_CREDENTIAL_NAMES, CONNECT_PROVIDER_NAMES, ConnectStep};
    let Some(wizard) = &app.connect else {
        return;
    };
    let area = frame.area();
    let w = area.width.min(78);
    let h = area.height.min(12);
    let popup = Rect::new(
        area.x + (area.width - w) / 2,
        area.y + (area.height - h) / 2,
        w,
        h,
    );
    app.connect_choice_area = Rect::default();
    if matches!(wizard.step, ConnectStep::Provider) {
        let mut lines = vec![Line::styled(
            "Which provider do you want to connect?",
            Style::default()
                .fg(app.theme.accent)
                .add_modifier(Modifier::BOLD),
        )];
        lines.push(Line::styled(
            "↑/↓ select · Enter choose · click an answer · Esc cancel",
            Style::default().fg(app.theme.muted),
        ));
        lines.push(Line::default());
        lines.extend(
            CONNECT_PROVIDER_NAMES
                .iter()
                .enumerate()
                .map(|(index, provider)| {
                    Line::styled(
                        format!(
                            "{} [{}] {}",
                            if index == wizard.provider_selected {
                                ">"
                            } else {
                                " "
                            },
                            ["O", "A", "G", "R", "C"][index],
                            provider
                        ),
                        Style::default().fg(if index == wizard.provider_selected {
                            app.theme.accent
                        } else {
                            app.theme.fg
                        }),
                    )
                }),
        );
        app.connect_choice_area = Rect::new(
            popup.x.saturating_add(1),
            popup.y.saturating_add(4),
            popup.width.saturating_sub(2),
            CONNECT_PROVIDER_NAMES.len() as u16,
        );
        frame.render_widget(Clear, popup);
        frame.render_widget(
            Paragraph::new(lines)
                .block(
                    Block::default()
                        .borders(Borders::ALL)
                        .title(" Connect provider "),
                )
                .style(Style::default().bg(app.theme.bg).fg(app.theme.fg)),
            popup,
        );
        return;
    }
    if matches!(wizard.step, ConnectStep::Credential) {
        let mut lines = vec![Line::styled(
            "Where should Qued obtain the credential?",
            Style::default()
                .fg(app.theme.accent)
                .add_modifier(Modifier::BOLD),
        )];
        lines.push(Line::styled(
            "↑/↓ select · Enter choose · click an answer · Esc cancel",
            Style::default().fg(app.theme.muted),
        ));
        lines.push(Line::default());
        lines.extend(
            CONNECT_CREDENTIAL_NAMES
                .iter()
                .enumerate()
                .map(|(index, source)| {
                    Line::styled(
                        format!(
                            "{} [{}] {}",
                            if index == wizard.credential_selected {
                                ">"
                            } else {
                                " "
                            },
                            ["E", "F"][index],
                            source
                        ),
                        Style::default().fg(if index == wizard.credential_selected {
                            app.theme.accent
                        } else {
                            app.theme.fg
                        }),
                    )
                }),
        );
        lines.push(Line::default());
        lines.push(Line::styled(
            "Native local Ollama can be used without a key",
            Style::default().fg(app.theme.muted),
        ));
        app.connect_choice_area = Rect::new(
            popup.x.saturating_add(1),
            popup.y.saturating_add(4),
            popup.width.saturating_sub(2),
            CONNECT_CREDENTIAL_NAMES.len() as u16,
        );
        frame.render_widget(Clear, popup);
        frame.render_widget(
            Paragraph::new(lines)
                .block(
                    Block::default()
                        .borders(Borders::ALL)
                        .title(" Credential source "),
                )
                .style(Style::default().bg(app.theme.bg).fg(app.theme.fg)),
            popup,
        );
        return;
    }
    let (title, instructions, value, secret) = match wizard.step {
        ConnectStep::Provider => unreachable!(),
        ConnectStep::Id => (
            " Provider ID ",
            "Short ID used in models, e.g. company · Enter: next",
            wizard.input.clone(),
            false,
        ),
        ConnectStep::Name => (
            " Provider name ",
            "Display name · Enter: next",
            wizard.input.clone(),
            false,
        ),
        ConnectStep::Endpoint => (
            " Base URL ",
            "HTTPS URL including /v1 when required; loopback HTTP allowed",
            wizard.input.clone(),
            false,
        ),
        ConnectStep::Credential => unreachable!(),
        ConnectStep::Env => (
            " Environment credential ",
            "Variable name, e.g. OPENAI_API_KEY · Enter: connect",
            wizard.input.clone(),
            false,
        ),
        ConnectStep::SecretFile => (
            " API key → credentials.yaml ",
            "Type or terminal-paste key; private plaintext mode 0600 on Unix · Enter: connect",
            wizard.secret.clone(),
            true,
        ),
        ConnectStep::PlaintextConfirm => (
            " Plaintext credential warning ",
            "The key will be stored unencrypted in private credentials.yaml.",
            String::new(),
            false,
        ),
    };
    let shown = if secret {
        "•".repeat(value.chars().count())
    } else {
        safe(&value)
    };
    frame.render_widget(Clear, popup);
    frame.render_widget(
        Paragraph::new(
            wrapped(instructions, usize::from(popup.width.saturating_sub(2))).join("\n"),
        )
        .block(Block::default().borders(Borders::ALL).title(title))
        .style(Style::default().bg(app.theme.bg).fg(app.theme.fg)),
        popup,
    );
    if matches!(wizard.step, ConnectStep::PlaintextConfirm) {
        let options = [("Y", "Continue"), ("N", "Choose another source")];
        app.popup_choice_area = Rect::new(
            popup.x.saturating_add(1),
            popup.y.saturating_add(4),
            popup.width.saturating_sub(2),
            options.len() as u16,
        );
        app.popup_choice_start = 0;
        let lines = options
            .iter()
            .enumerate()
            .map(|(index, (key, label))| popup_option(index == app.popup_selected, key, label, app))
            .collect::<Vec<_>>();
        frame.render_widget(
            Paragraph::new(Line::styled(
                "Store this API key as private plaintext?",
                Style::default()
                    .fg(app.theme.yellow)
                    .add_modifier(Modifier::BOLD),
            )),
            Rect::new(
                popup.x.saturating_add(1),
                popup.y.saturating_add(1),
                popup.width.saturating_sub(2),
                1,
            ),
        );
        frame.render_widget(
            Paragraph::new(vec![
                Line::styled(
                    "The key will be unencrypted in private credentials.yaml.",
                    Style::default().fg(app.theme.muted),
                ),
                Line::styled(
                    "↑/↓ select · Enter choose · click an answer",
                    Style::default().fg(app.theme.muted),
                ),
            ]),
            Rect::new(
                popup.x.saturating_add(1),
                popup.y.saturating_add(2),
                popup.width.saturating_sub(2),
                2,
            ),
        );
        frame.render_widget(
            Paragraph::new(lines),
            Rect::new(
                popup.x.saturating_add(1),
                popup.y.saturating_add(4),
                popup.width.saturating_sub(2),
                2,
            ),
        );
    }
    if matches!(
        wizard.step,
        ConnectStep::Id
            | ConnectStep::Name
            | ConnectStep::Endpoint
            | ConnectStep::Env
            | ConnectStep::SecretFile
    ) {
        let field_width = popup.width.saturating_sub(2);
        let shown_width = display_width(&shown);
        let scroll = shown_width.saturating_sub(usize::from(field_width.saturating_sub(1)));
        let displayed = crop(&shown, scroll, usize::from(field_width));
        let field = Rect::new(
            popup.x.saturating_add(1),
            popup.bottom().saturating_sub(2),
            field_width,
            1,
        );
        frame.render_widget(
            Paragraph::new(displayed).style(Style::default().bg(app.theme.bg).fg(app.theme.fg)),
            field,
        );
        frame.set_cursor_position((
            field.x.saturating_add((shown_width - scroll) as u16),
            field.y,
        ));
    }
}

fn agent_picker(frame: &mut Frame, app: &mut App) {
    let Some(selected) = app.agent_picker else {
        return;
    };
    let area = frame.area();
    let w = area.width.min(78);
    let h = area.height.min((app.agents.len().min(15) + 4) as u16);
    let popup = Rect::new(
        area.x + (area.width - w) / 2,
        area.y + (area.height - h) / 2,
        w,
        h,
    );
    let visible = usize::from(h.saturating_sub(4));
    let start = selected.saturating_sub(visible.saturating_sub(1));
    app.popup_choice_area = Rect::new(
        popup.x.saturating_add(1),
        popup.y.saturating_add(2),
        popup.width.saturating_sub(2),
        app.agents.len().saturating_sub(start).min(visible) as u16,
    );
    app.popup_choice_start = start;
    let mut lines = vec![Line::styled(
        "Which agent do you want to use?",
        Style::default()
            .fg(app.theme.accent)
            .add_modifier(Modifier::BOLD),
    )];
    lines.extend(
        app.agents
            .iter()
            .enumerate()
            .skip(start)
            .take(visible)
            .map(|(index, agent)| {
                Line::styled(
                    format!(
                        "{} {} · {}",
                        if index == selected { ">" } else { " " },
                        safe(&agent.name),
                        safe(&agent.description)
                    ),
                    Style::default().fg(if index == selected {
                        app.theme.accent
                    } else {
                        app.theme.fg
                    }),
                )
            }),
    );
    // Keep the controls visible even when the list does not fill the popup.
    lines.resize(visible + 1, Line::from(""));
    lines.push(Line::styled(
        "↑/↓ select · Enter or click choose · Esc close",
        Style::default().fg(app.theme.muted),
    ));
    frame.render_widget(Clear, popup);
    frame.render_widget(
        Paragraph::new(lines)
            .block(Block::default().borders(Borders::ALL).title(" Agents "))
            .style(Style::default().bg(app.theme.bg).fg(app.theme.fg)),
        popup,
    );
}

fn model_picker(frame: &mut Frame, app: &mut App) {
    let Some(picker) = &app.model_picker else {
        return;
    };
    let area = frame.area();
    let w = area.width.min(78);
    let h = area.height.min(18);
    let popup = Rect::new(
        area.x + (area.width - w) / 2,
        area.y + (area.height - h) / 2,
        w,
        h,
    );
    let visible = usize::from(h.saturating_sub(4));
    let start = picker.selected.saturating_sub(visible.saturating_sub(1));
    app.popup_choice_area = Rect::new(
        popup.x.saturating_add(1),
        popup.y.saturating_add(3),
        popup.width.saturating_sub(2),
        (picker.models.len().saturating_sub(start).min(visible)) as u16,
    );
    app.popup_choice_start = start;
    let mut lines = vec![Line::styled(
        if picker.refreshing {
            "Which model do you want to use? · Refreshing provider models…"
        } else {
            "Which model do you want to use?"
        },
        Style::default()
            .fg(app.theme.accent)
            .add_modifier(Modifier::BOLD),
    )];
    lines.push(Line::styled(
        format!("Search: {}", safe(&picker.query)),
        Style::default().fg(app.theme.fg),
    ));
    if picker.models.is_empty() {
        lines.push(Line::styled(
            "  No matching models",
            Style::default().fg(app.theme.muted),
        ));
    }
    lines.extend(
        picker
            .models
            .iter()
            .enumerate()
            .skip(start)
            .take(visible)
            .map(|(index, model)| {
                Line::styled(
                    format!(
                        "{} {}",
                        if index == picker.selected { ">" } else { " " },
                        safe(model)
                    ),
                    Style::default().fg(if index == picker.selected {
                        app.theme.accent
                    } else {
                        app.theme.fg
                    }),
                )
            })
            .collect::<Vec<_>>(),
    );
    frame.render_widget(Clear, popup);
    frame.render_widget(
        Paragraph::new(lines)
            .block(
                Block::default()
                    .borders(Borders::ALL)
                    .title(" Models · Type to search · Enter select · Esc close "),
            )
            .style(Style::default().bg(app.theme.bg)),
        popup,
    );
    let query_width = display_width(&picker.query).min(usize::from(popup.width.saturating_sub(11)));
    frame.set_cursor_position((popup.x + 9 + query_width as u16, popup.y + 2));
}

fn recovery_picker(frame: &mut Frame, app: &mut App) {
    let Some(picker) = &app.recovery_picker else {
        return;
    };
    let area = frame.area();
    let w = area.width.min(90);
    let h = area.height.min(18);
    let popup = Rect::new(
        area.x + (area.width - w) / 2,
        area.y + (area.height - h) / 2,
        w,
        h,
    );
    let visible = usize::from(h.saturating_sub(4));
    let start = picker.selected.saturating_sub(visible.saturating_sub(1));
    app.popup_choice_area = Rect::new(
        popup.x + 1,
        popup.y + 2,
        w.saturating_sub(2),
        picker.entries.len().saturating_sub(start).min(visible) as u16,
    );
    app.popup_choice_start = start;
    let mut lines = vec![Line::styled(
        if picker.entries.is_empty() {
            "No recovery snapshots available"
        } else {
            "Choose a snapshot to restore"
        },
        Style::default()
            .fg(app.theme.accent)
            .add_modifier(Modifier::BOLD),
    )];
    lines.extend(
        picker
            .entries
            .iter()
            .enumerate()
            .skip(start)
            .take(visible)
            .map(|(index, entry)| {
                Line::styled(
                    format!(
                        "{} {}",
                        if index == picker.selected { ">" } else { " " },
                        crop(
                            &entry.label.replace(['\n', '\t'], " "),
                            0,
                            usize::from(w.saturating_sub(4))
                        )
                    ),
                    Style::default().fg(if index == picker.selected {
                        app.theme.accent
                    } else {
                        app.theme.fg
                    }),
                )
            }),
    );
    lines.resize(visible + 1, Line::from(""));
    lines.push(Line::styled(
        "↑/↓ select · Enter/click restore · Esc close",
        Style::default().fg(app.theme.muted),
    ));
    frame.render_widget(Clear, popup);
    frame.render_widget(
        Paragraph::new(lines)
            .block(Block::default().borders(Borders::ALL).title(" Recovery "))
            .style(Style::default().bg(app.theme.bg).fg(app.theme.fg)),
        popup,
    );
}

fn popup_option<'a>(selected: bool, key: &'a str, label: &'a str, app: &App) -> Line<'a> {
    Line::from(vec![
        Span::styled(
            if selected { "> " } else { "  " },
            Style::default().fg(app.theme.accent),
        ),
        Span::styled(
            format!("[{key}] "),
            Style::default()
                .fg(app.theme.accent)
                .add_modifier(Modifier::BOLD),
        ),
        Span::styled(
            label,
            Style::default().fg(app.theme.fg).bg(if selected {
                app.theme.selection
            } else {
                app.theme.bg
            }),
        ),
    ])
}

fn safe(text: &str) -> String {
    crate::app::display_text(text)
}
fn crop(text: &str, start: usize, width: usize) -> String {
    let mut out = String::new();
    let mut col = 0;
    for g in text.graphemes(true) {
        let w = grapheme_width(g, col);
        let end = col + w;
        if end > start && col < start + width {
            if g == "\t" || col < start || end > start + width {
                out.push_str(&" ".repeat(end.min(start + width) - col.max(start)));
            } else {
                out.push_str(&safe(g));
            }
        }
        col = end;
    }
    out
}
fn wrapped(text: &str, width: usize) -> Vec<String> {
    let width = width.max(1);
    let text = safe(text);
    composer_rows(&text, width)
        .into_iter()
        .map(|row| crop(&text[row.start..row.end], 0, width))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn full_git_diff_modes_word_colors_and_clickable_view_menu() {
        use crate::git_diff::{Diff, View};
        use crossterm::event::{
            KeyCode, KeyEvent, KeyModifiers, MouseButton, MouseEvent, MouseEventKind,
        };
        use ratatui::{Terminal, backend::TestBackend};
        for theme in ["mocha", "daylight"] {
            let mut app = App::new(None).unwrap();
            app.theme = crate::config::Theme::named(theme);
            app.focus = Focus::Editor;
            app.git.diff = Some(Diff::between(
                "file · Unstaged (read-only)".into(),
                "file".into(),
                "first context\nold word\nmiddle\nold end\nlast context\n",
                "first context\nnew word\nmiddle\nnew end\nlast context\n",
            ));
            let mut terminal = Terminal::new(TestBackend::new(140, 40)).unwrap();
            terminal.draw(|frame| draw(frame, &mut app)).unwrap();
            let diff = app.git.diff.as_ref().unwrap();
            assert_eq!(diff.resolved, View::Inline);
            assert_eq!(diff.rows.len(), 5);
            let cell = &terminal.backend().buffer()[(
                app.editor_area.x + (diff.digits * 2 + 5) as u16,
                app.editor_area.y + 3,
            )];
            assert_eq!(cell.fg, app.theme.red);
            assert!(cell.modifier.contains(Modifier::BOLD));
            app.key(KeyEvent::new(KeyCode::Char('n'), KeyModifiers::NONE));
            assert_eq!(app.git.diff.as_ref().unwrap().current_change(), 2);
            app.key(KeyEvent::new(KeyCode::Char('v'), KeyModifiers::NONE));
            assert_eq!(app.git.diff_view, View::Inline);
            app.key(KeyEvent::new(KeyCode::Char('v'), KeyModifiers::NONE));
            terminal.draw(|frame| draw(frame, &mut app)).unwrap();
            assert_eq!(app.git.diff.as_ref().unwrap().resolved, View::SideBySide);
            assert_eq!(app.git.diff.as_ref().unwrap().current_change(), 2);
            let button = app.git.diff_view_area;
            app.mouse(MouseEvent {
                kind: MouseEventKind::Down(MouseButton::Left),
                column: button.x,
                row: button.y,
                modifiers: KeyModifiers::NONE,
            });
            terminal.draw(|frame| draw(frame, &mut app)).unwrap();
            let menu = app.git.menu.as_ref().unwrap().area;
            app.mouse(MouseEvent {
                kind: MouseEventKind::Down(MouseButton::Left),
                column: menu.x,
                row: menu.y,
                modifiers: KeyModifiers::NONE,
            });
            assert_eq!(app.git.diff_view, View::Auto);
            app.bot_visible = false;
            let mut wide = Terminal::new(TestBackend::new(200, 40)).unwrap();
            wide.draw(|frame| draw(frame, &mut app)).unwrap();
            assert_eq!(app.git.diff.as_ref().unwrap().resolved, View::SideBySide);
            app.git.diff_view = View::SideBySide;
            let mut narrow = Terminal::new(TestBackend::new(80, 24)).unwrap();
            narrow.draw(|frame| draw(frame, &mut app)).unwrap();
            assert_eq!(app.git.diff.as_ref().unwrap().resolved, View::Inline);
            assert_eq!(app.git.diff_view, View::SideBySide);
            wide.draw(|frame| draw(frame, &mut app)).unwrap();
            assert_eq!(app.git.diff.as_ref().unwrap().resolved, View::SideBySide);
            app.key(KeyEvent::new(KeyCode::Home, KeyModifiers::NONE));
            assert_eq!(app.git.diff.as_ref().unwrap().scroll, 0);
            assert!(app.document.text.is_empty());
            let mut tiny = Terminal::new(TestBackend::new(20, 5)).unwrap();
            tiny.draw(|frame| draw(frame, &mut app)).unwrap();
            assert!(app.git.diff_view_area.is_empty());
        }
    }

    fn git_fixture() -> App {
        use crate::git::{Change, SidebarTab, Snapshot};
        let mut app = App::new(None).unwrap();
        app.focus = Focus::Files;
        app.git.tab = SidebarTab::Git;
        app.git.message.insert("界e\u{301}👩‍💻 message\n\nBody");
        app.git.snapshot = Some(Snapshot {
            root: app.launch_root.clone(),
            branch: "feature/very-long-界-branch".into(),
            upstream: Some("origin/feature".into()),
            ahead: 1,
            behind: 2,
            changes: vec![
                Change {
                    path: "partially.md".into(),
                    original: None,
                    index: 'M',
                    worktree: 'M',
                    conflict: false,
                },
                Change {
                    path: "new.md".into(),
                    original: None,
                    index: '?',
                    worktree: '?',
                    conflict: false,
                },
                Change {
                    path: "conflict.md".into(),
                    original: None,
                    index: 'U',
                    worktree: 'U',
                    conflict: true,
                },
            ],
            branches: vec!["main".into(), "feature/界".into()],
            remotes: vec!["origin".into()],
            operation: Some("Merge in progress"),
            unborn: false,
        });
        app
    }

    #[test]
    fn commit_composer_wraps_grows_scrolls_and_maps_unicode_mouse_and_keys() {
        use crate::git::Area;
        use crossterm::event::{
            KeyCode, KeyEvent, KeyModifiers, MouseButton, MouseEvent, MouseEventKind,
        };
        use ratatui::{Terminal, backend::TestBackend};
        let mut app = git_fixture();
        app.git.area = Area::Composer;
        app.git.message = crate::document::Document::default();
        app.sidebar_width = 26;
        let mut terminal = Terminal::new(TestBackend::new(140, 40)).unwrap();
        terminal.draw(|frame| draw(frame, &mut app)).unwrap();
        let initial = app.git.composer_area.height;
        let message = "界e\u{301}👩‍💻 first second third fourth fifth sixth seventh eighth ninth tenth eleventh twelfth thirteenth fourteenth fifteenth";
        app.git.message.insert(message);
        terminal.draw(|frame| draw(frame, &mut app)).unwrap();
        assert!(app.git.composer_area.height > initial);
        assert_eq!(app.git.message.text, message); // Soft wrapping inserts no newlines.
        let rows = crate::app::composer_rows(message, usize::from(app.git.composer_area.width));
        assert!(rows.len() > 3);
        let composer = app.git.composer_area;
        app.mouse(MouseEvent {
            kind: MouseEventKind::Down(MouseButton::Left),
            column: composer.x,
            row: composer.y + 1,
            modifiers: KeyModifiers::NONE,
        });
        assert_eq!(app.git.message.cursor, rows[1].start);
        app.key(KeyEvent::new(KeyCode::Down, KeyModifiers::NONE));
        assert_eq!(app.git.message.cursor, rows[2].start);
        app.key(KeyEvent::new(KeyCode::Up, KeyModifiers::SHIFT));
        assert_eq!(app.git.message.cursor, rows[1].start);
        assert!(app.git.message.selection().is_some());
        app.key(KeyEvent::new(KeyCode::Home, KeyModifiers::NONE));
        assert_eq!(app.git.message.cursor, rows[1].start);
        app.git.message.move_to(0, false);
        terminal.draw(|frame| draw(frame, &mut app)).unwrap();
        app.mouse(MouseEvent {
            kind: MouseEventKind::Down(MouseButton::Left),
            column: composer.x + 2,
            row: composer.y,
            modifiers: KeyModifiers::NONE,
        });
        assert_eq!(app.git.message.cursor, "界".len());
        app.git.message.insert(&"\nmore text".repeat(50));
        app.git.message.move_to(app.git.message.text.len(), false);
        terminal.draw(|frame| draw(frame, &mut app)).unwrap();
        assert!(app.git.composer_scroll > 0);
        let cursor = terminal.get_cursor_position().unwrap();
        assert!(app.git.composer_area.contains(cursor));
        assert!(app.git.commit_area.y < app.sidebar_area.bottom() - 2);
        app.git.message = crate::document::Document::default();
        terminal.draw(|frame| draw(frame, &mut app)).unwrap();
        assert_eq!(app.git.composer_area.height, initial);
        assert_eq!(app.git.composer_scroll, 0);
    }

    #[test]
    fn git_view_and_popups_fit_and_clear_hidden_hitboxes() {
        use crate::git::Area;
        use ratatui::{Terminal, backend::TestBackend};
        for (width, height) in [(140, 40), (80, 24), (30, 10), (20, 5)] {
            for theme in ["mocha", "daylight"] {
                let mut app = git_fixture();
                app.theme = crate::config::Theme::named(theme);
                app.git.area = Area::Composer;
                let mut terminal = Terminal::new(TestBackend::new(width, height)).unwrap();
                terminal.draw(|frame| draw(frame, &mut app)).unwrap();
                let screen = Rect::new(0, 0, width, height);
                for rect in app
                    .git
                    .tab_areas
                    .iter()
                    .chain(app.git.control_areas.iter())
                    .chain([&app.git.composer_area, &app.git.commit_area])
                {
                    if !rect.is_empty() {
                        assert_eq!(rect.intersection(screen), *rect);
                    }
                }
                if width >= 80 {
                    let content = terminal
                        .backend()
                        .buffer()
                        .content()
                        .iter()
                        .map(|cell| cell.symbol())
                        .collect::<String>();
                    assert!(content.contains("Git (3)") && content.contains("Staged Changes"));
                    assert!(content.contains("↓2") && content.contains("↑1"));
                    assert_eq!(
                        app.git
                            .rows()
                            .iter()
                            .filter(|row| matches!(row, crate::git::Row::File(0, _)))
                            .count(),
                        2
                    );
                }
                app.git_branches_menu();
                terminal.draw(|frame| draw(frame, &mut app)).unwrap();
                if let Some(menu) = &app.git.menu
                    && !menu.area.is_empty()
                {
                    assert_eq!(menu.area.intersection(screen), menu.area);
                }
                app.git.menu = None;
                app.sidebar_visible = false;
                terminal.draw(|frame| draw(frame, &mut app)).unwrap();
                assert!(app.git.tab_areas.iter().all(|rect| rect.is_empty()));
                assert!(app.git.control_areas.is_empty() && app.git.row_areas.is_empty());
            }
        }
    }

    #[test]
    fn git_mouse_tabs_context_selection_and_bottom_branch_menu() {
        use crate::git::{Area, SidebarTab};
        use crossterm::event::{KeyModifiers, MouseButton, MouseEvent, MouseEventKind};
        use ratatui::{Terminal, backend::TestBackend};
        let mut app = git_fixture();
        let mut terminal = Terminal::new(TestBackend::new(140, 40)).unwrap();
        terminal.draw(|frame| draw(frame, &mut app)).unwrap();
        let row = app.git.row_areas[1].0;
        app.mouse(MouseEvent {
            kind: MouseEventKind::Down(MouseButton::Left),
            column: row.x,
            row: row.y,
            modifiers: KeyModifiers::CONTROL,
        });
        assert_eq!(app.git.marked.len(), 1);
        assert!(app.git.job.is_none());
        app.mouse(MouseEvent {
            kind: MouseEventKind::Down(MouseButton::Right),
            column: row.x,
            row: row.y,
            modifiers: KeyModifiers::NONE,
        });
        assert_eq!(app.git.marked.len(), 1);
        assert!(app.git.menu.is_some());
        app.git.menu = None;
        let branch = app.git.control_areas[0];
        app.mouse(MouseEvent {
            kind: MouseEventKind::Down(MouseButton::Left),
            column: branch.x,
            row: branch.y,
            modifiers: KeyModifiers::NONE,
        });
        assert!(app.git.menu.as_ref().unwrap().searchable);
        assert!(app.git.area == Area::Controls);
        app.git.menu = None;
        let files = app.git.tab_areas[0];
        app.mouse(MouseEvent {
            kind: MouseEventKind::Down(MouseButton::Left),
            column: files.x,
            row: files.y,
            modifiers: KeyModifiers::NONE,
        });
        assert!(app.git.tab == SidebarTab::Files);
    }

    fn question_ui(count: usize) -> App {
        let mut app = App::new(None).unwrap();
        let (reply, _decision) = tokio::sync::oneshot::channel();
        app.live.question = Some(crate::live::QuestionPrompt {
            state: crate::questions::Questionnaire::new(crate::questions::tests::request(count))
                .unwrap(),
            agent: "Planner".into(),
            model: "fixture::model".into(),
            reply,
        });
        app
    }

    #[test]
    fn question_popup_wraps_text_and_keeps_input_cursor_and_hitboxes_in_bounds() {
        use crate::questions::Action;
        use ratatui::{Terminal, backend::TestBackend};
        for (width, height) in [(140, 40), (80, 24), (30, 10), (20, 5)] {
            let mut app = question_ui(2);
            let state = &mut app.live.question.as_mut().unwrap().state;
            state.request.questions[0].question =
                "A long question with words and 界e\u{301}👩‍💻? ".repeat(8);
            state.act(Action::Pick(2));
            state.insert("Custom 界e\u{301}👩‍💻 answer\nwith another line");
            let mut terminal = Terminal::new(TestBackend::new(width, height)).unwrap();
            terminal.draw(|frame| draw(frame, &mut app)).unwrap();
            for area in app
                .question_buttons
                .iter()
                .map(|(area, _)| area)
                .chain(app.question_input_rows.iter().map(|(area, _)| area))
            {
                assert!(area.right() <= width && area.bottom() <= height);
            }
            let cursor = terminal.get_cursor_position().unwrap();
            assert!(cursor.x < width && cursor.y < height);
            assert!(app.document.text.is_empty());
        }
    }

    #[test]
    fn question_summary_rows_are_clickable_and_custom_text_has_source_positions() {
        use crate::questions::{Action, Page};
        use crossterm::event::{KeyModifiers, MouseButton, MouseEvent, MouseEventKind};
        use ratatui::{Terminal, backend::TestBackend};
        let mut app = question_ui(2);
        app.live
            .question
            .as_mut()
            .unwrap()
            .state
            .act(Action::Pick(0));
        app.live
            .question
            .as_mut()
            .unwrap()
            .state
            .act(Action::Pick(1));
        app.live.question.as_mut().unwrap().state.selected = 0;
        let mut terminal = Terminal::new(TestBackend::new(100, 30)).unwrap();
        terminal.draw(|frame| draw(frame, &mut app)).unwrap();
        let (area, _) = app
            .question_buttons
            .iter()
            .find(|(_, action)| *action == Action::Edit(0))
            .copied()
            .unwrap();
        app.mouse(MouseEvent {
            kind: MouseEventKind::Down(MouseButton::Left),
            column: area.x,
            row: area.y,
            modifiers: KeyModifiers::NONE,
        });
        assert_eq!(
            app.live.question.as_ref().unwrap().state.page,
            Page::Question(0)
        );
        app.live
            .question
            .as_mut()
            .unwrap()
            .state
            .act(Action::Pick(2));
        app.live
            .question
            .as_mut()
            .unwrap()
            .state
            .insert("界👩‍💻 custom");
        terminal.draw(|frame| draw(frame, &mut app)).unwrap();
        let (area, row) = app.question_input_rows[0];
        app.mouse(MouseEvent {
            kind: MouseEventKind::Down(MouseButton::Left),
            column: area.x,
            row: area.y,
            modifiers: KeyModifiers::NONE,
        });
        assert_eq!(
            app.live
                .question
                .as_ref()
                .unwrap()
                .state
                .input()
                .unwrap()
                .cursor,
            row.start
        );
        assert!(app.document.text.is_empty());
    }
    use ratatui::{Terminal, backend::TestBackend};

    fn review_fixture(before: &str, after: &str) -> (tempfile::TempDir, App) {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("review.md");
        std::fs::write(&path, after).unwrap();
        let mut app = App::new(None).unwrap();
        app.document = crate::document::Document::open(&path).unwrap();
        app.review = Some(crate::review::Review::new(before.into(), after.into()));
        app.focus = Focus::Editor;
        (dir, app)
    }

    fn click(app: &mut App, x: u16, y: u16) {
        app.mouse(crossterm::event::MouseEvent {
            kind: crossterm::event::MouseEventKind::Down(crossterm::event::MouseButton::Left),
            column: x,
            row: y,
            modifiers: crossterm::event::KeyModifiers::NONE,
        });
    }

    #[test]
    fn word_wrapping_preserves_words_whitespace_and_unicode_source() {
        for (source, width, expected) in [
            ("hello world again", 8, vec!["hello ", "world ", "again"]),
            ("hello world", 5, vec!["hello ", "world"]),
            ("a 界界 e\u{301}👩‍💻", 5, vec!["a ", "界界 ", "e\u{301}👩‍💻"]),
            ("abcdefghij", 4, vec!["abcd", "efgh", "ij"]),
            ("one\n\nlast\n", 4, vec!["one", "", "last", ""]),
        ] {
            let rows = composer_rows(source, width);
            let actual = rows
                .iter()
                .map(|row| &source[row.start..row.end])
                .collect::<Vec<_>>();
            assert_eq!(actual, expected);
            assert_eq!(
                wrapped(source, width),
                expected
                    .iter()
                    .map(|row| crop(row, 0, width))
                    .collect::<Vec<_>>()
            );
            for row in rows {
                assert!(source.is_char_boundary(row.start) && source.is_char_boundary(row.end));
            }
        }
        let source = "hello\tworld";
        assert_eq!(wrapped(source, 8), vec!["hello   ", "world"]);
    }

    #[test]
    fn markdown_word_wrap_rows_match_selection_offsets_and_keep_styles() {
        let mut app = App::new(None).unwrap();
        app.messages.clear();
        let source = "one **bold word** next 界界";
        app.message("assistant", source);
        let (lines, positions) = chat_render_lines(&app, 12);
        let rows = composer_rows(source, 12);
        let body = lines
            .iter()
            .zip(positions)
            .filter_map(|(line, position)| position.map(|position| (line, position.row)))
            .collect::<Vec<_>>();
        assert_eq!(body.len(), rows.len());
        for ((line, row), expected) in body.iter().zip(rows) {
            assert_eq!(row.start, expected.start);
            assert_eq!(row.end, expected.end);
            assert_eq!(line.to_string(), source[row.start..row.end]);
        }
        assert!(body.iter().flat_map(|(line, _)| &line.spans).any(|span| {
            span.content.contains('w') && span.style.add_modifier.contains(Modifier::BOLD)
        }));
    }

    #[test]
    fn editor_and_review_word_wrap_mouse_positions_use_actual_row_starts() {
        for review in [false, true] {
            let (_dir, mut app) = review_fixture("old\n", "new\n");
            let mut terminal = Terminal::new(TestBackend::new(80, 40)).unwrap();
            if !review {
                app.review = None;
            }
            terminal.draw(|frame| draw(frame, &mut app)).unwrap();
            let width =
                usize::from(app.editor_area.width) - if review { app.review_gutter } else { 0 };
            let prefix = "a".repeat(width - 5);
            let text = format!("{prefix} wholeword tail");
            app.document.text = text.clone();
            app.document.cursor = 0;
            if review {
                app.review = Some(crate::review::Review::new("old".into(), text.clone()));
            }
            terminal.draw(|frame| draw(frame, &mut app)).unwrap();
            let start = prefix.len() + 1;
            let visual = if review {
                app.review_view_rows
                    .iter()
                    .position(|row| *row == Some((0, start)))
            } else {
                app.editor_view_rows
                    .iter()
                    .position(|row| *row == (0, start))
            }
            .expect("the whole word moves to the next visual row");
            let area = app.editor_area;
            let gutter = app.review_gutter as u16;
            click(&mut app, area.x + gutter, area.y + visual as u16);
            assert_eq!(app.document.cursor, start);
            assert_eq!(app.document.text, text);
        }
    }

    #[test]
    fn reply_mouse_selection_copies_source_across_wraps_without_mutating_messages() {
        use crossterm::event::{
            KeyCode, KeyEvent, KeyModifiers, MouseButton, MouseEvent, MouseEventKind,
        };
        for (width, height) in [(140, 35), (60, 30)] {
            let mut app = App::new(None).unwrap();
            app.messages.clear();
            let source = format!("**界e\u{301}**\t{}\nlast 👩‍💻", "words ".repeat(10));
            app.message("assistant", &source);
            let mut terminal = Terminal::new(TestBackend::new(width, height)).unwrap();
            terminal.draw(|f| draw(f, &mut app)).unwrap();
            let start = app
                .chat_view_rows
                .iter()
                .position(|row| row.is_some())
                .unwrap();
            let end = app
                .chat_view_rows
                .iter()
                .rposition(|row| row.is_some())
                .unwrap();
            let area = app.chat_history_area;
            click(&mut app, area.x, area.y + start as u16);
            app.mouse(MouseEvent {
                kind: MouseEventKind::Drag(MouseButton::Left),
                column: area.right() - 1,
                row: area.y + end as u16,
                modifiers: KeyModifiers::NONE,
            });
            app.mouse(MouseEvent {
                kind: MouseEventKind::Up(MouseButton::Left),
                column: area.right() - 1,
                row: area.y + end as u16,
                modifiers: KeyModifiers::NONE,
            });
            terminal.draw(|f| draw(f, &mut app)).unwrap();
            assert_eq!(
                terminal.backend().buffer()[(area.x, area.y + start as u16)].bg,
                app.theme.selection
            );
            app.key(KeyEvent::new(KeyCode::Char('c'), KeyModifiers::CONTROL));
            assert_eq!(app.clipboard, source);
            app.key(KeyEvent::new(KeyCode::Char('x'), KeyModifiers::CONTROL));
            assert_eq!(app.messages[0].text, source);
            app.key(KeyEvent::new(KeyCode::Char('v'), KeyModifiers::CONTROL));
            assert_eq!(app.composer, source);
            assert!(app.message_selection.is_none());
            assert!(app.document.text.is_empty());
        }
    }

    #[test]
    fn prompt_mouse_positions_and_selection_account_for_tabs_and_wide_graphemes() {
        use crossterm::event::{
            KeyCode, KeyEvent, KeyModifiers, MouseButton, MouseEvent, MouseEventKind,
        };
        let mut app = App::new(None).unwrap();
        app.compose_insert("界\te\u{301}👩‍💻 tail");
        let mut terminal = Terminal::new(TestBackend::new(140, 30)).unwrap();
        terminal.draw(|f| draw(f, &mut app)).unwrap();
        let area = app.composer_area;
        click(&mut app, area.x + 1, area.y);
        assert_eq!(app.composer_cursor, 0);
        app.mouse(MouseEvent {
            kind: MouseEventKind::Drag(MouseButton::Left),
            column: area.x + 7,
            row: area.y,
            modifiers: KeyModifiers::NONE,
        });
        terminal.draw(|f| draw(f, &mut app)).unwrap();
        app.key(KeyEvent::new(KeyCode::Char('c'), KeyModifiers::CONTROL));
        assert_eq!(app.clipboard, "界\te\u{301}👩‍💻");
        assert_eq!(
            terminal.backend().buffer()[(area.x + 4, area.y)].bg,
            app.theme.selection
        );
        app.paste("replacement");
        assert_eq!(app.composer, "replacement tail");
    }

    #[test]
    fn reply_selection_ignores_headers_and_copies_sanitized_controls() {
        use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
        let mut app = App::new(None).unwrap();
        app.messages.clear();
        app.message("assistant", "\u{1b}[31m界");
        let mut terminal = Terminal::new(TestBackend::new(140, 30)).unwrap();
        terminal.draw(|f| draw(f, &mut app)).unwrap();
        let area = app.chat_history_area;
        click(&mut app, area.x, area.y);
        assert!(app.message_selection.is_none());
        let row = app
            .chat_view_rows
            .iter()
            .position(|row| row.is_some())
            .unwrap();
        click(&mut app, area.x, area.y + row as u16);
        app.key(KeyEvent::new(
            KeyCode::Char('a'),
            KeyModifiers::CONTROL | KeyModifiers::SHIFT,
        ));
        app.key(KeyEvent::new(KeyCode::Char('c'), KeyModifiers::CONTROL));
        assert_eq!(app.clipboard, "�[31m界");
        app.command("/new").unwrap();
        assert!(app.message_selection.is_none());
        assert!(app.chat_view_rows.is_empty());
    }

    #[test]
    fn cursor_navigation_highlights_and_shortcuts_resolve_the_cursor_block() {
        use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
        for keep in [true, false] {
            let before = "old one\ncontext\nold two\nend\n";
            let after = "new one\ncontext\nnew two\nend\n";
            let (_dir, mut app) = review_fixture(before, after);
            let mut terminal = Terminal::new(TestBackend::new(140, 40)).unwrap();
            terminal.draw(|f| draw(f, &mut app)).unwrap();
            let first_row = app
                .review_view_rows
                .iter()
                .position(|p| *p == Some((0, 0)))
                .unwrap();
            let first_bg = terminal.backend().buffer()[(
                app.editor_area.x + app.review_gutter as u16 + 4,
                app.editor_area.y + first_row as u16,
            )]
                .bg;
            app.key(KeyEvent::new(KeyCode::Down, KeyModifiers::NONE));
            app.key(KeyEvent::new(KeyCode::Down, KeyModifiers::NONE));
            assert_eq!(app.review.as_ref().unwrap().active, 1);
            terminal.draw(|f| draw(f, &mut app)).unwrap();
            assert_ne!(
                terminal.backend().buffer()[(
                    app.editor_area.x + app.review_gutter as u16 + 4,
                    app.editor_area.y + first_row as u16
                )]
                    .bg,
                first_bg
            );
            app.key(KeyEvent::new(
                if keep {
                    KeyCode::Enter
                } else {
                    KeyCode::Backspace
                },
                KeyModifiers::CONTROL,
            ));
            let review = app.review.as_ref().unwrap();
            assert!(!review.hunks[0].resolved);
            assert!(review.hunks[1].resolved);
            let expected = if keep {
                after
            } else {
                "new one\ncontext\nold two\nend\n"
            };
            assert_eq!(app.document.text, expected);
            assert_eq!(
                std::fs::read_to_string(app.document.path.as_ref().unwrap()).unwrap(),
                expected
            );
        }
    }

    #[test]
    fn clicking_labels_targets_their_block_not_the_active_block() {
        for (width, height) in [(140, 40), (80, 30), (30, 10)] {
            for keep in [true, false] {
                let (_dir, mut app) =
                    review_fixture("old\ncontext\nother\n", "new\ncontext\nchanged\n");
                let mut terminal = Terminal::new(TestBackend::new(width, height)).unwrap();
                app.follow_editor = false;
                // Bring the second block's controls into view on short terminals.
                app.editor_scroll = if width == 30 { 5 } else { 4 };
                terminal.draw(|f| draw(f, &mut app)).unwrap();
                let button = app
                    .review_buttons
                    .iter()
                    .find(|(_, i, k)| *i == 1 && *k == keep)
                    .copied();
                if width == 30 && !keep {
                    assert!(
                        button.is_none(),
                        "clipped-away Undo must not have a hit target"
                    );
                    continue;
                }
                let (rect, _, _) = button.unwrap();
                assert!(rect.right() <= app.editor_area.right());
                assert_eq!(app.review.as_ref().unwrap().active, 0);
                click(&mut app, rect.x, rect.y);
                let review = app.review.as_ref().unwrap();
                assert!(!review.hunks[0].resolved);
                assert!(review.hunks[1].resolved);
                assert!(
                    app.review_buttons.is_empty(),
                    "old hit targets are invalidated"
                );
                assert_eq!(
                    app.document.text,
                    if keep {
                        "new\ncontext\nchanged\n"
                    } else {
                        "new\ncontext\nother\n"
                    }
                );
            }
        }
    }

    #[test]
    fn deleted_rows_and_headers_select_without_moving_the_edit_cursor() {
        use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
        for header in [true, false] {
            let (_dir, mut app) =
                review_fixture("old\ncontext\ndeleted\nend\n", "new\ncontext\nend\n");
            let mut terminal = Terminal::new(TestBackend::new(140, 40)).unwrap();
            terminal.draw(|f| draw(f, &mut app)).unwrap();
            let row = if header {
                let (rect, _, _) = app.review_buttons.iter().find(|(_, i, _)| *i == 1).unwrap();
                usize::from(rect.y - app.editor_area.y)
            } else {
                app.review_row_hunks
                    .iter()
                    .enumerate()
                    .filter(|(r, h)| **h == Some(1) && app.review_view_rows[*r].is_none())
                    .nth(1)
                    .unwrap()
                    .0
            };
            let cursor = app.document.cursor;
            let x = app.editor_area.x;
            let y = app.editor_area.y + row as u16;
            click(&mut app, x, y);
            assert_eq!(app.document.cursor, cursor);
            assert_eq!(app.review.as_ref().unwrap().active, 1);
            app.key(KeyEvent::new(KeyCode::Backspace, KeyModifiers::CONTROL));
            assert_eq!(app.document.text, "new\ncontext\ndeleted\nend\n");
            assert!(!app.review.as_ref().unwrap().hunks[0].resolved);
        }
    }

    #[test]
    fn wrapped_rows_select_their_change_and_failed_mouse_undo_is_transactional() {
        let after = format!(
            "new\n{}changed {}\n",
            "context\n".repeat(20),
            "界👩‍💻\t".repeat(40)
        );
        let before = format!("old\n{}other\n", "context\n".repeat(20));
        let (_dir, mut app) = review_fixture(&before, &after);
        app.review.as_mut().unwrap().expanded = false;
        app.follow_editor = false;
        app.editor_scroll = 8;
        let mut terminal = Terminal::new(TestBackend::new(80, 30)).unwrap();
        terminal.draw(|f| draw(f, &mut app)).unwrap();
        let row = app
            .review_view_rows
            .iter()
            .enumerate()
            .find(|(r, p)| {
                p.is_some_and(|(_, start)| start > 0) && app.review_row_hunks[*r] == Some(1)
            })
            .unwrap()
            .0;
        let x = app.editor_area.x + app.review_gutter as u16;
        let y = app.editor_area.y + row as u16;
        click(&mut app, x, y);
        assert_eq!(app.review.as_ref().unwrap().active, 1);
        assert!(app.document.text.is_char_boundary(app.document.cursor));
        app.review.as_mut().unwrap().active = 0;
        let (rect, _, _) = app
            .review_buttons
            .iter()
            .find(|(_, i, keep)| *i == 1 && !keep)
            .copied()
            .unwrap();
        let path = app.document.path.clone().unwrap();
        std::fs::write(&path, "external change").unwrap();
        click(&mut app, rect.x, rect.y);
        assert_eq!(app.document.text, after);
        assert_eq!(std::fs::read_to_string(path).unwrap(), "external change");
        assert_eq!(app.review.as_ref().unwrap().pending(), 2);
        assert!(matches!(app.level, Level::Error));
    }

    #[test]
    fn applied_review_renders_unified_lines_word_highlights_and_editable_cursor() {
        for (width, height) in [(140, 40), (80, 30), (30, 10)] {
            let mut app = App::new(None).unwrap();
            let before = "heading\nold words 界\nend\n";
            let after = "heading\nnew words 界\nend\n";
            app.document.text = after.into();
            app.document.move_to("heading\n".len(), false);
            app.review = Some(crate::review::Review::new(before.into(), after.into()));
            let mut terminal = Terminal::new(TestBackend::new(width, height)).unwrap();
            terminal.draw(|frame| draw(frame, &mut app)).unwrap();
            let buffer = terminal.backend().buffer();
            let editor_rows = (app.editor_area.y..app.editor_area.bottom())
                .map(|y| {
                    (app.editor_area.x..app.editor_area.right())
                        .map(|x| buffer[(x, y)].symbol())
                        .collect::<String>()
                })
                .collect::<Vec<_>>();
            let screen = editor_rows.join("\n");
            if height > 10 {
                assert!(screen.contains("Change 1") || screen.contains("@@ -"));
                assert!(screen.contains("− old words"));
                assert!(screen.contains("+ new words"));
                let row = editor_rows
                    .iter()
                    .position(|r| r.contains("+ new words"))
                    .unwrap();
                let x = app.editor_area.x + app.review_gutter as u16;
                let y = app.editor_area.y + row as u16;
                assert!(buffer[(x, y)].modifier.contains(Modifier::BOLD));
                assert!(!buffer[(x + 4, y)].modifier.contains(Modifier::BOLD));
                let deleted = editor_rows
                    .iter()
                    .position(|r| r.contains("− old words"))
                    .unwrap();
                let cursor = app.document.cursor;
                app.mouse(crossterm::event::MouseEvent {
                    kind: crossterm::event::MouseEventKind::Down(
                        crossterm::event::MouseButton::Left,
                    ),
                    column: x,
                    row: app.editor_area.y + deleted as u16,
                    modifiers: crossterm::event::KeyModifiers::NONE,
                });
                assert_eq!(app.document.cursor, cursor);
                app.mouse(crossterm::event::MouseEvent {
                    kind: crossterm::event::MouseEventKind::Down(
                        crossterm::event::MouseButton::Left,
                    ),
                    column: x + 2,
                    row: y,
                    modifiers: crossterm::event::KeyModifiers::NONE,
                });
                assert_eq!(app.document.cursor, "heading\n".len() + 2);
            }
            let cursor = terminal.get_cursor_position().unwrap();
            assert!(cursor.x < width && cursor.y < height);
        }
    }

    #[test]
    fn applied_review_wraps_unicode_and_expands_collapsed_context_for_navigation() {
        let mut app = App::new(None).unwrap();
        let before = format!("{}old\n{}", "context\n".repeat(20), "context\n".repeat(20));
        let after = before.replace("old", &"界👩‍💻\t".repeat(40));
        app.document.text = after.clone();
        app.review = Some(crate::review::Review::new(before, after.clone()));
        app.document.move_to("context\n".repeat(20).len(), false);
        app.command("/changes collapse").unwrap();
        let mut terminal = Terminal::new(TestBackend::new(80, 30)).unwrap();
        terminal.draw(|frame| draw(frame, &mut app)).unwrap();
        assert!(!app.review.as_ref().unwrap().expanded);
        assert_eq!(app.document.text, after);
        app.document.move_to(0, false);
        app.follow_editor = true;
        terminal.draw(|frame| draw(frame, &mut app)).unwrap();
        assert!(app.review.as_ref().unwrap().expanded);
        assert!(
            app.review_view_rows
                .iter()
                .any(|p| matches!(p, Some((0, 0))))
        );
    }
    #[test]
    fn messages_keep_agent_names_and_legacy_roles_render_readably() {
        let mut app = App::new(None).unwrap();
        app.messages.clear();
        app.agent = 0;
        app.message("you", "Hello");
        app.message("assistant", "Plan");
        app.agent = 1;
        app.message("mock", "Offline response");
        let lines = chat_lines(&app, 80)
            .iter()
            .map(ToString::to_string)
            .collect::<Vec<_>>();
        let headings = lines
            .iter()
            .filter(|line| line.trim_end().ends_with(':'))
            .map(|line| line.trim())
            .collect::<Vec<_>>();
        assert_eq!(headings, ["You:", "Planner:", "Blogger:"]);
        let restored: crate::app::Message =
            serde_json::from_str(r#"{"role":"assistant","text":"Old response"}"#).unwrap();
        assert!(restored.agent.is_none());
        assert!(restored.model.is_none());
        app.messages.push(restored);
        let lines = chat_lines(&app, 80);
        assert_eq!(lines[lines.len() - 3].to_string(), "Blogger:");
        let restored: crate::app::Message =
            serde_json::from_str(&serde_json::to_string(&app.messages[1]).unwrap()).unwrap();
        assert_eq!(restored.agent.as_deref(), Some("Planner"));
        assert_eq!(restored.model, app.messages[1].model);
    }

    #[test]
    fn borderless_editor_and_prompt_use_lighter_surfaces_in_both_themes() {
        for theme in ["mocha", "daylight"] {
            for (width, height) in [(140, 40), (80, 30), (30, 10)] {
                let mut app = App::new(None).unwrap();
                app.theme = crate::config::Theme::named(theme);
                app.agent = 0;
                app.messages.clear();
                app.focus = Focus::Chat;
                app.compose_insert("hello 界👩‍💻");
                let mut terminal = Terminal::new(TestBackend::new(width, height)).unwrap();
                terminal.draw(|frame| draw(frame, &mut app)).unwrap();
                let buffer = terminal.backend().buffer();
                assert_ne!(app.theme.surface, app.theme.bg);
                assert_eq!(
                    buffer[(app.editor_area.x, app.editor_area.y)].bg,
                    app.theme.surface
                );
                assert_eq!(
                    buffer[(app.composer_area.x, app.composer_area.y)].bg,
                    app.theme.surface
                );
                assert_eq!(
                    buffer[(app.composer_area.x, app.composer_area.bottom())].bg,
                    app.theme.surface
                );
                assert_eq!(buffer[(app.chat_area.x, app.chat_area.y)].symbol(), "»");
                assert!(
                    buffer
                        .content()
                        .iter()
                        .all(|cell| !["─", "│", "┌", "┐", "└", "┘"].contains(&cell.symbol()))
                );
                assert!(app.composer_area.height > 0);
                let cursor = terminal.get_cursor_position().unwrap();
                assert!(app.composer_area.contains(cursor));
                assert!(cursor.x < width && cursor.y < height);
            }
        }
    }

    #[test]
    fn submitted_messages_fill_lighter_rows_and_replies_keep_standard_background() {
        for theme in ["mocha", "daylight"] {
            let mut app = App::new(None).unwrap();
            app.theme = crate::config::Theme::named(theme);
            app.messages.clear();
            app.config.model = "provider::model:26b".into();
            app.message("you", "submitted 界👩‍💻\nsecond line");
            app.message("assistant", "Agent reply");
            let mut terminal = Terminal::new(TestBackend::new(40, 20)).unwrap();
            terminal
                .draw(|frame| {
                    frame.render_widget(
                        Paragraph::new(chat_lines(&app, 40))
                            .style(Style::default().bg(app.theme.bg)),
                        frame.area(),
                    );
                })
                .unwrap();
            let buffer = terminal.backend().buffer();
            let rows = (0..20)
                .map(|y| (0..40).map(|x| buffer[(x, y)].symbol()).collect::<String>())
                .collect::<Vec<_>>();
            let submitted = rows
                .iter()
                .position(|row| row.contains("submitted"))
                .unwrap() as u16;
            let reply = rows
                .iter()
                .position(|row| row.contains("Agent reply"))
                .unwrap() as u16;
            let footer = rows
                .iter()
                .position(|row| row.contains("provider:model:26b"))
                .unwrap() as u16;
            // Wide-glyph continuation cells are reset by Ratatui and not emitted
            // separately; their background belongs to the leading glyph cell.
            let mut x = 0;
            while x < 40 {
                assert_eq!(buffer[(x, submitted)].bg, app.theme.surface);
                x += display_width(buffer[(x, submitted)].symbol()).max(1) as u16;
            }
            for x in 0..40 {
                assert_eq!(buffer[(x, submitted + 1)].bg, app.theme.surface);
                assert_eq!(buffer[(x, reply)].bg, app.theme.bg);
                assert_eq!(buffer[(x, footer)].bg, app.theme.bg);
            }
            assert!(submitted < reply && reply < footer);
        }
    }

    #[test]
    fn response_footers_keep_original_model_and_mock_is_explicitly_offline() {
        let mut app = App::new(None).unwrap();
        app.messages.clear();
        app.config.model = "provider::model:26b".into();
        app.message("assistant", "first answer");
        app.config.model = "other::different:8b".into();
        app.message("mock", "offline demonstration");
        let lines = chat_lines(&app, 80)
            .iter()
            .map(ToString::to_string)
            .collect::<Vec<_>>();
        assert_eq!(lines[2], "provider:model:26b · in ? out ? · ? tk/s");
        assert_eq!(lines[6], "mock (offline)");
        assert!(!lines.iter().any(|line| line.contains("different:8b")));
        let restored: crate::app::Message =
            serde_json::from_str(&serde_json::to_string(&app.messages[0]).unwrap()).unwrap();
        assert_eq!(restored.model.as_deref(), Some("provider::model:26b"));
    }

    #[test]
    fn usage_footer_and_status_show_counts_rates_partial_totals_and_scaled_sizes() {
        let mut app = App::new(None).unwrap();
        app.messages.clear();
        app.config.model = "provider::fixture".into();
        app.message("assistant", "answer");
        let usage = crate::backend::RequestUsage {
            input_tokens: 120,
            output_tokens: 30,
            seconds: 2.0,
            rounds: 1,
            ..Default::default()
        };
        app.messages[0].usage = Some(usage.clone());
        app.live.usage = usage;
        let lines = chat_lines(&app, 30)
            .iter()
            .map(ToString::to_string)
            .collect::<Vec<_>>()
            .join("");
        assert!(lines.contains("in 120 out 30 · 15.0 tk/s"));
        app.live.usage.input_unknown = true;
        app.document.insert("hello 界");
        let status = status_lines(&app, 140).join("");
        assert!(status.contains("2 words · 7 chars · 9 b"));
        assert!(status.contains("Tokens in 120+? out 30"));
        assert_eq!(file_size(0), "0 b");
        assert_eq!(file_size(999), "999 b");
        assert_eq!(file_size(1_000), "1.00 KB");
        assert_eq!(file_size(1_000_000), "1.00 MB");
        assert_eq!(file_size(1_000_000_000), "1.00 GB");
        assert_eq!(token_count(0, true), "?");
        let restored: crate::app::Message =
            serde_json::from_str(&serde_json::to_string(&app.messages[0]).unwrap()).unwrap();
        assert_eq!(restored.usage, app.messages[0].usage);
    }

    #[test]
    fn prompt_footer_has_blank_separator_and_panel_bottom_matches_editor() {
        for theme in ["mocha", "daylight"] {
            for (width, height) in [(140, 40), (124, 30), (124, 10), (80, 30), (30, 10)] {
                for text in ["hello".into(), "wrapped 界👩‍💻\n".repeat(30)] {
                    let mut app = App::new(None).unwrap();
                    app.sidebar_visible = false;
                    app.theme = crate::config::Theme::named(theme);
                    app.focus = Focus::Chat;
                    app.agent = 0;
                    app.config.model = "mock".into();
                    app.config.agent_modes.clear();
                    app.messages.clear();
                    app.compose_insert(&text);
                    let mut terminal = Terminal::new(TestBackend::new(width, height)).unwrap();
                    terminal.draw(|frame| draw(frame, &mut app)).unwrap();
                    let buffer = terminal.backend().buffer();
                    let footer_y = app.chat_area.bottom() - 1;
                    let footer = (app.composer_area.x..app.composer_area.right())
                        .map(|x| buffer[(x, footer_y)].symbol())
                        .collect::<String>();
                    assert!(footer.contains("Planner Chat · mock"));
                    if width >= 80 {
                        assert!(footer.contains("Planner Chat · mock (offline)"));
                    }
                    assert_eq!(
                        footer_y,
                        height
                            - displayed_status_lines(&app, app.tab_area.width as usize, height)
                                .len() as u16
                            - 2,
                        "no spacing below the prompt panel"
                    );
                    if width >= 124 {
                        assert_eq!(footer_y, app.editor_area.bottom());
                        assert_eq!(buffer[(app.editor_area.x, footer_y)].bg, app.theme.surface);
                    }
                    if (width, height) != (30, 10) {
                        assert_eq!(app.composer_area.bottom() + 1, footer_y);
                        for x in app.composer_area.x..app.composer_area.right() {
                            let cell = &buffer[(x, footer_y - 1)];
                            assert_eq!(cell.symbol(), " ");
                            assert_eq!(cell.bg, app.theme.surface);
                        }
                    }
                    assert!(app.composer_area.height > 0);
                    assert!(
                        app.composer_area
                            .contains(terminal.get_cursor_position().unwrap())
                    );
                }
            }
        }
    }

    #[test]
    fn chat_speakers_have_distinct_colors_and_prompt_agent_matches_reply() {
        for theme in ["mocha", "daylight"] {
            for agent in [0, 1] {
                for width in [140, 80, 30] {
                    let mut app = App::new(None).unwrap();
                    // At minimum width, test the full prompt without the optional tree.
                    app.sidebar_visible = width >= 60;
                    app.theme = crate::config::Theme::named(theme);
                    app.agent = agent;
                    app.messages.clear();
                    app.message("you", "hello");
                    app.message("assistant", "reply");
                    let mut terminal = Terminal::new(TestBackend::new(width, 60)).unwrap();
                    terminal.draw(|frame| draw(frame, &mut app)).unwrap();
                    let buffer = terminal.backend().buffer();
                    let heading_cell = |name: &str| {
                        (app.chat_area.y..app.chat_area.bottom())
                            .find_map(|y| {
                                let row = (app.chat_area.x..app.chat_area.right())
                                    .map(|x| buffer[(x, y)].symbol())
                                    .collect::<String>();
                                (row.trim() == format!("{name}:")).then(|| {
                                    &buffer[(app.chat_area.x + row.find(name).unwrap() as u16, y)]
                                })
                            })
                            .unwrap()
                    };
                    let you = heading_cell("You");
                    let reply = heading_cell(&app.agents[agent].name);
                    assert_eq!(you.fg, app.theme.green);
                    assert_eq!(reply.fg, app.theme.accent);
                    assert_ne!(you.fg, reply.fg);
                    assert_eq!(you.bg, app.theme.surface);
                    assert_eq!(reply.bg, app.theme.bg);
                    let footer = &buffer[(app.composer_area.x, app.chat_area.bottom() - 1)];
                    assert_eq!(footer.fg, reply.fg);
                    assert_eq!(footer.bg, app.theme.surface);
                    let model_x = app.composer_area.x + app.agents[agent].name.len() as u16 + 8;
                    assert_eq!(
                        buffer[(model_x, app.chat_area.bottom() - 1)].fg,
                        app.theme.muted
                    );
                }
            }
        }
    }

    fn markdown_style_at(lines: &[Line<'_>], needle: &str) -> Style {
        for line in lines {
            if let Some(position) = line.to_string().find(needle) {
                let mut offset = 0;
                for span in &line.spans {
                    if (offset..offset + span.content.len()).contains(&position) {
                        return line.style.patch(span.style);
                    }
                    offset += span.content.len();
                }
            }
        }
        panic!("No Markdown span for {needle:?}");
    }

    #[test]
    fn editor_colors_both_bold_delimiters_without_styling_following_text() {
        for theme in ["mocha", "daylight"] {
            for text in [
                "1. **Text** - this is my text",
                "* **Text** - this is my text",
                "1. __Text__ - this is my text",
            ] {
                let mut app = App::new(None).unwrap();
                app.theme = crate::config::Theme::named(theme);
                app.document.text = text.into();
                let mut terminal = Terminal::new(TestBackend::new(140, 40)).unwrap();
                terminal.draw(|frame| draw(frame, &mut app)).unwrap();
                let buffer = terminal.backend().buffer();
                let start = text.find("Text").unwrap() - 2;
                let end = start + "**Text**".len();
                for (offset, _) in text.char_indices() {
                    let cell = &buffer[(app.editor_area.x + offset as u16, app.editor_area.y)];
                    let bold = (start..end).contains(&offset);
                    assert_eq!(
                        cell.modifier.contains(Modifier::BOLD),
                        bold,
                        "{text}: {offset}"
                    );
                    assert_eq!(
                        cell.fg,
                        if bold { app.theme.accent } else { app.theme.fg },
                        "{text}: {offset}"
                    );
                    assert!(!cell.modifier.contains(Modifier::ITALIC));
                }
            }
        }
    }

    #[test]
    fn editor_star_list_markers_do_not_italicize_items() {
        let text = "* plain item\n  * nested item\n\t*\ttab item\n* *italic* plain\n* **bold** plain\n* 界👩‍💻 plain\n*italic* plain";
        for theme in ["mocha", "daylight"] {
            let mut app = App::new(None).unwrap();
            app.theme = crate::config::Theme::named(theme);
            app.document.text = text.into();
            let mut terminal = Terminal::new(TestBackend::new(140, 40)).unwrap();
            terminal.draw(|frame| draw(frame, &mut app)).unwrap();
            let buffer = terminal.backend().buffer();
            for (row, needle, modifier, color) in [
                (0, "* plain item", Modifier::empty(), app.theme.fg),
                (1, "* nested item", Modifier::empty(), app.theme.fg),
                (2, "tab item", Modifier::empty(), app.theme.fg),
                (3, "italic", Modifier::ITALIC, app.theme.yellow),
                (3, "plain", Modifier::empty(), app.theme.fg),
                (4, "bold", Modifier::BOLD, app.theme.accent),
                (4, "plain", Modifier::empty(), app.theme.fg),
                (5, "plain", Modifier::empty(), app.theme.fg),
                (6, "italic", Modifier::ITALIC, app.theme.yellow),
                (6, "plain", Modifier::empty(), app.theme.fg),
            ] {
                let y = app.editor_area.y + row;
                let rendered = (app.editor_area.x..app.editor_area.right())
                    .map(|x| buffer[(x, y)].symbol())
                    .collect::<String>();
                let prefix = &rendered[..rendered.find(needle).unwrap()];
                let x = app.editor_area.x + display_width(prefix) as u16;
                let cell = &buffer[(x, y)];
                assert_eq!(
                    cell.modifier & (Modifier::BOLD | Modifier::ITALIC),
                    modifier,
                    "{theme}: {row}: {needle}"
                );
                assert_eq!(cell.fg, color, "{theme}: {row}: {needle}");
            }
            assert_eq!(app.document.text, text);
        }
    }

    #[test]
    fn markdown_reply_colors_headings_emphasis_code_links_and_quotes_without_hiding_source() {
        let text = "# Heading\nplain **bold** and *italic* and `inline`\n[link](https://example.invalid)\n> quote\n~~removed~~\n```rust\nlet code = \"**not bold**\";\n```\nafter";
        for theme in ["mocha", "daylight"] {
            let mut app = App::new(None).unwrap();
            app.theme = crate::config::Theme::named(theme);
            let lines = markdown_reply_lines(text, 200, &app);
            assert_eq!(
                lines
                    .iter()
                    .map(ToString::to_string)
                    .collect::<Vec<_>>()
                    .join("\n"),
                text
            );
            for needle in ["Heading", "bold** and"] {
                let style = markdown_style_at(&lines, needle);
                assert_eq!(style.fg, Some(app.theme.accent));
                assert!(style.add_modifier.contains(Modifier::BOLD));
            }
            let italic = markdown_style_at(&lines, "italic");
            assert_eq!(italic.fg, Some(app.theme.yellow));
            assert!(italic.add_modifier.contains(Modifier::ITALIC));
            for needle in ["inline", "rust", "let code", "not bold"] {
                let style = markdown_style_at(&lines, needle);
                assert_eq!(style.fg, Some(app.theme.green));
                assert!(!style.add_modifier.contains(Modifier::BOLD));
            }
            let link = markdown_style_at(&lines, "link");
            assert_eq!(link.fg, Some(app.theme.accent));
            assert!(link.add_modifier.contains(Modifier::UNDERLINED));
            assert_eq!(markdown_style_at(&lines, "quote").fg, Some(app.theme.muted));
            assert!(
                markdown_style_at(&lines, "removed")
                    .add_modifier
                    .contains(Modifier::CROSSED_OUT)
            );
            assert_eq!(markdown_style_at(&lines, "after").fg, Some(app.theme.fg));
            let nested = markdown_reply_lines("**bold *nested* text**", 80, &app);
            let style = markdown_style_at(&nested, "nested");
            assert_eq!(style.fg, Some(app.theme.yellow));
            assert!(
                style
                    .add_modifier
                    .contains(Modifier::BOLD | Modifier::ITALIC)
            );
            assert!(
                lines
                    .iter()
                    .flat_map(|line| &line.spans)
                    .all(|span| span.style.bg == Some(app.theme.bg))
            );
        }
    }

    #[test]
    fn markdown_reply_wraps_unicode_and_handles_streamed_fragments_and_literal_markers() {
        let app = App::new(None).unwrap();
        let text = "**wrapped 界👩‍💻\tbold text and more words** plain";
        for width in [8, 17, 40] {
            let lines = markdown_reply_lines(text, width, &app);
            assert_eq!(
                lines.iter().map(ToString::to_string).collect::<String>(),
                wrapped(text, width).concat()
            );
            assert!(lines.iter().all(|line| line.width() <= width));
            assert!(lines.iter().skip(1).any(|line| {
                line.spans
                    .iter()
                    .any(|span| span.style.add_modifier.contains(Modifier::BOLD))
            }));
        }
        let incomplete = markdown_reply_lines("**unfinished", 80, &app);
        assert_eq!(
            markdown_style_at(&incomplete, "unfinished").fg,
            Some(app.theme.fg)
        );
        let complete = markdown_reply_lines("**finished**", 80, &app);
        assert!(
            markdown_style_at(&complete, "finished")
                .add_modifier
                .contains(Modifier::BOLD)
        );
        let literal = markdown_reply_lines(r"plain snake_case_word and \*escaped\*", 80, &app);
        for needle in ["case", "escaped"] {
            let style = markdown_style_at(&literal, needle);
            assert_eq!(style.fg, Some(app.theme.fg));
            assert!(!style.add_modifier.contains(Modifier::ITALIC));
        }
        let escaped = markdown_reply_lines("\x1b[31mtext", 80, &app);
        assert!(!escaped[0].to_string().contains('\x1b'));
    }

    #[test]
    fn markdown_is_only_highlighted_for_bot_replies_and_does_not_leak_between_messages() {
        let mut app = App::new(None).unwrap();
        app.messages.clear();
        app.message("you", "**user bold**");
        app.message("system", "**system bold**");
        app.message("assistant", "```\nopen code");
        app.message("assistant", "plain reply");
        app.message("mock", "**mock bold**");
        let lines = chat_lines(&app, 80);
        for needle in ["user bold", "system bold", "plain reply"] {
            let style = markdown_style_at(&lines, needle);
            assert_eq!(style.fg, Some(app.theme.fg));
            assert!(!style.add_modifier.contains(Modifier::BOLD));
        }
        assert_eq!(
            markdown_style_at(&lines, "user bold").bg,
            Some(app.theme.surface)
        );
        assert_eq!(
            markdown_style_at(&lines, "open code").fg,
            Some(app.theme.green)
        );
        assert!(
            markdown_style_at(&lines, "mock bold")
                .add_modifier
                .contains(Modifier::BOLD)
        );
    }

    #[test]
    fn agent_and_model_are_inside_prompt_not_in_global_status() {
        for (width, height) in [(140, 40), (80, 30), (30, 10)] {
            let mut app = App::new(None).unwrap();
            app.sidebar_visible = width >= 60;
            app.agent = 0;
            app.config.agent_modes.clear();
            app.config.model = "ollama::test:26b".into();
            let mut terminal = Terminal::new(TestBackend::new(width, height)).unwrap();
            terminal.draw(|frame| draw(frame, &mut app)).unwrap();
            let buffer = terminal.backend().buffer();
            let row = |y, start, end| {
                (start..end)
                    .map(|x| buffer[(x, y)].symbol())
                    .collect::<String>()
            };
            assert!(
                row(
                    app.chat_area.bottom() - 1,
                    app.chat_area.x + 1,
                    app.chat_area.right() - 1
                )
                .contains("Planner Chat · ollama:")
            );
            if width >= 80 {
                assert!(
                    row(
                        app.chat_area.bottom() - 1,
                        app.chat_area.x + 1,
                        app.chat_area.right() - 1
                    )
                    .contains("Planner Chat · ollama:test:26b")
                );
            }
            if app.composer_area.height > 0 {
                assert!(app.composer_area.bottom() < app.chat_area.bottom());
            }
            let status = row(height - 2, 0, width);
            assert!(!status.contains("ollama:test:26b"));
            assert!(!status.contains(&app.config.theme));
            assert!(!status.contains("Planner"));
            assert!(!status.contains("EDITOR"));
            assert!(!status.contains("CHAT"));
        }
    }

    #[test]
    fn agent_picker_renders_scrolled_choices_and_mouse_selects_visible_agent() {
        for (width, height) in [(140, 40), (80, 30), (30, 10)] {
            let mut app = App::new(None).unwrap();
            for index in 0..20 {
                app.agents.push(crate::app::Agent {
                    name: format!("Custom {index}"),
                    description: "Description".into(),
                    instructions: String::new(),
                });
            }
            let selected = app.agents.len() - 1;
            app.agent_picker = Some(selected);
            let mut terminal = Terminal::new(TestBackend::new(width, height)).unwrap();
            terminal.draw(|frame| draw(frame, &mut app)).unwrap();
            let buffer = terminal.backend().buffer();
            let screen = buffer
                .content()
                .iter()
                .map(|cell| cell.symbol())
                .collect::<String>();
            assert!(screen.contains("Agents"));
            assert!(screen.contains("> Custom 19"));
            assert!(app.popup_choice_start > 0);
            assert!(app.popup_choice_area.bottom() <= height);
            let expected = app.popup_choice_start;
            app.mouse(crossterm::event::MouseEvent {
                kind: crossterm::event::MouseEventKind::Down(crossterm::event::MouseButton::Left),
                column: app.popup_choice_area.x,
                row: app.popup_choice_area.y,
                modifiers: crossterm::event::KeyModifiers::NONE,
            });
            assert_eq!(app.agent, expected);
            assert!(app.agent_picker.is_none());
        }
    }

    #[test]
    fn filename_is_in_status_and_mode_follows_agent_in_prompt_not_headers() {
        for (width, height) in [(140, 40), (80, 30), (30, 10)] {
            for (mode, title) in [(AgentMode::Chat, "Chat"), (AgentMode::Agent, "Agent")] {
                for path in [None, Some("draft.md"), Some("界👩‍💻.md")] {
                    let mut app = App::new(None).unwrap();
                    app.sidebar_visible = width >= 60;
                    app.agent = 0;
                    app.config.model = "mock".into();
                    app.document.path = path.map(Into::into);
                    app.document.insert("unsaved");
                    app.config
                        .agent_modes
                        .insert(app.agents[app.agent].name.clone(), mode);
                    let mut terminal = Terminal::new(TestBackend::new(width, height)).unwrap();
                    terminal.draw(|frame| draw(frame, &mut app)).unwrap();
                    let buffer = terminal.backend().buffer();
                    let row = |y, start, end| {
                        let mut text = String::new();
                        let mut x = start;
                        while x < end {
                            let symbol = buffer[(x, y)].symbol();
                            text.push_str(symbol);
                            x += display_width(symbol).max(1) as u16;
                        }
                        text
                    };
                    if height >= 11 {
                        let tab_row = row(0, 0, width);
                        assert!(
                            tab_row.contains("Untitled")
                                || tab_row.contains("draft.md")
                                || tab_row.contains("界👩‍💻.md")
                        );
                    } else {
                        assert!(
                            row(0, app.tab_area.x, width).trim().is_empty(),
                            "unexpected row0={:?} size={width}x{height}",
                            row(0, 0, width)
                        );
                    }
                    let header = row(app.chat_area.y, app.chat_area.x, app.chat_area.right());
                    assert_eq!(header.trim(), "»");
                    let count = displayed_status_lines(&app, app.tab_area.width as usize, height)
                        .len() as u16;
                    let status = (height.saturating_sub(count + 1)..height.saturating_sub(1))
                        .map(|y| row(y, app.tab_area.x, width).trim().to_owned())
                        .collect::<Vec<_>>()
                        .join("");
                    let expected_name = path.unwrap_or(if width == 30 {
                        "[Untitled…"
                    } else {
                        "[Untitled]"
                    });
                    assert!(
                        status.contains(expected_name),
                        "status={status:?} expected={expected_name:?} width={width} path={path:?}"
                    );
                    assert!(status.contains(" * · ") || status.contains("* ·"));
                    let compact = status.split_whitespace().collect::<String>();
                    if height >= 20 {
                        assert!(compact.contains("1words·7chars·7b"));
                        assert!(compact.contains("Tokensin0out0"));
                    }
                    assert!(!status.contains("CHAT"));
                    assert!(!status.contains("EDITOR"));
                    assert!(!status.contains(&app.agents[app.agent].name));
                    let footer = row(
                        app.chat_area.bottom() - 1,
                        app.chat_area.x,
                        app.chat_area.right(),
                    );
                    assert!(
                        footer.contains(&format!("{} {title} · mock", app.agents[app.agent].name))
                    );
                    if width >= 80 {
                        assert!(footer.contains("mock (offline)"));
                    }
                    app.document.undo();
                    terminal.draw(|frame| draw(frame, &mut app)).unwrap();
                    let buffer = terminal.backend().buffer();
                    let y = height
                        - displayed_status_lines(&app, app.tab_area.width as usize, height).len()
                            as u16
                        - 1;
                    let mut status = String::new();
                    let mut x = app.tab_area.x;
                    while x < width {
                        let symbol = buffer[(x, y)].symbol();
                        status.push_str(symbol);
                        x += display_width(symbol).max(1) as u16;
                    }
                    assert!(status.trim().starts_with(&format!("{expected_name} · 1:1")));
                }
            }
        }
    }

    #[test]
    fn spinner_colors_progress_smoothly_through_a_complete_rainbow() {
        assert_eq!(spinner_color(0), Color::Rgb(255, 0, 0));
        assert_eq!(spinner_color(20), Color::Rgb(255, 255, 0));
        assert_eq!(spinner_color(40), Color::Rgb(0, 255, 0));
        assert_eq!(spinner_color(60), Color::Rgb(0, 255, 255));
        assert_eq!(spinner_color(80), Color::Rgb(0, 0, 255));
        assert_eq!(spinner_color(100), Color::Rgb(255, 0, 255));
        assert_eq!(spinner_color(120), spinner_color(0));
        for frame in 0..120 {
            let Color::Rgb(r, g, b) = spinner_color(frame) else {
                panic!()
            };
            let Color::Rgb(next_r, next_g, next_b) = spinner_color(frame + 1) else {
                panic!()
            };
            assert!(r.abs_diff(next_r) <= 13);
            assert!(g.abs_diff(next_g) <= 13);
            assert!(b.abs_diff(next_b) <= 13);
        }
    }

    #[test]
    fn slash_popup_renders_before_existing_prompt_text() {
        for (width, height) in [(140, 40), (80, 30)] {
            let mut app = App::new(None).unwrap();
            app.focus = Focus::Chat;
            app.compose_insert("界👩‍💻 existing draft\nsecond line");
            app.key(crossterm::event::KeyEvent::new(
                crossterm::event::KeyCode::Home,
                crossterm::event::KeyModifiers::NONE,
            ));
            app.compose_insert("/");
            let mut terminal = Terminal::new(TestBackend::new(width, height)).unwrap();
            terminal.draw(|frame| draw(frame, &mut app)).unwrap();
            assert!(app.popup_choice_area.height > 0);
            let buffer = terminal.backend().buffer();
            let popup = app.popup_choice_area;
            let text = (popup.y..popup.bottom())
                .flat_map(|y| (popup.x..popup.right()).map(move |x| buffer[(x, y)].symbol()))
                .collect::<String>();
            assert!(text.contains("/connect"));
            assert_eq!(app.composer, "/界👩‍💻 existing draft\nsecond line");
        }
    }

    #[test]
    fn command_errors_render_above_prompt_hints() {
        for (width, height) in [(140, 40), (80, 30)] {
            let mut app = App::new(None).unwrap();
            app.focus = Focus::Chat;
            app.compose_insert("/theme unknown");
            app.key(crossterm::event::KeyEvent::new(
                crossterm::event::KeyCode::Enter,
                crossterm::event::KeyModifiers::NONE,
            ));
            let mut terminal = Terminal::new(TestBackend::new(width, height)).unwrap();
            terminal.draw(|frame| draw(frame, &mut app)).unwrap();
            let buffer = terminal.backend().buffer();
            let hint_y = app.composer_area.y - 2;
            let error_y = hint_y
                - wrapped(
                    &format!("ERROR: {}", app.status),
                    usize::from(app.chat_area.width - 2),
                )
                .len() as u16;
            let row = |y| {
                (app.chat_area.x + 1..app.chat_area.right() - 1)
                    .map(|x| buffer[(x, y)].symbol())
                    .collect::<String>()
            };
            assert!(row(error_y).contains("ERROR: Unknown theme"));
            assert!(row(hint_y).contains("Enter submits"));
            assert_eq!(buffer[(app.chat_area.x + 1, error_y)].fg, app.theme.red);
            assert_eq!(app.composer.trim(), "/theme unknown");

            app.notify(Level::Success, "Saved");
            terminal.draw(|frame| draw(frame, &mut app)).unwrap();
            let buffer = terminal.backend().buffer();
            let chat = (app.chat_area.y..app.chat_area.bottom())
                .flat_map(|y| {
                    (app.chat_area.x..app.chat_area.right()).map(move |x| buffer[(x, y)].symbol())
                })
                .collect::<String>();
            assert!(!chat.contains("ERROR:"));
        }
    }

    #[test]
    fn filename_popup_renders_input_cursor_and_errors_at_supported_sizes() {
        for (width, height) in [(140, 40), (80, 30), (30, 10)] {
            let mut app = App::new(None).unwrap();
            app.command("/save").unwrap();
            app.paste(&"界👩‍💻".repeat(100));
            app.save_prompt.as_mut().unwrap().error = Some("Choose another filename".into());
            let mut terminal = Terminal::new(TestBackend::new(width, height)).unwrap();
            terminal.draw(|frame| draw(frame, &mut app)).unwrap();
            let screen = terminal
                .backend()
                .buffer()
                .content()
                .iter()
                .map(|cell| cell.symbol())
                .collect::<String>();
            assert!(screen.contains("Save document"));
            assert!(screen.contains("Filename"));
            assert!(screen.contains("Choose another filename"));
            let cursor = terminal.get_cursor_position().unwrap();
            assert!(cursor.x < width && cursor.y < height);
        }
    }

    #[test]
    fn long_errors_wrap_safely_at_all_supported_sizes() {
        for (width, height) in [(140, 40), (80, 30), (30, 10)] {
            let mut app = App::new(None).unwrap();
            app.focus = Focus::Chat;
            app.notify(Level::Error, "Cannot open 界👩‍💻 document. ".repeat(20));
            let mut terminal = Terminal::new(TestBackend::new(width, height)).unwrap();
            terminal.draw(|frame| draw(frame, &mut app)).unwrap();
            assert!(app.composer_area.bottom() <= app.chat_area.bottom());
        }
    }

    #[test]
    fn sidebar_stays_visible_after_opening_file_without_parent_entry() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("note.md"), "hello").unwrap();
        let mut app = App::new(None).unwrap();
        app.launch_root = dir.path().canonicalize().unwrap();
        app.command("/files").unwrap();
        app.key(crossterm::event::KeyEvent::new(
            crossterm::event::KeyCode::Enter,
            crossterm::event::KeyModifiers::NONE,
        ));
        let mut terminal = Terminal::new(TestBackend::new(140, 40)).unwrap();
        terminal.draw(|frame| draw(frame, &mut app)).unwrap();
        let buffer = terminal.backend().buffer();
        let contents = (app.sidebar_area.y..app.sidebar_area.bottom())
            .map(|y| {
                (app.sidebar_area.x..app.sidebar_area.right())
                    .map(|x| buffer[(x, y)].symbol())
                    .collect::<String>()
            })
            .collect::<Vec<_>>()
            .join("\n");
        assert!(contents.contains("note.md"), "{contents}");
        assert!(!contents.contains("../"), "{contents}");
        assert_eq!(app.document.text, "hello");
    }

    #[test]
    fn sidebar_mouse_rows_select_expand_open_and_preserve_multi_selection_menu() {
        use crossterm::event::{
            KeyCode, KeyEvent, KeyModifiers, MouseButton, MouseEvent, MouseEventKind,
        };
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().canonicalize().unwrap();
        std::fs::create_dir(root.join("folder")).unwrap();
        std::fs::write(root.join("folder/child.md"), "child").unwrap();
        std::fs::write(root.join("other.md"), "other").unwrap();
        let mut app = App::new(None).unwrap();
        app.launch_root = root.clone();
        app.command("/files").unwrap();
        let mut terminal = Terminal::new(TestBackend::new(140, 40)).unwrap();
        terminal.draw(|frame| draw(frame, &mut app)).unwrap();
        let x = app.sidebar_area.x + 5;
        let y = app.sidebar_area.y + 2;
        app.mouse(MouseEvent {
            kind: MouseEventKind::Down(MouseButton::Left),
            column: x,
            row: y,
            modifiers: KeyModifiers::NONE,
        });
        assert_eq!(app.explorer.as_ref().unwrap().entries.len(), 3);
        terminal.draw(|frame| draw(frame, &mut app)).unwrap();
        app.mouse(MouseEvent {
            kind: MouseEventKind::Down(MouseButton::Left),
            column: x + 4,
            row: y + 1,
            modifiers: KeyModifiers::NONE,
        });
        assert!(app.document.text.is_empty(), "single click must not open");
        assert_eq!(
            app.explorer.as_ref().unwrap().current().unwrap().name,
            "child.md"
        );
        app.key(KeyEvent::new(KeyCode::Char('a'), KeyModifiers::CONTROL));
        app.mouse(MouseEvent {
            kind: MouseEventKind::Down(MouseButton::Right),
            column: x + 4,
            row: y + 1,
            modifiers: KeyModifiers::NONE,
        });
        assert_eq!(app.explorer.as_ref().unwrap().marked.len(), 3);
        terminal.draw(|frame| draw(frame, &mut app)).unwrap();
        let menu = app.file_menu_area;
        app.mouse(MouseEvent {
            kind: MouseEventKind::Down(MouseButton::Left),
            column: menu.x,
            row: menu.y + 2,
            modifiers: KeyModifiers::NONE,
        });
        assert!(app.file_menu.is_none());
        assert_eq!(
            app.file_clipboard.as_ref().unwrap().paths,
            vec![root.join("folder"), root.join("other.md")]
        );
        // Two unmodified clicks open the child; the menu must reset click tracking.
        for _ in 0..2 {
            app.mouse(MouseEvent {
                kind: MouseEventKind::Down(MouseButton::Left),
                column: x + 4,
                row: y + 1,
                modifiers: KeyModifiers::NONE,
            });
        }
        assert_eq!(app.document.text, "child");
    }

    #[test]
    fn file_popups_fit_narrow_terminals_and_scrolled_menu_mouse_hits_correct_action() {
        use crossterm::event::{
            KeyCode, KeyEvent, KeyModifiers, MouseButton, MouseEvent, MouseEventKind,
        };
        for (width, height) in [(140, 40), (30, 10), (10, 5)] {
            let temp = tempfile::tempdir().unwrap();
            let mut app = App::new(None).unwrap();
            app.launch_root = temp.path().canonicalize().unwrap();
            app.command("/files").unwrap();
            app.key(KeyEvent::new(KeyCode::F(10), KeyModifiers::SHIFT));
            let mut terminal = Terminal::new(TestBackend::new(width, height)).unwrap();
            for _ in 0..10 {
                app.key(KeyEvent::new(KeyCode::Down, KeyModifiers::NONE));
            }
            terminal.draw(|frame| draw(frame, &mut app)).unwrap();
            assert!(app.file_menu_area.right() <= width);
            assert!(app.file_menu_area.bottom() <= height);
            let scroll = app.file_menu.as_ref().unwrap().scroll;
            assert!(scroll <= 10);
            let row = app.file_menu_area.y + (10 - scroll) as u16;
            app.mouse(MouseEvent {
                kind: MouseEventKind::Down(MouseButton::Left),
                column: app.file_menu_area.x,
                row,
                modifiers: KeyModifiers::NONE,
            });
            assert!(
                app.file_menu.is_none(),
                "visible last row should invoke Refresh"
            );
            app.key(KeyEvent::new(
                KeyCode::Char('N'),
                KeyModifiers::CONTROL | KeyModifiers::SHIFT,
            ));
            app.paste("界e\u{301}.md");
            terminal.draw(|frame| draw(frame, &mut app)).unwrap();
            assert!(app.file_prompt_area.right() <= width);
            assert!(app.file_prompt_area.bottom() <= height);
            assert!(app.file_prompt.is_some());
            app.key(KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE));
            assert!(app.file_prompt.is_none());
        }
    }

    #[test]
    fn sidebar_buttons_toggle_both_panes_without_adding_rows_or_losing_drafts() {
        use crossterm::event::{KeyModifiers, MouseButton, MouseEvent, MouseEventKind};
        for (width, height) in [(160, 40), (124, 30), (80, 30), (30, 10)] {
            let mut app = App::new(None).unwrap();
            app.compose_insert("draft 界");
            let mut terminal = Terminal::new(TestBackend::new(width, height)).unwrap();
            terminal.draw(|frame| draw(frame, &mut app)).unwrap();
            let shown_width = app.editor_area.width;
            for bot in [false, true] {
                let area = app.bot_toggle_area;
                if app.bot_visible {
                    assert_eq!(area.y, app.chat_area.y);
                }
                app.mouse(MouseEvent {
                    kind: MouseEventKind::Down(MouseButton::Left),
                    column: area.right() - 1,
                    row: area.y,
                    modifiers: KeyModifiers::NONE,
                });
                assert_eq!(app.bot_visible, bot);
                assert_eq!(app.composer, "draft 界");
                terminal.draw(|frame| draw(frame, &mut app)).unwrap();
                if !bot {
                    assert_eq!(app.chat_area, Rect::default());
                    assert_eq!(app.composer_area, Rect::default());
                    assert!(app.chat_view_rows.is_empty());
                    assert!(app.editor_area.width + COLLAPSED_RAIL_WIDTH >= shown_width);
                    assert_eq!(app.focus, Focus::Editor);
                    assert!(
                        terminal
                            .backend()
                            .buffer()
                            .content()
                            .iter()
                            .map(|c| c.symbol())
                            .collect::<String>()
                            .contains("«")
                    );
                } else {
                    assert!(app.chat_area.width > 0 && app.chat_area.height > 0);
                    assert_eq!(app.focus, Focus::Chat);
                }
                if bot {
                    assert_eq!(app.bot_toggle_area.y, app.chat_area.y);
                    assert_eq!(app.bot_toggle_area.height, 1);
                } else {
                    assert_eq!(app.bot_toggle_area.width, COLLAPSED_RAIL_WIDTH);
                    assert_eq!(app.bot_toggle_area.bottom(), app.editor_area.bottom() + 1);
                    assert!(app.bot_toggle_area.bottom() < height);
                }
            }
            for files in [false, true] {
                let area = app.files_toggle_area;
                app.mouse(MouseEvent {
                    kind: MouseEventKind::Down(MouseButton::Left),
                    column: area.x,
                    row: area.y,
                    modifiers: KeyModifiers::NONE,
                });
                assert_eq!(app.sidebar_visible, files);
                terminal.draw(|frame| draw(frame, &mut app)).unwrap();
                if !files {
                    assert_eq!(app.sidebar_area, Rect::default());
                    assert_eq!(app.sidebar_divider_area, Rect::default());
                    assert_eq!(app.files_toggle_area.width, COLLAPSED_RAIL_WIDTH);
                    assert_eq!(app.files_toggle_area.height, height);
                } else {
                    assert!(app.sidebar_area.width > 0);
                    assert_eq!(app.sidebar_area.y, 0);
                    assert_eq!(app.sidebar_area.height, height);
                    assert_eq!(app.files_toggle_area.y, 0);
                    assert_eq!(app.tab_area.x, app.sidebar_divider_area.right());
                }
            }
        }
    }

    #[test]
    fn all_sidebar_visibility_combinations_fit_and_clear_stale_small_terminal_hitboxes() {
        for (width, height) in [(160, 40), (124, 30), (80, 30), (30, 10)] {
            for files in [true, false] {
                for bot in [true, false] {
                    let mut app = App::new(None).unwrap();
                    app.sidebar_visible = files;
                    app.set_bot_visible(bot);
                    let mut terminal = Terminal::new(TestBackend::new(width, height)).unwrap();
                    terminal.draw(|frame| draw(frame, &mut app)).unwrap();
                    for area in [
                        app.editor_area,
                        app.sidebar_area,
                        app.chat_area,
                        app.files_toggle_area,
                        app.bot_toggle_area,
                    ] {
                        assert!(area.right() <= width);
                        assert!(area.bottom() <= height);
                    }
                    assert!(app.editor_area.width > 0 && app.editor_area.height > 0);
                    if bot {
                        assert_eq!(app.bot_toggle_area.y, app.chat_area.y);
                    } else {
                        assert_eq!(app.bot_toggle_area.width, COLLAPSED_RAIL_WIDTH);
                        assert_eq!(app.bot_toggle_area.bottom(), app.editor_area.bottom() + 1);
                        assert!(app.bot_toggle_area.bottom() < height);
                    }
                    assert!(app.files_toggle_area.right() <= app.bot_toggle_area.x);
                    if !bot {
                        assert_eq!(app.composer_area, Rect::default());
                        assert!(
                            app.editor_area.height
                                >= height.saturating_sub(
                                    status_lines(&app, app.tab_area.width as usize).len() as u16
                                        + 4
                                )
                        );
                    }
                    let mut tiny = Terminal::new(TestBackend::new(10, 5)).unwrap();
                    tiny.draw(|frame| draw(frame, &mut app)).unwrap();
                    assert_eq!(app.files_toggle_area, Rect::default());
                    assert_eq!(app.bot_toggle_area, Rect::default());
                    assert_eq!(app.tab_area, Rect::default());
                    assert_eq!(app.sidebar_area, Rect::default());
                    assert_eq!(app.composer_area, Rect::default());
                }
            }
        }
    }

    #[test]
    fn sidebar_controls_match_pane_background_and_padded_rails_leave_footer_full_width() {
        for theme in ["mocha", "daylight"] {
            for (width, height) in [(160, 40), (80, 30), (30, 10)] {
                for files in [true, false] {
                    for bot in [true, false] {
                        let mut app = App::new(None).unwrap();
                        app.theme = crate::config::Theme::named(theme);
                        app.sidebar_visible = files;
                        app.set_bot_visible(bot);
                        app.notify(Level::Info, "m".repeat(usize::from(width) * 2));
                        let mut terminal = Terminal::new(TestBackend::new(width, height)).unwrap();
                        terminal.draw(|frame| draw(frame, &mut app)).unwrap();
                        let buffer = terminal.backend().buffer();
                        if files {
                            let header = (app.sidebar_area.x..app.sidebar_area.right())
                                .map(|x| buffer[(x, app.sidebar_area.y)].symbol())
                                .collect::<String>();
                            assert!(header.contains("Files"));
                            assert!(!header.contains("Enter opens"));
                        }
                        let files_arrow_x = if files {
                            app.files_toggle_area.x
                        } else {
                            app.files_toggle_area.x + 1
                        };
                        let bot_arrow_x = app.bot_toggle_area.x + u16::from(!bot);
                        assert_eq!(buffer[(files_arrow_x, 0)].bg, app.theme.bg);
                        assert_eq!(
                            buffer[(bot_arrow_x, app.bot_toggle_area.y)].bg,
                            app.theme.bg
                        );
                        for rail in [
                            (!files).then_some(app.files_toggle_area),
                            (!bot).then_some(app.bot_toggle_area),
                        ]
                        .into_iter()
                        .flatten()
                        {
                            assert_eq!(rail.width, COLLAPSED_RAIL_WIDTH);
                            for y in rail.y..rail.bottom() {
                                for x in [rail.x, rail.right() - 1] {
                                    assert_eq!(buffer[(x, y)].symbol(), " ");
                                    assert_eq!(buffer[(x, y)].bg, app.theme.bg);
                                }
                            }
                        }
                        if !bot {
                            let rail = app.bot_toggle_area;
                            let footer_y = rail.bottom();
                            let expected =
                                displayed_status_lines(&app, app.tab_area.width as usize, height);
                            let status = (app.tab_area.x..width)
                                .map(|x| buffer[(x, footer_y)].symbol())
                                .collect::<String>();
                            assert_eq!(status.trim_end(), expected[0].trim_end());
                            // Message text can use even the columns below the rail.
                            assert_eq!(buffer[(width - 1, height - 1)].symbol(), "m");
                            assert_eq!(buffer[(rail.x + 1, rail.bottom() - 1)].symbol(), "○");
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn tab_status_symbols_and_unicode_titles_share_mouse_geometry() {
        use crossterm::event::{KeyModifiers, MouseButton, MouseEvent, MouseEventKind};
        let mut app = App::new(None).unwrap();
        app.document.path = Some(format!("{}\n.md", "界e\u{301}".repeat(30)).into());
        app.set_active_bot_outcome(crate::live::BotOutcome::Error);
        app.add_tab();
        app.set_active_bot_outcome(crate::live::BotOutcome::MockDone);
        let mut terminal = Terminal::new(TestBackend::new(160, 40)).unwrap();
        terminal.draw(|frame| draw(frame, &mut app)).unwrap();
        let title = crate::app::tab_title_for_mouse(&app.tabs[0]);
        let width = display_width(&title) as u16;
        assert!(width <= 32);
        assert!(!title.contains('\n'));
        let status_x = app.tab_area.x + width - 4;
        let buffer = terminal.backend().buffer();
        assert_eq!(buffer[(status_x, app.tab_area.y)].symbol(), "!");
        assert_eq!(buffer[(status_x, app.tab_area.y)].fg, app.theme.red);
        app.mouse(MouseEvent {
            kind: MouseEventKind::Down(MouseButton::Left),
            column: status_x,
            row: app.tab_area.y,
            modifiers: KeyModifiers::NONE,
        });
        assert_eq!(app.active_tab, 0);
        assert_eq!(app.tabs[0].bot_outcome, crate::live::BotOutcome::Error);
        // If a long tab cannot fit, + is drawn and clicked at the same position.
        let mut narrow = Terminal::new(TestBackend::new(30, 12)).unwrap();
        narrow.draw(|frame| draw(frame, &mut app)).unwrap();
        assert_eq!(
            narrow.backend().buffer()[(app.tab_area.x + 1, app.tab_area.y)].symbol(),
            "+"
        );
        app.mouse(MouseEvent {
            kind: MouseEventKind::Down(MouseButton::Left),
            column: app.tab_area.x + 1,
            row: app.tab_area.y,
            modifiers: KeyModifiers::NONE,
        });
        assert_eq!(app.tabs.len(), 3);
    }

    #[test]
    fn collapsed_bot_final_status_is_compact_and_does_not_follow_generic_errors() {
        use crate::live::BotOutcome;
        let mut app = App::new(None).unwrap();
        app.set_bot_visible(false);
        for (outcome, label) in [
            (BotOutcome::Idle, "Idle"),
            (BotOutcome::Done, "Done"),
            (BotOutcome::MockDone, "Done (mock)"),
            (BotOutcome::Error, "Error"),
            (BotOutcome::Cancelled, "Cancelled"),
        ] {
            app.set_active_bot_outcome(outcome);
            app.notify(Level::Error, "Unrelated file error");
            assert!(bot_indicator(&app, 32).to_string().contains(label));
            let compact = bot_indicator(&app, 1);
            assert_eq!(display_width(&compact.to_string()), 1);
            let mut terminal = Terminal::new(TestBackend::new(80, 30)).unwrap();
            terminal.draw(|frame| draw(frame, &mut app)).unwrap();
            let rail = app.bot_toggle_area;
            assert_eq!(
                terminal.backend().buffer()[(rail.x + 1, rail.y)].symbol(),
                "«"
            );
            assert_eq!(
                terminal.backend().buffer()[(rail.x + 1, rail.bottom() - 1)].symbol(),
                compact.to_string()
            );
        }
    }

    #[test]
    fn renders_wide_and_narrow_layouts() {
        for (width, height) in [(140, 40), (124, 30), (80, 30), (30, 10), (10, 5)] {
            let mut app = App::new(None).unwrap();
            app.document.insert("# Heading\nHello **world** 👩‍💻");
            let mut terminal = Terminal::new(TestBackend::new(width, height)).unwrap();
            terminal.draw(|f| draw(f, &mut app)).unwrap();
            if width == 140 {
                assert!(app.chat_area.x > app.editor_area.x);
            }
            if width == 124 {
                assert!(app.sidebar_visible);
                assert!(app.editor_area.width >= 30);
                assert!(app.chat_area.width >= 30);
            }
            if width == 80 {
                assert!(app.chat_area.y > app.editor_area.y);
            }
        }
    }
    #[test]
    fn long_unicode_composer_stays_in_bounds() {
        let mut app = App::new(None).unwrap();
        app.focus = Focus::Chat;
        app.compose_insert(&"界".repeat(100));
        let mut terminal = Terminal::new(TestBackend::new(80, 30)).unwrap();
        terminal.draw(|f| draw(f, &mut app)).unwrap();
    }
    #[test]
    fn long_composer_lines_soft_wrap_without_changing_input() {
        let mut app = App::new(None).unwrap();
        app.focus = Focus::Chat;
        let input = "prompt text that must wrap across several visual rows ".repeat(3);
        app.compose_insert(&input);
        let mut terminal = Terminal::new(TestBackend::new(80, 30)).unwrap();
        terminal.draw(|frame| draw(frame, &mut app)).unwrap();

        assert_eq!(app.composer, input);
        assert!(composer_rows(&input, usize::from(app.composer_area.width)).len() > 1);
    }
    #[test]
    fn long_editor_lines_soft_wrap_without_changing_text() {
        let mut app = App::new(None).unwrap();
        let text = format!("{}界{}", "a".repeat(70), "b".repeat(70));
        app.document.insert(&text);
        let mut terminal = Terminal::new(TestBackend::new(80, 30)).unwrap();
        terminal.draw(|frame| draw(frame, &mut app)).unwrap();

        assert_eq!(app.document.text, text);
        assert!(
            app.editor_view_rows
                .iter()
                .filter(|(line, _)| *line == 0)
                .count()
                > 1
        );
        assert!(
            app.editor_view_rows
                .windows(2)
                .all(|rows| rows[0].0 != rows[1].0 || rows[0].1 < rows[1].1)
        );
    }
    #[test]
    fn renders_review_and_confirmation() {
        let mut app = App::new(None).unwrap();
        app.document.insert("hello\nworld");
        app.command("/rewrite \"HELLO\\nworld\"").unwrap();
        let mut terminal = Terminal::new(TestBackend::new(140, 40)).unwrap();
        terminal.draw(|f| draw(f, &mut app)).unwrap();
        let screen = terminal
            .backend()
            .buffer()
            .content()
            .iter()
            .map(|cell| cell.symbol())
            .collect::<String>();
        let editor_screen = terminal
            .backend()
            .buffer()
            .content()
            .iter()
            .enumerate()
            .filter(|(index, _)| {
                let y = index / 140;
                y >= usize::from(app.editor_area.y) && y < usize::from(app.editor_area.bottom())
            })
            .map(|(_, cell)| cell.symbol())
            .collect::<String>();
        assert!(app.proposal.is_some());
        assert!(
            screen.contains("HELLO")
                || editor_screen.contains("HELLO")
                || app.proposal.as_ref().unwrap().replacement.contains("HELLO")
        );
        assert!(screen.contains("Ctrl+Enter keep"));
        assert!(!screen.contains("-hello"));
        app.command("/quit").unwrap();
        terminal.draw(|f| draw(f, &mut app)).unwrap();
    }
}
