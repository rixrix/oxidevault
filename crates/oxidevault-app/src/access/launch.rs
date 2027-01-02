//! Prepare and recheck the exact project inputs named in a terminal release.
// @see docs/specs/310-project-bindings/spec.md [FR-5]
// @see docs/specs/310-project-bindings/design.md [DES-RUN]

use oxidevault_access::protocol::Code;
use oxidevault_access::template::{MAX_BYTES, Template, file_name, forbidden_key, open_file};
use sha2::{Digest as _, Sha256};
use std::fs;
use std::io::Read as _;
use std::os::unix::fs::{MetadataExt as _, PermissionsExt as _};
use std::path::{Path, PathBuf};
use zeroize::Zeroizing;

use super::store::Binding;

pub(super) fn project(path: &Path) -> Result<PathBuf, Code> {
    let dir = path.canonicalize().map_err(|_| Code::InvalidRequest)?;
    if !dir.is_dir() {
        return Err(Code::InvalidRequest);
    }
    Ok(dir)
}
/// Why a project's template cannot be used. The screen shows the two cases differently.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum TemplateFault {
    /// No regular file with the environment's template name.
    Missing,
    /// Unreadable, too large, malformed, or it sets a forbidden key.
    Invalid,
}

/// Read the template of one environment. The file name comes from the validated
/// environment name, so a request cannot select a file outside the project folder.
pub(super) fn read_template(project: &Path, environment: Option<&str>) -> Result<(Template, [u8; 32]), TemplateFault> {
    let path = project.join(file_name(environment).ok_or(TemplateFault::Invalid)?);
    if !fs::symlink_metadata(&path).is_ok_and(|m| m.is_file()) {
        return Err(TemplateFault::Missing);
    }
    let file = open_file(&path).map_err(|_| TemplateFault::Invalid)?;
    let mut bytes = Zeroizing::new(Vec::new());
    file.take(MAX_BYTES as u64 + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| TemplateFault::Invalid)?;
    let parsed = Template::read(bytes.as_slice()).map_err(|_| TemplateFault::Invalid)?;
    if parsed.entries().keys().any(|k| forbidden_key(k)) {
        return Err(TemplateFault::Invalid);
    }
    Ok((parsed, Sha256::digest(&bytes).into()))
}

pub(super) fn template(project: &Path, environment: Option<&str>) -> Result<(Template, [u8; 32]), Code> {
    read_template(project, environment).map_err(|_| Code::InvalidTemplate)
}

/// The project inputs of one approved run: one folder, one environment and that
/// environment's template bytes. The prompt, the bindings and the release all use this scope.
pub(super) struct Scope {
    pub project: PathBuf,
    pub environment: Option<String>,
    digest: [u8; 32],
    pub(super) directory: (u64, u64),
}

impl Scope {
    // @see docs/specs/310-project-bindings/spec.md [FR-5]
    // @see docs/specs/310-project-bindings/design.md [DES-RUN]
    /// Freeze the inputs when the request arrives. `project` is already canonical.
    pub(super) fn prepare(project: PathBuf, environment: Option<String>) -> Result<(Self, Template), Code> {
        let (parsed, digest) = template(&project, environment.as_deref())?;
        let directory = directory_identity(&project)?;
        Ok((
            Self {
                project,
                environment,
                digest,
                directory,
            },
            parsed,
        ))
    }

    // @see docs/specs/310-project-bindings/spec.md [FR-5]
    // @see docs/specs/310-project-bindings/design.md [DES-RUN]
    /// Before release, read the same environment's template again and require the folder
    /// and bytes that were approved.
    pub(super) fn recheck(&self) -> Result<Template, Code> {
        if directory_identity(&self.project)? != self.directory || project(&self.project)? != self.project {
            return Err(Code::PlanChanged);
        }
        let (parsed, current) = template(&self.project, self.environment.as_deref())?;
        if current != self.digest {
            return Err(Code::PlanChanged);
        }
        Ok(parsed)
    }

    /// An approval covers one environment. A binding of another project or environment is
    /// never released under it, even when both templates have the same bytes.
    pub(super) fn admits(&self, binding: &Binding) -> Result<(), Code> {
        if binding.project == self.project && binding.environment == self.environment {
            Ok(())
        } else {
            Err(Code::PlanChanged)
        }
    }
}
#[derive(PartialEq)]
pub(super) struct Identity {
    dev: u64,
    ino: u64,
    size: u64,
    changed: (i64, i64),
}
impl Identity {
    // @see docs/specs/320-approvals/spec.md [FR-3]
    // @see docs/specs/320-approvals/design.md [DES-GRANT]
    /// The seconds since the file's status last changed, when that is within the last 24
    /// hours. A time after `now` counts as this moment: a clock that moved hides no change.
    pub(super) fn changed_lately(&self, now: i64) -> Option<u64> {
        const DAY: u64 = 24 * 60 * 60;
        let ago = u64::try_from(now.saturating_sub(self.changed.0)).unwrap_or(0);
        (ago < DAY).then_some(ago)
    }

