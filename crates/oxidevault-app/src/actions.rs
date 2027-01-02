//! App-wide actions, keyboard shortcuts and the menu bar.
//!
//! Views handle these with `.on_action(cx.listener(...))`. Actions without a handler in the
//! focused view tree do nothing.
//!
//! @see docs/specs/210-search-and-navigation/spec.md [FR-3] [FR-4]
//! @see docs/specs/210-search-and-navigation/design.md [DES-PALETTE]

use gpui::{Action, App, KeyBinding, Menu, MenuItem, SharedString, Window, actions};

actions!(
    oxidevault,
    [
        About,
        OpenVault,
        Save,
        Lock,
        Find,
        NewEntry,
        EditEntry,
        DeleteEntry,
        MoveToGroup,
        OpenUrl,
        CopyUsername,
        CopyPassword,
        CopyTotp,
        ChangeMasterKey,
        UpgradeFormat,
        ImportVault,
        ExportCsv,
        VaultSettings,
        LocalAccess,
        Preferences,
        VaultHealth,
        OpenPalette,
        OpenGenerator,
        Quit
    ]
);

/// The menu an action belongs to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MenuName {
    App,
    File,
    Entry,
}

impl MenuName {
    /// The title in the menu bar.
    pub fn title(self) -> &'static str {
        match self {
            Self::App => "OxideVault",
            Self::File => "File",
            Self::Entry => "Entry",
        }
    }
}

/// One row of the action table: everything the menus, the tooltips and the palette show about an
/// action.
pub struct ActionDef {
    /// The menu and palette label.
    pub label: &'static str,
    pub menu: MenuName,
    /// A separator goes between neighbours of a menu whose groups differ.
    pub group: u8,
    /// The key after the platform's primary modifier (Command on macOS, Ctrl elsewhere), such as
    /// `o` or `shift-c`. `None` for an action without a shortcut.
    pub key: Option<&'static str>,
    /// True if the action works on the selected entry, so the palette offers it only with one.
    pub needs_entry: bool,
    /// True if the action exists only on macOS.
    pub macos_only: bool,
    build: fn() -> Box<dyn Action>,
}

impl ActionDef {
    /// A new instance of the action.
    pub fn action(&self) -> Box<dyn Action> {
        (self.build)()
    }

    /// The action's registered name, for example `oxidevault::Save`.
    pub fn name(&self) -> &'static str {
        self.action().name()
    }

    /// The binding in GPUI syntax, such as `cmd-shift-c`.
    pub fn keystroke(&self) -> Option<String> {
        let primary = if cfg!(target_os = "macos") { "cmd" } else { "ctrl" };
        self.key.map(|key| format!("{primary}-{key}"))
    }

    /// The shortcut as people read it: `⌘⇧C` on macOS, `Ctrl+Shift+C` elsewhere.
    pub fn shortcut_label(&self) -> Option<String> {
        self.keystroke().map(|keystroke| shortcut_text(&keystroke))
    }
}

macro_rules! def {
    ($label:expr, $menu:ident, $group:expr, $key:expr, $needs_entry:expr, $macos_only:expr, $action:ident) => {
        ActionDef {
            label: $label,
            menu: MenuName::$menu,
            group: $group,
            key: $key,
            needs_entry: $needs_entry,
            macos_only: $macos_only,
            build: || Box::new($action),
        }
    };
}

/// Every action with a menu item, in menu order.
static TABLE: [ActionDef; 24] = [
    def!("About OxideVault", App, 0, None, false, false, About),
    def!("Preferences…", App, 0, Some(","), false, false, Preferences),
    def!("Quit OxideVault", App, 1, Some("q"), false, false, Quit),
    def!("Open Vault…", File, 0, Some("o"), false, false, OpenVault),
    def!("New Entry", File, 1, Some("n"), false, false, NewEntry),
    def!("Save", File, 1, Some("s"), false, false, Save),
    def!("Change Master Key…", File, 2, None, false, false, ChangeMasterKey),
    def!("Vault Settings…", File, 2, None, false, false, VaultSettings),
    def!("Local Access…", File, 2, None, false, true, LocalAccess),
    def!("Vault Health…", File, 2, None, false, false, VaultHealth),
    def!("Password Generator…", File, 2, None, false, false, OpenGenerator),
    def!("Upgrade to KDBX 4", File, 2, None, false, false, UpgradeFormat),
    def!("Import…", File, 3, None, false, false, ImportVault),
    def!("Export as CSV…", File, 3, None, false, false, ExportCsv),
    def!("Lock", File, 4, Some("l"), false, false, Lock),
    def!("Edit", Entry, 0, Some("e"), true, false, EditEntry),
    def!("Delete", Entry, 0, Some("backspace"), true, false, DeleteEntry),
    def!("Move to Group…", Entry, 0, Some("shift-m"), true, false, MoveToGroup),
    def!("Open URL", Entry, 1, Some("shift-u"), true, false, OpenUrl),
    def!("Copy Username", Entry, 1, Some("b"), true, false, CopyUsername),
    def!("Copy Password", Entry, 1, Some("shift-c"), true, false, CopyPassword),
    def!("Copy TOTP", Entry, 1, Some("t"), true, false, CopyTotp),
    def!("Find", Entry, 2, Some("f"), false, false, Find),
    def!("Command Palette…", Entry, 2, Some("k"), false, false, OpenPalette),
];

