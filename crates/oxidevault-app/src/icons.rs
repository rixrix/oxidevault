//! Icons: a small set of [Phosphor](https://phosphoricons.com) icons (MIT, see
//! `assets/icons/LICENSE-phosphor`), embedded in the binary and served to GPUI as assets.
//!
//! Use `icon(Ph::Copy)` to get a `gpui_component::Icon`; size and colour it like any icon.
//!
//! @see docs/specs/200-desktop-shell/spec.md [NFR-1]
//! @see docs/specs/200-desktop-shell/design.md [DES-PANES]

use std::borrow::Cow;

use gpui::{AssetSource, SharedString};
use gpui_component::Icon;

/// The embedded Phosphor icons (regular weight).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Ph {
    ArrowCounterClockwise,
    ArrowSquareOut,
    ArrowsClockwise,
    CaretDown,
    CaretRight,
    Check,
    Clock,
    ClockCounterClockwise,
    Copy,
    DotsThree,
    DownloadSimple,
    Eye,
    EyeSlash,
    File,
    Fingerprint,
    FloppyDisk,
    Folder,
    FolderOpen,
    FolderPlus,
    Globe,
    Key,
    Lock,
    LockOpen,
    MagnifyingGlass,
    Note,
    Paperclip,
    Password,
    PencilSimple,
    Plus,
    Recycle,
    ShieldCheck,
    SlidersHorizontal,
    Stack,
    Tag,
    Trash,
    User,
    Vault,
    Warning,
    X,
}

impl Ph {
    pub fn path(self) -> &'static str {
        match self {
            Ph::ArrowCounterClockwise => "icons/arrow-counter-clockwise.svg",
            Ph::ArrowSquareOut => "icons/arrow-square-out.svg",
            Ph::ArrowsClockwise => "icons/arrows-clockwise.svg",
            Ph::CaretDown => "icons/caret-down.svg",
            Ph::CaretRight => "icons/caret-right.svg",
            Ph::Check => "icons/check.svg",
            Ph::Clock => "icons/clock.svg",
            Ph::ClockCounterClockwise => "icons/clock-counter-clockwise.svg",
            Ph::Copy => "icons/copy.svg",
            Ph::DotsThree => "icons/dots-three.svg",
            Ph::DownloadSimple => "icons/download-simple.svg",
            Ph::Eye => "icons/eye.svg",
            Ph::EyeSlash => "icons/eye-slash.svg",
            Ph::File => "icons/file.svg",
            Ph::Fingerprint => "icons/fingerprint.svg",
            Ph::FloppyDisk => "icons/floppy-disk.svg",
            Ph::Folder => "icons/folder.svg",
            Ph::FolderOpen => "icons/folder-open.svg",
            Ph::FolderPlus => "icons/folder-plus.svg",
            Ph::Globe => "icons/globe.svg",
            Ph::Key => "icons/key.svg",
            Ph::Lock => "icons/lock.svg",
            Ph::LockOpen => "icons/lock-open.svg",
            Ph::MagnifyingGlass => "icons/magnifying-glass.svg",
            Ph::Note => "icons/note.svg",
            Ph::Paperclip => "icons/paperclip.svg",
            Ph::Password => "icons/password.svg",
            Ph::PencilSimple => "icons/pencil-simple.svg",
            Ph::Plus => "icons/plus.svg",
            Ph::Recycle => "icons/recycle.svg",
            Ph::ShieldCheck => "icons/shield-check.svg",
            Ph::SlidersHorizontal => "icons/sliders-horizontal.svg",
            Ph::Stack => "icons/stack.svg",
            Ph::Tag => "icons/tag.svg",
            Ph::Trash => "icons/trash.svg",
            Ph::User => "icons/user.svg",
            Ph::Vault => "icons/vault.svg",
            Ph::Warning => "icons/warning.svg",
            Ph::X => "icons/x.svg",
        }
    }
}

// @see docs/specs/200-desktop-shell/spec.md [NFR-1]
// @see docs/specs/200-desktop-shell/design.md [DES-PANES]
/// An icon element for `name`.
pub fn icon(name: Ph) -> Icon {
    Icon::empty().path(name.path())
}

