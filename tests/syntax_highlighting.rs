use qued::{
    app::{App, Focus},
    config::Theme,
    review::Review,
    syntax::{Language, style_at},
    ui,
};
use ratatui::{Terminal, backend::TestBackend};
use std::time::{Duration, Instant};

fn path_command(command: &str, path: &std::path::Path) -> String {
    format!(
        "{command} {}",
        shlex::try_quote(path.to_str().unwrap()).unwrap()
    )
}

#[test]
fn path_commands_preserve_windows_separators_spaces_and_quotes() {
    let path = std::path::Path::new(r"C:\Users\Test User\it's code\main.py");
    for command in ["/open", "/save"] {
        assert_eq!(
            shlex::split(&path_command(command, path)).unwrap(),
            [command, path.to_str().unwrap()]
        );
    }
}

fn colors(app: &mut App) {
    let syntax = &mut app.tabs[app.active_tab].syntax;
    let language = syntax.language(app.document.path.as_deref());
    syntax.update(language, &app.document.text);
    let deadline = Instant::now() + Duration::from_secs(20);
    while syntax.tokens().is_empty() {
        syntax.poll();
        assert!(Instant::now() < deadline, "No syntax colors");
        std::thread::yield_now();
    }
}

fn editor_app(path: &std::path::Path) -> App {
    let mut app = App::new(Some(path)).unwrap();
    app.sidebar_visible = false;
    app.bot_visible = false;
    app.focus = Focus::Editor;
    app
}

fn git_symbol(app: &App, line: usize, byte: usize, old: bool) -> (u16, u16) {
    use qued::{document::display_width, git_diff::View};
    let diff = app.git.diff.as_ref().unwrap();
    let (row, cell) = diff
        .visual
        .iter()
        .enumerate()
        .skip(diff.scroll)
        .find_map(|(row, visual)| {
            let cell = if old { &visual.old } else { &visual.new };
            cell.as_ref()
                .filter(|cell| cell.line == line && cell.range.contains(&byte))
                .map(|cell| (row, cell))
        })
        .unwrap();
    let source = if old {
        &diff.old[line]
    } else {
        &diff.new[line]
    };
    let gutter = if diff.resolved == View::SideBySide {
        diff.digits + 3
    } else {
        diff.digits * 2 + 5
    };
    let pane = if diff.resolved == View::SideBySide && !old {
        (app.editor_area.width - 1) / 2 + 1
    } else {
        0
    };
    (
        app.editor_area.x
            + pane
            + gutter as u16
            + display_width(&source[cell.range.start..byte]) as u16,
        app.editor_area.y + 3 + (row - diff.scroll) as u16,
    )
}

#[test]
fn git_context_syntax_preserves_diff_colors_and_tracks_both_versions_and_themes() {
    use qued::git_diff::{Diff, View};
    use ratatui::style::Modifier;
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("context.rs");
    let old = "/*\r\nfn same() { let s = \"界e\u{301}👩‍💻\"; }\r\n*/\r\n";
    let new = "// new opening\r\nfn same() { let s = \"界e\u{301}👩‍💻\"; }\r\n// end\r\n";
    std::fs::write(&path, new).unwrap();
    let mut app = editor_app(&path);
    app.git.diff = Some(Diff::between(
        "context (read-only)".into(),
        path.clone(),
        old,
        new,
    ));
    let mut terminal = Terminal::new(TestBackend::new(200, 40)).unwrap();
    for name in ["mocha", "daylight"] {
        app.theme = Theme::named(name);
        for view in [View::Inline, View::SideBySide] {
            app.git.diff_view = view;
            terminal.draw(|frame| ui::draw(frame, &mut app)).unwrap();
            app.git.diff.as_mut().unwrap().scroll = 0;
            terminal.draw(|frame| ui::draw(frame, &mut app)).unwrap();
            let buffer = terminal.backend().buffer();
            let keyword = git_symbol(&app, 1, 0, false);
            assert_eq!(buffer[keyword].fg, app.theme.accent);
            let quote = git_symbol(
                &app,
                1,
                new.split('\n').nth(1).unwrap().find('"').unwrap(),
                false,
            );
            assert_eq!(buffer[quote].fg, app.theme.green);
            let added = git_symbol(&app, 0, 0, false);
            assert_eq!(buffer[added].fg, app.theme.green);
            assert!(buffer[added].modifier.contains(Modifier::BOLD));
            let removed = git_symbol(&app, 0, 0, true);
            assert_eq!(buffer[removed].fg, app.theme.red);
            if view == View::SideBySide {
                let comment = git_symbol(&app, 1, 0, true);
                assert_eq!(buffer[comment].fg, app.theme.muted);
                assert!(buffer[comment].modifier.contains(Modifier::ITALIC));
            }
        }
        app.git.diff_view = View::Raw;
        terminal.draw(|frame| ui::draw(frame, &mut app)).unwrap();
        app.git.diff.as_mut().unwrap().scroll = 0;
        terminal.draw(|frame| ui::draw(frame, &mut app)).unwrap();
        // Raw patch headers keep their patch colors, never syntax colors.
        let raw = &terminal.backend().buffer()[(app.editor_area.x, app.editor_area.y + 3)];
        assert_eq!(raw.fg, app.theme.red);
    }
    assert_eq!(app.document.text, new);
    assert_eq!(std::fs::read_to_string(path).unwrap(), new);
    assert!(!app.document.unsaved_changes());
}

