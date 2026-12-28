pub use crate::explorer::Explorer;
use crate::{
    config::{AgentMode, Bindings, Config, Credential, Provider, Theme, config_dir},
    document::{Document, absolute, display_width, grapheme_width, next, previous},
};
use anyhow::{Context, Result, bail};
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers, MouseButton, MouseEvent, MouseEventKind};
use ratatui::layout::Rect;
use serde::Deserialize;
use std::{
    fs,
    ops::Range,
    path::{Path, PathBuf},
};
use unicode_segmentation::UnicodeSegmentation;

pub const COMMANDS: &[(&str, &str)] = &[
    ("/new", "New chat session"),
    ("/models", "List/select model: /models [provider::model]"),
    ("/connect", "Connect or manage an AI provider"),
    ("/quit", "Exit safely"),
    ("/exit", "Exit safely"),
    ("/compact", "Compact live conversation history"),
    ("/cancel", "Cancel running agent"),
    (
        "/permissions",
        "Inspect grants; /permissions clear revokes all",
    ),
    ("/sessions", "List saved sessions; /sessions delete <id>"),
    ("/resume", "Resume saved session: /resume <id>"),
    ("/recover", "Select/restore recovery; /recover delete <id>"),
    ("/cd", "Change workspace: /cd <path>"),
    ("/ls", "List files: /ls [path]"),
    ("/files", "Open file explorer"),
    (
        "/git",
        "Show source control: /git [refresh|fetch|pull|push|sync|branches|commit]",
    ),
    ("/bot", "Toggle bot pane: /bot [show|hide|toggle]"),
    ("/save", "Save: /save [path]"),
    ("/open", "Open/create: /open <path>"),
    (
        "/tab",
        "Switch tab: /tab next|prev|last|back|new|close [number]|<number> (Ctrl+Tab/Ctrl+Shift+Tab)",
    ),
    ("/keys", "Current keybindings"),
    ("/theme", "Choose mocha or daylight"),
    (
        "/language",
        "Syntax language: /language [auto|plain|list|name]",
    ),
    ("/agents", "Select agent: /agents [name]"),
    ("/mode", "Set agent mode: /mode chat|agent"),
    (
        "/changes",
        "Review changes: next|prev|keep|undo|keep-all|undo-all|expand|collapse (reject aliases undo)",
    ),
    ("/attach", "Attach selection, document, or clear"),
    ("/demo", "Mock uppercase edit proposal"),
    ("/rewrite", "Mock proposal: /rewrite <replacement text>"),
    ("/find", "Find text: /find <text>"),
    ("/replace", "Replace all: /replace <old> <new>"),
    ("/version", "Display Qued version"),
    ("/help", "Available commands"),
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Focus {
    Editor,
    Chat,
    Files,
}
#[derive(Clone, Copy)]
pub enum Level {
    Info,
    Success,
    Warning,
    Error,
}
#[derive(Clone, serde::Serialize, serde::Deserialize)]
pub struct Message {
    pub role: String,
    pub text: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agent: Option<String>,
    /// Model selected when this response started; never infer it on restoration.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub usage: Option<crate::backend::RequestUsage>,
}
#[derive(Clone)]
pub struct Attachment {
    pub revision: u64,
    pub range: std::ops::Range<usize>,
    pub text: String,
    pub label: String,
}
#[derive(Clone)]
pub struct Proposal {
    pub mock: bool,
    pub revision: u64,
    pub range: std::ops::Range<usize>,
    pub original: String,
    pub replacement: String,
    pub hunks: Vec<ProposalHunk>,
    pub active_hunk: usize,
}
#[derive(Clone)]
pub struct ProposalHunk {
    /// Byte range relative to `Proposal::original`.
    pub range: Range<usize>,
    pub original: String,
    pub replacement: String,
    pub included: bool,
    pub resolved: bool,
}
#[derive(Clone)]
pub enum Pending {
    Quit,
    Open(PathBuf),
    Recover(String),
    CloseTab(usize),
    Overwrite {
        path: PathBuf,
        return_to_save_prompt: bool,
    },
}

pub(crate) fn tab_title_for_mouse(tab: &Tab) -> String {
    let path = tab
        .diff_key
        .as_ref()
        .map(|(path, _)| path)
        .or(tab.document.path.as_ref());
    let name = path
        .as_ref()
        .and_then(|path| path.file_name())
        .and_then(|name| name.to_str())
        .unwrap_or("Untitled")
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect::<String>();
    let marker = if tab.document.dirty() {
        " ●"
    } else if tab.review.is_some() {
        " ◇"
    } else {
        ""
    };
    let kind = if tab.diff_key.is_some() {
        " (diff)"
    } else {
        ""
    };
    let suffix = format!("{kind}{marker} ○ × ");
    let limit = 32 - display_width(&suffix) - 1;
    let mut shortened = String::new();
    for grapheme in name.graphemes(true) {
        if display_width(&shortened) + display_width(grapheme) > limit {
            break;
        }
        shortened.push_str(grapheme);
    }
    format!(" {shortened}{suffix}")
}

pub struct Tab {
    /// The active diff lives in Git state; inactive tabs own their snapshot here.
    pub diff: Option<crate::git_diff::Diff>,
    pub diff_key: Option<(PathBuf, bool)>,
    pub syntax: crate::syntax::Cache,
    pub id: uuid::Uuid,
    pub bot_outcome: crate::live::BotOutcome,
    pub document: Document,
    pub proposal: Option<Proposal>,
    pub review: Option<crate::review::Review>,
    pub attachment: Option<Attachment>,
    pub editor_scroll: usize,
    pub editor_horizontal: usize,
    pub follow_editor: bool,
}

impl Tab {
    fn new(document: Document) -> Self {
        Self {
            diff: None,
            diff_key: None,
            syntax: crate::syntax::Cache::default(),
            id: uuid::Uuid::new_v4(),
            bot_outcome: crate::live::BotOutcome::Idle,
            document,
            proposal: None,
            review: None,
            attachment: None,
            editor_scroll: 0,
            editor_horizontal: 0,
            follow_editor: true,
        }
    }
}
#[derive(Clone)]
pub struct Agent {
    pub name: String,
    pub description: String,
    pub instructions: String,
}

const DEFAULT_AGENT_SOURCES: &[(&str, &str)] =
    include!(concat!(env!("OUT_DIR"), "/default_agents.rs"));

impl Agent {
    fn defaults() -> Result<Vec<Self>> {
        Self::parse_defaults(DEFAULT_AGENT_SOURCES)
    }

    fn parse_markdown(source: &str) -> Result<Self> {
        #[derive(Deserialize)]
        struct Metadata {
            name: String,
            #[serde(default)]
            description: String,
        }
        let content = source.replace("\r\n", "\n");
        let rest = content
            .strip_prefix("---\n")
            .context("Missing YAML frontmatter")?;
        let (header, body) = rest
            .split_once("\n---\n")
            .context("Missing frontmatter closing marker")?;
        let metadata: Metadata = serde_yaml_ng::from_str(header)?;
        Ok(Self {
            name: metadata.name,
            description: metadata.description,
            instructions: body.trim().into(),
        })
    }

    fn parse_defaults(sources: &[(&str, &str)]) -> Result<Vec<Self>> {
        if sources.is_empty() {
            bail!("At least one default agent is required");
        }
        let mut agents: Vec<Self> = Vec::new();
        for &(filename, source) in sources {
            let agent = Self::parse_markdown(source)
                .with_context(|| format!("Invalid embedded assets/agents/{filename}"))?;
            if agent.name.trim().is_empty()
                || agent.name.len() > 200
                || agent.name.chars().any(char::is_control)
                || agent.instructions.trim().is_empty()
            {
                bail!("Default agents require a valid name and nonempty instructions");
            }
            if agents
                .iter()
                .any(|other| other.name.eq_ignore_ascii_case(&agent.name))
            {
                bail!("Default agent names must be unique");
            }
            agents.push(agent);
        }
        Ok(agents)
    }
}

pub struct SavePrompt {
    pub input: String,
    pub cursor: usize,
    pub error: Option<String>,
}

#[derive(Clone, Copy)]
pub(crate) struct ChatRow {
    pub message: usize,
    pub row: ComposerRow,
    pub left: usize,
}

pub struct MessageSelection {
    pub message: usize,
    pub anchor: usize,
    pub cursor: usize,
}

#[derive(Clone, Copy)]
enum ChatDrag {
    Composer,
    Message(usize),
}

pub struct App {
    pub live: crate::live::Live,
    pub document: Document,
    pub tabs: Vec<Tab>,
    pub active_tab: usize,
    pub previous_tab: Option<usize>,
    pub tab_scroll: usize,
    pub tab_area: Rect,
    pub config: Config,
    pub bindings: Bindings,
    pub theme: Theme,
    pub focus: Focus,
    pub workspace: PathBuf,
    pub messages: Vec<Message>,
    pub composer: String,
    pub composer_cursor: usize,
    pub composer_anchor: Option<usize>,
    pub message_selection: Option<MessageSelection>,
    pub(crate) chat_view_rows: Vec<Option<ChatRow>>,
    pub(crate) chat_history_area: Rect,
    pub(crate) composer_view_rows: Vec<ComposerRow>,
    chat_drag: Option<ChatDrag>,
    prompt_history: Vec<String>,
    prompt_history_index: Option<usize>,
    prompt_history_draft: String,
    pub completion: usize,
    pub chat_scroll: usize,
    pub follow_chat: bool,
    pub agents: Vec<Agent>,
    pub agent: usize,
    pub attachment: Option<Attachment>,
    pub proposal: Option<Proposal>,
    pub review: Option<crate::review::Review>,
    /// Review rows map only live document lines; removed lines and headers have no cursor.
    pub review_view_rows: Vec<Option<(usize, usize)>>,
    /// Pending change owning each visible review row, including removed lines.
    pub review_row_hunks: Vec<Option<usize>>,
    /// Visible, clipped Keep/Undo labels: rectangle, change index, Keep flag.
    pub review_buttons: Vec<(Rect, usize, bool)>,
    pub review_gutter: usize,
    pub explorer: Option<Explorer>,
    pub file_clipboard: Option<crate::explorer::Clipboard>,
    pub file_menu: Option<crate::explorer::Menu>,
    pub file_prompt: Option<crate::explorer::Prompt>,
    pub file_menu_area: Rect,
    pub file_prompt_area: Rect,
    pub file_job: Option<std::sync::mpsc::Receiver<crate::explorer::Outcome>>,
    pub file_click: Option<(PathBuf, std::time::Instant)>,
    pub sidebar_visible: bool,
    pub sidebar_width: u16,
    pub sidebar_area: Rect,
    pub sidebar_divider_area: Rect,
    pub sidebar_dragging: bool,
    pub bot_visible: bool,
    pub files_toggle_area: Rect,
    pub bot_toggle_area: Rect,
    pub launch_root: PathBuf,
    pub git_status: std::collections::BTreeMap<String, String>,
    pub git: crate::git::State,
    pub ui_state: crate::storage::UiState,
    pub pending: Option<Pending>,
    pub save_prompt: Option<SavePrompt>,
    pub status: String,
    pub level: Level,
    pub quit: bool,
    pub editor_scroll: usize,
    pub editor_horizontal: usize,
    /// Logical line and starting display column for each visible soft-wrapped row.
    pub editor_view_rows: Vec<(usize, usize)>,
    pub follow_editor: bool,
    pub editor_area: Rect,
    pub chat_area: Rect,
    pub composer_area: Rect,
    pub clipboard: String,
    pub dragging: bool,
    pub connect: Option<ConnectWizard>,
    pub connect_choice_area: Rect,
    pub model_picker: Option<ModelPicker>,
    pub agent_picker: Option<usize>,
    pub recovery_picker: Option<RecoveryPicker>,
    pub popup_choice_area: Rect,
    pub popup_choice_start: usize,
    pub popup_selected: usize,
    pub animation_frame: usize,
    pub question_buttons: Vec<(Rect, crate::questions::Action)>,
    pub(crate) question_input_rows: Vec<(Rect, ComposerRow)>,
    pub question_scroll: usize,
    pub question_follow: bool,
}

pub struct ConnectWizard {
    pub step: ConnectStep,
    pub input: String,
    pub provider_id: String,
    pub name: String,
    pub endpoint: String,
    pub protocol: String,
    pub credential: Credential,
    pub secret: String,
    pub provider_selected: usize,
    pub credential_selected: usize,
}

pub const CONNECT_PROVIDER_NAMES: [&str; 5] = [
    "OpenAI",
    "Anthropic",
    "Google Gemini",
    "OpenRouter",
    "Custom OpenAI-compatible",
];
pub const CONNECT_CREDENTIAL_NAMES: [&str; 2] = ["Environment variable", "Private plaintext file"];

impl Drop for ConnectWizard {
    fn drop(&mut self) {
        use zeroize::Zeroize;
        self.secret.zeroize();
    }
}

#[derive(Clone, Copy)]
pub enum ConnectStep {
    Provider,
    Id,
    Name,
    Endpoint,
    Credential,
    Env,
    SecretFile,
    PlaintextConfirm,
}

pub struct ModelPicker {
    pub all_models: Vec<String>,
    pub models: Vec<String>,
    pub query: String,
    pub selected: usize,
    pub scroll: usize,
    pub refreshing: bool,
}

pub struct RecoveryPicker {
    pub entries: Vec<crate::storage::RecoveryEntry>,
    pub selected: usize,
}

impl App {
    /// Leaving a completed tab acknowledges its response. Unvisited/background
    /// completions remain visible; running/error/cancelled states are untouched.
    fn acknowledge_active_bot_completion(&mut self) {
        use crate::live::BotOutcome;
        let outcome = &mut self.tabs[self.active_tab].bot_outcome;
        if matches!(outcome, BotOutcome::Done | BotOutcome::MockDone) {
            *outcome = BotOutcome::Idle;
        }
    }

    pub(crate) fn save_active_tab(&mut self) {
        if let Some(tab) = self.tabs.get_mut(self.active_tab) {
            tab.document = self.document.clone();
            tab.proposal = self.proposal.clone();
            tab.review = self.review.clone();
            tab.attachment = self.attachment.clone();
            tab.editor_scroll = self.editor_scroll;
            tab.editor_horizontal = self.editor_horizontal;
            tab.follow_editor = self.follow_editor;
        }
    }

    fn restore_tab(&mut self, index: usize) {
        if index >= self.tabs.len() || index == self.active_tab {
            return;
        }
        self.tabs[self.active_tab].diff = self.git.diff.take();
        self.save_active_tab();
        self.acknowledge_active_bot_completion();
        self.previous_tab = Some(self.active_tab);
        self.active_tab = index;
        self.git.diff = self.tabs[index].diff.take();
        if let Some(tab) = self.tabs.get(index) {
            self.document = tab.document.clone();
            self.proposal = tab.proposal.clone();
            self.review = tab.review.clone();
            self.attachment = tab.attachment.clone();
            self.editor_scroll = tab.editor_scroll;
            self.editor_horizontal = tab.editor_horizontal;
            self.follow_editor = tab.follow_editor;
        }
        self.review_view_rows.clear();
        self.review_row_hunks.clear();
        self.review_buttons.clear();
    }

    pub fn activate_next_tab(&mut self) {
        if self.tabs.len() > 1 {
            let next = (self.active_tab + 1) % self.tabs.len();
            self.restore_tab(next);
        }
    }

    pub fn activate_previous_tab(&mut self) {
        if self.tabs.len() > 1 {
            let previous = (self.active_tab + self.tabs.len() - 1) % self.tabs.len();
            self.restore_tab(previous);
        }
    }

    pub fn activate_previous_active_tab(&mut self) {
        if let Some(previous) = self.previous_tab
            && previous < self.tabs.len()
            && previous != self.active_tab
        {
            self.restore_tab(previous);
        }
    }

    pub fn activate_tab(&mut self, index: usize) {
        if index < self.tabs.len() && index != self.active_tab {
            self.restore_tab(index);
        }
    }

    pub fn close_tab_now(&mut self, index: usize) {
        if index >= self.tabs.len() {
            return;
        }
        self.save_active_tab();
        if self.tabs.len() == 1 {
            self.git.diff = None;
            self.tabs[0] = Tab::new(Document::default());
            self.document = Document::default();
            self.proposal = None;
            self.review = None;
            self.attachment = None;
            self.active_tab = 0;
            self.previous_tab = None;
            self.editor_scroll = 0;
            self.editor_horizontal = 0;
            self.follow_editor = true;
            return;
        }

        if index == self.active_tab {
            self.git.diff = None;
            self.tabs.remove(index);
            let next = if index < self.tabs.len() {
                index
            } else {
                index - 1
            };
            self.active_tab = next;
            self.git.diff = self.tabs[next].diff.take();
            self.previous_tab = Some(next);
            if let Some(tab) = self.tabs.get(next) {
                self.document = tab.document.clone();
                self.proposal = tab.proposal.clone();
                self.review = tab.review.clone();
                self.attachment = tab.attachment.clone();
                self.editor_scroll = tab.editor_scroll;
                self.editor_horizontal = tab.editor_horizontal;
                self.follow_editor = tab.follow_editor;
            }
        } else {
            self.tabs.remove(index);
            if index < self.active_tab {
                self.active_tab -= 1;
            }
        }
        self.review_view_rows.clear();
        self.review_row_hunks.clear();
        self.review_buttons.clear();
    }

    pub fn request_close_tab(&mut self, index: usize) {
        if index >= self.tabs.len() {
            return;
        }
        self.save_active_tab();
        let tab_dirty = self.tabs[index].document.dirty()
            || (index == self.active_tab
                && (self.proposal.is_some() || self.review.is_some() || self.busy()));
        if tab_dirty {
            self.pending = Some(Pending::CloseTab(index));
            self.popup_selected = 0;
        } else {
            self.close_tab_now(index);
        }
    }

    pub fn add_tab(&mut self) {
        self.tabs[self.active_tab].diff = self.git.diff.take();
        self.save_active_tab();
        self.acknowledge_active_bot_completion();
        self.previous_tab = Some(self.active_tab);
        self.tabs.push(Tab::new(Document::default()));
        self.active_tab = self.tabs.len() - 1;
        self.document = Document::default();
        self.proposal = None;
        self.review = None;
        self.attachment = None;
        self.editor_scroll = 0;
        self.editor_horizontal = 0;
        self.follow_editor = true;
        self.focus = Focus::Editor;
    }

    pub(crate) fn open_diff_tab(&mut self, diff: crate::git_diff::Diff, staged: bool) {
        let key = (diff.path.clone(), staged);
        if let Some(index) = self
            .tabs
            .iter()
            .position(|tab| tab.diff_key.as_ref() == Some(&key))
        {
            self.activate_tab(index);
            // Reopening refreshes the immutable snapshot; other tabs are untouched.
            self.git.diff = Some(diff);
        } else {
            self.add_tab();
            self.tabs[self.active_tab].diff_key = Some(key);
            self.git.diff = Some(diff);
        }
        self.focus = Focus::Editor;
    }

    pub fn selection_label(&self) -> Option<String> {
        let lines = self.document.selected_lines()?;
        Some(if lines.start() == lines.end() {
            format!("Selected line {}", lines.start())
        } else {
            format!("Selected lines {}:{}", lines.start(), lines.end())
        })
    }

    pub fn selected_attachment(&self) -> Option<Attachment> {
        let range = self.document.selection()?;
        Some(Attachment {
            revision: self.document.revision,
            text: self.document.text[range.clone()].into(),
            range,
            label: self.selection_label()?,
        })
    }

    pub fn new(path: Option<&Path>) -> Result<Self> {
        let workspace = std::env::current_dir()?.canonicalize()?;
        let (mut config, warning) = match Config::load() {
            Ok(c) => (c, None),
            Err(e) => (Config::default(), Some(format!("Config ignored: {e:#}"))),
        };
        let (bindings, binding_warning) = match Bindings::load(&config.keybindings) {
            Ok(b) => (b, None),
            Err(e) => {
                config.keybindings = "vscode".into();
                (
                    Bindings::load("vscode")?,
                    Some(format!("Bindings ignored; using vscode: {e:#}")),
                )
            }
        };
        let document = if let Some(path) = path {
            open_or_new(path)?
        } else {
            Document::default()
        };
        let mut app = Self {
            live: crate::live::Live::default(),
            tabs: vec![Tab::new(document.clone())],
            active_tab: 0,
            previous_tab: None,
            tab_scroll: 0,
            tab_area: Rect::default(),
            document,
            theme: Theme::named(&config.theme),
            config,
            bindings,
            focus: Focus::Chat,
            workspace: workspace.clone(),
            messages: vec![],
            composer: String::new(),
            composer_cursor: 0,
            composer_anchor: None,
            message_selection: None,
            chat_view_rows: vec![],
            chat_history_area: Rect::default(),
            composer_view_rows: vec![],
            chat_drag: None,
            prompt_history: vec![],
            prompt_history_index: None,
            prompt_history_draft: String::new(),
            completion: 0,
            chat_scroll: 0,
            follow_chat: true,
            agents: Agent::defaults()?,
            agent: 0,
            attachment: None,
            proposal: None,
            review: None,
            review_view_rows: vec![],
            review_row_hunks: vec![],
            review_buttons: vec![],
            review_gutter: 0,
            explorer: None,
            file_clipboard: None,
            file_menu: None,
            file_prompt: None,
            file_menu_area: Rect::default(),
            file_prompt_area: Rect::default(),
            file_job: None,
            file_click: None,
            sidebar_visible: true,
            sidebar_width: 28,
            sidebar_area: Rect::default(),
            sidebar_divider_area: Rect::default(),
            sidebar_dragging: false,
            bot_visible: true,
            files_toggle_area: Rect::default(),
            bot_toggle_area: Rect::default(),
            launch_root: workspace.clone(),
            git_status: std::collections::BTreeMap::new(),
            git: crate::git::State::default(),
            ui_state: crate::storage::UiState::default(),
            pending: None,
            save_prompt: None,
            status: "Tab switches panes · Ctrl+S saves · Ctrl+Q exits · /help in chat".into(),
            level: Level::Info,
            quit: false,
            editor_scroll: 0,
            editor_horizontal: 0,
            editor_view_rows: vec![],
            follow_editor: true,
            editor_area: Rect::default(),
            chat_area: Rect::default(),
            composer_area: Rect::default(),
            clipboard: String::new(),
            dragging: false,
            connect: None,
            connect_choice_area: Rect::default(),
            model_picker: None,
            agent_picker: None,
            recovery_picker: None,
            popup_choice_area: Rect::default(),
            popup_choice_start: 0,
            popup_selected: 0,
            animation_frame: 0,
            question_buttons: vec![],
            question_input_rows: vec![],
            question_scroll: 0,
            question_follow: true,
        };
        if app.config.model == "mock" {
            app.message("system", "Mock backend — no network requests or AI inference. Use /demo or /rewrite to test safe edit review. /models selects a live provider.");
        } else {
            app.message("system", format!("Live genai model: {}. Prompts, chat history, current selections, pinned attachments, and approved file reads are sent to this provider. A selection is included automatically; /attach pins context for later prompts; /cancel stops generation.", app.config.model));
        }
        if let Err(e) = app.load_agents() {
            app.notify(
                Level::Warning,
                format!("Some custom agents were not loaded: {e:#}"),
            );
        }
        if let Some(index) = app
            .agents
            .iter()
            .position(|agent| agent.name.eq_ignore_ascii_case(&app.config.agent))
        {
            app.agent = index;
        } else {
            app.config.agent = app.agents[0].name.clone();
            app.notify(
                Level::Warning,
                format!("Saved agent is unavailable; using {}", app.config.agent),
            );
        }
        if let Some(w) = warning.or(binding_warning) {
            app.notify(Level::Warning, w);
        }
        match Explorer::load_sidebar(app.launch_root.clone()) {
            Ok(explorer) => app.explorer = Some(explorer),
            Err(error) => app.notify(
                Level::Warning,
                format!("Cannot open file sidebar: {error:#}"),
            ),
        }
        Ok(app)
    }

    pub fn restore_ui_state(&mut self, store: Option<&crate::storage::Store>) {
        let Some(store) = store else { return };
        match store.ui_state() {
            Ok(state) => {
                if let Some(visible) = state.sidebar_visible {
                    self.sidebar_visible = visible;
                }
                if let Some(width) = state.sidebar_width {
                    self.sidebar_width = width.clamp(18, 60);
                }
                if let Some(visible) = state.bot_visible {
                    self.bot_visible = visible;
                    if !visible && self.focus == Focus::Chat {
                        self.focus = Focus::Editor;
                    }
                }
                if let Some(model) = state.last_model.as_ref()
                    && self.config.validate_model_ref(model).is_ok()
                {
                    self.config.model = model.clone();
                }
                if let Some(agent) = state.last_agent.as_ref()
                    && let Some(index) = self
                        .agents
                        .iter()
                        .position(|a| a.name.eq_ignore_ascii_case(agent))
                {
                    self.agent = index;
                    self.config.agent = agent.clone();
                }
                self.config.agent_modes.extend(state.agent_modes.clone());
                self.ui_state = state;
                if self.sidebar_visible
                    && self
                        .explorer
                        .as_ref()
                        .is_none_or(|e| e.path != self.launch_root)
                {
                    match Explorer::load_sidebar(self.launch_root.clone()) {
                        Ok(explorer) => self.explorer = Some(explorer),
                        Err(error) => self.notify(
                            Level::Warning,
                            format!("Cannot open file sidebar: {error:#}"),
                        ),
                    }
                }
            }
            Err(error) => self.notify(
                Level::Warning,
                format!("Could not restore UI state: {error:#}"),
            ),
        }
    }

    pub(crate) fn save_ui_state(&mut self) {
        self.ui_state.schema_version = 1;
        self.ui_state.sidebar_visible = Some(self.sidebar_visible);
        self.ui_state.sidebar_width = Some(self.sidebar_width);
        self.ui_state.bot_visible = Some(self.bot_visible);
        self.ui_state.last_agent = self.agents.get(self.agent).map(|agent| agent.name.clone());
        self.ui_state.last_model = Some(self.config.model.clone());
        self.ui_state.agent_modes = self.config.agent_modes.clone();
        if let Some(store) = self.live.store.as_ref()
            && let Err(error) = store.save_ui_state(&self.ui_state)
        {
            self.notify(
                Level::Warning,
                format!("Could not save UI state: {error:#}"),
            );
        }
    }

    pub(crate) fn toggle_files(&mut self) {
        self.sidebar_visible = !self.sidebar_visible;
        if self.sidebar_visible {
            if self
                .explorer
                .as_ref()
                .is_none_or(|e| e.path != self.launch_root)
            {
                if let Err(error) = self.show_explorer(self.launch_root.clone()) {
                    self.notify(Level::Error, format!("Cannot open file tree: {error:#}"));
                }
                self.refresh_git_status();
            } else {
                self.focus = Focus::Files;
            }
        } else if self.focus == Focus::Files {
            self.focus = Focus::Editor;
        }
        self.sidebar_dragging = false;
        self.save_ui_state();
    }

    pub(crate) fn set_bot_visible(&mut self, visible: bool) {
        self.bot_visible = visible;
        if visible {
            self.focus = Focus::Chat;
        } else if self.focus == Focus::Chat {
            self.focus = Focus::Editor;
        }
        self.chat_drag = None;
        self.chat_view_rows.clear();
        self.composer_view_rows.clear();
        self.chat_area = Rect::default();
        self.chat_history_area = Rect::default();
        self.composer_area = Rect::default();
        self.save_ui_state();
    }

    pub fn notify(&mut self, level: Level, text: impl Into<String>) {
        self.level = level;
        self.status = text.into();
    }
    pub fn message(&mut self, role: &'static str, text: impl Into<String>) {
        self.messages.push(Message {
            role: role.into(),
            text: text.into(),
            agent: matches!(role, "assistant" | "mock")
                .then(|| self.agents[self.agent].name.clone()),
            model: match role {
                "assistant" => Some(self.config.model.clone()),
                "mock" => Some("mock".into()),
                _ => None,
            },
            usage: None,
        });
        self.follow_chat = true;
    }

    pub(crate) fn message_before(
        &mut self,
        index: usize,
        role: &'static str,
        text: impl Into<String>,
    ) {
        self.message(role, text);
        let message = self.messages.pop().expect("Newly appended message");
        self.messages.insert(index, message);
        if let Some(selection) = &mut self.message_selection
            && selection.message >= index
        {
            selection.message += 1;
        }
        if let Some(ChatDrag::Message(message)) = &mut self.chat_drag
            && *message >= index
        {
            *message += 1;
        }
        // Rendering will rebuild hitboxes for the new transcript indices.
        self.chat_view_rows.clear();
    }

    pub fn completions(&self) -> Vec<&'static str> {
        let prefix = &self.composer[..self.composer_cursor];
        if !prefix.starts_with('/') || prefix.contains(char::is_whitespace) {
            return vec![];
        }
        COMMANDS
            .iter()
            .filter(|(c, _)| c.starts_with(prefix))
            .map(|(c, _)| *c)
            .collect()
    }

    pub fn key(&mut self, key: KeyEvent) {
        self.sync_review();
        let cursor = self.document.cursor;
        self.key_inner(key);
        self.sync_review();
        self.save_active_tab();
        if self.document.cursor != cursor {
            self.select_change_at_cursor();
        }
    }

    fn select_change_at_cursor(&mut self) {
        if let Some(review) = &mut self.review {
            review.select_at(self.document.cursor);
        }
    }

    fn key_inner(&mut self, key: KeyEvent) {
        if self.git_worktree_busy() {
            self.notify(
                Level::Warning,
                "Git is changing the working tree; wait before editing or leaving",
            );
            return;
        }
        if self.file_job.is_some() {
            self.notify(Level::Warning, "File operation in progress; please wait");
            return;
        }
        // Escape is the universal, highest-priority interrupt while an agent is active.
        if key.code == KeyCode::Esc && self.busy() {
            self.cancel_live();
            return;
        }
        if self.live.question.is_some() && self.pending.is_none() && self.save_prompt.is_none() {
            if key.modifiers.contains(KeyModifiers::CONTROL) && key.code == KeyCode::Char('q') {
                self.request(Pending::Quit);
            } else {
                self.question_key(key);
            }
            return;
        }
        if self.save_prompt.is_some() {
            self.save_prompt_key(key);
            return;
        }
        if self.connect.is_some() {
            self.connect_key(key);
            return;
        }
        if self.model_picker.is_some() {
            self.model_picker_key(key);
            return;
        }
        if self.agent_picker.is_some() {
            self.agent_picker_key(key);
            return;
        }
        if self.recovery_picker.is_some() {
            self.recovery_picker_key(key);
            return;
        }
        if self.pending.is_some() {
            self.confirm_key(key);
            return;
        }
        if self.file_prompt.is_some() {
            self.file_prompt_key(key);
            return;
        }
        if self.file_menu.is_some() {
            self.file_menu_key(key);
            return;
        }
        if self.git.menu.is_some() || self.git.branch_prompt.is_some() {
            self.git_popup_key(key);
            return;
        }
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        let alt = key.modifiers.contains(KeyModifiers::ALT);
        if (ctrl && key.code == KeyCode::Tab) || (ctrl && matches!(key.code, KeyCode::Char('\t'))) {
            if key.modifiers.contains(KeyModifiers::SHIFT) {
                self.activate_previous_tab();
            } else {
                self.activate_next_tab();
            }
            return;
        }
        if ctrl && key.code == KeyCode::PageDown {
            self.activate_next_tab();
            return;
        }
        if ctrl && key.code == KeyCode::PageUp {
            self.activate_previous_tab();
            return;
        }
        if alt
            && let KeyCode::Char(c) = key.code
            && let Some(digit) = c.to_digit(10)
        {
            match digit {
                0 => self.activate_previous_active_tab(),
                1..=8 => self.activate_tab(digit as usize - 1),
                9 => {
                    let index = self.tabs.len().saturating_sub(1);
                    self.activate_tab(index);
                }
                _ => {}
            }
            return;
        }
        if ctrl && key.code == KeyCode::Char('t') {
            self.add_tab();
            return;
        }
        if key.modifiers == KeyModifiers::CONTROL && matches!(key.code, KeyCode::Char('w' | 'W')) {
            self.request_close_tab(self.active_tab);
            return;
        }
        if ctrl && key.code == KeyCode::Char('\\') {
            self.toggle_files();
            return;
        }
        if key.modifiers == (KeyModifiers::CONTROL | KeyModifiers::SHIFT)
            && matches!(key.code, KeyCode::Char('b' | 'B'))
        {
            self.set_bot_visible(!self.bot_visible);
            return;
        }
        if ctrl
            && key.modifiers.contains(KeyModifiers::SHIFT)
            && matches!(key.code, KeyCode::Char('e' | 'E'))
        {
            self.git.tab = crate::git::SidebarTab::Files;
            self.git.area = crate::git::Area::List;
            self.sidebar_visible = true;
            if let Err(error) = self.show_explorer(self.launch_root.clone()) {
                self.notify(Level::Error, format!("Cannot open file tree: {error:#}"));
            }
            self.refresh_git_status();
            return;
        }
        if ctrl
            && key.modifiers.contains(KeyModifiers::SHIFT)
            && matches!(key.code, KeyCode::Char('g' | 'G'))
        {
            self.show_git();
            return;
        }
        if ctrl && key.code == KeyCode::Char('q') {
            if self.git_mutating() {
                self.notify(Level::Warning, "Wait for the Git operation before quitting");
                return;
            }
            self.request(Pending::Quit);
            return;
        }
        if ctrl && key.code == KeyCode::Char('s') {
            self.save(None);
            return;
        }
        if ctrl
            && key.code == KeyCode::Char('c')
            && !key.modifiers.contains(KeyModifiers::SHIFT)
            && (self.focus == Focus::Chat || self.live.permission.is_some())
            && self.busy()
            && (self.live.permission.is_some() || self.chat_selected_text().is_none())
        {
            self.cancel_live();
            return;
        }
        if self.live.permission.is_some() {
            self.permission_key(key);
            return;
        }
        if !(self.focus == Focus::Files && self.git.tab == crate::git::SidebarTab::Git)
            && self.git.diff.is_none()
            && (self.proposal.is_some() || self.review.is_some())
            && self.change_review_key(key)
        {
            return;
        }
        if ctrl && key.code == KeyCode::BackTab {
            self.activate_previous_tab();
            return;
        }
        if key.code == KeyCode::BackTab
            || key.code == KeyCode::Tab && key.modifiers == KeyModifiers::SHIFT
        {
            if let Err(error) = self.rotate_agent_mode() {
                self.notify(
                    Level::Error,
                    format!("Could not remember agent/mode: {error:#}"),
                );
            }
            return;
        }
        if key.code == KeyCode::Tab {
            if self.focus == Focus::Chat && !self.completions().is_empty() {
                self.complete();
            } else {
                self.focus = match self.focus {
                    Focus::Editor if self.bot_visible => Focus::Chat,
                    Focus::Editor if self.sidebar_visible => Focus::Files,
                    Focus::Editor => Focus::Editor,
                    Focus::Chat => Focus::Editor,
                    Focus::Files if self.bot_visible => Focus::Chat,
                    Focus::Files => Focus::Editor,
                };
            }
            return;
        }
        if ctrl && key.code == KeyCode::Char('g') {
            if let Err(error) = self.toggle_agent_mode() {
                self.notify(Level::Error, format!("Could not remember mode: {error:#}"));
            }
            return;
        }
        if self.focus == Focus::Chat && !self.bot_visible {
            self.focus = Focus::Editor;
        }
        match self.focus {
            Focus::Editor if self.git.diff.is_some() => self.git_diff_key(key),
            Focus::Editor => self.editor_key(key),
            Focus::Chat => self.chat_key(key),
            Focus::Files => self.sidebar_key(key),
        }
    }

    fn editor_key(&mut self, key: KeyEvent) {
        let shift = key.modifiers.contains(KeyModifiers::SHIFT) || self.document.anchor.is_some();
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        if let Some(action) = self.bindings.editor.get(&key_name(key)).cloned() {
            if matches!(
                action.as_str(),
                "delete"
                    | "backspace"
                    | "kill_line"
                    | "cut"
                    | "paste"
                    | "undo"
                    | "redo"
                    | "bold"
                    | "italic"
                    | "italic_or_kill_line"
            ) || action == "bold_or_left" && self.document.selection().is_some()
            {
                self.discard_proposal_for_manual_edit();
            }
            self.editor_action(&action, shift);
            self.follow_editor = true;
            return;
        }
        match key.code {
            KeyCode::Left if ctrl => self.document.word_left(shift),
            KeyCode::Right if ctrl => self.document.word_right(shift),
            KeyCode::Left => self.document.left(shift),
            KeyCode::Right => self.document.right(shift),
            KeyCode::Up => self.editor_vertical(false, shift),
            KeyCode::Down => self.editor_vertical(true, shift),
            KeyCode::PageUp => self.document.vertical(-10, shift),
            KeyCode::PageDown => self.document.vertical(10, shift),
            KeyCode::Home => {
                let p = if ctrl {
                    0
                } else {
                    self.document.line_start(self.document.line_column().0)
                };
                self.document.move_to(p, shift);
            }
            KeyCode::End => {
                let row = self.document.line_column().0;
                let p = if ctrl {
                    self.document.text.len()
                } else {
                    self.document.line_start(row) + self.document.line(row).len()
                };
                self.document.move_to(p, shift);
            }
            KeyCode::Backspace => {
                self.discard_proposal_for_manual_edit();
                self.document.backspace();
            }
            KeyCode::Delete => {
                self.discard_proposal_for_manual_edit();
                self.document.delete();
            }
            KeyCode::Enter => {
                self.discard_proposal_for_manual_edit();
                self.document.insert("\n");
            }
            KeyCode::Esc => self.document.anchor = None,
            KeyCode::Char(c)
                if !key
                    .modifiers
                    .intersects(KeyModifiers::CONTROL | KeyModifiers::ALT) =>
            {
                self.discard_proposal_for_manual_edit();
                self.document.insert(&c.to_string())
            }
            _ => {}
        }
        self.follow_editor = true;
    }

    fn editor_action(&mut self, action: &str, selecting: bool) {
        match action {
            "left" => self.document.left(selecting),
            "right" => self.document.right(selecting),
            "up" => self.editor_vertical(false, selecting),
            "down" => self.editor_vertical(true, selecting),
            "home" => self.document.move_to(
                self.document.line_start(self.document.line_column().0),
                selecting,
            ),
            "end" => {
                let row = self.document.line_column().0;
                self.document.move_to(
                    self.document.line_start(row) + self.document.line(row).len(),
                    selecting,
                );
            }
            "delete" => self.document.delete(),
            "backspace" => self.document.backspace(),
            "kill_line" => self.document.kill_editor_line(),
            "bold" => self.document.wrap_selection("**"),
            "italic" => self.document.wrap_selection("*"),
            "bold_or_left" => {
                if self.document.selection().is_some() {
                    self.document.wrap_selection("**");
                } else {
                    self.document.left(selecting);
                }
            }
            "italic_or_kill_line" => {
                if self.document.selection().is_some() {
                    self.document.wrap_selection("*");
                } else {
                    self.document.kill_editor_line();
                }
            }
            "mark" => self.document.anchor = Some(self.document.cursor),
            "select_all" => {
                self.document.anchor = Some(0);
                self.document.cursor = self.document.text.len();
            }
            "copy" | "cut" => {
                if let Some(text) = self.document.selected_text() {
                    self.clipboard = text.into();
                    self.notify(Level::Success, "Copied to Qued's internal clipboard");
                    if action == "cut" {
                        self.document.insert("");
                    }
                }
            }
            "paste" => self.document.insert(&self.clipboard),
            "undo" => self.document.undo(),
            "redo" => self.document.redo(),
            _ => {}
        }
    }

    fn editor_vertical(&mut self, down: bool, selecting: bool) {
        if selecting {
            self.document.select_vertical(down);
        } else {
            self.document.vertical(if down { 1 } else { -1 }, false);
        }
    }

    fn chat_key(&mut self, key: KeyEvent) {
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        let shift = key.modifiers.contains(KeyModifiers::SHIFT);
        let action = self.bindings.editor.get(&key_name(key)).map(String::as_str);
        if action == Some("copy") || ctrl && matches!(key.code, KeyCode::Char('c' | 'C')) {
            if let Some(text) = self.chat_selected_text() {
                self.clipboard = text;
                self.notify(Level::Success, "Copied to Qued's internal clipboard");
            }
            return;
        }
        if action == Some("cut") {
            if self.message_selection.is_none()
                && let Some(text) = self.chat_selected_text()
            {
                self.clipboard = text;
                self.compose_insert("");
            }
            return;
        }
        if action == Some("paste") {
            self.compose_insert(&self.clipboard.clone());
            return;
        }
        if ctrl && shift && matches!(key.code, KeyCode::Char('a' | 'A')) {
            if let Some(selection) = &mut self.message_selection {
                selection.anchor = 0;
                selection.cursor = self
                    .messages
                    .get(selection.message)
                    .map_or(0, |message| display_text(&message.text).len());
            } else {
                self.composer_anchor = Some(0);
                self.composer_cursor = self.composer.len();
            }
            return;
        }
        let old_cursor = self.composer_cursor;
        let old_selection = self.composer_selection();
        let moving = matches!(
            key.code,
            KeyCode::Left
                | KeyCode::Right
                | KeyCode::Home
                | KeyCode::End
                | KeyCode::Up
                | KeyCode::Down
        ) || ctrl && matches!(key.code, KeyCode::Char('a' | 'e'));
        if moving {
            self.message_selection = None;
            if shift {
                self.composer_anchor.get_or_insert(old_cursor);
            } else {
                self.composer_anchor = None;
            }
        }
        match key.code {
            KeyCode::Enter if key.modifiers.contains(KeyModifiers::SHIFT) => {
                self.compose_insert("\n")
            }
            KeyCode::Char('j') if ctrl => self.compose_insert("\n"),
            KeyCode::Char('a') if ctrl => {
                self.composer_cursor = self.composer[..self.composer_cursor]
                    .rfind('\n')
                    .map_or(0, |index| index + 1);
            }
            KeyCode::Char('e') if ctrl => self.composer_cursor = self.composer_line_end(),
            KeyCode::Char('k') if ctrl => {
                if self.composer_selection().is_some() {
                    self.compose_insert("");
                    return;
                }
                let end = self.composer_line_end();
                if end > self.composer_cursor {
                    self.stop_browsing_prompt_history();
                    self.composer.replace_range(self.composer_cursor..end, "");
                    self.completion = 0;
                }
            }
            KeyCode::Enter => {
                if !self.completions().is_empty() {
                    self.complete();
                }
                self.submit();
            }
            KeyCode::Left => {
                self.composer_cursor = if !shift {
                    old_selection.as_ref().map(|range| range.start)
                } else {
                    None
                }
                .unwrap_or_else(|| previous(&self.composer, self.composer_cursor))
            }
            KeyCode::Right => {
                self.composer_cursor = if !shift {
                    old_selection.as_ref().map(|range| range.end)
                } else {
                    None
                }
                .unwrap_or_else(|| next(&self.composer, self.composer_cursor))
            }
            KeyCode::Home => self.composer_cursor = 0,
            KeyCode::End => self.composer_cursor = self.composer.len(),
            KeyCode::Backspace | KeyCode::Delete if self.composer_selection().is_some() => {
                self.compose_insert("");
            }
            KeyCode::Backspace if self.composer_cursor > 0 => {
                self.stop_browsing_prompt_history();
                let start = previous(&self.composer, self.composer_cursor);
                self.composer.replace_range(start..self.composer_cursor, "");
                self.composer_cursor = start;
            }
            KeyCode::Delete if self.composer_cursor < self.composer.len() => {
                self.composer.replace_range(
                    self.composer_cursor..next(&self.composer, self.composer_cursor),
                    "",
                );
                self.stop_browsing_prompt_history();
            }
            KeyCode::Up if !shift && !self.completions().is_empty() => {
                self.completion = self.completion.saturating_sub(1)
            }
            KeyCode::Down if !shift && !self.completions().is_empty() => {
                self.completion = (self.completion + 1).min(self.completions().len() - 1)
            }
            KeyCode::Up => self.composer_vertical(-1, shift),
            KeyCode::Down => self.composer_vertical(1, shift),
            KeyCode::PageUp => {
                self.follow_chat = false;
                self.chat_scroll = self.chat_scroll.saturating_sub(10);
            }
            KeyCode::PageDown => {
                self.chat_scroll += 10;
            }
            KeyCode::Esc => {
                if self.message_selection.take().is_some() || self.composer_anchor.take().is_some()
                {
                    return;
                }
                self.composer.clear();
                self.composer_cursor = 0;
                self.stop_browsing_prompt_history();
            }
            KeyCode::Char(c)
                if !key
                    .modifiers
                    .intersects(KeyModifiers::CONTROL | KeyModifiers::ALT) =>
            {
                self.compose_insert(&c.to_string())
            }
            _ => {}
        }
    }

    fn composer_line_end(&self) -> usize {
        self.composer[self.composer_cursor..]
            .find('\n')
            .map_or(self.composer.len(), |index| self.composer_cursor + index)
    }

    pub fn composer_selection(&self) -> Option<Range<usize>> {
        self.composer_anchor
            .filter(|anchor| *anchor != self.composer_cursor)
            .map(|anchor| anchor.min(self.composer_cursor)..anchor.max(self.composer_cursor))
    }

    fn chat_selected_text(&self) -> Option<String> {
        if let Some(selection) = &self.message_selection {
            let text = display_text(&self.messages.get(selection.message)?.text);
            let range =
                selection.anchor.min(selection.cursor)..selection.anchor.max(selection.cursor);
            return (!range.is_empty())
                .then(|| text.get(range).map(str::to_owned))
                .flatten();
        }
        self.composer_selection()
            .map(|range| self.composer[range].to_owned())
    }

    fn complete(&mut self) {
        let choices = self.completions();
        if let Some(c) = choices
            .get(self.completion)
            .or_else(|| choices.first())
            .copied()
        {
            self.composer_anchor = Some(0);
            self.compose_insert(&format!("{c} "));
        }
    }

    pub fn compose_insert(&mut self, text: &str) {
        self.stop_browsing_prompt_history();
        self.message_selection = None;
        let range = self
            .composer_selection()
            .unwrap_or(self.composer_cursor..self.composer_cursor);
        let end = range.start + text.len();
        self.composer.replace_range(range, text);
        self.composer_anchor = None;
        self.composer_cursor = unicode_segmentation::UnicodeSegmentation::grapheme_indices(
            self.composer.as_str(),
            true,
        )
        .map(|(i, _)| i)
        .find(|i| *i >= end)
        .unwrap_or(self.composer.len());
        self.completion = 0;
    }

    fn composer_vertical(&mut self, delta: isize, selecting: bool) {
        let width = usize::from(self.composer_area.width).max(1);
        let rows = composer_rows(&self.composer, width);
        let row = rows
            .iter()
            .rposition(|row| row.start <= self.composer_cursor)
            .unwrap_or(0);
        if delta < 0 && row == 0 {
            if !selecting {
                self.previous_prompt();
            }
            return;
        }
        if delta > 0 && row + 1 == rows.len() {
            if !selecting {
                self.next_prompt();
            }
            return;
        }
        let target = row.saturating_add_signed(delta).min(rows.len() - 1);
        let column = composer_display_width(&self.composer[rows[row].start..self.composer_cursor]);
        self.composer_cursor = composer_position_at_display(&self.composer, rows[target], column);
    }

    fn previous_prompt(&mut self) {
        if self.prompt_history.is_empty() {
            return;
        }
        let index = match self.prompt_history_index {
            Some(index) => index.saturating_sub(1),
            None => {
                self.prompt_history_draft = self.composer.clone();
                self.prompt_history.len() - 1
            }
        };
        self.load_prompt_history(index);
    }

    fn next_prompt(&mut self) {
        let Some(index) = self.prompt_history_index else {
            return;
        };
        if index + 1 < self.prompt_history.len() {
            self.load_prompt_history(index + 1);
        } else {
            self.composer = std::mem::take(&mut self.prompt_history_draft);
            self.composer_cursor = self.composer.len();
            self.composer_anchor = None;
            self.prompt_history_index = None;
        }
    }

    fn load_prompt_history(&mut self, index: usize) {
        self.composer.clone_from(&self.prompt_history[index]);
        self.composer_cursor = self.composer.len();
        self.composer_anchor = None;
        self.prompt_history_index = Some(index);
        self.completion = 0;
    }

    fn stop_browsing_prompt_history(&mut self) {
        self.prompt_history_index = None;
        self.prompt_history_draft.clear();
    }

    pub(crate) fn clear_prompt_history(&mut self) {
        self.message_selection = None;
        self.composer_anchor = None;
        self.chat_view_rows.clear();
        self.prompt_history.clear();
        self.stop_browsing_prompt_history();
    }

    pub(crate) fn rebuild_prompt_history(&mut self) {
        self.message_selection = None;
        self.composer_anchor = None;
        self.chat_view_rows.clear();
        self.prompt_history = self
            .messages
            .iter()
            .filter(|message| message.role == "you")
            .map(|message| message.text.clone())
            .collect();
        self.stop_browsing_prompt_history();
    }

    pub fn paste(&mut self, text: &str) {
        self.sync_review();
        self.paste_inner(text);
        self.sync_review();
        self.save_active_tab();
    }

    fn paste_inner(&mut self, text: &str) {
        if self.file_job.is_some() || self.git_worktree_busy() {
            return;
        }
        if self.file_prompt.is_some() {
            self.file_prompt_insert(text);
            return;
        }
        if self.file_menu.is_some() {
            return;
        }
        if self.pending.is_none()
            && self.save_prompt.is_none()
            && let Some(prompt) = self.live.question.as_mut()
        {
            prompt.state.insert(text);
            self.question_follow = true;
            return;
        }
        if self.save_prompt.is_some() {
            self.save_prompt_insert(text);
            return;
        }
        if self.connect.is_some() {
            self.connect_paste(text);
            return;
        }
        if self.pending.is_some()
            || self.model_picker.is_some()
            || self.agent_picker.is_some()
            || self.recovery_picker.is_some()
        {
            return;
        }
        if self.git.menu.is_some() || self.git.branch_prompt.is_some() {
            self.git_popup_paste(text);
            return;
        }
        if self.focus == Focus::Files
            && self.git.tab == crate::git::SidebarTab::Git
            && self.git.area == crate::git::Area::Composer
        {
            crate::git::insert_message(&mut self.git.message, text);
            return;
        }
        if self.focus == Focus::Editor && self.git.diff.is_some() {
            return;
        }
        if self.focus == Focus::Editor {
            self.discard_proposal_for_manual_edit();
            self.document.insert(text);
            self.follow_editor = true;
        } else if self.focus == Focus::Chat && self.bot_visible {
            self.compose_insert(text);
        }
    }

    fn connect_paste(&mut self, text: &str) {
        let Some(wizard) = self.connect.as_mut() else {
            return;
        };
        let target = match wizard.step {
            ConnectStep::SecretFile => &mut wizard.secret,
            ConnectStep::Id | ConnectStep::Name | ConnectStep::Endpoint | ConnectStep::Env => {
                &mut wizard.input
            }
            ConnectStep::Provider | ConnectStep::Credential | ConnectStep::PlaintextConfirm => {
                return;
            }
        };
        for character in text.trim().chars() {
            if matches!(character, '\r' | '\n') || character.is_control() {
                continue;
            }
            if target.len() + character.len_utf8() > 2048 {
                break;
            }
            target.push(character);
        }
    }

    pub fn submit(&mut self) {
        let input = self.composer.trim().to_owned();
        if input.is_empty() {
            return;
        }
        if !input.starts_with('/') && self.busy() {
            self.notify(
                Level::Warning,
                "Agent is running; cancel before submitting another prompt",
            );
            return;
        }
        if input.starts_with('/') {
            if let Err(e) = self.command(&input) {
                self.notify(Level::Error, format!("{e:#}"));
                return; // Keep failed input for correction.
            }
        } else {
            self.message("you", input.clone());
            if self.config.model != "mock" {
                if let Err(e) = self.start_live(&input, false) {
                    self.set_active_bot_outcome(crate::live::BotOutcome::Error);
                    self.notify(Level::Error, format!("{e:#}"));
                    return;
                }
            } else {
                let context = self
                    .attachment
                    .as_ref()
                    .map(|a| format!(" Attached {} ({} bytes).", a.label, a.text.len()))
                    .unwrap_or_default();
                self.message("mock", format!("{} is selected.{context} Mock mode is selected. /models <provider::model> enables live AI. /demo previews an uppercase edit; /rewrite <text> previews a replacement.", self.agents[self.agent].name));
                self.set_active_bot_outcome(crate::live::BotOutcome::MockDone);
            }
        }
        self.prompt_history.push(input);
        self.stop_browsing_prompt_history();
        self.composer.clear();
        self.composer_cursor = 0;
        self.composer_anchor = None;
        self.message_selection = None;
        self.completion = 0;
    }

    pub fn command(&mut self, input: &str) -> Result<()> {
        if self.file_job.is_some() {
            bail!("Wait for the file operation to finish");
        }
        self.sync_review();
        let result = self.command_inner(input);
        self.sync_review();
        result
    }

    fn command_inner(&mut self, input: &str) -> Result<()> {
        let args = shlex::split(input).context("Unclosed quote in command")?;
        let arg = args.get(1).map(String::as_str);
        match args.first().map(String::as_str).unwrap_or("") {
            "/bot" => match arg {
                None | Some("toggle") => self.set_bot_visible(!self.bot_visible),
                Some("show") => self.set_bot_visible(true),
                Some("hide") => self.set_bot_visible(false),
                _ => bail!("Usage: /bot [show|hide|toggle]"),
            },
            "/quit" | "/exit" => self.request(Pending::Quit),
            "/save" => {
                let path = arg.map(|p| self.resolve(p));
                self.request_save(path.as_deref())?;
            }
            "/open" => {
                if let Some(p) = arg {
                    self.request(Pending::Open(self.resolve(p)));
                } else {
                    self.show_explorer(self.workspace.clone())?;
                }
            }
            "/tab" | "/tabs" => {
                match arg {
                    Some("next") => self.activate_next_tab(),
                    Some("prev" | "previous") => self.activate_previous_tab(),
                    Some("last") => {
                        let index = self.tabs.len().saturating_sub(1);
                        self.activate_tab(index);
                    }
                    Some("back") => self.activate_previous_active_tab(),
                    Some("new") => self.add_tab(),
                    Some("close") => {
                        if let Some(index) = args.get(2).and_then(|value| value.parse::<usize>().ok()) {
                            self.request_close_tab(index.saturating_sub(1));
                        } else {
                            self.request_close_tab(self.active_tab);
                        }
                    }
                    Some(index) => {
                        let index = index.parse::<usize>().ok().and_then(|n| n.checked_sub(1));
                        if let Some(index) = index {
                            if index < self.tabs.len() {
                                self.activate_tab(index);
                            } else {
                                bail!("Tab index out of range");
                            }
                        } else {
                            bail!("Usage: /tab next|prev|last|back|new|close [number]|<number>");
                        }
                    }
                    None => self.notify(Level::Info, "Tabs: Ctrl+Tab next · Ctrl+Shift+Tab previous · Alt+0 previous · Alt+1-9 numbers/last"),
                }
            }
            "/new" => {
                self.cancel_live();
                self.checkpoint_state()?;
                self.new_session();
            }
            "/models" => {
                if self.busy() {
                    bail!("Cancel the current agent before changing model");
                }
                if let Some(model) = arg {
                    self.config.validate_model_ref(model)?;
                    self.select_model(model.to_owned())?;
                } else {
                    self.open_model_picker();
                }
            }
            "/connect" => self.connect_command(&args)?,
            "/compact" => {
                self.start_live("Summarize the conversation for continuation.", true)?;
            }
            "/cancel" => self.cancel_live(),
            "/permissions" => self.permissions_command(&args)?,
            "/sessions" | "/resume" | "/recover" => self.state_command(&args)?,
            "/cd" => {
                if self.busy() {
                    bail!("Cancel the current agent before changing workspace");
                }
                let path = self
                    .resolve(arg.context("Usage: /cd <path>")?)
                    .canonicalize()?;
                if !path.is_dir() {
                    bail!("Not a directory");
                }
                self.workspace = path;
                self.live.permissions.clear_session();
                self.notify(
                    Level::Success,
                    format!(
                        "Workspace: {} · temporary grants cleared",
                        self.workspace.display()
                    ),
                );
            }
            "/ls" => {
                let path = arg
                    .map(|p| self.resolve(p))
                    .unwrap_or_else(|| self.workspace.clone());
                let e = Explorer::load(path)?;
                self.message(
                    "files",
                    e.entries
                        .iter()
                        .map(|e| format!("{}{}", e.name, if e.directory { "/" } else { "" }))
                        .collect::<Vec<_>>()
                        .join("\n"),
                );
            }
            "/files" => {
                self.git.tab = crate::git::SidebarTab::Files;
                self.git.area = crate::git::Area::List;
                if arg == Some("refresh") {
                    if let Some(tree) = &mut self.explorer {
                        tree.refresh()?;
                    }
                    self.refresh_git_status();
                    self.notify(Level::Success, "File tree and Git status refreshed");
                } else {
                    let path = arg
                        .map(|p| self.resolve(p))
                        .unwrap_or_else(|| self.launch_root.clone());
                    self.sidebar_visible = true;
                    self.show_explorer(path)?;
                    self.refresh_git_status();
                }
            }
            "/theme" => {
                let name = arg.context("Usage: /theme mocha|daylight")?;
                if !matches!(name, "mocha" | "daylight") {
                    bail!("Unknown theme");
                }
                self.config.theme = name.into();
                self.theme = Theme::named(name);
                self.notify(Level::Success, format!("Theme: {name} (this run)"));
            }
            "/language" => {
                use crate::syntax::Language;
                let syntax = &mut self.tabs[self.active_tab].syntax;
                match arg {
                    Some("list") => {
                        let names = Language::ALL.map(Language::name).join(", ");
                        self.notify(Level::Info, format!("Syntax languages: {names}; auto, plain"));
                    }
                    None => {
                        let name = syntax.language(self.document.path.as_deref())
                            .map_or("plain", Language::name);
                        self.notify(Level::Info, format!("Syntax language: {name}"));
                    }
                    Some(name) => {
                        syntax.override_language = match name {
                            "auto" => None,
                            "plain" => Some(None),
                            _ => Some(Some(Language::from_name(name)
                                .context("Unknown syntax language; use /language list")?)),
                        };
                        self.notify(Level::Success, format!("Syntax language: {name} (this tab, this run)"));
                    }
                }
            }
            "/agents" => {
                if let Some(name) = arg {
                    let index = self
                        .agents
                        .iter()
                        .position(|a| a.name.eq_ignore_ascii_case(name))
                        .context("Unknown agent")?;
                    self.select_agent(index)?;
                } else {
                    self.agent_picker = Some(self.agent);
                }
            }
            "/mode" => {
                let mode = match arg {
                    Some("chat") => AgentMode::Chat,
                    Some("agent") => AgentMode::Agent,
                    _ => bail!("Usage: /mode chat|agent"),
                };
                self.select_agent_mode(mode)?;
            }
            "/changes" => match arg {
                Some("expand" | "collapse") => {
                    let review = self
                        .review
                        .as_mut()
                        .context("No applied agent changes to review")?;
                    review.expanded = arg == Some("expand");
                    self.follow_editor = true;
                }
                Some("next") => self.select_next_change(),
                Some("prev") => self.select_previous_change(),
                Some("keep") => self.accept_current_change(),
                Some("reject" | "undo") => self.reject_current_change(),
                Some("keep-all") => self.keep_all_changes(),
                Some("reject-all" | "undo-all") => self.reject_proposal(),
                _ => bail!(
                    "Usage: /changes next|prev|keep|undo|keep-all|undo-all|expand|collapse (reject aliases undo)"
                ),
            },
            "/attach" => {
                if arg == Some("clear") {
                    self.attachment = None;
                } else {
                    let range = if arg == Some("document") {
                        0..self.document.text.len()
                    } else {
                        self.document
                            .selection()
                            .context("Select editor text first, or use /attach document")?
                    };
                    self.attachment = Some(Attachment {
                        revision: self.document.revision,
                        text: self.document.text[range.clone()].into(),
                        range,
                        label: if arg == Some("document") {
                            "document"
                        } else {
                            "selection"
                        }
                        .into(),
                    });
                }
                self.notify(
                    Level::Success,
                    if self.attachment.is_some() {
                        "Context snapshot attached"
                    } else {
                        "Context cleared"
                    },
                );
            }
            "/demo" | "/rewrite" => {
                if self.busy() {
                    bail!("Cancel the current agent before creating a mock proposal");
                }
                if self.proposal.is_some() || self.review.is_some() {
                    bail!("Resolve the current proposal first");
                }
                let range = if let Some(a) = &self.attachment {
                    if a.revision != self.document.revision {
                        bail!("Attached context is stale; reattach current text");
                    }
                    a.range.clone()
                } else {
                    self.document
                        .selection()
                        .unwrap_or(0..self.document.text.len())
                };
                let original = self.document.text[range.clone()].to_owned();
                let replacement = if args[0] == "/demo" {
                    original.to_uppercase()
                } else {
                    args.get(1..)
                        .filter(|a| !a.is_empty())
                        .context("Usage: /rewrite <replacement text>")?
                        .join(" ")
                };
                if original == replacement {
                    bail!("Mock proposal has no changes");
                }
                self.proposal = Some(Proposal::new(
                    true,
                    self.document.revision,
                    range,
                    original,
                    replacement,
                ));
                self.editor_scroll = 0;
                self.notify(
                    Level::Info,
                    "Mock changes ready · Alt+[ / Alt+] navigate · Ctrl+Enter keeps · Ctrl+Backspace rejects",
                );
            }
            "/find" => {
                let needle = args
                    .get(1..)
                    .filter(|a| !a.is_empty())
                    .context("Usage: /find <text>")?
                    .join(" ");
                if needle.is_empty() {
                    bail!("Search cannot be empty");
                }
                let start = self.document.cursor;
                let pos = self.document.text[start..]
                    .find(&needle)
                    .map(|i| start + i)
                    .or_else(|| self.document.text[..start].find(&needle))
                    .context("Text not found")?;
                self.document.move_to(pos, false);
                self.document.move_to(pos + needle.len(), true);
                self.focus = Focus::Editor;
                self.follow_editor = true;
            }
            "/replace" => {
                if args.len() != 3 || args[1].is_empty() {
                    bail!("Usage: /replace <old> <new> (quote spaces)");
                }
                self.discard_proposal_for_manual_edit();
                let result = self.document.text.replace(&args[1], &args[2]);
                self.document.replace(0..self.document.text.len(), &result);
                self.follow_editor = true;
                self.notify(Level::Success, "Replace-all complete; Ctrl+Z undoes it");
            }
            "/git" => {
                use crate::git::Operation;
                match args.get(1).map(String::as_str) {
                    None => self.show_git(),
                    Some("refresh") => self.refresh_git_status(),
                    Some("fetch") => self.start_git(Operation::Fetch),
                    Some("pull") => self.start_git(Operation::Pull),
                    Some("push") => self.git_control(2),
                    Some("sync") => self.start_git(Operation::Sync),
                    Some("branches") => self.git_branches_menu(),
                    Some("commit") => self.git_commit(),
                    _ => bail!("Usage: /git [refresh|fetch|pull|push|sync|branches|commit]"),
                }
            }
            "/keys" => {
                let mut text = format!(
                    "Profile: {}\n\n## Global and tab bindings\n| Action | Keybinding | Description |\n|---|---|---|\n| next_pane | Tab | Switch between editor and chat. |
| close current tab | Ctrl+W | Close the active tab with confirmation for dirty or pending work. |
| toggle bot sidebar | Ctrl+Shift+B / `/bot` | Show/focus or hide the bot pane without cancelling its work. |
| sidebar buttons | Files top-right « / Bot top-left » | Click to collapse; padded rails show the reverse arrow to expand. Collapsed Bot shows the current tab's agent status at the bottom, above document status and messages. |
| toggle file sidebar | Ctrl+\\ | Show or hide the launch-directory file tree. |
| show Git sidebar | Ctrl+Shift+G / `/git` | Show source control and focus changed files. |
| sidebar focus area | F6 | Cycle sidebar tabs, list, Git composer and bottom controls. |
| show file sidebar | Ctrl+Shift+E | Show and focus the launch-directory file tree. |\n| sidebar collapse / parent | Left / Backspace | Collapse a folder or select its parent within the launch-rooted tree. |\n| previous/next agent mode | Shift+Tab | Cycle agent/mode pairs. |\n| next agent mode | Ctrl+G | Cycle modes for the current agent. |\n| save | Ctrl+S | Save the active document. |\n| quit | Ctrl+Q | Exit safely. |\n| next tab | Ctrl+Tab / Ctrl+PageDown | Select the next tab. |\n| previous tab | Ctrl+Shift+Tab / Ctrl+PageUp | Select the previous tab. |\n| previous active tab | Alt+0 | Return to the previously active tab. |\n| select tab 1–8 | Alt+1–Alt+8 | Select a numbered tab. |\n| select last tab | Alt+9 | Select the last tab. |\n| new tab | Ctrl+T | Create a new unnamed tab. |\n| close tab | × / `/tab close [number]` | Close a tab with confirmation when needed. |\n\n## Chat bindings\n| Action | Keybinding | Description |\n|---|---|---|\n| submit | Enter | Submit the composer. |\n| newline | Ctrl+J / Shift+Enter | Insert a newline in the composer. |\n| line start/end | Ctrl+A / Ctrl+E | Move to logical line boundaries. |\n| delete to end | Ctrl+K | Delete from cursor to line end. |\n| complete command | Tab | Complete a slash command without submitting. |\n| select prompt | Shift+Arrows / mouse drag | Extend or create prompt text selection. |\n| select all | Ctrl+Shift+A | Select all prompt text or clicked message text. |\n\n## Resolved editor profile: {}\n| Action | Keybinding | Description |\n",
                    self.config.keybindings,
                    self.config.keybindings
                );
                let mut resolved = self.bindings.editor.iter().collect::<Vec<_>>();
                resolved.sort_by(|(left_key, left_action), (right_key, right_action)| {
                    left_action.cmp(right_action).then_with(|| left_key.cmp(right_key))
                });
                for (key, action) in resolved {
                    text.push_str(&format!(
                        "| `{}` | `{}` | {} |\n",
                        action,
                        key,
                        Bindings::action_description(action)
                    ));
                }
                text.push_str("\n## Available YAML actions\n| Action | Description |\n|---|---|\n");
                for (action, description) in Bindings::available_actions() {
                    text.push_str(&format!("| `{action}` | {description} |\n"));
                }
                text.push_str("\n## File sidebar bindings (both profiles; sidebar focus only)\n| Action | Keybinding | Description |\n|---|---|---|\n");
                for (action, key, description) in crate::explorer::KEYS {
                    text.push_str(&format!("| {action} | {key} | {description} |\n"));
                }
                text.push_str("\n## Git sidebar bindings (both profiles; context-specific)\n| Action | Keybinding | Description |\n|---|---|---|\n");
                for (action, key, description) in crate::git::KEYS {
                    text.push_str(&format!("| {action} | {key} | {description} |\n"));
                }
                self.message("keys", text);
            }
            "/version" => self.message("version", concat!("qued ", env!("CARGO_PKG_VERSION"))),
            "/help" => self.message(
                "help",
                COMMANDS
                    .iter()
                    .map(|(c, d)| format!("{c} — {d}"))
                    .collect::<Vec<_>>()
                    .join("\n"),
            ),
            _ => bail!("Unknown command; use /help"),
        }
        Ok(())
    }

    fn connect_command(&mut self, args: &[String]) -> Result<()> {
        if self.busy() || self.live.discovery.is_some() {
            bail!("Cancel or wait for the current provider operation first");
        }
        if args.get(1).is_some_and(|arg| arg == "delete") {
            let id = args.get(2).context("Usage: /connect delete <provider>")?;
            let provider = self
                .config
                .providers
                .remove(id)
                .context("Unknown provider")?;
            let previous_model = self.config.model.clone();
            if self.config.model.starts_with(&format!("{id}::")) {
                self.config.model = "mock".into();
            }
            if let Err(error) = self.config.save() {
                self.config.providers.insert(id.clone(), provider);
                self.config.model = previous_model;
                return Err(error);
            }
            crate::credentials::delete(&provider.credential)?;
            self.notify(
                Level::Success,
                format!("Provider {id} and its saved credential were removed"),
            );
            return Ok(());
        }
        self.connect = Some(ConnectWizard {
            step: ConnectStep::Provider,
            input: String::new(),
            provider_id: String::new(),
            name: String::new(),
            endpoint: String::new(),
            protocol: "openai_compatible".into(),
            credential: Credential::default(),
            secret: String::new(),
            provider_selected: 0,
            credential_selected: 0,
        });
        Ok(())
    }

    pub fn open_model_picker(&mut self) {
        let models = self.model_choices();
        self.model_picker = Some(ModelPicker {
            all_models: models.clone(),
            models,
            query: String::new(),
            selected: 0,
            scroll: 0,
            refreshing: false,
        });
        if let Err(error) = self.refresh_provider_models() {
            self.notify(
                Level::Warning,
                format!("Could not refresh provider models: {error:#}"),
            );
        }
    }

    fn model_choices(&self) -> Vec<String> {
        let mut models = vec!["mock".to_owned()];
        models.extend(self.config.models.iter().filter(|m| *m != "mock").cloned());
        for (id, provider) in &self.config.providers {
            models.extend(provider.models.iter().map(|model| format!("{id}::{model}")));
        }
        models.sort();
        models.dedup();
        if let Some(index) = models.iter().position(|model| model == &self.config.model) {
            models.swap(0, index);
        }
        models
    }

    pub(crate) fn refresh_open_model_picker(&mut self) {
        let Some(picker) = self.model_picker.as_ref() else {
            return;
        };
        let selected = picker.models.get(picker.selected).cloned();
        let previous_index = picker.selected;
        let query = picker.query.clone();
        let models = self.model_choices();
        let filtered_models = filter_models(&models, &query);
        let selected = selected
            .and_then(|selected| filtered_models.iter().position(|model| model == &selected))
            .unwrap_or_else(|| previous_index.min(filtered_models.len().saturating_sub(1)));
        self.model_picker = Some(ModelPicker {
            all_models: models,
            models: filtered_models,
            query,
            selected,
            scroll: 0,
            refreshing: false,
        });
    }

    fn model_picker_key(&mut self, key: KeyEvent) {
        let Some(picker) = self.model_picker.as_mut() else {
            return;
        };
        match key.code {
            KeyCode::Esc => self.model_picker = None,
            KeyCode::Up => picker.selected = picker.selected.saturating_sub(1),
            KeyCode::Down => {
                picker.selected = (picker.selected + 1).min(picker.models.len().saturating_sub(1))
            }
            KeyCode::Backspace => {
                picker.query.pop();
                picker.models = filter_models(&picker.all_models, &picker.query);
                picker.selected = 0;
                picker.scroll = 0;
            }
            KeyCode::Char(c)
                if !key
                    .modifiers
                    .intersects(KeyModifiers::CONTROL | KeyModifiers::ALT) =>
            {
                picker.query.push(c);
                picker.models = filter_models(&picker.all_models, &picker.query);
                picker.selected = 0;
                picker.scroll = 0;
            }
            KeyCode::Enter => {
                let Some(model) = picker.models.get(picker.selected).cloned() else {
                    return;
                };
                self.model_picker = None;
                if let Err(error) = self.select_model(model) {
                    self.notify(Level::Error, format!("Could not remember model: {error:#}"));
                }
            }
            _ => {}
        }
    }

    fn select_model(&mut self, model: String) -> Result<()> {
        let previous = std::mem::replace(&mut self.config.model, model.clone());
        self.ui_state.last_model = Some(model.clone());
        let save_result = match self.live.store.as_ref() {
            Some(store) => store.save_ui_state(&self.ui_state),
            None => Ok(()),
        };
        if let Err(error) = save_result {
            self.config.model = previous;
            self.ui_state.last_model = Some(self.config.model.clone());
            return Err(error);
        }
        self.notify(
            Level::Success,
            format!("Model selected and remembered: {model}"),
        );
        Ok(())
    }

    fn agent_picker_key(&mut self, key: KeyEvent) {
        let Some(selected) = self.agent_picker.as_mut() else {
            return;
        };
        match key.code {
            KeyCode::Esc => self.agent_picker = None,
            KeyCode::Up => *selected = selected.saturating_sub(1),
            KeyCode::Down => *selected = (*selected + 1).min(self.agents.len().saturating_sub(1)),
            KeyCode::Enter => {
                let index = *selected;
                self.select_agent_picker_at(index);
            }
            _ => {}
        }
    }

    fn recovery_picker_key(&mut self, key: KeyEvent) {
        let Some(picker) = self.recovery_picker.as_mut() else {
            return;
        };
        match key.code {
            KeyCode::Esc => self.recovery_picker = None,
            KeyCode::Up => picker.selected = picker.selected.saturating_sub(1),
            KeyCode::Down => {
                picker.selected = (picker.selected + 1).min(picker.entries.len().saturating_sub(1))
            }
            KeyCode::Enter => {
                let selected = picker.selected;
                self.select_recovery_picker_at(selected);
            }
            _ => {}
        }
    }

    fn select_recovery_picker_at(&mut self, selected: usize) {
        let Some(entry) = self
            .recovery_picker
            .as_ref()
            .and_then(|p| p.entries.get(selected))
        else {
            return;
        };
        let id = entry.id.clone();
        self.recovery_picker = None;
        self.popup_choice_area = Rect::default();
        self.request(Pending::Recover(id));
    }

    fn select_agent_picker_at(&mut self, selected: usize) {
        if self.agent_picker.is_none() || selected >= self.agents.len() {
            return;
        }
        if let Err(error) = self.select_agent(selected) {
            self.notify(Level::Error, format!("Could not remember agent: {error:#}"));
        } else {
            self.agent_picker = None;
        }
    }

    fn select_agent(&mut self, index: usize) -> Result<()> {
        let name = self.remember_agent_selection(index, None)?;
        self.notify(
            Level::Success,
            format!("Agent selected and remembered: {name}"),
        );
        Ok(())
    }

    /// Persist an agent/mode pair atomically; failed saves leave both unchanged.
    fn remember_agent_selection(
        &mut self,
        index: usize,
        mode: Option<AgentMode>,
    ) -> Result<String> {
        let name = self
            .agents
            .get(index)
            .context("Unknown agent")?
            .name
            .clone();
        let previous_agent_modes = self.config.agent_modes.clone();
        let previous_ui_agent_modes = self.ui_state.agent_modes.clone();
        let previous_last_agent = self.ui_state.last_agent.clone();
        let previous_agent = self.config.agent.clone();
        if let Some(mode) = mode {
            self.config.agent_modes.insert(name.clone(), mode);
            self.ui_state.agent_modes.insert(name.clone(), mode);
        }
        self.ui_state.last_agent = Some(name.clone());
        let save_result = match self.live.store.as_ref() {
            Some(store) => store.save_ui_state(&self.ui_state),
            None => Ok(()),
        };
        if let Err(error) = save_result {
            self.config.agent_modes = previous_agent_modes;
            self.ui_state.agent_modes = previous_ui_agent_modes;
            self.ui_state.last_agent = previous_last_agent;
            self.config.agent = previous_agent;
            return Err(error);
        }
        self.config.agent = name.clone();
        self.agent = index;
        Ok(name)
    }

    pub fn agent_mode(&self) -> AgentMode {
        self.config
            .agent_modes
            .get(&self.agents[self.agent].name)
            .copied()
            .unwrap_or_default()
    }

    fn select_agent_mode(&mut self, mode: AgentMode) -> Result<()> {
        self.select_agent_with_mode(self.agent, mode)
    }

    fn select_agent_with_mode(&mut self, index: usize, mode: AgentMode) -> Result<()> {
        let name = self.remember_agent_selection(index, Some(mode))?;
        self.notify(
            Level::Success,
            format!(
                "{} mode selected and remembered for {name}{}",
                mode.label(),
                if mode == AgentMode::Agent {
                    " · live edits apply and save before Keep/Undo review"
                } else {
                    " · read-only"
                }
            ),
        );
        Ok(())
    }

    fn toggle_agent_mode(&mut self) -> Result<()> {
        self.select_agent_mode(self.agent_mode().next())
    }

    fn rotate_agent_mode(&mut self) -> Result<()> {
        let current = self.agents.get(self.agent).context("No selected agent")?;
        let mode = self
            .config
            .agent_modes
            .get(&current.name)
            .copied()
            .unwrap_or_default();
        let next_mode = mode.next();
        let next_agent = if next_mode == AgentMode::ALL[0] {
            (self.agent + 1) % self.agents.len()
        } else {
            self.agent
        };
        // On an agent boundary start at the first mode, not its remembered mode.
        self.select_agent_with_mode(next_agent, next_mode)
    }

    fn connect_key(&mut self, key: KeyEvent) {
        if key.code == KeyCode::Esc {
            if let Some(mut wizard) = self.connect.take() {
                wizard.secret.clear();
            }
            self.notify(Level::Info, "Provider setup cancelled");
            return;
        }
        let Some(wizard) = self.connect.as_mut() else {
            return;
        };
        match wizard.step {
            ConnectStep::Provider => match key.code {
                KeyCode::Up => {
                    wizard.provider_selected = wizard.provider_selected.saturating_sub(1)
                }
                KeyCode::Down => {
                    wizard.provider_selected =
                        (wizard.provider_selected + 1).min(CONNECT_PROVIDER_NAMES.len() - 1)
                }
                KeyCode::Enter => self.select_connect_provider(),
                KeyCode::Char('o') => self.select_connect_provider_at(0),
                KeyCode::Char('a') => self.select_connect_provider_at(1),
                KeyCode::Char('g') => self.select_connect_provider_at(2),
                KeyCode::Char('r') => self.select_connect_provider_at(3),
                KeyCode::Char('c') => self.select_connect_provider_at(4),
                _ => {}
            },
            ConnectStep::Credential => match key.code {
                KeyCode::Up => {
                    wizard.credential_selected = wizard.credential_selected.saturating_sub(1)
                }
                KeyCode::Down => {
                    wizard.credential_selected =
                        (wizard.credential_selected + 1).min(CONNECT_CREDENTIAL_NAMES.len() - 1)
                }
                KeyCode::Enter => self.select_connect_credential(),
                KeyCode::Char('e') => self.select_connect_credential_at(0),
                KeyCode::Char('f') => self.select_connect_credential_at(1),
                _ => {}
            },
            ConnectStep::PlaintextConfirm => match key.code {
                KeyCode::Char('y') => wizard.step = ConnectStep::SecretFile,
                KeyCode::Char('n') => wizard.step = ConnectStep::Credential,
                KeyCode::Up => self.popup_selected = self.popup_selected.saturating_sub(1),
                KeyCode::Down => self.popup_selected = (self.popup_selected + 1).min(1),
                KeyCode::Enter if self.popup_selected == 0 => wizard.step = ConnectStep::SecretFile,
                KeyCode::Enter => wizard.step = ConnectStep::Credential,
                _ => {}
            },
            _ => match key.code {
                KeyCode::Backspace => {
                    let target = if matches!(wizard.step, ConnectStep::SecretFile) {
                        &mut wizard.secret
                    } else {
                        &mut wizard.input
                    };
                    target.pop();
                }
                KeyCode::Enter => self.advance_connect(),
                KeyCode::Char(c)
                    if !key
                        .modifiers
                        .intersects(KeyModifiers::CONTROL | KeyModifiers::ALT) =>
                {
                    let target = if matches!(wizard.step, ConnectStep::SecretFile) {
                        &mut wizard.secret
                    } else {
                        &mut wizard.input
                    };
                    if target.len() < 2048 {
                        target.push(c);
                    }
                }
                _ => {}
            },
        }
    }

    fn select_connect_provider(&mut self) {
        let selected = self
            .connect
            .as_ref()
            .map(|wizard| wizard.provider_selected)
            .unwrap_or_default();
        self.select_connect_provider_at(selected);
    }

    fn select_connect_provider_at(&mut self, selected: usize) {
        let Some(wizard) = self.connect.as_mut() else {
            return;
        };
        wizard.provider_selected = selected.min(CONNECT_PROVIDER_NAMES.len() - 1);
        match wizard.provider_selected {
            0 => {
                wizard.provider_id = "openai".into();
                wizard.name = "OpenAI".into();
                wizard.endpoint = "https://api.openai.com/v1/".into();
                wizard.protocol = "openai".into();
                wizard.step = ConnectStep::Credential;
            }
            1 => {
                wizard.provider_id = "anthropic".into();
                wizard.name = "Anthropic".into();
                wizard.endpoint = "https://api.anthropic.com/".into();
                wizard.protocol = "anthropic".into();
                wizard.step = ConnectStep::Credential;
            }
            2 => {
                wizard.provider_id = "gemini".into();
                wizard.name = "Google Gemini".into();
                wizard.endpoint = "https://generativelanguage.googleapis.com/v1beta/".into();
                wizard.protocol = "gemini".into();
                wizard.step = ConnectStep::Credential;
            }
            3 => {
                wizard.provider_id = "openrouter".into();
                wizard.name = "OpenRouter".into();
                wizard.endpoint = "https://openrouter.ai/api/v1/".into();
                wizard.protocol = "openrouter".into();
                wizard.step = ConnectStep::Credential;
            }
            _ => wizard.step = ConnectStep::Id,
        }
    }

    fn select_connect_credential(&mut self) {
        let selected = self
            .connect
            .as_ref()
            .map(|wizard| wizard.credential_selected)
            .unwrap_or_default();
        self.select_connect_credential_at(selected);
    }

    fn select_connect_credential_at(&mut self, selected: usize) {
        let Some(wizard) = self.connect.as_mut() else {
            return;
        };
        wizard.credential_selected = selected.min(CONNECT_CREDENTIAL_NAMES.len() - 1);
        wizard.step = match wizard.credential_selected {
            0 => ConnectStep::Env,
            _ => {
                self.popup_selected = 0;
                ConnectStep::PlaintextConfirm
            }
        };
    }

    fn advance_connect(&mut self) {
        let result = (|| -> Result<bool> {
            let wizard = self.connect.as_mut().context("No provider setup")?;
            match wizard.step {
                ConnectStep::Id => {
                    let id = wizard.input.trim();
                    if id.is_empty()
                        || id.len() > 64
                        || !id
                            .chars()
                            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_'))
                    {
                        bail!("Use letters, numbers, '-' or '_' for the provider ID");
                    }
                    if self.config.providers.contains_key(id) {
                        bail!("That provider ID already exists");
                    }
                    wizard.provider_id = id.into();
                    wizard.input.clear();
                    wizard.step = ConnectStep::Name;
                }
                ConnectStep::Name => {
                    wizard.name = wizard.input.trim().to_owned();
                    if wizard.name.is_empty() {
                        bail!("Provider name cannot be empty");
                    }
                    wizard.input.clear();
                    wizard.step = ConnectStep::Endpoint;
                }
                ConnectStep::Endpoint => {
                    wizard.endpoint = crate::provider::normalize_endpoint(wizard.input.trim())?;
                    wizard.input.clear();
                    wizard.step = ConnectStep::Credential;
                }
                ConnectStep::Env => {
                    let env = wizard.input.trim();
                    if env.is_empty()
                        || !env
                            .chars()
                            .all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == '_')
                    {
                        bail!("Use an uppercase environment variable name such as OPENAI_API_KEY");
                    }
                    wizard.credential.env = Some(env.into());
                    return Ok(true);
                }
                ConnectStep::SecretFile => {
                    if wizard.secret.is_empty() {
                        bail!("API key cannot be empty");
                    }
                    return Ok(true);
                }
                _ => {}
            }
            Ok(false)
        })();
        match result {
            Ok(true) => self.finish_connect(),
            Ok(false) => {}
            Err(error) => self.notify(Level::Error, format!("{error:#}")),
        }
    }

    fn finish_connect(&mut self) {
        let result = (|| -> Result<String> {
            let mut wizard = self.connect.take().context("No provider setup")?;
            let id = wizard.provider_id.clone();
            if self.config.providers.contains_key(&id) {
                bail!("Provider {id} already exists; use /connect delete {id} first");
            }
            if matches!(wizard.step, ConnectStep::SecretFile) {
                let secret = secrecy::SecretString::from(std::mem::take(&mut wizard.secret));
                crate::credentials::save_file(&id, &secret)?;
                wizard.credential.file = Some(id.clone());
            }
            let provider = Provider {
                name: std::mem::take(&mut wizard.name),
                protocol: std::mem::take(&mut wizard.protocol),
                base_url: crate::provider::normalize_endpoint(&wizard.endpoint)?,
                credential: std::mem::take(&mut wizard.credential),
                models: vec![],
            };
            self.config.providers.insert(id.clone(), provider);
            if let Err(error) = self.config.save() {
                if let Some(provider) = self.config.providers.remove(&id) {
                    let _ = crate::credentials::delete(&provider.credential);
                }
                bail!("Could not save provider: {error:#}");
            }
            self.discover_provider(id.clone())?;
            Ok(id)
        })();
        if let Err(error) = result {
            self.notify(Level::Error, format!("Provider setup failed: {error:#}"));
        }
    }

    pub fn accept_proposal(&mut self) {
        if self.review.take().is_some() {
            self.notify(
                Level::Success,
                "Agent changes kept; already applied and saved",
            );
            return;
        }
        let Some(p) = self.proposal.take() else {
            return;
        };
        if p.revision != self.document.revision
            || self.document.text.get(p.range.clone()) != Some(p.original.as_str())
        {
            self.notify(
                Level::Error,
                "Proposal is stale; regenerate it. Document unchanged.",
            );
        } else {
            let replacement = p.included_replacement();
            if replacement == p.original {
                self.notify(Level::Info, "No included changes; document unchanged");
                self.editor_scroll = 0;
                self.follow_editor = true;
                return;
            }
            self.document.replace(p.range, &replacement);
            self.attachment = None;
            self.notify(
                Level::Success,
                "Proposal accepted (not saved); Ctrl+Z undoes it",
            );
        }
        self.editor_scroll = 0;
        self.follow_editor = true;
    }

    fn change_review_key(&mut self, key: KeyEvent) -> bool {
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        let alt = key.modifiers.contains(KeyModifiers::ALT);
        match key.code {
            KeyCode::Char(']') if alt => self.select_next_change(),
            KeyCode::Char('[') if alt => self.select_previous_change(),
            KeyCode::Enter if ctrl => self.accept_current_change(),
            KeyCode::Backspace if ctrl => self.reject_current_change(),
            _ => return false,
        }
        true
    }

    fn select_next_change(&mut self) {
        if let Some(review) = &mut self.review {
            if let Some(index) = (1..=review.hunks.len())
                .map(|step| (review.active + step) % review.hunks.len())
                .find(|&index| !review.hunks[index].resolved)
            {
                review.active = index;
            } else {
                return;
            }
            let range = review.hunks[review.active].range.clone();
            self.document.move_to(range.start, false);
            self.focus = Focus::Editor;
            self.follow_editor = true;
            return;
        }
        let selected = if let Some(proposal) = &mut self.proposal {
            proposal.active_hunk = (proposal.active_hunk + 1) % proposal.hunks.len().max(1);
            Some((proposal.active_hunk + 1, proposal.hunks.len()))
        } else {
            None
        };
        if let Some((active, total)) = selected {
            self.focus = Focus::Editor;
            self.follow_editor = true;
            self.notify(
                Level::Info,
                format!(
                    "Change {} of {} · Ctrl+Enter keep · Ctrl+Backspace reject",
                    active, total
                ),
            );
        }
    }

    fn select_previous_change(&mut self) {
        if let Some(review) = &mut self.review {
            let len = review.hunks.len();
            if let Some(index) = (1..=len)
                .map(|step| (review.active + len - step) % len)
                .find(|&index| !review.hunks[index].resolved)
            {
                review.active = index;
            } else {
                return;
            }
            self.document
                .move_to(review.hunks[review.active].range.start, false);
            self.focus = Focus::Editor;
            self.follow_editor = true;
            return;
        }
        let selected = if let Some(proposal) = &mut self.proposal {
            proposal.active_hunk = proposal
                .active_hunk
                .checked_sub(1)
                .unwrap_or_else(|| proposal.hunks.len().saturating_sub(1));
            Some((proposal.active_hunk + 1, proposal.hunks.len()))
        } else {
            None
        };
        if let Some((active, total)) = selected {
            self.focus = Focus::Editor;
            self.follow_editor = true;
            self.notify(
                Level::Info,
                format!(
                    "Change {} of {} · Ctrl+Enter keep · Ctrl+Backspace reject",
                    active, total
                ),
            );
        }
    }

    fn accept_current_change(&mut self) {
        self.resolve_current_change(true);
    }

    fn reject_current_change(&mut self) {
        self.resolve_current_change(false);
    }

    fn resolve_current_change(&mut self, included: bool) {
        if self.review.is_some() {
            self.resolve_applied_changes(included, false);
            return;
        }
        let complete = if let Some(proposal) = &mut self.proposal {
            if let Some(hunk) = proposal.hunks.get_mut(proposal.active_hunk) {
                hunk.included = included;
                hunk.resolved = true;
            }
            if let Some(next) = proposal.hunks.iter().position(|hunk| !hunk.resolved) {
                proposal.active_hunk = next;
            }
            proposal.hunks.iter().all(|hunk| hunk.resolved)
        } else {
            false
        };
        if complete {
            self.accept_proposal();
        } else if let Some(proposal) = &self.proposal {
            let remaining = proposal.hunks.iter().filter(|hunk| !hunk.resolved).count();
            self.notify(
                Level::Info,
                format!("Change resolved · {remaining} remaining"),
            );
        }
    }

    fn keep_all_changes(&mut self) {
        if self.review.is_some() {
            self.resolve_applied_changes(true, true);
            return;
        }
        if let Some(proposal) = &mut self.proposal {
            for hunk in &mut proposal.hunks {
                hunk.included = true;
                hunk.resolved = true;
            }
        }
        self.accept_proposal();
    }

    fn reject_proposal(&mut self) {
        if self.review.is_some() {
            self.resolve_applied_changes(false, true);
            return;
        }
        self.proposal = None;
        self.follow_editor = true;
        self.notify(
            Level::Info,
            "All agent changes rejected; document unchanged",
        );
    }

    fn discard_proposal_for_manual_edit(&mut self) {
        if self.proposal.take().is_some() {
            self.notify(
                Level::Warning,
                "Agent change review closed because the document was edited; your edit was preserved",
            );
        }
    }

    pub fn sync_review(&mut self) {
        if let Some(review) = &mut self.review {
            let pending = review.pending();
            review.sync(&self.document.text);
            if review.pending() < pending {
                self.notify(Level::Warning,
                    "Manually edited agent changes protected from review Undo; other changes remain reviewable");
            }
        }
    }

    fn resolve_applied_changes(&mut self, keep: bool, all: bool) {
        // Approval saves the actual live buffer, including the user's adjustments.
        // Do this before syncing/resolving review so a failed save leaves it intact.
        if keep
            && self.review.is_some()
            && let Err(error) = self.document.save(None)
        {
            self.notify(
                Level::Error,
                format!("Changes not kept; could not save: {error:#}"),
            );
            return;
        }
        self.sync_review();
        let Some(review) = &self.review else {
            return;
        };
        let indices = review
            .hunks
            .iter()
            .enumerate()
            .filter(|(i, h)| !h.resolved && (all || *i == review.active))
            .map(|(i, _)| i)
            .collect::<Vec<_>>();
        if indices.is_empty() {
            if review.pending() == 0 {
                self.review = None;
            }
            self.notify(
                if keep { Level::Success } else { Level::Info },
                if keep {
                    "Changes kept · manual adjustments saved"
                } else {
                    "No pending changes here; manual edits are preserved"
                },
            );
            return;
        }
        if !keep {
            let mut text = self.document.text.clone();
            for &index in indices.iter().rev() {
                let h = &review.hunks[index];
                if text.get(h.range.clone()) != Some(h.replacement.as_str()) {
                    self.notify(Level::Error, "Change no longer matches; Undo refused");
                    return;
                }
                text.replace_range(h.range.clone(), &h.original);
            }
            let len = self.document.text.len();
            if let Err(error) = self.document.replace_and_save(0..len, &text) {
                self.notify(
                    Level::Error,
                    format!("Undo not applied; could not save: {error:#}"),
                );
                return;
            }
        }
        let review = self.review.as_mut().unwrap();
        for index in indices {
            review.hunks[index].resolved = true;
        }
        // Rebase other edits after the reverted ranges; resolved changes cannot be undone again.
        review.sync(&self.document.text);
        review.advance();
        let remaining = review.pending();
        if remaining == 0 {
            self.review = None;
        } else if let Some(h) = review.hunks.get(review.active) {
            self.document.move_to(h.range.start, false);
        }
        self.follow_editor = true;
        self.notify(
            Level::Success,
            format!(
                "Changes {} · {remaining} pending · already saved{}",
                if keep { "kept" } else { "undone" },
                if self.document.is_temporary() {
                    "; private temporary file; Ctrl+S chooses a filename"
                } else {
                    ""
                }
            ),
        );
    }

    fn save(&mut self, path: Option<&Path>) {
        if self.git.diff.is_some() {
            self.notify(
                Level::Warning,
                "Diff tabs are read-only; Enter opens the editable file",
            );
            return;
        }
        if let Err(e) = self.request_save(path) {
            self.notify(Level::Error, format!("{e:#}"));
        }
    }

    fn request_save(&mut self, path: Option<&Path>) -> Result<()> {
        if path.is_none() && self.document.path.is_none() {
            self.save_prompt = Some(SavePrompt {
                input: String::new(),
                cursor: 0,
                error: None,
            });
            self.notify(Level::Info, "Enter a filename to save; Esc cancels");
        } else {
            match self.document.save(path) {
                Ok(()) => self.notify(Level::Success, "Saved"),
                Err(error) if format!("{error:#}").starts_with("File changed on disk") => {
                    let absolute_path = crate::document::absolute(
                        path.or(self.document.path.as_deref())
                            .context("Missing save path")?,
                    )?;
                    self.pending = Some(Pending::Overwrite {
                        path: absolute_path,
                        return_to_save_prompt: false,
                    });
                    self.popup_selected = 0;
                    self.notify(Level::Warning, "File changed on disk");
                }
                Err(error) => return Err(error),
            }
        }
        Ok(())
    }

    fn save_prompt_insert(&mut self, text: &str) {
        let prompt = self.save_prompt.as_mut().unwrap();
        let text = text.chars().filter(|c| !c.is_control()).collect::<String>();
        prompt.input.insert_str(prompt.cursor, &text);
        let end = prompt.cursor + text.len();
        prompt.cursor = prompt
            .input
            .grapheme_indices(true)
            .map(|(i, _)| i)
            .find(|i| *i >= end)
            .unwrap_or(prompt.input.len());
        prompt.error = None;
    }

    fn question_key(&mut self, key: KeyEvent) {
        use crate::questions::Action;
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        let shift = key.modifiers.contains(KeyModifiers::SHIFT);
        let alt = key.modifiers.contains(KeyModifiers::ALT);
        if alt && matches!(key.code, KeyCode::Left | KeyCode::Right) {
            self.resolve_question_action(if key.code == KeyCode::Left {
                Action::Previous
            } else {
                Action::Next
            });
            return;
        }
        if matches!(key.code, KeyCode::PageUp | KeyCode::PageDown) {
            self.question_scroll = self
                .question_scroll
                .saturating_add_signed(if key.code == KeyCode::PageUp { -8 } else { 8 });
            self.question_follow = false;
            return;
        }
        let editing = self.live.question.as_ref().unwrap().state.editing;
        if ctrl && key.code == KeyCode::Char('c') {
            let selected = if editing {
                self.live
                    .question
                    .as_ref()
                    .unwrap()
                    .state
                    .input()
                    .and_then(|input| input.selection().map(|range| input.text[range].to_owned()))
            } else {
                None
            };
            if let Some(text) = selected {
                self.clipboard = text;
            } else {
                self.cancel_live();
            }
            return;
        }
        self.question_follow = true;
        if key.code == KeyCode::BackTab || key.code == KeyCode::Tab {
            let state = &mut self.live.question.as_mut().unwrap().state;
            state.error = None;
            if state.editing {
                state.editing = false;
            } else {
                let count = state.actions().len();
                state.selected = if key.code == KeyCode::BackTab || shift {
                    (state.selected + count - 1) % count
                } else {
                    (state.selected + 1) % count
                };
            }
            return;
        }
        if editing {
            if key.code == KeyCode::Enter && !shift && !alt {
                self.resolve_question_action(Action::Next);
                return;
            }
            if ctrl && key.code == KeyCode::Char('j') || key.code == KeyCode::Enter && shift {
                self.live.question.as_mut().unwrap().state.insert("\n");
                return;
            }
            if ctrl && key.code == KeyCode::Char('v') {
                let clipboard = self.clipboard.clone();
                self.live
                    .question
                    .as_mut()
                    .unwrap()
                    .state
                    .insert(&clipboard);
                return;
            }
            if let KeyCode::Char(c) = key.code
                && !ctrl
                && !alt
            {
                self.live
                    .question
                    .as_mut()
                    .unwrap()
                    .state
                    .insert(&c.to_string());
                return;
            }
            let input_width = self
                .question_input_rows
                .first()
                .map(|(area, _)| usize::from(area.width))
                .unwrap_or(80)
                .max(1);
            self.live.question.as_mut().unwrap().state.error = None;
            let input = self
                .live
                .question
                .as_mut()
                .unwrap()
                .state
                .input_mut()
                .unwrap();
            match key.code {
                KeyCode::Left if ctrl => input.word_left(shift),
                KeyCode::Right if ctrl => input.word_right(shift),
                KeyCode::Left => input.left(shift),
                KeyCode::Right => input.right(shift),
                KeyCode::Up | KeyCode::Down => {
                    let rows = composer_rows(&input.text, input_width);
                    let current = rows
                        .iter()
                        .rposition(|row| row.start <= input.cursor)
                        .unwrap_or(0);
                    let column =
                        composer_display_width(&input.text[rows[current].start..input.cursor]);
                    let target = if key.code == KeyCode::Up {
                        current.saturating_sub(1)
                    } else {
                        (current + 1).min(rows.len() - 1)
                    };
                    input.move_to(
                        composer_position_at_display(&input.text, rows[target], column),
                        shift,
                    );
                }
                KeyCode::Char('a' | 'A') if ctrl && shift => {
                    input.move_to(0, false);
                    input.move_to(input.text.len(), true);
                }
                KeyCode::Home if ctrl => input.move_to(0, shift),
                KeyCode::End if ctrl => input.move_to(input.text.len(), shift),
                KeyCode::Home | KeyCode::Char('a') => {
                    input.move_to(input.line_start(input.line_column().0), shift)
                }
                KeyCode::End | KeyCode::Char('e') => {
                    let row = input.line_column().0;
                    input.move_to(input.line_start(row) + input.line(row).len(), shift);
                }
                KeyCode::Backspace => input.backspace(),
                KeyCode::Delete => input.delete(),
                KeyCode::Char('k') if ctrl => input.kill_line(),
                KeyCode::Char('z') if ctrl => input.undo(),
                KeyCode::Char('y') if ctrl => input.redo(),
                KeyCode::Char('x') if ctrl => {
                    if let Some(range) = input.selection() {
                        self.clipboard = input.text[range].to_owned();
                        input.insert("");
                    }
                }
                _ => {}
            }
        } else {
            let state = &mut self.live.question.as_mut().unwrap().state;
            match key.code {
                KeyCode::Up => state.move_selection(-1),
                KeyCode::Down => state.move_selection(1),
                KeyCode::Enter => {
                    let action = state.selected_action();
                    self.resolve_question_action(action);
                }
                KeyCode::Left => self.resolve_question_action(Action::Previous),
                KeyCode::Right => self.resolve_question_action(Action::Next),
                KeyCode::Char(c @ '1'..='4') if !ctrl && !alt => {
                    self.resolve_question_action(Action::Pick((c as u8 - b'1') as usize));
                }
                _ => {}
            }
        }
    }

    fn question_mouse(&mut self, event: MouseEvent) {
        match event.kind {
            MouseEventKind::ScrollUp | MouseEventKind::ScrollDown => {
                self.question_scroll = self.question_scroll.saturating_add_signed(
                    if event.kind == MouseEventKind::ScrollUp {
                        -3
                    } else {
                        3
                    },
                );
                self.question_follow = false;
            }
            MouseEventKind::Down(MouseButton::Left) | MouseEventKind::Drag(MouseButton::Left) => {
                if let Some((area, row)) = self
                    .question_input_rows
                    .iter()
                    .find(|(area, _)| area.contains((event.column, event.row).into()))
                    .copied()
                {
                    self.resolve_question_action(crate::questions::Action::Input);
                    if let Some(input) = self
                        .live
                        .question
                        .as_mut()
                        .and_then(|prompt| prompt.state.input_mut())
                    {
                        let position = composer_position_at_display(
                            &input.text,
                            row,
                            usize::from(event.column - area.x),
                        );
                        input.move_to(
                            position,
                            event.kind == MouseEventKind::Drag(MouseButton::Left)
                                || event.modifiers.contains(KeyModifiers::SHIFT),
                        );
                    }
                } else if event.kind == MouseEventKind::Down(MouseButton::Left)
                    && let Some((_, action)) = self
                        .question_buttons
                        .iter()
                        .find(|(area, _)| area.contains((event.column, event.row).into()))
                        .copied()
                {
                    self.resolve_question_action(action);
                }
            }
            _ => {}
        }
    }

    fn save_prompt_key(&mut self, key: KeyEvent) {
        match key.code {
            KeyCode::Esc => {
                self.save_prompt = None;
                self.notify(Level::Info, "Save cancelled");
            }
            KeyCode::Enter => {
                let input = self.save_prompt.as_ref().unwrap().input.clone();
                let result = if input.trim().is_empty() {
                    Err(anyhow::anyhow!("Enter a filename"))
                } else {
                    self.document.save(Some(&self.resolve(&input)))
                };
                match result {
                    Ok(()) => {
                        self.save_prompt = None;
                        self.notify(Level::Success, "Saved");
                        if let Some(operation) = self.pending.take() {
                            self.perform(operation);
                        }
                    }
                    Err(error) if format!("{error:#}").starts_with("File changed on disk") => {
                        self.save_prompt = None;
                        let path = self.resolve(&input);
                        let path = crate::document::absolute(&path).unwrap_or(path);
                        self.pending = Some(Pending::Overwrite {
                            path,
                            return_to_save_prompt: true,
                        });
                        self.popup_selected = 0;
                        self.notify(Level::Warning, "File changed on disk");
                    }
                    Err(error) => {
                        let error = format!("{error:#}");
                        self.save_prompt.as_mut().unwrap().error = Some(error.clone());
                        self.notify(Level::Error, error);
                    }
                }
            }
            KeyCode::Char(c)
                if !key
                    .modifiers
                    .intersects(KeyModifiers::CONTROL | KeyModifiers::ALT) =>
            {
                self.save_prompt_insert(&c.to_string());
            }
            _ => {
                let prompt = self.save_prompt.as_mut().unwrap();
                match key.code {
                    KeyCode::Left => prompt.cursor = previous(&prompt.input, prompt.cursor),
                    KeyCode::Right => prompt.cursor = next(&prompt.input, prompt.cursor),
                    KeyCode::Home => prompt.cursor = 0,
                    KeyCode::End => prompt.cursor = prompt.input.len(),
                    KeyCode::Backspace if prompt.cursor > 0 => {
                        let start = previous(&prompt.input, prompt.cursor);
                        prompt.input.replace_range(start..prompt.cursor, "");
                        prompt.cursor = start;
                        prompt.error = None;
                    }
                    KeyCode::Delete if prompt.cursor < prompt.input.len() => {
                        let end = next(&prompt.input, prompt.cursor);
                        prompt.input.replace_range(prompt.cursor..end, "");
                        prompt.error = None;
                    }
                    _ => {}
                }
            }
        }
    }
    pub(crate) fn request(&mut self, operation: Pending) {
        if matches!(operation, Pending::Quit) && self.git_mutating() {
            self.notify(Level::Warning, "Wait for the Git operation before quitting");
            return;
        }
        if self.document.dirty() || self.proposal.is_some() || self.review.is_some() || self.busy()
        {
            self.pending = Some(operation);
            self.popup_selected = 0;
        } else {
            self.perform(operation);
        }
    }
    fn confirm_key(&mut self, key: KeyEvent) {
        if matches!(self.pending, Some(Pending::Overwrite { .. })) {
            match key.code {
                KeyCode::Esc | KeyCode::Char('n') | KeyCode::Char('N') => {
                    self.pending = None;
                    self.notify(Level::Info, "Overwrite cancelled");
                }
                KeyCode::Up => self.popup_selected = self.popup_selected.saturating_sub(1),
                KeyCode::Down => self.popup_selected = (self.popup_selected + 1).min(2),
                KeyCode::Enter => self.confirm_choice(self.popup_selected),
                KeyCode::Char('y') | KeyCode::Char('Y') => self.confirm_choice(0),
                KeyCode::Char('s') | KeyCode::Char('S') => self.confirm_choice(2),
                _ => {}
            }
            return;
        }
        match key.code {
            KeyCode::Esc | KeyCode::Char('c') => self.pending = None,
            KeyCode::Up => self.popup_selected = self.popup_selected.saturating_sub(1),
            KeyCode::Down => self.popup_selected = (self.popup_selected + 1).min(2),
            KeyCode::Enter => self.confirm_choice(self.popup_selected),
            KeyCode::Char('d') => self.confirm_choice(1),
            KeyCode::Char('s') => self.confirm_choice(0),
            _ => {}
        }
    }

    fn confirm_choice(&mut self, choice: usize) {
        if let Some(Pending::Overwrite {
            path,
            return_to_save_prompt,
        }) = self.pending.clone()
        {
            match choice {
                0 => match self.document.overwrite(Some(&path)) {
                    Ok(()) => {
                        self.pending = None;
                        self.notify(Level::Success, "Saved; file overwritten");
                    }
                    Err(error) => self.notify(
                        Level::Error,
                        format!("Overwrite failed: {error:#}; Esc cancels"),
                    ),
                },
                1 => {
                    self.pending = None;
                    self.notify(Level::Info, "Overwrite cancelled");
                }
                2 => {
                    self.pending = None;
                    self.save_prompt = Some(SavePrompt {
                        input: if return_to_save_prompt {
                            path.to_string_lossy().into_owned()
                        } else {
                            String::new()
                        },
                        cursor: if return_to_save_prompt {
                            path.to_string_lossy().len()
                        } else {
                            0
                        },
                        error: None,
                    });
                    self.notify(Level::Info, "Enter a filename to save; Esc cancels");
                }
                _ => {}
            }
            return;
        }
        match choice {
            0 => {
                if let Some(Pending::CloseTab(index)) = self.pending
                    && index != self.active_tab
                    && let Some(tab) = self.tabs.get_mut(index)
                {
                    match tab.document.save(None) {
                        Ok(()) => {
                            if let Some(p) = self.pending.take() {
                                self.perform(p);
                            }
                        }
                        Err(e) => {
                            self.notify(Level::Error, format!("Save failed: {e:#}; Esc cancels"))
                        }
                    }
                    return;
                }
                if self.document.path.is_none() {
                    self.save(None);
                } else {
                    match self.document.save(None) {
                        Ok(()) => {
                            if let Some(p) = self.pending.take() {
                                self.perform(p);
                            }
                        }
                        Err(e) => {
                            self.notify(Level::Error, format!("Save failed: {e:#}; Esc cancels"))
                        }
                    }
                }
            }
            1 => {
                if let Some(p) = self.pending.take() {
                    self.perform(p);
                }
            }
            _ => self.pending = None,
        }
    }
    fn perform(&mut self, operation: Pending) {
        self.cancel_live();
        match operation {
            Pending::Quit => {
                self.review = None;
                self.quit = true;
            }
            Pending::Open(path) => match open_or_new(&path) {
                Ok(d) => {
                    self.save_active_tab();
                    let identity = d
                        .path
                        .as_ref()
                        .and_then(|path| absolute(path).ok())
                        .map(|path| path.to_string_lossy().to_string());
                    if let Some(identity) = identity
                        && let Some(index) = self.tabs.iter().position(|tab| {
                            tab.diff_key.is_none()
                                && tab
                                    .document
                                    .path
                                    .as_ref()
                                    .and_then(|path| absolute(path).ok())
                                    .is_some_and(|tab_path| tab_path.to_string_lossy() == identity)
                        })
                    {
                        self.restore_tab(index);
                        self.focus = Focus::Editor;
                        self.notify(Level::Success, "Existing document tab activated");
                        return;
                    }
                    self.acknowledge_active_bot_completion();
                    self.tabs[self.active_tab].diff = self.git.diff.take();
                    self.previous_tab = Some(self.active_tab);
                    self.tabs.push(Tab::new(d.clone()));
                    self.active_tab = self.tabs.len() - 1;
                    self.document = d;
                    self.review = None;
                    self.proposal = None;
                    self.attachment = None;
                    self.editor_scroll = 0;
                    self.editor_horizontal = 0;
                    self.follow_editor = true;
                    self.focus = Focus::Editor;
                    self.notify(Level::Success, "Document opened in new tab");
                }
                Err(e) => self.notify(Level::Error, format!("Cannot open: {e:#}")),
            },
            Pending::CloseTab(index) => self.close_tab_now(index),
            Pending::Overwrite { .. } => {}
            Pending::Recover(id) => {
                let result = self
                    .live
                    .store
                    .as_ref()
                    .context("Recovery storage unavailable")
                    .and_then(|s| s.recover(&id))
                    .and_then(Document::from_recovery);
                match result {
                    Ok(d) => {
                        self.tabs[self.active_tab].diff = self.git.diff.take();
                        self.save_active_tab();
                        self.acknowledge_active_bot_completion();
                        self.previous_tab = Some(self.active_tab);
                        self.tabs.push(Tab::new(d.clone()));
                        self.active_tab = self.tabs.len() - 1;
                        self.document = d;
                        self.review = None;
                        self.proposal = None;
                        self.attachment = None;
                        self.editor_scroll = 0;
                        self.editor_horizontal = 0;
                        self.follow_editor = true;
                        self.focus = Focus::Editor;
                        self.notify(
                            Level::Success,
                            "Recovery restored into editor only; review and save explicitly",
                        );
                    }
                    Err(e) => self.notify(Level::Error, format!("Recovery failed: {e:#}")),
                }
            }
        }
    }
    fn resolve(&self, value: &str) -> PathBuf {
        let path = if let Some(tail) = value.strip_prefix("~/") {
            std::env::var_os("HOME")
                .map(PathBuf::from)
                .unwrap_or_default()
                .join(tail)
        } else {
            PathBuf::from(value)
        };
        if path.is_absolute() {
            path
        } else {
            self.workspace.join(path)
        }
    }
    fn show_explorer(&mut self, path: PathBuf) -> Result<()> {
        let path = path.canonicalize()?;
        if !path.starts_with(&self.launch_root) {
            bail!("Path is outside the launch-root sidebar");
        }
        if self
            .explorer
            .as_ref()
            .is_none_or(|e| e.path != self.launch_root)
        {
            self.explorer = Some(Explorer::load_sidebar(self.launch_root.clone())?);
        }
        if path != self.launch_root {
            self.explorer.as_mut().unwrap().reveal(&path)?;
        }
        self.sidebar_visible = true;
        self.focus = Focus::Files;
        Ok(())
    }
    pub(crate) fn explorer_enter(&mut self) {
        let Some(entry) = self
            .explorer
            .as_ref()
            .and_then(|e| e.entries.get(e.selected))
        else {
            return;
        };
        let path = entry.path.clone();
        let directory = entry.directory;
        if directory {
            if let Err(e) = self.explorer.as_mut().unwrap().toggle() {
                self.notify(Level::Error, format!("{e:#}"));
            }
        } else {
            self.request(Pending::Open(path));
        }
    }

    pub fn refresh_git_status(&mut self) {
        self.start_git(crate::git::Operation::Refresh);
    }

    pub fn mouse(&mut self, event: MouseEvent) {
        self.save_active_tab();
        self.mouse_inner(event);
        self.save_active_tab();
    }

    fn mouse_inner(&mut self, event: MouseEvent) {
        if self.file_job.is_some() || self.git_worktree_busy() {
            return;
        }
        if self.live.question.is_some() && self.pending.is_none() && self.save_prompt.is_none() {
            self.question_mouse(event);
            return;
        }
        if self.save_prompt.is_some() {
            return;
        }
        if self.connect.is_some() {
            self.connect_mouse(event);
            return;
        }
        if self.pending.is_some() {
            if let Some(choice) = self.popup_mouse_choice(event) {
                self.popup_selected = choice.min(2);
                self.confirm_choice(self.popup_selected);
            }
            return;
        }
        if self.live.permission.is_some() {
            if let Some(choice) = self.popup_mouse_choice(event) {
                self.popup_selected = choice.min(3);
                self.resolve_permission_choice(self.popup_selected);
            }
            return;
        }
        if self.model_picker.is_some() {
            if let Some(choice) = self.popup_mouse_choice(event) {
                self.select_model_picker_at(choice);
            }
            return;
        }
        if self.agent_picker.is_some() {
            if let Some(choice) = self.popup_mouse_choice(event) {
                self.select_agent_picker_at(choice);
            }
            return;
        }
        if self.recovery_picker.is_some() {
            if let Some(choice) = self.popup_mouse_choice(event) {
                self.select_recovery_picker_at(choice);
            }
            return;
        }
        if self.file_prompt.is_some() {
            self.file_prompt_mouse(event);
            return;
        }
        if self.file_menu.is_some() {
            self.file_menu_mouse(event);
            return;
        }
        if self.git.menu.is_some() || self.git.branch_prompt.is_some() {
            self.git_popup_mouse(event);
            return;
        }
        if self.focus == Focus::Chat
            && !self.completions().is_empty()
            && let Some(choice) = self.popup_mouse_choice(event)
        {
            self.completion = choice.min(self.completions().len() - 1);
            self.complete();
            return;
        }
        let x = event.column;
        let y = event.row;
        if event.kind == MouseEventKind::Down(MouseButton::Left) {
            if self.files_toggle_area.contains((x, y).into()) {
                self.toggle_files();
                return;
            }
            if self.bot_toggle_area.contains((x, y).into()) {
                self.set_bot_visible(!self.bot_visible);
                return;
            }
        }
        if matches!(event.kind, MouseEventKind::Down(MouseButton::Left))
            && self.tab_area.contains((x, y).into())
        {
            let mut cursor = self.tab_area.x;
            for (index, tab) in self.tabs.iter().enumerate() {
                let title = tab_title_for_mouse(tab);
                let width = unicode_width::UnicodeWidthStr::width(title.as_str()).min(32) as u16;
                if cursor.saturating_add(width) > self.tab_area.right().saturating_sub(1) {
                    break;
                }
                if x >= cursor && x < cursor.saturating_add(width) {
                    let close_start = cursor.saturating_add(width).saturating_sub(2);
                    if x >= close_start {
                        self.request_close_tab(index);
                    } else {
                        self.activate_tab(index);
                    }
                    return;
                }
                cursor = cursor.saturating_add(width);
            }
            if x >= cursor && x < cursor.saturating_add(3) {
                self.add_tab();
            }
            return;
        }
        if self.chat_area.contains((x, y).into())
            && matches!(
                event.kind,
                MouseEventKind::Down(MouseButton::Left) | MouseEventKind::Drag(MouseButton::Left)
            )
        {
            let down = matches!(event.kind, MouseEventKind::Down(_));
            self.focus = Focus::Chat;
            if self.composer_area.contains((x, y).into())
                && (down || matches!(self.chat_drag, Some(ChatDrag::Composer)))
            {
                if let Some(row) = self
                    .composer_view_rows
                    .get(usize::from(y - self.composer_area.y))
                    .copied()
                {
                    let position = composer_position_at_display(
                        &self.composer,
                        row,
                        usize::from(x - self.composer_area.x),
                    );
                    if down {
                        self.message_selection = None;
                        self.composer_anchor = if event.modifiers.contains(KeyModifiers::SHIFT) {
                            Some(self.composer_anchor.unwrap_or(self.composer_cursor))
                        } else {
                            Some(position)
                        };
                        self.chat_drag = Some(ChatDrag::Composer);
                    }
                    self.composer_cursor = position;
                }
                return;
            }
            if self.chat_history_area.contains((x, y).into()) {
                let hit = self
                    .chat_view_rows
                    .get(usize::from(y - self.chat_history_area.y))
                    .copied()
                    .flatten();
                if let Some(hit) = hit
                    && (down
                        || matches!(self.chat_drag, Some(ChatDrag::Message(index)) if index == hit.message))
                    && let Some(message) = self.messages.get(hit.message)
                {
                    let text = display_text(&message.text);
                    let position = composer_position_at_display(
                        &text,
                        hit.row,
                        usize::from(x - self.chat_history_area.x).saturating_sub(hit.left),
                    );
                    if down {
                        self.composer_anchor = None;
                        self.message_selection = Some(MessageSelection {
                            message: hit.message,
                            anchor: position,
                            cursor: position,
                        });
                        self.chat_drag = Some(ChatDrag::Message(hit.message));
                        self.follow_chat = false;
                    } else if let Some(selection) = &mut self.message_selection {
                        selection.cursor = position;
                    }
                    return;
                }
            }
            if down {
                self.message_selection = None;
                self.composer_anchor = None;
                self.chat_drag = None;
            }
        }
        if event.kind == MouseEventKind::Down(MouseButton::Left)
            && app_sidebar_divider_contains(self, x, y)
        {
            self.sidebar_dragging = true;
            return;
        }
        if self.sidebar_dragging {
            match event.kind {
                MouseEventKind::Drag(MouseButton::Left) => {
                    self.sidebar_width = x.saturating_sub(18).clamp(18, 60);
                }
                MouseEventKind::Up(_) => {
                    self.sidebar_dragging = false;
                    self.save_ui_state();
                }
                _ => {}
            }
            return;
        }
        if self.sidebar_visible && self.sidebar_area.contains((x, y).into()) {
            self.sidebar_mouse(event);
            return;
        }
        if self.editor_area.contains((x, y).into()) {
            if self.git.diff.is_some()
                && event.kind == MouseEventKind::Down(MouseButton::Left)
                && self.git.diff_view_area.contains((x, y).into())
            {
                self.git_diff_view_menu();
                return;
            }
            if let Some(diff) = &mut self.git.diff {
                diff.prepare(self.git.diff_view, usize::from(self.editor_area.width));
                match event.kind {
                    MouseEventKind::ScrollDown => diff.scroll_by(3),
                    MouseEventKind::ScrollUp => diff.scroll_by(-3),
                    MouseEventKind::Down(MouseButton::Left) => self.focus = Focus::Editor,
                    _ => {}
                }
                return;
            }
            if event.kind == MouseEventKind::Down(MouseButton::Left) {
                self.chat_drag = None;
                self.sync_review();
                if let Some((_, index, keep)) = self
                    .review_buttons
                    .iter()
                    .find(|(rect, _, _)| rect.contains((x, y).into()))
                    .copied()
                    && let Some(review) = &mut self.review
                    && review
                        .hunks
                        .get(index)
                        .is_some_and(|h| !h.resolved || (keep && review.pending() == 0))
                {
                    review.active = index;
                    self.focus = Focus::Editor;
                    self.dragging = false;
                    self.resolve_applied_changes(keep, false);
                    // Until the next render, these screen coordinates are stale.
                    self.review_buttons.clear();
                    self.review_row_hunks.clear();
                    self.review_view_rows.clear();
                    return;
                }
            }
            match event.kind {
                MouseEventKind::Down(MouseButton::Left)
                | MouseEventKind::Drag(MouseButton::Left) => {
                    self.focus = Focus::Editor;
                    let visible = usize::from(y - self.editor_area.y);
                    if let Some(Some(index)) = self.review_row_hunks.get(visible)
                        && let Some(review) = &mut self.review
                        && review.hunks.get(*index).is_some_and(|h| !h.resolved)
                    {
                        review.active = *index;
                    }
                    let Some((row, start)) = self.editor_view_rows.get(visible).copied() else {
                        return;
                    };
                    let (row, start) = if self.review.is_some() {
                        let Some(Some(position)) = self.review_view_rows.get(visible) else {
                            return;
                        };
                        *position
                    } else {
                        (row, start)
                    };
                    let col = start
                        + usize::from(x - self.editor_area.x).saturating_sub(self.review_gutter);
                    let p = self.document.position_at_display(row, col);
                    self.document.move_to(
                        p,
                        matches!(event.kind, MouseEventKind::Drag(_)) && self.dragging,
                    );
                    self.select_change_at_cursor();
                    self.dragging = true;
                    self.follow_editor = false;
                }
                MouseEventKind::ScrollUp => {
                    self.editor_scroll = self.editor_scroll.saturating_sub(3);
                    self.follow_editor = false;
                }
                MouseEventKind::ScrollDown => {
                    self.editor_scroll += 3;
                    self.follow_editor = false;
                }
                _ => {}
            }
        } else if self.chat_area.contains((x, y).into()) {
            match event.kind {
                MouseEventKind::Down(MouseButton::Left) => {
                    self.focus = Focus::Chat;
                }
                MouseEventKind::ScrollUp => {
                    self.chat_scroll = self.chat_scroll.saturating_sub(3);
                    self.follow_chat = false;
                }
                MouseEventKind::ScrollDown => {
                    self.chat_scroll += 3;
                }
                _ => {}
            }
        }
        if matches!(event.kind, MouseEventKind::Up(_)) {
            self.dragging = false;
            self.chat_drag = None;
        }
    }

    fn connect_mouse(&mut self, event: MouseEvent) {
        if matches!(
            self.connect.as_ref().map(|wizard| wizard.step),
            Some(ConnectStep::PlaintextConfirm)
        ) {
            if let Some(choice) = self.popup_mouse_choice(event) {
                self.popup_selected = choice.min(1);
                if let Some(wizard) = self.connect.as_mut() {
                    wizard.step = if self.popup_selected == 0 {
                        ConnectStep::SecretFile
                    } else {
                        ConnectStep::Credential
                    };
                }
            }
            return;
        }
        if !matches!(event.kind, MouseEventKind::Down(MouseButton::Left))
            || event.column < self.connect_choice_area.x
            || event.column >= self.connect_choice_area.right()
            || event.row < self.connect_choice_area.y
            || event.row >= self.connect_choice_area.bottom()
        {
            return;
        }
        let selected = usize::from(event.row - self.connect_choice_area.y);
        match self.connect.as_ref().map(|wizard| wizard.step) {
            Some(ConnectStep::Provider) => self.select_connect_provider_at(selected),
            Some(ConnectStep::Credential) => self.select_connect_credential_at(selected),
            _ => {}
        }
    }

    fn popup_mouse_choice(&self, event: MouseEvent) -> Option<usize> {
        if !matches!(event.kind, MouseEventKind::Down(MouseButton::Left))
            || !self
                .popup_choice_area
                .contains((event.column, event.row).into())
        {
            return None;
        }
        Some(self.popup_choice_start + usize::from(event.row - self.popup_choice_area.y))
    }

    fn select_model_picker_at(&mut self, selected: usize) {
        let Some(picker) = self.model_picker.as_ref() else {
            return;
        };
        let Some(model) = picker.models.get(selected).cloned() else {
            return;
        };
        self.model_picker = None;
        if let Err(error) = self.select_model(model) {
            self.notify(Level::Error, format!("Could not remember model: {error:#}"));
        }
    }

    fn load_agents(&mut self) -> Result<()> {
        let dir = config_dir().join("agents");
        if !dir.exists() {
            return Ok(());
        }
        let mut errors = vec![];
        let mut files = fs::read_dir(dir)?
            .filter_map(Result::ok)
            .map(|e| e.path())
            .collect::<Vec<_>>();
        files.sort();
        for path in files
            .into_iter()
            .filter(|p| p.extension().is_some_and(|e| e == "md"))
        {
            let parsed = (|| -> Result<Agent> {
                let agent = Agent::parse_markdown(&fs::read_to_string(&path)?)?;
                if agent.name.trim().is_empty()
                    || self
                        .agents
                        .iter()
                        .any(|a| a.name.eq_ignore_ascii_case(&agent.name))
                {
                    bail!("Empty or duplicate agent name");
                }
                Ok(agent)
            })();
            match parsed {
                Ok(a) => self.agents.push(a),
                Err(e) => errors.push(format!("{}: {e:#}", path.display())),
            }
        }
        if !errors.is_empty() {
            bail!("{}", errors.join("; "));
        }
        Ok(())
    }
}

