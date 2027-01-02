//! Aureole's terminal frontend. OpenTUI owns layout, Unicode editing,
//! scrolling, Markdown and terminal cleanup. The Agent talks to the UI
//! through the same messages as the former renderer.
use std::future::Future;
fn safe_text(s: &str) -> String {
    s.chars()
        .filter(|c| !c.is_control() || matches!(c, '\n' | '\t'))
        .collect()
}
use opentui::app::AppProxy;
use opentui::input::{KeyCode, KeyEvent, KeyEventKind, Modifiers};
use opentui::prelude::*;
use std::{
    cell::RefCell,
    path::Path,
    rc::Rc,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, OnceLock,
    },
    time::Duration,
};
use tokio::sync::{oneshot, Notify};

use super::{Message, ContextInfo, ConfirmDecision, Reply, CHAT};

// The queue is lossless; the proxy only carries a coalesced wake, not individual
// text chunks. No cross-thread widget access, and no idle polling of model output.
struct Bus {
    queue: std::sync::mpsc::Sender<Message>,
    wake: AppProxy,
    pending: Arc<AtomicBool>,
}
struct Wake;
static BUS: OnceLock<Bus> = OnceLock::new();
static STOP: Notify = Notify::const_new();

pub fn enabled() -> bool {
    BUS.get().is_some()
}
pub fn send(msg: Message) {
    if let Some(bus) = BUS.get() {
        if bus.queue.send(msg).is_ok() && !bus.pending.swap(true, Ordering::AcqRel) {
            if bus.wake.send(Wake).is_err() {
                bus.pending.store(false, Ordering::Release);
            }
        }
    }
}
pub async fn interrupted() {
    tokio::select! { _ = STOP.notified()=>{}, _ = tokio::signal::ctrl_c()=>{} }
}
pub async fn choose(title: &'static str, items: Vec<(String, String)>) -> Option<String> {
    if items.is_empty() {
        send(Message::Output("No entries available.\n".into()));
        return None;
    }
    let (tx, rx) = oneshot::channel();
    send(Message::Choose(title, items, tx));
    rx.await.ok().flatten()
}
pub async fn confirm_dialog(name: String, grant_label: String, detail: String) -> ConfirmDecision {
    let (tx, rx) = oneshot::channel();
    send(Message::Confirm(name, grant_label, detail, tx));
    rx.await.unwrap_or(ConfirmDecision::Deny)
}

const STAR_ICE: Color = Color::rgb(103, 232, 249);
const HALO_CYAN: Color = Color::rgb(56, 214, 255);
const HALO_INDIGO: Color = Color::rgb(138, 128, 255);
const GOLD: Color = Color::rgb(240, 202, 115);
const CORAL: Color = Color::rgb(255, 115, 130);
const SPINNER: [&str; 10] = ["⠋", "⠙", "⠹", "⠸", "⠼", "⠴", "⠦", "⠧", "⠇", "⠏"];

const SLASH_COMMANDS: &[(&str, &str)] = &[
    ("/permissions", "Manage agent permissions & session grants"),
    ("/mode", "Switch permission mode"),
    ("/thinking", "Set reasoning effort or Hypernova"),
    ("/hypernova", "Toggle Hypernova autonomous mode"),
    ("/title", "Rename current session title"),
    ("/goal", "Set or clear session goal"),
    ("/plan", "Toggle plan mode"),
    ("/model", "Switch gateway model"),
    ("/resume", "Resume a previous session"),
    ("/new", "Start a new session"),
    ("/env", "Manage PATH & environment variables"),
    ("/clear", "Clear screen"),
    ("/history", "Show conversation history"),
    ("/help", "Show commands & shortcuts"),
    ("/exit", "Exit Aureole"),
];

struct Picker {
    title: &'static str,
    items: Vec<(String, String)>,
    reply: Reply,
}
impl Picker {
    fn filtered(&self, query: &str) -> Vec<&(String, String)> {
        let query = query.trim().to_lowercase();
        self.items
            .iter()
            .filter(|(id, label)| {
                id.to_lowercase().contains(&query) || label.to_lowercase().contains(&query)
            })
            .collect()
    }
}
struct ConfirmPrompt {
    reply: oneshot::Sender<ConfirmDecision>,
    choices: [ConfirmDecision; 3],
}

