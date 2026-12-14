//! Headless tests for the resizable panes and the header, the standalone generator, and the entry
//! detail's copy actions and badges. Only synthetic vaults and marker values.
//!
//! @see docs/specs/900-sprint/10-agent-ready-local-access/10-agent-ready-local-access.md [FR-15] [FR-16] [FR-18] [NFR-6] [DES-DESKTOP]

use std::path::{Path, PathBuf};
use std::time::Duration;

use gpui::{AppContext as _, Entity, Modifiers, MouseButton, TestAppContext, VisualTestContext, point, px};
use oxidevault_app::app::OxideVault;
use oxidevault_app::entry_detail::{Badge, EXPIRING_SOON_DAYS, expiry_badge};
use oxidevault_app::prefs::{self, Appearance, Prefs};
use oxidevault_app::session::Session;
use oxidevault_app::shell::Shell;
use oxidevault_app::{actions, generator};
use oxidevault_core::{Command, CustomField, EntryEdit, EntryId, Outcome, SecretString};

const FIXTURE_PASSWORD: &str = "ov-fixture-password";
const PASSWORD_MARKER: &str = "PW-MARKER-5c1d77";
const NOTES_MARKER: &str = "NOTES-MARKER-5c1d77";
const FIELD_MARKER: &str = "FIELD-MARKER-5c1d77";
const TITLE_MARKER: &str = "Title-Marker-5c1d77";
const STRONG: &str = "jFg!qM32N*e!4GwAXy@uZnd7";
const WEAK: &str = "password123";
const DAY: i64 = 86_400;

/// Preferences are process-global in tests (one override file), so tests here run one at a time.
static SERIAL: std::sync::Mutex<()> = std::sync::Mutex::new(());

struct Desk {
    _dir: tempfile::TempDir,
    _guard: std::sync::MutexGuard<'static, ()>,
    path: PathBuf,
    prefs: PathBuf,
}

fn scratch(fixture: &str, stored: &str) -> Desk {
    let guard = SERIAL.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("vault.kdbx");
    std::fs::copy(
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../fixtures/kdbx")
            .join(fixture),
        &path,
    )
    .expect("copy fixture");
    let prefs = dir.path().join("prefs.conf");
    std::fs::write(&prefs, stored).expect("preferences");
    prefs::set_file_override(prefs.clone());
    Desk {
        _dir: dir,
        _guard: guard,
        path,
        prefs,
    }
}

fn open_app(path: PathBuf, cx: &mut TestAppContext) -> (Entity<OxideVault>, &mut VisualTestContext) {
    cx.update(|cx| {
        gpui_component::init(cx);
        actions::init(cx);
    });
    let mut app = None;
    let window = cx.add_window(|window, cx| {
        let view = cx.new(|cx| OxideVault::new(Some(path), window, cx));
        app = Some(view.clone());
        gpui_component::Root::new(view, window, cx)
    });
    let cx = VisualTestContext::from_window(window.into(), cx).into_mut();
    cx.run_until_parked();
    (app.expect("root view"), cx)
}

fn unlock(app: &Entity<OxideVault>, cx: &mut VisualTestContext) -> (Entity<Session>, Entity<Shell>) {
    cx.simulate_input(FIXTURE_PASSWORD);
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    let session = app.read_with(cx, |a, _| a.session()).expect("unlocked");
    let shell = app.read_with(cx, |a, _| a.shell()).expect("shell");
    (session, shell)
}

fn draw(cx: &mut VisualTestContext) {
    cx.run_until_parked();
    cx.update(|window, cx| window.draw(cx).clear(cx));
}

fn bounds(cx: &mut VisualTestContext, selector: &'static str) -> Option<gpui::Bounds<gpui::Pixels>> {
    draw(cx);
    cx.debug_bounds(selector)
}

fn click(cx: &mut VisualTestContext, selector: &'static str) {
    let at = bounds(cx, selector)
        .unwrap_or_else(|| panic!("missing {selector}"))
        .center();
    cx.simulate_click(at, Modifiers::none());
    cx.run_until_parked();
}

fn clipboard(cx: &mut VisualTestContext) -> String {
    cx.update(|_, cx| {
        cx.read_from_clipboard()
            .and_then(|item| item.text())
            .unwrap_or_default()
    })
}

fn now() -> i64 {
    i64::try_from(
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .expect("clock")
            .as_secs(),
    )
    .expect("fits")
}

/// Edit the first entry through the session, then leave nothing selected.
fn edit_first(session: &Entity<Session>, cx: &mut VisualTestContext, change: impl FnOnce(&mut EntryEdit)) -> EntryId {
    let id = session.read_with(cx, |s, _| s.results[0].id);
    session.update(cx, |s, cx| {
        s.select(Some(id), cx);
        let mut edit = EntryEdit::from(s.detail.as_ref().expect("detail"));
        change(&mut edit);
        s.execute(Command::UpdateEntry { id, edit }, cx).expect("update");
    });
    cx.run_until_parked();
    id
}

