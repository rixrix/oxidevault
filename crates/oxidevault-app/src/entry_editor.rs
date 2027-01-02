//! The entry editor: one scrolling form for New and Edit, shown in place of the detail pane.
//!
//! Everything is held in the form until "Done": that applies the data to the session in memory
//! as one `Command::Batch` (the entry update, TOTP, attachments and the group move), so a failing
//! step leaves the vault exactly as it was. "Cancel" drops the form. Errors from the core stay in
//! the editor so nothing is lost. A new entry, with its TOTP and attachments, is created by one
//! `Command::CreateEntryFull`, so a bad TOTP secret creates nothing.
//!
//! The raw TOTP and passkey attributes are not shown as custom fields (the TOTP row owns the
//! first; passkeys are only marked) but travel with every update untouched. Expiry is picked
//! from a calendar.
//!
//! @see docs/specs/120-entries/spec.md [FR-1]
//! @see docs/specs/120-entries/design.md [DES-OVR]

use gpui::prelude::FluentBuilder as _;
use gpui::{
    App, AppContext as _, Context, ElementId, Entity, EventEmitter, InteractiveElement as _, IntoElement, KeyDownEvent,
    ParentElement as _, PathPromptOptions, Render, StatefulInteractiveElement as _, Styled as _, Subscription, Window,
    div, px,
};
use gpui_component::button::{Button, ButtonVariants as _};
use gpui_component::checkbox::Checkbox;
use gpui_component::date_picker::{DatePicker, DatePickerState};
use gpui_component::input::{Input, InputEvent, InputState, Textarea, TextareaState};
use gpui_component::menu::{DropdownMenu as _, PopupMenuItem};
use gpui_component::switch::Switch;
use gpui_component::tag::Tag;
use gpui_component::{ActiveTheme as _, Selectable as _, Sizable as _, h_flex, v_flex};
use oxidevault_core::{
    AttachmentInfo, Command, CustomField, EntryDetail, EntryEdit, EntryId, GroupId, Outcome, SecretString,
};

use crate::dialogs::group_options;
use crate::entry_detail::format_size;
use crate::generator::{self, GeneratorOptions, PassphraseOptions, Strength};
use crate::icons::{Ph, icon};
use crate::session::Session;
use crate::theme::{divided, icon_button, icon_sm, icon_tile, strength_meter};

const LABEL_WIDTH: f32 = 96.;

/// What the generator makes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GeneratorMode {
    Password,
    Passphrase,
}

/// What the editor works on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Target {
    /// Not created yet; Done creates it in this group.
    New {
        group: GroupId,
    },
    Existing(EntryId),
}

pub enum EditorEvent {
    /// Done succeeded or Cancel was pressed; the pane should drop the editor.
    Closed,
}

#[derive(Clone, PartialEq, Eq)]
enum TotpAction {
    Set(SecretString),
    Remove,
}

struct CustomRow {
    name: Entity<InputState>,
    value: Entity<InputState>,
    protected: bool,
}

pub struct EntryEditor {
    scroll: gpui::ScrollHandle,
    session: Entity<Session>,
    target: Target,
    /// What the form was filled from; "has changes" compares against it.
    base: EntryEdit,
    title: Entity<InputState>,
    username: Entity<InputState>,
    password: Entity<InputState>,
    password_visible: bool,
    url: Entity<InputState>,
    notes: Entity<TextareaState>,
    has_totp: bool,
    totp_action: Option<TotpAction>,
    totp_open: bool,
    totp_input: Entity<InputState>,
    custom: Vec<CustomRow>,
    tags: Vec<String>,
    tag_input: Entity<InputState>,
    expiry_on: bool,
    expiry: Entity<DatePickerState>,
    exclude_from_health: bool,
    /// The entry's raw TOTP attributes: not editable here, sent back unchanged with every update.
    hidden_fields: Vec<CustomField>,
    /// Attachments stored on the entry (as of the last refresh).
    attachments: Vec<AttachmentInfo>,
    pending_adds: Vec<(String, Vec<u8>)>,
    pending_removes: Vec<String>,
    /// Group picked by the user; `None` keeps the current one.
    group: Option<GroupId>,
    group_path: Vec<String>,
    gen_options: GeneratorOptions,
    gen_mode: GeneratorMode,
    passphrase: PassphraseOptions,
    gen_open: bool,
    gen_length: Entity<InputState>,
    gen_words: Entity<InputState>,
    gen_separator: Entity<InputState>,
    error: Option<String>,
    _subscriptions: Vec<Subscription>,
}

impl EventEmitter<EditorEvent> for EntryEditor {}

// ---- dates ----

/// "2026-12-02" (UTC) from Unix seconds.
pub fn iso_date(ts: i64) -> String {
    let z = ts.div_euclid(86_400) + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    format!("{year:04}-{month:02}-{day:02}")
}

/// Unix seconds (UTC midnight) from "YYYY-MM-DD".
pub fn parse_iso_date(text: &str) -> Option<i64> {
    let mut parts = text.trim().split('-');
    let year: i64 = parts.next()?.parse().ok()?;
    let month: i64 = parts.next()?.parse().ok()?;
    let day: i64 = parts.next()?.parse().ok()?;
    if parts.next().is_some() || !(1..=12).contains(&month) || !(1..=31).contains(&day) || !(1..=9999).contains(&year) {
        return None;
    }
    let y = if month <= 2 { year - 1 } else { year };
    let era = y.div_euclid(400);
    let yoe = y.rem_euclid(400);
    let mp = (month + 9) % 12;
    let doy = (153 * mp + 2) / 5 + day - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let ts = (era * 146_097 + doe - 719_468) * 86_400;
    // Reject days that don't exist (31 Feb): the round trip must give the same date.
    (iso_date(ts) == format!("{year:04}-{month:02}-{day:02}")).then_some(ts)
}

