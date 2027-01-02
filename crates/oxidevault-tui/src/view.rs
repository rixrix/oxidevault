//! Display a single replaceable response. Never retain rows across an error.
// @see docs/specs/400-cli-and-terminal/spec.md [FR-7] [NFR-1]
// @see docs/specs/400-cli-and-terminal/design.md [DES-WATCH]
use crossterm::event::{Event, KeyCode, KeyEventKind, KeyModifiers};
use oxidevault_access::{
    protocol::{BindingState, Code, ProjectState, ResultBody, VaultState},
    sanitize::single_line,
    view::plain,
};
use ratatui::{
    Frame,
    layout::{Constraint, Layout},
    style::{Color, Style},
    widgets::{Paragraph, Tabs},
};
use std::time::{Duration, Instant};

const TABS: [&str; 4] = ["1 Overview", "2 Projects", "3 Approvals", "4 Activity"];
#[derive(PartialEq, Eq, Debug)]
pub(super) enum Action {
    Continue,
    Quit,
    Suspend,
}

pub(super) struct Model {
    label: String,
    data: Result<ResultBody, Code>,
    sampled: Instant,
    tab: usize,
    scroll: u16,
    filter: String,
    editing: bool,
    help: bool,
    color: bool,
}
impl Model {
    pub(super) fn new(label: &str, color: bool) -> Self {
        Self {
            label: single_line(label),
            data: Err(Code::Unavailable),
            sampled: Instant::now(),
            tab: 0,
            scroll: 0,
            filter: String::new(),
            editing: false,
            help: false,
            color,
        }
    }
    pub(super) fn replace(&mut self, time: Instant, data: Result<ResultBody, Code>) {
        self.sampled = time;
        self.data = data;
    }
    // @see docs/specs/400-cli-and-terminal/spec.md [FR-7] [NFR-1]
    // @see docs/specs/400-cli-and-terminal/design.md [DES-WATCH]
    pub(super) fn expire(&mut self, now: Instant) {
        if now.saturating_duration_since(self.sampled) >= Duration::from_secs(2) {
            self.data = Err(Code::Unavailable);
        }
    }
    pub(super) fn update(&mut self, event: &Event) -> Action {
        if let Event::Paste(text) = event {
            if self.editing {
                self.filter
                    .extend(single_line(text).chars().take(64 - self.filter.chars().count()));
            }
            return Action::Continue;
        }
        let Event::Key(key) = event else {
            return Action::Continue;
        };
        if key.kind == KeyEventKind::Release {
            return Action::Continue;
        }
        if key.modifiers.contains(KeyModifiers::CONTROL) {
            match key.code {
                KeyCode::Char('c') => return Action::Quit,
                #[cfg(unix)]
                KeyCode::Char('z') => return Action::Suspend,
                _ => return Action::Continue,
            }
        }
        if self.editing {
            match key.code {
                KeyCode::Esc => {
                    self.filter.clear();
                    self.editing = false;
                }
                KeyCode::Enter => self.editing = false,
                KeyCode::Backspace => {
                    self.filter.pop();
                }
                KeyCode::Char(c) if self.filter.chars().count() < 64 => {
                    self.filter.push_str(&single_line(&c.to_string()));
                }
                _ => {}
            }
            return Action::Continue;
        }
        match key.code {
            KeyCode::Char('q') => return Action::Quit,
            KeyCode::Char('?') => self.help = !self.help,
            KeyCode::Esc => {
                self.help = false;
                self.filter.clear();
            }
            KeyCode::Char('/') => {
                self.editing = true;
                self.help = false;
            }
            KeyCode::Char(c @ '1'..='4') => self.tab = c as usize - '1' as usize,
            KeyCode::Tab | KeyCode::Right => self.tab = (self.tab + 1) % 4,
            KeyCode::BackTab | KeyCode::Left => self.tab = (self.tab + 3) % 4,
            KeyCode::Down => {
                self.scroll = self.scroll.saturating_add(1);
                return Action::Continue;
            }
            KeyCode::Up => {
                self.scroll = self.scroll.saturating_sub(1);
                return Action::Continue;
            }
            _ => return Action::Continue,
        }
        self.scroll = 0;
        Action::Continue
    }
    fn rows(&self) -> (&'static str, Vec<String>) {
        let Ok(ResultBody::Overview {
            vault: VaultState::Unlocked,
            paused: None,
            waiting,
            approvals,
            projects,
            recent,
            truncated,
        }) = &self.data
        else {
            let state = match self.data {
                Err(Code::Locked)
                | Ok(ResultBody::Overview {
                    vault: VaultState::Locked,
                    ..
                }) => "Vault locked",
                Err(Code::Suspended) | Ok(ResultBody::Overview { paused: Some(_), .. }) => "Access paused",
                Err(Code::Unpaired) => "Terminal unpaired",
                Err(Code::Busy) => "Desktop busy",
                Err(Code::UnsupportedVersion) => "Update required",
                _ => "Desktop unavailable",
            };
            return (
                state,
                vec![format!("{state}. Check OxideVault on the desktop. Retrying…")],
            );
        };
        let mut rows = vec![];
        if *truncated {
            rows.push("Some rows were omitted by the desktop.".into());
        }
        if self.tab == 0 {
            rows.push(waiting.as_ref().map_or_else(
                || "Waiting     No pending request".into(),
                |w| {
                    // Arguments may contain private text entered by the caller.
                    let program = w.program.as_deref().unwrap_or("Workflow status");
                    format!(
                        "Waiting     {} s · decide on desktop · {program} · {}",
                        w.seconds_left,
                        scope(w.project.as_deref(), w.environment.as_deref())
                    )
                },
            ));
        }
        if self.tab == 0 || self.tab == 2 {
            rows.push(format!("Approvals   {} active", approvals.len()));
            for a in approvals.iter().take(self.limit()) {
                rows.push(format!(
                    "  {} s left · {} uses left · {}",
                    a.seconds_left,
                    a.uses_left,
                    scope(Some(&a.project), a.environment.as_deref())
                ));
            }
        }
        if self.tab == 0 || self.tab == 1 {
            rows.push(format!("Projects    {} listed", projects.len()));
            for p in projects.iter().take(self.limit()) {
                let state = match p.state {
                    ProjectState::Paused => "Paused",
                    ProjectState::Unreadable => "Unreadable",
                    ProjectState::Active if p.aliases.iter().any(|a| a.state == BindingState::Missing) => {
                        "Needs binding"
                    }
                    ProjectState::Active => "Ready",
                };
                rows.push(format!(
                    "  {state} · {}",
                    scope(Some(&p.project), p.environment.as_deref())
                ));
            }
        }
        if self.tab == 0 || self.tab == 3 {
            rows.push(format!("Activity    {} recent", recent.len()));
            for a in recent.iter().take(self.limit()) {
                rows.push(format!(
                    "  {:02}:{:02} UTC · {:?} {:?} · {}",
                    a.time / 3600 % 24,
                    a.time / 60 % 60,
                    a.kind,
                    a.outcome,
                    scope(a.project.as_deref(), a.environment.as_deref())
                ));
            }
        }
        if !self.filter.is_empty() {
            let needle = self.filter.to_lowercase();
            rows.retain(|row| row.to_lowercase().contains(&needle));
            if rows.is_empty() {
                rows.push("No matching results. Press Esc to clear the filter.".into());
            }
        }
        ("Vault unlocked", rows)
    }
    fn limit(&self) -> usize {
        if self.tab == 0 { 3 } else { usize::MAX }
    }
    pub(super) fn draw(&mut self, f: &mut Frame) {
        let [title, tabs, _, body, footer] = Layout::vertical([
            Constraint::Length(1),
            Constraint::Length(1),
            Constraint::Length(1),
            Constraint::Min(0),
            Constraint::Length(1),
        ])
        .areas(f.area());
        let accent = if self.color {
            Style::default().fg(Color::Cyan)
        } else {
            Style::default()
        };
        let (status, mut rows) = self.rows();
        f.render_widget(
            Paragraph::new(format!(" OxideVault  ·  {status}  ·  {}", self.label)).style(accent.bold()),
            title,
        );
        f.render_widget(
            Tabs::new(TABS)
                .select(self.tab)
                .highlight_style(accent.bold().reversed()),
            tabs,
        );
        if self.help {
            rows = vec![
                "Watch is read-only. Approve or deny requests on the desktop.".into(),
                "1–4 or Tab   Change view".into(),
                "↑ ↓          Scroll".into(),
                "/            Filter rows locally, Enter to apply, Esc to clear".into(),
                "q            Quit watch".into(),
            ];
        }
        let lines: Vec<_> = rows.into_iter().map(|s| plain(s).painted(false)).collect();
        self.scroll = self.scroll.min(
            u16::try_from(lines.len())
                .unwrap_or(u16::MAX)
                .saturating_sub(body.height),
        );
        f.render_widget(Paragraph::new(lines.join("\n")).scroll((self.scroll, 0)), body);
        let text = if self.editing || !self.filter.is_empty() {
            format!(" Filter /{}  ·  Esc clear", self.filter)
        } else {
            " Read-only  ·  / filter  ·  ? help  ·  q quit".into()
        };
        f.render_widget(Paragraph::new(text).style(accent), footer);
    }
}
fn scope(project: Option<&str>, env: Option<&str>) -> String {
    format!("{} · {}", project.unwrap_or("—"), env.unwrap_or("default"))
}

#[cfg(test)]
mod tests;