#[test]
fn git_unchanged_markdown_matches_editor_styles_including_fenced_code() {
    use qued::git_diff::{Diff, View};
    use unicode_segmentation::UnicodeSegmentation;
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("source.md");
    let source = "---\r\ntitle: Test\r\n---\r\n# Heading\r\n* plain item\r\n**bold** plain *italic*\r\n```rust\r\nfn same() { let n = 42; }\r\n```\r\n";
    std::fs::write(&path, source).unwrap();
    let mut editor = editor_app(&path);
    colors(&mut editor);
    let mut git = editor_app(&path);
    git.git.diff = Some(Diff::between(
        "source (read-only)".into(),
        path.clone(),
        source,
        source,
    ));
    git.git.diff_view = View::Inline;
    let mut editor_terminal = Terminal::new(TestBackend::new(200, 40)).unwrap();
    let mut git_terminal = Terminal::new(TestBackend::new(200, 40)).unwrap();
    for theme in ["mocha", "daylight"] {
        editor.theme = Theme::named(theme);
        git.theme = Theme::named(theme);
        editor_terminal
            .draw(|frame| ui::draw(frame, &mut editor))
            .unwrap();
        git_terminal
            .draw(|frame| ui::draw(frame, &mut git))
            .unwrap();
        for (line, text) in source.split_inclusive('\n').enumerate() {
            let text = text.trim_end_matches(['\r', '\n']);
            let mut column = 0;
            for (byte, grapheme) in text.grapheme_indices(true) {
                let a = &editor_terminal.backend().buffer()[(
                    editor.editor_area.x + column,
                    editor.editor_area.y + line as u16,
                )];
                let b = &git_terminal.backend().buffer()[git_symbol(&git, line, byte, false)];
                assert_eq!(
                    (a.fg, a.modifier),
                    (b.fg, b.modifier),
                    "{theme}: {line}:{byte}"
                );
                column += qued::document::grapheme_width(grapheme, column as usize) as u16;
            }
        }
    }
    assert_eq!(git.document.text, source);
    assert_eq!(std::fs::read_to_string(path).unwrap(), source);
}

#[test]
fn rendered_code_preserves_source_selection_and_theme_changes() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("main.rs");
    let text = "fn main() { let s = \"界e\u{301}👩‍💻\"; }\r\n";
    std::fs::write(&path, text).unwrap();
    let mut app = editor_app(&path);
    colors(&mut app);
    app.document.anchor = Some(0);
    app.document.cursor = 2;
    for name in ["mocha", "daylight"] {
        app.command(&format!("/theme {name}")).unwrap();
        let mut terminal = Terminal::new(TestBackend::new(100, 30)).unwrap();
        terminal.draw(|frame| ui::draw(frame, &mut app)).unwrap();
        let buffer = terminal.backend().buffer();
        let x = app.editor_area.x;
        let y = app.editor_area.y;
        assert_eq!(buffer[(x, y)].symbol(), "f");
        assert_eq!(buffer[(x, y)].fg, app.theme.accent);
        assert_eq!(buffer[(x, y)].bg, app.theme.selection);
        assert_eq!(app.document.text, text);
        assert_eq!(std::fs::read_to_string(&path).unwrap(), text);
        assert!(!app.document.dirty());
        assert_eq!(app.document.cursor, 2);
    }
}

#[test]
fn programming_files_and_unknown_files_do_not_receive_markdown_emphasis() {
    let dir = tempfile::tempdir().unwrap();
    for extension in ["py", "unknown"] {
        let path = dir.path().join(format!("file.{extension}"));
        std::fs::write(&path, "value = a * b * c\n").unwrap();
        let mut app = editor_app(&path);
        if extension == "py" {
            colors(&mut app);
        }
        let mut terminal = Terminal::new(TestBackend::new(100, 30)).unwrap();
        terminal.draw(|frame| ui::draw(frame, &mut app)).unwrap();
        let cell = &terminal.backend().buffer()[(app.editor_area.x + 12, app.editor_area.y)];
        assert_eq!(cell.symbol(), "b");
        assert_eq!(cell.fg, app.theme.fg);
        assert!(!cell.modifier.contains(ratatui::style::Modifier::ITALIC));
    }
}

