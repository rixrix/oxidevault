//! Left pane: scopes (all entries, group tree with counts, tags, recycle bin).
//!
//! Activating a row sets the session scope; the selected scope is highlighted. When the core has
//! no group tree yet (`session.tree` is `None`) only "All entries" and the tags are shown.
//!
//! The tags section can be folded away; the choice is kept in the preferences file.
//!
//! @see docs/specs/210-search-and-navigation/spec.md [FR-1]
//! @see docs/specs/210-search-and-navigation/design.md [DES-OVR]
//! @see docs/specs/220-preferences/spec.md [FR-3] [FR-4]
//! @see docs/specs/220-preferences/design.md [DES-LAYOUT]

use std::collections::HashSet;

use gpui::prelude::FluentBuilder as _;
use gpui::{
    AnyElement, Context, ElementId, Entity, InteractiveElement as _, IntoElement, ParentElement as _, Render,
    StatefulInteractiveElement as _, Styled as _, Window, div, px,
};
use gpui_component::button::{Button, ButtonVariants as _};
use gpui_component::menu::{ContextMenuExt as _, PopupMenu, PopupMenuItem};
use gpui_component::{ActiveTheme as _, Sizable as _, h_flex, v_flex};
use oxidevault_core::{Command, GroupId, GroupNode, SearchScope};

use crate::dialogs::Prompt;
use crate::icons::Ph;
use crate::prefs::Prefs;
use crate::session::Session;
use crate::theme::icon_sm;

pub struct Sidebar {
    scroll: gpui::ScrollHandle,
    last_target: Option<(gpui::FocusHandle, usize, gpui::Size<gpui::Pixels>)>,
    session: Entity<Session>,
    /// Groups the user collapsed; everything else is expanded.
    collapsed: HashSet<GroupId>,
    fold_on_first_tree: bool,
    /// Entry count for "All entries" when the group tree can't provide it.
    fallback_total: usize,
    fallback_revision: Option<u64>,
    /// The tags section is folded away. Stored when it changes, never per frame.
    tags_collapsed: bool,
}

// @see docs/specs/210-search-and-navigation/spec.md [FR-5]
// @see docs/specs/210-search-and-navigation/design.md [DES-FOCUS]
/// GPUI routes Enter and Space to the same click handler as pointer input.
fn sidebar_button(
    id: impl Into<ElementId>,
    label: impl Into<gpui::SharedString>,
    cx: &Context<Sidebar>,
) -> gpui::Stateful<gpui::Div> {
    let ring = cx.theme().ring;
    div()
        .id(id)
        .role(gpui::Role::Button)
        .aria_label(label)
        .tab_index(0)
        .border_1()
        .border_color(gpui::transparent_black())
        .focus_visible(move |style| style.border_color(ring))
}

/// One visible row of the flattened group tree.
struct GroupRow {
    id: GroupId,
    name: String,
    depth: usize,
    count: usize,
    has_children: bool,
    expanded: bool,
}

/// Entries in this group and all its subgroups.
fn subtree_count(node: &GroupNode) -> usize {
    node.entry_count
        + node
            .children
            .iter()
            .filter(|c| !c.is_recycle_bin)
            .map(subtree_count)
            .sum::<usize>()
}

fn find_bin(node: &GroupNode) -> Option<&GroupNode> {
    if node.is_recycle_bin {
        return Some(node);
    }
    node.children.iter().find_map(find_bin)
}

// @see docs/specs/210-search-and-navigation/spec.md [FR-5]
// @see docs/specs/210-search-and-navigation/design.md [DES-FOCUS]
fn flatten(node: &GroupNode, depth: usize, collapsed: &HashSet<GroupId>, out: &mut Vec<GroupRow>) {
    let children: Vec<&GroupNode> = node.children.iter().filter(|c| !c.is_recycle_bin).collect();
    let expanded = !collapsed.contains(&node.id);
    out.push(GroupRow {
        id: node.id,
        name: node.name.clone(),
        depth,
        count: subtree_count(node),
        has_children: !children.is_empty(),
        expanded,
    });
    if expanded {
        for child in children {
            flatten(child, depth + 1, collapsed, out);
        }
    }
}

