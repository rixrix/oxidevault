//! An offer is local to the desktop. The terminal polls ordinary binding state.
// @see docs/specs/310-project-bindings/spec.md [FR-4]
// @see docs/specs/310-project-bindings/design.md [DES-COPY]

use std::sync::mpsc;
use std::time::Instant;

use super::Decision;
use super::checkout::{self, Verified};
use super::store::Binding;
use super::{
    BindingProject, DesktopAccess, ProjectAsk, ProjectKey, Session, clock, describe, field_id, launch, random_id, vault,
};

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct Mapping {
    pub alias: String,
    pub title: String,
    pub field: String,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct Summary {
    pub source: ProjectKey,
    pub from: checkout::Checkout,
    pub to: checkout::Checkout,
    pub rows: Vec<Mapping>,
}

#[derive(PartialEq)]
struct Match {
    source: ProjectKey,
    from: Verified,
    to: Verified,
    digest: [u8; 32],
    aliases: Vec<String>,
}

pub(super) struct Offer {
    matched: Match,
    source: BindingProject,
    destination: BindingProject,
    revision: u64,
    bindings: Vec<Binding>,
    pub(super) summary: Summary,
}

// Resolve only folders already enrolled in the open vault. Do the bounded Git
// and template reads away from the UI thread, with one deadline for the set.
// @see docs/specs/310-project-bindings/spec.md [FR-4]
// @see docs/specs/310-project-bindings/design.md [DES-COPY]
fn unique(target: ProjectKey, candidates: Vec<ProjectKey>) -> Option<Match> {
    let (tx, rx) = mpsc::channel();
    std::thread::Builder::new()
        .name("worktree-match".into())
        .spawn(move || {
            let to = checkout::verified(&target.path)?;
            let environment = target.environment.as_deref();
            let (template, digest) = launch::read_template(&target.path, environment).ok()?;
            let mut found = None;
            for key in candidates {
                let Some(from) = checkout::candidate(&key.path).ok()? else {
                    continue;
                };
                if !to.matches(&from) {
                    continue;
                }
                // Once the repository and subdirectory match, an unreadable
                // template cannot establish that the other source is unique.
                let (_, candidate_digest) = launch::read_template(&key.path, environment).ok()?;
                if candidate_digest != digest {
                    continue;
                }
                if found.is_some() {
                    return None;
                }
                found = Some((key, from));
            }
            let (source, from) = found?;
            let aliases = template.aliases().into_iter().map(str::to_owned).collect();
            tx.send(Match {
                source,
                from,
                to,
                digest,
                aliases,
            })
            .ok()
        })
        .ok()?;
    rx.recv_timeout(checkout::BUDGET).ok()
}

impl DesktopAccess {
    /// Cancel only the relevant copy tickets. A folder already approved stays enrolled.
    pub(super) fn cancel_offers(&mut self, matches: impl Fn(&ProjectAsk) -> bool) {
        let discarded: Vec<_> = self
            .queue
            .live(Instant::now())
            .filter_map(|(_, decision)| {
                let Decision::Project(ask) = decision else { return None };
                ask.offer.as_ref()?;
                matches(ask).then(|| (ask.route.connection, ask.pair.clone(), ask.key.environment.clone()))
            })
            .collect();
        for (connection, pair, environment) in discarded {
            self.queue.disconnect(connection);
            if let Ok(store) = self.storage() {
                let _ = store.worktree_result(&pair, environment, "cancelled", vec![]);
            }
        }
    }

    // @see docs/specs/310-project-bindings/spec.md [FR-4]
    // @see docs/specs/310-project-bindings/design.md [DES-COPY]
    pub(super) fn worktree_offer(&self, s: &Session, key: &ProjectKey) -> Option<Box<Offer>> {
        let env = key.environment.as_deref();
        let (svc, path, root) = vault(s).ok()?;
        if self.locked
            || self.paused
            || s.is_covered()
            || self.vault_scope.as_ref() != Some(&(path, root))
            || !self.known(&key.path, env)
            || !self.project_bindings(&key.path, env).is_empty()
            || self.served(&key.path, env).is_err()
        {
            return None;
        }
        let candidates: Vec<_> = self
            .project_keys()
            .into_iter()
            .filter(|k| k != key && k.environment == key.environment && !self.project_bindings(&k.path, env).is_empty())
            .collect();
        if candidates.is_empty() {
            return None;
        }
        // A paused project may be another match. Never read it or silently choose around it.
        if candidates.iter().any(|k| self.served(&k.path, env).is_err()) {
            return None;
        }
        let destination = BindingProject::open(key).ok()?;
        let matched = unique(key.clone(), candidates)?;
        let source = BindingProject::open(&matched.source).ok()?;
        let folder = &matched.source.path;
        if matched.aliases.is_empty() || matched.aliases.len() != self.project_bindings(folder, env).len() {
            return None;
        }
        // Only run bindings belong to setup. A workflow destination is never copied.
        let entries = svc.access_candidates(clock());
        let mut bindings = Vec::new();
        let mut rows = Vec::new();
        for alias in &matched.aliases {
            let binding = self.binding(s, folder, env, alias, true).ok()?;
            let id = field_id(&binding).ok()?;
            let entry = entries.iter().find(|e| e.id == id)?;
            rows.push(Mapping {
                alias: alias.clone(),
                title: entry.title.clone(),
                field: binding.field.clone(),
            });
            bindings.push(binding);
        }
        let summary = Summary {
            source: matched.source.clone(),
            from: matched.from.checkout.clone(),
            to: matched.to.checkout.clone(),
            rows,
        };
        Some(Box::new(Offer {
            matched,
            source,
            destination,
            revision: s.revision,
            bindings,
            summary,
        }))
    }

    // @see docs/specs/310-project-bindings/spec.md [FR-4]
    // @see docs/specs/310-project-bindings/design.md [DES-COPY]
    pub(super) fn copy_worktree(
        &mut self,
        s: &Session,
        ask: &ProjectAsk,
        offer: &Offer,
        now: Instant,
    ) -> Result<(), String> {
        let changed = "The worktree setup changed. No bindings copied. Bind the aliases manually.";
        let current = self.worktree_offer(s, &ask.key).ok_or(changed)?;
        if current.revision != offer.revision
            || current.matched != offer.matched
            || current.summary != offer.summary
            || current.bindings != offer.bindings
            || !ask.route.peer_connected()
            || self
                .peers
                .get(&ask.route.connection)
                .is_none_or(|(pair, _)| pair != &ask.pair)
            || self.limiter.paused(&ask.pair, now).is_some()
        {
            return Err(changed.into());
        }
        offer.source.check()?;
        offer.destination.check()?;
        let mut copies = current.bindings;
        for binding in &mut copies {
            binding.id = random_id();
            binding.project.clone_from(&ask.key.path);
            binding.destination = None;
        }
        describe(self.storage())?
            .worktree_result(&ask.pair, ask.key.environment.clone(), "approved", copies)
            .map_err(|_| "Could not save the worktree bindings.")?;
        self.limiter.allowed(&ask.pair);
        self.focus = Some(ask.key.clone());
        Ok(())
    }
}
