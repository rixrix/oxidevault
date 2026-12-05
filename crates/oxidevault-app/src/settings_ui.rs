//! The vault settings form: name, description, recycle bin, history limits and key derivation
//! (Standard, Strong or Custom, with an unlock-time estimate measured on this machine).
//!
//! The form only builds a [`VaultSettings`]; the dialog hands it to the session, which applies
//! it in memory (it reaches the file at the next save). Bounds are checked here for a clear
//! message and again by the core.
//!
//! @see docs/specs/900-sprint/04-import-and-settings/04-import-and-settings.md [FR-5] [FR-6] [DES-UI]

use std::time::{Duration, Instant};

use argon2::{Config, ThreadMode, Variant, Version};
use gpui::prelude::FluentBuilder as _;
use gpui::{
    App, AppContext as _, Context, Entity, EventEmitter, IntoElement, ParentElement as _, Render, Styled as _, Window,
    div, px,
};
use gpui_component::button::{Button, ButtonVariants as _};
use gpui_component::input::{Input, InputEvent, InputState};
use gpui_component::switch::Switch;
use gpui_component::{ActiveTheme as _, Disableable as _, Selectable as _, Sizable as _, h_flex, v_flex};
use oxidevault_core::{KdfSettings, VaultSettings, VaultWarning, kdf_warnings};

use crate::icons::{Ph, icon};
use crate::prefs::Prefs;
use crate::theme::{hint, icon_sm};

const LABEL_WIDTH: f32 = 120.;
const MIB: u64 = 1024 * 1024;
/// Argon2 memory bounds from the design, in MiB.
const MIN_MEMORY_MIB: u64 = 8;
const MAX_MEMORY_MIB: u64 = 1024;
const MAX_LANES: u32 = 64;

/// The key derivation of "Standard": Argon2d (KeePassXC's default for KDBX 4), 64 MiB.
pub const STANDARD_ARGON2: KdfSettings = KdfSettings::Argon2d {
    iterations: 10,
    memory_kib: 64 * 1024,
    parallelism: 2,
};

/// The key derivation of "Strong": a slower unlock for a costlier guess, 256 MiB.
pub const STRONG_ARGON2: KdfSettings = KdfSettings::Argon2d {
    iterations: 12,
    memory_kib: 256 * 1024,
    parallelism: 4,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KdfPreset {
    Standard,
    Strong,
    Custom,
}

/// Which function the custom key derivation uses.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KdfKind {
    Aes,
    Argon2d,
    Argon2id,
}

/// The pending unlock-time estimate.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Estimate {
    None,
    Measuring,
    Done(Duration),
    /// The function can't be timed here (AES-KDF) or the cost is out of range.
    Unavailable,
}

/// What a key-derivation warning says: a short heading and one sentence of advice.
pub fn warning_text(warning: VaultWarning) -> (&'static str, &'static str) {
    match warning {
        VaultWarning::Kdbx3Format => (
            "Older KDBX 3 format",
            "Upgrade the vault to KDBX 4 for stronger protection.",
        ),
        VaultWarning::AesKdf => (
            "Weak key derivation (AES-KDF)",
            "AES-KDF is cheap to attack with graphics cards. Choose Standard or Strong, which use Argon2.",
        ),
        VaultWarning::Argon2BelowDefaults => (
            "Weak key derivation (low Argon2 cost)",
            "Less than 64 MiB of memory, or a single pass, makes a stolen file easier to attack. \
             Choose Standard or Strong.",
        ),
    }
}

/// Emitted when Enter is pressed in a field.
pub enum SettingsFormEvent {
    Submit,
}

