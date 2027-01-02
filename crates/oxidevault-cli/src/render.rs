//! The layout of every result the CLI prints on stdout: labelled sections, aligned
//! columns and one word for each state.
//!
//! Only [`Style::detect`] and [`fit`] inspect the terminal. The layouts
//! are plain functions of the facts they show. Only names and states reach this module:
//! no field value, entry title or credential.
//!
//! State is always a word. Colour, where it is used, repeats the word and is never the
//! only signal. CLICOLOR_FORCE explicitly requests colour even in a pipe.
// @see docs/specs/400-cli-and-terminal/spec.md [FR-4] [NFR-1]
// @see docs/specs/400-cli-and-terminal/design.md [DES-READ]
// @see docs/specs/410-agent-tools/spec.md [FR-5] [NFR-1] [NFR-2]
// @see docs/specs/410-agent-tools/design.md [DES-EXACT]

#![cfg_attr(
    not(target_os = "macos"),
    allow(
        dead_code,
        reason = "every layout is built on each platform and printed only where local access is qualified"
    )
)]

use std::env;
use std::io::{self, IsTerminal as _};

use oxidevault_access::protocol::{BindingState, ListedEnvironment, ProjectState, Release};
#[cfg(target_os = "macos")]
use oxidevault_access::protocol::{DescribedKey, KeyKind};
use oxidevault_access::status::{Access, AliasState, Desktop, Pair, StatusAlias, StatusDocument, Vault};
use oxidevault_access::template;

const INDENT: &str = "  ";
/// A label and its gap: values start in the same column in every section.
const LABEL: usize = 15;

/// How output is dressed. Both choices follow stdout alone, because a result goes there.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct Style {
    pub(crate) color: bool,
    /// `--json` is indented on a terminal and one line otherwise.
    pub(crate) pretty: bool,
}

impl Style {
    pub(crate) fn detect() -> Self {
        let terminal = io::stdout().is_terminal();
        let mut style = Self::resolve(
            terminal,
            env::var_os("NO_COLOR").is_some_and(|v| !v.is_empty()),
            env::var("TERM").is_ok_and(|term| term == "dumb"),
        );
        let forced = env::var_os("CLICOLOR_FORCE").is_some_and(|v| !v.is_empty() && v != "0");
        style.color = forced || (style.color && !env::var_os("CLICOLOR").is_some_and(|v| v == "0"));
        style
    }

    /// Colour only on a terminal, never when `NO_COLOR` is set, never for a dumb terminal.
    pub(crate) fn resolve(terminal: bool, no_color: bool, dumb: bool) -> Self {
        Self {
            color: terminal && !no_color && !dumb,
            pretty: terminal,
        }
    }
}

use oxidevault_access::view::{Cell, Columns, Tone, cell, plain};

/// `label  value` rows with the value column shared by every section.
fn facts(rows: &[(&str, Cell)], color: bool) -> String {
    let mut text = String::new();
    for (label, value) in rows {
        text.push_str(INDENT);
        text.push_str(label);
        text.push_str(&" ".repeat(LABEL.saturating_sub(label.chars().count()).max(1)));
        text.push_str(&value.painted(color));
        text.push('\n');
    }
    text
}

/// Blocks are separated by one blank line, and the output starts with one.
fn blocks(parts: impl IntoIterator<Item = String>) -> String {
    let mut text = String::new();
    for part in parts.into_iter().filter(|part| !part.is_empty()) {
        text.push('\n');
        text.push_str(&part);
    }
    fit(text)
}

/// A folder under the home folder is written `~/...`.
pub(crate) fn tilde(path: &str, home: Option<&str>) -> String {
    match home.filter(|home| !home.is_empty() && *home != "/") {
        Some(home) if path == home => "~".to_owned(),
        Some(home) => path
            .strip_prefix(home)
            .and_then(|rest| rest.strip_prefix('/'))
            .map_or_else(|| path.to_owned(), |rest| format!("~/{rest}")),
        None => path.to_owned(),
    }
}

fn alias_cell(state: AliasState) -> Cell {
    match state {
        AliasState::Ready => cell("ready", Tone::Good),
        AliasState::Missing => cell("not bound", Tone::Bad),
        AliasState::Unchecked => cell("not checked", Tone::Quiet),
    }
}

fn desktop_cell(desktop: Desktop) -> Cell {
    match desktop {
        Desktop::Reachable => cell("reachable", Tone::Good),
        Desktop::Unreachable => cell("not reachable", Tone::Bad),
    }
}

