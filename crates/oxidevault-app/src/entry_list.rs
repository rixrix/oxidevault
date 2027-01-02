//! Middle pane: search field and the virtualised entry list.
//!
//! Rows have a fixed height so `uniform_list` only builds the visible ones (smooth with 5,000
//! entries). Up/down move the selection; empty states cover "nothing here" and "no matches".
//!
//! @see docs/specs/210-search-and-navigation/spec.md [FR-1]
//! @see docs/specs/210-search-and-navigation/design.md [DES-OVR]
//! @see docs/specs/210-search-and-navigation/spec.md [FR-2]
//! @see docs/specs/210-search-and-navigation/design.md [DES-FOCUS]

use gpui::prelude::FluentBuilder as _;
use gpui::{
    AppContext as _, Context, ElementId, Entity, EventEmitter, FocusHandle, Focusable, InteractiveElement as _,
    IntoElement, KeyDownEvent, ParentElement as _, Render, ScrollStrategy, StatefulInteractiveElement as _,
    Styled as _, UniformListScrollHandle, Window, div, px, uniform_list,
};
use gpui_component::Disableable as _;
use gpui_component::button::{Button, ButtonVariants as _};
use gpui_component::input::{Input, InputEvent, InputState};
use gpui_component::menu::{ContextMenuExt as _, PopupMenuItem};
use gpui_component::tooltip::Tooltip;
use gpui_component::{ActiveTheme as _, Sizable as _, h_flex, v_flex};
use oxidevault_core::SearchScope;

use crate::icons::Ph;
use crate::session::{EditorRequest, Session};
use crate::theme::{hint, icon_sm, icon_tile};

const ROW_HEIGHT: f32 = 56.;

/// Context menu of an entry row.
fn entry_menu(
    menu: gpui_component::menu::PopupMenu,
    session: &Entity<Session>,
    id: oxidevault_core::EntryId,
    in_bin: bool,
    writable: bool,
) -> gpui_component::menu::PopupMenu {
    let item = |label: &'static str, f: fn(&mut Session, oxidevault_core::EntryId, &mut Context<Session>)| {
        let session = session.clone();
        PopupMenuItem::new(label)
            .disabled(!writable)
            .on_click(move |_, _, cx| session.update(cx, |s, cx| f(s, id, cx)))
    };
    if in_bin {
        return menu
            .item(item("Restore", super::session::Session::restore_entry))
            .separator()
            .item(item("Delete permanently…", super::session::Session::delete_entry).danger());
    }
    menu.item(item("Edit", |s, id, cx| {
        s.request_select(id, cx);
        s.request_editor(EditorRequest::Edit, cx);
    }))
    .item(item("Duplicate", super::session::Session::request_duplicate))
    .item(item("Move to group…", super::session::Session::move_entry_prompt))
    .separator()
    .item(item("Delete", super::session::Session::delete_entry).danger())
}

/// A small status icon at the right of a row (TOTP, passkey), with a tooltip.
fn marker(row: usize, kind: &'static str, name: Ph, tip: &'static str, color: gpui::Hsla) -> impl IntoElement {
    div()
        .id(ElementId::NamedInteger(kind.into(), row as u64))
        .debug_selector(move || format!("marker-{kind}-{row}"))
        .tooltip(move |window, cx| Tooltip::new(tip).build(window, cx))
        .child(icon_sm(name, color))
}

/// What the list tells the shell.
pub enum EntryListEvent {
    /// Enter was pressed: move focus to the selected entry's detail.
    OpenDetail,
}

// @see docs/specs/210-search-and-navigation/spec.md [FR-2]
// @see docs/specs/210-search-and-navigation/design.md [DES-FOCUS]
/// The text a key press types, if it is a printable character without a command modifier.
pub fn typed_text(event: &KeyDownEvent) -> Option<String> {
    let modifiers = event.keystroke.modifiers;
    if modifiers.control || modifiers.platform || modifiers.function {
        return None;
    }
    let text = event.keystroke.key_char.as_ref()?;
    (!text.is_empty() && text.chars().all(|c| !c.is_control() && !c.is_whitespace())).then(|| text.clone())
}

pub struct EntryList {
    session: Entity<Session>,
    search: Entity<InputState>,
    scroll: UniformListScrollHandle,
    last_layout: Option<(gpui::Size<gpui::Pixels>, usize)>,
    selected_row: Option<usize>,
    /// Focus for the rows, which are not fields: the navigation keys work while it is held.
    focus_handle: FocusHandle,
}