fn pane_widths(shell: &Entity<Shell>, cx: &mut VisualTestContext) -> (f32, f32) {
    draw(cx);
    let state = shell.read_with(cx, |s, _| s.pane_state());
    state.read_with(cx, |state, _| {
        let sizes = state.sizes();
        (f32::from(sizes[0]), f32::from(sizes[1]))
    })
}

// ---- panes and header [FR-15] ----

#[gpui::test]
async fn pane_widths_start_from_the_stored_numbers(cx: &mut TestAppContext) {
    let desk = scratch("interop-sample.kdbx", "sidebar_width=260\nlist_width=400\n");
    let (app, cx) = open_app(desk.path.clone(), cx);
    let (_, shell) = unlock(&app, cx);
    let (sidebar, list) = pane_widths(&shell, cx);
    assert_eq!((sidebar.round(), list.round()), (260., 400.));
}

#[gpui::test]
async fn a_dragged_divider_is_written_when_the_drag_ends_and_survives_a_restart(cx: &mut TestAppContext) {
    let desk = scratch("interop-sample.kdbx", "");
    let (app, cx) = open_app(desk.path.clone(), cx);
    let (session, shell) = unlock(&app, cx);
    let before = pane_widths(&shell, cx);
    assert_eq!((before.0.round(), before.1.round()), (220., 320.), "the defaults");

    let list = bounds(cx, "pane-list").expect("list pane");
    let stored_before_drag = std::fs::read_to_string(&desk.prefs).expect("file");
    let handle = point(list.left() - px(2.), px(300.));
    cx.simulate_mouse_down(handle, MouseButton::Left, Modifiers::none());
    for x in [30., 60., 90.] {
        cx.simulate_mouse_move(
            point(list.left() + px(x), px(300.)),
            Some(MouseButton::Left),
            Modifiers::none(),
        );
    }
    // Frames were drawn while the divider moved, and the file has not been touched.
    assert_eq!(
        std::fs::read_to_string(&desk.prefs).expect("file"),
        stored_before_drag,
        "the file is untouched while the divider moves"
    );
    cx.simulate_mouse_up(
        point(list.left() + px(90.), px(300.)),
        MouseButton::Left,
        Modifiers::none(),
    );
    cx.run_until_parked();
    let after = pane_widths(&shell, cx);
    assert!(after.0 > before.0 + 50., "the sidebar grew: {after:?}");
    let stored = Prefs::load();
    assert_eq!(stored.sidebar_width, after.0.round() as u32);
    assert_eq!(stored.list_width, after.1.round() as u32);

    // A restart: lock, then unlock into a new shell that reads the file.
    session.update(cx, Session::lock);
    cx.run_until_parked();
    let (_, shell) = unlock(&app, cx);
    let again = pane_widths(&shell, cx);
    assert_eq!((again.0.round(), again.1.round()), (after.0.round(), after.1.round()));
}

#[gpui::test]
async fn a_programmatic_resize_is_stored_once_and_other_keys_are_kept(cx: &mut TestAppContext) {
    let desk = scratch("interop-sample.kdbx", "auto_save=true\nidle_minutes=10\n");
    let (app, cx) = open_app(desk.path.clone(), cx);
    let (_, shell) = unlock(&app, cx);
    draw(cx);
    let state = shell.read_with(cx, |s, _| s.pane_state());
    cx.update(|window, cx| state.update(cx, |state, cx| state.resize_panel(1, px(430.), window, cx)));
    cx.run_until_parked();
    let stored = Prefs::load();
    assert!(stored.auto_save && stored.idle_minutes == 10, "other settings survive");
    assert_eq!(stored.list_width, 430);
}

#[test]
fn a_stored_value_out_of_range_or_malformed_falls_back_to_the_default() {
    let _guard = SERIAL.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    let dir = tempfile::tempdir().expect("tempdir");
    let file = dir.path().join("prefs.conf");
    prefs::set_file_override(file.clone());
    let defaults = Prefs::default();
    for (text, what) in [
        ("sidebar_width=99999\n", "above the range"),
        ("sidebar_width=3\n", "below the range"),
        ("sidebar_width=-220\n", "negative"),
        ("sidebar_width=abc\n", "not a number"),
        ("sidebar_width=\n", "empty"),
        ("sidebar_width=220.5\n", "fractional"),
        ("sidebar_width=18446744073709551616\n", "past u64"),
        ("list_width=100\n", "list below the range"),
        ("list_width=561\n", "list one above the range"),
        ("tags_collapsed=yes\n", "not 0 or 1"),
        ("tags_collapsed=2\n", "out of range flag"),
        ("sidebar_width\nlist_width\ntags_collapsed\n", "no equals sign"),
    ] {
        std::fs::write(&file, text).expect("write");
        let loaded = Prefs::load();
        assert_eq!(loaded, defaults, "{what}: {text:?}");
    }
    // The ends of the ranges are accepted.
    std::fs::write(&file, "sidebar_width=160\nlist_width=560\ntags_collapsed=1\n").expect("write");
    let loaded = Prefs::load();
    assert_eq!(
        (loaded.sidebar_width, loaded.list_width, loaded.tags_collapsed),
        (160, 560, true)
    );
    // Bytes that are not text leave everything at the defaults too.
    std::fs::write(&file, [0xff, 0xfe, 0x00, 0x80]).expect("write");
    assert_eq!(Prefs::load(), defaults);
    // A good line after a bad one still counts.
    std::fs::write(&file, "sidebar_width=bogus\nlist_width=300\n").expect("write");
    assert_eq!(Prefs::load().list_width, 300);
}

