//! Pattern checks on already separated words. Findings hold no input text.
// @see docs/specs/410-agent-tools/spec.md [FR-2] [FR-4]
// @see docs/specs/410-agent-tools/design.md [DES-COMMAND]

/// A pattern that carries a literal or invokes a credential helper directly.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    AuthorizationHeader,
    UrlPassword,
    SecretAssignment,
    PasswordFlag,
    Token,
    GitHelper,
}

/// The one-based argument number includes the program name.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Finding {
    pub kind: Kind,
    pub argument: usize,
}

fn variable(name: &str) -> bool {
    let mut bytes = name.bytes();
    bytes.next().is_some_and(|b| b.is_ascii_alphabetic() || b == b'_')
        && bytes.all(|b| b.is_ascii_alphanumeric() || b == b'_')
}

/// Only a whole variable reference exempts a value. A prefix or fallback can
/// itself contain a credential.
fn literal(value: &str) -> bool {
    let value = value.trim();
    if let Some(name) = value.strip_prefix('$') {
        return !variable(name.strip_prefix('{').and_then(|s| s.strip_suffix('}')).unwrap_or(name));
    }
    !value.is_empty()
}

fn secret_name(name: &str) -> bool {
    const NAMES: &[&str] = &["PASSWORD", "PASSWD", "SECRET", "TOKEN", "KEY", "APIKEY"];
    let suffix = name.rsplit('_').next().unwrap_or_default();
    variable(name) && NAMES.iter().any(|pattern| suffix.eq_ignore_ascii_case(pattern))
}

fn url_password(word: &str) -> bool {
    let Some((_, rest)) = word.split_once("://") else {
        return false;
    };
    let authority = rest.split(['/', '?', '#']).next().unwrap_or_default();
    authority
        .rsplit_once('@')
        .and_then(|(user, _)| user.split_once(':'))
        .is_some_and(|(_, pass)| literal(pass))
}

fn header(word: &str) -> bool {
    let word = word
        .strip_prefix("--header=")
        .or_else(|| word.strip_prefix("-H"))
        .unwrap_or(word);
    let Some((name, value)) = word.split_once(':') else {
        return false;
    };
    if !name.trim().eq_ignore_ascii_case("authorization") && !name.trim().eq_ignore_ascii_case("proxy-authorization") {
        return false;
    }
    let mut fields = value.split_ascii_whitespace();
    fields.next().is_some_and(|scheme| {
        ["bearer", "basic", "token"]
            .iter()
            .any(|s| scheme.eq_ignore_ascii_case(s))
    }) && fields.next().is_some_and(literal)
}

fn token(word: &str) -> bool {
    const PREFIXES: &[&str] = &["ghp_", "gho_", "ghs_", "github_pat_", "glpat-", "sk-", "xoxb-", "xoxp-"];
    word.split(|c: char| !c.is_ascii_alphanumeric() && c != '_' && c != '-')
        .any(|part| {
            PREFIXES
                .iter()
                .any(|p| part.strip_prefix(p).is_some_and(|v| v.len() >= 16))
        })
}

fn program(word: &str) -> &str {
    word.rsplit('/').next().unwrap_or_default()
}

// @see docs/specs/410-agent-tools/spec.md [FR-2] [FR-4]
// @see docs/specs/410-agent-tools/design.md [DES-COMMAND]
/// Return only the first finding. This check neither resolves variables nor runs commands.
pub fn find(words: &[&str]) -> Option<Finding> {
    let command = words.iter().position(|word| {
        !word.split_once('=').is_some_and(|(name, _)| variable(name))
            && !matches!(program(word), "env" | "exec" | "command")
    });
    let exe = command.map_or("", |i| program(words[i]));
    // AUTH takes either a password alone or a username and password.
    let redis_password = command.is_some_and(|i| {
        exe == "redis-cli" && matches!(words.len() - i, 3 | 4) && words[i + 1].eq_ignore_ascii_case("auth")
    });
    for (index, word) in words.iter().copied().enumerate() {
        let next = words.get(index + 1).copied();
        let here = |kind| {
            Some(Finding {
                kind,
                argument: index + 1,
            })
        };
        if command == Some(index)
            && ((exe == "oxidevault-cli" && next == Some("git-credential")) || exe == "git-credential-oxidevault")
        {
            return here(Kind::GitHelper);
        }
        if header(word) {
            return here(Kind::AuthorizationHeader);
        }
        if url_password(word) {
            return here(Kind::UrlPassword);
        }
        if let Some((name, value)) = word.split_once('=')
            && secret_name(name)
            && literal(value)
        {
            return here(Kind::SecretAssignment);
        }
        let (flag, inline) = word.split_once('=').map_or((word, None), |(k, v)| (k, Some(v)));
        let password_flag = matches!(
            flag,
            "--password" | "--passwd" | "--token" | "--access-token" | "--api-key" | "--secret" | "--client-secret"
        ) || matches!((exe, flag), ("sshpass", "-p") | ("redis-cli", "-a"));
        let value = inline.or(next);
        let curl_user = exe == "curl"
            && matches!(flag, "-u" | "--user")
            && value
                .and_then(|v| v.split_once(':'))
                .is_some_and(|(_, password)| literal(password));
        if curl_user || (password_flag && value.is_some_and(literal)) {
            return Some(Finding {
                kind: Kind::PasswordFlag,
                argument: index + if inline.is_some() { 1 } else { 2 },
            });
        }
        if (exe == "mysql" && word.strip_prefix("-p").is_some_and(literal))
            || (redis_password && next.is_none() && literal(word))
        {
            return here(Kind::PasswordFlag);
        }
        if token(word) {
            return here(Kind::Token);
        }
    }
    None
}

