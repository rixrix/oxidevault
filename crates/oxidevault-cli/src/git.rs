//! Git's credential stream is separate from CLI output and diagnostics.
// @see docs/specs/420-git-helper/spec.md [FR-3] [FR-4] [NFR-1]
// @see docs/specs/420-git-helper/design.md [DES-REQUEST] [DES-REPLY]
use std::io::{self, Read, Write};

use oxidevault_access::protocol::{Operation, Request, ResultBody};
use zeroize::Zeroizing;

use crate::{Failure, client};

const LIMIT: usize = 64 * 1024;

// @see docs/specs/420-git-helper/spec.md [FR-3] [NFR-1]
// @see docs/specs/420-git-helper/design.md [DES-REQUEST]
// Git may keep its end open while waiting for the answer. Do not wait for EOF.
// Use one allocation so growing a buffer cannot leave a stale copy of a field.
fn record(mut source: impl Read) -> Option<Zeroizing<Vec<u8>>> {
    let mut bytes = Zeroizing::new(vec![0; LIMIT]);
    let mut used = 0;
    while used < LIMIT {
        let n = source.read(&mut bytes[used..]).ok()?;
        if n == 0 {
            // Git closes the pipe after the last complete field.
            bytes.truncate(used);
            return bytes.ends_with(b"\n").then_some(bytes);
        }
        let from = used.saturating_sub(1);
        used += n;
        if bytes[from..used].windows(2).any(|pair| pair == b"\n\n") {
            bytes.truncate(used);
            return Some(bytes);
        }
    }
    None
}

// @see docs/specs/420-git-helper/spec.md [FR-3] [NFR-1]
// @see docs/specs/420-git-helper/design.md [DES-REQUEST]
fn parse(bytes: &[u8]) -> Option<(Operation, Option<&str>)> {
    let fields = std::str::from_utf8(bytes).ok()?.strip_suffix('\n')?;
    let input = fields.strip_suffix('\n').unwrap_or(fields);
    let (mut protocol, mut host, mut path, mut username) = (None, None, None, None);
    for line in input.split('\n') {
        let (key, value) = line.split_once('=')?;
        if key.is_empty()
            || !key.bytes().all(|b| b.is_ascii_alphanumeric() || b"[]_-".contains(&b))
            || value.chars().any(char::is_control)
        {
            return None;
        }
        let field = match key {
            "protocol" => &mut protocol,
            "host" => &mut host,
            "path" => &mut path,
            "username" => &mut username,
            "url" | "password" | "credential" => return None,
            _ => continue,
        };
        if field.replace(value).is_some() {
            return None;
        }
    }
    if protocol? != "https" {
        return None;
    }
    let host = host?;
    let op = Operation::GitCredential {
        host: host.to_ascii_lowercase(),
        path: path.map(str::to_owned),
    };
    // Validate the path with the same limits as the broker before opening a session.
    Some((Request::new("git", op).ok()?.into_operation(), username))
}

fn safe(field: &str) -> bool {
    !field.is_empty() && !field.chars().any(char::is_control)
}

// @see docs/specs/420-git-helper/spec.md [FR-3] [FR-4] [NFR-1]
// @see docs/specs/420-git-helper/design.md [DES-REPLY]
pub(super) fn helper(get: bool, out: &mut impl Write) -> Result<(), Failure> {
    let Some(bytes) = record(io::stdin().lock()) else {
        return Ok(());
    };
    if !get {
        return Ok(());
    }
    let Some((operation, requested)) = parse(&bytes) else {
        return Ok(());
    };
    if client::select_label().is_err() {
        return Ok(());
    }
    let Ok(mut desktop) = client::Client::authenticated() else {
        return Ok(());
    };
    let Ok((_, ResultBody::Credential { username, password })) = desktop.request(operation) else {
        return Ok(());
    };
    let user = username.as_ref().map(oxidevault_access::protocol::Secret::expose);
    if !safe(password.expose())
        || user.is_some_and(|u| !safe(u))
        || requested.zip(user).is_some_and(|(asked, stored)| asked != stored)
    {
        return Ok(());
    }
    if let Some(name) = user {
        writeln!(out, "username={name}").map_err(|_| Failure::transport())?;
    }
    writeln!(out, "password={}\n", password.expose()).map_err(|_| Failure::transport())
}

#[cfg(test)]
mod tests {
    use super::*;

    // @see docs/specs/420-git-helper/spec.md [FR-3] [NFR-1]
    // @see docs/specs/420-git-helper/design.md [DES-REQUEST]
    #[test]
    fn bounded_records_require_an_end_and_reject_extra_fields() {
        let header = b"protocol=https\nhost=example.test\nstate[]=";
        let mut full = header.to_vec();
        full.resize(LIMIT - 2, b'x');
        full.extend_from_slice(b"\n\n");
        assert!(record(full.as_slice()).as_deref().and_then(|s| parse(s)).is_some());
        full.insert(header.len(), b'x');
        assert!(record(full.as_slice()).is_none());
        assert!(record(b"protocol=https\nhost=example.test".as_slice()).is_none());
        assert!(parse(b"protocol=https\nhost=example.test\n\nextra=x\n\n").is_none());
        assert!(parse(b"protocol=https\nhost=example.test\nstate[]=\xff\n\n").is_none());
    }
}
