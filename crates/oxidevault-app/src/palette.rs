//! The command palette: find an entry or run a command from the keyboard.
//!
//! The palette is drawn inside the shell's own element tree (a root dialog would not reach the
//! shell's action handlers) and lives only while a vault is unlocked. Its index is a snapshot of
//! the summaries of every entry outside the recycle bin, whatever the list shows: title, user
//! name, URL host, group path and tags.
//! No protected field is read, nothing is written to disk and no recent list is kept, because
//! entry titles outside the vault would undo the vault's metadata protection. Locking, switching
//! vaults or quitting drops the index and the query.
//!
//! Commands come from the action table in [`crate::actions`], so the palette lists what the menus
//! offer. For the highlighted entry the entry shortcuts (copy user name, copy password, copy
//! one-time code, open URL, edit) select it and then dispatch the ordinary action, so a copy takes
//! the same path and the same clipboard timer as a click.
//!
//! @see docs/specs/210-search-and-navigation/spec.md [FR-3] [NFR-1]
//! @see docs/specs/210-search-and-navigation/design.md [DES-PALETTE]
//! @see docs/specs/210-search-and-navigation/spec.md [FR-3] [FR-4]
//! @see docs/specs/210-search-and-navigation/design.md [DES-PALETTE]

use std::rc::Rc;

use gpui::prelude::FluentBuilder as _;
use gpui::{
    Action, AppContext as _, Context, Entity, EventEmitter, FocusHandle, InteractiveElement as _, IntoElement,
    KeyDownEvent, MouseButton, ParentElement as _, Render, Styled as _, Subscription, Window, div, px,
};
use gpui_component::command::{Command, CommandGroup, CommandItem, CommandState};
use gpui_component::{
    ActiveTheme as _, Disableable as _, FocusTrapElement as _, IndexPath, Sizable as _, WindowExt as _, h_flex, v_flex,
};
use oxidevault_core::{EntryId, EntrySummary};

use crate::actions::{
    self, ActionDef, CopyPassword, CopyTotp, CopyUsername, EditEntry, OpenPalette, OpenUrl, palette_commands,
};
use crate::session::{Session, SessionEvent};
use crate::theme::{hint, scrim};

/// Entries shown for an empty query, and at most for any query. The component measures every
/// row, so a large vault must not become a large list.
const EMPTY_QUERY_ENTRIES: usize = 8;
const MAX_ENTRIES: usize = 30;

/// What the palette tells the shell.
pub enum PaletteEvent {
    /// An entry was chosen with Enter: the shell moves focus to its detail.
    ShowEntry,
}

/// One entry as the palette knows it. Built from an [`EntrySummary`] only.
struct Indexed {
    id: EntryId,
    title: String,
    username: String,
    /// The host of the URL, never the whole address (it may carry a path or credentials).
    host: String,
    group: String,
    tags: Vec<String>,
    has_totp: bool,
    has_url: bool,
}

impl Indexed {
    fn new(summary: &EntrySummary) -> Self {
        Self {
            id: summary.id,
            title: summary.title.clone(),
            username: summary.username.clone(),
            host: url_host(&summary.url),
            group: summary.group_path.join(" / "),
            tags: summary.tags.clone(),
            has_totp: summary.has_totp,
            has_url: !summary.url.trim().is_empty(),
        }
    }

    // @see docs/specs/210-search-and-navigation/spec.md [FR-3] [NFR-1]
    // @see docs/specs/210-search-and-navigation/design.md [DES-PALETTE]
    /// How well one query term matches: the lower, the better. `None` if it matches no field.
    fn rank(&self, term: &str) -> Option<u8> {
        let has = |text: &str| text.to_lowercase().contains(term);
        if self.title.to_lowercase().starts_with(term) {
            Some(0)
        } else if has(&self.title) {
            Some(1)
        } else if has(&self.username) {
            Some(2)
        } else if has(&self.host) {
            Some(3)
        } else if has(&self.group) {
            Some(4)
        } else if self.tags.iter().any(|tag| has(tag)) {
            Some(5)
        } else {
            None
        }
    }
}