#[test]
fn storing_a_width_outside_the_range_writes_a_usable_number() {
    let _guard = SERIAL.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    let dir = tempfile::tempdir().expect("tempdir");
    prefs::set_file_override(dir.path().join("prefs.conf"));
    Prefs::store_pane_widths(f32::NAN, 100_000.);
    let stored = Prefs::load();
    assert_eq!((stored.sidebar_width, stored.list_width), (160, 560));
}

#[gpui::test]
async fn the_app_starts_with_every_layout_value_damaged(cx: &mut TestAppContext) {
    let desk = scratch(
        "interop-sample.kdbx",
        "sidebar_width=999999\nlist_width=oops\ntags_collapsed=\n\u{0}\u{1}\n",
    );
    let (app, cx) = open_app(desk.path.clone(), cx);
    let (_, shell) = unlock(&app, cx);
    let (sidebar, list) = pane_widths(&shell, cx);
    assert_eq!((sidebar.round(), list.round()), (220., 320.));
}

#[gpui::test]
async fn the_tags_section_folds_and_stays_folded_after_a_restart(cx: &mut TestAppContext) {
    let desk = scratch("interop-sample.kdbx", "");
    let (app, cx) = open_app(desk.path.clone(), cx);
    let (session, shell) = unlock(&app, cx);
    edit_first(&session, cx, |edit| edit.tags = vec!["blue-tag".into()]);
    let sidebar = shell.read_with(cx, |s, _| s.sidebar());
    assert!(!sidebar.read_with(cx, |s, _| s.tags_collapsed()));
    assert!(bounds(cx, "tags-heading").is_some(), "the section shows with a tag");
    click(cx, "tags-heading");
    assert!(sidebar.read_with(cx, |s, _| s.tags_collapsed()));
    assert!(Prefs::load().tags_collapsed);
    assert!(
        std::fs::read_to_string(&desk.prefs)
            .expect("file")
            .contains("tags_collapsed=1")
    );

    // Save the tag so that the vault has it after the restart, then lock and unlock again.
    session.update(cx, Session::save);
    cx.run_until_parked();
    session.update(cx, Session::lock);
    cx.run_until_parked();
    let (_, shell) = unlock(&app, cx);
    let sidebar = shell.read_with(cx, |s, _| s.sidebar());
    assert!(sidebar.read_with(cx, |s, _| s.tags_collapsed()), "still folded");
    click(cx, "tags-heading");
    assert!(!Prefs::load().tags_collapsed, "unfolding is stored too");
}

#[gpui::test]
async fn the_preferences_file_holds_layout_numbers_and_no_entry_text(cx: &mut TestAppContext) {
    let desk = scratch("interop-sample.kdbx", "");
    let (app, cx) = open_app(desk.path.clone(), cx);
    let (session, shell) = unlock(&app, cx);
    edit_first(&session, cx, |edit| {
        edit.title = TITLE_MARKER.into();
        edit.password = SecretString::new(PASSWORD_MARKER.to_string());
        edit.notes = NOTES_MARKER.into();
        edit.tags = vec!["blue-tag".into()];
        edit.custom_fields.push(CustomField {
            name: "api".into(),
            value: SecretString::new(FIELD_MARKER.to_string()),
            protected: true,
        });
    });
    draw(cx);
    click(cx, "tags-heading");
    let state = shell.read_with(cx, |s, _| s.pane_state());
    cx.update(|window, cx| state.update(cx, |state, cx| state.resize_panel(0, px(250.), window, cx)));
    cx.run_until_parked();
    let text = std::fs::read_to_string(&desk.prefs).expect("file");
    for marker in [TITLE_MARKER, PASSWORD_MARKER, NOTES_MARKER, FIELD_MARKER, "blue-tag"] {
        assert!(!text.contains(marker), "{marker} is in the preferences file");
    }
    let layout: Vec<&str> = text
        .lines()
        .filter(|line| {
            ["sidebar_width=", "list_width=", "tags_collapsed="]
                .iter()
                .any(|key| line.starts_with(key))
        })
        .collect();
    assert_eq!(layout.len(), 3, "{text}");
    for line in layout {
        let value = line.split_once('=').expect("pair").1;
        assert!(value.parse::<u32>().is_ok(), "{line} is a number");
    }
}

