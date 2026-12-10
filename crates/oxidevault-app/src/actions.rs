//! App-wide actions, keyboard shortcuts and the menu bar.
//!
//! Views handle these with `.on_action(cx.listener(...))`. Actions without a handler in the
//! focused view tree do nothing.
//!
//! @see docs/specs/900-sprint/02-daily-driver/02-daily-driver.md [FR-11] [DES-UI]
//! @see docs/specs/900-sprint/03-vault-lifecycle/03-vault-lifecycle.md [FR-2] [FR-3] [DES-UI]
//! @see docs/specs/900-sprint/04-import-and-settings/04-import-and-settings.md [FR-3] [FR-5] [DES-UI]

use gpui::{App, KeyBinding, Menu, MenuItem, actions};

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
        CopyUsername,
        CopyPassword,
        CopyTotp,
        ChangeMasterKey,
        UpgradeFormat,
        ImportVault,
        ExportCsv,
        VaultSettings,
        LocalAccess,
        SecurityTimers,
        VaultHealth,
        Quit
    ]
);

pub fn init(cx: &mut App) {
    cx.bind_keys([
        KeyBinding::new(
            if cfg!(target_os = "macos") { "cmd-o" } else { "ctrl-o" },
            OpenVault,
            None,
        ),
        KeyBinding::new(if cfg!(target_os = "macos") { "cmd-s" } else { "ctrl-s" }, Save, None),
        KeyBinding::new(if cfg!(target_os = "macos") { "cmd-l" } else { "ctrl-l" }, Lock, None),
        KeyBinding::new(if cfg!(target_os = "macos") { "cmd-f" } else { "ctrl-f" }, Find, None),
        KeyBinding::new(
            if cfg!(target_os = "macos") { "cmd-n" } else { "ctrl-n" },
            NewEntry,
            None,
        ),
        KeyBinding::new(
            if cfg!(target_os = "macos") { "cmd-e" } else { "ctrl-e" },
            EditEntry,
            None,
        ),
        KeyBinding::new(
            if cfg!(target_os = "macos") {
                "cmd-backspace"
            } else {
                "ctrl-backspace"
            },
            DeleteEntry,
            None,
        ),
        KeyBinding::new(
            if cfg!(target_os = "macos") { "cmd-b" } else { "ctrl-b" },
            CopyUsername,
            None,
        ),
        KeyBinding::new(
            if cfg!(target_os = "macos") {
                "cmd-shift-c"
            } else {
                "ctrl-shift-c"
            },
            CopyPassword,
            None,
        ),
        KeyBinding::new(
            if cfg!(target_os = "macos") { "cmd-t" } else { "ctrl-t" },
            CopyTotp,
            None,
        ),
        KeyBinding::new(if cfg!(target_os = "macos") { "cmd-q" } else { "ctrl-q" }, Quit, None),
    ]);
    cx.on_action(|_: &Quit, cx| cx.quit());
    cx.set_menus(vec![
        Menu {
            name: "OxideVault".into(),
            items: vec![
                MenuItem::action("About OxideVault", About),
                MenuItem::separator(),
                MenuItem::action("Quit OxideVault", Quit),
            ],
            disabled: false,
        },
        Menu {
            name: "File".into(),
            items: vec![
                MenuItem::action("Open Vault…", OpenVault),
                MenuItem::separator(),
                MenuItem::action("New Entry", NewEntry),
                MenuItem::action("Save", Save),
                MenuItem::separator(),
                MenuItem::action("Change Master Key…", ChangeMasterKey),
                MenuItem::action("Vault Settings…", VaultSettings),
                MenuItem::action("Security Timers…", SecurityTimers),
                #[cfg(target_os = "macos")]
                MenuItem::action("Local Access…", LocalAccess),
                MenuItem::action("Vault Health…", VaultHealth),
                MenuItem::action("Upgrade to KDBX 4", UpgradeFormat),
                MenuItem::separator(),
                MenuItem::action("Import…", ImportVault),
                MenuItem::action("Export as CSV…", ExportCsv),
                MenuItem::separator(),
                MenuItem::action("Lock", Lock),
            ],
            disabled: false,
        },
        Menu {
            name: "Entry".into(),
            items: vec![
                MenuItem::action("Edit", EditEntry),
                MenuItem::action("Delete", DeleteEntry),
                MenuItem::action("Copy Username", CopyUsername),
                MenuItem::action("Copy Password", CopyPassword),
                MenuItem::action("Copy TOTP", CopyTotp),
                MenuItem::separator(),
                MenuItem::action("Find", Find),
            ],
            disabled: false,
        },
    ]);
}