// @see docs/specs/210-search-and-navigation/spec.md [FR-3] [NFR-1]
// @see docs/specs/210-search-and-navigation/design.md [DES-PALETTE]
/// The host of a URL: no scheme, credentials, port, path, query or fragment.
fn url_host(url: &str) -> String {
    let url = url.trim();
    let rest = url.split_once("://").map_or(url, |(_, rest)| rest);
    let authority = rest.split(['/', '?', '#']).next().unwrap_or_default();
    let host = authority.rsplit_once('@').map_or(authority, |(_, host)| host);
    let host = if host.starts_with('[') {
        host.split_once(']')
            .map_or(host, |(inside, _)| inside.trim_start_matches('['))
    } else {
        host.split(':').next().unwrap_or_default()
    };
    host.to_lowercase()
}

/// A row of the list, as the confirm and footer code needs it.
#[derive(Clone)]
enum Row {
    Entry(EntryId),
    Command(&'static ActionDef),
}

/// The rows in display order: `(heading, rows)` per non-empty section.
type Sections = Vec<(&'static str, Vec<Row>)>;

pub struct Palette {
    session: Entity<Session>,
    state: Entity<CommandState>,
    open: bool,
    index: Vec<Indexed>,
    query: String,
    focus: FocusHandle,
    /// Where keyboard focus was when the palette opened, so that Escape puts it back.
    return_focus: Option<FocusHandle>,
    shown: Rc<Sections>,
    _subscriptions: Vec<Subscription>,
}

impl EventEmitter<PaletteEvent> for Palette {}

impl Palette {
    pub fn new(session: Entity<Session>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let state = cx.new(|cx| CommandState::new(window, cx));
        let subscriptions = vec![
            // Every way out of the vault drops the index and the query.
            cx.subscribe(&session, |this, _, _: &SessionEvent, cx| this.reset(cx)),
            // A dialog opened by anything else takes over; the palette never sits over a prompt.
            cx.observe_in(&session, window, |this, session, window, cx| {
                // A covered vault must be found again after the master password, not shown.
                if this.open && session.read(cx).is_covered() {
                    this.reset(cx);
                } else if this.open && session.read(cx).prompt.is_some() {
                    this.close(false, window, cx);
                }
            }),
        ];
        Self {
            session,
            state,
            open: false,
            index: Vec::new(),
            query: String::new(),
            focus: cx.focus_handle(),
            return_focus: None,
            shown: Rc::new(Vec::new()),
            _subscriptions: subscriptions,
        }
    }

    pub fn is_open(&self) -> bool {
        self.open
    }

    /// The text typed into the palette.
    pub fn query(&self) -> &str {
        &self.query
    }

    /// How many entries the index holds. Used by tests.
    #[doc(hidden)]
    pub fn index_len(&self) -> usize {
        self.index.len()
    }

    /// Every string the index holds, for tests that look for protected values in it.
    #[doc(hidden)]
    pub fn index_text(&self) -> String {
        let mut out = String::new();
        for entry in &self.index {
            for text in [&entry.title, &entry.username, &entry.host, &entry.group]
                .into_iter()
                .chain(&entry.tags)
            {
                out.push_str(text);
                out.push('\n');
            }
        }
        out
    }

    /// The entries and commands shown for the current query. Used by tests.
    #[doc(hidden)]
    pub fn shown_labels(&self) -> Vec<String> {
        self.shown
            .iter()
            .flat_map(|(_, rows)| rows)
            .map(|row| match row {
                Row::Entry(id) => self
                    .index
                    .iter()
                    .find(|entry| entry.id == *id)
                    .map_or_else(String::new, |entry| entry.title.clone()),
                Row::Command(def) => def.label.to_string(),
            })
            .collect()
    }

    /// Type into the palette, as a person would. Used by headless tests.
    #[doc(hidden)]
    pub fn set_query(&mut self, query: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.query = query.to_string();
        self.state
            .update(cx, |state, cx| state.set_query(query.to_string(), window, cx));
        cx.notify();
    }

    // @see docs/specs/210-search-and-navigation/spec.md [FR-3] [NFR-1]
    // @see docs/specs/210-search-and-navigation/design.md [DES-PALETTE]
    /// Open the palette over the shell, unless a prompt or dialog is open or the vault is locked.
    pub fn open(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.open {
            return;
        }
        {
            let session = self.session.read(cx);
            if session.prompt.is_some() || session.tree.is_none() || session.is_covered() {
                return;
            }
        }
        if window.has_active_dialog(cx) {
            return;
        }
        self.return_focus = window.focused(cx);
        self.index = self
            .session
            .update(cx, |session, _| session.all_entries())
            .iter()
            .map(Indexed::new)
            .collect();
        self.query.clear();
        self.open = true;
        self.state.update(cx, |state, cx| {
            state.set_query("", window, cx);
            state.focus(window, cx);
        });
        cx.notify();
    }

    pub fn toggle(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.open {
            self.close(true, window, cx);
        } else {
            self.open(window, cx);
        }
    }

    /// Close and forget the index and the query. With `restore`, keyboard focus goes back to
    /// where it was; the shell takes it if that place is gone.
    pub fn close(&mut self, restore: bool, window: &mut Window, cx: &mut Context<Self>) {
        let back = self.return_focus.take();
        self.reset(cx);
        if restore && let Some(handle) = back {
            window.focus(&handle, cx);
        }
    }

    // @see docs/specs/210-search-and-navigation/spec.md [FR-3] [NFR-1]
    // @see docs/specs/210-search-and-navigation/design.md [DES-PALETTE]
    /// Drop the index and the query without touching focus.
    fn reset(&mut self, cx: &mut Context<Self>) {
        self.open = false;
        self.index = Vec::new();
        self.query.clear();
        self.shown = Rc::new(Vec::new());
        self.return_focus = None;
        cx.notify();
    }

    // @see docs/specs/210-search-and-navigation/spec.md [FR-3] [NFR-1]
    // @see docs/specs/210-search-and-navigation/design.md [DES-PALETTE]
    /// The rows for the current query.
    fn sections(&self) -> Sections {
        let terms: Vec<String> = self.query.split_whitespace().map(str::to_lowercase).collect();
        let mut matched: Vec<(u32, &Indexed)> = self
            .index
            .iter()
            .filter_map(|entry| {
                let mut score = 0u32;
                for term in &terms {
                    score += u32::from(entry.rank(term)?);
                }
                Some((score, entry))
            })
            .collect();
        // Stable, so equal scores keep the list's order.
        matched.sort_by_key(|(score, _)| *score);
        let cap = if terms.is_empty() {
            EMPTY_QUERY_ENTRIES
        } else {
            MAX_ENTRIES
        };
        let entries: Vec<Row> = matched
            .into_iter()
            .take(cap)
            .map(|(_, entry)| Row::Entry(entry.id))
            .collect();
        let commands: Vec<Row> = palette_commands()
            .filter(|def| {
                let label = def.label.to_lowercase();
                terms.iter().all(|term| label.contains(term.as_str()))
            })
            .map(Row::Command)
            .collect();
        let mut sections = Sections::new();
        if !entries.is_empty() {
            sections.push(("Entries", entries));
        }
        if !commands.is_empty() {
            sections.push(("Commands", commands));
        }
        sections
    }

    fn row(&self, ix: IndexPath) -> Option<Row> {
        self.shown.get(ix.section)?.1.get(ix.row).cloned()
    }

    fn highlighted_entry(&self, cx: &Context<Self>) -> Option<EntryId> {
        match self.row(self.state.read(cx).selected_index()?)? {
            Row::Entry(id) => Some(id),
            Row::Command(_) => None,
        }
    }

    // @see docs/specs/210-search-and-navigation/spec.md [FR-3] [FR-4]
    // @see docs/specs/210-search-and-navigation/design.md [DES-PALETTE]
    /// Enter or a click on a row.
    fn confirm(&mut self, ix: IndexPath, window: &mut Window, cx: &mut Context<Self>) {
        let Some(row) = self.row(ix) else { return };
        self.close(true, window, cx);
        match row {
            Row::Command(def) => {
                let action = def.action();
                window.defer(cx, move |window, cx| window.dispatch_action(action, cx));
            }
            Row::Entry(id) => {
                // Through the session's request, so an editor with changes still asks first.
                self.session.update(cx, |s, cx| s.request_show(id, cx));
                cx.emit(PaletteEvent::ShowEntry);
            }
        }
    }

    // @see docs/specs/210-search-and-navigation/spec.md [FR-3] [FR-4]
    // @see docs/specs/210-search-and-navigation/design.md [DES-PALETTE]
    /// A per-entry shortcut pressed in the palette: act on the highlighted entry. With no entry
    /// highlighted it does nothing, so it never reaches the entry the list happens to have
    /// selected behind the palette.
    fn entry_shortcut(&mut self, action: Box<dyn Action>, window: &mut Window, cx: &mut Context<Self>) {
        let Some(id) = self.highlighted_entry(cx) else {
            return;
        };
        self.close(true, window, cx);
        self.session.update(cx, |s, cx| s.request_show(id, cx));
        let session = self.session.clone();
        window.defer(cx, move |window, cx| {
            // A question about the open editor leaves the selection where it was; then the
            // action would hit the wrong entry.
            let ready = session.read(cx).selected == Some(id) && session.read(cx).prompt.is_none();
            if ready {
                window.dispatch_action(action, cx);
            }
        });
    }

    /// The hints for the highlighted entry, with the shortcuts from the action table.
    fn entry_hints(&self, id: EntryId) -> String {
        let Some(entry) = self.index.iter().find(|entry| entry.id == id) else {
            return String::new();
        };
        let part = |label: &str, def: Option<&ActionDef>| match def.and_then(ActionDef::shortcut_label) {
            Some(shortcut) => format!("{label} {shortcut}"),
            None => label.to_string(),
        };
        let mut parts = vec![
            part("Copy password", actions::find::<CopyPassword>()),
            part("Copy user name", actions::find::<CopyUsername>()),
        ];
        if entry.has_totp {
            parts.push(part("Code", actions::find::<CopyTotp>()));
        }
        if entry.has_url {
            parts.push(part("Open URL", actions::find::<OpenUrl>()));
        }
        parts.push(part("Edit", actions::find::<EditEntry>()));
        parts.join(" · ")
    }
}

impl Render for Palette {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if !self.open {
            return div().into_any_element();
        }
        let sections = self.sections();
        self.shown = Rc::new(sections);
        let has_selection = self.session.read(cx).selected.is_some();
        let (muted, overlay) = (cx.theme().muted_foreground, scrim(cx));

        let mut command = Command::new(&self.state)
            .large()
            .filterable(false)
            .placeholder("Find an entry or run a command")
            .max_h(px(360.))
            .empty(|_, _, cx| div().p_4().child(hint("Nothing matches.", cx)));
        for (heading, rows) in self.shown.iter() {
            let items = rows.iter().map(|row| match row {
                Row::Entry(id) => {
                    let (title, sub) = self
                        .index
                        .iter()
                        .find(|entry| entry.id == *id)
                        .map(|entry| {
                            let title = if entry.title.is_empty() {
                                "(untitled)".to_string()
                            } else {
                                entry.title.clone()
                            };
                            let sub = [entry.username.as_str(), entry.group.as_str()]
                                .into_iter()
                                .filter(|part| !part.is_empty())
                                .collect::<Vec<_>>()
                                .join(" · ");
                            (title, sub)
                        })
                        .unwrap_or_default();
                    CommandItem::new().label(title.clone()).child(move |_, _| {
                        h_flex()
                            .w_full()
                            .gap_3()
                            .items_center()
                            .child(div().flex_none().text_sm().child(title.clone()))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .overflow_hidden()
                                    .whitespace_nowrap()
                                    .text_xs()
                                    .text_color(muted)
                                    .child(sub.clone()),
                            )
                    })
                }
                Row::Command(def) => {
                    let (label, shortcut) = (def.label, def.shortcut_label());
                    CommandItem::new()
                        .label(label)
                        .disabled(def.needs_entry && !has_selection)
                        .child(move |_, _| {
                            h_flex()
                                .w_full()
                                .gap_3()
                                .items_center()
                                .child(div().flex_1().text_sm().child(label))
                                .when_some(shortcut.clone(), |el, shortcut| {
                                    el.child(div().flex_none().text_xs().text_color(muted).child(shortcut))
                                })
                        })
                }
            });
            command = command.group(CommandGroup::new().label(*heading).items(items));
        }
        let me = cx.weak_entity();
        let typed = me.clone();
        let command = command
            .on_query(move |query, _, cx| {
                typed
                    .update(cx, |this, cx| {
                        this.query = query.to_string();
                        cx.notify();
                    })
                    .ok();
            })
            .on_confirm(move |ix, window, cx| {
                me.update(cx, |this, cx| this.confirm(ix, window, cx)).ok();
            });

        let footer = {
            let shown = self.shown.clone();
            let hints: Vec<(IndexPath, String)> = shown
                .iter()
                .enumerate()
                .flat_map(|(section, (_, rows))| {
                    rows.iter().enumerate().filter_map(move |(row, entry)| match entry {
                        Row::Entry(id) => Some((IndexPath::new(row).section(section), *id)),
                        Row::Command(_) => None,
                    })
                })
                .map(|(ix, id)| (ix, self.entry_hints(id)))
                .collect();
            move |state: &CommandState, _: &mut Window, cx: &mut gpui::App| {
                let text = state
                    .selected_index()
                    .and_then(|ix| hints.iter().find(|(at, _)| *at == ix))
                    .map_or_else(|| "Enter runs the command".to_string(), |(_, text)| text.clone());
                div()
                    .px_3()
                    .py_2()
                    .border_t_1()
                    .border_color(cx.theme().border)
                    .child(hint(text, cx))
            }
        };
        let command = command.footer(footer);

        div()
            .id("palette")
            .absolute()
            .inset_0()
            .flex()
            .flex_col()
            .items_center()
            .pt(px(72.))
            .bg(overlay)
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, window, cx| this.close(true, window, cx)),
            )
            // The component clears a typed query on Escape and lets an empty one through, so an
            // Escape that arrives here closes the palette.
            .on_key_down(cx.listener(|this, event: &KeyDownEvent, window, cx| {
                if event.keystroke.key == "escape" {
                    this.close(true, window, cx);
                    cx.stop_propagation();
                }
            }))
            .on_action(cx.listener(|this, _: &OpenPalette, window, cx| this.close(true, window, cx)))
            .on_action(cx.listener(|this, action: &CopyUsername, window, cx| {
                this.entry_shortcut(action.boxed_clone(), window, cx);
            }))
            .on_action(cx.listener(|this, action: &CopyPassword, window, cx| {
                this.entry_shortcut(action.boxed_clone(), window, cx);
            }))
            .on_action(cx.listener(|this, action: &CopyTotp, window, cx| {
                this.entry_shortcut(action.boxed_clone(), window, cx);
            }))
            .on_action(cx.listener(|this, action: &OpenUrl, window, cx| {
                this.entry_shortcut(action.boxed_clone(), window, cx);
            }))
            .on_action(cx.listener(|this, action: &EditEntry, window, cx| {
                this.entry_shortcut(action.boxed_clone(), window, cx);
            }))
            .child(
                v_flex()
                    .w(px(560.))
                    .max_w_full()
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .child(command),
            )
            .focus_trap("palette-overlay", &self.focus)
            .into_any_element()
    }
}
