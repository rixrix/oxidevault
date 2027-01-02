//! An authenticated terminal can observe its own requests without occupying its approval slot.
// @see docs/specs/300-local-access/spec.md [FR-4] [NFR-1]
// @see docs/specs/300-local-access/design.md [DES-STATUS]

use std::path::Path;
use std::time::Instant;

use oxidevault_access::protocol::{
    ApprovalRow, ClientPause, Code, MAX_OVERVIEW_PROJECTS, RequestKind, ResultBody, VaultState, WaitingRequest,
};

use super::{Action, Decision, DesktopAccess, ProjectKey, retry_seconds, vault};
use crate::session::Session;

impl DesktopAccess {
    pub(super) fn remember_project(&mut self, pair: &str, path: &Path, env: Option<&str>) {
        let keys = self.observed.entry(pair.to_owned()).or_default();
        // One extra key lets the protocol report truncation without unbounded growth.
        if keys.len() <= MAX_OVERVIEW_PROJECTS {
            keys.insert(ProjectKey {
                path: path.to_owned(),
                environment: env.map(str::to_owned),
            });
        }
    }

    // @see docs/specs/300-local-access/spec.md [FR-4]
    // @see docs/specs/300-local-access/design.md [DES-STATUS]
    pub(super) fn overview(&mut self, s: &Session, pair: &str, now: Instant) -> Result<ResultBody, Code> {
        let (_, path, root) = vault(s)?;
        if self.vault_scope.as_ref().is_none_or(|(p, r)| p != &path || *r != root) {
            return Err(Code::Locked);
        }
        // Independent budget across connections for this pair, before template reads.
        if self
            .last_overview
            .get(pair)
            .is_some_and(|last| now.saturating_duration_since(*last) < std::time::Duration::from_millis(250))
        {
            return Err(Code::Busy);
        }
        self.last_overview.insert(pair.to_owned(), now);
        let waiting = self.queue.live(now).find_map(|(id, decision)| {
            let Decision::Release(plan) = decision else { return None };
            if plan.peer != pair {
                return None;
            }
            let (kind, project, environment, program, argv) = match &plan.action {
                Action::Launch {
                    scope,
                    requested_program,
                    argv,
                    ..
                } => (
                    RequestKind::Launch,
                    Some(&scope.project),
                    scope.environment.clone(),
                    Some(requested_program.clone()),
                    Some(argv.clone()),
                ),
                Action::Scan(plan) => (
                    RequestKind::ScanExact,
                    Some(&plan.scope.project),
                    plan.scope.environment.clone(),
                    None,
                    None,
                ),
                Action::Workflow { binding, .. } => {
                    (RequestKind::WorkflowStatus, Some(&binding.project), None, None, None)
                }
                // It names a host and no project. The overview states the kind only.
                Action::GitCredential(_) => (RequestKind::GitCredential, None, None, None, None),
                _ => return None,
            };
            let project = match project {
                Some(path) => Some(path.to_str()?.to_owned()),
                None => None,
            };
            Some(WaitingRequest {
                kind,
                project,
                environment,
                program,
                argv,
                seconds_left: retry_seconds(self.queue.pending_remaining(id, now)),
            })
        });
        let clock = self.grant_clock.sampled().unwrap_or(std::time::Duration::MAX);
        let approvals = self
            .grants
            .iter()
            .filter(|g| g.terms.pair == pair && g.ends > clock && g.used < g.limit)
            .filter_map(|g| {
                Some(ApprovalRow {
                    project: g.terms.scope.project.to_str()?.to_owned(),
                    environment: g.terms.scope.environment.clone(),
                    seconds_left: retry_seconds(g.ends - clock),
                    uses_left: g.limit - g.used,
                })
            })
            .collect();
        let projects = self
            .observed
            .get(pair)
            .map(|keys| self.listed_projects(s, Some(keys)))
            .unwrap_or_default();
        let recent = self.store.as_ref().ok_or(Code::Unavailable)?.recent_activity(pair);
        // @see docs/specs/320-approvals/spec.md [FR-5]
        // @see docs/specs/320-approvals/design.md [DES-LIMIT]
        let paused = self.limiter.paused(pair, now).map(|(_, until)| ClientPause {
            seconds_left: Some(retry_seconds(until.saturating_duration_since(now))),
        });
        Ok(ResultBody::overview(
            VaultState::Unlocked,
            paused,
            waiting,
            approvals,
            projects,
            recent,
        ))
    }
}