fn access_cell(access: Access) -> Cell {
    match access {
        Access::Enabled => cell("on", Tone::Good),
        Access::Disabled => cell("off", Tone::Bad),
        Access::Suspended => cell("suspended", Tone::Bad),
        Access::Unknown => cell("unknown", Tone::Quiet),
    }
}

fn vault_cell(vault: Vault) -> Cell {
    match vault {
        Vault::Unlocked => cell("unlocked", Tone::Good),
        Vault::Locked => cell("locked", Tone::Bad),
        Vault::Unknown => cell("unknown", Tone::Quiet),
    }
}

fn pair_cell(pair: Pair, label: Option<&str>) -> Cell {
    match (pair, label) {
        (Pair::Paired, Some(label)) => cell(format!("paired as \"{label}\""), Tone::Good),
        (Pair::Paired, None) => cell("paired", Tone::Good),
        (Pair::Unpaired, _) => cell("not paired", Tone::Bad),
        (Pair::Unknown, _) => cell("unknown", Tone::Quiet),
    }
}

/// The environment and the template file that defines it.
fn environment_cell(environment: Option<&str>) -> Cell {
    let file = template::file_name(environment).unwrap_or_default();
    plain(format!("{}  ({file})", environment.unwrap_or("default")))
}

fn connection(doc: &StatusDocument, label: Option<&str>, color: bool) -> String {
    facts(
        &[
            ("Desktop", desktop_cell(doc.desktop)),
            ("Local access", access_cell(doc.access)),
            ("Vault", vault_cell(doc.vault)),
            ("This terminal", pair_cell(doc.pair, label)),
        ],
        color,
    )
}

fn alias_rows(aliases: &[StatusAlias]) -> Vec<Vec<Cell>> {
    aliases
        .iter()
        .map(|alias| vec![plain(&alias.name), plain(&alias.key), alias_cell(alias.state)])
        .collect()
}

/// `2 of 3 ready.`, or the words for no declaration.
fn summary(aliases: &[StatusAlias]) -> String {
    if aliases.is_empty() {
        return format!("{INDENT}No alias is declared.\n");
    }
    let ready = aliases.iter().filter(|alias| alias.state == AliasState::Ready).count();
    format!("{INDENT}{ready} of {} ready.\n", aliases.len())
}

/// The alias table, or one line that says nothing was asked.
fn alias_block(aliases: &[StatusAlias], unchecked_note: &str, list_unchecked: bool, color: bool) -> Vec<String> {
    if aliases.is_empty() {
        return vec![facts(&[("Aliases", plain("none declared"))], color)];
    }
    let unchecked = aliases.iter().all(|alias| alias.state == AliasState::Unchecked);
    if unchecked && !list_unchecked {
        let count = aliases.len();
        return vec![facts(
            &[(
                "Aliases",
                cell(format!("{count} declared, not checked{unchecked_note}"), Tone::Quiet),
            )],
            color,
        )];
    }
    let rows = alias_rows(aliases);
    let columns = Columns::new(&["Alias", "Key", "State"], &rows, LABEL, 2);
    let mut table = columns.header();
    for row in &rows {
        table.push_str(&columns.line(row, color));
    }
    let closing = if unchecked {
        format!("{INDENT}{} declared, not checked{unchecked_note}.\n", aliases.len())
    } else {
        summary(aliases)
    };
    vec![table, closing]
}

/// `status`: the connection, the project and each alias.
pub(crate) fn status_text(doc: &StatusDocument, label: Option<&str>, home: Option<&str>, color: bool) -> String {
    let project = facts(
        &[
            ("Project", plain(tilde(&doc.project, home))),
            ("Environment", environment_cell(doc.environment.as_deref())),
        ],
        color,
    );
    let mut parts = vec![connection(doc, label, color), project];
    parts.extend(alias_block(&doc.aliases, "", false, color));
    blocks(parts)
}

