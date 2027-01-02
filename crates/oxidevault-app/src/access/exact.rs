//! Single-use, desktop-only project comparisons. Only the receipt crosses the socket.
// @see docs/specs/320-approvals/spec.md [FR-6] [NFR-1]
// @see docs/specs/320-approvals/design.md [DES-SCOPE]
// @see docs/specs/410-agent-tools/spec.md [FR-5]
// @see docs/specs/410-agent-tools/design.md [DES-EXACT]

use super::{
    Action, Binding, Code, Decision, DesktopAccess, ResultBody, Route, Session, Waiting, clock, field_id, launch,
    protocol, scan, vault,
};
use std::fmt::Write as _;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, mpsc};
use std::time::Instant;
use zeroize::Zeroizing;

#[derive(Clone)]
pub(crate) struct ScanDisplay {
    pub(crate) generation: u64,
    pub(crate) text: String,
}

pub(super) struct Plan {
    pub(super) scope: launch::Scope,
    paths: Vec<String>,
    bindings: Vec<Binding>,
    eligible: usize,
}

impl Plan {
    pub(super) fn details(&self, caller: &str) -> Vec<String> {
        vec![
            format!("Requested by: {caller}"),
            format!("Project: {}", self.scope.project.display()),
            format!(
                "Environment: {}",
                super::ui::environment_scope(self.scope.environment.as_deref())
            ),
            format!("Files: {}", self.paths.len()),
            format!("Read limit: {} MiB", protocol::MAX_SCAN_BYTES / (1024 * 1024)),
            format!("Eligible values: {}", self.eligible),
            "Results stay on this desktop.".into(),
        ]
    }
}

type Outcome = Result<(ResultBody, scan::Report), Code>;

pub(super) struct Job {
    pub(super) plan: Plan,
    pub(super) route: Arc<Route>,
    pub(super) peer: String,
    revision: u64,
    event: String,
    epoch: u64,
    cancel: Arc<AtomicBool>,
    receiver: mpsc::Receiver<Outcome>,
}

impl Drop for Job {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Release);
    }
}

fn display(body: &ResultBody, report: scan::Report, eligible: usize) -> String {
    let ResultBody::Scanned {
        examined,
        skipped,
        not_compared,
    } = body
    else {
        return String::new();
    };
    let mut text = format!(
        "Examined: {examined} · Skipped: {} · Eligible values: {eligible}",
        skipped.len()
    );
    if *not_compared {
        text.push_str("\nValues shorter than 20 bytes were excluded.");
    }
    if eligible == 0 {
        text.push_str("\nNo eligible values to compare.");
    } else if *examined == 0 {
        text.push_str("\nNo files could be examined.");
    } else if report.hits.is_empty() {
        text.push_str("\nNo matches in examined files.");
    }
    for hit in report.hits {
        let _ = write!(
            text,
            "\n{}:{} — {}",
            super::ui::display_text(&hit.path),
            hit.line,
            super::ui::display_text(&hit.alias)
        );
    }
    if report.truncated {
        text.push_str("\nAdditional matches omitted.");
    }
    text
}

impl DesktopAccess {
    pub(super) fn check_scan_request(&self, paths: &[String], now: Instant) -> Result<(), Code> {
        if !protocol::valid_scan_paths(paths) {
            return Err(Code::InvalidRequest);
        }
        if self.scanning()
            || self.scan_report.is_some()
            || self
                .queue
                .live(now)
                .any(|(_, d)| matches!(d, Decision::Release(p) if matches!(p.action, Action::Scan(_))))
        {
            return Err(Code::Busy);
        }
        Ok(())
    }

    pub(super) fn plan_scan(
        &self,
        s: &Session,
        project: PathBuf,
        environment: Option<String>,
        paths: Vec<String>,
    ) -> Result<Plan, Code> {
        let (scope, template) = launch::Scope::prepare(project, environment)?;
        let (svc, _, _) = vault(s)?;
        let mut bindings = Vec::new();
        let mut eligible = 0;
        let mut remaining = scan::MAX_VALUE_BYTES;
        for alias in template.aliases() {
            let b = self.binding(s, &scope.project, scope.environment.as_deref(), alias, true)?;
            let len = svc
                .access_field_len(field_id(&b)?, &b.field, clock())
                .map_err(|_| Code::MissingBinding)?;
            remaining = remaining.checked_sub(len).ok_or(Code::ResultTooLarge)?;
            eligible += usize::from(len >= scan::MIN_BYTES);
            bindings.push(b);
        }
        if bindings.is_empty() {
            return Err(Code::MissingBinding);
        }
        Ok(Plan {
            scope,
            paths,
            bindings,
            eligible,
        })
    }

