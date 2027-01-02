//! Non-exiting command parser. Keep child arguments outside all CLI parsing.
// @see docs/specs/400-cli-and-terminal/spec.md [FR-1] [FR-2] [NFR-1]
// @see docs/specs/400-cli-and-terminal/design.md [DES-OVR]
// @see docs/specs/410-agent-tools/spec.md [FR-6] [NFR-1]
// @see docs/specs/410-agent-tools/design.md [DES-LOOKUP]
use std::ffi::OsString;
use std::io::Write;

use clap::error::{ContextKind, ContextValue};
use clap::{Arg, ArgAction, Command as Parser};
use clap_complete::Shell;
use oxidevault_access::template;

use super::{Asked, Command, Failure, Scope, Topic, agent, guide};

/// Build the scope from an optional `--env` name. The name is checked here, while the
/// arguments are parsed, so an invalid one never reaches a path, a file or a socket.
fn scope(environment: Option<&OsString>) -> Result<Scope, Failure> {
    let invalid = || Failure::input("invalid environment name").with_next(guide::environment_rule());
    let environment = match environment {
        None => None,
        Some(name) => Some(name.to_str().ok_or_else(invalid)?.to_owned()),
    };
    let file = template::file_name(environment.as_deref()).ok_or_else(invalid)?;
    Ok(Scope { environment, file })
}

fn parser() -> Parser {
    let flag = |name| Arg::new(name).long(name).action(ArgAction::SetTrue);
    let env = || {
        Arg::new("env")
            .long("env")
            .allow_hyphen_values(true)
            .value_parser(clap::value_parser!(OsString))
    };
    Parser::new("oxidevault-cli")
        .disable_help_subcommand(true)
        .version(env!("CARGO_PKG_VERSION"))
        .subcommand(Parser::new("check").arg(env()).arg(flag("offline")))
        .subcommand(
            Parser::new("status")
                .arg(env())
                .arg(flag("json"))
                .arg(flag("all").conflicts_with("env")),
        )
        .subcommand(
            Parser::new("git-credential")
                .arg(
                    Arg::new("action")
                        .required(true)
                        .value_parser(["get", "store", "erase", "setup"]),
                )
                .arg(Arg::new("host")),
        )
        .subcommand(
            Parser::new("diagnose")
                .arg(Arg::new("git").long("git").conflicts_with_all(["json", "skill-build"]))
                .visible_alias("doctor")
                .arg(flag("json"))
                .arg(Arg::new("skill-build").long("skill-build")),
        )
        .subcommand(Parser::new("describe").arg(env()).arg(flag("json")))
        .subcommand(
            Parser::new("scan")
                .arg(flag("exact").conflicts_with_all(["command", "home"]))
                .arg(env().requires("exact").conflicts_with_all(["command", "home"]))
                .arg(flag("command").conflicts_with("home"))
                .arg(flag("home"))
                .arg(flag("json")),
        )
        .subcommand(Parser::new("projects").arg(flag("json")))
        .subcommand(Parser::new("setup").arg(env()))
        .subcommand(Parser::new("pair").arg(flag("agent")))
        .subcommand(Parser::new("watch"))
        .subcommand(
            Parser::new("run")
                .arg(env())
                .arg(flag("mask").conflicts_with("no-mask"))
                .arg(flag("no-mask")),
        )
        .subcommand(
            Parser::new("completions").arg(Arg::new("shell").required(true).value_parser(["bash", "zsh", "fish"])),
        )
        .subcommand(
            Parser::new("agent")
                .subcommand_required(true)
                .subcommand(Parser::new("show").arg(Arg::new("text").required(true).value_parser(agent::Text::NAMES)))
                .subcommand(
                    Parser::new("workflow-status")
                        .arg(Arg::new("binding").long("binding").required(true))
                        .arg(Arg::new("ref").long("ref").required(true)),
                ),
        )
}

pub(super) fn completions(shell: Shell, out: &mut impl Write) -> Result<(), Failure> {
    let mut script = Vec::new();
    // Hook input is handled before ordinary argument parsing, including --help.
    let mut commands = parser().mut_subcommand("scan", |scan| {
        scan.arg(
            Arg::new("hook")
                .long("hook")
                .value_parser(super::hook::HOSTS)
                .conflicts_with_all(["command", "json"]),
        )
    });
    clap_complete::generate(shell, &mut commands, "oxidevault-cli", &mut script);
    out.write_all(&script).map_err(|_| Failure::transport())
}