#[gpui::test]
async fn the_header_groups_the_setting_apart_from_save_and_lock(cx: &mut TestAppContext) {
    let desk = scratch("interop-sample.kdbx", "");
    let (app, cx) = open_app(desk.path.clone(), cx);
    let _ = unlock(&app, cx);
    let settings = bounds(cx, "header-settings").expect("setting group");
    let actions_group = bounds(cx, "header-actions").expect("action group");
    assert!(
        settings.right() <= actions_group.left(),
        "Preferences sits before Save and Lock"
    );
    click(cx, "header-settings");
    for control in [
        "appearance-dark",
        "idle-1",
        "clipboard-10",
        "preferences-auto-save",
        "preferences-backup",
    ] {
        assert!(bounds(cx, control).is_some(), "{control} is on the same screen");
    }
    click(cx, "preferences-auto-save");
    assert!(Prefs::load().auto_save, "the switch uses the existing preference");
    click(cx, "appearance-dark");
    assert_eq!(Prefs::load().appearance, Appearance::Dark);
    cx.update(|_, cx| assert!(gpui_component::Theme::global(cx).is_dark()));
    click(cx, "appearance-light");
    assert_eq!(Prefs::load().appearance, Appearance::Light);
    cx.update(|_, cx| assert!(!gpui_component::Theme::global(cx).is_dark()));
    cx.update(|window, cx| {
        gpui_component::Theme::change(gpui_component::ThemeMode::Dark, None, cx);
        oxidevault_app::theme::init(window, cx);
        assert!(!gpui_component::Theme::global(cx).is_dark());
    });
}

// ---- generator [FR-16] ----

fn open_generator_from_palette(shell: &Entity<Shell>, cx: &mut VisualTestContext) {
    cx.simulate_keystrokes(if cfg!(target_os = "macos") { "cmd-k" } else { "ctrl-k" });
    cx.run_until_parked();
    let palette = shell.read_with(cx, |s, _| s.palette());
    assert!(palette.read_with(cx, |p, _| p.is_open()));
    cx.update(|window, cx| palette.update(cx, |p, cx| p.set_query("generator", window, cx)));
    cx.run_until_parked();
    assert!(
        palette
            .read_with(cx, |p, _| p.shown_labels())
            .contains(&"Password Generator…".to_string())
    );
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
}

#[gpui::test]
async fn the_generator_opens_from_the_palette_and_the_menu_with_no_entry_open(cx: &mut TestAppContext) {
    let desk = scratch("interop-sample.kdbx", "");
    let (app, cx) = open_app(desk.path.clone(), cx);
    let (session, shell) = unlock(&app, cx);
    assert!(session.read_with(cx, |s, _| s.selected.is_none()), "no entry is open");
    let generator = shell.read_with(cx, |s, _| s.generator());

    open_generator_from_palette(&shell, cx);
    assert!(generator.read_with(cx, |g, _| g.is_open() && g.value().is_some()));
    assert!(session.read_with(cx, |s, _| s.selected.is_none()), "still no entry");
    assert!(bounds(cx, "generator-value").is_some() && bounds(cx, "generator-strength").is_some());
    click(cx, "generator-close");
    assert!(!generator.read_with(cx, |g, _| g.is_open()));

    // The menu: the same table row, with its label in the File menu.
    let in_menu = actions::menus().into_iter().any(|menu| {
        menu.items.iter().any(|item| {
            matches!(item, gpui::MenuItem::Action { name, action, .. }
                if name.as_ref() == "Password Generator…" && action.name() == "oxidevault::OpenGenerator")
        })
    });
    assert!(in_menu, "the File menu offers the generator");
    cx.update(|window, cx| window.dispatch_action(Box::new(actions::OpenGenerator), cx));
    cx.run_until_parked();
    assert!(generator.read_with(cx, |g, _| g.is_open()), "the menu action opens it");
}