impl EventEmitter<EntryListEvent> for EntryList {}

impl Focusable for EntryList {
    fn focus_handle(&self, _: &gpui::App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl EntryList {
    pub fn new(session: Entity<Session>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let search = cx.new(|cx| InputState::new(window, cx).placeholder("Search title, user, URL, tag, group"));
        cx.subscribe(&search, |this, search, event: &InputEvent, cx| match event {
            InputEvent::Change => {
                let query = search.read(cx).value().to_string();
                this.session.update(cx, |s, cx| s.set_query(query, cx));
            }
            InputEvent::PressEnter { .. } => cx.emit(EntryListEvent::OpenDetail),
            _ => {}
        })
        .detach();
        cx.observe(&session, |_, _, cx| cx.notify()).detach();
        Self {
            session,
            search,
            scroll: UniformListScrollHandle::new(),
            last_layout: None,
            selected_row: None,
            focus_handle: cx.focus_handle(),
        }
    }

    /// The focus target of the rows themselves.
    pub fn list_focus(&self) -> &FocusHandle {
        &self.focus_handle
    }

    // @see docs/specs/210-search-and-navigation/spec.md [FR-2]
    // @see docs/specs/210-search-and-navigation/design.md [DES-FOCUS]
    /// Start a search with `text`: the search field takes focus and holds exactly that text.
    pub fn start_search(&mut self, text: &str, window: &mut Window, cx: &mut Context<Self>) {
        let text = text.to_string();
        self.search.update(cx, |input, cx| {
            input.set_value(text.clone(), window, cx);
            input.focus(window, cx);
        });
        // A programmatic write raises no change event.
        self.session.update(cx, |s, cx| s.set_query(text, cx));
    }

    // @see docs/specs/210-search-and-navigation/spec.md [FR-2]
    // @see docs/specs/210-search-and-navigation/design.md [DES-FOCUS]
    /// Answer a navigation key. Returns true if it was one. Selecting goes through the session's
    /// request, so an editor with changes still asks "apply or discard?" first. Home and End stay
    /// with the text cursor while the search field has focus.
    pub fn navigate(&mut self, key: &str, window: &Window, cx: &mut Context<Self>) -> bool {
        let in_search = self.search.read(cx).focus_handle(cx).is_focused(window);
        let page = {
            let height = self.scroll.0.borrow().base_handle.bounds().size.height;
            ((f32::from(height) / ROW_HEIGHT) as isize - 1).max(1)
        };
        match key {
            "down" => self.step(1, cx),
            "up" => self.step(-1, cx),
            "pagedown" => self.step(page, cx),
            "pageup" => self.step(-page, cx),
            "home" if !in_search => self.step(isize::MIN / 2, cx),
            "end" if !in_search => self.step(isize::MAX / 2, cx),
            "enter" if !in_search => {
                if self.session.read(cx).selected.is_some() {
                    cx.emit(EntryListEvent::OpenDetail);
                }
            }
            _ => return false,
        }
        true
    }

    pub fn focus_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.search.update(cx, |input, cx| input.focus(window, cx));
    }

    /// Move the selection by `delta` rows (clamped); with nothing selected, down picks the first.
    fn step(&mut self, delta: isize, cx: &mut Context<Self>) {
        let (len, current) = {
            let s = self.session.read(cx);
            (
                s.results.len(),
                s.selected.and_then(|id| s.results.iter().position(|e| e.id == id)),
            )
        };
        if len == 0 {
            return;
        }
        let next = match current {
            Some(i) => (i as isize + delta).clamp(0, len as isize - 1) as usize,
            None if delta == isize::MAX / 2 => len - 1,
            None => 0,
        };
        let id = self.session.read(cx).results[next].id;
        self.session.update(cx, |s, cx| s.request_select(id, cx));
        self.scroll.scroll_to_item(next, ScrollStrategy::Nearest);
    }

    /// Title and hint of the empty state.
    fn empty_message(&self, cx: &Context<Self>) -> (&'static str, &'static str) {
        let s = self.session.read(cx);
        if !s.query.is_empty() {
            ("No matches", "Try a title, user name, URL, tag or group.")
        } else if s.scope == SearchScope::RecycleBin {
            (
                "The recycle bin is empty",
                "Deleted entries wait here until you empty it.",
            )
        } else if s.is_writable() {
            (
                "No entries here yet",
                if cfg!(target_os = "macos") {
                    "Press ⌘N to add one."
                } else {
                    "Press Ctrl+N to add one."
                },
            )
        } else {
            ("No entries here", "This vault is read-only.")
        }
    }
}

/// The letter shown on an entry's tile: the first letter or digit of its title.
fn avatar_letter(title: &str) -> Option<String> {
    title
        .chars()
        .find(|c| c.is_alphanumeric())
        .map(|c| c.to_uppercase().collect())
}

impl Render for EntryList {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let session = self.session.read(cx);
        let count = session.results.len();
        // Follow the selection only when layout changes. Ordinary scrolling and
        // unrelated notifications must leave the user's chosen offset alone.
        let layout = (window.viewport_size(), count);
        let selected_row = session.selected.and_then(|id| {
            self.selected_row
                .filter(|&i| session.results.get(i).is_some_and(|item| item.id == id))
                .or_else(|| session.results.iter().position(|item| item.id == id))
        });
        if (self.last_layout.replace(layout) != Some(layout) || self.selected_row != selected_row)
            && let Some(index) = selected_row
        {
            self.scroll.scroll_to_item(index, ScrollStrategy::Nearest);
        }
        self.selected_row = selected_row;
        let writable = self.session.read(cx).is_writable();
        let theme = cx.theme();
        let (muted_fg, accent, accent_fg, hover, border, primary, on_primary) = (
            theme.muted_foreground,
            theme.accent,
            theme.accent_foreground,
            theme.muted,
            theme.border,
            theme.primary,
            theme.primary_foreground,
        );

