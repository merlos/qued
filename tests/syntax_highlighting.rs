use qued::{
    app::{App, Focus},
    config::Theme,
    review::Review,
    syntax::{Language, style_at},
    ui,
};
use ratatui::{Terminal, backend::TestBackend};
use std::time::{Duration, Instant};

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
    let python = dir.path().join("main.py");
    std::fs::write(&rust, "fn main() {}").unwrap();
    std::fs::write(&python, "def main():\n    return 42\n").unwrap();
    let mut app = editor_app(&rust);
    colors(&mut app);
    let rust_id = app.tabs[0].id;
    app.command("/language plain").unwrap();
    assert_eq!(app.tabs[0].syntax.language(Some(&rust)), None);
    app.command(&format!("/open {}", python.display())).unwrap();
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
    let path = dir.path().join("file.js");
    app.command(&format!("/save {}", path.display())).unwrap();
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