/// True for the attributes that store an entry's TOTP secret and settings in any of the formats
/// the core reads (`otp`, `TOTP Seed`, `TOTP Settings`, `TimeOtp-*`). The TOTP row shows and
/// edits them; they never appear as custom fields.
pub fn is_totp_attribute(name: &str) -> bool {
    matches!(name, "otp" | "TOTP Seed" | "TOTP Settings") || name.starts_with("TimeOtp-")
}

// @see docs/specs/130-generation-and-totp/spec.md [NFR-1]
// @see docs/specs/130-generation-and-totp/design.md [DES-OTP]
/// True for the attributes that store a passkey (`KPEX_PASSKEY_*`, `KPXC_PASSKEY_USERNAME`).
/// They are never shown or edited, and travel with every update untouched.
pub fn is_passkey_attribute(name: &str) -> bool {
    name.starts_with("KPEX_PASSKEY_") || name == "KPXC_PASSKEY_USERNAME"
}

// @see docs/specs/130-generation-and-totp/spec.md [NFR-1]
// @see docs/specs/130-generation-and-totp/design.md [DES-OTP]
/// True for attributes the editor owns or hides: TOTP (edited in the TOTP row) and passkeys.
pub fn is_managed_attribute(name: &str) -> bool {
    is_totp_attribute(name) || is_passkey_attribute(name)
}

// @see docs/specs/120-entries/spec.md [FR-1]
// @see docs/specs/120-entries/design.md [DES-OVR]
fn visible_fields(edit: &EntryEdit) -> impl Iterator<Item = &CustomField> {
    edit.custom_fields.iter().filter(|f| !is_managed_attribute(&f.name))
}

/// The calendar date of a Unix timestamp, for the date picker.
fn civil_date(ts: i64) -> Option<jiff::civil::Date> {
    let text = iso_date(ts);
    let mut parts = text.split('-');
    let year = parts.next()?.parse().ok()?;
    let month = parts.next()?.parse().ok()?;
    let day = parts.next()?.parse().ok()?;
    jiff::civil::Date::new(year, month, day).ok()
}

fn now_unix() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| i64::try_from(d.as_secs()).unwrap_or(0))
        .unwrap_or(0)
}

fn edit_differs(a: &EntryEdit, b: &EntryEdit) -> bool {
    a.title != b.title
        || a.username != b.username
        || a.password != b.password
        || a.url != b.url
        || a.notes != b.notes
        || !visible_fields(a).eq(visible_fields(b))
        || a.tags != b.tags
        || a.expires != b.expires
        || a.exclude_from_health != b.exclude_from_health
}

impl EntryEditor {
    /// An editor for a new entry in `group`.
    pub fn new_entry(session: Entity<Session>, group: GroupId, window: &mut Window, cx: &mut Context<Self>) -> Self {
        Self::build(
            session,
            Target::New { group },
            EntryEdit::default(),
            Vec::new(),
            false,
            Vec::new(),
            window,
            cx,
        )
    }

    /// Put the cursor in the title.
    pub(crate) fn focus_title(&self, window: &mut Window, cx: &mut Context<Self>) {
        self.title.update(cx, |title, cx| title.focus(window, cx));
    }

    /// An editor for an existing entry, filled from `detail`.
    pub fn edit_entry(
        session: Entity<Session>,
        id: EntryId,
        detail: &EntryDetail,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        Self::build(
            session,
            Target::Existing(id),
            EntryEdit::from(detail),
            detail.attachments.clone(),
            detail.has_totp,
            detail.summary.group_path.clone(),
            window,
            cx,
        )
    }