        let body = if count == 0 {
            let searching = !self.session.read(cx).query.is_empty();
            let (title, why) = self.empty_message(cx);
            v_flex()
                .flex_1()
                .items_center()
                .justify_center()
                .gap_2()
                .px_6()
                .text_center()
                .child(icon_tile(
                    if searching { Ph::MagnifyingGlass } else { Ph::Key },
                    48.,
                    cx,
                ))
                .child(div().text_sm().font_weight(gpui::FontWeight::SEMIBOLD).child(title))
                .child(hint(why, cx))
                .into_any_element()
        } else {
            let session = self.session.clone();
            let list_focus = self.focus_handle.clone();
            let entries = uniform_list("entries", count, move |range, _window, cx| {
                let s = session.read(cx);
                let selected = s.selected;
                let (in_bin, writable) = (s.scope == SearchScope::RecycleBin, s.is_writable());
                range
                    .filter_map(|i| s.results.get(i).map(|e| (i, e)))
                    .map(|(i, e)| {
                        let id = e.id;
                        let is_sel = selected == Some(id);
                        let title = if e.title.is_empty() {
                            "(untitled)".to_string()
                        } else {
                            e.title.clone()
                        };
                        let group = e.group_path.join(" / ");
                        let sub = match (e.username.is_empty(), group.is_empty()) {
                            (false, false) => format!("{} · {}", e.username, group),
                            (false, true) => e.username.clone(),
                            (true, _) => group,
                        };
                        let session = session.clone();
                        let list_focus = list_focus.clone();
                        let (has_totp, has_passkey) = (e.has_totp, e.has_passkey);
                        let letter = avatar_letter(&e.title);
                        let (tile_bg, tile_fg) = if is_sel {
                            (primary, on_primary)
                        } else {
                            (accent, accent_fg)
                        };
                        div()
                            .id(ElementId::NamedInteger("entry".into(), i as u64))
                            .when(i == 0, |row| row.debug_selector(|| "first-entry-row".into()))
                            .when(count > 2 && i == count / 2, |row| {
                                row.debug_selector(|| "middle-entry-row".into())
                            })
                            .when(i > 0 && i + 1 == count, |row| {
                                row.debug_selector(|| "last-entry-row".into())
                            })
                            .h(px(ROW_HEIGHT))
                            .w_full()
                            .px_1()
                            .py_px()
                            .child(
                                h_flex()
                                    .size_full()
                                    .px_2()
                                    .gap_2p5()
                                    .items_center()
                                    .rounded_md()
                                    .cursor_pointer()
                                    .when(is_sel, move |el| el.bg(accent).text_color(accent_fg))
                                    .when(!is_sel, move |el| el.hover(move |s| s.bg(hover)))
                                    .child(
                                        div()
                                            .flex_none()
                                            .size(px(32.))
                                            .flex()
                                            .items_center()
                                            .justify_center()
                                            .rounded_md()
                                            .bg(tile_bg)
                                            .text_color(tile_fg)
                                            .text_sm()
                                            .font_weight(gpui::FontWeight::SEMIBOLD)
                                            .map(|el| match letter {
                                                Some(letter) => el.child(letter),
                                                None => el.child(icon_sm(Ph::Key, tile_fg)),
                                            }),
                                    )
                                    .child(
                                        v_flex()
                                            .flex_1()
                                            .min_w_0()
                                            .gap_px()
                                            .child(
                                                div()
                                                    .text_sm()
                                                    .font_weight(if is_sel {
                                                        gpui::FontWeight::SEMIBOLD
                                                    } else {
                                                        gpui::FontWeight::MEDIUM
                                                    })
                                                    .overflow_hidden()
                                                    .whitespace_nowrap()
                                                    .child(title),
                                            )
                                            .child(
                                                div()
                                                    .text_xs()
                                                    .overflow_hidden()
                                                    .whitespace_nowrap()
                                                    .text_color(muted_fg)
                                                    .child(sub),
                                            ),
                                    )
                                    .when(has_totp || has_passkey, |el| {
                                        el.child(
                                            h_flex()
                                                .flex_none()
                                                .gap_1p5()
                                                .items_center()
                                                .when(has_totp, |row| {
                                                    row.child(marker(i, "totp", Ph::Clock, "One-time code", muted_fg))
                                                })
                                                .when(has_passkey, |row| {
                                                    row.child(marker(
                                                        i,
                                                        "passkey",
                                                        Ph::Fingerprint,
                                                        "Passkey",
                                                        muted_fg,
                                                    ))
                                                }),
                                        )
                                    }),
                            )
                            .on_click({
                                let session = session.clone();
                                move |_, window, cx| {
                                    // The rows are not fields: a click puts the keys on the list.
                                    window.focus(&list_focus, cx);
                                    session.update(cx, |s, cx| s.request_select(id, cx));
                                }
                            })
                            .context_menu(move |menu, _, _| entry_menu(menu, &session, id, in_bin, writable))
                    })
                    .collect()
            })
            .track_scroll(&self.scroll)
            .size_full();
            crate::theme::pane_viewport("list-viewport", window, count, &self.scroll, entries)
                .flex_1()
                .min_h_0()
                .into_any_element()
        };