// @see docs/specs/220-preferences/spec.md [FR-3] [FR-4]
// @see docs/specs/220-preferences/design.md [DES-LAYOUT]
/// Keep the root open so all top-level folders are reachable. A deeper
/// branch stays folded until explicitly opened, even after opening its parent.
fn seed_folders(root: &GroupNode, collapsed: &mut HashSet<GroupId>) {
    for child in root.children.iter().filter(|child| !child.is_recycle_bin) {
        if child.children.iter().any(|c| !c.is_recycle_bin) {
            collapsed.insert(child.id);
            seed_folders(child, collapsed);
        }
    }
}

/// A menu item that opens a dialog.
fn prompt_item(label: &'static str, session: &Entity<Session>, prompt: Prompt) -> PopupMenuItem {
    let session = session.clone();
    PopupMenuItem::new(label)
        .on_click(move |_, _, cx| session.update(cx, |s, cx| s.set_prompt(Some(prompt.clone()), cx)))
}

/// Context menu of a group row. The root can't be renamed, moved or deleted.
fn group_menu(menu: PopupMenu, session: &Entity<Session>, id: GroupId, name: String, is_root: bool) -> PopupMenu {
    let menu = menu.item(prompt_item("New subgroup", session, Prompt::NewGroup { parent: id }));
    if is_root {
        return menu;
    }
    menu.item(prompt_item("Rename", session, Prompt::RenameGroup { id, name }))
        .item(prompt_item("Move to…", session, Prompt::MoveGroup { id }))
        .separator()
        .item(prompt_item("Delete", session, Prompt::ConfirmDeleteGroup(id)).danger())
}

impl Sidebar {
    pub fn new(session: Entity<Session>, _window: &mut Window, cx: &mut Context<Self>) -> Self {
        cx.observe(&session, |this, _, cx| {
            this.refresh_total(cx);
            cx.notify();
        })
        .detach();
        let prefs = Prefs::load();
        let mut this = Self {
            scroll: gpui::ScrollHandle::new(),
            last_target: None,
            session,
            collapsed: HashSet::new(),
            fallback_total: 0,
            fallback_revision: None,
            tags_collapsed: prefs.tags_collapsed,
            fold_on_first_tree: prefs.folders_collapsed,
        };
        this.refresh_total(cx);
        this
    }

    /// Without a group tree, count all entries once per vault revision.
    fn refresh_total(&mut self, cx: &mut Context<Self>) {
        let (revision, has_tree, plain_all) = {
            let s = self.session.read(cx);
            (
                s.revision,
                s.tree.is_some(),
                s.scope == SearchScope::All && s.query.is_empty(),
            )
        };
        if has_tree {
            if self.fold_on_first_tree
                && let Some(root) = &self.session.read(cx).tree
            {
                seed_folders(root, &mut self.collapsed);
                self.fold_on_first_tree = false;
            }
            return;
        }
        if plain_all {
            self.fallback_total = self.session.read(cx).results.len();
            self.fallback_revision = Some(revision);
            return;
        }
        if self.fallback_revision == Some(revision) {
            return;
        }
        self.fallback_revision = Some(revision);
        let list = Command::List {
            scope: SearchScope::All,
            query: String::new(),
        };
        if let Ok(oxidevault_core::Outcome::Entries(entries)) = self.session.update(cx, |s, cx| s.execute(list, cx)) {
            self.fallback_total = entries.len();
        }
    }

    /// Whether the tags section is folded away.
    pub fn tags_collapsed(&self) -> bool {
        self.tags_collapsed
    }