    #[expect(
        clippy::too_many_arguments,
        reason = "The editor is built from one snapshot and the two GPUI contexts"
    )]
    fn build(
        session: Entity<Session>,
        target: Target,
        base: EntryEdit,
        attachments: Vec<AttachmentInfo>,
        has_totp: bool,
        group_path: Vec<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let field = |value: &str, window: &mut Window, cx: &mut Context<Self>| {
            let value = value.to_string();
            cx.new(|cx| InputState::new(window, cx).default_value(value))
        };
        let title = field(&base.title, window, cx);
        let username = field(&base.username, window, cx);
        let url = field(&base.url, window, cx);
        let password_text = base.password.to_string();
        let password = cx.new(|cx| InputState::new(window, cx).masked(true).default_value(password_text));
        let notes_text = base.notes.clone();
        let notes = cx.new(|cx| {
            TextareaState::new(window, cx)
                .auto_grow(3, 12)
                .default_value(notes_text)
        });
        let totp_input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("otpauth:// URL or secret")
                .masked(true)
        });
        let tag_input = cx.new(|cx| InputState::new(window, cx).placeholder("Add a tag"));
        let expiry = cx.new(|cx| DatePickerState::new(window, cx));
        if let Some(date) = base.expires.and_then(civil_date) {
            expiry.update(cx, |picker, cx| picker.set_date(date, window, cx));
        }
        let hidden_fields = base
            .custom_fields
            .iter()
            .filter(|f| is_managed_attribute(&f.name))
            .cloned()
            .collect();
        let gen_length = field("20", window, cx);
        let passphrase = PassphraseOptions::default();
        let gen_words = field(&passphrase.words.to_string(), window, cx);
        let gen_separator = field(&passphrase.separator, window, cx);

        let mut this = Self {
            scroll: gpui::ScrollHandle::new(),
            session,
            target,
            tags: base.tags.clone(),
            expiry_on: base.expires.is_some(),
            exclude_from_health: base.exclude_from_health,
            base,
            title,
            username,
            password,
            password_visible: false,
            url,
            notes,
            has_totp,
            totp_action: None,
            totp_open: false,
            totp_input,
            custom: Vec::new(),
            tag_input: tag_input.clone(),
            expiry,
            hidden_fields,
            attachments,
            pending_adds: Vec::new(),
            pending_removes: Vec::new(),
            group: None,
            group_path,
            gen_options: GeneratorOptions::default(),
            gen_mode: GeneratorMode::Password,
            passphrase,
            gen_open: false,
            gen_length,
            gen_words,
            gen_separator,
            error: None,
            _subscriptions: Vec::new(),
        };
        let fields: Vec<CustomField> = visible_fields(&this.base).cloned().collect();
        for f in fields {
            this.push_custom_row(&f.name, &f.value, f.protected, window, cx);
        }
        // Enter in the tag field adds the tag.
        this._subscriptions.push(
            cx.subscribe_in(&tag_input, window, |this, _, event: &InputEvent, window, cx| {
                if matches!(event, InputEvent::PressEnter { .. }) {
                    this.commit_tag_input(window, cx);
                }
            }),
        );
        this
    }

    fn push_custom_row(
        &mut self,
        name: &str,
        value: &str,
        protected: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (name, value) = (name.to_string(), value.to_string());
        let name = cx.new(|cx| InputState::new(window, cx).placeholder("Name").default_value(name));
        let value = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("Value")
                .masked(protected)
                .default_value(value)
        });
        self.custom.push(CustomRow { name, value, protected });
    }

    // ---- state ----

    pub fn target(&self) -> Target {
        self.target
    }

    pub fn error(&self) -> Option<&str> {
        self.error.as_deref()
    }

    fn text(input: &Entity<InputState>, cx: &App) -> String {
        input.read(cx).value().to_string()
    }

    /// The data in the form as an [`EntryEdit`], or why it can't be built.
    fn build_edit(&self, cx: &App) -> Result<EntryEdit, String> {
        let mut custom_fields: Vec<CustomField> = Vec::new();
        for row in &self.custom {
            let name = Self::text(&row.name, cx);
            if name.trim().is_empty() {
                return Err("A custom field needs a name.".into());
            }
            if is_totp_attribute(&name) {
                return Err(format!("\"{name}\" is used for TOTP; use the TOTP row instead."));
            }
            if is_passkey_attribute(&name) {
                return Err(format!("\"{name}\" is reserved for passkeys."));
            }
            if custom_fields.iter().any(|f| f.name == name) {
                return Err(format!("There is already a field named \"{name}\"."));
            }
            custom_fields.push(CustomField {
                name,
                value: SecretString::new(Self::text(&row.value, cx)),
                protected: row.protected,
            });
        }
        // The TOTP and passkey attributes go back exactly as they were; changing TOTP is a separate step.
        custom_fields.extend(self.hidden_fields.iter().cloned());
        let expires = if self.expiry_on {
            let ts = self
                .expiry
                .read(cx)
                .date()
                .format("%Y-%m-%d")
                .and_then(|text| parse_iso_date(&text))
                .ok_or("Pick the expiry date.")?;
            // An unchanged date keeps the stored time of day.
            Some(match self.base.expires {
                Some(old) if iso_date(old) == iso_date(ts) => old,
                _ => ts,
            })
        } else {
            None
        };
        Ok(EntryEdit {
            title: Self::text(&self.title, cx),
            username: Self::text(&self.username, cx),
            password: SecretString::new(Self::text(&self.password, cx)),
            url: Self::text(&self.url, cx),
            notes: self.notes.read(cx).value().to_string(),
            custom_fields,
            tags: self.tags.clone(),
            expires,
            exclude_from_health: self.exclude_from_health,
        })
    }

    /// True if anything differs from what the form was opened with.
    pub fn has_changes(&self, cx: &App) -> bool {
        if !self.pending_adds.is_empty()
            || !self.pending_removes.is_empty()
            || self.totp_action.is_some()
            || self.group.is_some()
        {
            return true;
        }
        match self.build_edit(cx) {
            Ok(edit) => edit_differs(&edit, &self.base),
            Err(_) => true,
        }
    }

    #[doc(hidden)]
    pub fn visible_attachment_names(&self) -> Vec<String> {
        self.attachments
            .iter()
            .map(|a| a.name.clone())
            .filter(|n| !self.pending_removes.contains(n))
            .chain(self.pending_adds.iter().map(|(n, _)| n.clone()))
            .collect()
    }

    // ---- applying ----

    fn fail(&mut self, message: String) -> Result<(), String> {
        self.error = Some(message.clone());
        Err(message)
    }

    /// The steps after the entry itself is written: TOTP, attachments, group move. Queued steps
    /// are only cleared once the batch they ran in succeeded.
    fn follow_up_commands(&self, id: EntryId, move_to: Option<GroupId>) -> Vec<Command> {
        let mut commands = Vec::new();
        match &self.totp_action {
            Some(TotpAction::Set(secret)) => commands.push(Command::SetTotp {
                id,
                otpauth_or_secret: secret.clone(),
            }),
            Some(TotpAction::Remove) => commands.push(Command::RemoveTotp(id)),
            None => {}
        }
        commands.extend(
            self.pending_removes
                .iter()
                .map(|name| Command::RemoveAttachment { id, name: name.clone() }),
        );
        commands.extend(self.pending_adds.iter().map(|(name, data)| Command::AddAttachment {
            id,
            name: name.clone(),
            data: data.clone(),
        }));
        commands.extend(move_to.map(|to| Command::MoveEntry { id, to }));
        commands
    }

    // @see docs/specs/120-entries/spec.md [FR-1]
    // @see docs/specs/120-entries/design.md [DES-OVR]
    /// Run `commands` as one batch: all apply or none do.
    fn run_batch(&mut self, commands: Vec<Command>, cx: &mut Context<Self>) -> Result<Vec<Outcome>, String> {
        match self.session.update(cx, |s, cx| s.execute(Command::Batch(commands), cx)) {
            Ok(Outcome::Batch(outcomes)) => Ok(outcomes),
            Ok(_) => Err("The changes couldn't be applied.".into()),
            Err(err) => Err(err.to_string()),
        }
    }

    /// Create the entry with its TOTP and attachments as one atomic step: a TOTP secret that
    /// can't be read leaves nothing behind.
    fn create_in_one_step(
        &mut self,
        group: GroupId,
        edit: EntryEdit,
        cx: &mut Context<Self>,
    ) -> Result<EntryId, String> {
        let totp = match &self.totp_action {
            Some(TotpAction::Set(secret)) => Some(secret.clone()),
            _ => None,
        };
        let command = Command::CreateEntryFull {
            group,
            edit,
            totp,
            attachments: self.pending_adds.clone(),
        };
        match self.session.update(cx, |s, cx| s.execute(command, cx)) {
            Ok(Outcome::Created(id)) => {
                self.target = Target::Existing(id);
                self.session.update(cx, |s, cx| s.select(Some(id), cx));
                Ok(id)
            }
            Ok(_) => Err("The entry couldn't be created.".into()),
            Err(err) => Err(err.to_string()),
        }
    }

    // @see docs/specs/120-entries/spec.md [FR-1]
    // @see docs/specs/120-entries/design.md [DES-OVR]
    /// Push the form into the session, keeping the editor open. A new entry is created in one
    /// atomic step; changes to an existing one go in one batch. If a step fails, nothing of
    /// this apply is kept.
    pub fn apply(&mut self, cx: &mut Context<Self>) -> Result<(), String> {
        self.error = None;
        let edit = match self.build_edit(cx) {
            Ok(edit) => edit,
            Err(message) => return self.fail(message),
        };
        let moved_to = self.group;
        let id = match self.target {
            Target::New { group } => match self.create_in_one_step(moved_to.unwrap_or(group), edit.clone(), cx) {
                Ok(id) => id,
                Err(message) => return self.fail(message),
            },
            Target::Existing(id) => {
                let mut commands = vec![Command::UpdateEntry { id, edit: edit.clone() }];
                commands.extend(self.follow_up_commands(id, moved_to));
                if let Err(message) = self.run_batch(commands, cx) {
                    return self.fail(message);
                }
                id
            }
        };

        self.base = edit;
        self.totp_action = None;
        self.pending_removes.clear();
        self.pending_adds.clear();
        self.group = None;
        self.refresh_from_vault(id, cx);
        cx.notify();
        Ok(())
    }

    /// Re-read what only the vault knows after a write: the TOTP attributes, the attachments and
    /// the group path.
    fn refresh_from_vault(&mut self, id: EntryId, cx: &mut Context<Self>) {
        let Ok(Outcome::Entry(detail)) = self.session.update(cx, |s, cx| s.execute(Command::Entry(id), cx)) else {
            return;
        };
        self.hidden_fields = detail
            .custom_fields
            .iter()
            .filter(|f| is_managed_attribute(&f.name))
            .cloned()
            .collect();
        self.has_totp = detail.has_totp;
        self.attachments = detail.attachments.clone();
        self.group_path = detail.summary.group_path.clone();
    }

    // @see docs/specs/120-entries/spec.md [FR-1]
    // @see docs/specs/120-entries/design.md [DES-OVR]
    /// Apply and close.
    pub fn done(&mut self, cx: &mut Context<Self>) -> Result<(), String> {
        self.apply(cx)?;
        cx.emit(EditorEvent::Closed);
        Ok(())
    }

    /// Discard the form and close.
    pub fn cancel(&mut self, cx: &mut Context<Self>) {
        cx.emit(EditorEvent::Closed);
    }

    // ---- form edits (also used by tests) ----

    #[doc(hidden)]
    pub fn set_title(&mut self, text: &str, window: &mut Window, cx: &mut Context<Self>) {
        let text = text.to_string();
        self.title.update(cx, |i, cx| i.set_value(text, window, cx));
    }

    #[doc(hidden)]
    pub fn set_username(&mut self, text: &str, window: &mut Window, cx: &mut Context<Self>) {
        let text = text.to_string();
        self.username.update(cx, |i, cx| i.set_value(text, window, cx));
    }

    #[doc(hidden)]
    pub fn set_password(&mut self, text: &str, window: &mut Window, cx: &mut Context<Self>) {
        let text = text.to_string();
        self.password.update(cx, |i, cx| i.set_value(text, window, cx));
    }

    #[doc(hidden)]
    pub fn password_text(&self, cx: &App) -> String {
        Self::text(&self.password, cx)
    }

    /// Turn the expiry on with `date` ("YYYY-MM-DD"), or off with `None`, as the calendar
    /// would. Used by headless tests.
    #[doc(hidden)]
    pub fn set_expiry(&mut self, date: Option<&str>, window: &mut Window, cx: &mut Context<Self>) {
        self.expiry_on = date.is_some();
        if let Some(date) = date.and_then(parse_iso_date).and_then(civil_date) {
            self.expiry.update(cx, |picker, cx| picker.set_date(date, window, cx));
        }
        cx.notify();
    }

    /// The custom fields the form shows (the raw TOTP attributes are not among them).
    pub fn custom_field_names(&self, cx: &App) -> Vec<String> {
        self.custom.iter().map(|row| Self::text(&row.name, cx)).collect()
    }

    pub fn add_custom_field(
        &mut self,
        name: &str,
        value: &str,
        protected: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.push_custom_row(name, value, protected, window, cx);
        cx.notify();
    }

    pub fn add_tag(&mut self, tag: &str, cx: &mut Context<Self>) {
        let tag = tag.trim().to_string();
        if !tag.is_empty() && !self.tags.contains(&tag) {
            self.tags.push(tag);
        }
        cx.notify();
    }

    fn commit_tag_input(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let text = Self::text(&self.tag_input, cx);
        for tag in text.split(',') {
            self.add_tag(tag, cx);
        }
        self.tag_input.update(cx, |input, cx| input.set_value("", window, cx));
    }

    // @see docs/specs/120-entries/spec.md [FR-3] [FR-4]
    // @see docs/specs/120-entries/design.md [DES-HISTORY]
    /// Queue a file for attachment (written to the entry on Done).
    pub fn add_attachment_bytes(&mut self, name: String, data: Vec<u8>, cx: &mut Context<Self>) {
        if name.trim().is_empty() {
            self.error = Some("An attachment needs a name.".into());
        } else if self.visible_attachment_names().contains(&name) {
            self.error = Some(format!("There is already an attachment named \"{name}\"."));
        } else {
            self.pending_adds.push((name, data));
            self.error = None;
        }
        cx.notify();
    }

    pub fn remove_attachment(&mut self, name: &str, cx: &mut Context<Self>) {
        if let Some(i) = self.pending_adds.iter().position(|(n, _)| n == name) {
            self.pending_adds.remove(i);
        } else if !self.pending_removes.iter().any(|n| n == name) {
            self.pending_removes.push(name.to_string());
        }
        cx.notify();
    }

    // @see docs/specs/130-generation-and-totp/spec.md [FR-2] [FR-3]
    // @see docs/specs/130-generation-and-totp/design.md [DES-OTP]
    /// Queue setting or replacing the TOTP from a pasted `otpauth://` URL or secret.
    pub fn set_totp(&mut self, text: &str, cx: &mut Context<Self>) {
        let text = text.trim();
        if text.is_empty() {
            self.error = Some("Paste an otpauth:// URL or a secret.".into());
        } else {
            self.totp_action = Some(TotpAction::Set(SecretString::new(text.to_string())));
            self.totp_open = false;
            self.error = None;
        }
        cx.notify();
    }

    // @see docs/specs/130-generation-and-totp/spec.md [FR-2] [FR-3]
    // @see docs/specs/130-generation-and-totp/design.md [DES-OTP]
    pub fn remove_totp(&mut self, cx: &mut Context<Self>) {
        self.totp_action = if self.has_totp { Some(TotpAction::Remove) } else { None };
        self.totp_open = false;
        cx.notify();
    }

    pub fn set_group(&mut self, group: GroupId, cx: &mut Context<Self>) {
        self.group = Some(group);
        cx.notify();
    }

    /// Read the generator inputs into the options (a number that doesn't parse keeps the last
    /// good value; out-of-range values are clamped).
    fn read_generator_inputs(&mut self, cx: &App) {
        let number = |input: &Entity<InputState>, fallback: usize| {
            Self::text(input, cx).trim().parse::<usize>().unwrap_or(fallback)
        };
        self.gen_options.length =
            number(&self.gen_length, self.gen_options.length).clamp(generator::MIN_LENGTH, generator::MAX_LENGTH);
        self.passphrase.words =
            number(&self.gen_words, self.passphrase.words).clamp(generator::MIN_WORDS, generator::MAX_WORDS);
        self.passphrase.separator = Self::text(&self.gen_separator, cx);
    }

    /// Pick password or passphrase for the generator.
    pub fn set_generator_mode(&mut self, mode: GeneratorMode, cx: &mut Context<Self>) {
        self.gen_mode = mode;
        cx.notify();
    }

    /// The generator's current settings, for tests and the strength bar.
    #[doc(hidden)]
    pub fn generator_settings(&mut self, cx: &App) -> (GeneratorOptions, PassphraseOptions) {
        self.read_generator_inputs(cx);
        (self.gen_options, self.passphrase.clone())
    }

    /// Set the passphrase options, as typing in the fields would. Used by headless tests.
    #[doc(hidden)]
    pub fn set_passphrase_options(
        &mut self,
        words: usize,
        separator: &str,
        capitalise: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.gen_words
            .update(cx, |i, cx| i.set_value(words.to_string(), window, cx));
        let separator = separator.to_string();
        self.gen_separator
            .update(cx, |i, cx| i.set_value(separator, window, cx));
        self.passphrase.capitalise = capitalise;
    }

    // @see docs/specs/130-generation-and-totp/spec.md [FR-1]
    // @see docs/specs/130-generation-and-totp/design.md [DES-OVR]
    /// Fill the password field from the generator options (a password or a passphrase).
    pub fn generate_password(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.read_generator_inputs(cx);
        let generated = match self.gen_mode {
            GeneratorMode::Password => generator::generate(&self.gen_options),
            GeneratorMode::Passphrase => Some(generator::generate_passphrase(&self.passphrase)),
        };
        match generated {
            Some(password) => {
                self.password.update(cx, |i, cx| {
                    i.set_value(password, window, cx);
                    i.set_masked(false, window, cx);
                });
                self.password_visible = true;
                self.error = None;
            }
            None => self.error = Some("Pick at least one kind of character for the generator.".into()),
        }
        cx.notify();
    }

    /// True while the vault is covered. Says then why no file is attached.
    fn refuse_file_while_covered(&mut self, cx: &Context<Self>) -> bool {
        let covered = self.session.read(cx).is_covered();
        if covered {
            self.error = Some("The vault was idle, so the file was not attached. Attach it again.".into());
        }
        covered
    }

    /// Choose files to attach. Also called by headless tests.
    #[doc(hidden)]
    pub fn add_file(&mut self, cx: &mut Context<Self>) {
        let paths = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: true,
            prompt: Some("Attach".into()),
        });
        cx.spawn(async move |this, cx| {
            let Ok(Ok(Some(paths))) = paths.await else { return };
            // The file picker can outlast the idle time. The draft stays as it was left.
            let idle = this.update(cx, |this, cx| this.refuse_file_while_covered(cx));
            if idle.unwrap_or(true) {
                return;
            }
            for path in paths {
                let name = path
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_default();
                let read = cx
                    .background_executor()
                    .spawn(async move { std::fs::read(&path) })
                    .await;
                this.update(cx, |this, cx| match read {
                    // So can the read.
                    _ if this.refuse_file_while_covered(cx) => {}
                    Ok(data) => this.add_attachment_bytes(name, data, cx),
                    Err(err) => {
                        this.error = Some(format!("Couldn't read the file: {err}"));
                        cx.notify();
                    }
                })
                .ok();
            }
        })
        .detach();
    }
}

