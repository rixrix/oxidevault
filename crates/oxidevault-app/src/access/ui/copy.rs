//! Copy actions of the local access screen.
//!
//! Every setup copy action is one [`CopyText`] value, and [`Panel::copy`] is the only place in the
//! local access module that writes to the clipboard. The text is built from a fixed command
//! and from names that were checked here: an environment name, a template key and an alias.
//! No variant holds free text, so a field value, a pairing code or a pair token has no way in.
// @see docs/specs/310-project-bindings/spec.md [FR-1] [FR-2]
// @see docs/specs/310-project-bindings/design.md [DES-OVR]

use gpui::{ClipboardItem, Context, Div};
use gpui_component::Sizable as _;
use gpui_component::button::{Button, ButtonVariants as _};
use oxidevault_access::template;

use super::{Notice, Panel, tagged};
use crate::icons::{Ph, icon};

/// The helper a user runs in a terminal.
const CLI: &str = "oxidevault-cli";

/// What a copy control places on the clipboard.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) enum CopyText {
    /// Ask the current shell where it finds the CLI.
    CheckCli,
    /// The command that pairs a terminal.
    PairCommand,
    /// A numbered terminal identity, independent of the default pairing.
    PairNumbered(usize),
    /// The command that shows a project folder to the desktop. `None` is the default template.
    SetupCommand { environment: Option<String> },
    /// The command that runs a program with a project's values.
    RunCommand { environment: Option<String> },
    /// One template line that assigns an alias to a key.
    TemplateLine { key: String, alias: String },
}

/// ` --env NAME` for a named environment. `None` when the name could not be a template name.
fn scope(environment: Option<&str>) -> Option<String> {
    match environment {
        None => Some(String::new()),
        Some(name) if template::valid_environment(name) => Some(format!(" --env {name}")),
        Some(_) => None,
    }
}

impl CopyText {
    /// The clipboard text, or `None` when a name does not have the shape of an environment,
    /// key or alias. A control is drawn only for `Some`.
    pub(crate) fn text(&self) -> Option<String> {
        match self {
            Self::CheckCli => Some(format!("command -v {CLI} || echo 'CLI missing'")),
            Self::PairCommand => Some(format!("{CLI} pair")),
            Self::PairNumbered(n) => Some(format!("OXIDEVAULT_CLIENT=terminal{n} {CLI} pair")),
            Self::SetupCommand { environment } => Some(format!("{CLI} setup{}", scope(environment.as_deref())?)),
            Self::RunCommand { environment } => {
                Some(format!("{CLI} run{} -- /bin/pwd", scope(environment.as_deref())?))
            }
            Self::TemplateLine { key, alias } => (template::valid_identifier(key) && template::valid_identifier(alias))
                .then(|| format!("{key}={{{{{alias}}}}}")),
        }
    }

    /// The notice shown after copying. It names what was copied and repeats no clipboard text.
    fn notice(&self) -> String {
        match self {
            Self::CheckCli => "Copied the CLI check.".to_owned(),
            Self::PairCommand | Self::PairNumbered(_) => "Copied the pair command.".to_owned(),
            Self::SetupCommand { .. } => "Copied the setup command.".to_owned(),
            Self::RunCommand { .. } => "Copied the run command.".to_owned(),
            Self::TemplateLine { key, alias } => format!("Copied the template line for {key} and alias {alias}."),
        }
    }

    fn tooltip(&self) -> &'static str {
        match self {
            Self::CheckCli => "Copy the CLI check",
            Self::PairCommand | Self::PairNumbered(_) => "Copy the pair command",
            Self::SetupCommand { .. } => "Copy the setup command",
            Self::RunCommand { .. } => "Copy the run command",
            Self::TemplateLine { .. } => "Copy the template line",
        }
    }
}

/// A key for an alias the template does not name: the alias in upper case.
pub(super) fn key_for(alias: &str) -> String {
    alias.to_ascii_uppercase()
}

impl Panel {
    /// Place one command or template line on the clipboard and say so.
    fn copy(&mut self, copy: &CopyText, cx: &mut Context<Self>) {
        let Some(text) = copy.text() else {
            return;
        };
        cx.write_to_clipboard(ClipboardItem::new_string(text));
        self.set_notice(
            Some(Notice {
                text: copy.notice(),
                failed: false,
            }),
            cx,
        );
    }