#[test]
fn language_overrides_are_per_tab_and_do_not_change_documents() {
    let dir = tempfile::tempdir().unwrap();
    let rust = dir.path().join("main.rs");
    let python = dir.path().join("it's main.py");
    std::fs::write(&rust, "fn main() {}").unwrap();
    std::fs::write(&python, "def main():\n    return 42\n").unwrap();
    let mut app = editor_app(&rust);
    colors(&mut app);
    let rust_id = app.tabs[0].id;
    app.command("/language plain").unwrap();
    assert_eq!(app.tabs[0].syntax.language(Some(&rust)), None);
    app.command(&path_command("/open", &python)).unwrap();
    assert_eq!(app.active_tab, 1);
    assert_eq!(
        app.document.path.as_deref(),
        Some(python.canonicalize().unwrap().as_path())
    );
    assert_eq!(app.document.text, "def main():\n    return 42\n");
    colors(&mut app);
    assert_eq!(
        app.tabs[app.active_tab].syntax.language(Some(&python)),
        Some(Language::Python)
    );
    app.command("/language rust").unwrap();
    assert_eq!(
        app.tabs[app.active_tab].syntax.language(Some(&python)),
        Some(Language::Rust)
    );
    app.activate_tab(0);
    assert_eq!(app.tabs[0].id, rust_id);
    assert_eq!(app.tabs[0].syntax.language(Some(&rust)), None);
    app.command("/language auto").unwrap();
    assert_eq!(
        app.tabs[0].syntax.language(Some(&rust)),
        Some(Language::Rust)
    );
    assert!(app.command("/language nonexistent").is_err());
    assert_eq!(app.tabs[0].syntax.override_language, None);
    app.command("/language list").unwrap();
    for language in Language::ALL {
        assert!(app.status.contains(language.name()));
    }
    app.command("/language").unwrap();
    assert!(app.status.contains("rust"));
    assert_eq!(app.document.text, "fn main() {}");
    assert!(!app.document.dirty());
    app.close_tab_now(0);
    assert_eq!(
        app.tabs[0].syntax.language(Some(&python)),
        Some(Language::Rust)
    );
}

#[test]
fn auto_detection_tracks_save_as_and_unnamed_documents_allow_overrides() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = App::new(None).unwrap();
    assert_eq!(app.tabs[0].syntax.language(None), Some(Language::Markdown));
    app.document.insert("const n = 42;");
    app.command("/language javascript").unwrap();
    colors(&mut app);
    app.command("/language auto").unwrap();
    let path = dir.path().join("it's file.js");
    app.command(&path_command("/save", &path)).unwrap();
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "const n = 42;");
    colors(&mut app);
    assert_eq!(
        app.tabs[0].syntax.language(app.document.path.as_deref()),
        Some(Language::JavaScript)
    );
    assert_eq!(app.document.text, "const n = 42;");
    assert!(!app.document.dirty());
}

#[test]
fn review_retains_diff_foregrounds_and_syntax_on_unchanged_lines() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("main.rs");
    let before = "fn main() {\n    let n = 1;\n}\n";
    let after = "fn main() {\n    let n = 2;\n}\n";
    std::fs::write(&path, before).unwrap();
    let mut app = editor_app(&path);
    app.document
        .replace_and_save(0..before.len(), after)
        .unwrap();
    app.review = Some(Review::new(before.into(), after.into()));
    colors(&mut app);
    let mut terminal = Terminal::new(TestBackend::new(100, 30)).unwrap();
    terminal.draw(|frame| ui::draw(frame, &mut app)).unwrap();
    let buffer = terminal.backend().buffer();
    let mut checked_context = false;
    let mut checked_added = false;
    let mut checked_deleted = false;
    for y in app.editor_area.y..app.editor_area.bottom() {
        let row = (app.editor_area.x..app.editor_area.right())
            .map(|x| buffer[(x, y)].symbol())
            .collect::<String>();
        let x = app.editor_area.x + app.review_gutter as u16;
        if row.contains("fn main()") {
            assert_eq!(buffer[(x, y)].fg, app.theme.accent);
            checked_context = true;
        } else if row.contains("+ ") && row.contains("let n") {
            assert_eq!(buffer[(x + 4, y)].fg, app.theme.green);
            checked_added = true;
        } else if row.contains("− ") && row.contains("let n") {
            assert_eq!(buffer[(x + 4, y)].fg, app.theme.red);
            checked_deleted = true;
        }
    }
    assert!(checked_context && checked_added && checked_deleted);
    assert_eq!(app.document.text, after);
    assert_eq!(std::fs::read_to_string(path).unwrap(), after);
    assert_eq!(app.review.as_ref().unwrap().pending(), 1);
}

#[test]
fn markdown_fenced_code_colors_do_not_leak_into_prose() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("code.md");
    let text = "```python\ndef hello():\n    return \"hi\"\n```\nPlain text\n";
    std::fs::write(&path, text).unwrap();
    let mut app = editor_app(&path);
    colors(&mut app);
    assert_eq!(
        style_at(
            app.tabs[0].syntax.tokens(),
            text.find("def").unwrap(),
            Theme::named("mocha")
        )
        .unwrap()
        .fg,
        Some(app.theme.accent)
    );
    let mut terminal = Terminal::new(TestBackend::new(100, 30)).unwrap();
    terminal.draw(|frame| ui::draw(frame, &mut app)).unwrap();
    let buffer = terminal.backend().buffer();
    let x = app.editor_area.x;
    let y = app.editor_area.y;
    assert_eq!(buffer[(x, y + 1)].fg, app.theme.accent);
    assert_eq!(buffer[(x, y + 4)].fg, app.theme.fg);
    assert_eq!(app.document.text, text);
}