// ---- rendering ----

impl EntryEditor {
    fn label(&self, text: &'static str, cx: &Context<Self>) -> gpui::Div {
        div()
            .w(px(LABEL_WIDTH))
            .flex_none()
            .pt_1()
            .text_sm()
            .text_color(cx.theme().muted_foreground)
            .child(text)
    }

    fn row(&self, label: &'static str, content: impl IntoElement, cx: &Context<Self>) -> gpui::Div {
        h_flex()
            .px_4()
            .py_2p5()
            .gap_3()
            .items_start()
            .child(self.label(label, cx))
            // A column, so the content stretches to the full width instead of shrinking to its
            // own size.
            .child(v_flex().flex_1().min_w_0().child(content))
    }

    fn group_label(&self, cx: &App) -> String {
        let s = self.session.read(cx);
        let root = s.tree.as_ref().map(|t| t.name.clone()).unwrap_or_default();
        let options = s.tree.as_ref().map(|t| group_options(t, None)).unwrap_or_default();
        let chosen = self.group.or(match self.target {
            Target::New { group } => Some(group),
            Target::Existing(_) => None,
        });
        match chosen {
            Some(id) => options
                .into_iter()
                .find(|o| o.id == id)
                .map(|o| o.label)
                .unwrap_or(root),
            None if self.group_path.is_empty() => root,
            None => format!("{root} / {}", self.group_path.join(" / ")),
        }
    }