#[gpui::test]
async fn the_strength_estimate_follows_the_length_and_the_character_sets(cx: &mut TestAppContext) {
    let desk = scratch("interop-sample.kdbx", "");
    let (app, cx) = open_app(desk.path.clone(), cx);
    let (_, shell) = unlock(&app, cx);
    let generator = shell.read_with(cx, |s, _| s.generator());
    open_generator_from_palette(&shell, cx);

    let line = |cx: &mut VisualTestContext| generator.read_with(cx, |g, _| g.strength_line()).expect("estimate");
    let bits_of = |line: &str| -> u32 {
        line.split("about ")
            .nth(1)
            .and_then(|rest| rest.split(' ').next())
            .and_then(|n| n.parse().ok())
            .expect("bits")
    };

    cx.update(|window, cx| generator.update(cx, |g, cx| g.set_length(8, window, cx)));
    cx.run_until_parked();
    let short = line(cx);
    assert_eq!(
        generator.read_with(cx, |g, _| g.options().length),
        8,
        "the slider moved the length"
    );
    assert_eq!(
        generator
            .read_with(cx, |g, _| g.value())
            .expect("value")
            .chars()
            .count(),
        8
    );
    cx.update(|window, cx| generator.update(cx, |g, cx| g.set_length(64, window, cx)));
    cx.run_until_parked();
    let long = line(cx);
    assert_eq!(
        generator
            .read_with(cx, |g, _| g.value())
            .expect("value")
            .chars()
            .count(),
        64
    );
    assert!(bits_of(&long) > bits_of(&short), "{short} < {long}");
    assert!(
        short.starts_with("Weak") || short.starts_with("Fair") || short.starts_with("Strong"),
        "{short}"
    );
    assert!(long.starts_with("Excellent"), "{long}");
    assert!(long.contains("64 characters"));

    // Fewer character sets, fewer bits, by the same formula the entry editor uses.
    generator.update(cx, |g, cx| {
        g.set_options(
            |o| {
                o.upper = false;
                o.digits = false;
                o.symbols = false;
            },
            cx,
        );
    });
    let lower_only = line(cx);
    assert!(bits_of(&lower_only) < bits_of(&long), "{lower_only}");
    let expected = generator::GeneratorOptions {
        length: 64,
        upper: false,
        digits: false,
        symbols: false,
        ..generator::GeneratorOptions::default()
    }
    .entropy_bits()
    .expect("bits");
    assert_eq!(bits_of(&lower_only), expected.round() as u32);
    // Dropping the look-alikes shrinks the pool a little.
    generator.update(cx, |g, cx| g.set_options(|o| o.exclude_lookalikes = true, cx));
    let value = generator.read_with(cx, |g, _| g.value()).expect("value");
    assert!(
        value.chars().all(|c| !generator::LOOKALIKES.contains(c)),
        "no look-alikes"
    );

    // No set at all: no estimate and no value, and a hint instead.
    generator.update(cx, |g, cx| g.set_options(|o| o.lower = false, cx));
    assert!(generator.read_with(cx, |g, _| g.strength_line().is_none() && g.value().is_none()));
}

#[gpui::test]
async fn the_copy_uses_the_clipboard_timer_and_close_drops_the_value(cx: &mut TestAppContext) {
    let desk = scratch("interop-sample.kdbx", "clipboard_seconds=10\n");
    let (app, cx) = open_app(desk.path.clone(), cx);
    let (_, shell) = unlock(&app, cx);
    let generator = shell.read_with(cx, |s, _| s.generator());
    open_generator_from_palette(&shell, cx);
    let value = generator.read_with(cx, |g, _| g.value()).expect("value");

    click(cx, "generator-copy");
    assert_eq!(clipboard(cx), value, "the generated value is on the clipboard");
    assert!(bounds(cx, "copy-clear-now").is_some(), "copy offers Clear now");
    assert!(bounds(cx, "copy-countdown-10").is_some(), "copy shows a countdown");
    let announcement = app.read_with(cx, |a, _| a.last_announcement().expect("copy notice").to_owned());
    assert!(!announcement.contains(&value));
    cx.background_executor.advance_clock(Duration::from_secs(1));
    assert!(bounds(cx, "copy-countdown-9").is_some());

    // Close with Escape: the panel forgets the value; the clipboard still has it until the timer.
    cx.simulate_keystrokes("escape");
    cx.run_until_parked();
    assert!(!generator.read_with(cx, |g, _| g.is_open()));
    assert_eq!(generator.read_with(cx, |g, _| g.value()), None, "gone after close");
    assert_eq!(clipboard(cx), value);
    cx.background_executor.advance_clock(Duration::from_secs(11));
    cx.run_until_parked();
    assert_eq!(clipboard(cx), "", "the timer cleared the copy");

    // Opening again starts from defaults with a new value; nothing was kept.
    open_generator_from_palette(&shell, cx);
    assert_eq!(generator.read_with(cx, |g, _| g.options().length), 20);
    assert_ne!(generator.read_with(cx, |g, _| g.value()), Some(value));
}

#[gpui::test]
async fn clear_now_and_an_older_timer_leave_a_newer_copy_alone(cx: &mut TestAppContext) {
    let desk = scratch("interop-sample.kdbx", "clipboard_seconds=10\n");
    let (app, cx) = open_app(desk.path.clone(), cx);
    let (session, _) = unlock(&app, cx);
    session.update(cx, |session, cx| {
        session.copy_secret("first marker".into(), "First field", cx);
    });
    cx.background_executor.advance_clock(Duration::from_secs(2));
    draw(cx);
    session.update(cx, |session, cx| {
        session.copy_secret("second marker".into(), "Second field", cx);
    });
    cx.background_executor.advance_clock(Duration::from_secs(8));
    assert!(bounds(cx, "copy-countdown-2").is_some());
    assert_eq!(clipboard(cx), "second marker");
    let message = app.read_with(cx, |app, _| app.last_announcement().expect("copy notice").to_owned());
    assert_eq!(message, "Second field copied.");
    click(cx, "copy-clear-now");
    assert!(clipboard(cx).is_empty());
    assert!(bounds(cx, "copy-clear-now").is_none());

    session.update(cx, |session, cx| {
        session.copy_secret("app marker".into(), "Third field", cx);
    });
    cx.update(|_, cx| cx.write_to_clipboard(gpui::ClipboardItem::new_string("external marker".into())));
    cx.background_executor.advance_clock(Duration::from_millis(250));
    click(cx, "copy-clear-now");
    assert_eq!(clipboard(cx), "external marker");
    assert!(bounds(cx, "copy-clear-now").is_none());
}

