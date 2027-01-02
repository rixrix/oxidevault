//! The account the process runs as, read from the system's user database.
// @see docs/specs/300-local-access/spec.md [FR-3]
// @see docs/specs/300-local-access/design.md [DES-WIRE]

use std::path::PathBuf;

use nix::unistd::{Uid, User, geteuid};

// @see docs/specs/300-local-access/spec.md [FR-3]
// @see docs/specs/300-local-access/design.md [DES-WIRE]
/// The home folder of the effective user, from the password database and never from the
/// environment. `None` when the lookup fails, the user is unknown or the folder is not
/// an absolute path.
#[must_use]
pub fn effective_home() -> Option<PathBuf> {
    let user = User::from_uid(Uid::effective()).ok().flatten()?;
    user.dir.is_absolute().then_some(user.dir)
}

/// The effective user id of this process.
#[must_use]
pub fn effective_uid() -> u32 {
    geteuid().as_raw()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_home_is_absolute_and_ignores_the_environment() {
        let home = effective_home().expect("the test user has a database entry");
        assert!(home.is_absolute());
        assert_eq!(effective_home(), Some(home));
    }
}