struct Screen {
    app: App,
    context: ContextInfo,
    header: Text,
    permissions: Text,
    goal: Text,
    log: ScrollBox,
    active_log: Option<Markdown>,
    composer: View,
    editor: Textarea,
    label: Text,
    info: Text,
    picker_box: View,
    filter: Input,
    choices: Select,
    slash_box: View,
    slash: Select,
    confirm_box: View,
    confirm_detail: ScrollBox,
    detail: Text,
    confirm_choices: Select,
    prompt: Option<(&'static str, Reply)>,
    picker: Option<Picker>,
    confirm: Option<ConfirmPrompt>,
    draft: Option<String>,
    history: Vec<String>,
    history_idx: Option<usize>,
    phase: usize,
    last_title: String,
}

fn project_basename(path: &str) -> String {
    let clean = path.trim_start_matches(r"\\?\");
    Path::new(clean)
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or(clean)
        .to_owned()
}
fn thinking_icon(level: &str) -> &'static str {
    match level.to_ascii_lowercase().as_str() {
        "low" | "minimal" => "☄",
        "medium" => "☾",
        "high" => "◉",
        "xhigh" => "☀",
        "max" => "◎",
        "ultra" => "✧",
        "hypernova" => "✴",
        _ => "○",
    }
}

impl Screen {
    fn build(app: &App) -> Rc<RefCell<Self>> {
        let theme = app.theme();
        let header = Text::new(app, "✦ AUREOLE")
            .fg(HALO_CYAN)
            .bold()
            .grow(1.0)
            .height(1);
        let permissions = Text::new(app, " Permissions ")
            .fg(theme.muted)
            .height(1)
            .mouse_pointer(MousePointer::POINTER);
        let goal = Text::new(app, "").fg(theme.muted).visible(false);
        let log = ScrollBox::new(app)
            .sticky(true)
            .grow(1.0)
            .min_height(0)
            .content_gap(1)
            .scrollbar_colors(HALO_INDIGO, theme.border);
        let editor = Textarea::new(app)
            .grow(1.0)
            .min_height(1)
            .bind("ctrl+j", EditorAction::Newline)
            .bind("shift+enter", EditorAction::Newline);
        let label = Text::new(app, SPINNER[0]).fg(HALO_CYAN).width(2);
        let composer = View::new(app)
            .row()
            .padding_x(1)
            .height(3)
            .border(BorderStyle::Rounded)
            .border_color(theme.border)
            .child(&label)
            .child(&editor);
        let info = Text::new(app, "").fg(theme.muted).height(1);
        let filter = Input::new(app).placeholder("Type to filter").height(1);
        let choices = Select::new(app)
            .show_description(false)
            .show_scroll_indicator(true)
            .grow(1.0)
            .selected_colors(Color::BLACK, HALO_CYAN);
        let picker_box = View::new(app)
            .border(BorderStyle::Rounded)
            .border_color(HALO_CYAN)
            .padding_x(1)
            .height(8)
            .child(&filter)
            .child(&choices)
            .visible(false);
        let slash = Select::new(app)
            .show_description(false)
            .show_scroll_indicator(true)
            .grow(1.0)
            .selected_colors(theme.highlight_fg, theme.highlight_bg);
        let slash_box = View::new(app)
            .border(BorderStyle::Rounded)
            .border_color(theme.border)
            .padding_x(1)
            .height(7)
            .child(&slash)
            .visible(false);
        let detail = Text::new(app, "");
        let confirm_detail = ScrollBox::new(app).grow(1.0).min_height(1).child(&detail);
        let confirm_choices = Select::new(app)
            .show_description(false)
            .height(3)
            .selected_colors(Color::BLACK, GOLD);
        let confirm_label = Text::new(app, " y once · a session · n deny · Esc cancel ")
            .fg(theme.muted)
            .height(1);
        let confirm_box = View::new(app)
            .border(BorderStyle::Rounded)
            .border_color(GOLD)
            .padding_x(1)
            .height(10)
            .child(&confirm_detail)
            .child(&confirm_choices)
            .child(&confirm_label)
            .visible(false);
        app.root()
            .padding_x(1)
            .gap(0)
            .child(
                &View::new(app)
                    .row()
                    .gap(1)
                    .child(&header)
                    .child(&permissions),
            )
            .child(&goal)
            .child(&log)
            .child(&picker_box)
            .child(&confirm_box)
            .child(&slash_box)
            .child(&composer)
            .child(&info);
        let state = Rc::new(RefCell::new(Self {
            app: app.clone(),
            context: ContextInfo::default(),
            header,
            permissions,
            goal,
            log,
            active_log: None,
            composer,
            editor,
            label,
            info,
            picker_box,
            filter,
            choices,
            slash_box,
            slash,
            confirm_box,
            confirm_detail,
            detail,
            confirm_choices,
            prompt: None,
            picker: None,
            confirm: None,
            draft: None,
            history: Vec::new(),
            history_idx: None,
            phase: 0,
            last_title: String::new(),
        }));
        {
            let weak = Rc::downgrade(&state);
            app.on_key_capture(move |cx, key| {
                if let Some(s) = weak.upgrade() {
                    if s.borrow_mut().key(key) {
                        cx.prevent_default();
                        cx.stop_propagation();
                    }
                }
            });
        }
        let defer_slash = {
            let weak = Rc::downgrade(&state);
            move |cx: &mut Cx<'_>, _: &str| {
                let w = weak.clone();
                cx.defer(move |_| {
                    if let Some(s) = w.upgrade() {
                        s.borrow_mut().refresh_composer();
                    }
                });
            }
        };
        state.borrow().editor.on_change(defer_slash);
        {
            let weak = Rc::downgrade(&state);
            state.borrow().filter.on_change(move |cx, _| {
                let weak = weak.clone();
                cx.defer(move |_| {
                    if let Some(s) = weak.upgrade() {
                        s.borrow_mut().refresh_picker(true);
                    }
                });
            });
        }
        {
            let weak = Rc::downgrade(&state);
            state.borrow().choices.on_select(move |_, i, _| {
                if let Some(s) = weak.upgrade() {
                    s.borrow_mut().finish_picker(Some(i));
                }
            });
        }
        {
            let weak = Rc::downgrade(&state);
            state.borrow().slash.on_select(move |_, i, _| {
                if let Some(s) = weak.upgrade() {
                    let mut s = s.borrow_mut();
                    if let Some((name, _)) = s.slash_matches().get(i) {
                        s.submit((*name).to_owned());
                    }
                }
            });
        }
        {
            let weak = Rc::downgrade(&state);
            state.borrow().confirm_choices.on_select(move |_, i, _| {
                if let Some(s) = weak.upgrade() {
                    let mut s = s.borrow_mut();
                    if let Some(c) = s.confirm.as_ref() {
                        let decision = c.choices[i.min(2)];
                        s.finish_confirm(decision);
                    }
                }
            });
        }
        {
            let weak = Rc::downgrade(&state);
            state.borrow().permissions.on_click(move |_, _| {
                if let Some(s) = weak.upgrade() {
                    let mut s = s.borrow_mut();
                    if s.is_chat() && s.picker.is_none() && s.confirm.is_none() {
                        s.command_preserving_draft("/permissions");
                    }
                }
            });
        }
        {
            let weak = Rc::downgrade(&state);
            app.on_resize(move |_, _, h| {
                if let Some(s) = weak.upgrade() {
                    s.borrow_mut().fit_overlays(h);
                }
            });
        }
        state.borrow_mut().sync_chrome();
        state.borrow().editor.focus();
        state
    }