fn filter_models(models: &[String], query: &str) -> Vec<String> {
    let query = query.to_lowercase();
    models
        .iter()
        .filter(|model| model.to_lowercase().contains(&query))
        .cloned()
        .collect()
}

impl AgentMode {
    pub fn label(self) -> &'static str {
        match self {
            Self::Chat => "CHAT",
            Self::Agent => "AGENT",
        }
    }
}

impl Proposal {
    pub fn new(
        mock: bool,
        revision: u64,
        range: Range<usize>,
        original: String,
        replacement: String,
    ) -> Self {
        let diff = similar::TextDiff::from_lines(&original, &replacement);
        let old_offsets = line_offsets(&original);
        let new_offsets = line_offsets(&replacement);
        let hunks = diff
            .grouped_ops(3)
            .into_iter()
            .filter_map(|operations| {
                let first = operations.first()?;
                let last = operations.last()?;
                let old = first.old_range().start..last.old_range().end;
                let new = first.new_range().start..last.new_range().end;
                let old_range = old_offsets[old.start]..old_offsets[old.end];
                let new_range = new_offsets[new.start]..new_offsets[new.end];
                Some(ProposalHunk {
                    original: original[old_range.clone()].into(),
                    replacement: replacement[new_range].into(),
                    range: old_range,
                    included: true,
                    resolved: false,
                })
            })
            .collect();
        Self {
            mock,
            revision,
            range,
            original,
            replacement,
            hunks,
            active_hunk: 0,
        }
    }