    fn render_totp(&mut self, cx: &mut Context<Self>) -> gpui::AnyElement {
        let muted = cx.theme().muted_foreground;
        let status = match (&self.totp_action, self.has_totp) {
            (Some(TotpAction::Set(_)), _) => "will be set when you press Done",
            (Some(TotpAction::Remove), _) => "will be removed when you press Done",
            (None, true) => "configured",
            (None, false) => "none",
        };
        let mut col = v_flex().gap_2().child(
            h_flex()
                .gap_2()
                .child(div().flex_1().text_sm().text_color(muted).child(status))
                .child(
                    Button::new("totp-set")
                        .small()
                        .icon(icon(Ph::Clock))
                        .label(if self.has_totp { "Replace" } else { "Set" })
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.totp_open = !this.totp_open;
                            cx.notify();
                        })),
                )
                .when(self.has_totp || self.totp_action.is_some(), |el| {
                    el.child(
                        Button::new("totp-remove")
                            .small()
                            .icon(icon(Ph::Trash))
                            .label("Remove")
                            .on_click(cx.listener(|this, _, _, cx| this.remove_totp(cx))),
                    )
                }),
        );
        if self.totp_open {
            col = col.child(
                h_flex()
                    .gap_2()
                    .child(div().flex_1().child(Input::new(&self.totp_input)))
                    .child(
                        Button::new("totp-use")
                            .small()
                            .icon(icon(Ph::Check))
                            .label("Use")
                            .on_click(cx.listener(|this, _, window, cx| {
                                let text = Self::text(&this.totp_input, cx);
                                this.set_totp(&text, cx);
                                this.totp_input.update(cx, |i, cx| i.set_value("", window, cx));
                            })),
                    ),
            );
        }
        col.into_any_element()
    }

    fn render_generator(&mut self, cx: &mut Context<Self>) -> gpui::AnyElement {
        self.read_generator_inputs(cx);
        let me = cx.entity();
        let opts = self.gen_options;
        let check = |id: &'static str, label: &'static str, on: bool, set: fn(&mut EntryEditor, bool)| {
            let me = me.clone();
            Checkbox::new(id)
                .label(label)
                .checked(on)
                .on_click(move |checked, _, cx| {
                    let checked = *checked;
                    me.update(cx, |this, cx| {
                        set(this, checked);
                        cx.notify();
                    });
                })
        };
        let mode = |id: &'static str, label: &'static str, which: GeneratorMode| {
            Button::new(id)
                .small()
                .label(label)
                .selected(self.gen_mode == which)
                .on_click(cx.listener(move |this, _, _, cx| this.set_generator_mode(which, cx)))
        };
        let lookalikes = check(
            "gen-lookalikes",
            "No look-alikes (I l 1 | O 0)",
            opts.exclude_lookalikes,
            |t, v| {
                t.gen_options.exclude_lookalikes = v;
            },
        );
        let (bits, detail) = match self.gen_mode {
            GeneratorMode::Password => (opts.entropy_bits(), format!("{} characters", opts.length)),
            GeneratorMode::Passphrase => (
                Some(self.passphrase.entropy_bits()),
                format!(
                    "{} words, {:.1} bits per word from {} words",
                    self.passphrase.words.clamp(generator::MIN_WORDS, generator::MAX_WORDS),
                    generator::bits_per_word(),
                    generator::word_list().len()
                ),
            ),
        };
        let options = match self.gen_mode {
            GeneratorMode::Password => h_flex()
                .gap_3()
                .flex_wrap()
                .items_center()
                .child(div().text_sm().child("Length"))
                .child(div().w(px(64.)).child(Input::new(&self.gen_length)))
                .child(check("gen-lower", "a-z", opts.lower, |t, v| t.gen_options.lower = v))
                .child(check("gen-upper", "A-Z", opts.upper, |t, v| t.gen_options.upper = v))
                .child(check("gen-digits", "0-9", opts.digits, |t, v| t.gen_options.digits = v))
                .child(check("gen-symbols", "!@#", opts.symbols, |t, v| {
                    t.gen_options.symbols = v;
                }))
                .child(lookalikes),
            GeneratorMode::Passphrase => h_flex()
                .gap_3()
                .flex_wrap()
                .items_center()
                .child(div().text_sm().child("Words"))
                .child(div().w(px(64.)).child(Input::new(&self.gen_words)))
                .child(div().text_sm().child("Separator"))
                .child(div().w(px(64.)).child(Input::new(&self.gen_separator)))
                .child(check(
                    "gen-capitalise",
                    "Capitalise",
                    self.passphrase.capitalise,
                    |t, v| {
                        t.passphrase.capitalise = v;
                    },
                )),
        };
        v_flex()
            .gap_2()
            .child(
                h_flex()
                    .gap_1()
                    .child(mode("gen-mode-password", "Password", GeneratorMode::Password))
                    .child(mode("gen-mode-passphrase", "Passphrase", GeneratorMode::Passphrase)),
            )
            .child(options)
            .child(match bits {
                Some(bits) => {
                    let strength = Strength::from_bits(bits);
                    strength_meter(
                        strength,
                        &format!("{} · about {bits:.0} bits · {detail}", strength.label()),
                        cx,
                    )
                    .into_any_element()
                }
                None => div().into_any_element(),
            })
            .into_any_element()
    }

    /// One block per field: name, a protect toggle and remove on the first line, the value on a
    /// line of its own so it always gets the full width of the form, however narrow the window.
    fn render_custom(&mut self, cx: &mut Context<Self>) -> gpui::AnyElement {
        let me = cx.entity();
        let rows = self.custom.iter().enumerate().map(|(i, row)| {
            let (value, me_toggle) = (row.value.clone(), me.clone());
            let protected = row.protected;
            v_flex()
                .w_full()
                .flex_shrink_0()
                .gap_1p5()
                .debug_selector(|| format!("custom-row-{i}"))
                .child(
                    h_flex()
                        .w_full()
                        .gap_1()
                        .items_center()
                        .child(div().flex_1().min_w_0().child(Input::new(&row.name)))
                        .child(
                            icon_button(
                                ElementId::NamedInteger("field-protected".into(), i as u64),
                                if protected { Ph::Lock } else { Ph::LockOpen },
                                format!(
                                    "{} custom field {}",
                                    if protected { "Unprotect" } else { "Protect" },
                                    i + 1
                                ),
                            )
                            .selected(protected)
                            .on_click(move |_, window, cx| {
                                let on = !protected;
                                value.update(cx, |input, cx| input.set_masked(on, window, cx));
                                me_toggle.update(cx, |this, cx| {
                                    if let Some(r) = this.custom.get_mut(i) {
                                        r.protected = on;
                                    }
                                    cx.notify();
                                });
                            }),
                        )
                        .child(
                            icon_button(
                                ElementId::NamedInteger("field-remove".into(), i as u64),
                                Ph::X,
                                format!("Remove custom field {}", i + 1),
                            )
                            .on_click(cx.listener(move |this, _, _, cx| {
                                if i < this.custom.len() {
                                    this.custom.remove(i);
                                }
                                cx.notify();
                            })),
                        ),
                )
                .child(
                    div()
                        .w_full()
                        .debug_selector(|| format!("custom-value-{i}"))
                        .child(Input::new(&row.value)),
                )
        });
        v_flex()
            .w_full()
            .gap_3()
            .children(rows)
            .child(
                h_flex().child(
                    Button::new("field-add")
                        .small()
                        .icon(icon(Ph::Plus))
                        .label("Add field")
                        .on_click(cx.listener(|this, _, window, cx| this.add_custom_field("", "", false, window, cx))),
                ),
            )
            .into_any_element()
    }

    fn render_tags(&mut self, cx: &mut Context<Self>) -> gpui::AnyElement {
        let chips = self.tags.iter().enumerate().map(|(i, tag)| {
            h_flex()
                .gap_px()
                .items_center()
                .child(Tag::secondary().child(tag.clone()))
                .child(
                    icon_button(
                        ElementId::NamedInteger("tag-remove".into(), i as u64),
                        Ph::X,
                        format!("Remove tag {}", i + 1),
                    )
                    .xsmall()
                    .tooltip("Remove tag")
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if i < this.tags.len() {
                            this.tags.remove(i);
                        }
                        cx.notify();
                    })),
                )
        });
        v_flex()
            .gap_2()
            .child(h_flex().gap_2().flex_wrap().children(chips))
            .child(
                h_flex()
                    .gap_2()
                    .child(div().w(px(200.)).child(Input::new(&self.tag_input)))
                    .child(
                        Button::new("tag-add")
                            .small()
                            .icon(icon(Ph::Plus))
                            .label("Add")
                            .on_click(cx.listener(|this, _, window, cx| this.commit_tag_input(window, cx))),
                    ),
            )
            .into_any_element()
    }

    fn render_attachments(&mut self, cx: &mut Context<Self>) -> gpui::AnyElement {
        let muted = cx.theme().muted_foreground;
        let existing = self
            .attachments
            .iter()
            .filter(|a| !self.pending_removes.contains(&a.name))
            .map(|a| (a.name.clone(), format!("{}  ({})", a.name, format_size(a.size))));
        let added = self
            .pending_adds
            .iter()
            .map(|(n, d)| (n.clone(), format!("{n}  ({}, new)", format_size(d.len()))));
        let rows = existing.chain(added).enumerate().map(|(i, (name, text))| {
            h_flex()
                .gap_2()
                .items_center()
                .child(icon_sm(Ph::Paperclip, muted))
                .child(div().flex_1().min_w_0().text_sm().child(text))
                .child(
                    icon_button(
                        ElementId::NamedInteger("attachment-remove".into(), i as u64),
                        Ph::X,
                        format!("Remove attachment {}", i + 1),
                    )
                    .on_click(cx.listener(move |this, _, _, cx| this.remove_attachment(&name, cx))),
                )
        });
        v_flex()
            .gap_1()
            .children(rows)
            .when(self.visible_attachment_names().is_empty(), |el| {
                el.child(div().text_sm().text_color(muted).child("No attachments"))
            })
            .child(
                h_flex().child(
                    Button::new("attachment-add")
                        .small()
                        .icon(icon(Ph::Plus))
                        .label("Add file")
                        .on_click(cx.listener(|this, _, _, cx| this.add_file(cx))),
                ),
            )
            .into_any_element()
    }

    fn render_group_picker(&mut self, cx: &mut Context<Self>) -> gpui::AnyElement {
        let me = cx.entity();
        let options = self
            .session
            .read(cx)
            .tree
            .as_ref()
            .map(|t| group_options(t, None))
            .unwrap_or_default();
        Button::new("group-picker")
            .small()
            .label(self.group_label(cx))
            .dropdown_caret(true)
            .dropdown_menu(move |menu, _, _| {
                let mut menu = menu;
                for option in options.clone() {
                    let me = me.clone();
                    let indent = "  ".repeat(option.depth);
                    menu = menu.item(
                        PopupMenuItem::new(format!(
                            "{indent}{}",
                            option.label.rsplit(" / ").next().unwrap_or_default()
                        ))
                        .on_click(move |_, _, cx| me.update(cx, |this, cx| this.set_group(option.id, cx))),
                    );
                }
                menu
            })
            .into_any_element()
    }
}