    fn is_chat(&self) -> bool {
        self.prompt
            .as_ref()
            .is_some_and(|(label, _)| *label == CHAT)
    }
    fn slash_matches(&self) -> Vec<(&'static str, &'static str)> {
        let text = self.editor.text();
        if !self.is_chat()
            || self.picker.is_some()
            || self.confirm.is_some()
            || !text.starts_with('/')
            || text.contains(char::is_whitespace)
        {
            return Vec::new();
        }
        let query = text.to_lowercase();
        SLASH_COMMANDS
            .iter()
            .copied()
            .filter(|(name, _)| name.starts_with(&query))
            .collect()
    }
    fn seal_log(&mut self) {
        if let Some(markdown) = self.active_log.take() {
            markdown.streaming(false);
        }
    }
    fn append(&mut self, delta: &str) {
        if delta.is_empty() {
            return;
        }
        let markdown = self.active_log.get_or_insert_with(|| {
            let markdown = Markdown::new(&self.app).streaming(true);
            self.log.add(&markdown);
            markdown
        });
        markdown.append(&safe_text(delta));
    }
    fn append_user(&mut self, text: &str) {
        self.seal_log();
        self.log.add(
            &View::new(&self.app)
                .padding_x(1)
                .border(BorderStyle::Rounded)
                .border_color(self.app.theme().border)
                .title(" You ")
                .child(&Text::new(&self.app, safe_text(text))),
        );
        self.log.scroll_to_bottom();
    }
    fn clear_log(&mut self) {
        self.seal_log();
        self.log.clear();
        self.log.scroll_to(0.0, 0.0);
    }
    fn update(&mut self, msg: Message) {
        match msg {
            Message::Output(s) => {
                self.append(&s);
                return;
            }
            Message::Context(context) => self.context = context,
            Message::Prompt(label, reply) => {
                self.seal_log();
                self.prompt = Some((label, reply));
                self.editor.set_text(if label == CHAT {
                    self.draft.take().unwrap_or_else(|| self.editor.text())
                } else {
                    if !self.editor.text().is_empty() && self.draft.is_none() {
                        self.draft = Some(self.editor.text());
                    }
                    String::new()
                });
                self.history_idx = None;
                self.log.scroll_to_bottom();
            }
            Message::Choose(title, items, reply) => {
                self.picker = Some(Picker {
                    title,
                    items,
                    reply,
                });
                self.filter.set_value("");
                self.refresh_picker(true);
            }
            Message::Confirm(name, grant_label, detail, reply) => {
                self.confirm = Some(ConfirmPrompt {
                    reply,
                    choices: [
                        ConfirmDecision::AllowOnce,
                        ConfirmDecision::AllowSession,
                        ConfirmDecision::Deny,
                    ],
                });
                self.confirm_box.title(format!(" {} ", safe_text(&name)));
                self.detail.set_text(safe_text(&detail));
                self.confirm_detail.scroll_to(0.0, 0.0);
                self.confirm_choices
                    .options([
                        "Allow once".to_owned(),
                        format!("Allow {} for this session", safe_text(&grant_label)),
                        "Deny".to_owned(),
                    ])
                    .select(0);
            }
            Message::Reset => {
                self.clear_log();
                self.draft = None;
                self.editor.set_text("");
            }
        }
        self.sync_chrome();
    }
    fn refresh_picker(&mut self, reset: bool) {
        let Some(picker) = &self.picker else {
            return;
        };
        let rows: Vec<_> = picker
            .filtered(&self.filter.value())
            .iter()
            .map(|(_, label)| safe_text(label))
            .collect();
        self.picker_box
            .title(format!(" {} · {} ", picker.title, rows.len()));
        self.choices.options(rows);
        if reset {
            self.choices.select(0);
        }
        self.fit_overlays(self.app.root().rect().height as u16);
    }
    fn fit_overlays(&mut self, terminal_height: u16) {
        // These are viewport sizes, not limits on choices, input or history.
        let room = terminal_height.saturating_sub(7).max(3) as u32;
        self.picker_box.height(
            room.min((self.choices.option_count() as u32 + 3).max(4))
                .min(12),
        );
        self.slash_box.height(
            room.min(self.slash.option_count() as u32 + 2)
                .max(3)
                .min(10),
        );
        self.confirm_box.height(room.min(14).max(6));
        self.composer.height(self.composer_height());
    }
    fn composer_height(&self) -> u32 {
        (self.editor.text().lines().count().max(1) as u32 + 2)
            .min((self.app.root().rect().height as u32 / 3).max(3))
    }
    fn refresh_composer(&mut self) {
        let slash = self.slash_matches();
        self.slash_box.visible(!slash.is_empty());
        if !slash.is_empty() {
            let chosen = self.slash.selected();
            self.slash
                .options(
                    slash
                        .iter()
                        .map(|(name, desc)| format!("{name:<14} {desc}")),
                )
                .select(chosen.min(slash.len() - 1));
        }
        self.fit_overlays(self.app.root().rect().height as u16);
        self.composer
            .border_color(if self.prompt.is_some() && !self.editor.text().is_empty() {
                HALO_CYAN
            } else {
                self.app.theme().border
            });
    }
    fn sync_chrome(&mut self) {
        let c = &self.context;
        let effective = if c.effective_mode.is_empty() {
            &c.mode
        } else {
            &c.effective_mode
        };
        let display_title = if c.title.trim().is_empty() || c.title == "Aureole terminal" {
            project_basename(&c.project)
        } else {
            safe_text(&c.title)
        };
        self.header.set_text(vec![
            "◐✦ AUREOLE ".fg(STAR_ICE).bold(),
            safe_text(&display_title).fg(self.app.theme().foreground),
        ]);
        let mode_text = if c.collaboration_mode == "plan" {
            format!("PLAN · {effective}")
        } else {
            effective.to_ascii_uppercase()
        };
        let mode_text = if c.session_grants > 0 {
            format!("{mode_text} +{}", c.session_grants)
        } else {
            mode_text
        };
        self.permissions
            .set_text(format!(" {mode_text} "))
            .fg(match effective.as_str() {
                "auto" | "yolo" => CORAL,
                "acceptEdits" => GOLD,
                "readonly" => STAR_ICE,
                _ => self.app.theme().muted,
            });
        self.goal
            .set_text(format!("◆ {}", safe_text(&c.goal)))
            .visible(!c.goal.is_empty());
        let title = format!(
            "✦ Aureole{} — {}",
            if self.confirm.is_some() {
                " [Approval]"
            } else if self.prompt.is_none() {
                " (Working…)"
            } else {
                ""
            },
            safe_text(&display_title)
        );
        if self.last_title != title {
            self.app.set_title(&title);
            self.last_title = title;
        }
        self.picker_box.visible(self.picker.is_some());
        self.confirm_box.visible(self.confirm.is_some());
        self.composer
            .visible(self.picker.is_none() && self.confirm.is_none());
        if self.confirm.is_some() {
            self.confirm_choices.focus();
        } else if self.picker.is_some() {
            self.filter.focus();
        } else {
            self.editor.focus();
        }
        self.label.set_text(if self.prompt.is_some() {
            "❯"
        } else {
            SPINNER[self.phase % SPINNER.len()]
        });
        self.editor
            .placeholder(if let Some((label, _)) = &self.prompt {
                if *label == CHAT {
                    "Ask Aureole…"
                } else {
                    label.trim()
                }
            } else {
                "Working… type a draft or press Esc to interrupt"
            });
        let model = if c.model.is_empty() {
            "no model".to_owned()
        } else {
            safe_text(&c.model)
        };
        let thinking = if c.thinking.is_empty() || c.thinking == "off" {
            String::new()
        } else {
            format!(
                " · {} {}",
                thinking_icon(&c.thinking),
                safe_text(&c.thinking)
            )
        };
        let keys = if self.confirm.is_some() {
            "y once · a session · n deny"
        } else if self.picker.is_some() {
            "↑↓ select · Enter confirm · Esc cancel"
        } else if self.prompt.is_none() {
            "Esc interrupt · wheel scroll"
        } else {
            "/ commands · Shift+Tab mode"
        };
        self.info.set_text(format!("{model}{thinking}  ·  {keys}"));
        self.refresh_composer();
    }
    fn tick(&mut self) {
        if self.prompt.is_none() && self.picker.is_none() && self.confirm.is_none() {
            self.phase = self.phase.wrapping_add(1);
            self.label.set_text(SPINNER[self.phase % SPINNER.len()]);
        }
    }
    fn finish_picker(&mut self, at: Option<usize>) {
        if let Some(p) = self.picker.take() {
            let choice = at.and_then(|i| {
                p.filtered(&self.filter.value())
                    .get(i)
                    .map(|(id, _)| id.clone())
            });
            let _ = p.reply.send(choice);
        }
        self.sync_chrome();
    }
    fn finish_confirm(&mut self, decision: ConfirmDecision) {
        if let Some(c) = self.confirm.take() {
            let _ = c.reply.send(decision);
        }
        self.sync_chrome();
    }
    fn command_preserving_draft(&mut self, command: &str) {
        self.draft = Some(self.editor.text());
        self.editor.set_text("");
        if let Some((_, reply)) = self.prompt.take() {
            let _ = reply.send(Some(command.to_owned()));
        }
        self.sync_chrome();
    }
    fn submit(&mut self, line: String) {
        let chat = self.is_chat();
        if chat && line.trim().is_empty() {
            return;
        }
        if chat && self.context.model.trim().is_empty() && !line.trim_start().starts_with('/') {
            self.append("\nNo model selected. Type /model to choose one.\n");
            self.seal_log();
            self.log.scroll_to_bottom();
            return;
        }
        if let Some((_, reply)) = self.prompt.take() {
            if chat && !line.trim_start().starts_with('/') {
                if self.history.last().map(String::as_str) != Some(line.trim()) {
                    self.history.push(line.trim().to_owned());
                }
                self.append_user(&line);
            }
            self.editor.set_text("");
            self.history_idx = None;
            let _ = reply.send(Some(line));
        }
        self.sync_chrome();
    }
    fn key(&mut self, key: &KeyEvent) -> bool {
        use KeyCode::*;
        if key.kind == KeyEventKind::Release {
            return false;
        }
        let mods = key.modifiers.without_locks();
        if key.matches("ctrl+c") {
            if self.confirm.is_some() {
                self.finish_confirm(ConfirmDecision::Deny);
            } else if self.picker.is_some() {
                self.finish_picker(None);
            } else if self.is_chat() && !self.editor.text().is_empty() {
                self.editor.set_text("");
                self.refresh_composer();
            } else {
                STOP.notify_one();
            }
            return true;
        }
        if let Some(confirm) = &self.confirm {
            let index = self.confirm_choices.selected();
            let chosen = match key.code {
                Char('y' | 'Y') => Some(ConfirmDecision::AllowOnce),
                Char('a' | 'A') => Some(ConfirmDecision::AllowSession),
                Char('n' | 'N') | Escape => Some(ConfirmDecision::Deny),
                Enter => Some(confirm.choices[index.min(2)]),
                Right | Tab => {
                    self.confirm_choices.select((index + 1) % 3);
                    None
                }
                Left | BackTab => {
                    self.confirm_choices.select((index + 2) % 3);
                    None
                }
                Up => {
                    self.confirm_detail.scroll_by(0.0, -1.0);
                    None
                }
                Down => {
                    self.confirm_detail.scroll_by(0.0, 1.0);
                    None
                }
                PageUp => {
                    self.confirm_detail.perform(ScrollAction::PageUp);
                    None
                }
                PageDown => {
                    self.confirm_detail.perform(ScrollAction::PageDown);
                    None
                }
                _ => None,
            };
            if let Some(decision) = chosen {
                self.finish_confirm(decision);
            }
            return true;
        }
        if self.picker.is_some() {
            let index = self.choices.selected();
            let count = self.choices.option_count();
            match key.code {
                Up => {
                    self.choices.select(index.saturating_sub(1));
                }
                Down => {
                    self.choices
                        .select((index + 1).min(count.saturating_sub(1)));
                }
                PageUp => {
                    self.choices.select(index.saturating_sub(5));
                }
                PageDown => {
                    self.choices
                        .select((index + 5).min(count.saturating_sub(1)));
                }
                Home => {
                    self.choices.select(0);
                }
                End => {
                    self.choices.select(count.saturating_sub(1));
                }
                Escape => self.finish_picker(None),
                Enter => self.finish_picker(Some(index)),
                Tab | BackTab => self.filter.focus(),
                _ => return false,
            }
            return true;
        }
        match key.code {
            PageUp => {
                self.log.perform(ScrollAction::PageUp);
                return true;
            }
            PageDown => {
                self.log.perform(ScrollAction::PageDown);
                return true;
            }
            Home if mods.contains(Modifiers::CTRL) => {
                self.log.scroll_to(0.0, 0.0);
                return true;
            }
            End if mods.contains(Modifiers::CTRL) => {
                self.log.scroll_to_bottom();
                return true;
            }
            Char('u') if mods.contains(Modifiers::CTRL) => {
                self.log.scroll_by(0.0, -12.0);
                return true;
            }
            Char('l') if mods.contains(Modifiers::CTRL) => {
                if self.is_chat() {
                    self.clear_log();
                }
                return true;
            }
            Char('d') if mods.contains(Modifiers::CTRL) => {
                if self.is_chat() && self.editor.text().is_empty() {
                    if let Some((_, reply)) = self.prompt.take() {
                        let _ = reply.send(None);
                    }
                } else {
                    self.log.scroll_by(0.0, 12.0);
                }
                return true;
            }
            _ => {}
        }
        if self.prompt.is_none() {
            match key.code {
                Escape => STOP.notify_one(),
                Enter if mods.is_empty() => {}
                _ => return false,
            }
            return true;
        }
        if self.is_chat() && (key.code == BackTab || key.matches("shift+tab")) {
            self.command_preserving_draft("/__cycle_mode");
            return true;
        }
        let slash = self.slash_matches();
        if !slash.is_empty() {
            let index = self.slash.selected().min(slash.len() - 1);
            match key.code {
                Up => {
                    self.slash.select(index.saturating_sub(1));
                }
                Down => {
                    self.slash.select((index + 1).min(slash.len() - 1));
                }
                Tab => {
                    self.editor.set_text(slash[index].0);
                    self.refresh_composer();
                }
                Escape => {
                    self.editor.set_text("");
                    self.refresh_composer();
                }
                Enter if mods.is_empty() => self.submit(slash[index].0.to_owned()),
                _ => return false,
            }
            return true;
        }
        if self.is_chat() && !self.editor.text().contains('\n') && !self.history.is_empty() {
            match key.code {
                Up if mods.is_empty() => {
                    let i = self
                        .history_idx
                        .map_or(self.history.len() - 1, |i| i.saturating_sub(1));
                    self.history_idx = Some(i);
                    self.editor.set_text(&self.history[i]);
                    self.refresh_composer();
                    return true;
                }
                Down if mods.is_empty() && self.history_idx.is_some() => {
                    let i = self.history_idx.unwrap() + 1;
                    self.history_idx = (i < self.history.len()).then_some(i);
                    self.editor
                        .set_text(self.history.get(i).map(String::as_str).unwrap_or(""));
                    self.refresh_composer();
                    return true;
                }
                _ => {}
            }
        }
        match key.code {
            Enter if mods.is_empty() => {
                self.submit(self.editor.text());
                true
            }
            Enter | LineFeed => {
                self.editor.insert("\n");
                self.refresh_composer();
                true
            }
            Escape if !self.is_chat() => {
                self.submit("/cancel".into());
                true
            }
            _ => false,
        }
    }
}