    pub fn included_replacement(&self) -> String {
        let mut output = String::new();
        let mut cursor = 0;
        for hunk in &self.hunks {
            output.push_str(&self.original[cursor..hunk.range.start]);
            if hunk.included {
                output.push_str(&hunk.replacement);
            } else {
                output.push_str(&self.original[hunk.range.clone()]);
            }
            cursor = hunk.range.end;
        }
        output.push_str(&self.original[cursor..]);
        output
    }
}

fn line_offsets(text: &str) -> Vec<usize> {
    let mut offsets = vec![0];
    for line in text.split_inclusive('\n') {
        offsets.push(offsets.last().copied().unwrap_or(0) + line.len());
    }
    offsets
}

fn app_sidebar_divider_contains(app: &App, x: u16, y: u16) -> bool {
    app.sidebar_visible && app.sidebar_divider_area.contains((x, y).into())
}

fn open_or_new(path: &Path) -> Result<Document> {
    if path.exists() {
        Document::open(path)
    } else {
        let mut d = Document::default();
        d.path = Some(absolute(path)?);
        Ok(d)
    }
}

#[derive(Clone, Copy)]
pub(crate) struct ComposerRow {
    pub start: usize,
    pub end: usize,
}

pub(crate) fn composer_rows(text: &str, width: usize) -> Vec<ComposerRow> {
    word_wrapped_rows(text, width, false)
}