    // @see docs/specs/220-preferences/spec.md [FR-3] [FR-4]
    // @see docs/specs/220-preferences/design.md [DES-LAYOUT]
    /// Fold or unfold the tags section and remember the choice.
    pub fn toggle_tags(&mut self, cx: &mut Context<Self>) {
        self.tags_collapsed = !self.tags_collapsed;
        Prefs::store_tags_collapsed(self.tags_collapsed);
        cx.notify();
    }

    // @see docs/specs/210-search-and-navigation/spec.md [FR-1]
    // @see docs/specs/210-search-and-navigation/design.md [DES-OVR]
    fn set_scope(&mut self, scope: SearchScope, cx: &mut Context<Self>) {
        self.session.update(cx, |s, cx| s.set_scope(scope, cx));
    }

    /// A clickable row: label on the left, optional count on the right.
    #[expect(
        clippy::too_many_arguments,
        reason = "The row renderer takes the visible fields and GPUI context together"
    )]
    fn row(
        &self,
        id: impl Into<ElementId>,
        depth: usize,
        selected: bool,
        label: String,
        count: Option<usize>,
        lead: Option<AnyElement>,
        cx: &mut Context<Self>,
    ) -> gpui::Stateful<gpui::Div> {
        let theme = cx.theme();
        let (hover, accent, accent_fg, muted_fg) = (
            theme.muted,
            theme.accent,
            theme.accent_foreground,
            theme.muted_foreground,
        );
        sidebar_button(id, label.clone(), cx)
            .aria_toggled(if selected {
                gpui::Toggled::True
            } else {
                gpui::Toggled::False
            })
            .flex()
            .items_center()
            .gap_1p5()
            .h(px(30.))
            .flex_shrink_0()
            .pl(px(6. + 14. * depth as f32))
            .pr_2()
            .rounded_md()
            .text_sm()
            .cursor_pointer()
            .when(selected, move |el| {
                el.bg(accent)
                    .text_color(accent_fg)
                    .font_weight(gpui::FontWeight::MEDIUM)
            })
            .when(!selected, move |el| el.hover(move |s| s.bg(hover)))
            .children(lead)
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .child(label),
            )
            .when_some(count, move |el, n| {
                el.child(div().text_xs().text_color(muted_fg).child(n.to_string()))
            })
    }
}