/// How long one key derivation takes on this machine, or `None` if it can't be measured (AES-KDF,
/// or costs the Argon2 implementation rejects). Run it off the UI thread: Strong takes seconds.
pub fn estimate_unlock(kdf: &KdfSettings) -> Option<Duration> {
    kdf.validate().ok()?;
    let (variant, iterations, memory_kib, parallelism) = match *kdf {
        KdfSettings::AesKdf { .. } => return None,
        KdfSettings::Argon2d {
            iterations,
            memory_kib,
            parallelism,
        } => (Variant::Argon2d, iterations, memory_kib, parallelism),
        KdfSettings::Argon2id {
            iterations,
            memory_kib,
            parallelism,
        } => (Variant::Argon2id, iterations, memory_kib, parallelism),
    };
    let config = Config {
        variant,
        version: Version::Version13,
        mem_cost: u32::try_from(memory_kib).ok()?,
        time_cost: u32::try_from(iterations).ok()?,
        lanes: parallelism,
        thread_mode: ThreadMode::from_threads(parallelism),
        secret: &[],
        ad: &[],
        hash_length: 32,
    };
    let started = Instant::now();
    argon2::hash_raw(b"timing only", b"timing only salt", &config).ok()?;
    Some(started.elapsed())
}

/// "0.4 seconds" style text for an estimate.
pub fn describe_estimate(estimate: Estimate) -> String {
    match estimate {
        Estimate::None => "Not measured yet.".into(),
        Estimate::Measuring => "Measuring…".into(),
        Estimate::Done(d) => format!("About {:.1} seconds to unlock on this machine.", d.as_secs_f64()),
        Estimate::Unavailable => "Can't be timed for this setting.".into(),
    }
}

pub struct SettingsForm {
    original: VaultSettings,
    name: Entity<InputState>,
    description: Entity<InputState>,
    recycle_bin: bool,
    history_items: Entity<InputState>,
    history_size: Entity<InputState>,
    /// The size text the form was opened with, so an untouched size keeps its exact bytes.
    history_size_text: String,
    preset: KdfPreset,
    kind: KdfKind,
    iterations: Entity<InputState>,
    memory: Entity<InputState>,
    parallelism: Entity<InputState>,
    estimate: Estimate,
    /// App preference (not stored in the vault): keep the previous file as a backup on save.
    backup_before_save: bool,
    /// Bumped on every change to the key derivation, so a late measurement is dropped.
    estimate_generation: u64,
    _subscriptions: Vec<gpui::Subscription>,
}

impl EventEmitter<SettingsFormEvent> for SettingsForm {}

fn size_text(bytes: Option<u64>) -> String {
    bytes.map(|b| b.div_ceil(MIB).to_string()).unwrap_or_default()
}