/// Source-preserving visual rows. Editor tabs use logical-line columns; prompt
/// and message tabs use visual-row columns. Trailing separators stay attached
/// to the preceding row, even when their invisible cells are clipped.
pub(crate) fn word_wrapped_rows(text: &str, width: usize, logical_tabs: bool) -> Vec<ComposerRow> {
    use unicode_segmentation::UnicodeSegmentation;

    let width = width.max(1);
    let mut rows = Vec::new();
    let mut offset = 0;
    for line in text.split('\n') {
        let graphemes = line.grapheme_indices(true).collect::<Vec<_>>();
        // Cache remaining word widths to avoid rescanning long unbroken text.
        let mut words = vec![0; graphemes.len() + 1];
        for (index, (_, grapheme)) in graphemes.iter().enumerate().rev() {
            if !grapheme.chars().all(char::is_whitespace) {
                words[index] = grapheme_width(grapheme, 0) + words[index + 1];
            }
        }
        let mut start = 0;
        let mut column = 0;
        let mut logical_column = 0;
        let mut has_word = false;
        for (index, &(byte, grapheme)) in graphemes.iter().enumerate() {
            let whitespace = grapheme.chars().all(char::is_whitespace);
            let word_start = !whitespace
                && (index == 0 || graphemes[index - 1].1.chars().all(char::is_whitespace));
            let mut cells =
                grapheme_width(grapheme, if logical_tabs { logical_column } else { column });
            let move_word = word_start && words[index] <= width && column + words[index] > width;
            let overflow = column + cells > width && !(whitespace && has_word);
            if byte > start && (move_word || overflow) {
                rows.push(ComposerRow {
                    start: offset + start,
                    end: offset + byte,
                });
                start = byte;
                column = 0;
                has_word = false;
                if !logical_tabs {
                    cells = grapheme_width(grapheme, 0);
                }
            }
            column += cells;
            logical_column += cells;
            has_word |= !whitespace;
        }
        rows.push(ComposerRow {
            start: offset + start,
            end: offset + line.len(),
        });
        offset += line.len() + 1;
    }
    rows
}