/// `status --all`: one table over every environment of the folder. The connection is
/// shown only when the desktop could not answer for the aliases.
pub(crate) fn all_text(doc: &StatusDocument, label: Option<&str>, home: Option<&str>, color: bool) -> String {
    let environments = doc.environments.as_deref().unwrap_or_default();
    let rows: Vec<Vec<Cell>> = environments
        .iter()
        .flat_map(|each| {
            let name = each.environment.as_deref().unwrap_or("default").to_owned();
            each.aliases.iter().map(move |alias| {
                vec![
                    plain(&name),
                    plain(&alias.name),
                    plain(&alias.key),
                    alias_cell(alias.state),
                ]
            })
        })
        .collect();
    let states: Vec<AliasState> = environments
        .iter()
        .flat_map(|each| each.aliases.iter().map(|alias| alias.state))
        .collect();
    let asked = states.iter().any(|state| *state != AliasState::Unchecked);
    let mut parts = Vec::new();
    if !asked {
        parts.push(connection(doc, label, color));
    }
    parts.push(facts(&[("Project", plain(tilde(&doc.project, home)))], color));
    if rows.is_empty() {
        parts.push(facts(&[("Aliases", plain("none declared"))], color));
    } else {
        let columns = Columns::new(&["Environment", "Alias", "Key", "State"], &rows, LABEL, 2);
        let mut table = columns.header();
        for row in &rows {
            table.push_str(&columns.line(row, color));
        }
        parts.push(table);
        parts.push(if asked {
            let ready = states.iter().filter(|state| **state == AliasState::Ready).count();
            format!("{INDENT}{ready} of {} ready.\n", states.len())
        } else {
            facts(
                &[(
                    "Aliases",
                    cell(format!("{} declared, not checked", states.len()), Tone::Quiet),
                )],
                color,
            )
        });
    }
    blocks(parts)
}

/// `check`: the template result, then the aliases. `reason` says why nothing was asked.
pub(crate) fn check_text(doc: &StatusDocument, environment: Option<&str>, reason: Option<&str>, color: bool) -> String {
    let template = facts(
        &[
            ("Template", cell("valid", Tone::Good)),
            ("Environment", environment_cell(environment)),
        ],
        color,
    );
    let note = reason.map_or_else(String::new, |reason| format!(" ({reason})"));
    let mut parts = vec![template];
    parts.extend(alias_block(&doc.aliases, &note, true, color));
    blocks(parts)
}

/// The top of `setup`'s output. Its alias rows follow one at a time, so every width is
/// fixed from the declarations before the first row.
pub(crate) struct SetupTable {
    columns: Columns,
    color: bool,
}

impl SetupTable {
    pub(crate) fn new(aliases: &[(String, String)], color: bool) -> Self {
        let rows: Vec<Vec<Cell>> = aliases
            .iter()
            .map(|(alias, key)| vec![plain(alias), plain(key), cell("not bound", Tone::Bad)])
            .collect();
        Self {
            columns: Columns::new(&["Alias", "Key", "State"], &rows, LABEL, 2),
            color,
        }
    }

    /// The sections before the first alias row.
    #[allow(clippy::too_many_arguments, reason = "each argument is one printed fact")]
    pub(crate) fn top(
        &self,
        label: Option<&str>,
        project: &str,
        environment: Option<&str>,
        home: Option<&str>,
        declared: usize,
    ) -> String {
        let mut parts = vec![
            facts(&[("This terminal", pair_cell(Pair::Paired, label))], self.color),
            facts(
                &[
                    ("Project", plain(tilde(project, home))),
                    ("Environment", environment_cell(environment)),
                ],
                self.color,
            ),
        ];
        if declared == 0 {
            parts.push(facts(&[("Aliases", plain("none declared"))], self.color));
            return blocks(parts);
        }
        let mut text = blocks(parts);
        text.push('\n');
        text.push_str(&fit(self.columns.header()));
        text
    }

    pub(crate) fn ready_row(&self, alias: &str, key: &str) -> String {
        fit(self
            .columns
            .line(&[plain(alias), plain(key), cell("ready", Tone::Good)], self.color))
    }

    /// The end of a finished `setup`: the count and the command to try.
    pub(crate) fn finish(&self, declared: usize, command: &str) -> String {
        let mut parts = Vec::new();
        if declared != 0 {
            parts.push(format!("{INDENT}{declared} of {declared} ready.\n"));
        }
        parts.push(facts(&[("Try", plain(command))], self.color));
        blocks(parts)
    }
}