// Never forward clap's formatted error. It can include a value supplied by the caller.
fn usage(topic: Topic, error: &clap::Error) -> Failure {
    // Even an apparent option name can be a piece of the command pasted by mistake.
    if matches!(topic, Topic::Git) {
        return Failure::usage(topic, "invalid Git credential operation");
    }
    if matches!(topic, Topic::Scan) {
        return Failure::usage(topic, "choose one scan mode. Only --exact accepts --env");
    }
    let mut message = String::from("invalid command or options");
    for key in [ContextKind::InvalidArg, ContextKind::InvalidSubcommand] {
        if let Some(ContextValue::String(name)) = error.get(key) {
            let name = name.split(['=', ' ']).next().unwrap_or_default();
            if name.starts_with("--")
                && name.len() <= 48
                && name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
            {
                message = format!("invalid or repeated option or command: {name}");
            }
        }
    }
    for key in [ContextKind::SuggestedArg, ContextKind::SuggestedSubcommand] {
        let hint = match error.get(key) {
            Some(ContextValue::String(value)) => Some(value.as_str()),
            Some(ContextValue::Strings(values)) => values.last().map(String::as_str),
            _ => None,
        };
        if let Some(hint) = hint {
            message.push_str(&format!(". Did you mean {hint}?"));
        }
    }
    // Short transpositions can fall below clap's similarity threshold.
    if error.get(ContextKind::SuggestedArg).is_none()
        && let Some(ContextValue::String(arg)) = error.get(ContextKind::InvalidArg)
        && let Some(name) = arg.split('=').next().and_then(|v| v.strip_prefix("--"))
        && name.is_ascii()
        && (2..=32).contains(&name.len())
        && let Some(command) = parser().find_subcommand(topic.command().trim())
    {
        let mut bytes = name.as_bytes().to_vec();
        for i in 1..bytes.len() {
            bytes.swap(i - 1, i);
            if let Some(option) = command
                .get_arguments()
                .filter_map(Arg::get_long)
                .find(|o| o.as_bytes() == bytes)
            {
                message.push_str(&format!(". Did you mean --{option}?"));
                break;
            }
            bytes.swap(i - 1, i);
        }
    }
    Failure::usage(topic, &message)
}