#[cfg(windows)]
mod win_icon {
    use windows::Win32::{
        Foundation::{HWND, LPARAM, WPARAM},
        UI::WindowsAndMessaging::{
            CreateIconFromResourceEx, DestroyIcon, SendMessageW, HICON, ICON_BIG, ICON_SMALL,
            LR_DEFAULTCOLOR, WM_SETICON,
        },
    };

    extern "system" {
        fn GetConsoleWindow() -> HWND;
    }

    fn extract_ico_image(ico: &[u8], target: u8) -> Option<&[u8]> {
        if ico.len() < 6 {
            return None;
        }
        let count = u16::from_le_bytes([ico[4], ico[5]]) as usize;
        if ico.len() < 6 + count * 16 {
            return None;
        }
        let mut best: Option<(u32, usize, usize)> = None;
        for i in 0..count {
            let off = 6 + i * 16;
            let w = if ico[off] == 0 { 255 } else { ico[off] };
            let size =
                u32::from_le_bytes([ico[off + 8], ico[off + 9], ico[off + 10], ico[off + 11]])
                    as usize;
            let img_off =
                u32::from_le_bytes([ico[off + 12], ico[off + 13], ico[off + 14], ico[off + 15]])
                    as usize;
            if img_off
                .checked_add(size)
                .is_some_and(|end| end <= ico.len())
            {
                let diff = (w as i32 - target as i32).unsigned_abs();
                if best.is_none_or(|(best_diff, _, _)| diff < best_diff) {
                    best = Some((diff, img_off, size));
                }
            }
        }
        let (_, img_off, size) = best?;
        Some(&ico[img_off..img_off + size])
    }