/// The `projects` table.
pub(crate) fn projects_text(rows: &[ListedEnvironment], home: Option<&str>, color: bool) -> String {
    if rows.is_empty() {
        return blocks([format!("{INDENT}No project is bound in the open vault.\n")]);
    }
    let cells: Vec<Vec<Cell>> = rows
        .iter()
        .map(|row| {
            let ready = row
                .aliases
                .iter()
                .filter(|alias| alias.state == BindingState::Ready)
                .count();
            let total = row.aliases.len();
            let (count, state) = match row.state {
                ProjectState::Active if ready == total => (format!("{ready} of {total}"), cell("ready", Tone::Good)),
                ProjectState::Active => (
                    format!("{ready} of {total}"),
                    cell(format!("{} not bound", total - ready), Tone::Bad),
                ),
                ProjectState::Paused => (format!("{ready} of {total}"), cell("paused", Tone::Bad)),
                ProjectState::Unreadable => ("-".to_owned(), cell("unreadable", Tone::Bad)),
            };
            vec![
                plain(tilde(&row.project, home)),
                plain(row.environment.as_deref().unwrap_or("default")),
                plain(count),
                state,
            ]
        })
        .collect();
    let columns = Columns::new(&["Project", "Environment", "Aliases", "State"], &cells, 0, 3);
    let mut table = columns.header();
    for row in &cells {
        table.push_str(&columns.line(row, color));
    }
    blocks([table])
}

/// `describe`: one row for each key. A literal shows its kind and never its text.
#[cfg(target_os = "macos")]
pub(crate) fn describe_text(keys: &[DescribedKey], color: bool) -> String {
    if keys.is_empty() {
        return blocks([format!("{INDENT}The template has no key.\n")]);
    }
    let rows: Vec<Vec<Cell>> = keys
        .iter()
        .map(|key| {
            let kind = match key.kind {
                KeyKind::Literal => "literal",
                KeyKind::Vault => "vault",
            };
            vec![
                plain(&key.name),
                plain(kind),
                plain(key.alias.as_deref().unwrap_or("-")),
                alias_cell(key.state.into()),
                plain(key.purpose.as_deref().unwrap_or("-")),
            ]
        })
        .collect();
    let columns = Columns::new(&["Key", "Kind", "Alias", "State", "Purpose"], &rows, 0, 2);
    let mut table = columns.header();
    for row in &rows {
        table.push_str(&columns.line(row, color));
    }
    blocks([table])
}

/// `diagnose`: one row for each check, then a closing line when none failed.
#[cfg(target_os = "macos")]
pub(crate) fn diagnose_text(rows: &[(&str, Cell)], passed: bool, color: bool) -> String {
    let mut text = format!("OxideVault diagnose\n{}", facts(rows, color));
    if passed {
        text.push_str("All checks passed.\n");
    }
    blocks([text])
}

// @see docs/specs/400-cli-and-terminal/spec.md [FR-4] [NFR-1]
// @see docs/specs/400-cli-and-terminal/design.md [DES-READ]
/// One `--json` document: indented on a terminal, one line otherwise. A line feed ends it.
pub(crate) fn status_json(doc: &StatusDocument, pretty: bool) -> String {
    let text = if pretty {
        serde_json::to_string_pretty(doc)
    } else {
        serde_json::to_string(doc)
    };
    // The document holds strings, booleans and lists only, so serializing cannot fail.
    let mut text = text.unwrap_or_default();
    text.push('\n');
    text
}

pub(crate) fn value_json(value: &serde_json::Value, pretty: bool) -> String {
    let text = if pretty {
        serde_json::to_string_pretty(value)
    } else {
        serde_json::to_string(value)
    };
    let mut text = text.unwrap_or_default();
    text.push('\n');
    text
}

/// What `run` says on stderr once the desktop has answered. `time` writes a Unix time as
/// the local clock time. No value, and no argument of the command, is named.
pub(crate) fn release_line(release: Release, program: &str, time: impl Fn(u64) -> String) -> String {
    let program = oxidevault_access::sanitize::single_line(program);
    match release {
        Release::Approved => format!("Approved. Running {program}"),
        Release::Granted {
            expires_at,
            used,
            use_limit,
        } => format!(
            "Covered by a grant until {} (use {used} of {use_limit}). Running {program}",
            time(expires_at)
        ),
    }
}