#[gpui::test]
async fn lock_closes_the_generator_and_drops_its_value_and_the_copy(cx: &mut TestAppContext) {
    let desk = scratch("interop-sample.kdbx", "");
    let (app, cx) = open_app(desk.path.clone(), cx);
    let (_, shell) = unlock(&app, cx);
    let generator = shell.read_with(cx, |s, _| s.generator());
    open_generator_from_palette(&shell, cx);
    click(cx, "generator-copy");
    assert!(!clipboard(cx).is_empty());
    cx.update(|window, cx| window.dispatch_action(Box::new(actions::Lock), cx));
    cx.run_until_parked();
    assert!(!generator.read_with(cx, |g, _| g.is_open()), "closed");
    assert_eq!(generator.read_with(cx, |g, _| g.value()), None, "value dropped");
    assert_eq!(clipboard(cx), "", "the lock cleared the copy");
    assert!(app.read_with(cx, |a, _| a.session().is_none()), "locked");
    assert!(bounds(cx, "copy-clear-now").is_none());
}

#[gpui::test]
async fn a_prompt_or_a_covered_vault_does_not_open_the_generator(cx: &mut TestAppContext) {
    let desk = scratch("interop-sample.kdbx", "");
    let (app, cx) = open_app(desk.path.clone(), cx);
    let (session, shell) = unlock(&app, cx);
    let generator = shell.read_with(cx, |s, _| s.generator());
    session.update(cx, |s, cx| {
        s.set_prompt(Some(oxidevault_app::dialogs::Prompt::VaultHealth), cx);
    });
    cx.run_until_parked();
    cx.update(|window, cx| window.dispatch_action(Box::new(actions::OpenGenerator), cx));
    cx.run_until_parked();
    assert!(!generator.read_with(cx, |g, _| g.is_open()));
}

/// The idle clock these tests move can be replaced in debug builds only, as in `cover_ui`.
#[cfg(debug_assertions)]
#[gpui::test]
async fn the_cover_of_an_idle_vault_drops_an_open_generator_and_its_value(cx: &mut TestAppContext) {
    let desk = scratch("interop-sample.kdbx", "");
    let (app, cx) = open_app(desk.path.clone(), cx);
    let (session, shell) = unlock(&app, cx);
    // Unsaved changes are what make an idle vault covered instead of locked.
    edit_first(&session, cx, |edit| edit.title = TITLE_MARKER.into());
    session.update(cx, |s, cx| s.select(None, cx));
    let generator = shell.read_with(cx, |s, _| s.generator());
    open_generator_from_palette(&shell, cx);
    click(cx, "generator-copy");
    let value = generator.read_with(cx, |g, _| g.value()).expect("value");
    assert_eq!(clipboard(cx), value);

    cx.background_executor.advance_clock(Duration::from_secs(300));
    cx.run_until_parked();
    assert!(app.read_with(cx, |a, _| a.cover_view().is_some()), "the cover is up");
    assert!(bounds(cx, "copy-clear-now").is_none());
    assert!(!generator.read_with(cx, |g, _| g.is_open()), "closed under the cover");
    assert_eq!(
        generator.read_with(cx, |g, _| g.value()),
        None,
        "value dropped under the cover"
    );
    assert!(bounds(cx, "generator-value").is_none(), "nothing of it is drawn");

    // The right master key brings the vault back, not the generator.
    cx.simulate_input(FIXTURE_PASSWORD);
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    assert!(app.read_with(cx, |a, _| a.cover_view().is_none()));
    assert!(!generator.read_with(cx, |g, _| g.is_open()));
    assert_eq!(generator.read_with(cx, |g, _| g.value()), None);
}

// ---- entry detail [FR-18] ----

#[test]
fn the_expiry_rule_is_expired_at_or_before_now_and_soon_within_fourteen_days() {
    let t = 1_800_000_000;
    assert_eq!(expiry_badge(None, t), None);
    assert_eq!(expiry_badge(Some(t - DAY), t), Some(Badge::Expired));
    assert_eq!(
        expiry_badge(Some(t), t),
        Some(Badge::Expired),
        "the report's rule: at or before"
    );
    assert_eq!(expiry_badge(Some(t + 1), t), Some(Badge::ExpiresSoon));
    assert_eq!(
        expiry_badge(Some(t + EXPIRING_SOON_DAYS * DAY), t),
        Some(Badge::ExpiresSoon)
    );
    assert_eq!(expiry_badge(Some(t + EXPIRING_SOON_DAYS * DAY + 1), t), None);
    for badge in [Badge::Expired, Badge::ExpiresSoon, Badge::WeakPassword] {
        assert!(!badge.label().is_empty() && badge.label().len() < 20);
    }
}