impl SettingsForm {
    pub fn new(settings: VaultSettings, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let field = |value: &str, placeholder: &'static str, window: &mut Window, cx: &mut Context<Self>| {
            let value = value.to_string();
            cx.new(|cx| {
                InputState::new(window, cx)
                    .placeholder(placeholder)
                    .default_value(value)
            })
        };
        let name = field(&settings.name, "Vault name", window, cx);
        let description = field(&settings.description, "Description (optional)", window, cx);
        let history_items = field(
            &settings.history_max_items.map(|n| n.to_string()).unwrap_or_default(),
            "Unlimited",
            window,
            cx,
        );
        let history_size_text = size_text(settings.history_max_size);
        let history_size = field(&history_size_text, "Unlimited", window, cx);
        let (preset, kind, iterations, memory, lanes) = kdf_fields(&settings.kdf);
        let iterations = field(&iterations, "Iterations", window, cx);
        let memory = field(&memory, "Memory (MiB)", window, cx);
        let parallelism = field(&lanes, "Parallelism", window, cx);
        let on_enter =
            |_: &mut Self, _: &Entity<InputState>, event: &InputEvent, _: &mut Window, cx: &mut Context<Self>| {
                if matches!(event, InputEvent::PressEnter { .. }) {
                    cx.emit(SettingsFormEvent::Submit);
                }
            };
        let subscriptions = [
            &name,
            &description,
            &history_items,
            &history_size,
            &iterations,
            &memory,
            &parallelism,
        ]
        .into_iter()
        .map(|input| cx.subscribe_in(input, window, on_enter))
        .collect();
        Self {
            recycle_bin: settings.recycle_bin_enabled,
            original: settings,
            name,
            description,
            history_items,
            history_size,
            history_size_text,
            preset,
            kind,
            iterations,
            memory,
            parallelism,
            estimate: Estimate::None,
            backup_before_save: Prefs::load().backup_before_save,
            estimate_generation: 0,
            _subscriptions: subscriptions,
        }
    }

    fn text(input: &Entity<InputState>, cx: &App) -> String {
        input.read(cx).value().trim().to_string()
    }

    fn number<T: std::str::FromStr>(input: &Entity<InputState>, what: &str, cx: &App) -> Result<T, String> {
        Self::text(input, cx)
            .parse()
            .map_err(|_| format!("{what} must be a whole number."))
    }

    fn optional_number<T: std::str::FromStr>(
        input: &Entity<InputState>,
        what: &str,
        cx: &App,
    ) -> Result<Option<T>, String> {
        if Self::text(input, cx).is_empty() {
            return Ok(None);
        }
        Self::number(input, what, cx).map(Some)
    }

    /// The key derivation the form describes, checked against the allowed bounds.
    pub fn kdf(&self, cx: &App) -> Result<KdfSettings, String> {
        match self.preset {
            KdfPreset::Standard => return Ok(STANDARD_ARGON2),
            KdfPreset::Strong => return Ok(STRONG_ARGON2),
            KdfPreset::Custom => {}
        }
        let (preset, kind, original_iterations, original_memory, original_lanes) = kdf_fields(&self.original.kdf);
        if preset == self.preset
            && kind == self.kind
            && Self::text(&self.iterations, cx) == original_iterations
            && Self::text(&self.memory, cx) == original_memory
            && Self::text(&self.parallelism, cx) == original_lanes
        {
            return Ok(self.original.kdf);
        }
        let iterations: u64 = Self::number(&self.iterations, "Iterations", cx)?;
        if iterations < 1 {
            return Err("Iterations must be at least 1.".into());
        }
        if self.kind == KdfKind::Aes {
            let kdf = KdfSettings::AesKdf { rounds: iterations };
            kdf.validate().map_err(|err| err.to_string())?;
            return Ok(kdf);
        }
        let memory_mib: u64 = Self::number(&self.memory, "Memory", cx)?;
        if !(MIN_MEMORY_MIB..=MAX_MEMORY_MIB).contains(&memory_mib) {
            return Err(format!(
                "Memory must be between {MIN_MEMORY_MIB} and {MAX_MEMORY_MIB} MiB."
            ));
        }
        let parallelism: u32 = Self::number(&self.parallelism, "Parallelism", cx)?;
        if !(1..=MAX_LANES).contains(&parallelism) {
            return Err(format!("Parallelism must be between 1 and {MAX_LANES}."));
        }
        let memory_kib = memory_mib * 1024;
        let kdf = if self.kind == KdfKind::Argon2d {
            KdfSettings::Argon2d {
                iterations,
                memory_kib,
                parallelism,
            }
        } else {
            KdfSettings::Argon2id {
                iterations,
                memory_kib,
                parallelism,
            }
        };
        kdf.validate().map_err(|err| err.to_string())?;
        Ok(kdf)
    }

    /// The settings the form describes, or what is wrong with them.
    pub fn settings(&self, cx: &App) -> Result<VaultSettings, String> {
        let name = Self::text(&self.name, cx);
        if name.is_empty() {
            return Err("The vault needs a name.".into());
        }
        let history_max_items = Self::optional_number(&self.history_items, "The history limit", cx)?;
        let size_text = Self::text(&self.history_size, cx);
        let history_max_size = if size_text == self.history_size_text {
            self.original.history_max_size
        } else {
            Self::optional_number::<u64>(&self.history_size, "The history size", cx)?
                .map(|mib| mib.checked_mul(MIB).ok_or("The history size is too large."))
                .transpose()?
        };
        Ok(VaultSettings {
            name,
            description: self.description.read(cx).value().to_string(),
            recycle_bin_enabled: self.recycle_bin,
            history_max_items,
            history_max_size,
            kdf: self.kdf(cx)?,
        })
    }

    // ---- form edits (also used by tests) ----

    #[doc(hidden)]
    pub fn set_name(&mut self, name: &str, window: &mut Window, cx: &mut Context<Self>) {
        let name = name.to_string();
        self.name.update(cx, |i, cx| i.set_value(name, window, cx));
    }

    #[doc(hidden)]
    pub fn set_recycle_bin(&mut self, on: bool, cx: &mut Context<Self>) {
        self.recycle_bin = on;
        cx.notify();
    }

    #[doc(hidden)]
    pub fn set_history(&mut self, items: &str, size_mib: &str, window: &mut Window, cx: &mut Context<Self>) {
        let (items, size) = (items.to_string(), size_mib.to_string());
        self.history_items.update(cx, |i, cx| i.set_value(items, window, cx));
        self.history_size.update(cx, |i, cx| i.set_value(size, window, cx));
    }

    /// Choose a preset. Choosing Custom keeps the numbers shown, so they can be adjusted.
    pub fn set_preset(&mut self, preset: KdfPreset, window: &mut Window, cx: &mut Context<Self>) {
        if preset == self.preset {
            return;
        }
        if preset == KdfPreset::Custom
            && let Ok(current) = self.kdf(cx)
        {
            let (_, kind, iterations, memory, lanes) = kdf_fields(&current);
            self.kind = kind;
            for (input, value) in [
                (&self.iterations, iterations),
                (&self.memory, memory),
                (&self.parallelism, lanes),
            ] {
                input.update(cx, |i, cx| i.set_value(value, window, cx));
            }
        }
        self.preset = preset;
        self.kdf_changed(cx);
    }

    #[doc(hidden)]
    pub fn set_custom_kdf(
        &mut self,
        kind: KdfKind,
        iterations: &str,
        memory_mib: &str,
        lanes: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.preset = KdfPreset::Custom;
        self.kind = kind;
        for (input, value) in [
            (&self.iterations, iterations),
            (&self.memory, memory_mib),
            (&self.parallelism, lanes),
        ] {
            let value = value.to_string();
            input.update(cx, |i, cx| i.set_value(value, window, cx));
        }
        self.kdf_changed(cx);
    }

    fn set_kind(&mut self, kind: KdfKind, cx: &mut Context<Self>) {
        self.kind = kind;
        self.kdf_changed(cx);
    }

    fn kdf_changed(&mut self, cx: &mut Context<Self>) {
        self.estimate = Estimate::None;
        self.estimate_generation += 1;
        cx.notify();
    }

    #[doc(hidden)]
    pub fn preset(&self) -> KdfPreset {
        self.preset
    }

    /// The unlock-time estimate as shown.
    pub fn estimate(&self) -> Estimate {
        self.estimate
    }

    /// Time the chosen key derivation in the background and show the result.
    pub fn measure(&mut self, cx: &mut Context<Self>) {
        let Ok(kdf) = self.kdf(cx) else {
            self.estimate = Estimate::Unavailable;
            cx.notify();
            return;
        };
        self.estimate = Estimate::Measuring;
        self.estimate_generation += 1;
        let generation = self.estimate_generation;
        cx.notify();
        let task = cx.background_spawn(async move { estimate_unlock(&kdf) });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            this.update(cx, |this, cx| {
                if this.estimate_generation == generation {
                    this.estimate = result.map_or(Estimate::Unavailable, Estimate::Done);
                    cx.notify();
                }
            })
            .ok();
        })
        .detach();
    }

    /// The warnings for the key derivation as currently entered (none while it is invalid).
    pub fn warnings(&self, cx: &App) -> Vec<VaultWarning> {
        self.kdf(cx).map(|kdf| kdf_warnings(&kdf)).unwrap_or_default()
    }

    pub fn backup_before_save(&self) -> bool {
        self.backup_before_save
    }

    /// Turn the backup before saving on or off. It is an app preference, remembered at once.
    pub fn set_backup_before_save(&mut self, on: bool, cx: &mut Context<Self>) {
        self.backup_before_save = on;
        Prefs {
            backup_before_save: on,
            ..Prefs::load()
        }
        .save();
        cx.notify();
    }

    pub fn focus(&self, window: &mut Window, cx: &mut Context<Self>) {
        self.name.update(cx, |input, cx| input.focus(window, cx));
    }
}