static FILES: &[(&str, &[u8])] = &[
    (
        "brand/crest.svg",
        include_bytes!("../../../docs/assets/oxidevault-logo.svg"),
    ),
    (
        "icons/arrow-counter-clockwise.svg",
        include_bytes!("../assets/icons/arrow-counter-clockwise.svg"),
    ),
    (
        "icons/arrow-square-out.svg",
        include_bytes!("../assets/icons/arrow-square-out.svg"),
    ),
    (
        "icons/arrows-clockwise.svg",
        include_bytes!("../assets/icons/arrows-clockwise.svg"),
    ),
    ("icons/caret-down.svg", include_bytes!("../assets/icons/caret-down.svg")),
    (
        "icons/caret-right.svg",
        include_bytes!("../assets/icons/caret-right.svg"),
    ),
    ("icons/check.svg", include_bytes!("../assets/icons/check.svg")),
    ("icons/clock.svg", include_bytes!("../assets/icons/clock.svg")),
    (
        "icons/clock-counter-clockwise.svg",
        include_bytes!("../assets/icons/clock-counter-clockwise.svg"),
    ),
    ("icons/copy.svg", include_bytes!("../assets/icons/copy.svg")),
    ("icons/dots-three.svg", include_bytes!("../assets/icons/dots-three.svg")),
    (
        "icons/download-simple.svg",
        include_bytes!("../assets/icons/download-simple.svg"),
    ),
    ("icons/eye.svg", include_bytes!("../assets/icons/eye.svg")),
    ("icons/eye-slash.svg", include_bytes!("../assets/icons/eye-slash.svg")),
    ("icons/file.svg", include_bytes!("../assets/icons/file.svg")),
    (
        "icons/fingerprint.svg",
        include_bytes!("../assets/icons/fingerprint.svg"),
    ),
    (
        "icons/floppy-disk.svg",
        include_bytes!("../assets/icons/floppy-disk.svg"),
    ),
    ("icons/folder.svg", include_bytes!("../assets/icons/folder.svg")),
    (
        "icons/folder-open.svg",
        include_bytes!("../assets/icons/folder-open.svg"),
    ),
    (
        "icons/folder-plus.svg",
        include_bytes!("../assets/icons/folder-plus.svg"),
    ),
    ("icons/globe.svg", include_bytes!("../assets/icons/globe.svg")),
    ("icons/key.svg", include_bytes!("../assets/icons/key.svg")),
    ("icons/lock.svg", include_bytes!("../assets/icons/lock.svg")),
    ("icons/lock-open.svg", include_bytes!("../assets/icons/lock-open.svg")),
    // The toolkit's own name for the search icon, which its command palette draws.
    (
        "icons/search.svg",
        include_bytes!("../assets/icons/magnifying-glass.svg"),
    ),
    (
        "icons/magnifying-glass.svg",
        include_bytes!("../assets/icons/magnifying-glass.svg"),
    ),
    ("icons/note.svg", include_bytes!("../assets/icons/note.svg")),
    ("icons/paperclip.svg", include_bytes!("../assets/icons/paperclip.svg")),
    ("icons/password.svg", include_bytes!("../assets/icons/password.svg")),
    (
        "icons/pencil-simple.svg",
        include_bytes!("../assets/icons/pencil-simple.svg"),
    ),
    ("icons/plus.svg", include_bytes!("../assets/icons/plus.svg")),
    ("icons/recycle.svg", include_bytes!("../assets/icons/recycle.svg")),
    (
        "icons/shield-check.svg",
        include_bytes!("../assets/icons/shield-check.svg"),
    ),
    (
        "icons/sliders-horizontal.svg",
        include_bytes!("../assets/icons/sliders-horizontal.svg"),
    ),
    ("icons/stack.svg", include_bytes!("../assets/icons/stack.svg")),
    ("icons/tag.svg", include_bytes!("../assets/icons/tag.svg")),
    ("icons/trash.svg", include_bytes!("../assets/icons/trash.svg")),
    ("icons/user.svg", include_bytes!("../assets/icons/user.svg")),
    ("icons/vault.svg", include_bytes!("../assets/icons/vault.svg")),
    ("icons/warning.svg", include_bytes!("../assets/icons/warning.svg")),
    ("icons/x.svg", include_bytes!("../assets/icons/x.svg")),
];

/// GPUI asset source serving the embedded icons. Register with `application().with_assets(Assets)`.
pub struct Assets;

impl AssetSource for Assets {
    fn load(&self, path: &str) -> gpui::Result<Option<Cow<'static, [u8]>>> {
        Ok(FILES
            .iter()
            .find(|(p, _)| *p == path)
            .map(|(_, bytes)| Cow::Borrowed(*bytes)))
    }

    fn list(&self, path: &str) -> gpui::Result<Vec<SharedString>> {
        Ok(FILES
            .iter()
            .filter(|(p, _)| p.starts_with(path))
            .map(|(p, _)| SharedString::from(*p))
            .collect())
    }
}