impl Render for EntryEditor {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let (border, danger) = (theme.border, theme.danger);
        let is_new = matches!(self.target, Target::New { .. });
        let me = cx.entity();

        let password_row = v_flex()
            .gap_2()
            .child(
                // In a narrow pane the buttons move below the field. The field itself always has
                // room to type and to see that something is in it.
                h_flex()
                    .flex_wrap()
                    .gap_2()
                    .child(
                        div()
                            .debug_selector(|| "password-field".into())
                            .flex_1()
                            .min_w(px(160.))
                            .child(Input::new(&self.password)),
                    )
                    .child(
                        icon_button(
                            "reveal",
                            if self.password_visible { Ph::EyeSlash } else { Ph::Eye },
                            if self.password_visible {
                                "Hide password"
                            } else {
                                "Show password"
                            },
                        )
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.password_visible = !this.password_visible;
                            let masked = !this.password_visible;
                            this.password
                                .update(cx, |input, cx| input.set_masked(masked, window, cx));
                            cx.notify();
                        })),
                    )
                    .child(
                        Button::new("generate")
                            .icon(icon(Ph::ArrowsClockwise))
                            .label("Generate")
                            .on_click(cx.listener(|this, _, window, cx| this.generate_password(window, cx))),
                    )
                    .child(
                        Button::new("generator-options")
                            .ghost()
                            .icon(icon(Ph::SlidersHorizontal))
                            .label("Options")
                            .selected(self.gen_open)
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.gen_open = !this.gen_open;
                                cx.notify();
                            })),
                    ),
            )
            .when(self.gen_open, |el| el.child(self.render_generator(cx)));

        let expiry = h_flex()
            .gap_3()
            .items_center()
            .child(
                Switch::new("expiry-on")
                    .checked(self.expiry_on)
                    .label("Expires")
                    .on_click(move |on, window, cx| {
                        let on = *on;
                        me.update(cx, |this, cx| {
                            this.expiry_on = on;
                            // Start from today; any other date would be a guess.
                            if on
                                && !this.expiry.read(cx).date().is_some()
                                && let Some(today) = civil_date(now_unix())
                            {
                                this.expiry.update(cx, |picker, cx| picker.set_date(today, window, cx));
                            }
                            cx.notify();
                        });
                    }),
            )
            .when(self.expiry_on, |el| {
                el.child(div().w(px(180.)).child(DatePicker::new(&self.expiry).cleanable(false)))
            });

        let totp = self.render_totp(cx);
        let health = Switch::new("exclude-from-health")
            .checked(self.exclude_from_health)
            .label("Exclude from password health")
            .on_click(cx.listener(|this, checked: &bool, _, cx| {
                this.exclude_from_health = *checked;
                cx.notify();
            }));
        let custom = self.render_custom(cx);
        let tags = self.render_tags(cx);
        let attachments = self.render_attachments(cx);
        let group = self.render_group_picker(cx);

        let content = v_flex()
            .id("entry-editor")
            .size_full()
            .overflow_y_scroll()
            .track_scroll(&self.scroll)
            .p_6()
            .gap_5()
            .on_key_down(cx.listener(|this, event: &KeyDownEvent, _, cx| {
                if event.keystroke.key == "escape" {
                    this.cancel(cx);
                    cx.stop_propagation();
                }
            }))
            .child(
                h_flex()
                    .flex_shrink_0()
                    .gap_2()
                    .pb_3()
                    .border_b_1()
                    .border_color(border)
                    .items_center()
                    .debug_selector(|| "editor-heading".into())
                    .child(icon_tile(if is_new { Ph::Plus } else { Ph::PencilSimple }, 36., cx))
                    .child(
                        div()
                            .flex_1()
                            .text_lg()
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .child(if is_new { "New entry" } else { "Edit entry" }),
                    )
                    .child(
                        Button::new("cancel")
                            .icon(icon(Ph::X))
                            .label("Cancel")
                            .on_click(cx.listener(|this, _, _, cx| this.cancel(cx))),
                    )
                    .child(
                        Button::new("done")
                            .primary()
                            .icon(icon(Ph::Check))
                            .label("Done")
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.done(cx).ok();
                            })),
                    ),
            )
            .when_some(self.error.clone(), |el, error| {
                el.child(
                    h_flex()
                        .flex_shrink_0()
                        .gap_2()
                        .items_start()
                        .text_sm()
                        .text_color(danger)
                        .child(icon_sm(Ph::Warning, danger))
                        .child(div().flex_1().min_w_0().child(error)),
                )
            })
            .child(divided(
                vec![
                    self.row("Title", Input::new(&self.title), cx).into_any_element(),
                    self.row("Username", Input::new(&self.username), cx).into_any_element(),
                    self.row("Password", password_row, cx).into_any_element(),
                    self.row("URL", Input::new(&self.url), cx).into_any_element(),
                    self.row("Notes", Textarea::new(&self.notes), cx).into_any_element(),
                ],
                cx,
            ))
            .child(divided(
                vec![
                    self.row("TOTP", totp, cx).into_any_element(),
                    self.row("Custom fields", custom, cx).into_any_element(),
                    self.row("Tags", tags, cx).into_any_element(),
                    self.row("Expiry", expiry, cx).into_any_element(),
                    self.row(
                        "Health",
                        h_flex().child(div().debug_selector(|| "exclude-from-health".into()).child(health)),
                        cx,
                    )
                    .into_any_element(),
                    self.row("Attachments", attachments, cx).into_any_element(),
                    self.row("Group", h_flex().child(group), cx)
                        .debug_selector(|| "editor-group".into())
                        .into_any_element(),
                ],
                cx,
            ));
        crate::theme::pane_viewport("editor-viewport", window, 0, &self.scroll, content)
    }
}