/// The preset and the custom field texts that show a key derivation.
fn kdf_fields(kdf: &KdfSettings) -> (KdfPreset, KdfKind, String, String, String) {
    let preset = if *kdf == STANDARD_ARGON2 {
        KdfPreset::Standard
    } else if *kdf == STRONG_ARGON2 {
        KdfPreset::Strong
    } else {
        KdfPreset::Custom
    };
    match *kdf {
        KdfSettings::AesKdf { rounds } => (preset, KdfKind::Aes, rounds.to_string(), "64".into(), "2".into()),
        KdfSettings::Argon2d {
            iterations,
            memory_kib,
            parallelism,
        } => (
            preset,
            KdfKind::Argon2d,
            iterations.to_string(),
            (memory_kib / 1024).to_string(),
            parallelism.to_string(),
        ),
        KdfSettings::Argon2id {
            iterations,
            memory_kib,
            parallelism,
        } => (
            preset,
            KdfKind::Argon2id,
            iterations.to_string(),
            (memory_kib / 1024).to_string(),
            parallelism.to_string(),
        ),
    }
}

impl Render for SettingsForm {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let muted = cx.theme().muted_foreground;
        let (warning_color, body_color) = (cx.theme().warning, cx.theme().popover_foreground);
        let label = move |text: &'static str| {
            div()
                .w(px(LABEL_WIDTH))
                .flex_none()
                .text_sm()
                .text_color(muted)
                .child(text)
        };
        let row = |text: &'static str, content: gpui::AnyElement| {
            h_flex()
                .gap_2()
                .items_center()
                .child(label(text))
                .child(div().flex_1().min_w_0().child(content))
        };
        let preset_button = |id: &'static str, text: &'static str, which: KdfPreset| {
            Button::new(id)
                .small()
                .label(text)
                .when(self.preset == which, |button| button.primary().icon(icon(Ph::Check)))
                .on_click(cx.listener(move |this, _, window, cx| this.set_preset(which, window, cx)))
        };
        let kind_button = |id: &'static str, text: &'static str, which: KdfKind| {
            Button::new(id)
                .small()
                .label(text)
                .selected(self.kind == which)
                .on_click(cx.listener(move |this, _, _, cx| this.set_kind(which, cx)))
        };
        let custom = self.preset == KdfPreset::Custom;
        let argon = self.kind != KdfKind::Aes;
        let summary = match self.kdf(cx) {
            Ok(KdfSettings::AesKdf { rounds }) => format!("AES-KDF, {rounds} rounds"),
            Ok(KdfSettings::Argon2d {
                iterations,
                memory_kib,
                parallelism,
            }) => format!(
                "Argon2d, {iterations} iterations, {} MiB, {parallelism} threads",
                memory_kib / 1024
            ),
            Ok(KdfSettings::Argon2id {
                iterations,
                memory_kib,
                parallelism,
            }) => format!(
                "Argon2id, {iterations} iterations, {} MiB, {parallelism} threads",
                memory_kib / 1024
            ),
            Err(message) => message,
        };

        v_flex()
            .w_full()
            .gap_3()
            .child(row("Name", Input::new(&self.name).into_any_element()))
            .child(row("Description", Input::new(&self.description).into_any_element()))
            .child(row(
                "Recycle bin",
                Switch::new("settings-recycle-bin")
                    .checked(self.recycle_bin)
                    .label("Deleted entries go to the recycle bin")
                    .on_click(cx.listener(|this, on: &bool, _, cx| this.set_recycle_bin(*on, cx)))
                    .into_any_element(),
            ))
            .child(row(
                "History: items",
                Input::new(&self.history_items).into_any_element(),
            ))
            .child(row("History: MiB", Input::new(&self.history_size).into_any_element()))
            .child(hint(
                "Older versions of an entry are kept up to these limits per entry. Leave a field empty for no limit.",
                cx,
            ))
            .child(row(
                "Key derivation",
                h_flex()
                    .gap_1()
                    .child(preset_button("kdf-standard", "Standard", KdfPreset::Standard))
                    .child(preset_button("kdf-strong", "Strong", KdfPreset::Strong))
                    .child(preset_button("kdf-custom", "Custom", KdfPreset::Custom))
                    .into_any_element(),
            ))
            .when(custom, |el| {
                el.child(row(
                    "Function",
                    h_flex()
                        .gap_1()
                        .child(kind_button("kdf-argon2d", "Argon2d", KdfKind::Argon2d))
                        .child(kind_button("kdf-argon2id", "Argon2id", KdfKind::Argon2id))
                        .child(kind_button("kdf-aes", "AES-KDF", KdfKind::Aes))
                        .into_any_element(),
                ))
                .child(row(
                    if argon { "Iterations" } else { "Rounds" },
                    Input::new(&self.iterations).into_any_element(),
                ))
                .when(argon, |el| {
                    el.child(row("Memory (MiB)", Input::new(&self.memory).into_any_element()))
                        .child(row("Parallelism", Input::new(&self.parallelism).into_any_element()))
                })
            })
            .child(hint(summary, cx))
            .children(self.warnings(cx).into_iter().map(|warning| {
                let (title, advice) = warning_text(warning);
                h_flex()
                    .gap_2()
                    .items_start()
                    .child(icon_sm(Ph::Warning, warning_color).flex_none())
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w_0()
                            .child(
                                div()
                                    .text_sm()
                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                    .text_color(warning_color)
                                    .child(title),
                            )
                            .child(div().text_sm().text_color(body_color).child(advice)),
                    )
            }))
            .child(
                h_flex()
                    .gap_2()
                    .items_center()
                    .child(
                        Button::new("kdf-measure")
                            .small()
                            .icon(icon(Ph::Clock))
                            .label("Measure")
                            .disabled(self.estimate == Estimate::Measuring)
                            .on_click(cx.listener(|this, _, _, cx| this.measure(cx))),
                    )
                    .child(
                        div()
                            .text_sm()
                            .text_color(muted)
                            .child(describe_estimate(self.estimate)),
                    ),
            )
            .child(hint(
                "A slower key derivation makes guessing the master password harder, and unlocking slower. \
                 It applies when you save; other apps need Argon2 support to open the file.",
                cx,
            ))
            .child(
                v_flex()
                    .gap_2()
                    .pt_2()
                    .border_t_1()
                    .border_color(cx.theme().border)
                    .child(
                        div()
                            .text_sm()
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .child("App preferences (not stored in the vault)"),
                    )
                    .child(
                        Switch::new("settings-backup")
                            .checked(self.backup_before_save)
                            .label("Keep a backup when saving")
                            .on_click(cx.listener(|this, on: &bool, _, cx| this.set_backup_before_save(*on, cx))),
                    )
                    .child(hint(
                        "Before a save replaces the vault, the old file is kept beside it as <name>.old.kdbx. \
                         It is still encrypted.",
                        cx,
                    )),
            )
    }
}