    pub(super) fn executable(path: &Path) -> Result<Self, Code> {
        let m = fs::symlink_metadata(path).map_err(|_| Code::PlanChanged)?;
        if !m.is_file() || m.permissions().mode() & 0o111 == 0 {
            return Err(Code::PlanChanged);
        }
        Ok(Self {
            dev: m.dev(),
            ino: m.ino(),
            size: m.len(),
            changed: (m.ctime(), m.ctime_nsec()),
        })
    }
}

/// Directory contents may change while a developer is working. Freeze the directory itself.
pub(super) fn directory_identity(project: &Path) -> Result<(u64, u64), Code> {
    let meta = fs::symlink_metadata(project).map_err(|_| Code::PlanChanged)?;
    if !meta.is_dir() {
        return Err(Code::PlanChanged);
    }
    Ok((meta.dev(), meta.ino()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::access::BindingPurpose;

    fn binding(project: &Path, environment: Option<&str>) -> Binding {
        Binding {
            id: "synthetic-binding".into(),
            vault_path: PathBuf::from("/synthetic/vault.kdbx"),
            vault_root: "synthetic-root".into(),
            project: project.into(),
            environment: environment.map(str::to_owned),
            alias: "sample".into(),
            purpose: BindingPurpose::Run,
            entry: "synthetic-entry".into(),
            field: "Password".into(),
            destination: None,
        }
    }

    // @see docs/specs/310-project-bindings/spec.md [FR-5]
    // @see docs/specs/310-project-bindings/design.md [DES-RUN]
    #[test]
    fn an_approved_plan_for_one_environment_cannot_release_for_another() {
        let temp = tempfile::tempdir().expect("project");
        let dir = project(temp.path()).expect("canonical project");
        // Identical bytes in every template, so only the environment tells the plans apart.
        for name in [".env.oxidevault", ".env.oxidevault.staging", ".env.oxidevault.prod"] {
            fs::write(dir.join(name), "SAMPLE={{sample}}\n").expect("template");
        }
        let (staging, _) = Scope::prepare(dir.clone(), Some("staging".into())).expect("staging plan");
        assert!(staging.recheck().is_ok());
        assert_eq!(staging.admits(&binding(&dir, Some("staging"))), Ok(()));
        assert_eq!(staging.admits(&binding(&dir, Some("prod"))), Err(Code::PlanChanged));
        assert_eq!(staging.admits(&binding(&dir, None)), Err(Code::PlanChanged));
        let (default, _) = Scope::prepare(dir.clone(), None).expect("default plan");
        assert_eq!(default.admits(&binding(&dir, Some("staging"))), Err(Code::PlanChanged));
        assert_eq!(default.admits(&binding(&dir, None)), Ok(()));
    }

    #[test]
    fn each_environment_reads_only_its_own_template() {
        let temp = tempfile::tempdir().expect("project");
        let dir = project(temp.path()).expect("canonical project");
        fs::write(dir.join(".env.oxidevault"), "SAMPLE={{sample}}\n").expect("default template");
        fs::write(dir.join(".env.oxidevault.staging"), "SAMPLE={{other}}\n").expect("staging template");
        let (staging, parsed) = Scope::prepare(dir.clone(), Some("staging".into())).expect("staging plan");
        assert!(parsed.aliases().contains("other"));
        assert_eq!(read_template(&dir, Some("prod")).err(), Some(TemplateFault::Missing));
        assert_eq!(read_template(&dir, Some("../x")).err(), Some(TemplateFault::Invalid));
        // A change to another environment's file leaves this plan valid. A change to its own does not.
        fs::write(dir.join(".env.oxidevault"), "SAMPLE={{changed}}\n").expect("edit default");
        assert!(staging.recheck().is_ok());
        fs::write(dir.join(".env.oxidevault.staging"), "SAMPLE={{changed}}\n").expect("edit staging");
        assert_eq!(staging.recheck().err(), Some(Code::PlanChanged));
    }

    #[test]
    fn a_change_counts_for_a_day_and_a_later_one_as_now() {
        let identity = Identity {
            dev: 1,
            ino: 2,
            size: 3,
            changed: (1_000_000, 0),
        };
        for (now, expected) in [
            (1_000_000, Some(0)),
            (1_000_720, Some(720)),
            (1_086_399, Some(86_399)),
            (1_086_400, None),
            (999_000, Some(0)),
        ] {
            assert_eq!(identity.changed_lately(now), expected, "{now}");
        }
    }
}