// @see docs/specs/210-search-and-navigation/spec.md [FR-3] [FR-4]
// @see docs/specs/210-search-and-navigation/design.md [DES-PALETTE]
/// Every action on this platform, in menu order.
pub fn table() -> impl Iterator<Item = &'static ActionDef> {
    TABLE
        .iter()
        .filter(|def| !(def.macos_only && !cfg!(target_os = "macos")))
}

/// The actions of one menu, in order.
pub fn menu_actions(menu: MenuName) -> impl Iterator<Item = &'static ActionDef> {
    table().filter(move |def| def.menu == menu)
}

// @see docs/specs/210-search-and-navigation/spec.md [FR-3] [FR-4]
// @see docs/specs/210-search-and-navigation/design.md [DES-PALETTE]
/// What the palette lists as commands: every menu action except the palette itself.
pub fn palette_commands() -> impl Iterator<Item = &'static ActionDef> {
    table().filter(|def| def.name() != OpenPalette.name())
}

/// The table row of action type `A`, if this platform has it.
pub fn find<A: Action>() -> Option<&'static ActionDef> {
    table().find(|def| def.name() == A::name_for_type())
}

/// `base` followed by the action's shortcut, for a control's tooltip: `Save (⌘S)`.
pub fn tooltip<A: Action>(base: &str) -> SharedString {
    match find::<A>().and_then(ActionDef::shortcut_label) {
        Some(shortcut) => format!("{base} ({shortcut})").into(),
        None => base.to_string().into(),
    }
}

/// A shortcut in GPUI syntax rendered as text for this platform.
fn shortcut_text(keystroke: &str) -> String {
    let mac = cfg!(target_os = "macos");
    let parts: Vec<&str> = keystroke.split('-').collect();
    let mut out: Vec<String> = Vec::new();
    for part in parts {
        out.push(match (part, mac) {
            ("cmd", true) => "⌘".into(),
            ("ctrl", true) => "⌃".into(),
            ("shift", true) => "⇧".into(),
            ("alt", true) => "⌥".into(),
            ("cmd" | "ctrl", false) => "Ctrl".into(),
            ("shift", false) => "Shift".into(),
            ("alt", false) => "Alt".into(),
            ("backspace", true) => "⌫".into(),
            ("backspace", false) => "Backspace".into(),
            (key, _) => key.to_uppercase(),
        });
    }
    if mac { out.concat() } else { out.join("+") }
}

pub fn init(cx: &mut App) {
    let bindings: Vec<KeyBinding> = table()
        .filter_map(|def| {
            let keystroke = def.keystroke()?;
            // The table is static and its keys are checked by a test, so a bad one is skipped
            // here rather than panicking at startup.
            KeyBinding::load(&keystroke, def.action(), None, false, None, cx).ok()
        })
        .collect();
    cx.bind_keys(bindings);
    cx.on_action(|_: &Quit, cx| cx.quit());
    cx.set_menus(menus());
}

/// The menu bar, built from the table.
pub fn menus() -> Vec<Menu> {
    [MenuName::App, MenuName::File, MenuName::Entry]
        .into_iter()
        .map(|menu| {
            let mut items: Vec<MenuItem> = Vec::new();
            let mut previous = None;
            for def in menu_actions(menu) {
                if previous.is_some_and(|group| group != def.group) {
                    items.push(MenuItem::separator());
                }
                previous = Some(def.group);
                items.push(MenuItem::Action {
                    name: def.label.into(),
                    action: def.action(),
                    os_action: None,
                    checked: false,
                    disabled: false,
                });
            }
            Menu {
                name: menu.title().into(),
                items,
                disabled: false,
            }
        })
        .collect()
}

// @see docs/specs/200-desktop-shell/spec.md [FR-3] [FR-4]
// @see docs/specs/200-desktop-shell/design.md [DES-EDIT]
/// Hold back Quit and the window's close button until `may_quit` agrees. The operating system can
/// still end the app without asking, for example at shutdown.
pub(crate) fn guard_quit(window: &Window, cx: &mut App, may_quit: impl Fn(&mut App) -> bool + Clone + 'static) {
    let handle = window.window_handle();
    let may_close = may_quit.clone();
    window.on_window_should_close(cx, move |_, cx| may_close(cx));
    // Runs before the handler in `init`, which quits. A global handler also gets Quit while the
    // window is minimized.
    cx.on_action(move |_: &Quit, cx| {
        if may_quit(cx) {
            cx.propagate();
            return;
        }
        // Without an active window, GPUI goes on to the next handler unless told to stop.
        cx.stop_propagation();
        // The window may be minimized or behind others, with the question in it.
        cx.defer(move |cx| {
            handle.update(cx, |_, window, _| window.activate_window()).ok();
        });
    });
}