impl Render for Sidebar {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (scope, tree, tags) = {
            let s = self.session.read(cx);
            (s.scope.clone(), s.tree.clone(), s.tags.clone())
        };
        let muted = cx.theme().muted_foreground;
        let primary = cx.theme().primary;
        let lead_icon =
            move |name: Ph, selected: bool| icon_sm(name, if selected { primary } else { muted }).into_any_element();
        let heading = |text: &'static str| {
            div()
                .px_2()
                .pt_4()
                .pb_1()
                .text_xs()
                .font_weight(gpui::FontWeight::SEMIBOLD)
                .text_color(muted)
                .child(text)
        };

        let total = match &tree {
            Some(root) => subtree_count(root),
            None => self.fallback_total,
        };
        let mut rows: Vec<AnyElement> = Vec::new();
        let mut target = None;
        let mut row_focus = |id: ElementId, index: usize, cx: &mut Context<Self>| {
            let handle = window
                .use_keyed_state(id, cx, |_, cx| cx.focus_handle().tab_stop(true))
                .read(cx)
                .clone();
            if handle.is_focused(window) {
                target = Some((handle.clone(), index, window.viewport_size()));
            }
            handle
        };

        rows.push(
            self.row(
                "scope-all",
                0,
                scope == SearchScope::All,
                "All entries".into(),
                Some(total),
                Some(lead_icon(Ph::Stack, scope == SearchScope::All)),
                cx,
            )
            .track_focus(&row_focus("all-focus".into(), rows.len(), cx))
            .on_click(cx.listener(|this, _, _, cx| this.set_scope(SearchScope::All, cx)))
            .into_any_element(),
        );

        if let Some(root) = &tree {
            rows.push(heading("GROUPS").into_any_element());
            let mut flat = Vec::new();
            flatten(root, 0, &self.collapsed, &mut flat);
            for (position, g) in flat.into_iter().enumerate() {
                let (gid, selected) = (g.id, scope == SearchScope::Group(g.id));
                let has_children = g.has_children;
                let focus = has_children.then(|| row_focus(format!("disclosure-{gid}").into(), rows.len(), cx));
                let caret = if let Some(handle) = &focus {
                    sidebar_button(format!("chevron-{gid}"), format!("Toggle {}", g.name), cx)
                        .track_focus(handle)
                        .debug_selector(move || format!("folder-toggle-{position}"))
                        .aria_expanded(g.expanded)
                } else {
                    div().id(format!("spacer-{gid}"))
                }
                .w(px(16.))
                .h(px(16.))
                .flex_none()
                .flex()
                .items_center()
                .justify_center()
                .rounded_sm()
                .when(has_children, |el| {
                    el.cursor_pointer()
                        .hover(|s| s.bg(cx.theme().muted))
                        .child(icon_sm(if g.expanded { Ph::CaretDown } else { Ph::CaretRight }, muted).size(px(12.)))
                        .on_click(cx.listener(move |this, _, window, cx| {
                            if !this.collapsed.remove(&gid) {
                                if let Some(handle) = &focus {
                                    window.focus(handle, cx);
                                }
                                this.collapsed.insert(gid);
                            }
                            cx.stop_propagation();
                            cx.notify();
                        }))
                });
                let folder = if g.expanded && g.has_children {
                    Ph::FolderOpen
                } else {
                    Ph::Folder
                };
                let chevron_el = h_flex()
                    .gap_1()
                    .items_center()
                    .child(caret)
                    .child(lead_icon(folder, selected));
                let (is_root, name, session) = (g.depth == 0, g.name.clone(), self.session.clone());
                let row = self
                    .row(
                        format!("group-{gid}"),
                        g.depth,
                        selected,
                        g.name,
                        Some(g.count),
                        Some(chevron_el.into_any_element()),
                        cx,
                    )
                    .track_focus(&row_focus(format!("group-focus-{gid}").into(), rows.len(), cx))
                    .debug_selector(move || format!("folder-depth-{}", g.depth))
                    .on_click(cx.listener(move |this, _, _, cx| this.set_scope(SearchScope::Group(gid), cx)))
                    .context_menu(move |menu, _, _| group_menu(menu, &session, gid, name.clone(), is_root));
                rows.push(row.into_any_element());
            }
        }

        if !tags.is_empty() {
            let collapsed = self.tags_collapsed;
            rows.push(
                sidebar_button("tags-heading", "Tags", cx)
                    .track_focus(&row_focus("tags-focus".into(), rows.len(), cx))
                    .aria_expanded(!collapsed)
                    .flex()
                    .debug_selector(|| "tags-heading".into())
                    .gap_1()
                    .items_center()
                    .pl_1()
                    .pr_2()
                    .pt_4()
                    .pb_1()
                    .cursor_pointer()
                    .text_xs()
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .text_color(muted)
                    .child(icon_sm(if collapsed { Ph::CaretRight } else { Ph::CaretDown }, muted).size(px(12.)))
                    .child("TAGS")
                    .on_click(cx.listener(|this, _, _, cx| this.toggle_tags(cx)))
                    .into_any_element(),
            );
            let middle = tags.len() / 2;
            for (index, tag) in tags.into_iter().enumerate().filter(|_| !collapsed) {
                let selected = scope == SearchScope::Tag(tag.clone());
                // The sorted position changes when a tag is added. Keep the key local
                // to the view and use the opaque focus handle as the row ID.
                let focus = row_focus(format!("tag-focus-{tag}").into(), rows.len(), cx);
                let target = tag.clone();
                rows.push(
                    self.row(
                        &focus,
                        0,
                        selected,
                        tag.clone(),
                        None,
                        Some(lead_icon(Ph::Tag, selected)),
                        cx,
                    )
                    .track_focus(&focus)
                    .when(index == middle, |row| row.debug_selector(|| "middle-tag-row".into()))
                    .on_click(cx.listener(move |this, _, _, cx| this.set_scope(SearchScope::Tag(target.clone()), cx)))
                    .into_any_element(),
                );
            }
        }

        let bin = tree.as_ref().and_then(find_bin).map(|b| b.entry_count);
        let new_group_parent = self.session.read(cx).target_group();
        rows.push(div().flex_1().into_any_element());
        if let Some(count) = bin {
            let session = self.session.clone();
            let bin_row = self
                .row(
                    "scope-bin",
                    0,
                    scope == SearchScope::RecycleBin,
                    "Recycle bin".into(),
                    Some(count),
                    Some(lead_icon(Ph::Trash, scope == SearchScope::RecycleBin)),
                    cx,
                )
                .track_focus(&row_focus("bin-focus".into(), rows.len(), cx))
                .on_click(cx.listener(|this, _, _, cx| this.set_scope(SearchScope::RecycleBin, cx)))
                .context_menu(move |menu, _, _| {
                    menu.item(prompt_item("Empty recycle bin", &session, Prompt::ConfirmEmptyBin))
                });
            rows.push(bin_row.into_any_element());
        }
        let row_count = rows.len();
        let content = v_flex()
            .id("sidebar")
            .size_full()
            .p_2()
            .gap_px()
            .overflow_y_scroll()
            .track_scroll(&self.scroll)
            .children(rows)
            .when_some(new_group_parent, |el, parent| {
                let session = self.session.clone();
                el.child(
                    div()
                        .debug_selector(|| "last-folder-action".into())
                        .pt_1()
                        .flex_shrink_0()
                        .child(
                            Button::new("new-group")
                                .track_focus(&row_focus("new-group-focus".into(), row_count, cx))
                                .ghost()
                                .small()
                                .icon(crate::icons::icon(Ph::FolderPlus))
                                .label("New group")
                                .on_click(move |_, _, cx| {
                                    session.update(cx, |s, cx| s.set_prompt(Some(Prompt::NewGroup { parent }), cx));
                                }),
                        ),
                )
            });
        // Reveal on navigation or resize. Repeated paints must leave manual scrolling alone.
        if self.last_target != target {
            if let Some((_, index, _)) = &target {
                self.scroll.scroll_to_item(*index);
            }
            self.last_target = target;
        }
        crate::theme::pane_viewport("folder-viewport", window, row_count, &self.scroll, content)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn group(children: Vec<GroupNode>) -> GroupNode {
        GroupNode {
            id: GroupId::new(),
            name: "Synthetic".into(),
            entry_count: 0,
            is_recycle_bin: false,
            children,
        }
    }

    #[test]
    fn folder_startup_seeds_only_expandable_descendants_of_this_root() {
        let root = group(vec![
            group(vec![group(vec![group(vec![])])]),
            group(vec![group(vec![])]),
            group(vec![]),
        ]);
        let mut collapsed = HashSet::new();
        seed_folders(&root, &mut collapsed);
        let mut rows = Vec::new();
        flatten(&root, 0, &collapsed, &mut rows);
        assert_eq!(rows.len(), 4);
        assert_eq!(collapsed.len(), 3);
        assert!(collapsed.remove(&root.children[0].id));
        rows.clear();
        flatten(&root, 0, &collapsed, &mut rows);
        assert_eq!(rows.len(), 5);
        assert!(!rows[2].expanded && !rows[3].expanded);
        let next = group(vec![group(vec![group(vec![])])]);
        let mut different = HashSet::new();
        seed_folders(&next, &mut different);
        assert_eq!(different, HashSet::from([next.children[0].id]));
        let mut empty = HashSet::new();
        seed_folders(&group(vec![]), &mut empty);
        assert!(empty.is_empty());
    }
}