// @see docs/specs/400-cli-and-terminal/spec.md [FR-1] [FR-2] [NFR-1]
// @see docs/specs/400-cli-and-terminal/design.md [DES-OVR]
// @see docs/specs/410-agent-tools/spec.md [FR-6] [NFR-1]
// @see docs/specs/410-agent-tools/design.md [DES-LOOKUP]
pub(super) fn parse(args: &[OsString]) -> Result<Command, Failure> {
    let Some((command, rest)) = args.split_first() else {
        return Err(Failure::usage(Topic::Top, "a command is required"));
    };
    let topic = match command.to_str() {
        Some("--version") if rest.is_empty() => return Ok(Command::Version),
        Some("git-credential") => Topic::Git,
        Some("check") => Topic::Check,
        Some("scan") => Topic::Scan,
        Some("status") => Topic::Status,
        Some("diagnose" | "doctor") => Topic::Diagnose,
        Some("describe") => Topic::Describe,
        Some("projects") => Topic::Projects,
        Some("setup") => Topic::Setup,
        Some("pair") => Topic::Pair,
        Some("run") => Topic::Run,
        Some("agent") if rest.first().is_some_and(|op| op == "workflow-status") => Topic::WorkflowStatus,
        Some("agent") => Topic::Agent,
        Some("watch") => Topic::Watch,
        Some("completions") => Topic::Completions,
        _ => Topic::Top,
    };
    let mut own = args;
    let mut child = &[][..];
    let mut separated = false;
    if matches!(topic, Topic::Run | Topic::Diagnose)
        && let Some(i) = args.iter().position(|v| v == "--")
    {
        own = &args[..i];
        child = &args[i + 1..];
        separated = true;
    }
    if own.iter().any(|v| v == "--help" || v == "-h") {
        return Ok(Command::Help(topic));
    }
    if matches!(topic, Topic::Run) && child.is_empty() {
        return Err(Failure::usage(topic, "run requires -- and a command"));
    }
    if matches!(topic, Topic::Diagnose) && separated && child.is_empty() {
        return Err(Failure::usage(topic, "-- needs a program after it"));
    }
    if own.iter().any(|v| v == "--") {
        return Err(Failure::usage(topic, "unexpected separator"));
    }
    let matches = parser()
        .no_binary_name(true)
        .try_get_matches_from(own)
        .map_err(|e| usage(topic, &e))?;
    let Some((name, m)) = matches.subcommand() else {
        return Err(Failure::usage(topic, "a command is required"));
    };
    let scoped = || scope(m.get_one::<OsString>("env"));
    Ok(match name {
        "check" => Command::Check {
            offline: m.get_flag("offline"),
            scope: scoped()?,
        },
        "scan" if m.get_flag("exact") => Command::ScanExact {
            scope: scoped()?,
            json: m.get_flag("json"),
        },
        "scan" if m.get_flag("command") => Command::Scan {
            json: m.get_flag("json"),
        },
        "scan" => Command::ScanFiles {
            home: m.get_flag("home"),
            json: m.get_flag("json"),
        },
        "status" => Command::Status {
            all: m.get_flag("all"),
            json: m.get_flag("json"),
            scope: scoped()?,
        },
        "git-credential" => match (
            m.get_one::<String>("action").map(String::as_str),
            m.get_one::<String>("host"),
        ) {
            (Some("setup"), Some(host)) => Command::GitConfig {
                host: host.clone(),
                setup: true,
            },
            (Some("get"), None) => Command::GitHelper { get: true },
            (Some("store" | "erase"), None) => Command::GitHelper { get: false },
            _ => return Err(Failure::usage(topic, "only setup takes a host")),
        },
        "diagnose" if m.contains_id("git") => {
            if separated {
                return Err(Failure::usage(topic, "--git takes no program"));
            }
            Command::GitConfig {
                host: m.get_one::<String>("git").cloned().unwrap_or_default(),
                setup: false,
            }
        }
        "diagnose" => Command::Diagnose {
            json: m.get_flag("json"),
            skill_build: m.get_one::<String>("skill-build").cloned(),
            // The program's own arguments change nothing that is checked.
            program: child.first().cloned(),
        },
        "describe" => Command::Describe {
            json: m.get_flag("json"),
            scope: scoped()?,
        },
        "projects" => Command::Projects {
            json: m.get_flag("json"),
        },
        "setup" => Command::Setup { scope: scoped()? },
        "pair" => Command::Pair {
            agent: m.get_flag("agent"),
        },
        "run" => Command::Run {
            scope: scoped()?,
            masking: match (m.get_flag("mask"), m.get_flag("no-mask")) {
                (true, _) => Asked::Mask,
                (_, true) => Asked::NoMask,
                _ => Asked::Default,
            },
            child: child.to_vec(),
        },
        "watch" => Command::Watch,
        "completions" => Command::Completions(match m.get_one::<String>("shell").map(String::as_str) {
            Some("bash") => Shell::Bash,
            Some("fish") => Shell::Fish,
            Some("zsh") => Shell::Zsh,
            _ => return Err(Failure::usage(topic, "choose bash, zsh or fish")),
        }),
        "agent" => {
            if let Some(show) = m.subcommand_matches("show") {
                return show
                    .get_one::<String>("text")
                    .and_then(|name| agent::Text::named(name))
                    .map(Command::AgentShow)
                    .ok_or_else(|| Failure::usage(topic, "choose skill, instructions or hooks"));
            }
            let op = m
                .subcommand_matches("workflow-status")
                .ok_or_else(|| Failure::usage(topic, "unknown agent operation"))?;
            let binding = op.get_one::<String>("binding").expect("required binding");
            let revision = op.get_one::<String>("ref").expect("required ref");
            if binding.is_empty()
                || !binding.bytes().all(|b| b == b'_' || b.is_ascii_alphanumeric())
                || binding.as_bytes()[0].is_ascii_digit()
                || revision.len() != 40
                || !revision.bytes().all(|b| b.is_ascii_hexdigit())
            {
                return Err(Failure::usage(topic, "expected a binding alias and 40-hex commit"));
            }
            Command::WorkflowStatus {
                binding: binding.clone(),
                revision: revision.to_ascii_lowercase(),
            }
        }
        _ => return Err(Failure::usage(topic, "unknown command")),
    })
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use std::os::unix::ffi::OsStringExt as _;
    #[test]
    fn child_arguments_are_opaque() {
        let args = [
            "run".into(),
            "--".into(),
            "tool".into(),
            "--help".into(),
            OsString::from_vec(vec![255]),
        ];
        let Ok(Command::Run { child, .. }) = parse(&args) else {
            panic!("expected run")
        };
        assert_eq!(child, args[2..]);
    }
}