    /// A copy control named `copy-<name>`. Nothing is drawn when the text cannot be built.
    pub(super) fn copy_control(&self, name: &str, copy: CopyText, cx: &Context<Self>) -> Option<Div> {
        copy.text()?;
        let selector = format!("copy-{name}");
        self.copy_controls.borrow_mut().push(selector.clone());
        Some(tagged(
            selector.clone(),
            Button::new(gpui::SharedString::from(selector))
                .ghost()
                .xsmall()
                .icon(icon(Ph::Copy))
                .label("Copy")
                .tooltip(copy.tooltip())
                .on_click(cx.listener(move |panel, _, _, cx| panel.copy(&copy, cx))),
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn env(name: &str) -> Option<String> {
        Some(name.to_owned())
    }

    #[test]
    fn every_variant_builds_one_command_or_template_line() {
        let cases = [
            (
                CopyText::CheckCli,
                Some("command -v oxidevault-cli || echo 'CLI missing'"),
            ),
            (
                CopyText::PairNumbered(3),
                Some("OXIDEVAULT_CLIENT=terminal3 oxidevault-cli pair"),
            ),
            (CopyText::PairCommand, Some("oxidevault-cli pair")),
            (
                CopyText::SetupCommand { environment: None },
                Some("oxidevault-cli setup"),
            ),
            (
                CopyText::SetupCommand {
                    environment: env("staging"),
                },
                Some("oxidevault-cli setup --env staging"),
            ),
            (
                CopyText::RunCommand { environment: None },
                Some("oxidevault-cli run -- /bin/pwd"),
            ),
            (
                CopyText::RunCommand {
                    environment: env("staging"),
                },
                Some("oxidevault-cli run --env staging -- /bin/pwd"),
            ),
            (
                CopyText::TemplateLine {
                    key: "DB_PASSWORD".into(),
                    alias: "db_password".into(),
                },
                Some("DB_PASSWORD={{db_password}}"),
            ),
        ];
        for (copy, expected) in cases {
            assert_eq!(copy.text().as_deref(), expected, "{copy:?}");
        }
    }

    #[test]
    fn a_name_of_another_shape_builds_nothing() {
        // Each of these could carry text that is not a name: spaces, quotes, a value.
        let refused = [
            CopyText::SetupCommand {
                environment: env("Not Valid"),
            },
            CopyText::SetupCommand {
                environment: env("a; echo"),
            },
            CopyText::RunCommand { environment: env("") },
            CopyText::RunCommand {
                environment: env("staging -- other"),
            },
            CopyText::TemplateLine {
                key: "KEY=synthetic".into(),
                alias: "alias".into(),
            },
            CopyText::TemplateLine {
                key: "KEY".into(),
                alias: "synthetic value".into(),
            },
            CopyText::TemplateLine {
                key: "KEY".into(),
                alias: "a}}b".into(),
            },
            CopyText::TemplateLine {
                key: String::new(),
                alias: "alias".into(),
            },
        ];
        for copy in refused {
            assert_eq!(copy.text(), None, "{copy:?}");
        }
    }

    #[test]
    fn a_valid_long_key_and_alias_have_a_copyable_template_line() {
        let key = "K".repeat(129);
        let alias = "a".repeat(129);
        let line = format!("{key}={{{{{alias}}}}}");
        let parsed = template::Template::parse(&line).expect("valid template");
        assert!(parsed.aliases().contains(alias.as_str()));
        assert_eq!(CopyText::TemplateLine { key, alias }.text(), Some(line));
    }

    #[test]
    fn a_notice_names_what_was_copied_and_not_the_command() {
        let copies = [
            CopyText::PairCommand,
            CopyText::SetupCommand {
                environment: env("staging"),
            },
            CopyText::RunCommand {
                environment: env("staging"),
            },
        ];
        for copy in copies {
            let notice = copy.notice();
            assert!(notice.starts_with("Copied the "), "{notice}");
            assert!(!notice.contains("oxidevault-cli") && !notice.contains("staging"));
        }
        assert_eq!(key_for("db_password"), "DB_PASSWORD");
    }

    /// The local access sources, for checks that hold for the whole module.
    fn sources() -> Vec<(String, String)> {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src/access");
        let mut found = vec![];
        let mut folders = vec![root];
        while let Some(folder) = folders.pop() {
            for item in std::fs::read_dir(&folder).expect("source folder") {
                let path = item.expect("source item").path();
                if path.is_dir() {
                    folders.push(path);
                } else if path.extension().is_some_and(|ext| ext == "rs") {
                    let text = std::fs::read_to_string(&path).expect("source text");
                    found.push((path.display().to_string(), text));
                }
            }
        }
        found
    }

    #[test]
    fn this_file_holds_the_only_clipboard_write_of_the_module() {
        // Built from parts so this test does not count itself.
        let write = ["write_to", "_clipboard("].concat();
        let other = ["write_to", "_primary("].concat();
        let writers: Vec<_> = sources()
            .into_iter()
            .filter(|(_, text)| text.contains(&write) || text.contains(&other))
            .map(|(path, text)| (path, text.matches(&write).count()))
            .collect();
        assert_eq!(writers.len(), 1, "{writers:?}");
        assert!(writers[0].0.ends_with("ui/copy.rs") && writers[0].1 == 1, "{writers:?}");
    }
}