    pub struct ConsoleIconGuard {
        hwnd: HWND,
        prev_small: isize,
        prev_big: isize,
        small: HICON,
        big: HICON,
    }

    impl ConsoleIconGuard {
        pub fn install(ico: &[u8]) -> Option<Self> {
            unsafe {
                let hwnd = GetConsoleWindow();
                if hwnd.0.is_null() {
                    return None;
                }
                let small_bytes = extract_ico_image(ico, 16)?;
                let big_bytes = extract_ico_image(ico, 32)?;
                let small = CreateIconFromResourceEx(
                    small_bytes,
                    true,
                    0x0003_0000,
                    16,
                    16,
                    LR_DEFAULTCOLOR,
                )
                .ok()?;
                let big =
                    CreateIconFromResourceEx(big_bytes, true, 0x0003_0000, 32, 32, LR_DEFAULTCOLOR)
                        .ok()?;
                let prev_small = SendMessageW(
                    hwnd,
                    WM_SETICON,
                    Some(WPARAM(ICON_SMALL as usize)),
                    Some(LPARAM(small.0 as isize)),
                )
                .0;
                let prev_big = SendMessageW(
                    hwnd,
                    WM_SETICON,
                    Some(WPARAM(ICON_BIG as usize)),
                    Some(LPARAM(big.0 as isize)),
                )
                .0;
                Some(Self {
                    hwnd,
                    prev_small,
                    prev_big,
                    small,
                    big,
                })
            }
        }
    }