pub(crate) fn fit(text: String) -> String {
    if !io::stdout().is_terminal() {
        return text;
    }
    let width = terminal_size::terminal_size_of(io::stdout()).map_or(80, |(w, _)| usize::from(w.0));
    oxidevault_access::view::wrap(&text, width)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn colour_needs_a_terminal_and_no_opt_out() {
        assert!(Style::resolve(true, false, false).color);
        assert!(!Style::resolve(false, false, false).color);
        assert!(!Style::resolve(true, true, false).color);
        assert!(!Style::resolve(true, false, true).color);
        assert!(Style::resolve(true, true, false).pretty);
        assert!(!Style::resolve(false, false, false).pretty);
    }

    #[test]
    fn a_painted_cell_keeps_its_word_and_its_width() {
        let state = cell("not bound", Tone::Bad);
        assert_eq!(state.painted(false), "not bound");
        assert_eq!(state.painted(true), "\u{1b}[31mnot bound\u{1b}[0m");
        let row = vec![state, plain("x")];
        let columns = Columns::new(&["A", "B"], std::slice::from_ref(&row), 0, 2);
        // The padding counts the word, not the colour codes.
        assert_eq!(columns.line(&row, true), "  \u{1b}[31mnot bound\u{1b}[0m  x\n");
    }

    #[test]
    fn the_home_folder_is_written_as_a_tilde() {
        assert_eq!(tilde("/h/dev/app", Some("/h/dev")), "~/app");
        assert_eq!(tilde("/h/dev", Some("/h/dev")), "~");
        assert_eq!(tilde("/h/developer/app", Some("/h/dev")), "/h/developer/app");
        assert_eq!(tilde("/x/app", None), "/x/app");
        assert_eq!(tilde("/x/app", Some("/")), "/x/app");
    }

    #[test]
    fn a_grant_line_names_the_end_and_the_use() {
        let at = |secs: u64| format!("t{secs}");
        assert_eq!(
            release_line(Release::Approved, "/bin/pwd", at),
            "Approved. Running /bin/pwd"
        );
        let granted = Release::Granted {
            expires_at: 7,
            used: 8,
            use_limit: 100,
        };
        assert_eq!(
            release_line(granted, "/bin/pwd", at),
            "Covered by a grant until t7 (use 8 of 100). Running /bin/pwd"
        );
    }
}

#[cfg(test)]
mod terminal_tests {
    use super::*;
    #[test]
    fn display_columns_ignore_controls_and_account_for_wide_characters() {
        let rows = vec![vec![plain("東"), plain("a")], vec![plain("xx"), plain("b")]];
        let cols = Columns::new(&["A", "B"], &rows, 0, 1);
        assert_eq!(cols.line(&rows[0], false), "  東 a\n");
        assert_eq!(plain("\x1b[31mred\x1b[0m\r\u{9b}2J").painted(false), "red");
    }
}

/// Only fixed words and the argument number reach either output format.
pub(crate) fn command_check(outcome: crate::command_check::Outcome, json: bool) -> String {
    use crate::command_check::Outcome;

    const NEXT: &str = "Remove inline credentials and use oxidevault-cli run with a bound environment variable.";
    const RETRY: &str = "Check one simple UTF-8 command via stdin. Use oxidevault-cli run for bound values.";
    match outcome {
        Outcome::Clean if json => r#"{"status":"clean"}"#.into(),
        Outcome::Clean => "No recognised credential pattern found.".into(),
        Outcome::Uncheckable if json => serde_json::json!({"status":"uncheckable","next_step":RETRY}).to_string(),
        Outcome::Uncheckable => format!("Command could not be checked. {RETRY}"),
        Outcome::Found(finding) => {
            let kind = kind_name(finding.kind);
            let argument = finding.argument;
            if json {
                serde_json::json!({"status":"finding","kind":kind,"argument":argument,"next_step":NEXT}).to_string()
            } else {
                format!("Found {kind} at argument {argument}. {NEXT}")
            }
        }
    }
}

pub(crate) fn kind_name(kind: oxidevault_access::matchers::Kind) -> &'static str {
    use oxidevault_access::matchers::Kind;
    match kind {
        Kind::AuthorizationHeader => "authorization_header",
        Kind::UrlPassword => "url_password",
        Kind::SecretAssignment => "secret_assignment",
        Kind::PasswordFlag => "password_flag",
        Kind::Token => "token",
        Kind::GitHelper => "git_helper",
    }
}

// @see docs/specs/410-agent-tools/spec.md [FR-5] [NFR-1] [NFR-2]
// @see docs/specs/410-agent-tools/design.md [DES-EXACT]
/// Show only coverage. Even a skipped filename can contain sensitive text.
pub(crate) fn scan_receipt(examined: u32, skipped: usize, excluded: usize, not_compared: bool, json: bool) -> String {
    if json {
        return serde_json::json!({
            "examined": examined,
            "skipped": skipped,
            "excluded": excluded,
            "not_compared": not_compared,
        })
        .to_string();
    }
    let mut text = format!("{examined} examined, {skipped} skipped, {excluded} excluded. See the desktop for results.");
    if skipped > 0 || excluded > 0 {
        text.push_str("\nCoverage is incomplete. Exclusions include links and special files.");
    }
    if not_compared {
        text.push_str("\nValues shorter than 20 bytes were omitted.");
    }
    fit(text)
}
