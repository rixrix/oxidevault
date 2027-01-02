//! Check the names passed to the button toolkit, including controls inside dialogs.
//!
//! @see docs/specs/200-desktop-shell/spec.md [NFR-1]
//! @see docs/specs/200-desktop-shell/design.md [DES-PANES]

use std::path::Path;

use gpui::{AppContext as _, TestAppContext, VisualTestContext};
use oxidevault_core::{Command, Credentials, EntryEdit, VaultService};

use crate::entry_detail::EntryDetailView;
use crate::entry_editor::EntryEditor;
use crate::session::Session;
use crate::shell::Shell;
use crate::{actions, prefs, theme};

use super::Prompt;

fn draw(cx: &mut VisualTestContext) {
    cx.run_until_parked();
    cx.update(|window, cx| window.draw(cx).clear(cx));
}

// @see docs/specs/200-desktop-shell/spec.md [NFR-1]
// @see docs/specs/200-desktop-shell/design.md [DES-PANES]
#[gpui::test]
fn every_icon_only_control_has_an_accessible_name(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().expect("scratch space");
    prefs::set_file_override(dir.path().join("prefs.conf"));
    let path = dir.path().join("scratch.kdbx");
    std::fs::copy(
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/kdbx/totp-sample.kdbx"),
        &path,
    )
    .expect("copy fixture");
    let service =
        VaultService::unlock(&path, Credentials::password("ov-fixture-password".to_owned().into())).expect("fixture");
    cx.update(|cx| {
        gpui_component::init(cx);
        actions::init(cx);
    });
    let session = cx.new(|cx| Session::new(service, cx));
    let id = session.update(cx, |s, cx| {
        let id = s.results.iter().find(|entry| entry.has_totp).expect("TOTP entry").id;
        s.select(Some(id), cx);
        let mut edit = EntryEdit::from(s.detail.as_ref().expect("selected"));
        edit.url = "https://example.test".into();
        edit.notes = "synthetic".into();
        edit.tags = vec!["first".into(), "second".into()];
        s.execute(Command::UpdateEntry { id, edit }, cx).expect("update");
        id
    });
    theme::ICON_CONTROLS.with_borrow_mut(std::collections::BTreeSet::clear);
    let mut shell = None;
    let window = cx.add_window(|window, cx| {
        let view = cx.new(|cx| Shell::new(session.clone(), window, cx));
        shell = Some(view.clone());
        gpui_component::Root::new(view, window, cx)
    });
    let cx = VisualTestContext::from_window(window.into(), cx).into_mut();
    let shell = shell.expect("shell");
    draw(cx);
    let detail = shell.read_with(cx, |shell, _| shell.detail());
    detail.update(cx, EntryDetailView::begin_edit);
    draw(cx);
    let editor = detail.read_with(cx, |detail, _| detail.editor().expect("editing"));
    cx.update(|window, cx| {
        editor.update(cx, |editor, cx| {
            editor.add_custom_field("sample", "synthetic", true, window, cx);
            editor.add_custom_field("other", "synthetic", false, window, cx);
            editor.add_attachment_bytes("sample.bin".into(), vec![1], cx);
            editor.add_attachment_bytes("other.bin".into(), vec![2], cx);
        });
    });
    draw(cx);
    editor.update(cx, EntryEditor::done).expect("apply in memory");
    draw(cx);
    session.update(cx, |s, cx| s.set_prompt(Some(Prompt::History(id)), cx));
    draw(cx);
    let dialogs = shell.read_with(cx, |shell, _| shell.dialogs());
    dialogs.update(cx, |dialogs, cx| {
        let index = dialogs
            .history
            .as_ref()
            .expect("history")
            .items
            .first()
            .expect("version")
            .index;
        dialogs.view_version(id, index, cx);
    });
    draw(cx);
    session.update(cx, |s, cx| s.set_prompt(Some(Prompt::ChangeKey), cx));
    draw(cx);
    let expected = [
        "attachment-remove",
        "copy-field",
        "copy-notes",
        "copy-pass",
        "copy-totp",
        "copy-url",
        "copy-user",
        "field-protected",
        "field-remove",
        "history-reveal",
        "key-reveal",
        "open-url",
        "reveal",
        "reveal-field",
        "reveal-pass",
        "save-attachment",
        "tag-remove",
    ];
    theme::ICON_CONTROLS.with_borrow(|controls| {
        assert_eq!(controls.iter().map(String::as_str).collect::<Vec<_>>(), expected);
    });
}