    impl Drop for ConsoleIconGuard {
        fn drop(&mut self) {
            unsafe {
                let _ = SendMessageW(
                    self.hwnd,
                    WM_SETICON,
                    Some(WPARAM(ICON_SMALL as usize)),
                    Some(LPARAM(self.prev_small)),
                );
                let _ = SendMessageW(
                    self.hwnd,
                    WM_SETICON,
                    Some(WPARAM(ICON_BIG as usize)),
                    Some(LPARAM(self.prev_big)),
                );
                let _ = DestroyIcon(self.small);
                let _ = DestroyIcon(self.big);
            }
        }
    }
}

/// Runs one Agent session with the supplied lazy future. It may be !Send;
/// all OpenTUI widgets live on their own OS thread. `icon` is optional Windows ICO data.
pub async fn run(
    agent: impl Future<Output = Result<(), String>>,
    icon: Option<&'static [u8]>,
) -> Result<(), String> {
    #[cfg(not(windows))]
    let _ = icon;
    let (tx, rx) = std::sync::mpsc::channel();
    let pending = Arc::new(AtomicBool::new(false));
    let (ready_tx, ready_rx) = oneshot::channel();
    let mut thread = tokio::task::spawn_blocking(move || -> Result<(), String> {
        #[cfg(windows)]
        let _icon = icon.and_then(win_icon::ConsoleIconGuard::install);
        let app = App::new(
            AppOptions {
                exit_on_ctrl_c: false,
                ..AppOptions::default()
            }
            .with_theme(Theme {
                accent: HALO_CYAN,
                focus: HALO_CYAN,
                ..Theme::dark()
            })
            .with_title("✦ Aureole"),
        )
        .map_err(|e| e.to_string())?;
        let state = Screen::build(&app);
        let wake = app.proxy();
        BUS.set(Bus {
            queue: tx,
            wake: wake.clone(),
            pending: pending.clone(),
        })
        .map_err(|_| "Terminal already active")?;
        let rx = Rc::new(rx);
        let drain = {
            let state = state.clone();
            let pending = pending.clone();
            let rx = rx.clone();
            move || {
                pending.store(false, Ordering::Release);
                let mut state = state.borrow_mut();
                // Adjacent stream fragments are parsed as a batch. Never reorder
                // a prompt, context update, picker, or confirmation.
                let mut output = String::new();
                for message in rx.try_iter() {
                    match message {
                        Message::Output(s) => output.push_str(&s),
                        message => {
                            if !output.is_empty() {
                                state.append(&output);
                                output.clear();
                            }
                            state.update(message);
                        }
                    }
                }
                if !output.is_empty() {
                    state.append(&output);
                }
            }
        };
        app.on_message({
            let drain = drain.clone();
            move |_, _: &Wake| {
                drain();
            }
        });
        // Spinner only paints while working; the same drain retries the unlikely
        // case where an OpenTUI proxy wake was rejected because its queue was full.
        app.set_interval(Duration::from_millis(85), move |_| {
            drain();
            state.borrow_mut().tick();
        });
        let _ = ready_tx.send(wake);
        app.run().map_err(|e| e.to_string())
    });
    let Ok(wake) = ready_rx.await else {
        return thread.await.map_err(|e| e.to_string())?;
    };
    tokio::select! {
        result = agent => {
            let _ = wake.quit();
            let ui = thread.await.map_err(|e| e.to_string())?;
            result.and(ui)
        }
        ui = &mut thread => ui.map_err(|e| e.to_string())?,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use opentui::testing::TestApp;

    fn with_chat(app: &TestApp) -> (Rc<RefCell<Screen>>, oneshot::Receiver<Option<String>>) {
        let screen = Screen::build(app);
        let (tx, rx) = oneshot::channel();
        screen.borrow_mut().update(Message::Context(ContextInfo {
            model: "fixture-model".into(),
            ..Default::default()
        }));
        screen.borrow_mut().update(Message::Prompt(CHAT, tx));
        (screen, rx)
    }

    #[test]
    fn composer_accepts_multiline_unicode_and_recalls_history() {
        let app = TestApp::new(80, 24);
        let (screen, mut rx) = with_chat(&app);
        app.render();
        app.type_text("中文");
        app.press("shift+enter");
        app.type_text("second");
        app.press("enter");
        assert_eq!(rx.try_recv().unwrap().as_deref(), Some("中文\nsecond"));
        let (tx, mut rx) = oneshot::channel();
        screen.borrow_mut().update(Message::Prompt(CHAT, tx));
        app.press("up");
        assert_eq!(screen.borrow().editor.text(), "中文\nsecond");
        app.press("enter");
        assert_eq!(rx.try_recv().unwrap().as_deref(), Some("中文\nsecond"));
    }

    #[test]
    fn slash_model_picker_retains_draft_on_permission_cycle() {
        let app = TestApp::new(80, 24);
        let (screen, mut rx) = with_chat(&app);
        app.type_text("draft");
        app.press("shift+tab");
        assert_eq!(rx.try_recv().unwrap().as_deref(), Some("/__cycle_mode"));
        let (tx, mut rx) = oneshot::channel();
        screen.borrow_mut().update(Message::Prompt(CHAT, tx));
        assert_eq!(screen.borrow().editor.text(), "draft");
        app.press("ctrl+c");
        app.type_text("/mo");
        app.press("down");
        app.press("enter");
        assert_eq!(rx.try_recv().unwrap().as_deref(), Some("/model"));
        let (tx, mut rx) = oneshot::channel();
        screen.borrow_mut().update(Message::Choose(
            "Models",
            vec![("a".into(), "Alpha".into()), ("b".into(), "Beta".into())],
            tx,
        ));
        app.render();
        app.type_text("Beta");
        app.press("enter");
        assert_eq!(rx.try_recv().unwrap().as_deref(), Some("b"));
    }

    #[test]
    fn streaming_markdown_scrolling_and_confirm_choices() {
        let app = TestApp::new(80, 24);
        let screen = Screen::build(&app);
        screen.borrow_mut().append("# Streamed reply\n\n");
        screen
            .borrow_mut()
            .append("**important**\n\n```rust\nfn x() {}\n```\n\n");
        for i in 0..35 {
            screen.borrow_mut().append(&format!("Paragraph {i}\n\n"));
        }
        screen.borrow_mut().seal_log();
        app.render();
        let bottom = screen.borrow().log.scroll_position().1;
        app.press("ctrl+home");
        app.render();
        assert!(bottom > 0.0);
        assert_eq!(screen.borrow().log.scroll_position().1, 0.0);
        let (tx, mut rx) = oneshot::channel();
        screen.borrow_mut().update(Message::Confirm(
            "run_command".into(),
            "cargo".into(),
            "cargo test".into(),
            tx,
        ));
        app.render();
        app.press("right");
        app.press("enter");
        assert_eq!(rx.try_recv().unwrap(), ConfirmDecision::AllowSession);
        let (tx, mut rx) = oneshot::channel();
        screen.borrow_mut().update(Message::Confirm(
            "edit".into(),
            "file".into(),
            "detail".into(),
            tx,
        ));
        app.press("esc");
        assert_eq!(rx.try_recv().unwrap(), ConfirmDecision::Deny);
    }
}