fn badges_of(
    first: &EntryId,
    session: &Entity<Session>,
    shell: &Entity<Shell>,
    cx: &mut VisualTestContext,
) -> Vec<Badge> {
    session.update(cx, |s, cx| s.select(Some(*first), cx));
    draw(cx);
    let detail = shell.read_with(cx, |s, _| s.detail());
    detail.read_with(cx, |d, _| d.badges())
}

#[gpui::test]
async fn badges_show_expired_expiring_and_weak_and_are_absent_otherwise(cx: &mut TestAppContext) {
    let desk = scratch("interop-sample.kdbx", "");
    let (app, cx) = open_app(desk.path.clone(), cx);
    let (session, shell) = unlock(&app, cx);

    let id = edit_first(&session, cx, |edit| {
        edit.password = SecretString::new(STRONG.to_string());
        edit.expires = None;
    });
    assert_eq!(
        badges_of(&id, &session, &shell, cx),
        vec![],
        "a strong password with no expiry has none"
    );
    for name in ["badge-expired", "badge-expires-soon", "badge-weak-password"] {
        assert!(bounds(cx, name).is_none(), "{name} is not drawn");
    }

    edit_first(&session, cx, |edit| edit.expires = Some(now() - DAY));
    assert_eq!(badges_of(&id, &session, &shell, cx), vec![Badge::Expired]);
    assert!(bounds(cx, "badge-expired").is_some());

    edit_first(&session, cx, |edit| edit.expires = Some(now() + 5 * DAY));
    assert_eq!(badges_of(&id, &session, &shell, cx), vec![Badge::ExpiresSoon]);
    assert!(bounds(cx, "badge-expires-soon").is_some() && bounds(cx, "badge-expired").is_none());

    edit_first(&session, cx, |edit| edit.expires = Some(now() + 60 * DAY));
    assert_eq!(badges_of(&id, &session, &shell, cx), vec![], "far off is not soon");

    edit_first(&session, cx, |edit| {
        edit.expires = None;
        edit.password = SecretString::new(WEAK.to_string());
    });
    assert_eq!(badges_of(&id, &session, &shell, cx), vec![Badge::WeakPassword]);
    assert!(bounds(cx, "badge-weak-password").is_some());

    // Both at once, and the same rule as Vault Health: an excluded entry shows neither.
    edit_first(&session, cx, |edit| edit.expires = Some(now() - DAY));
    assert_eq!(
        badges_of(&id, &session, &shell, cx),
        vec![Badge::Expired, Badge::WeakPassword]
    );
    edit_first(&session, cx, |edit| edit.exclude_from_health = true);
    assert_eq!(badges_of(&id, &session, &shell, cx), vec![]);

    // A password past the estimator's limit is not rated, as in the report.
    edit_first(&session, cx, |edit| {
        edit.exclude_from_health = false;
        edit.expires = None;
        edit.password = SecretString::new("a".repeat(101));
    });
    assert_eq!(badges_of(&id, &session, &shell, cx), vec![]);
}

#[gpui::test]
async fn a_click_on_the_one_time_code_copies_it(cx: &mut TestAppContext) {
    let desk = scratch("totp-sample.kdbx", "");
    let (app, cx) = open_app(desk.path.clone(), cx);
    let (session, _shell) = unlock(&app, cx);
    let id = session
        .read_with(cx, |s, _| s.results.iter().find(|e| e.has_totp).map(|e| e.id))
        .expect("a TOTP entry");
    session.update(cx, |s, cx| s.select(Some(id), cx));
    draw(cx);
    assert!(bounds(cx, "totp-code").is_some(), "the code is shown");
    let code_at = |at: i64, cx: &mut VisualTestContext| {
        session.update(cx, |s, cx| {
            match s.execute(Command::Totp { id, at_unix: at as u64 }, cx) {
                Ok(Outcome::Totp(code)) => code.code,
                other => panic!("totp: {other:?}"),
            }
        })
    };
    click(cx, "totp-code");
    let copied = clipboard(cx);
    let t = now();
    assert!(
        copied == code_at(t, cx) || copied == code_at(t - 1, cx),
        "the clipboard holds the current code"
    );
    assert!(copied.chars().all(|c| c.is_ascii_digit()) && !copied.is_empty());
    let status = app.read_with(cx, |a, _| a.last_announcement().expect("TOTP notice").to_owned());
    assert!(
        status.contains("TOTP code copied") && !status.contains(&copied),
        "{status}"
    );
}