pub(crate) fn composer_display_width(text: &str) -> usize {
    use unicode_segmentation::UnicodeSegmentation;

    text.graphemes(true).fold(0, |column, grapheme| {
        column + grapheme_width(grapheme, column)
    })
}

pub(crate) fn composer_position_at_display(text: &str, row: ComposerRow, target: usize) -> usize {
    use unicode_segmentation::UnicodeSegmentation;

    let mut column = 0;
    let Some(content) = text.get(row.start..row.end) else {
        // A queued mouse event may still carry coordinates from before an edit.
        return text.len();
    };
    for (byte, grapheme) in content.grapheme_indices(true) {
        let width = grapheme_width(grapheme, column);
        if target < column + width {
            return row.start + byte;
        }
        column += width;
    }
    row.end
}

/// Sanitize terminal controls consistently for reply rendering, selection and copy.
pub(crate) fn display_text(text: &str) -> String {
    text.chars()
        .map(|c| {
            if c.is_control() && c != '\n' && c != '\t' {
                '�'
            } else {
                c
            }
        })
        .collect()
}

fn key_name(key: KeyEvent) -> String {
    let mut s = String::new();
    if key.modifiers.contains(KeyModifiers::CONTROL) {
        s.push_str("ctrl+");
    }
    if key.modifiers.contains(KeyModifiers::ALT) {
        s.push_str("alt+");
    }
    if key.modifiers.contains(KeyModifiers::SHIFT) {
        s.push_str("shift+");
    }
    s.push_str(&match key.code {
        KeyCode::Char(' ') => "space".into(),
        KeyCode::Null => "space".into(),
        KeyCode::Char(c) => c.to_lowercase().to_string(),
        KeyCode::Left => "left".into(),
        KeyCode::Right => "right".into(),
        KeyCode::Up => "up".into(),
        KeyCode::Down => "down".into(),
        KeyCode::Home => "home".into(),
        KeyCode::End => "end".into(),
        KeyCode::Backspace => "backspace".into(),
        KeyCode::Delete => "delete".into(),
        _ => format!("{:?}", key.code).to_lowercase(),
    });
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sidebar_starts_visible_at_launch_root_and_toggles() {
        let mut a = app();
        assert!(a.sidebar_visible);
        assert_eq!(a.launch_root, a.workspace);
        a.key(KeyEvent::new(KeyCode::Char('\\'), KeyModifiers::CONTROL));
        assert!(!a.sidebar_visible);
        a.key(KeyEvent::new(KeyCode::Char('\\'), KeyModifiers::CONTROL));
        assert!(a.sidebar_visible);
        assert_eq!(a.focus, Focus::Files);
    }
    #[test]
    fn opening_sidebar_files_keeps_listing_and_chat_usable() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        let file = root.join("draft.md");
        fs::write(&file, "hello").unwrap();
        let mut a = app();
        a.launch_root = root.clone();
        a.show_explorer(root.clone()).unwrap();
        a.explorer_key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE));
        assert_eq!(a.document.text, "hello");
        assert!(a.sidebar_visible);
        assert_eq!(a.explorer.as_ref().unwrap().path, root);
        assert_eq!(a.explorer.as_ref().unwrap().entries[0].path, file);
        assert_eq!(a.focus, Focus::Editor);

        // Selecting an already open file must also preserve the listing.
        a.focus = Focus::Files;
        a.explorer_key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE));
        assert_eq!(a.tabs.len(), 2);
        assert!(a.explorer.is_some());

        a.focus = Focus::Chat;
        a.key(KeyEvent::new(KeyCode::Char('h'), KeyModifiers::NONE));
        a.paste("ello");
        assert_eq!(a.composer, "hello");
    }

    #[test]
    fn sidebar_expands_inline_and_left_collapses_within_root() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        let child = root.join("child");
        fs::create_dir(&child).unwrap();
        fs::write(child.join("note.md"), "note").unwrap();
        let mut a = app();
        a.launch_root = root.clone();
        a.show_explorer(root.clone()).unwrap();
        assert!(
            a.explorer
                .as_ref()
                .unwrap()
                .entries
                .iter()
                .all(|entry| entry.name != "..")
        );
        a.explorer_key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE));
        assert_eq!(a.explorer.as_ref().unwrap().path, root);
        assert_eq!(a.explorer.as_ref().unwrap().entries.len(), 2);
        assert_eq!(a.explorer.as_ref().unwrap().entries[1].depth, 1);
        assert!(a.explorer.as_ref().unwrap().expanded.contains(&child));
        assert!(
            a.explorer
                .as_ref()
                .unwrap()
                .entries
                .iter()
                .all(|entry| entry.name != "..")
        );
        a.explorer_key(KeyEvent::new(KeyCode::Left, KeyModifiers::NONE));
        let explorer = a.explorer.as_ref().unwrap();
        assert_eq!(explorer.path, root);
        assert_eq!(explorer.entries[explorer.selected].path, child);
        assert_eq!(explorer.entries.len(), 1);
        a.explorer_key(KeyEvent::new(KeyCode::Backspace, KeyModifiers::NONE));
        assert_eq!(a.explorer.as_ref().unwrap().path, root);
    }

    #[test]
    fn sidebar_open_keeps_dirty_document_confirmation() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        fs::write(root.join("other.md"), "other").unwrap();
        let mut a = app();
        a.launch_root = root.clone();
        a.document.insert("unsaved");
        a.show_explorer(root).unwrap();
        a.explorer_key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE));
        assert!(matches!(a.pending, Some(Pending::Open(_))));
        a.key(KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE));
        assert!(a.pending.is_none());
        assert_eq!(a.document.text, "unsaved");
        assert!(a.explorer.is_some());
    }

    #[test]
    fn chat_mouse_scroll_does_not_move_sidebar_selection() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join("a"), "").unwrap();
        fs::write(dir.path().join("b"), "").unwrap();
        let mut a = app();
        a.launch_root = dir.path().canonicalize().unwrap();
        a.show_explorer(a.launch_root.clone()).unwrap();
        a.chat_area = Rect::new(30, 2, 20, 10);
        a.mouse(MouseEvent {
            kind: MouseEventKind::ScrollDown,
            column: 32,
            row: 3,
            modifiers: KeyModifiers::NONE,
        });
        assert_eq!(a.chat_scroll, 3);
        assert_eq!(a.explorer.as_ref().unwrap().selected, 0);
    }

    #[test]
    fn restored_visible_sidebar_loads_without_changing_focus() {
        let dir = tempfile::tempdir().unwrap();
        let store = crate::storage::Store::new(dir.path().join("state")).unwrap();
        let state = crate::storage::UiState {
            sidebar_visible: Some(true),
            ..Default::default()
        };
        store.save_ui_state(&state).unwrap();
        let mut a = app();
        a.launch_root = dir.path().canonicalize().unwrap();
        a.restore_ui_state(Some(&store));
        assert!(a.sidebar_visible);
        assert_eq!(a.explorer.as_ref().unwrap().path, a.launch_root);
        assert_eq!(a.focus, Focus::Chat);
    }

    #[test]
    fn bot_toggle_preserves_drafts_and_editor_state_in_both_profiles() {
        for profile in ["vscode", "emacs"] {
            let mut a = app();
            a.bindings = Bindings::load(profile).unwrap();
            a.document.insert("keep 界");
            a.document.anchor = Some(0);
            a.compose_insert("draft 👩‍💻");
            let cursor = a.composer_cursor;
            a.chat_scroll = 2;
            a.follow_chat = false;
            a.key(KeyEvent::new(
                KeyCode::Char('B'),
                KeyModifiers::CONTROL | KeyModifiers::SHIFT,
            ));
            assert!(!a.bot_visible);
            assert_eq!(a.focus, Focus::Editor);
            assert_eq!(a.composer, "draft 👩‍💻");
            assert_eq!(a.composer_cursor, cursor);
            assert_eq!(a.document.text, "keep 界");
            assert_eq!(a.document.anchor, Some(0));
            a.key(KeyEvent::new(KeyCode::Tab, KeyModifiers::NONE));
            assert_eq!(a.focus, Focus::Files);
            a.key(KeyEvent::new(KeyCode::Tab, KeyModifiers::NONE));
            assert_eq!(a.focus, Focus::Editor);
            a.key(KeyEvent::new(
                KeyCode::Char('b'),
                KeyModifiers::CONTROL | KeyModifiers::SHIFT,
            ));
            assert!(a.bot_visible);
            assert_eq!(a.focus, Focus::Chat);
            assert_eq!(a.chat_scroll, 2);
            assert!(!a.follow_chat);
            a.focus = Focus::Files;
            a.command("/bot hide").unwrap();
            assert_eq!(a.focus, Focus::Files);
            assert!(!a.bot_visible);
            a.command("/bot").unwrap();
            assert!(a.bot_visible);
            assert_eq!(a.focus, Focus::Chat);
            assert!(a.command("/bot invalid").is_err());
            a.command("/keys").unwrap();
            assert!(
                a.messages
                    .last()
                    .unwrap()
                    .text
                    .contains("Ctrl+Shift+B / `/bot`")
            );
            a.composer = "/bo".into();
            a.composer_cursor = 3;
            assert!(a.completions().contains(&"/bot"));
        }
    }

    #[test]
    fn visibility_defaults_and_saved_choices_are_backward_compatible() {
        let temp = tempfile::tempdir().unwrap();
        let store = crate::storage::Store::new(temp.path().join("state")).unwrap();
        let mut a = app();
        assert!(a.sidebar_visible && a.bot_visible);
        let old: crate::storage::UiState =
            serde_json::from_str(r#"{"schema_version":1,"sidebar_visible":false}"#).unwrap();
        store.save_ui_state(&old).unwrap();
        a.restore_ui_state(Some(&store));
        assert!(!a.sidebar_visible);
        assert!(a.bot_visible);
        assert_eq!(a.focus, Focus::Chat);
        store
            .save_ui_state(&crate::storage::UiState {
                sidebar_visible: Some(true),
                bot_visible: Some(false),
                ..Default::default()
            })
            .unwrap();
        a.restore_ui_state(Some(&store));
        assert!(a.sidebar_visible && !a.bot_visible);
        assert_eq!(a.focus, Focus::Editor);
        a.live.store = Some(store);
        a.set_bot_visible(true);
        a.toggle_files();
        let stored = a.live.store.as_ref().unwrap().ui_state().unwrap();
        assert_eq!(stored.bot_visible, Some(true));
        assert_eq!(stored.sidebar_visible, Some(false));
    }

    #[test]
    fn tab_keeps_editor_chat_cycle() {
        let mut a = app();
        a.sidebar_visible = true;
        a.focus = Focus::Editor;
        a.key(KeyEvent::new(KeyCode::Tab, KeyModifiers::NONE));
        assert_eq!(a.focus, Focus::Chat);
        a.key(KeyEvent::new(KeyCode::Tab, KeyModifiers::NONE));
        assert_eq!(a.focus, Focus::Editor);
    }

    #[test]
    fn editor_formatting_shortcuts_and_mark_work_in_both_profiles() {
        for profile in ["vscode", "emacs"] {
            for (key, expected) in [('b', "**界e\u{301}**"), ('k', "*界e\u{301}*")] {
                let mut a = app();
                a.config.keybindings = profile.into();
                a.bindings = Bindings::load(profile).unwrap();
                a.focus = Focus::Editor;
                a.document.insert("界e\u{301}");
                a.document.move_to(0, false);
                a.key(KeyEvent::new(KeyCode::Char(' '), KeyModifiers::CONTROL));
                assert_eq!(a.document.anchor, Some(0));
                a.key(KeyEvent::new(KeyCode::Right, KeyModifiers::NONE));
                a.key(KeyEvent::new(KeyCode::Right, KeyModifiers::NONE));
                assert_eq!(a.document.selected_text(), Some("界e\u{301}"));
                a.key(KeyEvent::new(KeyCode::Char(key), KeyModifiers::CONTROL));
                assert_eq!(a.document.text, expected);
                a.key(KeyEvent::new(KeyCode::Char('z'), KeyModifiers::CONTROL));
                assert_eq!(a.document.text, "界e\u{301}");
            }
        }
    }

    #[test]
    fn editor_plain_arrows_extend_selection_to_line_boundaries() {
        let mut a = app();
        a.focus = Focus::Editor;
        a.document.insert("first\nsecond\nlast");
        a.document.move_to(2, false);
        a.key(KeyEvent::new(KeyCode::Null, KeyModifiers::CONTROL));
        a.key(KeyEvent::new(KeyCode::Down, KeyModifiers::NONE));
        assert_eq!(a.document.selected_text(), Some("rst"));
        a.key(KeyEvent::new(KeyCode::Down, KeyModifiers::NONE));
        assert_eq!(a.document.selected_text(), Some("rst\nsecond"));
        a.key(KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE));
        assert!(a.document.anchor.is_none());
        a.document.move_to(2, false);
        a.key(KeyEvent::new(KeyCode::Up, KeyModifiers::SHIFT));
        assert_eq!(a.document.selected_text(), Some("fi"));
        a.key(KeyEvent::new(KeyCode::Down, KeyModifiers::NONE));
        assert_eq!(a.document.selected_text(), Some("rst"));
    }

    #[test]
    fn editor_ctrl_k_kills_content_then_empty_line_but_prompt_keeps_newline() {
        let mut a = app();
        a.focus = Focus::Editor;
        a.document.insert("one\ntwo");
        a.document.move_to(0, false);
        a.key(KeyEvent::new(KeyCode::Char('k'), KeyModifiers::CONTROL));
        assert_eq!(a.document.text, "\ntwo");
        a.key(KeyEvent::new(KeyCode::Char('k'), KeyModifiers::CONTROL));
        assert_eq!(a.document.text, "two");
        a.focus = Focus::Chat;
        a.compose_insert("one\ntwo");
        a.composer_cursor = 0;
        a.key(KeyEvent::new(KeyCode::Char('k'), KeyModifiers::CONTROL));
        a.key(KeyEvent::new(KeyCode::Char('k'), KeyModifiers::CONTROL));
        assert_eq!(a.composer, "\ntwo");
    }

    #[test]
    fn inserting_question_summary_rebases_message_selection_drag_and_clears_hitboxes() {
        let mut app = App::new(None).unwrap();
        app.messages.clear();
        app.message("assistant", "Agent comment");
        app.message("system", "Other message");
        app.message_selection = Some(MessageSelection {
            message: 1,
            anchor: 0,
            cursor: 5,
        });
        app.chat_drag = Some(ChatDrag::Message(1));
        app.chat_view_rows.push(Some(ChatRow {
            message: 1,
            row: ComposerRow { start: 0, end: 5 },
            left: 0,
        }));
        app.message_before(0, "you", "Question and answer");
        assert_eq!(app.messages[0].text, "Question and answer");
        assert_eq!(app.messages[1].text, "Agent comment");
        assert_eq!(app.messages[2].text, "Other message");
        assert_eq!(app.message_selection.as_ref().unwrap().message, 2);
        assert!(matches!(app.chat_drag, Some(ChatDrag::Message(2))));
        assert!(app.chat_view_rows.is_empty());
        assert!(app.follow_chat);
    }

    #[test]
    fn embedded_default_agents_preserve_order_and_include_specialized_guidance() {
        let agents = Agent::defaults().unwrap();
        assert!(agents.len() >= 2);
        assert_eq!(agents[0].name, "Planner");
        assert_eq!(agents[0].description, "Specifications and plans");
        for rule in [
            "acceptance criteria",
            "out of scope",
            "assumptions",
            "rollback",
            "Chat mode",
            "Agent mode",
            "propose_edit",
        ] {
            assert!(agents[0].instructions.contains(rule), "{rule}");
        }
        assert_eq!(agents[1].name, "Blogger");
        assert_eq!(agents[1].description, "SEO-aware blog drafts and revisions");
        for rule in [
            "search intent",
            "keyword stuffing",
            "valid YAML frontmatter",
            "title, description",
            "slug, tags, and draft: true",
            "existing frontmatter",
            "unknown fields",
            "publication dates",
            "Do not add frontmatter to an excerpt",
            "webfetch",
            "Chat mode",
            "Agent mode",
            "propose_edit",
        ] {
            assert!(agents[1].instructions.contains(rule), "{rule}");
        }
        let reviewer = agents
            .iter()
            .find(|agent| agent.name == "Reviewer")
            .unwrap();
        for rule in [
            "factual accuracy",
            "optional polish",
            "unknown metadata",
            "unrelated documents",
            "Chat mode",
            "Agent mode",
            "propose_edit",
            "speculative edits",
        ] {
            assert!(reviewer.instructions.contains(rule), "{rule}");
        }
    }

    #[test]
    fn default_agent_files_accept_additional_agents_and_markdown_prompts() {
        let agents = Agent::parse_defaults(&[
            ("01-researcher.md", "---\nname: Researcher\ndescription: Research notes\n---\n\n# Instructions\n\n- Check sources.\n- Preserve citations.\n"),
            ("02-reviewer.md", "---\nname: Reviewer\ndescription: Review drafts\n---\nReview clarity.\n"),
            ("03-translator.md", "---\nname: Translator\n---\nPreserve meaning.\n"),
        ]).unwrap();
        assert_eq!(agents.len(), 3);
        assert_eq!(
            agents[0].instructions,
            "# Instructions\n\n- Check sources.\n- Preserve citations."
        );
        assert_eq!(agents[2].name, "Translator");
    }

    #[test]
    fn default_agent_files_reject_empty_invalid_and_duplicate_definitions() {
        assert!(Agent::parse_defaults(&[]).is_err());
        for source in [
            "No frontmatter",
            "---\nname: Planner\n",                  // Missing closing marker.
            "---\ndescription: Plans\n---\nPlan.\n", // Missing name.
            "---\nname: ''\n---\nPlan.\n",
            "---\nname: Planner\n---\n   \n", // Empty prompt.
            "---\nname: [Planner]\n---\nPlan.\n",
        ] {
            assert!(
                Agent::parse_defaults(&[("bad.md", source)]).is_err(),
                "{source}"
            );
        }
        assert!(
            Agent::parse_defaults(&[
                ("one.md", "---\nname: Planner\n---\nPlan.\n"),
                ("two.md", "---\nname: planner\n---\nPlan again.\n"),
            ])
            .is_err()
        );
    }

    #[test]
    fn agent_markdown_parser_preserves_body_and_supports_crlf_and_optional_description() {
        let agent = Agent::parse_markdown(
            "---\r\nname: Reviewer\r\n---\r\n\r\n# Review\r\n\r\n**Preserve** voice.\r\n",
        )
        .unwrap();
        assert_eq!(agent.name, "Reviewer");
        assert!(agent.description.is_empty());
        assert_eq!(agent.instructions, "# Review\n\n**Preserve** voice.");
    }

    #[test]
    fn build_embeds_every_agent_markdown_file_in_filename_order() {
        let directory = Path::new(env!("CARGO_MANIFEST_DIR")).join("assets/agents");
        let mut filenames = fs::read_dir(directory)
            .unwrap()
            .map(|entry| entry.unwrap())
            .filter(|entry| {
                entry.file_type().unwrap().is_file()
                    && entry.path().extension().is_some_and(|ext| ext == "md")
            })
            .map(|entry| entry.file_name().to_string_lossy().into_owned())
            .collect::<Vec<_>>();
        filenames.sort();
        assert_eq!(
            DEFAULT_AGENT_SOURCES
                .iter()
                .map(|(name, _)| *name)
                .collect::<Vec<_>>(),
            filenames
        );
        for &(filename, content) in DEFAULT_AGENT_SOURCES {
            assert_eq!(
                content,
                fs::read_to_string(
                    Path::new(env!("CARGO_MANIFEST_DIR"))
                        .join("assets/agents")
                        .join(filename)
                )
                .unwrap()
            );
        }
    }
    fn app() -> App {
        App::new(None).unwrap()
    }
    #[test]
    fn agent_picker_supports_keyboard_mouse_cancel_and_direct_selection() {
        let mut a = app();
        a.focus = Focus::Chat;
        a.agent = 0;
        a.compose_insert("/agents");
        a.key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE));
        assert_eq!(a.agent_picker, Some(0));
        assert!(a.composer.is_empty());
        a.paste("ignored");
        assert!(a.composer.is_empty());
        a.key(KeyEvent::new(KeyCode::Up, KeyModifiers::NONE));
        assert_eq!(a.agent_picker, Some(0));
        a.key(KeyEvent::new(KeyCode::Down, KeyModifiers::NONE));
        a.key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE));
        assert_eq!(a.agent, 1);
        assert_eq!(a.config.agent, a.agents[1].name);
        assert!(a.agent_picker.is_none());

        a.command("/agents").unwrap();
        assert_eq!(a.agent_picker, Some(1));
        a.key(KeyEvent::new(KeyCode::Up, KeyModifiers::NONE));
        a.key(KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE));
        assert_eq!(a.agent, 1);
        assert!(a.agent_picker.is_none());

        a.command("/agents").unwrap();
        a.popup_choice_area = Rect::new(10, 5, 40, 1);
        a.popup_choice_start = 0;
        a.mouse(MouseEvent {
            kind: MouseEventKind::Down(MouseButton::Left),
            column: 12,
            row: 5,
            modifiers: KeyModifiers::NONE,
        });
        assert_eq!(a.agent, 0);
        assert!(a.agent_picker.is_none());
        a.command("/agents Blogger").unwrap();
        assert_eq!(a.agents[a.agent].name, "Blogger");
        assert!(a.agent_picker.is_none());
    }

    #[test]
    fn prompt_control_line_keys_preserve_unicode_newlines_and_document() {
        for profile in ["vscode", "emacs"] {
            let mut a = app();
            a.config.keybindings = profile.into();
            a.focus = Focus::Chat;
            a.composer_area = Rect::new(0, 0, 4, 3);
            a.compose_insert("first\n界e\u{301}👩‍💻 tail\nlast");
            a.composer_cursor = "first\n界e\u{301}".len();
            a.key(KeyEvent::new(KeyCode::Char('a'), KeyModifiers::CONTROL));
            assert_eq!(a.composer_cursor, "first\n".len());
            a.key(KeyEvent::new(KeyCode::Char('e'), KeyModifiers::CONTROL));
            assert_eq!(a.composer_cursor, "first\n界e\u{301}👩‍💻 tail".len());
            let original = a.composer.clone();
            a.key(KeyEvent::new(KeyCode::Char('k'), KeyModifiers::CONTROL));
            assert_eq!(a.composer, original);
            a.composer_cursor = "first\n界e\u{301}".len();
            a.key(KeyEvent::new(KeyCode::Char('k'), KeyModifiers::CONTROL));
            assert_eq!(a.composer, "first\n界e\u{301}\nlast");
            assert_eq!(a.composer_cursor, "first\n界e\u{301}".len());
            a.composer_cursor = a.composer.len();
            a.key(KeyEvent::new(KeyCode::Char('a'), KeyModifiers::CONTROL));
            a.key(KeyEvent::new(KeyCode::Char('k'), KeyModifiers::CONTROL));
            assert_eq!(a.composer, "first\n界e\u{301}\n");
            assert!(a.document.text.is_empty());
            assert!(a.messages.iter().all(|message| message.role != "you"));
        }
    }

    #[test]
    fn killing_recalled_prompt_exits_history_without_modifying_saved_prompt() {
        let mut a = app();
        a.focus = Focus::Chat;
        a.compose_insert("original prompt");
        a.submit();
        a.previous_prompt();
        a.key(KeyEvent::new(KeyCode::Char('a'), KeyModifiers::CONTROL));
        a.key(KeyEvent::new(KeyCode::Char('k'), KeyModifiers::CONTROL));
        assert!(a.composer.is_empty());
        assert!(a.prompt_history_index.is_none());
        assert_eq!(a.prompt_history.last().unwrap(), "original prompt");
    }

    #[test]
    fn keys_command_lists_action_descriptions_and_profile_tables() {
        let mut app = app();
        app.command("/keys").unwrap();
        let text = app
            .messages
            .last()
            .map(|message| message.text.as_str())
            .unwrap_or("");
        assert!(text.contains("## Global and tab bindings"));
        assert!(text.contains("sidebar collapse / parent | Left / Backspace"));
        assert!(
            text.contains("Collapse a folder or select its parent within the launch-rooted tree.")
        );
        assert!(text.contains("## Chat bindings"));
        assert!(text.contains("## Resolved editor profile: vscode"));
        assert!(text.contains("## Available YAML actions"));
        assert!(text.contains("Files top-right « / Bot top-left »"));
        assert!(text.contains("current tab's agent status at the bottom"));
        for action in [
            "left",
            "right",
            "up",
            "down",
            "home",
            "end",
            "delete",
            "backspace",
            "kill_line",
            "bold",
            "italic",
            "bold_or_left",
            "italic_or_kill_line",
            "mark",
            "select_all",
            "cut",
            "copy",
            "paste",
            "undo",
            "redo",
            "none",
        ] {
            assert!(
                text.contains(&format!("`{action}`")),
                "missing action: {action}"
            );
        }
    }

    #[test]
    fn version_command_completes_and_displays_package_version_without_editing() {
        let mut a = app();
        a.document.insert("界 draft");
        let revision = a.document.revision;
        a.focus = Focus::Chat;
        a.compose_insert("/ver");
        a.key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE));
        let message = a.messages.last().unwrap();
        assert_eq!(message.role, "version");
        assert_eq!(message.text, format!("qued {}", env!("CARGO_PKG_VERSION")));
        assert!(a.messages.iter().all(|message| message.role != "you"));
        assert!(a.composer.is_empty());
        assert_eq!(a.prompt_history.last().unwrap(), "/version");
        assert_eq!(a.document.text, "界 draft");
        assert_eq!(a.document.revision, revision);
        a.command("/help").unwrap();
        assert!(a.messages.last().unwrap().text.contains("/version"));
    }

    #[test]
    fn slash_commands_do_not_echo_but_output_and_prompts_remain_visible() {
        for mode in [AgentMode::Chat, AgentMode::Agent] {
            let mut a = app();
            a.config
                .agent_modes
                .insert(a.agents[a.agent].name.clone(), mode);
            a.compose_insert("/help");
            a.submit();
            assert!(!a.messages.iter().any(|message| message.role == "you"));
            assert!(
                a.messages
                    .iter()
                    .any(|message| message.text.contains("/help"))
            );
            assert_eq!(a.prompt_history.last().unwrap(), "/help");
            a.compose_insert("Hello");
            a.submit();
            assert!(
                a.messages
                    .iter()
                    .any(|message| message.role == "you" && message.text == "Hello")
            );
        }
    }

    #[test]
    fn enter_runs_highlighted_slash_completion() {
        let mut a = app();
        a.focus = Focus::Chat;
        a.compose_insert("/co");
        a.key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE));
        assert!(a.connect.is_some());
        assert!(a.composer.is_empty());
        assert!(!a.messages.iter().any(|message| message.role == "you"));
        assert_eq!(a.prompt_history.last().unwrap(), "/connect");
    }

    #[test]
    fn slash_at_start_of_existing_draft_shows_and_filters_commands() {
        for draft in ["existing draft", "界 e\u{301}👩‍💻\nsecond line"] {
            let mut a = app();
            a.focus = Focus::Chat;
            a.compose_insert(draft);
            a.key(KeyEvent::new(KeyCode::Home, KeyModifiers::NONE));
            a.key(KeyEvent::new(KeyCode::Char('/'), KeyModifiers::NONE));
            assert_eq!(a.completions().len(), COMMANDS.len());
            assert_eq!(a.composer, format!("/{draft}"));
            a.key(KeyEvent::new(KeyCode::Char('c'), KeyModifiers::NONE));
            a.key(KeyEvent::new(KeyCode::Char('o'), KeyModifiers::NONE));
            assert_eq!(a.completions(), vec!["/connect", "/compact"]);
            a.key(KeyEvent::new(KeyCode::Tab, KeyModifiers::NONE));
            assert_eq!(a.composer, format!("/connect {draft}"));
            assert_eq!(a.composer_cursor, "/connect ".len());
            assert!(a.completions().is_empty());
            assert!(a.connect.is_none());
        }
    }

    #[test]
    fn command_at_start_of_existing_draft_can_run_with_preserved_arguments() {
        let mut a = app();
        a.focus = Focus::Chat;
        a.document.insert("before 界👩‍💻 after");
        a.compose_insert("界👩‍💻");
        a.key(KeyEvent::new(KeyCode::Home, KeyModifiers::NONE));
        for c in "/fin".chars() {
            a.key(KeyEvent::new(KeyCode::Char(c), KeyModifiers::NONE));
        }
        assert_eq!(a.completions(), vec!["/find"]);
        a.key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE));
        assert!(a.composer.is_empty());
        assert_eq!(a.prompt_history.last().unwrap(), "/find 界👩‍💻");
        assert_eq!(a.document.selected_text(), Some("界👩‍💻"));
    }

    #[test]
    fn slash_suggestions_require_a_command_prefix_before_the_cursor() {
        for draft in ["text /co", "/theme unknown", "/co\ntext", "/unknown"] {
            let mut a = app();
            a.compose_insert(draft);
            assert!(a.completions().is_empty(), "{draft}");
        }
    }

    #[test]
    fn enter_runs_arrow_selected_command_and_preserves_failed_input() {
        let mut a = app();
        a.focus = Focus::Chat;
        a.compose_insert("/c");
        while a.completions()[a.completion] != "/cd" {
            a.key(KeyEvent::new(KeyCode::Down, KeyModifiers::NONE));
        }
        a.key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE));
        assert!(matches!(a.level, Level::Error));
        assert_eq!(a.status, "Usage: /cd <path>");
        assert_eq!(a.composer.trim(), "/cd");
        assert!(!a.messages.iter().any(|message| message.role == "you"));
    }

    #[test]
    fn leaving_a_visited_completed_tab_acknowledges_only_success() {
        use crate::live::BotOutcome;
        for outcome in [
            BotOutcome::Idle,
            BotOutcome::Done,
            BotOutcome::MockDone,
            BotOutcome::Error,
            BotOutcome::Cancelled,
        ] {
            for bot_visible in [true, false] {
                let mut a = app();
                a.add_tab();
                a.activate_tab(0);
                a.set_bot_visible(bot_visible);
                a.set_active_bot_outcome(outcome);
                a.activate_tab(0);
                a.activate_tab(99);
                assert_eq!(a.tabs[0].bot_outcome, outcome);
                a.activate_next_tab();
                let expected = if matches!(outcome, BotOutcome::Done | BotOutcome::MockDone) {
                    BotOutcome::Idle
                } else {
                    outcome
                };
                assert_eq!(a.tabs[0].bot_outcome, expected);
                assert_eq!(
                    a.live.outcome, outcome,
                    "acknowledging a badge does not change request history"
                );
                a.activate_previous_tab();
                assert_eq!(a.tabs[0].bot_outcome, expected);
            }
        }
    }

    #[test]
    fn new_and_opened_tabs_acknowledge_completion_only_when_leaving() {
        use crate::live::BotOutcome;
        let mut a = app();
        a.set_active_bot_outcome(BotOutcome::MockDone);
        a.add_tab();
        assert_eq!(a.tabs[0].bot_outcome, BotOutcome::Idle);
        a.set_active_bot_outcome(BotOutcome::Done);
        a.close_tab_now(0);
        assert_eq!(
            a.tabs[0].bot_outcome,
            BotOutcome::Done,
            "closing another tab is not leaving"
        );
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("other.md");
        std::fs::write(&path, "").unwrap();
        a.perform(Pending::Open(path));
        assert_eq!(a.tabs[0].bot_outcome, BotOutcome::Idle);
        assert_eq!(a.tabs.len(), 2);
    }

    #[test]
    fn tabs_next_previous_and_previous_active_wrap_and_restore_documents() {
        let mut app = app();
        app.tabs.push(Tab::new(Document::default()));
        app.tabs.push(Tab::new(Document::default()));
        app.document.text = "first".into();
        app.save_active_tab();

        app.activate_next_tab();
        app.document.text = "second".into();
        app.save_active_tab();
        app.activate_next_tab();
        app.document.text = "third".into();

        app.activate_next_tab();
        assert_eq!(app.active_tab, 0);
        app.activate_previous_tab();
        assert_eq!(app.active_tab, 2);

        app.activate_previous_active_tab();
        assert_eq!(app.active_tab, 0);
    }

    #[test]
    fn alt_numbers_previous_tab_and_tab_commands() {
        let mut app = app();
        app.tabs.push(Tab::new(Document::default()));
        app.tabs.push(Tab::new(Document::default()));

        app.key(KeyEvent::new(KeyCode::Char('3'), KeyModifiers::ALT));
        assert_eq!(app.active_tab, 2);
        app.key(KeyEvent::new(KeyCode::Char('1'), KeyModifiers::ALT));
        assert_eq!(app.active_tab, 0);
        app.key(KeyEvent::new(KeyCode::Char('0'), KeyModifiers::ALT));
        assert_eq!(app.active_tab, 2);
        app.key(KeyEvent::new(KeyCode::Char('9'), KeyModifiers::ALT));
        assert_eq!(app.active_tab, 2);

        app.command("/tab 1").unwrap();
        assert_eq!(app.active_tab, 0);
        app.command("/tab next").unwrap();
        assert_eq!(app.active_tab, 1);
        app.command("/tab prev").unwrap();
        assert_eq!(app.active_tab, 0);
        app.command("/tab last").unwrap();
        assert_eq!(app.active_tab, 2);
        app.command("/tab back").unwrap();
        assert_eq!(app.active_tab, 0);
    }

    #[test]
    fn tab_close_mouse_and_last_tab_reset() {
        let mut app = app();
        app.document.insert("dirty");
        app.save_active_tab();
        app.request_close_tab(0);
        assert!(app.pending.is_some());

        app.confirm_choice(1);
        assert_eq!(app.tabs.len(), 1);
        assert!(!app.document.dirty());

        app.request_close_tab(0);
        assert_eq!(app.tabs.len(), 1);
        assert_eq!(app.document.text, "");
    }

    #[test]
    fn tab_mouse_title_and_plus_controls() {
        let mut app = app();
        app.tab_area = Rect::new(0, 0, 80, 1);
        app.tabs.push(Tab::new(Document::default()));

        let first_width =
            unicode_width::UnicodeWidthStr::width(tab_title_for_mouse(&app.tabs[0]).as_str())
                as u16;
        app.mouse(MouseEvent {
            kind: MouseEventKind::Down(MouseButton::Left),
            column: first_width,
            row: 0,
            modifiers: KeyModifiers::NONE,
        });
        assert_eq!(app.active_tab, 1);

        app.mouse(MouseEvent {
            kind: MouseEventKind::Down(MouseButton::Left),
            column: app
                .tabs
                .iter()
                .map(|tab| display_width(&tab_title_for_mouse(tab)) as u16)
                .sum::<u16>()
                + 1,
            row: 0,
            modifiers: KeyModifiers::NONE,
        });
        assert_eq!(app.tabs.len(), 3);
    }

    #[test]
    fn active_tab_dirty_marker_updates_immediately() {
        let mut app = app();
        assert!(!app.tabs[0].document.dirty());

        app.document.insert("unsaved");
        app.save_active_tab();
        assert!(app.tabs[0].document.dirty());

        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("draft.md");
        app.document.save(Some(&path)).unwrap();
        app.save_active_tab();
        assert!(!app.tabs[0].document.dirty());
    }

    #[test]
    fn ctrl_w_closes_current_tab_from_each_pane_in_both_profiles() {
        for profile in ["vscode", "emacs"] {
            for focus in [Focus::Editor, Focus::Chat, Focus::Files] {
                let mut a = app();
                a.bindings = Bindings::load(profile).unwrap();
                a.tabs.push(Tab::new(Document::default()));
                a.activate_tab(1);
                a.focus = focus;
                a.clipboard = "unchanged".into();
                a.composer = "keep prompt".into();
                a.key(KeyEvent::new(KeyCode::Char('w'), KeyModifiers::CONTROL));
                assert_eq!(a.tabs.len(), 1);
                assert_eq!(a.active_tab, 0);
                assert!(a.pending.is_none());
                assert!(!a.quit);
                assert_eq!(a.clipboard, "unchanged");
                assert_eq!(a.composer, "keep prompt");
                a.key(KeyEvent::new(KeyCode::Char('w'), KeyModifiers::CONTROL));
                assert_eq!(a.tabs.len(), 1);
                assert!(a.document.path.is_none());
                assert!(!a.quit);
                a.command("/keys").unwrap();
                assert!(
                    a.messages
                        .last()
                        .unwrap()
                        .text
                        .contains("close current tab | Ctrl+W")
                );
            }
        }
    }

    #[test]
    fn ctrl_w_protects_dirty_selected_text_and_supports_cancel_then_discard() {
        for profile in ["vscode", "emacs"] {
            let mut a = app();
            a.bindings = Bindings::load(profile).unwrap();
            a.document.insert("unsaved 界");
            a.document.anchor = Some(0);
            a.key(KeyEvent::new(KeyCode::Char('w'), KeyModifiers::CONTROL));
            assert!(matches!(a.pending, Some(Pending::CloseTab(0))));
            assert_eq!(a.document.text, "unsaved 界");
            assert!(
                a.clipboard.is_empty(),
                "Ctrl+W must never cut selected text"
            );
            a.key(KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE));
            assert!(a.pending.is_none());
            assert_eq!(a.document.text, "unsaved 界");
            a.key(KeyEvent::new(KeyCode::Char('w'), KeyModifiers::CONTROL));
            a.confirm_choice(1);
            assert!(a.pending.is_none());
            assert_eq!(a.tabs.len(), 1);
            assert!(a.document.text.is_empty());
            assert!(!a.quit);
        }
    }

    #[test]
    fn ctrl_tab_key_dispatches_next_and_previous() {
        let mut app = app();
        app.tabs.push(Tab::new(Document::default()));
        app.key(KeyEvent::new(KeyCode::Tab, KeyModifiers::CONTROL));
        assert_eq!(app.active_tab, 1);
        app.key(KeyEvent::new(
            KeyCode::Tab,
            KeyModifiers::CONTROL | KeyModifiers::SHIFT,
        ));
        assert_eq!(app.active_tab, 0);

        app.key(KeyEvent::new(KeyCode::Char('\t'), KeyModifiers::CONTROL));
        assert_eq!(app.active_tab, 1);
        app.key(KeyEvent::new(KeyCode::BackTab, KeyModifiers::CONTROL));
        assert_eq!(app.active_tab, 0);

        app.key(KeyEvent::new(KeyCode::PageDown, KeyModifiers::CONTROL));
        assert_eq!(app.active_tab, 1);
        app.key(KeyEvent::new(KeyCode::PageUp, KeyModifiers::CONTROL));
        assert_eq!(app.active_tab, 0);
    }

    #[test]
    fn tab_completes_without_running_and_modified_enter_inserts_newline() {
        let mut a = app();
        a.focus = Focus::Chat;
        a.compose_insert("/co");
        a.key(KeyEvent::new(KeyCode::Tab, KeyModifiers::NONE));
        assert_eq!(a.composer, "/connect ");
        assert!(a.connect.is_none());
        a.key(KeyEvent::new(KeyCode::Enter, KeyModifiers::SHIFT));
        assert_eq!(a.composer, "/connect \n");
        assert!(a.connect.is_none());
    }

    #[test]
    fn enter_submits_exact_commands_and_arguments_unchanged() {
        for input in ["/find", "/theme unknown", "/unknown", "/save \"unclosed"] {
            let mut a = app();
            a.focus = Focus::Chat;
            a.compose_insert(input);
            a.key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE));
            assert!(matches!(a.level, Level::Error));
            assert_eq!(a.composer.trim(), input);
            assert!(!a.messages.iter().any(|message| message.role == "you"));
        }
    }

    #[test]
    fn unnamed_save_commands_and_shortcut_prompt_for_filename() {
        for input in ["/sa", "/save", ""] {
            let mut a = app();
            a.document.insert("unsaved");
            if input.is_empty() {
                a.key(KeyEvent::new(KeyCode::Char('s'), KeyModifiers::CONTROL));
            } else {
                a.focus = Focus::Chat;
                a.compose_insert(input);
                a.key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE));
            }
            assert!(a.save_prompt.is_some());
            assert!(a.document.path.is_none());
            a.key(KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE));
            assert!(a.save_prompt.is_none());
            assert_eq!(a.document.text, "unsaved");
            assert!(a.document.dirty());
        }
    }

    #[test]
    fn filename_popup_saves_accepted_text_and_named_shortcut_skips_popup() {
        let dir = tempfile::tempdir().unwrap();
        let mut a = app();
        a.workspace = dir.path().to_owned();
        a.document.insert("hello");
        a.command("/demo").unwrap();
        a.command("/save").unwrap();
        a.paste("draft 界 name.md");
        a.key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE));
        assert!(a.save_prompt.is_none());
        assert_eq!(
            fs::read_to_string(dir.path().join("draft 界 name.md")).unwrap(),
            "hello"
        );
        assert!(a.proposal.is_some());
        assert!(!a.document.dirty());
        a.key(KeyEvent::new(KeyCode::Char('s'), KeyModifiers::CONTROL));
        assert!(a.save_prompt.is_none());
    }

    #[test]
    fn filename_popup_retries_empty_missing_parent_and_existing_paths() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join("existing.md"), "original").unwrap();
        let mut a = app();
        a.workspace = dir.path().to_owned();
        a.document.insert("unsaved");
        a.command("/save").unwrap();
        a.key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE));
        assert_eq!(
            a.save_prompt.as_ref().unwrap().error.as_deref(),
            Some("Enter a filename")
        );
        for path in ["missing/draft.md", "existing.md"] {
            a.save_prompt.as_mut().unwrap().input.clear();
            a.save_prompt.as_mut().unwrap().cursor = 0;
            a.paste(path);
            a.key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE));
            assert!(a.save_prompt.as_ref().unwrap().error.is_some());
            assert!(a.document.path.is_none());
            assert!(a.document.dirty());
            assert_eq!(a.save_prompt.as_ref().unwrap().input, path);
        }
        assert_eq!(
            fs::read_to_string(dir.path().join("existing.md")).unwrap(),
            "original"
        );
    }

    #[test]
    fn filename_popup_is_unicode_editable_and_paste_never_submits() {
        let mut a = app();
        a.document.insert("unchanged");
        a.compose_insert("draft prompt");
        a.command("/save").unwrap();
        a.paste("界e\u{301}\n.md\r");
        a.key(KeyEvent::new(KeyCode::Home, KeyModifiers::NONE));
        a.key(KeyEvent::new(KeyCode::Right, KeyModifiers::NONE));
        a.key(KeyEvent::new(KeyCode::Delete, KeyModifiers::NONE));
        assert_eq!(a.save_prompt.as_ref().unwrap().input, "界.md");
        a.key(KeyEvent::new(KeyCode::Backspace, KeyModifiers::NONE));
        assert_eq!(a.save_prompt.as_ref().unwrap().input, ".md");
        assert_eq!(a.document.text, "unchanged");
        assert_eq!(a.composer, "draft prompt");
        assert!(a.document.path.is_none());
    }

    #[test]
    fn unnamed_save_and_continue_resumes_pending_operation() {
        let dir = tempfile::tempdir().unwrap();
        let mut a = app();
        a.workspace = dir.path().to_owned();
        a.document.insert("unsaved");
        a.request(Pending::Quit);
        a.confirm_choice(0);
        assert!(a.save_prompt.is_some());
        a.key(KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE));
        assert!(a.pending.is_some());
        assert!(!a.quit);
        a.confirm_choice(0);
        a.paste("saved.md");
        a.key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE));
        assert!(a.quit);
        assert!(a.pending.is_none());
        assert_eq!(
            fs::read_to_string(dir.path().join("saved.md")).unwrap(),
            "unsaved"
        );
    }

    #[test]
    fn rejection_preserves_document() {
        let mut a = app();
        a.document.insert("hello");
        a.command("/demo").unwrap();
        a.key(KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE));
        assert_eq!(a.document.text, "hello");
    }
    #[test]
    fn accepted_proposal_is_undoable() {
        let mut a = app();
        a.document.insert("hello");
        a.command("/demo").unwrap();
        a.accept_proposal();
        assert_eq!(a.document.text, "HELLO");
        a.document.undo();
        assert_eq!(a.document.text, "hello");
    }
    #[test]
    fn individual_diff_blocks_apply_atomically() {
        let mut a = app();
        let original = "one\nkeep a\nkeep b\nkeep c\nkeep d\nkeep e\nkeep f\nkeep g\nkeep h\nten\n";
        let replacement =
            "ONE\nkeep a\nkeep b\nkeep c\nkeep d\nkeep e\nkeep f\nkeep g\nkeep h\nTEN\n";
        a.document.insert(original);
        a.proposal = Some(Proposal::new(
            false,
            a.document.revision,
            0..original.len(),
            original.into(),
            replacement.into(),
        ));
        assert_eq!(a.proposal.as_ref().unwrap().hunks.len(), 2);
        a.proposal.as_mut().unwrap().hunks[1].included = false;
        a.accept_proposal();
        assert_eq!(
            a.document.text,
            "ONE\nkeep a\nkeep b\nkeep c\nkeep d\nkeep e\nkeep f\nkeep g\nkeep h\nten\n"
        );
        a.document.undo();
        assert_eq!(a.document.text, original);
    }
    #[test]
    fn dedicated_change_keys_resolve_without_modal_review() {
        let mut a = app();
        a.document.insert("hello");
        a.proposal = Some(Proposal::new(
            false,
            a.document.revision,
            0..5,
            "hello".into(),
            "HELLO".into(),
        ));
        a.key(KeyEvent::new(KeyCode::Enter, KeyModifiers::CONTROL));
        assert_eq!(a.document.text, "HELLO");
        assert!(a.proposal.is_none());
        a.document.undo();
        assert_eq!(a.document.text, "hello");
    }
    #[test]
    fn manual_edit_preserves_user_work_and_closes_review() {
        let mut a = app();
        a.focus = Focus::Editor;
        a.document.insert("hello");
        a.proposal = Some(Proposal::new(
            false,
            a.document.revision,
            0..5,
            "hello".into(),
            "HELLO".into(),
        ));
        a.key(KeyEvent::new(KeyCode::Char('!'), KeyModifiers::NONE));
        assert_eq!(a.document.text, "hello!");
        assert!(a.proposal.is_none());
    }
    #[test]
    fn proposals_support_empty_documents_and_complete_deletion() {
        let insertion = Proposal::new(false, 0, 0..0, String::new(), "hello\n".into());
        assert_eq!(insertion.hunks.len(), 1);
        assert_eq!(insertion.included_replacement(), "hello\n");

        let deletion = Proposal::new(false, 0, 0..6, "hello\n".into(), String::new());
        assert_eq!(deletion.hunks.len(), 1);
        assert_eq!(deletion.included_replacement(), "");
    }
    #[test]
    fn agent_modes_are_independent_per_agent() {
        let mut a = app();
        a.config.agent_modes.clear();
        assert_eq!(a.agent_mode(), AgentMode::Chat);
        a.config
            .agent_modes
            .insert("Planner".into(), AgentMode::Agent);
        assert_eq!(a.agent_mode(), AgentMode::Agent);
        a.agent = 1;
        assert_eq!(a.agent_mode(), AgentMode::Chat);
    }

    #[test]
    fn pristine_startup_uses_planner_agent_mode_and_focuses_agent_panel() {
        let a = app();
        assert!(a.focus == Focus::Chat);
        assert_eq!(a.agents[a.agent].name, "Planner");
        assert_eq!(a.agent_mode(), AgentMode::Agent);
    }

    #[test]
    fn shift_tab_rotates_every_builtin_pair_from_both_panes_and_encodings() {
        for focus in [Focus::Editor, Focus::Chat] {
            for key in [
                KeyEvent::new(KeyCode::BackTab, KeyModifiers::SHIFT),
                KeyEvent::new(KeyCode::Tab, KeyModifiers::SHIFT),
            ] {
                let mut a = app();
                a.agents.truncate(2);
                a.agent = 1; // Blogger Chat, regardless of saved preferences.
                a.config.agent = "Blogger".into();
                a.config.agent_modes.clear();
                // Rotation must not skip Planner Chat because Planner remembers Agent.
                a.config
                    .agent_modes
                    .insert("Planner".into(), AgentMode::Agent);
                a.focus = focus;
                a.document.insert("界 draft");
                a.compose_insert("/ag"); // Must not trigger Tab completion or submission.
                let revision = a.document.revision;
                for (agent, mode) in [
                    ("Blogger", AgentMode::Agent),
                    ("Planner", AgentMode::Chat),
                    ("Planner", AgentMode::Agent),
                    ("Blogger", AgentMode::Chat),
                ] {
                    a.key(key);
                    assert_eq!(a.agents[a.agent].name, agent);
                    assert_eq!(a.config.agent, agent);
                    assert_eq!(a.agent_mode(), mode);
                    assert!(a.focus == focus);
                    assert_eq!(a.composer, "/ag");
                    assert_eq!(a.document.text, "界 draft");
                    assert_eq!(a.document.revision, revision);
                }
            }
        }
    }

    #[test]
    fn rotation_includes_custom_agents_and_single_agent_wraps_modes() {
        let mut a = app();
        a.agents.truncate(2);
        for name in ["Reviewer", "研究者"] {
            a.agents.push(Agent {
                name: name.into(),
                description: String::new(),
                instructions: "Custom instructions".into(),
            });
        }
        a.agent = 0;
        a.config.agent_modes.clear();
        let pairs = a
            .agents
            .iter()
            .enumerate()
            .flat_map(|(index, _)| AgentMode::ALL.iter().map(move |mode| (index, *mode)))
            .collect::<Vec<_>>();
        for &(index, mode) in pairs.iter().skip(1).chain(pairs.iter().take(1)) {
            a.rotate_agent_mode().unwrap();
            assert_eq!((a.agent, a.agent_mode()), (index, mode));
        }
        a.agents.truncate(1);
        for &mode in AgentMode::ALL
            .iter()
            .skip(1)
            .chain(AgentMode::ALL.iter().take(1))
        {
            a.rotate_agent_mode().unwrap();
            assert_eq!((a.agent, a.agent_mode()), (0, mode));
        }
    }

    #[test]
    fn control_g_uses_shared_mode_order_without_switching_agents() {
        let mut a = app();
        a.agent = 1;
        a.config.agent_modes.clear();
        for &mode in AgentMode::ALL
            .iter()
            .skip(1)
            .chain(AgentMode::ALL.iter().take(1))
        {
            a.key(KeyEvent::new(KeyCode::Char('g'), KeyModifiers::CONTROL));
            assert_eq!((a.agent, a.agent_mode()), (1, mode));
        }
    }

    #[test]
    fn failed_agent_preference_save_preserves_selection_and_modes() {
        let mut a = app();
        let name = a.config.agent.clone();
        let modes = a.config.agent_modes.clone();
        let index = a.agent;
        // A directory at the UI-state file path prevents atomic replacement.
        if let Some(store) = a.live.store.as_ref() {
            fs::create_dir_all(&store.root).unwrap();
            fs::create_dir_all(store.root.join("ui-state.json")).unwrap();
        } else {
            return;
        }
        assert!(a.select_agent_with_mode(1, AgentMode::Agent).is_err());
        assert_eq!(a.agent, index);
        assert_eq!(a.config.agent, name);
        assert_eq!(a.config.agent_modes, modes);
    }

    #[test]
    fn rotation_with_no_agents_returns_error_without_changing_preferences() {
        let mut a = app();
        let name = a.config.agent.clone();
        let modes = a.config.agent_modes.clone();
        a.agents.clear();
        assert!(a.rotate_agent_mode().is_err());
        assert_eq!(a.config.agent, name);
        assert_eq!(a.config.agent_modes, modes);
    }
    #[test]
    fn stale_proposal_does_not_overwrite_edits() {
        let mut a = app();
        a.document.insert("hello");
        a.command("/demo").unwrap();
        a.document.insert("!");
        a.accept_proposal();
        assert_eq!(a.document.text, "hello!");
    }
    #[test]
    fn selected_context_is_a_snapshot() {
        let mut a = app();
        a.document.insert("hello");
        a.document.move_to(0, true);
        a.command("/attach").unwrap();
        a.document.insert("new");
        assert_eq!(a.attachment.as_ref().unwrap().text, "hello");
        assert!(a.command("/demo").is_err());
    }
    #[test]
    fn current_selection_becomes_labeled_prompt_attachment() {
        let mut a = app();
        a.document.insert("one\ntwo\nthree");
        a.document.move_to(4, false);
        a.document.move_to(13, true);

        let attachment = a.selected_attachment().unwrap();
        assert_eq!(attachment.text, "two\nthree");
        assert_eq!(attachment.label, "Selected lines 2:3");
        assert_eq!(attachment.revision, a.document.revision);
        assert_eq!(attachment.range, 4..13);
    }
    #[test]
    fn single_line_selection_uses_singular_label() {
        let mut a = app();
        a.document.insert("one\ntwo\nthree");
        a.document.move_to(4, false);
        a.document.move_to(7, true);

        let attachment = a.selected_attachment().unwrap();
        assert_eq!(attachment.text, "two");
        assert_eq!(attachment.label, "Selected line 2");
    }
    #[test]
    fn quoted_commands_and_replace_are_undoable() {
        let mut a = app();
        a.document.insert("hello world hello world");
        a.command("/replace 'hello world' 'new words'").unwrap();
        assert_eq!(a.document.text, "new words new words");
        a.document.undo();
        assert_eq!(a.document.text, "hello world hello world");
    }
    #[test]
    fn default_control_line_shortcuts_move_and_delete() {
        let mut a = app();
        a.focus = Focus::Editor;
        a.document.insert("one two\nthree");
        a.document.move_to(5, false);
        a.key(KeyEvent::new(KeyCode::Char('a'), KeyModifiers::CONTROL));
        assert_eq!(a.document.cursor, 0);
        a.key(KeyEvent::new(KeyCode::Char('e'), KeyModifiers::CONTROL));
        assert_eq!(a.document.cursor, 7);
        a.document.move_to(4, false);
        a.key(KeyEvent::new(KeyCode::Char('k'), KeyModifiers::CONTROL));
        assert_eq!(a.document.text, "one \nthree");
        a.document.undo();
        assert_eq!(a.document.text, "one two\nthree");
    }
    #[test]
    fn pasted_newlines_do_not_submit() {
        let mut a = app();
        a.focus = Focus::Chat;
        let before = a.messages.len();
        a.paste("one\ntwo");
        assert_eq!(a.composer, "one\ntwo");
        assert_eq!(a.messages.len(), before);
    }
    #[test]
    fn prompt_selection_copy_cut_and_paste_are_unicode_safe_in_both_profiles() {
        for (profile, copy, cut, paste) in [
            (
                "vscode",
                KeyEvent::new(KeyCode::Char('c'), KeyModifiers::CONTROL),
                'x',
                'v',
            ),
            (
                "emacs",
                KeyEvent::new(KeyCode::Char('w'), KeyModifiers::ALT),
                'x',
                'y',
            ),
        ] {
            let mut a = app();
            a.focus = Focus::Chat;
            a.bindings = Bindings::load(profile).unwrap();
            a.compose_insert("hi 界e\u{301}👩‍💻");
            let before = a.messages.len();
            for _ in 0..3 {
                a.key(KeyEvent::new(KeyCode::Left, KeyModifiers::SHIFT));
            }
            assert_eq!(a.chat_selected_text().as_deref(), Some("界e\u{301}👩‍💻"));
            a.key(copy);
            assert_eq!(a.clipboard, "界e\u{301}👩‍💻");
            a.key(KeyEvent::new(KeyCode::Char(cut), KeyModifiers::CONTROL));
            assert_eq!(a.composer, "hi ");
            a.key(KeyEvent::new(KeyCode::Char(paste), KeyModifiers::CONTROL));
            assert_eq!(a.composer, "hi 界e\u{301}👩‍💻");
            assert!(a.composer_anchor.is_none());
            assert_eq!(a.messages.len(), before);
            assert!(a.document.text.is_empty());
        }
    }

    #[test]
    fn prompt_select_all_replacement_deletion_and_escape_preserve_unsent_text() {
        let mut a = app();
        a.focus = Focus::Chat;
        a.compose_insert("one\ntwo");
        a.key(KeyEvent::new(
            KeyCode::Char('A'),
            KeyModifiers::CONTROL | KeyModifiers::SHIFT,
        ));
        a.paste("new\nprompt");
        assert_eq!(a.composer, "new\nprompt");
        assert!(a.composer_anchor.is_none());
        a.key(KeyEvent::new(KeyCode::Left, KeyModifiers::SHIFT));
        a.key(KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE));
        assert_eq!(a.composer, "new\nprompt");
        a.key(KeyEvent::new(KeyCode::Left, KeyModifiers::SHIFT));
        a.key(KeyEvent::new(KeyCode::Delete, KeyModifiers::NONE));
        assert_eq!(a.composer, "new\npromt");
        a.key(KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE));
        assert!(a.composer.is_empty());
    }

    #[test]
    fn shifted_prompt_arrows_select_instead_of_recalling_history() {
        let mut a = app();
        a.focus = Focus::Chat;
        a.config.model = "mock".into();
        a.compose_insert("old prompt");
        a.submit();
        a.compose_insert("one\ntwo");
        a.composer_area = Rect::new(0, 0, 40, 3);
        a.key(KeyEvent::new(KeyCode::Up, KeyModifiers::SHIFT));
        a.key(KeyEvent::new(KeyCode::Up, KeyModifiers::SHIFT));
        assert_eq!(a.composer, "one\ntwo");
        assert_eq!(a.chat_selected_text().as_deref(), Some("\ntwo"));
        a.key(KeyEvent::new(KeyCode::Home, KeyModifiers::NONE));
        assert!(a.composer_anchor.is_none());
    }
    #[test]
    fn prompt_history_recalls_submissions_and_restores_draft() {
        let mut a = app();
        a.focus = Focus::Chat;
        a.config.model = "mock".into();
        a.composer_area = Rect::new(0, 0, 40, 4);
        for prompt in ["first", "second"] {
            a.compose_insert(prompt);
            a.submit();
        }
        a.compose_insert("unsent draft");

        a.key(KeyEvent::new(KeyCode::Up, KeyModifiers::NONE));
        assert_eq!(a.composer, "second");
        a.key(KeyEvent::new(KeyCode::Up, KeyModifiers::NONE));
        assert_eq!(a.composer, "first");
        a.key(KeyEvent::new(KeyCode::Up, KeyModifiers::NONE));
        assert_eq!(a.composer, "first");
        a.key(KeyEvent::new(KeyCode::Down, KeyModifiers::NONE));
        assert_eq!(a.composer, "second");
        a.key(KeyEvent::new(KeyCode::Down, KeyModifiers::NONE));
        assert_eq!(a.composer, "unsent draft");
    }
    #[test]
    fn prompt_arrows_move_visual_rows_before_recalling_history() {
        let mut a = app();
        a.focus = Focus::Chat;
        a.config.model = "mock".into();
        a.composer_area = Rect::new(0, 0, 4, 4);
        a.compose_insert("old");
        a.submit();
        a.compose_insert("abcdEF");

        a.key(KeyEvent::new(KeyCode::Up, KeyModifiers::NONE));
        assert_eq!(a.composer, "abcdEF");
        assert_eq!(a.composer_cursor, 2);
        a.key(KeyEvent::new(KeyCode::Up, KeyModifiers::NONE));
        assert_eq!(a.composer, "old");

        a.composer = "one\ntwo".into();
        a.composer_cursor = 0;
        a.stop_browsing_prompt_history();
        a.key(KeyEvent::new(KeyCode::Down, KeyModifiers::NONE));
        assert_eq!(a.composer, "one\ntwo");
        assert_eq!(a.composer_cursor, 4);
    }
    #[test]
    fn terminal_paste_populates_masked_api_key_without_touching_chat() {
        let mut a = app();
        let before = a.messages.len();
        a.command("/connect").unwrap();
        a.key(KeyEvent::new(KeyCode::Char('o'), KeyModifiers::NONE));
        a.key(KeyEvent::new(KeyCode::Char('f'), KeyModifiers::NONE));
        a.key(KeyEvent::new(KeyCode::Char('y'), KeyModifiers::NONE));
        a.paste("  secret-key\r\n");

        let wizard = a.connect.as_ref().unwrap();
        assert_eq!(wizard.secret, "secret-key");
        assert!(wizard.input.is_empty());
        assert!(a.composer.is_empty());
        assert_eq!(a.messages.len(), before);
    }
    #[test]
    fn connect_provider_list_supports_arrows_enter_and_mouse() {
        let mut a = app();
        a.command("/connect").unwrap();
        a.key(KeyEvent::new(KeyCode::Down, KeyModifiers::NONE));
        a.key(KeyEvent::new(KeyCode::Down, KeyModifiers::NONE));
        assert_eq!(a.connect.as_ref().unwrap().provider_selected, 2);
        a.key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE));
        assert_eq!(a.connect.as_ref().unwrap().provider_id, "gemini");

        a.connect = None;
        a.command("/connect").unwrap();
        a.connect_choice_area = Rect::new(10, 5, 40, CONNECT_PROVIDER_NAMES.len() as u16);
        a.mouse(MouseEvent {
            kind: MouseEventKind::Down(MouseButton::Left),
            column: 12,
            row: 8,
            modifiers: KeyModifiers::NONE,
        });
        assert_eq!(a.connect.as_ref().unwrap().provider_id, "openrouter");
    }
    #[test]
    fn connect_credential_list_supports_arrows_enter_and_mouse() {
        let mut a = app();
        a.command("/connect").unwrap();
        a.select_connect_provider_at(0);
        a.key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE));
        assert!(matches!(a.connect.as_ref().unwrap().step, ConnectStep::Env));

        a.connect.as_mut().unwrap().step = ConnectStep::Credential;
        a.connect_choice_area = Rect::new(10, 5, 40, CONNECT_CREDENTIAL_NAMES.len() as u16);
        a.mouse(MouseEvent {
            kind: MouseEventKind::Down(MouseButton::Left),
            column: 12,
            row: 6,
            modifiers: KeyModifiers::NONE,
        });
        assert!(matches!(
            a.connect.as_ref().unwrap().step,
            ConnectStep::PlaintextConfirm
        ));
    }
    #[test]
    fn saving_excludes_unaccepted_proposal() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("draft.md");
        let mut a = app();
        a.document.insert("hello");
        a.command("/demo").unwrap();
        a.document.save(Some(&path)).unwrap();
        assert_eq!(fs::read_to_string(path).unwrap(), "hello");
    }
    #[test]
    fn dirty_quit_requires_confirmation() {
        let mut a = app();
        a.document.insert("unsaved");
        a.command("/quit").unwrap();
        assert!(!a.quit);
        assert!(a.pending.is_some());
        a.key(KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE));
        assert!(!a.quit);
        assert!(a.pending.is_none());
    }
    #[test]
    fn confirmation_supports_arrows_enter_and_mouse() {
        let mut a = app();
        a.document.insert("unsaved");
        a.request(Pending::Quit);
        a.key(KeyEvent::new(KeyCode::Down, KeyModifiers::NONE));
        assert_eq!(a.popup_selected, 1);
        a.key(KeyEvent::new(KeyCode::Down, KeyModifiers::NONE));
        a.key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE));
        assert!(a.pending.is_none());
        assert!(!a.quit);

        a.request(Pending::Quit);
        a.popup_choice_area = Rect::new(10, 5, 40, 3);
        a.mouse(MouseEvent {
            kind: MouseEventKind::Down(MouseButton::Left),
            column: 12,
            row: 6,
            modifiers: KeyModifiers::NONE,
        });
        assert!(a.quit);
    }
    #[test]
    fn plaintext_warning_supports_arrows_enter_and_mouse() {
        let mut a = app();
        a.command("/connect").unwrap();
        a.select_connect_provider_at(0);
        a.select_connect_credential_at(1);
        a.key(KeyEvent::new(KeyCode::Down, KeyModifiers::NONE));
        a.key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE));
        assert!(matches!(
            a.connect.as_ref().unwrap().step,
            ConnectStep::Credential
        ));

        a.select_connect_credential_at(1);
        a.popup_choice_area = Rect::new(10, 5, 40, 2);
        a.mouse(MouseEvent {
            kind: MouseEventKind::Down(MouseButton::Left),
            column: 12,
            row: 5,
            modifiers: KeyModifiers::NONE,
        });
        assert!(matches!(
            a.connect.as_ref().unwrap().step,
            ConnectStep::SecretFile
        ));
    }
    #[test]
    fn model_picker_supports_arrows_enter_and_mouse() {
        let mut a = app();
        a.config.models = vec!["provider::one".into(), "provider::two".into()];
        a.open_model_picker();
        a.key(KeyEvent::new(KeyCode::Down, KeyModifiers::NONE));
        a.key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE));
        assert!(a.model_picker.is_none());

        a.open_model_picker();
        let selected = a.model_picker.as_ref().unwrap().models.len() - 1;
        let expected = a.model_picker.as_ref().unwrap().models[selected].clone();
        a.popup_choice_area = Rect::new(10, 5, 40, (selected + 1) as u16);
        a.mouse(MouseEvent {
            kind: MouseEventKind::Down(MouseButton::Left),
            column: 12,
            row: 5 + selected as u16,
            modifiers: KeyModifiers::NONE,
        });
        assert_eq!(a.config.model, expected);
        assert!(a.model_picker.is_none());
    }

    #[test]
    fn model_picker_filters_case_insensitive_substrings_as_the_user_types() {
        let mut a = app();
        a.config.models = vec![
            "provider::alpha-coder".into(),
            "provider::beta-chat".into(),
            "other::CODER-large".into(),
        ];
        a.open_model_picker();

        for c in "coder".chars() {
            a.key(KeyEvent::new(KeyCode::Char(c), KeyModifiers::NONE));
        }
        let picker = a.model_picker.as_ref().unwrap();
        assert_eq!(picker.query, "coder");
        assert_eq!(
            picker.models,
            vec!["other::CODER-large", "provider::alpha-coder"]
        );

        a.key(KeyEvent::new(KeyCode::Backspace, KeyModifiers::NONE));
        assert_eq!(a.model_picker.as_ref().unwrap().query, "code");
    }

    #[test]
    fn model_picker_search_handles_no_matches_and_refreshes_filtered_results() {
        let mut a = app();
        a.config.models = vec!["provider::old-chat".into()];
        a.open_model_picker();
        for c in "new".chars() {
            a.key(KeyEvent::new(KeyCode::Char(c), KeyModifiers::NONE));
        }
        assert!(a.model_picker.as_ref().unwrap().models.is_empty());

        a.key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE));
        assert!(a.model_picker.is_some());
        a.config.models.push("provider::new-chat".into());
        a.refresh_open_model_picker();

        let picker = a.model_picker.as_ref().unwrap();
        assert_eq!(picker.query, "new");
        assert_eq!(picker.models, vec!["provider::new-chat"]);
    }

    #[test]
    fn open_model_picker_reconciles_refreshed_provider_cache() {
        let mut a = app();
        a.config.providers.insert(
            "provider".into(),
            Provider {
                name: "Provider".into(),
                protocol: "openai_compatible".into(),
                base_url: "https://example.com/v1/".into(),
                credential: Credential::default(),
                models: vec!["kept".into(), "removed".into()],
            },
        );
        a.open_model_picker();
        let picker = a.model_picker.as_mut().unwrap();
        picker.selected = picker
            .models
            .iter()
            .position(|model| model == "provider::kept")
            .unwrap();

        a.config.providers.get_mut("provider").unwrap().models =
            vec!["added".into(), "kept".into()];
        a.refresh_open_model_picker();

        let picker = a.model_picker.as_ref().unwrap();
        assert!(picker.models.iter().any(|model| model == "provider::added"));
        assert!(
            !picker
                .models
                .iter()
                .any(|model| model == "provider::removed")
        );
        assert_eq!(picker.models[picker.selected], "provider::kept");
        assert!(!picker.refreshing);
    }
}
