use super::safe_text;
use crossterm::{
    event::{
        self, DisableBracketedPaste, DisableMouseCapture, EnableBracketedPaste, EnableMouseCapture,
        Event, KeyCode, KeyEventKind, KeyModifiers, MouseButton, MouseEvent, MouseEventKind,
    },
    execute,
    terminal::SetTitle,
};
use ratatui::{
    prelude::*,
    widgets::{
        Block, BorderType, Clear, List, ListState, Padding, Paragraph, Scrollbar,
        ScrollbarOrientation, ScrollbarState,
    },
};
use std::{io, path::Path, sync::OnceLock, time::Duration};
use tokio::sync::{mpsc, oneshot, Notify};
use tui_textarea::TextArea;

type Reply = oneshot::Sender<Option<String>>;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum ConfirmDecision {
    AllowOnce,
    AllowSession,
    Deny,
}

pub(super) struct ContextInfo {
    pub project: String,
    pub title: String,
    pub model: String,
    pub thinking: String,
    pub mode: String,
    pub effective_mode: String,
    pub collaboration_mode: String,
    pub goal: String,
    pub session_grants: usize,
}

pub(super) enum Message {
    Output(String),
    Prompt(&'static str, Reply),
    Context(ContextInfo),
    Choose(&'static str, Vec<(String, String)>, Reply),
    Confirm(String, String, String, oneshot::Sender<ConfirmDecision>),
    Reset,
}

static BUS: OnceLock<mpsc::UnboundedSender<Message>> = OnceLock::new();
static STOP: Notify = Notify::const_new();

pub(super) fn enabled() -> bool {
    BUS.get().is_some()
}
pub(super) fn send(msg: Message) {
    if let Some(bus) = BUS.get() {
        let _ = bus.send(msg);
    }
}
pub(super) async fn interrupted() {
    tokio::select! { _ = STOP.notified()=>{}, _ = tokio::signal::ctrl_c()=>{} }
}
pub(super) async fn choose(title: &'static str, items: Vec<(String, String)>) -> Option<String> {
    if items.is_empty() {
        super::write_output("No entries available.\n");
        return None;
    }
    let (tx, rx) = oneshot::channel();
    send(Message::Choose(title, items, tx));
    rx.await.ok().flatten()
}
pub(super) async fn confirm_dialog(
    name: String,
    grant_label: String,
    detail: String,
) -> ConfirmDecision {
    let (tx, rx) = oneshot::channel();
    send(Message::Confirm(name, grant_label, detail, tx));
    rx.await.unwrap_or(ConfirmDecision::Deny)
}

struct SlashCmd {
    name: &'static str,
    desc: &'static str,
}

const SLASH_COMMANDS: &[SlashCmd] = &[
    SlashCmd { name: "/permissions", desc: "Manage agent permissions & session grants" },
    SlashCmd { name: "/mode", desc: "Switch permission mode" },
    SlashCmd { name: "/thinking", desc: "Set reasoning effort or Hypernova" },
    SlashCmd { name: "/hypernova", desc: "Toggle Hypernova autonomous mode" },
    SlashCmd { name: "/title", desc: "Rename current session title" },
    SlashCmd { name: "/goal", desc: "Set or clear session goal" },
    SlashCmd { name: "/plan", desc: "Toggle plan mode (read-only planning)" },
    SlashCmd { name: "/model", desc: "Switch gateway model" },
    SlashCmd { name: "/resume", desc: "Resume a previous session" },
    SlashCmd { name: "/new", desc: "Start a new session" },
    SlashCmd { name: "/env", desc: "Manage PATH & environment variables" },
    SlashCmd { name: "/clear", desc: "Clear screen" },
    SlashCmd { name: "/help", desc: "Show commands & shortcuts" },
    SlashCmd { name: "/exit", desc: "Exit Aureole" },
];

struct Picker {
    title: &'static str,
    items: Vec<(String, String)>,
    filter: String,
    selected: usize,
    reply: Reply,
}

impl Picker {
    fn filtered(&self) -> Vec<(usize, &(String, String))> {
        let q = self.filter.trim().to_lowercase();
        if q.is_empty() {
            return self.items.iter().enumerate().collect();
        }
        self.items
            .iter()
            .enumerate()
            .filter(|(_, (id, label))| {
                id.to_lowercase().contains(&q) || label.to_lowercase().contains(&q)
            })
            .collect()
    }
}

struct ConfirmPrompt {
    name: String,
    grant_label: String,
    detail: String,
    detail_scroll: usize,
    choice: ConfirmDecision,
    reply: oneshot::Sender<ConfirmDecision>,
}

impl ConfirmPrompt {
    fn cycle_next(&mut self) {
        self.choice = match self.choice {
            ConfirmDecision::AllowOnce => ConfirmDecision::AllowSession,
            ConfirmDecision::AllowSession => ConfirmDecision::Deny,
            ConfirmDecision::Deny => ConfirmDecision::AllowOnce,
        };
    }

    fn cycle_prev(&mut self) {
        self.choice = match self.choice {
            ConfirmDecision::AllowOnce => ConfirmDecision::Deny,
            ConfirmDecision::AllowSession => ConfirmDecision::AllowOnce,
            ConfirmDecision::Deny => ConfirmDecision::AllowSession,
        };
    }
}

#[derive(Default)]
struct Screen {
    project: String,
    title: String,
    model: String,
    thinking: String,
    mode: String,
    effective_mode: String,
    collaboration_mode: String,
    goal: String,
    session_grants: usize,
    log: String,
    scroll: usize,
    editor: TextArea<'static>,
    draft: Option<TextArea<'static>>,
    prompt: Option<(&'static str, Reply)>,
    picker: Option<Picker>,
    confirm: Option<ConfirmPrompt>,
    slash_selected: usize,
    history: Vec<String>,
    history_idx: Option<usize>,
    tick: usize,
    last_window_title: String,
    last_body_rect: Rect,
    last_scrollbar_rect: Rect,
    last_view_height: usize,
    last_max_scroll: usize,
    dragging_scrollbar: bool,
    last_mode_badge_rect: Rect,
    last_picker_rect: Rect,
    last_slash_rect: Rect,
    last_confirm_buttons: Vec<(Rect, ConfirmDecision)>,
}

// Brand palette derived from Aureole (`aster.svg`)
const STAR_ICE: Color = Color::Rgb(103, 232, 249);
const HALO_CYAN: Color = Color::Rgb(56, 214, 255);
const HALO_BLUE: Color = Color::Rgb(10, 132, 255);
const HALO_COBALT: Color = Color::Rgb(79, 134, 255);
const HALO_INDIGO: Color = Color::Rgb(138, 128, 255);
const MINT: Color = Color::Rgb(98, 221, 201);
const GOLD: Color = Color::Rgb(240, 202, 115);
const CORAL: Color = Color::Rgb(255, 115, 130);
const CODE_TINT: Color = Color::Rgb(166, 227, 233);
const MUTED: Color = Color::Rgb(126, 142, 168);
const KEY_HINT: Color = Color::Rgb(176, 192, 216);
const BORDER_DIM: Color = Color::Rgb(54, 66, 90);
const TRACK_DIM: Color = Color::Rgb(38, 48, 68);
const SURFACE: Color = Color::Rgb(18, 24, 38);
const HEADER_BG: Color = Color::Rgb(14, 19, 31);

const SPINNER: [&str; 10] = ["⠋", "⠙", "⠹", "⠸", "⠼", "⠴", "⠦", "⠧", "⠇", "⠏"];

pub(super) const CHAT: &str = "\nYou > ";

fn project_basename(path: &str) -> String {
    let clean = path.trim_start_matches(r"\\?\");
    Path::new(clean)
        .file_name()
        .map(|s| s.to_string_lossy().into_owned())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| clean.to_owned())
}

fn rect_contains(rect: Rect, col: u16, row: u16) -> bool {
    rect.width > 0
        && rect.height > 0
        && col >= rect.x
        && col < rect.x.saturating_add(rect.width)
        && row >= rect.y
        && row < rect.y.saturating_add(rect.height)
}

fn truncate_chars(s: &str, max: usize) -> String {
    let mut chars = s.chars();
    let head: String = chars.by_ref().take(max).collect();
    if chars.next().is_some() && max > 1 {
        let trimmed: String = head.chars().take(max - 1).collect();
        format!("{trimmed}…")
    } else {
        head
    }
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

fn permission_badge_style(effective: &str, configured: &str) -> (&'static str, Color, Color) {
    match effective {
        "readonly" => ("READ-ONLY", Color::Black, STAR_ICE),
        "acceptEdits" => ("ACCEPT EDITS", Color::Black, GOLD),
        "auto" => {
            if configured == "yolo" {
                ("YOLO", Color::Black, CORAL)
            } else {
                ("AUTO", Color::Black, CORAL)
            }
        }
        _ => ("CONFIRM", KEY_HINT, Color::Rgb(34, 46, 70)),
    }
}

fn lerp_rgb(a: (u8, u8, u8), b: (u8, u8, u8), t: f32) -> Color {
    let t = t.clamp(0.0, 1.0);
    let mix = |x: u8, y: u8| -> u8 { (x as f32 + (y as f32 - x as f32) * t).round() as u8 };
    Color::Rgb(mix(a.0, b.0), mix(a.1, b.1), mix(a.2, b.2))
}

fn aureole_gradient(t: f32) -> Color {
    let t = t.clamp(0.0, 1.0);
    if t < 0.42 {
        lerp_rgb((56, 214, 255), (10, 132, 255), t / 0.42)
    } else if t < 0.78 {
        lerp_rgb((10, 132, 255), (45, 98, 240), (t - 0.42) / 0.36)
    } else {
        lerp_rgb((45, 98, 240), (118, 110, 255), (t - 0.78) / 0.22)
    }
}

/// 20x20 square sub-pixel Aureole emblem: true 3/4 circle + sharp 7x7 4-point crown star.
fn sample_emblem(col: usize, py: usize) -> Option<Color> {
    const STAR: [&str; 7] = [
        "...#...",
        "...#...",
        "..###..",
        "#######",
        "..###..",
        "...#...",
        "...#...",
    ];
    let sx = col as isize - 12;
    let sy = py as isize - 1;
    if (0..7).contains(&sx) && (0..7).contains(&sy) {
        if STAR[sy as usize].as_bytes()[sx as usize] == b'#' {
            let t = (sx as f32 + sy as f32) / 12.0;
            return Some(lerp_rgb((125, 240, 255), (14, 165, 255), t));
        }
    }

    let x = col as f32 + 0.5;
    let y = py as f32 + 0.5;
    let (cx, cy) = (9.0_f32, 11.0_f32);
    let rx = x - cx;
    let ry = y - cy;
    let dist = (rx * rx + ry * ry).sqrt();
    if (6.15..=8.15).contains(&dist) && !(rx > 0.0 && ry < 0.0) {
        let t = ((x - 1.0) * 0.55 + (y - 2.0) * 0.85) / 20.0;
        return Some(aureole_gradient(t));
    }

    None
}

/// Crisp 5x8 geometric bitmap font for "AUREOLE".
fn sample_wordmark(col: usize, py: usize) -> Option<Color> {
    const GLYPHS: [[&str; 8]; 7] = [
        [".###.", "#...#", "#...#", "#####", "#...#", "#...#", "#...#", "#...#"], // A
        ["#...#", "#...#", "#...#", "#...#", "#...#", "#...#", "#...#", ".###."], // U
        ["####.", "#...#", "#...#", "####.", "#..#.", "#...#", "#...#", "#...#"], // R
        ["#####", "#....", "#....", "####.", "#....", "#....", "#....", "#####"], // E
        [".###.", "#...#", "#...#", "#...#", "#...#", "#...#", "#...#", ".###."], // O
        ["#....", "#....", "#....", "#....", "#....", "#....", "#....", "#####"], // L
        ["#####", "#....", "#....", "####.", "#....", "#....", "#....", "#####"], // E
    ];
    if py >= 8 || col >= 47 {
        return None;
    }
    let idx = col / 7;
    let gx = col % 7;
    if idx >= GLYPHS.len() || gx >= 5 {
        return None;
    }
    if GLYPHS[idx][py].as_bytes()[gx] == b'#' {
        Some(aureole_gradient(col as f32 / 46.0))
    } else {
        None
    }
}

fn build_logo_lines(wide: bool) -> Vec<Line<'static>> {
    if !wide {
        return vec![
            Line::from(vec![
                Span::styled("◐", Style::new().fg(HALO_BLUE).bold()),
                Span::styled("✦ ", Style::new().fg(STAR_ICE).bold()),
                Span::styled("A", Style::new().fg(STAR_ICE).bold()),
                Span::styled("U", Style::new().fg(HALO_CYAN).bold()),
                Span::styled("R", Style::new().fg(HALO_BLUE).bold()),
                Span::styled("E", Style::new().fg(HALO_COBALT).bold()),
                Span::styled("O", Style::new().fg(HALO_INDIGO).bold()),
                Span::styled("L", Style::new().fg(HALO_COBALT).bold()),
                Span::styled("E", Style::new().fg(HALO_CYAN).bold()),
            ])
            .alignment(Alignment::Center),
        ];
    }

    (0..10)
        .map(|row| {
            let mut spans = Vec::with_capacity(72);
            for col in 0..20 {
                let top = sample_emblem(col, row * 2);
                let bot = sample_emblem(col, row * 2 + 1);
                spans.push(match (top, bot) {
                    (Some(t), Some(b)) => Span::styled("▀", Style::new().fg(t).bg(b)),
                    (Some(t), None) => Span::styled("▀", Style::new().fg(t)),
                    (None, Some(b)) => Span::styled("▄", Style::new().fg(b)),
                    (None, None) => Span::raw(" "),
                });
            }
            spans.push(Span::raw("    "));
            if (3..7).contains(&row) {
                let wy = (row - 3) * 2;
                for col in 0..47 {
                    let top = sample_wordmark(col, wy);
                    let bot = sample_wordmark(col, wy + 1);
                    spans.push(match (top, bot) {
                        (Some(t), Some(b)) => Span::styled("▀", Style::new().fg(t).bg(b)),
                        (Some(t), None) => Span::styled("▀", Style::new().fg(t)),
                        (None, Some(b)) => Span::styled("▄", Style::new().fg(b)),
                        (None, None) => Span::raw(" "),
                    });
                }
            } else if row == 8 {
                let subtitle = "Astrism Terminal";
                spans.push(Span::styled(subtitle, Style::new().fg(MUTED)));
                spans.push(Span::raw(" ".repeat(47 - subtitle.len())));
            } else {
                spans.push(Span::raw(" ".repeat(47)));
            }
            Line::from(spans).alignment(Alignment::Center)
        })
        .collect()
}

fn style_log_lines(log: &str, width: usize) -> Vec<Line<'static>> {
    let wrap_w = width.max(12);
    let mut out = Vec::new();
    let mut in_code_block = false;

    for raw in log.trim_end_matches('\n').split('\n') {
        let expanded = raw.replace('\t', "    ");
        let trimmed = expanded.trim_start();

        if trimmed.starts_with("```") {
            in_code_block = !in_code_block;
            let lang = trimmed.trim_start_matches('`').trim();
            let rule = if in_code_block {
                if lang.is_empty() {
                    "  ╭─── code ───".to_owned()
                } else {
                    format!("  ╭─── {lang} ───")
                }
            } else {
                "  ╰────────────".to_owned()
            };
            out.push(Line::from(Span::styled(rule, Style::new().fg(BORDER_DIM))));
            continue;
        }

        if in_code_block {
            let content_w = wrap_w.saturating_sub(4).max(8);
            for chunk in textwrap::wrap(&expanded, content_w) {
                out.push(Line::from(vec![
                    Span::styled("  │ ", Style::new().fg(BORDER_DIM)),
                    Span::styled(chunk.into_owned(), Style::new().fg(CODE_TINT)),
                ]));
            }
            continue;
        }

        if let Some(rest) = expanded.strip_prefix("You >") {
            let body = rest.trim_start();
            let first_w = wrap_w.saturating_sub(3).max(8);
            for (i, chunk) in textwrap::wrap(body, first_w).into_iter().enumerate() {
                if i == 0 {
                    out.push(Line::from(vec![
                        Span::styled("❯ ", Style::new().fg(HALO_CYAN).bold()),
                        Span::styled(chunk.into_owned(), Style::new().fg(Color::White).bold()),
                    ]));
                } else {
                    out.push(Line::from(vec![
                        Span::raw("  "),
                        Span::styled(chunk.into_owned(), Style::new().fg(Color::White)),
                    ]));
                }
            }
            continue;
        }

        if let Some(rest) = expanded.strip_prefix("Aureole >") {
            let body = rest.trim_start();
            let first_w = wrap_w.saturating_sub(3).max(8);
            let wrapped = textwrap::wrap(body, first_w);
            if wrapped.is_empty() || (wrapped.len() == 1 && wrapped[0].is_empty()) {
                out.push(Line::from(vec![
                    Span::styled("✦ ", Style::new().fg(STAR_ICE).bold()),
                    Span::styled("Aureole", Style::new().fg(HALO_CYAN).bold()),
                ]));
            } else {
                for (i, chunk) in wrapped.into_iter().enumerate() {
                    if i == 0 {
                        out.push(Line::from(vec![
                            Span::styled("✦ ", Style::new().fg(STAR_ICE).bold()),
                            Span::raw(chunk.into_owned()),
                        ]));
                    } else {
                        out.push(Line::from(vec![
                            Span::raw("  "),
                            Span::raw(chunk.into_owned()),
                        ]));
                    }
                }
            }
            continue;
        }

        if let Some(tool) = expanded.strip_prefix("[done] ") {
            out.push(Line::from(vec![
                Span::styled("  ✓ ", Style::new().fg(MINT)),
                Span::styled(tool.to_owned(), Style::new().fg(MUTED)),
            ]));
            continue;
        }

        if let Some(tool) = expanded.strip_prefix("[allowed] ") {
            out.push(Line::from(vec![
                Span::styled("  ⚡ ", Style::new().fg(HALO_CYAN)),
                Span::styled(tool.to_owned(), Style::new().fg(MUTED)),
            ]));
            continue;
        }

        if let Some(tool) = expanded.strip_prefix("[failed] ") {
            out.push(Line::from(vec![
                Span::styled("  ✗ ", Style::new().fg(CORAL).bold()),
                Span::styled(tool.to_owned(), Style::new().fg(CORAL)),
            ]));
            continue;
        }

        if expanded.starts_with("Error:") {
            for chunk in textwrap::wrap(&expanded, wrap_w) {
                out.push(Line::from(Span::styled(
                    chunk.into_owned(),
                    Style::new().fg(CORAL),
                )));
            }
            continue;
        }

        if expanded.starts_with("Approval")
            || expanded.starts_with("YOLO:")
            || expanded.starts_with("acceptEdits:")
        {
            for chunk in textwrap::wrap(&expanded, wrap_w) {
                out.push(Line::from(Span::styled(
                    chunk.into_owned(),
                    Style::new().fg(GOLD),
                )));
            }
            continue;
        }

        if expanded.starts_with("✓ ") {
            for chunk in textwrap::wrap(&expanded, wrap_w) {
                out.push(Line::from(Span::styled(
                    chunk.into_owned(),
                    Style::new().fg(MINT),
                )));
            }
            continue;
        }

        if trimmed.starts_with("# ") || trimmed.starts_with("## ") || trimmed.starts_with("### ") {
            for chunk in textwrap::wrap(&expanded, wrap_w) {
                out.push(Line::from(Span::styled(
                    chunk.into_owned(),
                    Style::new().fg(HALO_CYAN).bold(),
                )));
            }
            continue;
        }

        if expanded == "Plan:" {
            out.push(Line::from(Span::styled("◆ Plan", Style::new().fg(HALO_CYAN).bold())));
            continue;
        }

        if expanded.starts_with("  [") {
            let (icon, color, rest) = if let Some(r) = expanded.strip_prefix("  [done] ") {
                ("  ✓ ", MINT, r)
            } else if let Some(r) = expanded.strip_prefix("  [completed] ") {
                ("  ✓ ", MINT, r)
            } else if let Some(r) = expanded.strip_prefix("  [in_progress] ") {
                ("  ◐ ", GOLD, r)
            } else if let Some(r) = expanded.strip_prefix("  [pending] ") {
                ("  ○ ", MUTED, r)
            } else {
                ("  • ", MUTED, expanded.trim_start())
            };
            out.push(Line::from(vec![
                Span::styled(icon, Style::new().fg(color)),
                Span::styled(rest.to_owned(), Style::new().fg(color)),
            ]));
            continue;
        }

        let color = if expanded.starts_with('[') {
            MUTED
        } else {
            Color::Reset
        };
        for chunk in textwrap::wrap(&expanded, wrap_w) {
            out.push(Line::from(Span::styled(
                chunk.into_owned(),
                Style::new().fg(color),
            )));
        }
    }

    out
}

impl Screen {
    fn is_chat_prompt(&self) -> bool {
        self.prompt.as_ref().is_some_and(|(l, _)| *l == CHAT)
    }

    fn display_title(&self) -> String {
        let t = self.title.trim();
        if !t.is_empty() && t != "Aureole terminal" {
            t.to_owned()
        } else {
            let folder = project_basename(&self.project);
            if folder.is_empty() {
                "Aureole".to_owned()
            } else {
                folder
            }
        }
    }

    fn sync_window_title(&mut self) {
        let subject = self.display_title();
        let next = if self.confirm.is_some() {
            format!("✦ Aureole [Approval] — {subject}")
        } else if self.prompt.is_none() {
            format!("✦ Aureole (Working…) — {subject}")
        } else {
            format!("✦ Aureole — {subject}")
        };
        if next != self.last_window_title {
            self.last_window_title = next.clone();
            let _ = execute!(io::stdout(), SetTitle(&next));
        }
    }

    fn slash_matches(&self) -> Vec<&'static SlashCmd> {
        if !self.is_chat_prompt() || self.picker.is_some() || self.confirm.is_some() {
            return Vec::new();
        }
        let lines = self.editor.lines();
        if lines.len() != 1 {
            return Vec::new();
        }
        let text = lines[0].as_str();
        if !text.starts_with('/') || text.contains(' ') {
            return Vec::new();
        }
        let q = text.to_lowercase();
        SLASH_COMMANDS
            .iter()
            .filter(|c| c.name.starts_with(&q))
            .collect()
    }

    fn set_editor_text(&mut self, text: &str) {
        self.editor = TextArea::default();
        self.editor.set_cursor_line_style(Style::default());
        self.editor.insert_str(text);
    }

    fn scroll_to_mouse_y(&mut self, row: u16) {
        if self.last_max_scroll == 0 || self.last_scrollbar_rect.height == 0 {
            self.scroll = 0;
            return;
        }
        let top = self.last_scrollbar_rect.y;
        let height = self.last_scrollbar_rect.height.saturating_sub(1).max(1);
        let rel = row.saturating_sub(top).min(height) as usize;
        let start = (rel * self.last_max_scroll + (height as usize / 2)) / height as usize;
        self.scroll = self.last_max_scroll.saturating_sub(start.min(self.last_max_scroll));
    }

    fn update(&mut self, msg: Message) {
        match msg {
            Message::Output(s) => self.log.push_str(&s),
            Message::Context(ctx) => {
                self.project = safe_text(&ctx.project);
                self.title = safe_text(&ctx.title);
                self.model = safe_text(&ctx.model);
                self.thinking = safe_text(&ctx.thinking);
                self.mode = safe_text(&ctx.mode);
                self.effective_mode = safe_text(&ctx.effective_mode);
                self.collaboration_mode = safe_text(&ctx.collaboration_mode);
                self.goal = safe_text(&ctx.goal);
                self.session_grants = ctx.session_grants;
            }
            Message::Prompt(label, reply) => {
                self.prompt = Some((label, reply));
                self.scroll = 0;
                self.slash_selected = 0;
                self.history_idx = None;
                self.editor = if label == CHAT {
                    self.draft.take().unwrap_or_default()
                } else {
                    TextArea::default()
                };
                self.editor.set_cursor_line_style(Style::default());
            }
            Message::Choose(title, items, reply) => {
                self.picker = Some(Picker {
                    title,
                    items,
                    filter: String::new(),
                    selected: 0,
                    reply,
                })
            }
            Message::Confirm(name, grant_label, detail, reply) => {
                self.confirm = Some(ConfirmPrompt {
                    name: safe_text(&name),
                    grant_label: safe_text(&grant_label),
                    detail: safe_text(&detail),
                    detail_scroll: 0,
                    choice: ConfirmDecision::AllowOnce,
                    reply,
                });
            }
            Message::Reset => {
                self.log.clear();
                self.draft = None;
                self.scroll = 0;
            }
        }
    }

    fn handle_mouse(&mut self, mouse: MouseEvent) -> bool {
        let col = mouse.column;
        let row = mouse.row;
        match mouse.kind {
            MouseEventKind::ScrollUp => {
                if let Some(c) = &mut self.confirm {
                    c.detail_scroll = c.detail_scroll.saturating_sub(2);
                } else if let Some(p) = &mut self.picker {
                    p.selected = p.selected.saturating_sub(1);
                } else if !self.slash_matches().is_empty() && rect_contains(self.last_slash_rect, col, row) {
                    self.slash_selected = self.slash_selected.saturating_sub(1);
                } else if self.last_max_scroll > 0 {
                    self.scroll = (self.scroll + 3).min(self.last_max_scroll);
                }
                true
            }
            MouseEventKind::ScrollDown => {
                if let Some(c) = &mut self.confirm {
                    let max_d = c.detail.lines().count().saturating_sub(4);
                    c.detail_scroll = (c.detail_scroll + 2).min(max_d);
                } else if let Some(p) = &mut self.picker {
                    let count = p.filtered().len();
                    if count > 0 {
                        p.selected = (p.selected + 1).min(count - 1);
                    }
                } else if !self.slash_matches().is_empty() && rect_contains(self.last_slash_rect, col, row) {
                    let count = self.slash_matches().len();
                    if count > 0 {
                        self.slash_selected = (self.slash_selected + 1).min(count - 1);
                    }
                } else {
                    self.scroll = self.scroll.saturating_sub(3);
                }
                true
            }
            MouseEventKind::Down(MouseButton::Left) => {
                if self.confirm.is_some() {
                    if let Some((_, decision)) = self
                        .last_confirm_buttons
                        .iter()
                        .find(|(rect, _)| rect_contains(*rect, col, row))
                        .copied()
                    {
                        let c = self.confirm.take().unwrap();
                        let _ = c.reply.send(decision);
                        return true;
                    }
                    return false;
                }
                if self.last_max_scroll > 0 && self.last_scrollbar_rect.height > 0 {
                    let sb = self.last_scrollbar_rect;
                    let hit_x = col >= sb.x.saturating_sub(1) && col <= sb.x.saturating_add(1);
                    let hit_y = row >= sb.y && row < sb.y.saturating_add(sb.height);
                    if hit_x && hit_y {
                        self.dragging_scrollbar = true;
                        self.scroll_to_mouse_y(row);
                        return true;
                    }
                }
                if self.is_chat_prompt()
                    && self.picker.is_none()
                    && rect_contains(self.last_mode_badge_rect, col, row)
                {
                    self.draft = Some(std::mem::take(&mut self.editor));
                    if let Some((_, tx)) = self.prompt.take() {
                        let _ = tx.send(Some("/permissions".into()));
                    }
                    return true;
                }
                false
            }
            MouseEventKind::Drag(MouseButton::Left) => {
                if self.dragging_scrollbar {
                    self.scroll_to_mouse_y(row);
                    return true;
                }
                false
            }
            MouseEventKind::Up(MouseButton::Left) => {
                let was_dragging = self.dragging_scrollbar;
                self.dragging_scrollbar = false;
                was_dragging
            }
            _ => false,
        }
    }

    fn key(&mut self, event: Event) -> bool {
        if let Event::Mouse(mouse) = event {
            return self.handle_mouse(mouse);
        }
        if let Event::Resize(_, _) = event {
            return true;
        }
        if let Event::Paste(s) = event {
            if self.picker.is_none() && self.confirm.is_none() {
                let editor = if self.prompt.is_some() {
                    &mut self.editor
                } else {
                    self.draft.get_or_insert_with(TextArea::default)
                };
                editor.insert_str(safe_text(&s.replace("\r\n", "\n").replace('\r', "\n")));
                return true;
            }
            return false;
        }
        let Event::Key(key) = event else { return false };
        if key.kind == KeyEventKind::Release {
            return false;
        }
        self.handle_key_event(key);
        true
    }

    fn handle_key_event(&mut self, key: crossterm::event::KeyEvent) {
        use KeyCode::*;

        // 1. Ctrl+C: close overlay / clear input / interrupt turn / exit when idle & empty
        if key.code == Char('c') && key.modifiers.contains(KeyModifiers::CONTROL) {
            if let Some(c) = self.confirm.take() {
                let _ = c.reply.send(ConfirmDecision::Deny);
            } else if let Some(p) = self.picker.take() {
                let _ = p.reply.send(None);
            } else if self.is_chat_prompt() && !self.editor.is_empty() {
                self.set_editor_text("");
                self.slash_selected = 0;
            } else {
                STOP.notify_one();
            }
            return;
        }

        // 2. Interactive 3-way confirmation prompt (Allow once / Allow for session / Deny)
        if let Some(c) = &mut self.confirm {
            match key.code {
                Right | Tab => c.cycle_next(),
                Left | BackTab => c.cycle_prev(),
                Up => c.detail_scroll = c.detail_scroll.saturating_sub(1),
                Down => {
                    let max_d = c.detail.lines().count().saturating_sub(4);
                    c.detail_scroll = (c.detail_scroll + 1).min(max_d);
                }
                Char('y') | Char('Y') => {
                    let c = self.confirm.take().unwrap();
                    let _ = c.reply.send(ConfirmDecision::AllowOnce);
                }
                Char('a') | Char('A') => {
                    let c = self.confirm.take().unwrap();
                    let _ = c.reply.send(ConfirmDecision::AllowSession);
                }
                Char('n') | Char('N') | Esc => {
                    let c = self.confirm.take().unwrap();
                    let _ = c.reply.send(ConfirmDecision::Deny);
                }
                Enter => {
                    let c = self.confirm.take().unwrap();
                    let _ = c.reply.send(c.choice);
                }
                _ => {}
            }
            return;
        }

        // 3. Searchable inline picker (/model, /resume, /permissions, /thinking, /env)
        if let Some(p) = &mut self.picker {
            match key.code {
                Up => p.selected = p.selected.saturating_sub(1),
                Down => {
                    let count = p.filtered().len();
                    if count > 0 {
                        p.selected = (p.selected + 1).min(count - 1);
                    }
                }
                Home => p.selected = 0,
                End => {
                    let count = p.filtered().len();
                    p.selected = count.saturating_sub(1);
                }
                Backspace => {
                    p.filter.pop();
                    p.selected = 0;
                }
                Esc => {
                    let p = self.picker.take().unwrap();
                    let _ = p.reply.send(None);
                }
                Enter => {
                    let chosen = p
                        .filtered()
                        .get(p.selected)
                        .map(|(_, (id, _))| id.clone());
                    let p = self.picker.take().unwrap();
                    let _ = p.reply.send(chosen);
                }
                Char(ch) if !key.modifiers.contains(KeyModifiers::CONTROL) => {
                    p.filter.push(ch);
                    p.selected = 0;
                }
                _ => {}
            }
            return;
        }

        // 4. Viewport scrolling
        let page_step = self.last_view_height.saturating_sub(2).max(4);
        match key.code {
            PageUp => {
                self.scroll = (self.scroll + page_step).min(self.last_max_scroll);
                return;
            }
            PageDown => {
                self.scroll = self.scroll.saturating_sub(page_step);
                return;
            }
            Home if key.modifiers.contains(KeyModifiers::CONTROL) => {
                self.scroll = self.last_max_scroll;
                return;
            }
            End if key.modifiers.contains(KeyModifiers::CONTROL) => {
                self.scroll = 0;
                return;
            }
            Char('u') if key.modifiers.contains(KeyModifiers::CONTROL) => {
                self.scroll = (self.scroll + 12).min(self.last_max_scroll);
                return;
            }
            Char('l') if key.modifiers.contains(KeyModifiers::CONTROL) => {
                if self.is_chat_prompt() {
                    self.log.clear();
                    self.scroll = 0;
                }
                return;
            }
            _ => {}
        }

        // 5. While Aureole is working: Esc interrupts, otherwise edit next-turn draft
        let Some((label, _)) = &self.prompt else {
            let editor = self.draft.get_or_insert_with(TextArea::default);
            editor.set_cursor_line_style(Style::default());
            match key.code {
                Esc => STOP.notify_one(),
                Enter if key.modifiers.is_empty() => {}
                Enter => editor.insert_newline(),
                Char('j') if key.modifiers.contains(KeyModifiers::CONTROL) => {
                    editor.insert_newline()
                }
                _ => {
                    editor.input(key);
                }
            }
            return;
        };

        let chat = *label == CHAT;

        // 6. Ctrl+D on empty chat input exits cleanly; otherwise scrolls down
        if key.code == Char('d') && key.modifiers.contains(KeyModifiers::CONTROL) {
            if chat && self.editor.is_empty() {
                if let Some((_, tx)) = self.prompt.take() {
                    let _ = tx.send(None);
                }
            } else {
                self.scroll = self.scroll.saturating_sub(12);
            }
            return;
        }

        // 7. Shift+Tab cycles permission mode right from the composer
        if chat && key.code == BackTab {
            self.draft = Some(std::mem::take(&mut self.editor));
            if let Some((_, tx)) = self.prompt.take() {
                let _ = tx.send(Some("/__cycle_mode".into()));
            }
            return;
        }

        // 8. Live slash-command autocomplete navigation
        let slash = self.slash_matches();
        if !slash.is_empty() {
            match key.code {
                Up => {
                    self.slash_selected = self.slash_selected.saturating_sub(1);
                    return;
                }
                Down => {
                    self.slash_selected = (self.slash_selected + 1).min(slash.len() - 1);
                    return;
                }
                Tab => {
                    let idx = self.slash_selected.min(slash.len() - 1);
                    let name = slash[idx].name;
                    self.set_editor_text(name);
                    self.slash_selected = 0;
                    return;
                }
                Esc => {
                    self.set_editor_text("");
                    self.slash_selected = 0;
                    return;
                }
                Enter if key.modifiers.is_empty() => {
                    let idx = self.slash_selected.min(slash.len() - 1);
                    let chosen = slash[idx].name.to_owned();
                    let (_, tx) = self.prompt.take().unwrap();
                    self.scroll = 0;
                    self.slash_selected = 0;
                    let _ = tx.send(Some(chosen));
                    return;
                }
                _ => {}
            }
        }

        // 9. Prompt history navigation (Up/Down on single-line composer)
        if chat && self.editor.lines().len() == 1 && !self.history.is_empty() {
            match key.code {
                Up => {
                    let next = match self.history_idx {
                        None => self.history.len() - 1,
                        Some(i) => i.saturating_sub(1),
                    };
                    self.history_idx = Some(next);
                    let item = self.history[next].clone();
                    self.set_editor_text(&item);
                    return;
                }
                Down if self.history_idx.is_some() => {
                    let idx = self.history_idx.unwrap();
                    if idx + 1 < self.history.len() {
                        let next = idx + 1;
                        self.history_idx = Some(next);
                        let item = self.history[next].clone();
                        self.set_editor_text(&item);
                    } else {
                        self.history_idx = None;
                        self.set_editor_text("");
                    }
                    return;
                }
                _ => {}
            }
        }

        // 10. Normal composer editing & submit
        let line = match key.code {
            Enter if key.modifiers.is_empty() => self.editor.lines().join("\n"),
            Enter => {
                self.editor.insert_newline();
                return;
            }
            Char('j') if key.modifiers.contains(KeyModifiers::CONTROL) => {
                self.editor.insert_newline();
                return;
            }
            Esc if !chat => "/cancel".into(),
            _ => {
                self.editor.input(key);
                self.slash_selected = 0;
                return;
            }
        };

        if chat && line.trim().is_empty() {
            return;
        }
        if chat && self.model.is_empty() && !line.trim_start().starts_with('/') {
            self.log
                .push_str("\nNo model selected. Type /model to choose one.\n");
            self.scroll = 0;
            return;
        }

        let (_, tx) = self.prompt.take().unwrap();
        if chat && !line.trim_start().starts_with('/') {
            if self.history.last().map(String::as_str) != Some(line.trim()) {
                self.history.push(line.trim().to_owned());
            }
            self.log
                .push_str(&format!("\nYou > {}\n", safe_text(&line)));
        }
        self.scroll = 0;
        self.slash_selected = 0;
        self.history_idx = None;
        let _ = tx.send(Some(line));
    }

    fn draw_header(&mut self, f: &mut Frame, area: Rect) {
        if area.height < 2 {
            return;
        }
        let bar = Rect { height: 1, ..area };
        let sep = Rect { y: area.y + 1, height: 1, ..area };

        f.render_widget(Block::new().style(Style::new().bg(HEADER_BG)), bar);

        let inner = bar.inner(Margin::new(2, 0));
        let eff = if self.effective_mode.is_empty() {
            self.mode.as_str()
        } else {
            self.effective_mode.as_str()
        };
        let (badge_label, badge_fg, badge_bg) = permission_badge_style(eff, &self.mode);
        let badge_text = if self.session_grants > 0 {
            format!(" {badge_label} +{} ", self.session_grants)
        } else {
            format!(" {badge_label} ")
        };

        let mut right_spans = Vec::new();
        if self.thinking.eq_ignore_ascii_case("hypernova") {
            right_spans.push(Span::styled(
                " ✴ HYPERNOVA ",
                Style::new().fg(Color::Black).bg(GOLD).bold(),
            ));
            right_spans.push(Span::styled(" ", Style::new().bg(HEADER_BG)));
        }
        if self.collaboration_mode == "plan" {
            right_spans.push(Span::styled(
                " PLAN ",
                Style::new().fg(Color::Black).bg(HALO_INDIGO).bold(),
            ));
            right_spans.push(Span::styled(" ", Style::new().bg(HEADER_BG)));
        }
        right_spans.push(Span::styled(
            badge_text.clone(),
            Style::new().fg(badge_fg).bg(badge_bg).bold(),
        ));

        let right_w = right_width(&right_spans).min(inner.width / 2 + 12);
        let [hdr_l, hdr_r] =
            Layout::horizontal([Constraint::Fill(1), Constraint::Length(right_w)]).areas(inner);

        let badge_w = badge_text.chars().count().min(hdr_r.width as usize) as u16;
        self.last_mode_badge_rect = Rect {
            x: hdr_r.x + hdr_r.width.saturating_sub(badge_w),
            y: hdr_r.y,
            width: badge_w,
            height: 1,
        };

        let title_budget = hdr_l.width.saturating_sub(25) as usize;
        let subject = truncate_chars(&self.display_title(), title_budget.max(10));
        let mut left_spans = vec![
            Span::styled("◐", Style::new().fg(HALO_BLUE).bg(HEADER_BG).bold()),
            Span::styled("✦ ", Style::new().fg(STAR_ICE).bg(HEADER_BG).bold()),
            Span::styled("AUREOLE", Style::new().fg(HALO_CYAN).bg(HEADER_BG).bold()),
            Span::styled(
                format!(" v{}", crate::AUREOLE_CORE_VERSION),
                Style::new().fg(MUTED).bg(HEADER_BG),
            ),
            Span::styled("  ·  ", Style::new().fg(BORDER_DIM).bg(HEADER_BG)),
            Span::styled(subject, Style::new().fg(Color::White).bg(HEADER_BG).bold()),
        ];
        if !self.goal.is_empty() && hdr_l.width > 56 {
            left_spans.push(Span::styled("  ·  ", Style::new().fg(BORDER_DIM).bg(HEADER_BG)));
            left_spans.push(Span::styled(
                format!("goal: {}", truncate_chars(&self.goal, 22)),
                Style::new().fg(MINT).bg(HEADER_BG),
            ));
        }

        f.render_widget(Line::from(left_spans), hdr_l);
        f.render_widget(Line::from(right_spans).alignment(Alignment::Right), hdr_r);

        let rule = "─".repeat(sep.width as usize);
        f.render_widget(
            Paragraph::new(Span::styled(rule, Style::new().fg(BORDER_DIM))),
            sep,
        );
    }

    fn draw_welcome(&self, f: &mut Frame, area: Rect) {
        let wide = area.width >= 72 && area.height >= 13;
        let logo = build_logo_lines(wide);
        let total_h = logo.len() + 3;
        let top_pad = area.height.saturating_sub(total_h as u16) / 2;

        let mut lines = Vec::with_capacity(top_pad as usize + total_h);
        for _ in 0..top_pad {
            lines.push(Line::default());
        }
        lines.extend(logo);
        lines.push(
            Line::from(Span::styled(
                format!("v{}", crate::AUREOLE_CORE_VERSION),
                Style::new().fg(MUTED),
            ))
            .alignment(Alignment::Center),
        );
        lines.push(Line::default());

        let clean_project = self.project.trim_start_matches(r"\\?\");
        let sub = if self.model.is_empty() {
            Line::from(vec![
                Span::styled(clean_project, Style::new().fg(MUTED)),
                Span::styled("  ·  ", Style::new().fg(BORDER_DIM)),
                Span::styled("/model to select", Style::new().fg(GOLD)),
            ])
        } else {
            Line::from(vec![
                Span::styled(clean_project, Style::new().fg(MUTED)),
                Span::styled("  ·  ", Style::new().fg(BORDER_DIM)),
                Span::styled(&self.model, Style::new().fg(STAR_ICE)),
            ])
        };
        lines.push(sub.alignment(Alignment::Center));

        f.render_widget(Paragraph::new(lines), area);
    }

    fn draw(&mut self, f: &mut Frame) {
        self.sync_window_title();
        self.last_confirm_buttons.clear();
        self.last_picker_rect = Rect::default();
        self.last_slash_rect = Rect::default();

        let area = f.area();
        if area.width < 32 || area.height < 10 {
            f.render_widget(
                Paragraph::new("✦ AUREOLE — Resize to 32 × 10").fg(HALO_CYAN),
                area,
            );
            return;
        }

        let slash = self.slash_matches();
        let popup_rows: u16 = if let Some(c) = &self.confirm {
            let detail_lines = c.detail.lines().count().clamp(1, 6) as u16;
            detail_lines + 4
        } else if let Some(p) = &self.picker {
            (p.filtered().len().clamp(1, 10) as u16) + 3
        } else if !slash.is_empty() {
            (slash.len().min(9) as u16) + 2
        } else {
            0
        };

        let composer = if self.prompt.is_some() {
            Some(&self.editor)
        } else {
            self.draft.as_ref()
        };
        let lines = composer.map_or(1, |e| e.lines().len().min(u16::MAX as usize) as u16);
        let input_height = lines.clamp(1, area.height.min(18) / 3) + 2;

        let [header, body, overlay, input, status] = Layout::vertical([
            Constraint::Length(2),
            Constraint::Min(4),
            Constraint::Length(popup_rows),
            Constraint::Length(input_height),
            Constraint::Length(1),
        ])
        .areas(area);

        // 0. Persistent top header bar with title & permission badge
        self.draw_header(f, header);

        // 1. Conversation / Welcome canvas + interactive scrollbar
        let canvas = Rect {
            x: body.x.saturating_add(2),
            y: body.y,
            width: body.width.saturating_sub(4),
            height: body.height,
        };
        let sb_area = Rect {
            x: body.x + body.width.saturating_sub(2),
            y: body.y,
            width: 1,
            height: body.height,
        };
        self.last_body_rect = body;
        self.last_view_height = canvas.height as usize;

        if self.log.trim().is_empty() {
            self.scroll = 0;
            self.last_max_scroll = 0;
            self.last_scrollbar_rect = Rect::default();
            self.draw_welcome(f, canvas);
        } else {
            let styled = style_log_lines(&self.log, canvas.width.saturating_sub(1) as usize);
            let total = styled.len();
            let view_h = canvas.height as usize;
            let max_scroll = total.saturating_sub(view_h);
            self.last_max_scroll = max_scroll;
            self.scroll = self.scroll.min(max_scroll);
            let start = max_scroll.saturating_sub(self.scroll);
            let visible = styled
                .into_iter()
                .skip(start)
                .take(view_h)
                .collect::<Vec<_>>();
            f.render_widget(Paragraph::new(visible), canvas);

            if total > view_h {
                self.last_scrollbar_rect = sb_area;
                let mut sb_state = ScrollbarState::new(max_scroll + 1).position(start);
                let thumb_color = if self.dragging_scrollbar || self.scroll > 0 {
                    HALO_CYAN
                } else {
                    KEY_HINT
                };
                let sb = Scrollbar::new(ScrollbarOrientation::VerticalRight)
                    .thumb_symbol("┃")
                    .track_symbol(Some("│"))
                    .track_style(Style::new().fg(TRACK_DIM))
                    .thumb_style(Style::new().fg(thumb_color));
                f.render_stateful_widget(sb, sb_area, &mut sb_state);
            } else {
                self.last_scrollbar_rect = Rect::default();
            }
        }

        // 2. Inline docked overlay above composer (confirm / picker / slash autocomplete)
        if let Some(c) = &self.confirm {
            let box_area = overlay.inner(Margin::new(2, 0));
            f.render_widget(Clear, box_area);
            let all_lines: Vec<&str> = c.detail.lines().collect();
            let max_vis = box_area.height.saturating_sub(4).max(1) as usize;
            let total_d = all_lines.len();
            let scroll_d = c.detail_scroll.min(total_d.saturating_sub(max_vis));
            let title_extra = if total_d > max_vis {
                format!(" ({}-{}/{total_d} · ↑↓ scroll) ", scroll_d + 1, (scroll_d + max_vis).min(total_d))
            } else {
                " ".to_owned()
            };
            let block = Block::bordered()
                .border_type(BorderType::Rounded)
                .border_style(Style::new().fg(GOLD))
                .style(Style::new().bg(SURFACE))
                .padding(Padding::horizontal(1))
                .title(Line::from(vec![
                    Span::styled(format!(" Approve {} ", c.name), Style::new().fg(GOLD).bold()),
                    Span::styled(title_extra, Style::new().fg(MUTED)),
                ]));
            let inner = block.inner(box_area);
            f.render_widget(block, box_area);

            let mut detail_lines: Vec<Line<'static>> = all_lines
                .iter()
                .skip(scroll_d)
                .take(max_vis)
                .enumerate()
                .map(|(idx, line)| {
                    let style = if idx == 0 && scroll_d == 0 && line.starts_with("$ ") {
                        Style::new().fg(STAR_ICE).bold()
                    } else {
                        Style::new().fg(KEY_HINT)
                    };
                    Line::from(Span::styled(
                        truncate_chars(line, inner.width.saturating_sub(1) as usize),
                        style,
                    ))
                })
                .collect();
            if detail_lines.is_empty() {
                detail_lines.push(Line::from(Span::styled("(no details)", Style::new().fg(MUTED))));
            }
            detail_lines.push(Line::default());

            let yes_label = " Yes (y) ";
            let always_label = format!(" Always {} (a) ", truncate_chars(&c.grant_label, 18));
            let no_label = " No (n) ";

            let yes_style = if c.choice == ConfirmDecision::AllowOnce {
                Style::new().fg(Color::Black).bg(MINT).bold()
            } else {
                Style::new().fg(MUTED)
            };
            let always_style = if c.choice == ConfirmDecision::AllowSession {
                Style::new().fg(Color::Black).bg(HALO_CYAN).bold()
            } else {
                Style::new().fg(MUTED)
            };
            let no_style = if c.choice == ConfirmDecision::Deny {
                Style::new().fg(Color::Black).bg(CORAL).bold()
            } else {
                Style::new().fg(MUTED)
            };

            let btn_row = inner.y + detail_lines.len() as u16;
            let mut x = inner.x;
            let w_yes = yes_label.chars().count() as u16;
            let w_always = always_label.chars().count() as u16;
            let w_no = no_label.chars().count() as u16;
            self.last_confirm_buttons.push((
                Rect { x, y: btn_row, width: w_yes, height: 1 },
                ConfirmDecision::AllowOnce,
            ));
            x = x.saturating_add(w_yes + 2);
            self.last_confirm_buttons.push((
                Rect { x, y: btn_row, width: w_always, height: 1 },
                ConfirmDecision::AllowSession,
            ));
            x = x.saturating_add(w_always + 2);
            self.last_confirm_buttons.push((
                Rect { x, y: btn_row, width: w_no, height: 1 },
                ConfirmDecision::Deny,
            ));

            detail_lines.push(Line::from(vec![
                Span::styled(yes_label, yes_style),
                Span::raw("  "),
                Span::styled(always_label, always_style),
                Span::raw("  "),
                Span::styled(no_label, no_style),
                Span::styled("   ←→/Enter or click", Style::new().fg(MUTED)),
            ]));
            f.render_widget(Paragraph::new(detail_lines), inner);
        } else if let Some(p) = &self.picker {
            let box_area = overlay.inner(Margin::new(2, 0));
            self.last_picker_rect = box_area;
            f.render_widget(Clear, box_area);
            let filtered = p.filtered();
            let sel = p.selected.min(filtered.len().saturating_sub(1));
            let title = if p.filter.is_empty() {
                Line::from(vec![
                    Span::styled(
                        format!(" {} ", p.title.trim()),
                        Style::new().fg(STAR_ICE).bold(),
                    ),
                    Span::styled(
                        format!("({}) · type to filter ", filtered.len()),
                        Style::new().fg(MUTED),
                    ),
                ])
            } else {
                Line::from(vec![
                    Span::styled(
                        format!(" {} ", p.title.trim()),
                        Style::new().fg(STAR_ICE).bold(),
                    ),
                    Span::styled(format!("/{} ", p.filter), Style::new().fg(HALO_CYAN)),
                    Span::styled(format!("({}) ", filtered.len()), Style::new().fg(MUTED)),
                ])
            };
            let block = Block::bordered()
                .border_type(BorderType::Rounded)
                .border_style(Style::new().fg(HALO_CYAN))
                .style(Style::new().bg(SURFACE))
                .padding(Padding::horizontal(1))
                .title(title);
            let items: Vec<String> = if filtered.is_empty() {
                vec!["No matching entries".into()]
            } else {
                filtered.iter().map(|(_, (_, s))| safe_text(s)).collect()
            };
            let list = List::new(items)
                .block(block)
                .highlight_symbol("▸ ")
                .highlight_style(Style::new().bg(HALO_CYAN).fg(Color::Black).bold());
            let mut state = ListState::default();
            if !filtered.is_empty() {
                state.select(Some(sel));
            }
            f.render_stateful_widget(list, box_area, &mut state);
        } else if !slash.is_empty() {
            let box_area = overlay.inner(Margin::new(2, 0));
            self.last_slash_rect = box_area;
            f.render_widget(Clear, box_area);
            let sel = self.slash_selected.min(slash.len() - 1);
            let block = Block::bordered()
                .border_type(BorderType::Rounded)
                .border_style(Style::new().fg(BORDER_DIM))
                .style(Style::new().bg(SURFACE))
                .padding(Padding::horizontal(1));
            let items: Vec<Line<'static>> = slash
                .iter()
                .map(|c| {
                    Line::from(vec![
                        Span::styled(format!("{:<14}", c.name), Style::new().fg(STAR_ICE).bold()),
                        Span::styled(c.desc, Style::new().fg(MUTED)),
                    ])
                })
                .collect();
            let list = List::new(items)
                .block(block)
                .highlight_symbol("▸ ")
                .highlight_style(Style::new().bg(Color::Rgb(30, 44, 68)).bold());
            f.render_stateful_widget(
                list,
                box_area,
                &mut ListState::default().with_selected(Some(sel)),
            );
        }

        // 3. Docked composer (`❯ ` prompt inside clean rounded box)
        let input_area = input.inner(Margin::new(2, 0));
        if let Some((label, _)) = &self.prompt {
            let chat = *label == CHAT;
            let border_color = if !chat {
                GOLD
            } else if self.editor.is_empty() {
                BORDER_DIM
            } else {
                HALO_CYAN
            };
            let mut block = Block::bordered()
                .border_type(BorderType::Rounded)
                .border_style(Style::new().fg(border_color))
                .padding(Padding::horizontal(1));
            if !chat {
                block = block.title(Span::styled(
                    format!(" {} ", label.trim()),
                    Style::new().fg(GOLD).bold(),
                ));
            }
            let inner = block.inner(input_area);
            f.render_widget(block, input_area);

            let [gutter, field] =
                Layout::horizontal([Constraint::Length(2), Constraint::Fill(1)]).areas(inner);
            f.render_widget(
                Span::styled(
                    "❯",
                    Style::new().fg(if chat { HALO_CYAN } else { GOLD }).bold(),
                ),
                gutter,
            );
            f.render_widget(&self.editor, field);
            if chat && self.editor.is_empty() && field.width > 8 {
                let hint_area = Rect {
                    x: field.x + 1,
                    y: field.y,
                    width: field.width.saturating_sub(1),
                    height: 1,
                };
                let hint = if self.model.is_empty() {
                    "Type /model to select a model, or /help…"
                } else {
                    "Ask Aureole anything, or type / for commands…"
                };
                f.render_widget(Paragraph::new(hint).fg(BORDER_DIM), hint_area);
            }
        } else {
            let spin = SPINNER[(self.tick / 3) % SPINNER.len()];
            let block = Block::bordered()
                .border_type(BorderType::Rounded)
                .border_style(Style::new().fg(HALO_INDIGO))
                .padding(Padding::horizontal(1));
            let inner = block.inner(input_area);
            f.render_widget(block, input_area);
            let [gutter, field] =
                Layout::horizontal([Constraint::Length(2), Constraint::Fill(1)]).areas(inner);
            f.render_widget(
                Span::styled(spin, Style::new().fg(HALO_INDIGO).bold()),
                gutter,
            );
            if let Some(draft) = &self.draft {
                f.render_widget(draft, field);
            } else {
                f.render_widget(
                    Paragraph::new("Working… type a draft or press Esc to interrupt")
                        .fg(BORDER_DIM),
                    field,
                );
            }
        }

        // 4. Quiet 1-line status bar beneath composer
        let status_area = status.inner(Margin::new(2, 0));
        let eff = if self.effective_mode.is_empty() {
            self.mode.as_str()
        } else {
            self.effective_mode.as_str()
        };
        let mode_color = match eff {
            "auto" => CORAL,
            "acceptEdits" => GOLD,
            "readonly" => STAR_ICE,
            _ => MUTED,
        };
        let mut left = Vec::new();
        if self.model.is_empty() {
            left.push(Span::styled("no model", Style::new().fg(GOLD)));
        } else {
            left.push(Span::styled(&self.model, Style::new().fg(KEY_HINT)));
        }
        if !eff.is_empty() {
            left.push(Span::styled("  ·  ", Style::new().fg(BORDER_DIM)));
            let mode_text = if self.collaboration_mode == "plan" && self.mode != "readonly" {
                format!("readonly (plan · {})", self.mode)
            } else if self.session_grants > 0 {
                format!("{} (+{} session)", eff, self.session_grants)
            } else {
                eff.to_owned()
            };
            left.push(Span::styled(mode_text, Style::new().fg(mode_color)));
        }
        if !self.thinking.is_empty() && !self.thinking.eq_ignore_ascii_case("off") {
            left.push(Span::styled("  ·  ", Style::new().fg(BORDER_DIM)));
            let icon = thinking_icon(&self.thinking);
            let style = if self.thinking.eq_ignore_ascii_case("hypernova") {
                Style::new().fg(GOLD).bold()
            } else {
                Style::new().fg(STAR_ICE)
            };
            left.push(Span::styled(format!("{icon} {}", self.thinking), style));
        }

        let mut right = Vec::new();
        if self.scroll > 0 && self.last_max_scroll > 0 {
            let pct = ((self.last_max_scroll - self.scroll) * 100) / self.last_max_scroll.max(1);
            right.push(Span::styled(
                format!("↑{} ({pct}%)  ·  ", self.scroll),
                Style::new().fg(GOLD),
            ));
        }
        let folder = project_basename(&self.project);
        if !folder.is_empty() {
            right.push(Span::styled(folder, Style::new().fg(MUTED)));
            right.push(Span::styled("  ·  ", Style::new().fg(BORDER_DIM)));
        }
        if self.confirm.is_some() {
            right.push(Span::styled("y once · a session · n deny", Style::new().fg(GOLD)));
        } else if self.prompt.is_none() {
            right.push(Span::styled("esc interrupt · wheel scroll", Style::new().fg(MUTED)));
        } else if self.picker.is_some() {
            right.push(Span::styled("↑↓ select · enter confirm · esc cancel", Style::new().fg(MUTED)));
        } else if !slash.is_empty() {
            right.push(Span::styled("↑↓ select · tab complete · enter run", Style::new().fg(MUTED)));
        } else {
            right.push(Span::styled("/ commands · shift+tab mode · wheel scroll", Style::new().fg(MUTED)));
        }

        let rw = right_width(&right).min(status_area.width / 2 + 14);
        let [st_l, st_r] =
            Layout::horizontal([Constraint::Fill(1), Constraint::Length(rw)]).areas(status_area);
        f.render_widget(Line::from(left), st_l);
        f.render_widget(Line::from(right).alignment(Alignment::Right), st_r);
    }
}

fn right_width(spans: &[Span<'_>]) -> u16 {
    spans
        .iter()
        .map(|s| s.content.chars().count())
        .sum::<usize>()
        .min(u16::MAX as usize) as u16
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

    const AUREOLE_ICO: &[u8] = include_bytes!("../../../../icons/aureole.ico");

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
            let size = u32::from_le_bytes([ico[off + 8], ico[off + 9], ico[off + 10], ico[off + 11]]) as usize;
            let img_off = u32::from_le_bytes([ico[off + 12], ico[off + 13], ico[off + 14], ico[off + 15]]) as usize;
            if img_off.checked_add(size).is_some_and(|end| end <= ico.len()) {
                let diff = (w as i32 - target as i32).unsigned_abs();
                if best.is_none_or(|(best_diff, _, _)| diff < best_diff) {
                    best = Some((diff, img_off, size));
                }
            }
        }
        let (_, img_off, size) = best?;
        Some(&ico[img_off..img_off + size])
    }

    pub(super) struct ConsoleIconGuard {
        hwnd: HWND,
        prev_small: isize,
        prev_big: isize,
        small: HICON,
        big: HICON,
    }

    impl ConsoleIconGuard {
        pub(super) fn install() -> Option<Self> {
            unsafe {
                let hwnd = GetConsoleWindow();
                if hwnd.0.is_null() {
                    return None;
                }
                let small_bytes = extract_ico_image(AUREOLE_ICO, 16)?;
                let big_bytes = extract_ico_image(AUREOLE_ICO, 32)?;
                let small = CreateIconFromResourceEx(
                    small_bytes,
                    true,
                    0x0003_0000,
                    16,
                    16,
                    LR_DEFAULTCOLOR,
                )
                .ok()?;
                let big = CreateIconFromResourceEx(
                    big_bytes,
                    true,
                    0x0003_0000,
                    32,
                    32,
                    LR_DEFAULTCOLOR,
                )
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

struct Restore {
    #[cfg(windows)]
    _icon: Option<win_icon::ConsoleIconGuard>,
}
impl Drop for Restore {
    fn drop(&mut self) {
        let _ = execute!(io::stdout(), DisableBracketedPaste, DisableMouseCapture);
        ratatui::restore();
    }
}

pub(super) async fn run(opts: super::Options) -> Result<(), String> {
    let _restore = Restore {
        #[cfg(windows)]
        _icon: win_icon::ConsoleIconGuard::install(),
    };
    let mut terminal = ratatui::try_init().map_err(|e| e.to_string())?;
    execute!(io::stdout(), EnableBracketedPaste, EnableMouseCapture).map_err(|e| e.to_string())?;
    let (tx, mut rx) = mpsc::unbounded_channel();
    BUS.set(tx).map_err(|_| "Terminal already active")?;
    let mut screen = Screen::default();
    let app = super::main_loop(opts);
    tokio::pin!(app);
    let mut tick = tokio::time::interval(Duration::from_millis(33));
    tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    let mut dirty = true;
    loop {
        tokio::select! {
            result = &mut app => return result,
            _ = tick.tick() => {
                while let Ok(msg) = rx.try_recv() { screen.update(msg); dirty = true; }
                for _ in 0..64 {
                    if !event::poll(Duration::ZERO).map_err(|e| e.to_string())? { break }
                    if screen.key(event::read().map_err(|e| e.to_string())?) {
                        dirty = true;
                    }
                    if screen.prompt.is_none() && screen.picker.is_none() && screen.confirm.is_none() { break }
                }
                if dirty || (screen.prompt.is_none() && screen.tick % 3 == 0) {
                    terminal.draw(|f| screen.draw(f)).map_err(|e| e.to_string())?;
                    dirty = false;
                }
                screen.tick += 1;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scrollbar_mouse_mapping_reaches_top_and_bottom() {
        let mut s = Screen::default();
        s.last_scrollbar_rect = Rect { x: 78, y: 2, width: 1, height: 21 };
        s.last_max_scroll = 100;

        s.scroll_to_mouse_y(2);
        assert_eq!(s.scroll, 100); // top of log

        s.scroll_to_mouse_y(22);
        assert_eq!(s.scroll, 0); // bottom of log

        s.scroll_to_mouse_y(12);
        assert_eq!(s.scroll, 50); // middle of log
    }

    #[test]
    fn mouse_wheel_scrolls_conversation_and_clamps() {
        let mut s = Screen::default();
        s.last_max_scroll = 5;
        s.handle_mouse(MouseEvent {
            kind: MouseEventKind::ScrollUp,
            column: 10,
            row: 10,
            modifiers: KeyModifiers::NONE,
        });
        assert_eq!(s.scroll, 3);
        s.handle_mouse(MouseEvent {
            kind: MouseEventKind::ScrollUp,
            column: 10,
            row: 10,
            modifiers: KeyModifiers::NONE,
        });
        assert_eq!(s.scroll, 5);
        s.handle_mouse(MouseEvent {
            kind: MouseEventKind::ScrollDown,
            column: 10,
            row: 10,
            modifiers: KeyModifiers::NONE,
        });
        assert_eq!(s.scroll, 2);
    }

    #[test]
    fn confirm_prompt_cycles_all_three_choices() {
        let (tx, _rx) = oneshot::channel();
        let mut c = ConfirmPrompt {
            name: "run_command".into(),
            grant_label: "'cargo'".into(),
            detail: "$ cargo test".into(),
            detail_scroll: 0,
            choice: ConfirmDecision::AllowOnce,
            reply: tx,
        };
        c.cycle_next();
        assert_eq!(c.choice, ConfirmDecision::AllowSession);
        c.cycle_next();
        assert_eq!(c.choice, ConfirmDecision::Deny);
        c.cycle_next();
        assert_eq!(c.choice, ConfirmDecision::AllowOnce);
        c.cycle_prev();
        assert_eq!(c.choice, ConfirmDecision::Deny);
    }
}