#[gpui::test]
async fn every_field_row_has_a_named_copy_action_and_the_tooltips_carry_the_shortcuts(cx: &mut TestAppContext) {
    let desk = scratch("totp-sample.kdbx", "");
    let (app, cx) = open_app(desk.path.clone(), cx);
    let (session, shell) = unlock(&app, cx);
    let id = session
        .read_with(cx, |s, _| s.results.iter().find(|e| e.has_totp).map(|e| e.id))
        .expect("a TOTP entry");
    session.update(cx, |s, cx| {
        s.select(Some(id), cx);
        let mut edit = EntryEdit::from(s.detail.as_ref().expect("detail"));
        edit.username = "quill.user".into();
        edit.url = "https://ledger.example".into();
        edit.notes = NOTES_MARKER.into();
        edit.custom_fields.push(CustomField {
            name: "api".into(),
            value: SecretString::new(FIELD_MARKER.to_string()),
            protected: true,
        });
        s.execute(Command::UpdateEntry { id, edit }, cx).expect("update");
    });
    draw(cx);
    let detail = shell.read_with(cx, |s, _| s.detail());
    let buttons = detail.read_with(cx, |d, _| d.button_labels());
    let names: Vec<&str> = buttons.iter().map(|(name, _)| name.as_str()).collect();
    for expected in [
        "Copy username",
        "Copy password",
        "Copy URL",
        "Copy one-time code",
        "Copy notes",
        "Copy api",
        "Show password",
        "Show api",
        "Open in browser",
    ] {
        assert!(names.contains(&expected), "{expected} is missing from {names:?}");
    }
    assert!(
        buttons
            .iter()
            .all(|(name, tip)| !name.trim().is_empty() && tip.starts_with(name.split(' ').next().unwrap_or("")))
    );
    let unique: std::collections::HashSet<&&str> = names.iter().collect();
    assert_eq!(unique.len(), names.len(), "each name is unique: {names:?}");
    // The shortcut text comes from the table, not from this file.
    let tip = |name: &str| {
        buttons
            .iter()
            .find(|(n, _)| n == name)
            .map(|(_, tip)| tip.clone())
            .expect(name)
    };
    assert_eq!(
        tip("Copy username"),
        actions::tooltip::<actions::CopyUsername>("Copy username").to_string()
    );
    assert_eq!(
        tip("Copy password"),
        actions::tooltip::<actions::CopyPassword>("Copy password").to_string()
    );
    assert_eq!(
        tip("Copy one-time code"),
        actions::tooltip::<actions::CopyTotp>("Copy one-time code").to_string()
    );
    assert!(tip("Copy password").contains('('), "a shortcut is shown");
    // No name or tooltip holds a field value.
    for (name, tip) in &buttons {
        for marker in [NOTES_MARKER, FIELD_MARKER, "quill.user"] {
            assert!(!name.contains(marker) && !tip.contains(marker), "{marker} in {name}");
        }
    }
}

#[gpui::test]
async fn the_new_surfaces_hold_no_field_value_outside_the_value_the_generator_made(cx: &mut TestAppContext) {
    let desk = scratch("interop-sample.kdbx", "");
    let (app, cx) = open_app(desk.path.clone(), cx);
    let (session, shell) = unlock(&app, cx);
    let id = edit_first(&session, cx, |edit| {
        edit.password = SecretString::new(WEAK.to_string());
        edit.expires = Some(now() - DAY);
        edit.notes = NOTES_MARKER.into();
    });
    let badges = badges_of(&id, &session, &shell, cx);
    let words: String = badges.iter().map(|b| b.label()).collect::<Vec<_>>().join(" ");
    assert!(!words.contains(WEAK) && !words.contains(NOTES_MARKER), "{words}");
}

/// The widest list and sidebar in the smallest window leave the narrowest detail pane. The
/// password field must still be wide enough to type into.
#[gpui::test]
async fn the_password_field_stays_usable_in_the_narrowest_pane(cx: &mut TestAppContext) {
    let desk = scratch("interop-sample.kdbx", "sidebar_width=400\nlist_width=560\n");
    let (app, cx) = open_app(desk.path.clone(), cx);
    unlock(&app, cx);
    cx.simulate_resize(gpui::size(px(960.), px(720.)));
    cx.dispatch_action(actions::NewEntry);
    draw(cx);
    let field = cx.debug_bounds("password-field").expect("the editor is open");
    assert!(field.size.width >= px(160.), "{field:?}");
    assert!(field.right() <= px(960.), "inside the window: {field:?}");
}

/// A smaller window takes the room from the side panes and keeps the detail in view. The chosen
/// widths are not forgotten and the file is not touched.
#[gpui::test]
async fn a_smaller_window_keeps_the_detail_in_view_and_a_larger_one_restores_the_panes(cx: &mut TestAppContext) {
    let desk = scratch("interop-sample.kdbx", "sidebar_width=400\nlist_width=560\n");
    let (app, cx) = open_app(desk.path.clone(), cx);
    let (_, shell) = unlock(&app, cx);
    cx.simulate_resize(gpui::size(px(1600.), px(800.)));
    assert_eq!(pane_widths(&shell, cx), (400., 560.));
    let stored = std::fs::read(&desk.prefs).ok();
    for (window, wanted) in [(1200., (400., 440.)), (960., (360., 240.)), (1600., (400., 560.))] {
        cx.simulate_resize(gpui::size(px(window), px(800.)));
        draw(cx);
        assert_eq!(pane_widths(&shell, cx), wanted, "in a window {window} wide");
    }
    assert_eq!(std::fs::read(&desk.prefs).ok(), stored, "nothing is written");
}