    fn recheck_scan(&self, s: &Session, plan: &Plan) -> Result<(), Code> {
        self.served(&plan.scope.project, plan.scope.environment.as_deref())?;
        plan.scope.recheck()?;
        for b in &plan.bindings {
            plan.scope.admits(b)?;
            let current = self.binding(s, &b.project, b.environment.as_deref(), &b.alias, true)?;
            if current.id != b.id || current.entry != b.entry || current.field != b.field || !current.same_identity(b) {
                return Err(Code::BindingChanged);
            }
        }
        Ok(())
    }

    // @see docs/specs/320-approvals/spec.md [FR-6] [NFR-1]
    // @see docs/specs/320-approvals/design.md [DES-SCOPE]
    pub(super) fn begin_scan(&mut self, s: &Session, w: &Waiting, peer: String, plan: Plan) -> Result<(), Code> {
        if self.scanning() || self.scan_report.is_some() || s.is_busy() {
            return Err(Code::Busy);
        }
        self.recheck_scan(s, &plan)?;
        let (svc, _, _) = vault(s)?;
        let mut values = Vec::with_capacity(plan.bindings.len());
        for b in &plan.bindings {
            let value = svc
                .read_access_field(field_id(b)?, &b.field, clock())
                .map_err(|_| Code::BindingChanged)?;
            values.push((b.alias.clone(), Zeroizing::new(value.as_str().to_owned())));
        }
        let (sender, receiver) = mpsc::sync_channel(1);
        let cancel = Arc::new(AtomicBool::new(false));
        let stop = cancel.clone();
        let project = plan.scope.project.clone();
        let directory = plan.scope.directory;
        let paths = plan.paths.clone();
        std::thread::Builder::new()
            .spawn(move || {
                let result = scan::run(&project, directory, &paths, &values, &stop);
                drop(values);
                let _ = sender.send(result);
            })
            .map_err(|_| Code::Unavailable)?;
        self.scan_job = Some(Job {
            plan,
            peer,
            route: w.route.clone(),
            revision: s.revision,
            event: w.event.clone(),
            epoch: self.epoch(),
            cancel,
            receiver,
        });
        Ok(())
    }

    // @see docs/specs/320-approvals/spec.md [FR-6] [NFR-1]
    // @see docs/specs/320-approvals/design.md [DES-SCOPE]
    pub(super) fn poll_scan(&mut self, s: Option<&Session>, now: Instant) -> bool {
        let Some(s) = s.filter(|s| s.access_service().is_some() && !s.is_busy()) else {
            let changed = self.scanning() || self.scan_report.is_some();
            self.cancel_scan();
            return changed;
        };
        let Some(job) = self.scan_job.take() else { return false };
        if job.revision != s.revision
            || self.epoch() != job.epoch
            || self.paused
            || !job.route.connected()
            || !self.is_terminal(&job.peer)
            || self.limiter.paused(&job.peer, now).is_some()
        {
            self.stop_job(&job);
            return true;
        }
        let result = match job.receiver.try_recv() {
            Ok(result) => result.and_then(|r| self.recheck_scan(s, &job.plan).map(|()| r)),
            Err(mpsc::TryRecvError::Empty) => {
                self.scan_job = Some(job);
                return false;
            }
            Err(_) => Err(Code::Unavailable),
        };
        let outcome = if result.is_ok() { "delivered" } else { "failed" };
        match self.finish(&job.event, outcome, None).and(result) {
            Ok((body, report)) => {
                let text = display(&body, report, job.plan.eligible);
                if job.route.connected() && job.route.send(job.epoch, Ok(body)) {
                    self.scan_generation = self.scan_generation.wrapping_add(1);
                    self.scan_report = Some(ScanDisplay {
                        generation: self.scan_generation,
                        text,
                    });
                } else {
                    let _ = self.finish(&job.event, "cancelled", None);
                }
            }
            Err(code) => {
                job.route.send(job.epoch, Err(code));
            }
        }
        true
    }

    pub(crate) fn scanning(&self) -> bool {
        self.scan_job.is_some()
    }
    pub(crate) fn scan_display(&self) -> Option<ScanDisplay> {
        self.scan_report.clone()
    }
    pub(crate) fn dismiss_scan(&mut self, generation: u64) {
        if self.scan_report.as_ref().is_some_and(|d| d.generation == generation) {
            self.scan_report = None;
        }
    }

    fn stop_job(&mut self, job: &Job) {
        job.cancel.store(true, Ordering::Release);
        let _ = self.finish(&job.event, "cancelled", None);
        job.route.send(job.epoch, Err(Code::Cancelled));
    }

    pub(crate) fn cancel_scan(&mut self) {
        self.scan_report = None;
        if let Some(job) = self.scan_job.take() {
            self.stop_job(&job);
        }
    }
}
