//! Optional, source-preserving syntax colors. Parsing runs on background workers;
//! no parser result can modify a document, history, or its disk baseline.
use crate::config::Theme;
use ratatui::style::{Modifier, Style};
use std::{
    ops::Range,
    path::Path,
    sync::{
        Arc, OnceLock,
        atomic::{AtomicUsize, Ordering},
        mpsc::{self, Receiver},
    },
};
use tree_sitter_highlight::{HighlightConfiguration, HighlightEvent, Highlighter};

/// Larger buffers remain fully editable but are not parsed for colors.
pub const MAX_HIGHLIGHT_BYTES: usize = 1024 * 1024;
const CAPTURES: &[&str] = &[
    "attribute",
    "boolean",
    "comment",
    "constant",
    "constructor",
    "function",
    "keyword",
    "number",
    "operator",
    "property",
    "punctuation",
    "string",
    "string.special.key",
    "tag",
    "type",
    "variable",
    "embedded",
    "markup",
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Language {
    Rust,
    C,
    Cpp,
    Go,
    Python,
    Java,
    CSharp,
    Ruby,
    Php,
    Swift,
    Kotlin,
    JavaScript,
    Jsx,
    TypeScript,
    Tsx,
    Html,
    Css,
    Bash,
    Lua,
    Sql,
    Json,
    Yaml,
    Toml,
    Xml,
    Markdown,
}

impl Language {
    pub const ALL: [Self; 25] = [
        Self::Rust,
        Self::C,
        Self::Cpp,
        Self::Go,
        Self::Python,
        Self::Java,
        Self::CSharp,
        Self::Ruby,
        Self::Php,
        Self::Swift,
        Self::Kotlin,
        Self::JavaScript,
        Self::Jsx,
        Self::TypeScript,
        Self::Tsx,
        Self::Html,
        Self::Css,
        Self::Bash,
        Self::Lua,
        Self::Sql,
        Self::Json,
        Self::Yaml,
        Self::Toml,
        Self::Xml,
        Self::Markdown,
    ];

    pub fn name(self) -> &'static str {
        [
            "rust",
            "c",
            "cpp",
            "go",
            "python",
            "java",
            "csharp",
            "ruby",
            "php",
            "swift",
            "kotlin",
            "javascript",
            "jsx",
            "typescript",
            "tsx",
            "html",
            "css",
            "bash",
            "lua",
            "sql",
            "json",
            "yaml",
            "toml",
            "xml",
            "markdown",
        ][self as usize]
    }

    /// Also accepts common fence labels and file extensions.
    pub fn from_name(name: &str) -> Option<Self> {
        Some(match name.to_ascii_lowercase().as_str() {
            "rust" | "rs" => Self::Rust,
            "c" | "h" => Self::C,
            "cpp" | "c++" | "cc" | "cxx" | "hpp" | "hh" | "hxx" => Self::Cpp,
            "go" => Self::Go,
            "python" | "py" | "pyw" => Self::Python,
            "java" => Self::Java,
            "csharp" | "c-sharp" | "c#" | "cs" => Self::CSharp,
            "ruby" | "rb" => Self::Ruby,
            "php" => Self::Php,
            "swift" => Self::Swift,
            "kotlin" | "kt" | "kts" => Self::Kotlin,
            "javascript" | "js" | "mjs" | "cjs" => Self::JavaScript,
            "jsx" => Self::Jsx,
            "typescript" | "ts" | "mts" | "cts" => Self::TypeScript,
            "tsx" => Self::Tsx,
            "html" | "htm" => Self::Html,
            "css" => Self::Css,
            "bash" | "sh" | "shell" | "zsh" => Self::Bash,
            "lua" => Self::Lua,
            "sql" => Self::Sql,
            "json" => Self::Json,
            "yaml" | "yml" => Self::Yaml,
            "toml" => Self::Toml,
            "xml" | "svg" => Self::Xml,
            "markdown" | "md" | "mdown" | "mkd" => Self::Markdown,
            _ => return None,
        })
    }

    pub fn detect(path: Option<&Path>) -> Option<Self> {
        let path = path?;
        match path.file_name()?.to_str()? {
            "Gemfile" | "Rakefile" => Some(Self::Ruby),
            ".bashrc" | ".bash_profile" | ".zshrc" => Some(Self::Bash),
            _ => Self::from_name(path.extension()?.to_str()?),
        }
    }

    fn configuration(self) -> Result<&'static HighlightConfiguration, &'static str> {
        static CONFIGS: [OnceLock<Result<HighlightConfiguration, &'static str>>; 25] =
            [const { OnceLock::new() }; 25];
        CONFIGS[self as usize]
            .get_or_init(|| self.build_configuration())
            .as_ref()
            .map_err(|e| *e)
    }

    fn build_configuration(self) -> Result<HighlightConfiguration, &'static str> {
        let mut combined = String::new();
        macro_rules! grammar {
            ($module:ident, $query:ident) => {
                ($module::LANGUAGE.into(), $module::$query)
            };
        }
        let (language, query) = match self {
            Self::Rust => grammar!(tree_sitter_rust, HIGHLIGHTS_QUERY),
            Self::C => grammar!(tree_sitter_c, HIGHLIGHT_QUERY),
            Self::Cpp => {
                combined.push_str(tree_sitter_c::HIGHLIGHT_QUERY);
                combined.push_str(tree_sitter_cpp::HIGHLIGHT_QUERY);
                (tree_sitter_cpp::LANGUAGE.into(), combined.as_str())
            }
            Self::Go => grammar!(tree_sitter_go, HIGHLIGHTS_QUERY),
            Self::Python => grammar!(tree_sitter_python, HIGHLIGHTS_QUERY),
            Self::Java => grammar!(tree_sitter_java, HIGHLIGHTS_QUERY),
            Self::CSharp => grammar!(tree_sitter_c_sharp, HIGHLIGHTS_QUERY),
            Self::Ruby => grammar!(tree_sitter_ruby, HIGHLIGHTS_QUERY),
            Self::Php => (
                tree_sitter_php::LANGUAGE_PHP.into(),
                tree_sitter_php::HIGHLIGHTS_QUERY,
            ),
            Self::Swift => grammar!(tree_sitter_swift, HIGHLIGHTS_QUERY),
            Self::Kotlin => (
                tree_sitter_kotlin_ng::LANGUAGE.into(),
                include_str!("../assets/syntax/kotlin.scm"),
            ),
            Self::JavaScript | Self::Jsx | Self::TypeScript | Self::Tsx => {
                combined.push_str(tree_sitter_javascript::HIGHLIGHT_QUERY);
                if matches!(self, Self::Jsx | Self::Tsx) {
                    combined.push_str(tree_sitter_javascript::JSX_HIGHLIGHT_QUERY);
                }
                if matches!(self, Self::TypeScript | Self::Tsx) {
                    combined.push_str(tree_sitter_typescript::HIGHLIGHTS_QUERY);
                }
                let language = match self {
                    Self::TypeScript => tree_sitter_typescript::LANGUAGE_TYPESCRIPT,
                    Self::Tsx => tree_sitter_typescript::LANGUAGE_TSX,
                    _ => tree_sitter_javascript::LANGUAGE,
                };
                (language.into(), combined.as_str())
            }
            Self::Html => grammar!(tree_sitter_html, HIGHLIGHTS_QUERY),
            Self::Css => grammar!(tree_sitter_css, HIGHLIGHTS_QUERY),
            Self::Bash => grammar!(tree_sitter_bash, HIGHLIGHT_QUERY),
            Self::Lua => grammar!(tree_sitter_lua, HIGHLIGHTS_QUERY),
            Self::Sql => grammar!(tree_sitter_sequel, HIGHLIGHTS_QUERY),
            Self::Json => {
                combined.push_str(tree_sitter_json::HIGHLIGHTS_QUERY);
                // The upstream generic string pattern comes after its key pattern.
                // Give property keys final precedence over the generic string color.
                combined.push_str("\n(pair key: (string) @string.special.key)\n");
                (tree_sitter_json::LANGUAGE.into(), combined.as_str())
            }
            Self::Yaml => grammar!(tree_sitter_yaml, HIGHLIGHTS_QUERY),
            Self::Toml => grammar!(tree_sitter_toml_ng, HIGHLIGHTS_QUERY),
            Self::Xml => (
                tree_sitter_xml::LANGUAGE_XML.into(),
                tree_sitter_xml::XML_HIGHLIGHT_QUERY,
            ),
            Self::Markdown => grammar!(tree_sitter_md, HIGHLIGHT_QUERY_BLOCK),
        };
        let mut config = HighlightConfiguration::new(language, self.name(), query, "", "")
            .map_err(|_| "Invalid bundled syntax query")?;
        config.configure(CAPTURES);
        Ok(config)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Token {
    pub range: Range<usize>,
    capture: usize,
}

pub fn style_at(tokens: &[Token], byte: usize, theme: Theme) -> Option<Style> {
    let index = tokens.partition_point(|token| token.range.end <= byte);
    let token = tokens
        .get(index)
        .filter(|token| token.range.contains(&byte))?;
    let name = CAPTURES[token.capture];
    Some(match name {
        "comment" => Style::default()
            .fg(theme.muted)
            .add_modifier(Modifier::ITALIC),
        "string" => Style::default().fg(theme.green),
        "keyword" | "tag" | "operator" => Style::default().fg(theme.accent),
        "number" | "boolean" | "constant" | "type" | "attribute" => {
            Style::default().fg(theme.yellow)
        }
        "function" | "constructor" | "property" | "string.special.key" => {
            Style::default().fg(theme.accent)
        }
        _ => Style::default().fg(theme.fg),
    })
}

/// The editor's basic visible-source Markdown presentation, cached for immutable
/// Git snapshots. Code-fence Tree-sitter tokens override these base styles.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum MarkdownKind {
    Heading,
    Frontmatter,
    Code,
    Bold,
    Italic,
    BoldItalic,
}

#[derive(Clone, Debug)]
pub(crate) struct MarkdownToken {
    range: Range<usize>,
    kind: MarkdownKind,
}

pub(crate) fn markdown_style_at(
    tokens: &[MarkdownToken],
    byte: usize,
    theme: Theme,
) -> Option<Style> {
    let token = tokens.get(tokens.partition_point(|token| token.range.end <= byte))?;
    if !token.range.contains(&byte) {
        return None;
    }
    Some(match token.kind {
        MarkdownKind::Heading | MarkdownKind::Bold => Style::default()
            .fg(theme.accent)
            .add_modifier(Modifier::BOLD),
        MarkdownKind::Frontmatter => Style::default().fg(theme.yellow),
        MarkdownKind::Code => Style::default().fg(theme.green),
        MarkdownKind::Italic => Style::default()
            .fg(theme.yellow)
            .add_modifier(Modifier::ITALIC),
        MarkdownKind::BoldItalic => Style::default()
            .fg(theme.yellow)
            .add_modifier(Modifier::BOLD | Modifier::ITALIC),
    })
}

pub(crate) fn markdown_source_tokens(source: &str) -> Vec<MarkdownToken> {
    use unicode_segmentation::UnicodeSegmentation;
    if source.len() > MAX_HIGHLIGHT_BYTES {
        return Vec::new();
    }
    let mut tokens: Vec<MarkdownToken> = Vec::new();
    let mut offset = 0;
    let mut frontmatter = false;
    let mut fence = false;
    for (index, raw) in source.split('\n').enumerate() {
        let text = raw.trim_end_matches('\r');
        if text == "---" && (index == 0 || frontmatter) {
            frontmatter = !frontmatter;
        }
        if text.trim_start().starts_with("```") || text.trim_start().starts_with("~~~") {
            fence = !fence;
        }
        let heading = text.starts_with('#') && text.trim_start_matches('#').starts_with(' ');
        let list_marker = text.len() - text.trim_start_matches([' ', '\t']).len();
        let graphemes = text.grapheme_indices(true).collect::<Vec<_>>();
        let mut bold = false;
        let mut italic = false;
        let mut inline_code = false;
        let mut previous_star = false;
        for (index, (byte, grapheme)) in graphemes.iter().enumerate() {
            if *grapheme == "`" {
                inline_code = !inline_code;
            }
            let is_list_marker = *grapheme == "*"
                && *byte == list_marker
                && graphemes
                    .get(index + 1)
                    .is_none_or(|(_, next)| matches!(*next, " " | "\t"));
            let bold_marker =
                matches!(*grapheme, "*" | "_") && !is_list_marker && (bold || previous_star);
            if matches!(*grapheme, "*" | "_") && !is_list_marker {
                if !previous_star
                    && graphemes
                        .get(index + 1)
                        .is_some_and(|(_, next)| next == grapheme)
                {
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
            let kind = if heading {
                Some(MarkdownKind::Heading)
            } else if frontmatter || text == "---" {
                Some(MarkdownKind::Frontmatter)
            } else if fence || inline_code {
                Some(MarkdownKind::Code)
            } else if italic && (bold || bold_marker) {
                Some(MarkdownKind::BoldItalic)
            } else if bold || bold_marker {
                Some(MarkdownKind::Bold)
            } else if italic {
                Some(MarkdownKind::Italic)
            } else {
                None
            };
            if let Some(kind) = kind {
                let range = offset + byte..offset + byte + grapheme.len();
                if let Some(last) = tokens.last_mut()
                    && last.kind == kind
                    && last.range.end == range.start
                {
                    last.range.end = range.end;
                } else {
                    tokens.push(MarkdownToken { range, kind });
                }
            }
        }
        offset += raw.len() + 1;
    }
    tokens
}

pub fn highlight(
    language: Language,
    text: &str,
    cancel: &AtomicUsize,
) -> Result<Vec<Token>, &'static str> {
    if cancel.load(Ordering::Relaxed) != 0 {
        return Err("Syntax highlighting cancelled");
    }
    if text.len() > MAX_HIGHLIGHT_BYTES {
        return Ok(vec![]);
    }
    if language == Language::Markdown {
        return markdown_code(text, cancel);
    }
    let config = language.configuration()?;
    let mut highlighter = Highlighter::new();
    let events = highlighter
        .highlight(config, text.as_bytes(), Some(cancel), |_| None)
        .map_err(|_| "Syntax highlighting cancelled")?;
    let mut stack = vec![];
    let mut tokens: Vec<Token> = vec![];
    for event in events {
        match event.map_err(|_| "Syntax highlighting cancelled")? {
            HighlightEvent::HighlightStart(capture) => stack.push(capture.0),
            HighlightEvent::HighlightEnd => {
                stack.pop();
            }
            HighlightEvent::Source { start, end } => {
                if let Some(&capture) = stack.last()
                    && start < end
                    && text.is_char_boundary(start)
                    && text.is_char_boundary(end)
                {
                    if let Some(last) = tokens.last_mut()
                        && last.capture == capture
                        && last.range.end == start
                    {
                        last.range.end = end;
                    } else {
                        tokens.push(Token {
                            range: start..end,
                            capture,
                        });
                    }
                }
            }
        }
    }
    Ok(tokens)
}

/// Keep the existing visible Markdown styles; overlay only labeled code contents.
/// Offset ranges refer to original source, including CRLF and Unicode.
fn markdown_code(text: &str, cancel: &AtomicUsize) -> Result<Vec<Token>, &'static str> {
    use pulldown_cmark::{CodeBlockKind, Event, Parser, Tag, TagEnd};
    let mut language = None;
    let mut content: Option<Range<usize>> = None;
    let mut tokens = vec![];
    for (event, range) in Parser::new(text).into_offset_iter() {
        if cancel.load(Ordering::Relaxed) != 0 {
            return Err("Syntax highlighting cancelled");
        }
        match event {
            Event::Start(Tag::CodeBlock(CodeBlockKind::Fenced(info))) => {
                language = info
                    .split_whitespace()
                    .next()
                    .and_then(Language::from_name)
                    .filter(|language| *language != Language::Markdown);
                content = None;
            }
            Event::Text(_) if language.is_some() => {
                if let Some(content) = &mut content {
                    content.end = range.end;
                } else {
                    content = Some(range);
                }
            }
            Event::End(TagEnd::CodeBlock) => {
                if let (Some(language), Some(range)) = (language.take(), content.take()) {
                    for mut token in highlight(language, &text[range.clone()], cancel)? {
                        token.range.start += range.start;
                        token.range.end += range.start;
                        tokens.push(token);
                    }
                }
            }
            _ => {}
        }
    }
    Ok(tokens)
}

struct Job {
    cancel: Arc<AtomicUsize>,
    receiver: Receiver<Vec<Token>>,
}

impl Drop for Job {
    fn drop(&mut self) {
        self.cancel.store(1, Ordering::Relaxed);
    }
}

/// Owned by a stable tab, never persisted. Results only describe the exact source
/// snapshot and language requested; stale results are discarded on every change.
#[derive(Default)]
pub struct Cache {
    pub override_language: Option<Option<Language>>,
    language: Option<Language>,
    source: String,
    tokens: Vec<Token>,
    job: Option<Job>,
}

impl Cache {
    pub fn language(&self, path: Option<&Path>) -> Option<Language> {
        self.override_language.unwrap_or_else(|| {
            Language::detect(path).or_else(|| path.is_none().then_some(Language::Markdown))
        })
    }

    pub fn update(&mut self, language: Option<Language>, source: &str) {
        if self.language == language && self.source == source {
            return;
        }
        if let Some(job) = &self.job {
            job.cancel.store(1, Ordering::Relaxed);
        }
        self.tokens.clear();
        self.language = language;
        self.source = source.to_owned();
        self.start();
    }

    fn start(&mut self) {
        if self.job.is_some() {
            return;
        }
        let Some(language) = self
            .language
            .filter(|_| self.source.len() <= MAX_HIGHLIGHT_BYTES)
        else {
            return;
        };
        let text = self.source.clone();
        let cancel = Arc::new(AtomicUsize::new(0));
        let worker_cancel = cancel.clone();
        let (sender, receiver) = mpsc::sync_channel(1);
        // Cancellation bounds superseded work without blocking the UI.
        if std::thread::Builder::new()
            .name("qued-syntax".into())
            .spawn(move || {
                let tokens = highlight(language, &text, &worker_cancel).unwrap_or_default();
                let _ = sender.send(tokens);
            })
            .is_ok()
        {
            self.job = Some(Job { cancel, receiver });
        }
    }

    pub fn poll(&mut self) -> bool {
        let Some(job) = &self.job else {
            return false;
        };
        match job.receiver.try_recv() {
            Ok(tokens) => {
                let cancelled = job.cancel.load(Ordering::Relaxed) != 0;
                self.job = None;
                if cancelled {
                    self.start();
                } else {
                    self.tokens = tokens;
                }
                true
            }
            Err(mpsc::TryRecvError::Disconnected) => {
                self.job = None;
                false
            }
            Err(mpsc::TryRecvError::Empty) => false,
        }
    }

    pub fn tokens(&self) -> &[Token] {
        &self.tokens
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::document::Document;

    const SAMPLES: [&str; 25] = [
        "fn main() { let n = 42; }",
        "int main() { return 42; }",
        "class Foo { public: int n = 42; };",
        "package main\nfunc main() { println(42) }",
        "def hello():\n    return \"hello\"\n",
        "class Foo { int n = 42; }",
        "class Foo { string name = \"hi\"; }",
        "def hello\n  \"hi\"\nend",
        "<?php echo \"hi\";",
        "let name = \"hello\"",
        "fun main() { val n = 42 }",
        "const n = \"hi\";",
        "const el = <div>Hello</div>;",
        "const n: number = 42;",
        "const el: JSX.Element = <div>Hello</div>;",
        "<div class=\"hello\">Hi</div>",
        "body { color: red; }",
        "echo \"hello\"",
        "local n = \"hello\"",
        "SELECT name FROM users WHERE id = 42;",
        "{\"name\": \"hello\"}",
        "name: hello\n",
        "name = \"hello\"\n",
        "<root attr=\"hello\"/>",
        "```rust\nfn main() {}\n```\n",
    ];

    #[test]
    fn every_bundled_grammar_and_query_highlights_real_source() {
        for (language, sample) in Language::ALL.into_iter().zip(SAMPLES) {
            assert!(
                language.configuration().is_ok(),
                "{language:?} query failed"
            );
            let tokens = highlight(language, sample, &AtomicUsize::new(0)).unwrap();
            assert!(!tokens.is_empty(), "{language:?} produced no colors");
            for token in &tokens {
                assert!(sample.is_char_boundary(token.range.start));
                assert!(sample.is_char_boundary(token.range.end));
                assert!(token.range.end <= sample.len());
            }
            assert!(
                tokens
                    .windows(2)
                    .all(|pair| pair[0].range.end <= pair[1].range.start)
            );
        }
    }

    #[test]
    fn detection_and_fence_aliases_cover_all_languages() {
        let extensions = [
            "rs", "c", "hpp", "go", "py", "java", "cs", "rb", "php", "swift", "kt", "js", "jsx",
            "ts", "tsx", "html", "css", "sh", "lua", "sql", "json", "yml", "toml", "xml", "md",
        ];
        for (language, extension) in Language::ALL.into_iter().zip(extensions) {
            assert_eq!(
                Language::detect(Some(Path::new(&format!("file.{extension}")))),
                Some(language)
            );
            assert_eq!(Language::from_name(language.name()), Some(language));
        }
        assert_eq!(
            Language::detect(Some(Path::new("file.RS"))),
            Some(Language::Rust)
        );
        assert_eq!(
            Language::detect(Some(Path::new("Gemfile"))),
            Some(Language::Ruby)
        );
        assert_eq!(Language::detect(Some(Path::new("file.unknown"))), None);
        assert_eq!(Language::from_name("c++"), Some(Language::Cpp));
        assert_eq!(Language::from_name("c#"), Some(Language::CSharp));
    }

    #[test]
    fn incomplete_unicode_and_crlf_source_remains_unchanged() {
        let text = "/* 界👩‍💻\r\n still comment */\r\nfn main() { let s = \"e\u{301}\";\r\n";
        let copy = text.to_owned();
        let tokens = highlight(Language::Rust, text, &AtomicUsize::new(0)).unwrap();
        assert_eq!(text, copy);
        assert!(
            tokens
                .iter()
                .any(|token| CAPTURES[token.capture] == "comment"
                    && token.range.contains(&text.find("still comment").unwrap()))
        );
        assert!(
            tokens
                .iter()
                .any(|token| CAPTURES[token.capture] == "string")
        );
    }

    #[test]
    fn fenced_code_uses_exact_offsets_and_does_not_leak() {
        let text = "# Title 界\r\n\r\n```rs\r\nfn main() { let n = 42; }\r\n```\r\nPlain\r\n~~~unknown\r\nfn nope() {}\r\n~~~\r\n";
        let tokens = highlight(Language::Markdown, text, &AtomicUsize::new(0)).unwrap();
        let start = text.find("fn main").unwrap();
        let end = text[start..]
            .find("\r\n```")
            .map_or(text.len(), |offset| start + offset);
        assert!(!tokens.is_empty());
        assert!(
            tokens
                .iter()
                .all(|token| token.range.start >= start && token.range.end <= end + 2)
        );
        assert!(style_at(&tokens, text.find("Plain").unwrap(), Theme::named("mocha")).is_none());
    }

    fn wait(cache: &mut Cache) {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
        while cache.job.is_some() {
            cache.poll();
            assert!(
                std::time::Instant::now() < deadline,
                "highlight worker timed out"
            );
            std::thread::yield_now();
        }
    }

    #[test]
    fn cache_discards_stale_work_and_tracks_edit_undo_redo_and_agent_save() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("main.rs");
        std::fs::write(&path, "fn main() {}").unwrap();
        let mut document = Document::open(&path).unwrap();
        let mut cache = Cache::default();
        cache.update(Some(Language::Rust), &document.text);
        document.insert("// 界\n");
        cache.update(Some(Language::Rust), &document.text);
        assert!(cache.tokens().is_empty());
        wait(&mut cache);
        assert_eq!(
            cache.tokens(),
            highlight(Language::Rust, &document.text, &AtomicUsize::new(0)).unwrap()
        );
        document.undo();
        cache.update(Some(Language::Rust), &document.text);
        wait(&mut cache);
        assert_eq!(cache.source, "fn main() {}");
        document.redo();
        cache.update(Some(Language::Rust), &document.text);
        wait(&mut cache);
        assert!(
            cache
                .tokens()
                .iter()
                .any(|token| CAPTURES[token.capture] == "comment")
        );
        document
            .replace_and_save(0..document.text.len(), "fn changed() { let s = \"hi\"; }")
            .unwrap();
        cache.update(Some(Language::Rust), &document.text);
        wait(&mut cache);
        assert!(
            cache
                .tokens()
                .iter()
                .any(|token| CAPTURES[token.capture] == "string")
        );
        assert_eq!(std::fs::read_to_string(path).unwrap(), document.text);
        assert!(!document.dirty());
        // Changing the language/source clears all colors even with work in flight.
        cache.update(Some(Language::Python), "return 42");
        cache.update(None, "plain");
        wait(&mut cache);
        assert!(cache.tokens().is_empty());
    }

    #[test]
    fn cache_reuses_exact_snapshot_and_falls_back_for_large_or_plain_buffers() {
        let mut cache = Cache::default();
        cache.update(Some(Language::Rust), "fn main() {}");
        wait(&mut cache);
        let tokens = cache.tokens.clone();
        cache.update(Some(Language::Rust), "fn main() {}");
        assert!(cache.job.is_none());
        assert_eq!(cache.tokens, tokens);
        cache.update(Some(Language::Rust), &"x".repeat(MAX_HIGHLIGHT_BYTES + 1));
        assert!(cache.job.is_none());
        assert!(cache.tokens.is_empty());
        cache.override_language = Some(None);
        assert_eq!(cache.language(Some(Path::new("file.rs"))), None);
    }

    #[test]
    fn cancellation_produces_no_partial_tokens() {
        assert!(highlight(Language::Rust, "fn main() {}", &AtomicUsize::new(1)).is_err());
        assert!(
            highlight(
                Language::Markdown,
                "```rs\nfn main() {}\n```",
                &AtomicUsize::new(1)
            )
            .is_err()
        );
    }

    #[test]
    fn json_property_names_and_string_values_have_distinct_colors() {
        let text = r#"{"name": "name", "nested": {"界": "界"}, "items": ["name"]}"#;
        let tokens = highlight(Language::Json, text, &AtomicUsize::new(0)).unwrap();
        for theme in [Theme::named("mocha"), Theme::named("daylight")] {
            for (fragment, color) in [
                (r#""name":"#, theme.accent),
                (r#""nested":"#, theme.accent),
                (r#""界":"#, theme.accent),
                (r#""items":"#, theme.accent),
                (r#": "name""#, theme.green),
                (r#": "界""#, theme.green),
                (r#"["name"]"#, theme.green),
            ] {
                let start = text.find(fragment).unwrap();
                let quote = start + fragment.find('"').unwrap();
                assert_eq!(style_at(&tokens, quote, theme).unwrap().fg, Some(color));
                assert_eq!(style_at(&tokens, quote + 1, theme).unwrap().fg, Some(color));
            }
            assert_ne!(theme.accent, theme.green);
        }
    }
}