// @see docs/specs/410-agent-tools/spec.md [FR-2] [FR-4]
// @see docs/specs/410-agent-tools/design.md [DES-COMMAND]
/// Check a text line for literal patterns. Keep only distinct categories, never
/// the matching bytes. This handles common assignments and headers, not a shell
/// or complete configuration language.
pub fn line_kinds(line: &str) -> Vec<Kind> {
    let mut kinds = Vec::new();
    let mut add = |kind| {
        if !kinds.contains(&kind) {
            kinds.push(kind);
        }
    };
    if token(line) {
        add(Kind::Token);
    }
    let mut words = line.split_ascii_whitespace().peekable();
    while let Some(word) = words.next() {
        if url_password(word) {
            add(Kind::UrlPassword);
        }
        if word.starts_with("--") {
            let next = words.peek().copied().unwrap_or_default();
            if let Some(finding) = find(&["command-name", word, next])
                && finding.kind == Kind::PasswordFlag
            {
                add(Kind::PasswordFlag);
            }
        }
    }
    for (i, _) in line.match_indices(['=', ':']) {
        let key = line[..i]
            .trim_end_matches([' ', '\t', '\'', '"'])
            .rsplit(|ch: char| !ch.is_ascii_alphanumeric() && ch != '_')
            .next()
            .unwrap_or_default();

        let rest = line[i + 1..].trim_start();
        let quoted = rest.starts_with(['\'', '"']);
        let tail = rest.trim_start_matches(['\'', '"']);
        let value = tail.split([' ', '\t', '\'', '"', ',', ';']).next().unwrap_or_default();
        let flag = !quoted && matches!(value.trim_end_matches(['}', ']']), "null" | "true" | "false");
        if secret_name(key) && literal(value) && !value.starts_with("{{") && !flag {
            add(Kind::SecretAssignment);
        }
        if key.eq_ignore_ascii_case("authorization") {
            let mut parts = tail.split_ascii_whitespace();
            if parts.next().is_some_and(|scheme| {
                ["bearer", "basic", "token"]
                    .iter()
                    .any(|s| scheme.eq_ignore_ascii_case(s))
            }) && parts
                .next()
                .is_some_and(|v| literal(v.trim_end_matches(['\'', '"', ',', '}'])))
            {
                add(Kind::AuthorizationHeader);
            }
        }
    }
    kinds
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_distinguishes_quoted_values_and_config_flags() {
        for flag in ["true", "false", "null"] {
            assert_eq!(
                line_kinds(&format!(r#"{{"PASSWORD":"{flag}"}}"#)),
                [Kind::SecretAssignment]
            );
            assert!(line_kinds(&format!(r#"{{"PASSWORD":{flag}}}"#)).is_empty());
        }
        assert!(line_kinds("TOKEN={{sample}}").is_empty());
        assert_eq!(
            line_kinds("Authorization: Bearer synthetic"),
            [Kind::AuthorizationHeader]
        );
        assert_eq!(
            line_kinds("https://user:synthetic@example.invalid"),
            [Kind::UrlPassword]
        );
    }

    #[test]
    fn assignments_require_a_secret_name_and_a_literal() {
        for word in [
            "TOKEN_COUNT=3",
            "KEYBOARD=x",
            "MONKEY=1",
            "API_KEY=$KEY",
            "PASSWORD=",
            "$TOKEN",
        ] {
            assert_eq!(find(&[word]), None);
        }
        for word in [
            "PASSWORD=example",
            "api_key=example",
            "AUTH_TOKEN=example",
            "CLIENT_SECRET=example",
        ] {
            assert_eq!(
                find(&[word]),
                Some(Finding {
                    kind: Kind::SecretAssignment,
                    argument: 1
                })
            );
        }
    }

    #[test]
    fn scoped_options_do_not_turn_every_port_into_a_password() {
        for words in [
            &["sshpass", "-p", "example"][..],
            &["redis-cli", "AUTH", "example"],
            &["mysql", "-pexample"],
        ] {
            assert_eq!(find(words).map(|f| f.kind), Some(Kind::PasswordFlag));
        }
        assert_eq!(find(&["ssh", "-p", "2222"]), None);
        assert_eq!(find(&["curl", "-H", "Authorization: Bearer $TOKEN"]), None);
        assert_eq!(find(&["curl", "https://user:$PASSWORD@example.invalid/"]), None);
    }
}