        v_flex()
            .id("entry-list")
            .size_full()
            .track_focus(&self.focus_handle)
            .on_key_down(cx.listener(|this, event: &KeyDownEvent, window, cx| {
                if this.navigate(event.keystroke.key.as_str(), window, cx) {
                    cx.stop_propagation();
                } else if !this.search.read(cx).focus_handle(cx).is_focused(window)
                    && let Some(text) = typed_text(event)
                {
                    // Typing with the rows focused starts a search with that character.
                    this.start_search(&text, window, cx);
                    cx.stop_propagation();
                }
            }))
            .child(
                div().p_2().child(
                    Input::new(&self.search)
                        .aria_label("Search entries")
                        .prefix(icon_sm(Ph::MagnifyingGlass, muted_fg)),
                ),
            )
            .child(div().px_3().pb_1().text_xs().text_color(muted_fg).child(match count {
                1 => "1 entry".to_string(),
                n => format!("{n} entries"),
            }))
            .child(body)
            .child(
                h_flex().p_2().border_t_1().border_color(border).items_center().child(
                    Button::new("new-entry")
                        .ghost()
                        .small()
                        .icon(crate::icons::icon(Ph::Plus))
                        .label(if cfg!(target_os = "macos") {
                            "New entry  ⌘N"
                        } else {
                            "New entry  Ctrl+N"
                        })
                        .disabled(!writable)
                        .tooltip(crate::actions::tooltip::<crate::actions::NewEntry>("New entry"))
                        .on_click({
                            let session = self.session.clone();
                            move |_, _, cx| session.update(cx, |s, cx| s.request_editor(EditorRequest::New, cx))
                        }),
                ),
            )
    }
}
