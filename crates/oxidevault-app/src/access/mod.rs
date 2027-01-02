//! macOS desktop broker. Only the unlocked desktop can resolve a vault field.
// @see docs/specs/300-local-access/spec.md [FR-1]
// @see docs/specs/300-local-access/design.md [DES-OVR]
// @see docs/specs/310-project-bindings/spec.md [FR-3]
// @see docs/specs/310-project-bindings/design.md [DES-BIND]
// @see docs/specs/320-approvals/spec.md [FR-2]
// @see docs/specs/320-approvals/design.md [DES-RELEASE]

mod checkout;
mod exact;
mod scan;
mod worktree;
pub(crate) use exact::ScanDisplay;
mod git;
mod grants;
mod launch;
mod limiter;
pub(crate) mod notify;
mod overview;
mod policy;
mod provider;
pub(crate) mod registration;
mod server;
mod store;
pub(crate) mod ui;

use crate::session::Session;
pub(crate) use git::{GitHostRow, GitSummary};
pub(crate) use grants::raw_monotonic;
pub(crate) use limiter::PauseReason;
pub(crate) use oxidevault_access::history::GrantEndReason;
use oxidevault_access::history::{AdminKind, AdminRecord, GrantCreated, GrantRecord, PairTarget};
use oxidevault_access::protocol::{
    self, Bearer, BindingState, Code, FillFields, FillOutcome, Masking, Operation, PairingUse, Release, ResultBody,
    Role, Secret,
};
use oxidevault_access::template::{self, Value};
use oxidevault_core::{AccessFieldError, EntryId, VaultService};
pub(crate) use policy::ApprovalId;
use policy::ApprovalQueue;
use serde::{Deserialize, Serialize};
use server::{Message, Route, Server};
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::os::unix::fs::{DirBuilderExt as _, PermissionsExt as _};
use std::path::{Path, PathBuf};
use std::sync::{Arc, mpsc};
use std::time::{Duration, Instant};
use store::{Binding, Store};
pub(crate) use store::{HistoryOperation, HistoryOutcome, HistoryRow};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) enum BindingPurpose {
    Run,
    Workflow {
        owner: String,
        repo: String,
        workflow: String,
    },
}
impl BindingPurpose {
    fn same_kind(&self, other: &Self) -> bool {
        std::mem::discriminant(self) == std::mem::discriminant(other)
    }
}
pub(crate) struct PromptSummary {
    pub id: ApprovalId,
    pub heading: String,
    pub details: Vec<String>,
    /// Logins a fill may use: the entry, its title and its user name.
    pub choices: Vec<Login>,
    /// Project folder of a run or scan. `None` for other requests.
    pub project: Option<PathBuf>,
    /// Named environment of a run or scan. `None` also covers the default template.
    pub environment: Option<String>,
    /// The parts of a run in the order the approval card shows them. `None` for other requests.
    pub run: Option<RunSummary>,
    /// The kind the client says it is, for a pairing request. `None` for other requests. The
    /// client's own label is only text on the card and never decides anything.
    pub pairing: Option<Role>,
    /// The use a terminal pairing gets when the person confirms it.
    pub pairing_use: Option<PairingUse>,
    /// The parts of a Git credential request. `None` for other requests.
    pub git: Option<GitSummary>,
}
/// A login a fill may use. The user name is shown beside the title so two entries with one
/// title can be told apart. The password is never read for the card.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct Login {
    pub id: EntryId,
    pub title: String,
    pub user: String,
}
/// What a run would start and receive. It names fields and never holds a field value.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct RunSummary {
    pub program: String,
    pub arguments: Vec<String>,
    /// The pair that asked: label, role and short identifier.
    pub recipient: String,
    pub values: Vec<ReleasedValue>,
    /// Template keys set to literal text, in template order. A literal comes from the
    /// template file and never from the vault, so the card can name and show every one.
    pub literals: Vec<LiteralKey>,
    /// Who works through the pairing that asks. `None`: the person has not said.
    pub pairing_use: Option<PairingUse>,
    /// How the client says the output is protected. The desktop cannot check it.
    pub masking: Masking,
    /// Seconds since the program file changed, when that is within the last 24 hours.
    pub program_changed: Option<u64>,
}
/// One template key set to literal text: the key and the text the child receives.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct LiteralKey {
    pub key: String,
    pub value: String,
}
/// One template key that receives a vault field when the run is approved.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct ReleasedValue {
    pub key: String,
    pub alias: String,
    /// Entry title at the time of the request.
    pub entry: String,
    pub field: String,
}
/// A template key as the approval names it.
enum PromptKey {
    Literal(PromptLiteral),
    Value(ReleasedValue),
}
/// A literal template key with its text. The text is wiped on drop and never formatted.
struct PromptLiteral {
    key: String,
    value: zeroize::Zeroizing<String>,
}
impl std::fmt::Display for PromptKey {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Literal(literal) => write!(f, "{} (literal)", literal.key),
            Self::Value(v) => write!(f, "{} = {{{{{}}}}} ({:?}, {:?})", v.key, v.alias, v.entry, v.field),
        }
    }
}
struct Enrollment {
    label: String,
    /// The label the client sent with `pair_begin`, already checked.
    client: Option<String>,
    /// The use the client asked for. The person confirms it on the pairing card.
    pairing_use: Option<PairingUse>,
    role: Role,
    expires: Instant,
    challenge: Option<(u64, String)>,
}
enum Decision {
    Release(Box<Plan>),
    Project(ProjectAsk),
}

impl Decision {
    // @see docs/specs/300-local-access/spec.md [FR-2]
    // @see docs/specs/300-local-access/design.md [DES-PAIR]
    /// The pairing that asked. A client that is still pairing is named `enrollment`.
    fn pair(&self) -> &str {
        match self {
            Self::Release(plan) => &plan.peer,
            Self::Project(ask) => &ask.pair,
        }
    }
}

struct Plan {
    peer: String,
    revision: u64,
    action: Action,
}
enum Action {
    /// Role, comparison code, the desktop's label, the client's own label and the use that
    /// the pairing gets, which only a terminal has.
    Pair(Role, String, String, Option<String>, Option<PairingUse>),
    Launch {
        scope: launch::Scope,
        program: PathBuf,
        requested_program: String,
        identity: launch::Identity,
        argv: Vec<String>,
        /// The level that applies, after the rule for an agent's pairing.
        masking: Masking,
        bindings: Vec<Binding>,
        keys: Vec<PromptKey>,
    },
    Fill {
        fields: FillFields,
        origin: String,
        action: String,
        tab: u32,
        document: String,
        nonce: String,
        choices: Vec<Login>,
    },
    Scan(exact::Plan),
    Workflow {
        binding: Binding,
        revision: String,
    },
    GitCredential(git::Plan),
}
impl Action {
    fn operation(&self) -> &'static str {
        match self {
            Self::Pair(..) => "pair",
            Self::Launch { .. } => "launch",
            Self::Fill { .. } => "fill",
            Self::Scan(_) => "scan",
            Self::Workflow { .. } => "workflow",
            Self::GitCredential(_) => "git_credential",
        }
    }
    fn scope(&self) -> Vec<String> {
        match self {
            Self::Launch { bindings, .. } => bindings.iter().map(|b| b.id.clone()).collect(),
            Self::Workflow { binding, .. } => vec![binding.id.clone()],
            // The binding only: neither the host nor the path the requester sent is recorded.
            Self::GitCredential(git) => vec![git.binding.id.clone()],
            Self::Fill { origin, .. } => {
                use sha2::Digest as _;
                vec![data_encoding::HEXLOWER.encode(&sha2::Sha256::digest(origin.as_bytes()))]
            }
            _ => vec![],
        }
    }
    /// History names the environment of a run. A workflow lookup uses the default.
    fn environment(&self) -> Option<String> {
        match self {
            Self::Launch { scope, .. } => scope.environment.clone(),
            Self::Scan(plan) => plan.scope.environment.clone(),
            _ => None,
        }
    }
}
struct Waiting {
    id: ApprovalId,
    route: Arc<Route>,
    event: String,
}
struct Ticket {
    fields: FillFields,
    connection: u64,
    peer: String,
    entry: EntryId,
    origin: String,
    expires: Instant,
    revision: u64,
    event: String,
    _document: (u32, String, String, String),
}
struct Delivery {
    event: String,
    acked: bool,
}
type WorkflowResult = Result<((u64, u64), ResultBody), Code>;
struct Workflow {
    route: Arc<Route>,
    rx: mpsc::Receiver<WorkflowResult>,
    binding: Binding,
    event: String,
    epoch: u64,
}
pub(crate) struct DesktopAccess {
    provider: provider::Client,
    root: PathBuf,
    vault_scope: Option<(PathBuf, String)>,
    /// The vault the waiting unlock report belongs to. It outlives `vault_scope`.
    report_scope: Option<(PathBuf, String)>,
    server: Option<Server>,
    store: Option<Store>,
    paused: bool,
    vault_revision: u64,
    peers: BTreeMap<u64, (String, Role)>,
    enrollment: Option<Enrollment>,
    queue: ApprovalQueue<Decision>,
    waiting: Vec<Waiting>,
    selected: Option<(ApprovalId, EntryId)>,
    tickets: BTreeMap<String, Ticket>,
    receipts: BTreeMap<(u64, String), Delivery>,
    work: Vec<Workflow>,
    scan_job: Option<exact::Job>,
    scan_report: Option<ScanDisplay>,
    scan_generation: u64,
    /// Project scopes this terminal has used during this vault session.
    observed: BTreeMap<String, BTreeSet<ProjectKey>>,
    last_overview: BTreeMap<String, Instant>,
    /// Per pair, the project of the request the user last declined and when the quiet
    /// time for it ends. One entry per pair.
    declined: BTreeMap<String, (ProjectKey, Code, Instant)>,
    focus: Option<ProjectKey>,
    /// Approvals for a limited time. Memory only.
    grants: grants::Grants,
    /// Time for grant lifetimes, counting sleep. Injected so a test can move it or fail it.
    grant_clock: grants::Continuous,
    /// The owner of the console device. Injected so a test can switch the user.
    console_owner: ConsoleOwner,
    /// When the console owner was last compared with this process's user.
    console_checked: Option<Instant>,
    /// A notice for the desktop window about something that ended local access or a grant
    /// with nobody asking. Fixed text only: it never holds a path, a name or a value.
    notice: Option<&'static str>,
    /// What to tell the person about timed approvals that ended because an entry they cover
    /// changed. Each names the project and the reason and never a value.
    ended_notes: Vec<String>,
    /// The vault locked while a holder existed. The endpoint stays open for held grants only.
    locked: bool,
    /// Suspended by a vault action or the person's pause, not by idleness: while this
    /// holds not even a held grant is served.
    frozen: bool,
    /// When the last holder ended while locked. The endpoint closes shortly after, once
    /// the answer to the final release has left.
    unheld: Option<Instant>,
    /// Projects the person paused. Their requests are answered `suspended`. Memory only.
    paused_projects: BTreeSet<ProjectKey>,
    /// Request rates and pauses per client. It outlasts a lock.
    limiter: limiter::Limiter,
    /// What held grants released with nobody watching, for the report at the next unlock.
    report: Vec<HeldRun>,
    /// Vault revision and time of the last check of every grant against the disk and vault.
    grants_checked: Option<(u64, Instant)>,
}
fn random_id() -> String {
    data_encoding::HEXLOWER.encode(&rand::random::<[u8; 32]>())
}
/// Reads the user that owns the console device. `None` when it cannot be read.
type ConsoleOwner = Box<dyn FnMut() -> Option<u32>>;
// @see docs/specs/320-approvals/spec.md [FR-4]
// @see docs/specs/320-approvals/design.md [DES-LOCK]
/// The user that owns the console device, which is the user whose session is in front.
/// When the person switches to another user, the console passes to that user.
fn console_owner() -> Option<u32> {
    use std::os::unix::fs::MetadataExt as _;
    fs::metadata("/dev/console").ok().map(|meta| meta.uid())
}
// @see docs/specs/300-local-access/spec.md [FR-3]
// @see docs/specs/300-local-access/design.md [DES-WIRE]
/// The build identifier the desktop reports in its answers to `authenticate` and
/// `doctor_probe`.
fn desktop_build() -> String {
    oxidevault_access::build_id::current()
}
/// Why a request is refused: a code alone, or a code with the whole seconds until the
/// client may ask again.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Refusal {
    Code(Code),
    /// The code is one that [`Code::needs_retry_after`] holds for.
    Wait(Code, u32),
}
impl From<Code> for Refusal {
    fn from(code: Code) -> Self {
        Self::Code(code)
    }
}
// @see docs/specs/310-project-bindings/spec.md [FR-2]
// @see docs/specs/310-project-bindings/design.md [DES-ADD]
// @see docs/specs/320-approvals/spec.md [FR-5]
// @see docs/specs/320-approvals/design.md [DES-LIMIT]
/// Whole seconds left of `remaining`, rounded up so the client never asks too early, and
/// at least 1, which is the shortest wait the protocol can state.
fn retry_seconds(remaining: Duration) -> u32 {
    let up = remaining
        .as_secs()
        .saturating_add(u64::from(remaining.subsec_nanos() > 0));
    u32::try_from(up)
        .unwrap_or(u32::MAX)
        .clamp(1, protocol::MAX_RETRY_AFTER)
}
fn clock() -> i64 {
    jiff::Timestamp::now().as_second()
}
fn field_id(binding: &Binding) -> Result<EntryId, Code> {
    binding
        .entry
        .parse()
        .map(EntryId::from_uuid)
        .map_err(|_| Code::BindingChanged)
}
/// Each entry the bindings read, once, in binding order. A grant's revisions follow it.
fn covered_entries(bindings: &[Binding]) -> Result<Vec<EntryId>, Code> {
    let mut entries = Vec::with_capacity(bindings.len());
    for b in bindings {
        let entry = field_id(b)?;
        if !entries.contains(&entry) {
            entries.push(entry);
        }
    }
    Ok(entries)
}
fn vault(session: &Session) -> Result<(&VaultService, PathBuf, String), Code> {
    let service = session.access_service().ok_or(Code::Locked)?;
    let path = session
        .current_path()
        .ok_or(Code::Locked)?
        .canonicalize()
        .map_err(|_| Code::BindingChanged)?;
    let root = session.tree.as_ref().ok_or(Code::Locked)?.id.uuid().to_string();
    Ok((service, path, root))
}
fn describe<T>(res: Result<T, Code>) -> Result<T, String> {
    res.map_err(|e| format!("Local access: {e:?}"))
}
fn origin(url: &str) -> Result<String, Code> {
    let u = url::Url::parse(url).map_err(|_| Code::InvalidRequest)?;
    if u.scheme() != "https" || u.host().is_none() || !u.username().is_empty() || u.password().is_some() {
        return Err(Code::InvalidRequest);
    }
    Ok(u.origin().ascii_serialization())
}
fn logins(svc: &VaultService, site: &str) -> Vec<Login> {
    svc.access_candidates(clock())
        .into_iter()
        .filter(|c| {
            origin(&c.url).is_ok_and(|o| o == site)
                && ["UserName", "Password"]
                    .iter()
                    .all(|field| svc.check_access_field(c.id, field, clock()).is_ok())
        })
        .map(|c| Login {
            user: svc
                .read_access_field(c.id, "UserName", clock())
                .map(|user| user.as_str().to_owned())
                .unwrap_or_default(),
            id: c.id,
            title: c.title,
        })
        .collect()
}
impl Default for DesktopAccess {
    fn default() -> Self {
        Self::at(
            std::env::var_os("OXIDEVAULT_ACCESS_DIR")
                .map(PathBuf::from)
                .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".oxidevault")))
                .unwrap_or_default(),
        )
    }
}
impl DesktopAccess {
    pub(crate) fn at(root: PathBuf) -> Self {
        Self {
            provider: provider::Client::default(),
            root,
            vault_scope: None,
            report_scope: None,
            server: None,
            store: None,
            paused: false,
            vault_revision: 0,
            peers: BTreeMap::new(),
            enrollment: None,
            queue: ApprovalQueue::default(),
            waiting: vec![],
            selected: None,
            tickets: BTreeMap::new(),
            receipts: BTreeMap::new(),
            work: vec![],
            scan_job: None,
            scan_report: None,
            scan_generation: 0,
            observed: BTreeMap::new(),
            last_overview: BTreeMap::new(),
            declined: BTreeMap::new(),
            focus: None,
            grants: grants::Grants::default(),
            grant_clock: grants::Continuous::raw(),
            console_owner: Box::new(console_owner),
            console_checked: None,
            notice: None,
            ended_notes: Vec::new(),
            locked: false,
            frozen: false,
            unheld: None,
            paused_projects: BTreeSet::new(),
            limiter: limiter::Limiter::default(),
            report: vec![],
            grants_checked: None,
        }
    }
    // Only the workflow end-to-end test calls this, and it exists only where the feature is
    // enabled, so the gate matches that test's.
    #[cfg(all(test, target_os = "macos", target_arch = "aarch64", debug_assertions))]
    pub(crate) fn fixture_pages(&mut self, fixture: provider::Fixture) {
        self.provider.fixture = Some(fixture);
    }
    /// Read the pairing hint without opening an endpoint or changing policy.
    pub(crate) fn has_paired_clients(&self) -> bool {
        if let Some(store) = &self.store {
            return !store.state.pairs.is_empty();
        }
        use std::os::unix::fs::MetadataExt as _;
        self.root.is_absolute()
            && self.root.symlink_metadata().is_ok_and(|meta| {
                meta.is_dir() && meta.uid() == nix::unistd::geteuid().as_raw() && meta.mode() & 0o777 == 0o700
            })
            && Store::has_paired_clients(&self.root).unwrap_or(false)
    }

    /// Local access is on for the open vault. False while only held grants are served.
    pub(crate) fn enabled(&self) -> bool {
        self.server.is_some() && !self.locked
    }
    pub(crate) fn suspended(&self) -> bool {
        self.paused
    }
    fn epoch(&self) -> u64 {
        self.server.as_ref().map_or(0, Server::epoch)
    }
    fn storage(&mut self) -> Result<&mut Store, Code> {
        self.store.as_mut().filter(|s| s.writable()).ok_or(Code::Unavailable)
    }
    // @see docs/specs/300-local-access/spec.md [FR-1]
    // @see docs/specs/300-local-access/design.md [DES-OVR]
    pub(crate) fn enable(&mut self, s: &Session) -> Result<(), String> {
        if !cfg!(all(target_arch = "aarch64", debug_assertions)) {
            return Err("Local access is available for qualification in Apple silicon development builds.".into());
        }
        let (_, path, root) = describe(vault(s))?;
        if self.enabled() {
            return Ok(());
        }
        if self.locked {
            // Held grants kept the endpoint open across a lock. Join it again for the same
            // vault. Another vault never inherits them.
            if self.vault_scope.as_ref() == Some(&(path.clone(), root.clone())) && self.storage().is_ok() {
                self.locked = false;
                self.unheld = None;
                self.paused = false;
                self.frozen = false;
                self.vault_revision = s.revision;
                self.grants_checked = None;
                return Ok(());
            }
            let _ = self.shutdown(GrantEndReason::VaultSwitched);
        }
        if !self.root.is_absolute() {
            return Err("A private access directory is required.".into());
        }
        match fs::DirBuilder::new().mode(0o700).create(&self.root) {
            Ok(()) => {}
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
            Err(e) => return Err(e.to_string()),
        }
        let m = self.root.symlink_metadata().map_err(|e| e.to_string())?;
        use std::os::unix::fs::MetadataExt as _;
        if !m.is_dir() || m.uid() != nix::unistd::geteuid().as_raw() || m.permissions().mode() & 0o777 != 0o700 {
            return Err("Access directory needs owner-only permissions.".into());
        }
        let server =
            Server::start(&self.root.join("ipc")).map_err(|e| format!("Could not open local endpoint: {e}"))?;
        let mut store = Store::open(&self.root).map_err(|e| format!("Could not read local access history: {e}"))?;
        use sha2::Digest as _;
        let mut scope = sha2::Sha256::new();
        scope.update(path.as_os_str().as_encoded_bytes());
        scope.update([0]);
        scope.update(root.as_bytes());
        store.vault = data_encoding::HEXLOWER.encode(&scope.finalize());
        // Enabling is refused unless history can record it. A store that cannot be written
        // could not record an intent either, so no request would be approved.
        store
            .admin(AdminRecord::Enable {})
            .map_err(|e| format!("Could not write local access history: {e}"))?;
        self.vault_scope = Some((path, root));
        self.store = Some(store);
        self.server = Some(server);
        self.vault_revision = s.revision;
        self.paused = false;
        Ok(())
    }
    fn finish(&mut self, event: &str, outcome: &str, receipt: Option<&str>) -> Result<(), Code> {
        self.storage()?
            .finish(event, outcome, receipt)
            .map_err(|_| Code::Unavailable)
    }
    // @see docs/specs/300-local-access/spec.md [FR-1]
    // @see docs/specs/300-local-access/design.md [DES-OVR]
    fn invalidate(&mut self) {
        self.cancel_scan();
        if let Some(server) = &self.server {
            server.invalidate();
        }
        self.cancel_offers(|_| true);
        self.queue.invalidate();
        self.selected = None;
        self.enrollment = None;
        self.peers.clear();
        for w in std::mem::take(&mut self.waiting) {
            let _ = self.finish(&w.event, "cancelled", None);
        }
        for (_, t) in std::mem::take(&mut self.tickets) {
            let _ = self.finish(&t.event, "cancelled", None);
        }
        for (_, d) in std::mem::take(&mut self.receipts) {
            if !d.acked {
                let _ = self.finish(&d.event, "unknown", None);
            }
        }
        for w in std::mem::take(&mut self.work) {
            let _ = self.finish(&w.event, "unknown", None);
        }
    }
    // @see docs/specs/300-local-access/spec.md [FR-1]
    // @see docs/specs/300-local-access/design.md [DES-OVR]
    /// Stop serving. Disabling always takes effect. Its history record is written first
    /// when the store still accepts writes. Every grant ends, held or not.
    pub(crate) fn disable(&mut self) -> Result<(), String> {
        self.shutdown(GrantEndReason::TurnedOff)
    }
    /// Close the endpoint and the store. Every grant ends first, with `reason`.
    fn shutdown(&mut self, reason: GrantEndReason) -> Result<(), String> {
        self.end_grants(reason, |_| true);
        self.locked = false;
        self.frozen = false;
        self.unheld = None;
        self.paused_projects.clear();
        self.grants_checked = None;
        self.console_checked = None;
        self.invalidate();
        self.declined.clear();
        self.focus = None;
        let audit = self
            .store
            .as_mut()
            .map_or(Ok(()), |store| store.admin(AdminRecord::Disable {}))
            .map_err(|_| "Local access is off. The disable action could not be recorded in history.".to_owned());
        self.server = None;
        self.observed.clear();
        self.last_overview.clear();
        self.store = None;
        self.vault_scope = None;
        self.paused = false;
        audit
    }
    /// A vault edit revokes any operation prepared against the previous contents.
    pub(crate) fn observe_revision(&mut self, revision: u64) -> bool {
        if self.vault_revision == revision {
            return false;
        }
        self.invalidate();
        self.vault_revision = revision;
        true
    }
    /// Stop serving until **Resume** because a save, upgrade or other vault action began.
    /// Nothing is served meanwhile, a grant's plan included. No grant ends here: after
    /// the action each grant is compared with the vault, and only one whose own bound
    /// field changed ends. The person's own pause is [`Self::pause_all`].
    pub(crate) fn suspend(&mut self) {
        self.invalidate();
        self.declined.clear();
        self.paused = true;
        self.frozen = true;
    }
    /// Idle suspension. A grant marked to keep working stays and is served from its
    /// holder. Every other grant ends.
    pub(crate) fn suspend_idle(&mut self) {
        self.end_grants(GrantEndReason::IdleSuspended, |grant| !grant.held());
        self.invalidate();
        self.declined.clear();
        self.paused = true;
    }
    /// The idle time passed while local access was already suspended. Idle time ends every grant
    /// that is not marked to keep working, whatever suspended it. Returns whether one ended.
    pub(crate) fn end_unmarked_at_idle(&mut self) -> bool {
        self.end_grants(GrantEndReason::IdleSuspended, |grant| !grant.held()) > 0
    }
    pub(crate) fn resume(&mut self) {
        self.paused = false;
        self.frozen = false;
        // Compare every grant with the vault at the next look.
        self.grants_checked = None;
    }
    pub(crate) fn pairing_code(&self) -> Option<&str> {
        self.enrollment
            .as_ref()?
            .challenge
            .as_ref()
            .map(|(_, code)| code.as_str())
    }
    // @see docs/specs/300-local-access/spec.md [FR-2]
    // @see docs/specs/300-local-access/design.md [DES-PAIR]
    pub(crate) fn pair(&mut self, role: Role, label: &str, now: Instant) {
        let label: String = label
            .trim()
            .chars()
            .filter(|c| !c.is_control() && !protocol::format_mark(*c))
            .take(64)
            .collect();
        let label = if label.is_empty() { format!("{role:?}") } else { label };
        self.enrollment = Some(Enrollment {
            label,
            client: None,
            pairing_use: None,
            role,
            expires: now + Duration::from_secs(120),
            challenge: None,
        });
    }
    /// History as text lines. The screen reads [`Self::history_rows`] instead.
    #[allow(dead_code, reason = "keeps the store's text form in use until that form is removed")]
    pub(crate) fn history(&self) -> Vec<String> {
        self.store.as_ref().map(Store::history).unwrap_or_default()
    }
    /// Remove a pair or a binding and report which record history received.
    fn remove_record(&mut self, id: &str) -> Result<AdminKind, String> {
        let kind = describe(self.storage().and_then(|s| s.revoke(id).map_err(|_| Code::Unavailable)))?;
        if kind == AdminKind::Revoke {
            self.observed.remove(id);
            self.last_overview.remove(id);
            self.declined.remove(id);
            self.end_grants(GrantEndReason::PairRevoked, |grant| grant.terms.pair == id);
        } else {
            self.end_grants(GrantEndReason::BindingChanged, |grant| {
                grant.terms.bindings.iter().any(|b| b.id == id)
            });
        }
        self.invalidate();
        Ok(kind)
    }
    // @see docs/specs/310-project-bindings/spec.md [FR-3]
    // @see docs/specs/310-project-bindings/design.md [DES-BIND]
    pub(crate) fn bind(
        &mut self,
        s: &Session,
        selection: &BindingProject,
        alias: &str,
        entry: EntryId,
        field: &str,
        purpose: BindingPurpose,
    ) -> Result<(), String> {
        let project = &selection.key;
        let environment = project.environment.as_deref();
        let (svc, path, root) = describe(vault(s))?;
        if environment.is_some_and(|name| !template::valid_environment(name)) {
            return Err("Enter a valid environment name.".into());
        }
        if !self.known(&project.path, environment) {
            return Err("Add this project and environment before binding an alias.".into());
        }
        if environment.is_some() && matches!(purpose, BindingPurpose::Workflow { .. }) {
            return Err("Workflow status requires the unnamed project environment.".into());
        }
        selection.check()?;
        let project = project.path.clone();
        let parsed = describe(launch::template(&project, environment))?.0;
        if !parsed.aliases().contains(alias) {
            return Err("Choose an alias declared in the project template.".into());
        }
        if let BindingPurpose::Workflow { owner, repo, workflow } = &purpose
            && !provider::valid_target(owner, repo, workflow)
        {
            return Err("Enter a valid repository owner, name and workflow filename.".into());
        }
        svc.check_access_field(entry, field, clock())
            .map_err(|_| "Choose an available entry field.")?;
        let b = Binding {
            id: random_id(),
            vault_path: path,
            vault_root: root,
            project,
            environment: environment.map(str::to_owned),
            alias: alias.into(),
            purpose,
            entry: entry.uuid().to_string(),
            field: field.into(),
            destination: None,
        };
        selection.check()?;
        let replaced = b.clone();
        describe(self.storage())?
            .bind(b)
            .map_err(|_| "Could not persist the binding.")?;
        // A grant covers the binding it was approved with, not the one that replaced it.
        self.end_grants(GrantEndReason::BindingChanged, |grant| {
            grant.terms.bindings.iter().any(|old| old.same_identity(&replaced))
        });
        self.invalidate();
        Ok(())
    }
    /// Check desktop-owned authority before opening a template at a client-supplied path.
    /// A project is registered per environment, so a named environment never falls back
    /// to the default template or its bindings.
    fn registered_project(&self, path: &str, environment: Option<&str>) -> Result<PathBuf, Code> {
        let project = launch::project(Path::new(path))?;
        if self.known(&project, environment) {
            Ok(project)
        } else {
            Err(Code::MissingBinding)
        }
    }

    fn binding(
        &self,
        s: &Session,
        project: &Path,
        environment: Option<&str>,
        alias: &str,
        run: bool,
    ) -> Result<Binding, Code> {
        let (svc, path, root) = vault(s)?;
        let b = self
            .store
            .as_ref()
            .and_then(|st| {
                st.state.bindings.iter().find(|b| {
                    b.vault_path == path
                        && b.vault_root == root
                        && b.project == project
                        && b.environment.as_deref() == environment
                        && b.alias == alias
                        && matches!(b.purpose, BindingPurpose::Run) == run
                })
            })
            .ok_or(Code::MissingBinding)?;
        svc.check_access_field(field_id(b)?, &b.field, clock())
            .map_err(|_| Code::MissingBinding)?;
        Ok(b.clone())
    }
    pub(crate) fn has_pending(&self) -> bool {
        !self.queue.is_empty()
    }
    /// How many approvals wait for a decision, the visible one and those queued behind it.
    #[cfg(debug_assertions)]
    pub(crate) fn pending_approvals(&self, now: Instant) -> usize {
        self.queue.live(now).count()
    }
    /// Every request that waits for an answer, so each can be announced once. Reading
    /// this does not start a request's answer window.
    pub(crate) fn waiting_requests(&self, now: Instant) -> Vec<notify::Waiting> {
        self.queue
            .live(now)
            .map(|(id, decision)| match decision {
                Decision::Release(_) => notify::Waiting::Approval(id),
                Decision::Project(_) => notify::Waiting::Project(id.0),
            })
            .collect()
    }
    // @see docs/specs/320-approvals/spec.md [FR-1]
    // @see docs/specs/320-approvals/design.md [DES-OVR]
    pub(crate) fn pending(&mut self, now: Instant) -> Option<PromptSummary> {
        let (id, Decision::Release(p)) = self.queue.visible(now)? else {
            return None;
        };
        let asking = self
            .store
            .as_ref()
            .and_then(|store| store.state.pairs.iter().find(|pair| pair.id == p.peer));
        let caller = asking
            .map(|pair| {
                format!(
                    "{} ({:?} · {})",
                    named_by_client(&pair.label, pair.client.as_deref()),
                    pair.role,
                    pair.id.chars().take(8).collect::<String>()
                )
            })
            .unwrap_or_default();
        let (project, environment) = match &p.action {
            Action::Launch { scope, .. } | Action::Scan(exact::Plan { scope, .. }) => {
                (Some(scope.project.clone()), scope.environment.clone())
            }
            _ => (None, None),
        };
        let run = match &p.action {
            Action::Launch {
                program,
                argv,
                keys,
                masking,
                identity,
                ..
            } => Some(RunSummary {
                pairing_use: asking.and_then(|pair| pair.pairing_use),
                masking: *masking,
                program_changed: identity.changed_lately(clock()),
                program: program.display().to_string(),
                arguments: argv.clone(),
                recipient: caller.clone(),
                values: keys
                    .iter()
                    .filter_map(|key| match key {
                        PromptKey::Value(value) => Some(value.clone()),
                        PromptKey::Literal(_) => None,
                    })
                    .collect(),
                literals: keys
                    .iter()
                    .filter_map(|key| match key {
                        PromptKey::Literal(literal) => Some(LiteralKey {
                            key: literal.key.clone(),
                            value: literal.value.to_string(),
                        }),
                        PromptKey::Value(_) => None,
                    })
                    .collect(),
            }),
            _ => None,
        };
        let (heading, details, choices) = match &p.action {
            Action::Scan(scan) => ("Compare project files once?".into(), scan.details(&caller), vec![]),
            Action::Pair(role, code, label, client, _) => (
                format!("Pair this {role:?} client?"),
                // The label the client asked for is shown before the person allows it.
                vec![
                    named_by_client(label, client.as_deref()),
                    format!("Comparison code: {code}"),
                ],
                vec![],
            ),
            Action::Launch {
                scope,
                program,
                argv,
                keys,
                ..
            } => (
                "Release values to this terminal?".into(),
                vec![
                    scope.project.display().to_string(),
                    format!("Environment: {}", scope.environment.as_deref().unwrap_or("default")),
                    format!("Program: {}", program.display()),
                    format!("Arguments: {argv:?}"),
                    format!("Recipient: {caller}"),
                    format!(
                        "Variables: {}",
                        keys.iter().map(ToString::to_string).collect::<Vec<_>>().join(", ")
                    ),
                ],
                vec![],
            ),
            Action::Fill {
                fields,
                origin,
                action,
                choices,
                ..
            } => (
                "Choose a login to fill once".into(),
                vec![
                    origin.clone(),
                    // A serialized HTTPS form URL has a path, even at the root.
                    // A bare origin represents a login handled by scripts on the page.
                    if action == origin {
                        "The page’s own scripts handle this login.".into()
                    } else {
                        format!("Form action: {action}")
                    },
                    format!("Browser: {caller}"),
                    match fields {
                        FillFields::Both => "Fields: username and password",
                        FillFields::Username => "Field: username only",
                        FillFields::Password => "Field: password only",
                    }
                    .into(),
                ],
                choices.clone(),
            ),
            Action::Workflow { binding, revision } => {
                let BindingPurpose::Workflow { owner, repo, workflow } = &binding.purpose else {
                    return None;
                };
                (
                    "Read workflow status once?".into(),
                    vec![
                        format!("{owner}/{repo} · {workflow}"),
                        format!("Requested by: {caller}"),
                        revision.clone(),
                        binding.alias.clone(),
                    ],
                    vec![],
                )
            }
            // The card draws the parts of `git` instead of plain lines.
            Action::GitCredential(_) => ("Give a Git credential once?".into(), vec![], vec![]),
        };
        let git = match &p.action {
            Action::GitCredential(git) => Some(GitSummary {
                host: git.host.clone(),
                path: git.path.clone(),
                entry: git.title.clone(),
                field: git.binding.field.clone(),
                recipient: caller,
                pairing_use: asking.and_then(|pair| pair.pairing_use),
            }),
            _ => None,
        };
        Some(PromptSummary {
            id,
            heading,
            details,
            choices,
            project,
            environment,
            run,
            pairing: match &p.action {
                Action::Pair(role, ..) => Some(*role),
                _ => None,
            },
            pairing_use: match &p.action {
                Action::Pair(.., pairing_use) => *pairing_use,
                _ => None,
            },
            git,
        })
    }
    pub(crate) fn choose_login(&mut self, id: ApprovalId, entry: EntryId) -> Result<(), String> {
        self.selected = Some((id, entry));
        Ok(())
    }
    /// Whether a request that needs a decision may wait for one. Each authenticated pair
    /// holds one pending prompt across all its connections: an approval, queued or visible,
    /// or an unanswered "add this project?" request. The connection and desktop limits
    /// apply too. Every refusal is `busy`.
    ///
    /// Call this before building a plan, so a refused request reads no template and no
    /// vault field, writes no intent and reaches no card or notification.
    fn admit(&self, connection: u64, pair: Option<&str>) -> Result<(), Code> {
        self.queue.admit(connection, pair).map_err(|_| Code::Busy)
    }
    // @see docs/specs/320-approvals/spec.md [FR-1]
    // @see docs/specs/320-approvals/design.md [DES-OVR]
    fn enqueue(
        &mut self,
        route: &Arc<Route>,
        peer: String,
        revision: u64,
        action: Action,
        now: Instant,
    ) -> Result<(), Code> {
        // An enrolling connection has no pair yet. It keeps the connection and desktop limits.
        let pair = (!matches!(action, Action::Pair(..))).then(|| peer.clone());
        // Checked again here, before the intent, so no caller can skip admission.
        self.admit(route.connection, pair.as_deref())?;
        let event = self
            .storage()?
            .intent(&peer, action.operation(), action.scope(), action.environment())
            .map_err(|_| Code::Unavailable)?;
        match self.queue.enqueue(
            route.connection,
            pair.as_deref(),
            Decision::Release(Box::new(Plan { peer, revision, action })),
            now,
        ) {
            Ok(id) => {
                self.waiting.push(Waiting {
                    id,
                    route: route.clone(),
                    event,
                });
                Ok(())
            }
            Err(_) => {
                self.finish(&event, "cancelled", None)?;
                Err(Code::Busy)
            }
        }
    }
    pub(crate) fn decide(&mut self, id: ApprovalId, allow: bool, s: &Session, now: Instant) -> Result<(), String> {
        self.answer(id, allow, None, s, now)
    }
    // @see docs/specs/320-approvals/spec.md [FR-2]
    // @see docs/specs/320-approvals/design.md [DES-RELEASE]
    /// Answer the visible approval. `grant` is the lifetime in seconds and the
    /// keep-working marker of [`Self::approve_for`], which is its only source.
    fn answer(
        &mut self,
        id: ApprovalId,
        allow: bool,
        grant: Option<(u32, bool)>,
        s: &Session,
        now: Instant,
    ) -> Result<(), String> {
        let i = self
            .waiting
            .iter()
            .position(|w| w.id == id)
            .ok_or("This request is no longer active.")?;
        if !allow {
            let asked = self.asking(id, now);
            self.queue.deny(id, now).map_err(|_| "This approval expired.")?;
            let w = self.waiting.remove(i);
            w.route.send(self.epoch(), Err(Code::Denied));
            let written = describe(self.finish(&w.event, "denied", None));
            self.count_denial(asked, now);
            return written;
        }
        let conn = self.waiting[i].route.connection;
        let asked = self.asking(id, now);
        self.queue.approve(id, now).map_err(|_| "This approval expired.")?;
        if let Some(pair) = asked {
            self.limiter.allowed(&pair);
        }
        let Decision::Release(plan) = self
            .queue
            .dispatch(id, conn, now, |p| p)
            .map_err(|_| "This request is no longer active.")?
        else {
            return Err("This is a project request.".into());
        };
        let w = self.waiting.remove(i);
        let choice = self.selected.take().filter(|(k, _)| *k == id).map(|(_, entry)| entry);
        let git = matches!(plan.action, Action::GitCredential(_));
        let result =
            if !w.route.connected() || self.paused || s.access_service().is_none() || plan.revision != s.revision {
                Err(Code::Cancelled)
            } else {
                self.release(s, &w, *plan, choice, grant, now)
            };
        match result {
            Ok(Some(body)) => {
                w.route.send(self.epoch(), Ok(body));
                Ok(())
            }
            Ok(None) => Ok(()),
            Err(code) => {
                w.route.send(self.epoch(), Err(code));
                let _ = self.finish(&w.event, "failed", None);
                if git {
                    return Err(git::failure_text(code));
                }
                describe(Err(code))
            }
        }
    }
    // @see docs/specs/320-approvals/spec.md [FR-2]
    // @see docs/specs/320-approvals/design.md [DES-RELEASE]
    fn release(
        &mut self,
        s: &Session,
        w: &Waiting,
        plan: Plan,
        choice: Option<EntryId>,
        grant: Option<(u32, bool)>,
        now: Instant,
    ) -> Result<Option<ResultBody>, Code> {
        let (svc, _, _) = vault(s)?;
        self.finish(&w.event, "intent", None)?;
        let conn = w.route.connection;
        match plan.action {
            Action::Pair(role, _, label, client, pairing_use) => {
                let bearer = Bearer::new(random_id()).map_err(|_| Code::Unavailable)?;
                self.storage()?
                    .add_labelled_pair(role, &label, client.as_deref(), pairing_use, bearer.expose())
                    .map_err(|_| Code::Unavailable)?;
                self.finish(&w.event, "approved", None)?;
                Ok(Some(ResultBody::Paired { bearer }))
            }
            Action::Launch {
                scope,
                program,
                identity,
                argv,
                masking,
                bindings,
                keys,
                ..
            } => {
                if program.canonicalize().ok().as_ref() != Some(&program)
                    || launch::Identity::executable(&program)? != identity
                {
                    return Err(Code::PlanChanged);
                }
                let parsed = scope.recheck()?;
                for b in &bindings {
                    // The approval names one environment. Check the binding's own scope
                    // before looking it up, so no other environment's value is released.
                    scope.admits(b)?;
                    if self
                        .binding(s, &scope.project, scope.environment.as_deref(), &b.alias, true)?
                        .id
                        != b.id
                    {
                        return Err(Code::BindingChanged);
                    }
                }
                let mut env = BTreeMap::new();
                for (key, val) in parsed.entries() {
                    let value = match val {
                        Value::Literal(v) => Secret::new(v.to_string()),
                        Value::Alias(alias) => {
                            let b = bindings
                                .iter()
                                .find(|b| &b.alias == alias)
                                .ok_or(Code::MissingBinding)?;
                            Secret::new(
                                svc.read_access_field(field_id(b)?, &b.field, clock())
                                    .map_err(|_| Code::BindingChanged)?
                                    .as_str()
                                    .into(),
                            )
                        }
                    };
                    env.insert(key.clone(), value);
                }
                let pairing_use = self.stated_use(&plan.peer);
                // Checked before a grant exists, so a result that cannot be sent creates none.
                let ResultBody::Released { env, .. } = bounded(
                    &w.route.id,
                    ResultBody::Released {
                        pairing_use,
                        env,
                        release: Release::Approved,
                    },
                )?
                else {
                    return Err(Code::Unavailable);
                };
                let (release, created) = match grant {
                    None => (Release::Approved, None),
                    Some((lifetime_secs, keep)) => {
                        let (mut values, mut marks) = (BTreeMap::new(), BTreeMap::new());
                        // Fresh for each grant, from the crate's usual randomness source, and
                        // kept in memory only, with the revisions and marks it keys.
                        let salt: [u8; 32] = rand::random();
                        // What every covered entry is now, so any later change to one of them
                        // ends the grant. An entry whose revision cannot be computed gets no
                        // grant.
                        let revisions = covered_entries(&bindings)?
                            .into_iter()
                            .map(|entry| {
                                svc.access_entry_revision(entry, &salt, clock())
                                    .map(|revision| (entry, revision))
                                    .map_err(|_| Code::BindingChanged)
                            })
                            .collect::<Result<Vec<_>, Code>>()?;
                        for b in &bindings {
                            let value = svc
                                .read_access_field(field_id(b)?, &b.field, clock())
                                .map_err(|_| Code::BindingChanged)?;
                            marks.insert(b.id.clone(), grants::mark(&salt, &value));
                            if keep {
                                // Only this grant's own bindings are copied, in the core's wiping container.
                                values.insert(b.id.clone(), value);
                            }
                        }
                        let terms = grants::Terms {
                            pair: plan.peer.clone(),
                            scope,
                            program,
                            identity,
                            argv,
                            masking,
                            keys: keys
                                .iter()
                                .filter_map(|key| match key {
                                    PromptKey::Value(value) => Some(value.key.clone()),
                                    PromptKey::Literal(_) => None,
                                })
                                .collect(),
                            bindings,
                            lifetime_secs,
                            holder: keep.then(|| grants::Holder::new(values)),
                            marks,
                            revisions,
                            salt,
                            expires_at: u64::try_from(clock())
                                .unwrap_or_default()
                                .saturating_add(u64::from(lifetime_secs)),
                        };
                        let (release, ordinal) = self.open_grant(terms)?;
                        (release, Some(ordinal))
                    }
                };
                let body = match bounded(
                    &w.route.id,
                    ResultBody::Released {
                        pairing_use,
                        env,
                        release,
                    },
                ) {
                    Ok(body) => body,
                    Err(code) => {
                        if let Some(ordinal) = created {
                            self.end_grant(ordinal, GrantEndReason::Stopped);
                        }
                        return Err(code);
                    }
                };
                self.receipts.insert(
                    (conn, w.route.id.clone()),
                    Delivery {
                        event: w.event.clone(),
                        acked: false,
                    },
                );
                Ok(Some(body))
            }
            Action::Fill {
                fields,
                origin,
                action,
                tab,
                document,
                nonce,
                choices,
            } => {
                let entry = choice.ok_or(Code::Denied)?;
                if !choices.iter().any(|login| login.id == entry)
                    || !logins(svc, &origin).iter().any(|login| login.id == entry)
                {
                    return Err(Code::BindingChanged);
                }
                let ticket = random_id();
                self.tickets.insert(
                    ticket.clone(),
                    Ticket {
                        fields,
                        connection: conn,
                        peer: plan.peer,
                        entry,
                        origin,
                        expires: now + Duration::from_secs(20),
                        revision: s.revision,
                        event: w.event.clone(),
                        _document: (tab, document, action, nonce),
                    },
                );
                Ok(Some(ResultBody::Ticket { ticket }))
            }
            Action::Scan(scan) => {
                if grant.is_some() {
                    return Err(Code::Denied);
                }
                self.begin_scan(s, w, plan.peer, scan)?;
                Ok(None)
            }
            Action::GitCredential(git) => {
                // Every request asks. No timed approval can cover this one.
                if grant.is_some() {
                    return Err(Code::Denied);
                }
                let body = self.release_git(s, &w.route.id, &plan.peer, &git)?;
                // The answer has no receipt, so the record says approved and not delivered. It
                // is written before the value leaves.
                self.finish(&w.event, "approved", None)?;
                Ok(Some(body))
            }
            Action::Workflow { binding, revision } => {
                let BindingPurpose::Workflow { owner, repo, workflow } = &binding.purpose else {
                    return Err(Code::WrongCapability);
                };
                if self
                    .binding(
                        s,
                        &binding.project,
                        binding.environment.as_deref(),
                        &binding.alias,
                        false,
                    )?
                    .id
                    != binding.id
                {
                    return Err(Code::BindingChanged);
                }
                let token = svc
                    .read_access_field(field_id(&binding)?, &binding.field, clock())
                    .map_err(|_| Code::BindingChanged)?;
                let server = self.server.as_ref().ok_or(Code::Disabled)?;
                let epoch = server.epoch();
                let gate = server.generation();
                let route = w.route.clone();
                let (owner, repo, workflow) = (owner.clone(), repo.clone(), workflow.clone());
                let pinned = binding.destination;
                let provider = self.provider.clone();
                let (tx, rx) = mpsc::sync_channel(1);
                std::thread::Builder::new()
                    .name("oxidevault-workflow".into())
                    .spawn(move || {
                        let live = || gate.read().is_ok_and(|e| *e == epoch) && route.connected();
                        let result = provider.lookup(
                            provider::Target {
                                owner: &owner,
                                repo: &repo,
                                workflow: &workflow,
                                pinned,
                                revision: &revision,
                            },
                            token.as_str(),
                            live,
                        );
                        let _ = tx.send(result);
                    })
                    .map_err(|_| Code::Unavailable)?;
                self.work.push(Workflow {
                    route: w.route.clone(),
                    rx,
                    binding,
                    event: w.event.clone(),
                    epoch,
                });
                Ok(None)
            }
        }
    }
    // @see docs/specs/300-local-access/spec.md [FR-3]
    // @see docs/specs/300-local-access/design.md [DES-WIRE]
    fn request(
        &mut self,
        s: Option<&Session>,
        route: &Arc<Route>,
        op: Operation,
        now: Instant,
    ) -> Result<Option<ResultBody>, Refusal> {
        if !route.connected() {
            return Err(Code::Cancelled.into());
        }
        self.storage()?;
        let conn = route.connection;
        // The client's build is not compared: it detects a stale helper and proves nothing.
        if let Operation::Authenticate { role, bearer, .. } = op {
            if self.peers.contains_key(&conn) {
                return Err(Code::Replay.into());
            }
            let peer = self
                .storage()?
                .authenticate(role, bearer.expose())
                .ok_or(Code::Unpaired)?;
            // A pairing keeps to its share of the connections. One whose worker has ended is
            // no longer held, even if its closing message is still on the way.
            let held = self
                .peers
                .iter()
                .filter(|(held, (pair, _))| {
                    *pair == peer && self.server.as_ref().is_none_or(|server| server.serving(**held))
                })
                .count();
            if held >= server::CONNECTIONS_EACH {
                return Err(Code::Busy.into());
            }
            self.peers.insert(conn, (peer, role));
            return Ok(Some(ResultBody::Session { build: desktop_build() }));
        }
        // Before the overview, the locked path and any timed approval, so a client that must
        // wait gets no card and no value whatever the state of the vault.
        // @see docs/specs/320-approvals/spec.md [FR-5]
        // @see docs/specs/320-approvals/design.md [DES-LIMIT]
        if let Some((peer, Role::Terminal)) = self.peers.get(&conn)
            && limiter::counted(&op)
        {
            self.limiter
                .admit(peer, now)
                .map_err(|(code, wait)| Refusal::Wait(code, retry_seconds(wait)))?;
        }
        if let Operation::DoctorProbe { project, environment } = &op {
            return Ok(Some(self.probe(s, conn, project.as_deref(), environment.as_deref())?));
        }
        if matches!(op, Operation::ClientOverview {}) {
            let (peer, role) = self.peers.get(&conn).ok_or(Code::Unpaired)?;
            if *role != Role::Terminal {
                return Err(Code::WrongCapability.into());
            }
            let session = s.filter(|s| !self.locked && !s.is_covered()).ok_or(Code::Locked)?;
            if self.paused {
                return Err(Code::Suspended.into());
            }
            if session.is_busy() || session.prompt.is_some() {
                return Err(Code::Busy.into());
            }
            let peer = peer.clone();
            let body = self.overview(session, &peer, now)?;
            return Ok(Some(bounded(&route.id, body)?));
        }
        let is_pair = matches!(op, Operation::PairBegin { .. } | Operation::PairConfirm { .. });
        if !is_pair && !self.peers.contains_key(&conn) {
            return Err(Code::Unpaired.into());
        }
        // With the vault locked only a held grant is served. Everything else, pairing
        // included, is answered `locked` before any project, template or program is read.
        let Some(s) = s.filter(|_| !self.locked) else {
            if let Some(open) = s {
                // Unlocked but not yet rejoined: holders still serve, so compare them
                // with the open vault before this request is answered.
                self.grants_checked = None;
                self.keep_grants(Some(open), now);
            }
            return Ok(self.held_only(route, op, Code::Locked, now)?);
        };
        if self.paused {
            if is_pair {
                return Err(Code::Denied.into());
            }
            // A vault action or the person's pause: nothing is served, a grant's plan included.
            if self.frozen {
                return Err(Code::Suspended.into());
            }
            // Idle suspension spares a held grant. It is served from its holder, but only
            // after it is compared with the open vault, which a person may have edited
            // since the suspension began.
            self.grants_checked = None;
            self.keep_grants(Some(s), now);
            // Not compared, so not served: a save may hold the vault, and what it saves
            // may be an edit this grant has not been compared with.
            // @see docs/specs/320-approvals/spec.md [FR-4]
            // @see docs/specs/320-approvals/design.md [DES-LOCK]
            if Self::vault_unavailable(s) {
                return Err(Code::Suspended.into());
            }
            return Ok(self.held_only(route, op, Code::Suspended, now)?);
        }
        if s.is_busy() || s.prompt.is_some() {
            return Err(if is_pair { Code::Denied } else { Code::Busy }.into());
        }
        let (svc, _, _) = vault(s)?;
        match op {
            Operation::PairBegin {
                role,
                label,
                pairing_use,
            } => {
                if self.peers.contains_key(&conn) {
                    return Err(Code::Replay.into());
                }
                // The frame reader checked the label. Check it again where it is stored.
                if label
                    .as_deref()
                    .is_some_and(|label| !template::valid_client_label(label))
                {
                    return Err(Code::InvalidRequest.into());
                }
                // Only a terminal's pairing has a use.
                if role != Role::Terminal && pairing_use.is_some() {
                    return Err(Code::InvalidRequest.into());
                }
                let en = self
                    .enrollment
                    .as_mut()
                    .filter(|e| e.role == role && now < e.expires && e.challenge.is_none())
                    .ok_or(Code::Denied)?;
                let code = format!("{:06}", rand::random_range(0..1_000_000));
                en.client = label;
                // A terminal that states none asks for a person's pairing, and the card says so.
                en.pairing_use = (role == Role::Terminal).then(|| pairing_use.unwrap_or(PairingUse::Person));
                en.challenge = Some((conn, code.clone()));
                Ok(Some(ResultBody::PairCode { code }))
            }
            Operation::PairConfirm { code } => {
                let en = self
                    .enrollment
                    .as_ref()
                    .filter(|e| now < e.expires && e.challenge.as_ref() == Some(&(conn, code.clone())))
                    .ok_or(Code::Denied)?;
                let role = en.role;
                let label = en.label.clone();
                let client = en.client.clone();
                let pairing_use = en.pairing_use;
                self.enrollment = None;
                self.enqueue(
                    route,
                    "enrollment".into(),
                    s.revision,
                    Action::Pair(role, code, label, client, pairing_use),
                    now,
                )?;
                Ok(None)
            }
            op => {
                let (peer, role) = self.peers.get(&conn).cloned().ok_or(Code::Unpaired)?;
                match op {
                    Operation::ShowProject { project, environment } if role == Role::Terminal => {
                        self.show_project(route, &peer, &project, environment, now)?;
                        Ok(Some(ResultBody::Shown))
                    }
                    Operation::CheckBindings { project, environment } if role == Role::Terminal => {
                        let environment = environment.as_deref();
                        let project = self.registered_or_quiet(&peer, &project, environment, now)?;
                        self.served(&project, environment)?;
                        let parsed = launch::template(&project, environment)?.0;
                        let bindings = parsed
                            .aliases()
                            .into_iter()
                            .map(|a| {
                                (
                                    a.into(),
                                    if self.binding(s, &project, environment, a, true).is_ok() {
                                        BindingState::Ready
                                    } else {
                                        BindingState::Missing
                                    },
                                )
                            })
                            .collect();
                        self.remember_project(&peer, &project, environment);
                        Ok(Some(ResultBody::Bindings { bindings }))
                    }
                    // Names, purposes and states only. A literal's text stays in the template.
                    // @see docs/specs/310-project-bindings/spec.md [FR-1] [NFR-1]
                    // @see docs/specs/310-project-bindings/design.md [DES-OVR]
                    Operation::Describe { project, environment } if role == Role::Terminal => {
                        let environment = environment.as_deref();
                        let project = self.registered_or_quiet(&peer, &project, environment, now)?;
                        self.served(&project, environment)?;
                        let parsed = launch::template(&project, environment)?.0;
                        let keys = parsed
                            .entries()
                            .iter()
                            .map(|(name, value)| {
                                let (kind, alias, state) = match value {
                                    Value::Literal(_) => (protocol::KeyKind::Literal, None, BindingState::Ready),
                                    Value::Alias(alias) => (
                                        protocol::KeyKind::Vault,
                                        Some(alias.clone()),
                                        if self.binding(s, &project, environment, alias, true).is_ok() {
                                            BindingState::Ready
                                        } else {
                                            BindingState::Missing
                                        },
                                    ),
                                };
                                protocol::DescribedKey {
                                    name: name.clone(),
                                    kind,
                                    alias,
                                    purpose: parsed.purpose(name).map(str::to_owned),
                                    state,
                                }
                            })
                            .collect();
                        self.remember_project(&peer, &project, environment);
                        Ok(Some(bounded(&route.id, ResultBody::Described { keys })?))
                    }
                    Operation::Launch {
                        project,
                        environment,
                        executable,
                        argv,
                        masking,
                    } if role == Role::Terminal => {
                        // Before anything is read or shown, and before an approval is looked for.
                        let masking = self.applied(&peer, masking).ok_or(Code::WrongCapability)?;
                        self.admit(conn, Some(&peer))?;
                        let project = self.registered_or_quiet(&peer, &project, environment.as_deref(), now)?;
                        self.served(&project, environment.as_deref())?;
                        self.remember_project(&peer, &project, environment.as_deref());
                        // Template digest, bindings and prompt all come from this one scope.
                        let (scope, parsed) = launch::Scope::prepare(project, environment)?;
                        let program = PathBuf::from(&executable)
                            .canonicalize()
                            .map_err(|_| Code::PlanChanged)?;
                        if !program.to_str().is_some_and(oxidevault_access::protocol::displayable) {
                            return Err(Code::InvalidRequest.into());
                        }
                        let identity = launch::Identity::executable(&program)?;
                        // A grant that covers this exact plan releases without a prompt.
                        // Anything else, one changed argument included, asks as before.
                        if let Some(body) = self.grant_release(
                            Some(s),
                            route,
                            &grants::Asked {
                                pair: &peer,
                                project: &scope.project,
                                environment: scope.environment.as_deref(),
                                program: &program,
                                argv: &argv,
                                masking,
                            },
                        )? {
                            return Ok(Some(body));
                        }
                        let bindings = parsed
                            .aliases()
                            .into_iter()
                            .map(|a| self.binding(s, &scope.project, scope.environment.as_deref(), a, true))
                            .collect::<Result<Vec<_>, _>>()?;
                        let candidates = svc.access_candidates(clock());
                        let keys = parsed
                            .entries()
                            .iter()
                            .map(|(key, value)| match value {
                                Value::Literal(text) => Ok(PromptKey::Literal(PromptLiteral {
                                    key: key.clone(),
                                    value: zeroize::Zeroizing::new(text.to_string()),
                                })),
                                Value::Alias(alias) => {
                                    let b = bindings
                                        .iter()
                                        .find(|b| &b.alias == alias)
                                        .ok_or(Code::MissingBinding)?;
                                    let entry = field_id(b)?;
                                    let title = &candidates
                                        .iter()
                                        .find(|c| c.id == entry)
                                        .ok_or(Code::BindingChanged)?
                                        .title;
                                    Ok(PromptKey::Value(ReleasedValue {
                                        key: key.clone(),
                                        alias: alias.clone(),
                                        entry: title.clone(),
                                        field: b.field.clone(),
                                    }))
                                }
                            })
                            .collect::<Result<Vec<_>, Code>>()?;
                        self.enqueue(
                            route,
                            peer,
                            s.revision,
                            Action::Launch {
                                scope,
                                program,
                                requested_program: executable,
                                identity,
                                argv,
                                masking,
                                bindings,
                                keys,
                            },
                            now,
                        )?;
                        Ok(None)
                    }
                    Operation::LaunchAck { .. } | Operation::LaunchFailed { .. } if role == Role::Terminal => {
                        Ok(self.receipt(conn, op)?)
                    }
                    Operation::ScanExact {
                        project,
                        environment,
                        paths,
                    } if role == Role::Terminal => {
                        self.admit(conn, Some(&peer))?;
                        self.check_scan_request(&paths, now)?;
                        let project = self.registered_or_quiet(&peer, &project, environment.as_deref(), now)?;
                        self.served(&project, environment.as_deref())?;
                        self.remember_project(&peer, &project, environment.as_deref());
                        let plan = self.plan_scan(s, project, environment, paths)?;
                        self.enqueue(route, peer, s.revision, Action::Scan(plan), now)?;
                        Ok(None)
                    }
                    Operation::WorkflowStatus {
                        project,
                        binding,
                        revision,
                    } if role == Role::Terminal => {
                        self.admit(conn, Some(&peer))?;
                        // A workflow lookup carries no environment, so it uses the default one.
                        let project = self.registered_or_quiet(&peer, &project, None, now)?;
                        self.served(&project, None)?;
                        let binding = self.binding(s, &project, None, &binding, false)?;
                        self.remember_project(&peer, &project, None);
                        self.enqueue(route, peer, s.revision, Action::Workflow { binding, revision }, now)?;
                        Ok(None)
                    }
                    // @see docs/specs/320-approvals/spec.md [FR-6]
                    // @see docs/specs/320-approvals/design.md [DES-SCOPE]
                    Operation::GitCredential { host, path } if role == Role::Terminal => {
                        // Before a host is looked up, so an agent learns nothing about which are bound.
                        self.may_ask_git(&peer)?;
                        self.admit(conn, Some(&peer))?;
                        let plan = self.plan_git(s, host, path)?;
                        self.enqueue(route, peer, s.revision, Action::GitCredential(plan), now)?;
                        Ok(None)
                    }
                    Operation::PrepareFill {
                        tab_id,
                        document_id,
                        origin: site,
                        action,
                        nonce,
                        fields,
                    } if role == Role::Browser => {
                        self.admit(conn, Some(&peer))?;
                        if origin(&site)? != site || origin(&action)? != site {
                            return Err(Code::InvalidRequest.into());
                        }
                        let choices = logins(svc, &site);
                        if choices.is_empty() {
                            return Err(Code::MissingBinding.into());
                        }
                        self.enqueue(
                            route,
                            peer,
                            s.revision,
                            Action::Fill {
                                fields,
                                origin: site,
                                action,
                                tab: tab_id,
                                document: document_id,
                                nonce,
                                choices,
                            },
                            now,
                        )?;
                        Ok(None)
                    }
                    Operation::RedeemFill { ticket } if role == Role::Browser => {
                        let t = self
                            .tickets
                            .get(&ticket)
                            .filter(|t| t.connection == conn && t.peer == peer)
                            .ok_or(Code::Replay)?;
                        if now >= t.expires || t.revision != s.revision {
                            return Err(Code::Expired.into());
                        }
                        if !logins(svc, &t.origin).iter().any(|login| login.id == t.entry) {
                            return Err(Code::BindingChanged.into());
                        }
                        let read = |field: &str| {
                            svc.read_access_field(t.entry, field, clock())
                                .map(|v| Secret::new(v.as_str().into()))
                                .map_err(|_| Code::BindingChanged)
                        };
                        let body = bounded(
                            &route.id,
                            ResultBody::Login {
                                // Only the approved ticket chooses what is read for release.
                                // @see docs/specs/320-approvals/spec.md [FR-6]
                                // @see docs/specs/320-approvals/design.md [DES-SCOPE]
                                username: t.fields.username().then(|| read("UserName")).transpose()?,
                                password: t.fields.password().then(|| read("Password")).transpose()?,
                            },
                        )?;
                        let event = t.event.clone();
                        self.finish(&event, "intent", None)?;
                        let t = self.tickets.remove(&ticket).ok_or(Code::Replay)?;
                        self.receipts.insert(
                            (conn, ticket),
                            Delivery {
                                event: t.event,
                                acked: false,
                            },
                        );
                        Ok(Some(body))
                    }
                    Operation::FillAck { ticket, outcome, .. } if role == Role::Browser => {
                        let d = self.receipts.remove(&(conn, ticket)).ok_or(Code::Replay)?;
                        self.finish(
                            &d.event,
                            "delivered",
                            Some(match outcome {
                                FillOutcome::Filled => "filled",
                                FillOutcome::Cancelled => "cancelled before write",
                                FillOutcome::Unknown => "unknown",
                            }),
                        )?;
                        Ok(Some(ResultBody::Authenticated))
                    }
                    Operation::ListProjects {} if role == Role::Terminal => {
                        Ok(bounded(&route.id, ResultBody::projects(self.listed_projects(s, None))).map(Some)?)
                    }
                    _ => Err(Code::WrongCapability.into()),
                }
            }
        }
    }
    fn closed(&mut self, conn: u64) {
        if self.scan_job.as_ref().is_some_and(|job| job.route.connection == conn) {
            self.cancel_scan();
        }
        self.cancel_offers(|ask| ask.route.connection == conn);
        self.peers.remove(&conn);
        self.queue.disconnect(conn);
        if self
            .enrollment
            .as_ref()
            .is_some_and(|e| e.challenge.as_ref().is_some_and(|(c, _)| *c == conn))
        {
            self.enrollment = None;
        }
        let mut completed = vec![];
        self.waiting.retain(|w| {
            if w.route.connection == conn {
                completed.push((w.event.clone(), "cancelled"));
                false
            } else {
                true
            }
        });
        self.tickets.retain(|_, t| {
            if t.connection == conn {
                completed.push((t.event.clone(), "cancelled"));
                false
            } else {
                true
            }
        });
        self.receipts.retain(|(c, _), d| {
            if *c == conn {
                if !d.acked {
                    completed.push((d.event.clone(), "unknown"));
                }
                false
            } else {
                true
            }
        });
        for (event, outcome) in completed {
            let _ = self.finish(&event, outcome, None);
        }
    }
    /// Serve what arrived and expire what is due. `s` is `None` while the vault is
    /// locked: then only held grants are served.
    pub(crate) fn tick(&mut self, s: Option<&Session>, now: Instant) -> bool {
        // Before anything is served: after a user switch nothing more is.
        if self.end_on_user_switch(now) {
            return true;
        }
        let mut changed = self.keep_grants(s, now);
        if self.server.is_none() {
            return changed;
        }
        if self.enrollment.as_ref().is_some_and(|en| now >= en.expires) {
            self.enrollment = None;
            changed = true;
        }
        self.declined.retain(|_, (_, _, until)| now < *until);
        let lost: Vec<_> = self
            .waiting
            .iter()
            .filter(|w| !w.route.connected())
            .map(|w| w.route.connection)
            .collect();
        for conn in lost {
            self.closed(conn);
            changed = true;
        }
        changed |= self.limiter.settle(now);
        let mut ignored = Vec::new();
        let mut expired_offers = Vec::new();
        for id in self.queue.expire_with(now, |decision, shown| {
            // A card that waited behind others and was never seen says nothing about anyone.
            if shown {
                ignored.push(decision.pair().to_owned());
            }
            if let Decision::Project(ask) = decision {
                if ask.offer.is_some() {
                    expired_offers.push((ask.pair.clone(), ask.key.environment.clone()));
                    return;
                }
                self.declined
                    .insert(ask.pair.clone(), (ask.key.clone(), Code::Expired, now + DECLINED_QUIET));
            }
        }) {
            changed = true;
            if let Some(i) = self.waiting.iter().position(|w| w.id == id) {
                let w = self.waiting.remove(i);
                w.route.send(self.epoch(), Err(Code::Expired));
                let _ = self.finish(&w.event, "expired", None);
            }
        }
        for (pair, environment) in expired_offers {
            if let Ok(store) = self.storage() {
                let _ = store.worktree_result(&pair, environment, "expired", vec![]);
            }
        }
        for pair in ignored {
            if self.is_terminal(&pair) && self.limiter.unanswered(&pair, now) == limiter::Change::Client {
                self.record_pause(&pair);
            }
        }
        let expired: Vec<_> = self
            .tickets
            .iter()
            .filter(|(_, t)| now >= t.expires)
            .map(|(k, _)| k.clone())
            .collect();
        for key in expired {
            if let Some(t) = self.tickets.remove(&key) {
                let _ = self.finish(&t.event, "expired", None);
                changed = true;
            }
        }
        for _ in 0..32 {
            let Some(message) = self.server.as_ref().and_then(|v| v.inbox.try_recv().ok()) else {
                break;
            };
            changed = true;
            match message {
                Message::Closed(conn) => self.closed(conn),
                Message::Request(route, req) => {
                    let route = Arc::new(route);
                    match self.request(s, &route, req.into_operation(), now) {
                        Ok(Some(body)) => {
                            route.send(self.epoch(), Ok(body));
                        }
                        Err(Refusal::Code(code)) => {
                            route.send(self.epoch(), Err(code));
                        }
                        Err(Refusal::Wait(code, seconds)) => {
                            route.send_wait(self.epoch(), code, seconds);
                        }
                        Ok(None) => {}
                    }
                }
            }
        }
        // The inbox drops a connection's closing message when it is full. Forget every
        // authenticated connection whose worker has ended, and what it left behind.
        if let Some(server) = &self.server {
            let ended: Vec<_> = self
                .peers
                .keys()
                .copied()
                .filter(|conn| !server.serving(*conn))
                .collect();
            for conn in ended {
                self.closed(conn);
                changed = true;
            }
        }
        changed |= self.poll_scan(s, now);
        let Some(s) = s else {
            return changed;
        };
        for i in (0..self.work.len()).rev() {
            let result = match self.work[i].rx.try_recv() {
                Ok(r) => r,
                Err(mpsc::TryRecvError::Empty) => continue,
                Err(_) => Err(Code::ProviderUnavailable),
            };
            let w = self.work.swap_remove(i);
            changed = true;
            let result = result.and_then(|(ids, body)| {
                if self.paused || w.epoch != self.epoch() || !w.route.connected() {
                    return Err(Code::Cancelled);
                }
                // The project was paused while its lookup ran.
                self.served(&w.binding.project, w.binding.environment.as_deref())?;
                let b = self.binding(
                    s,
                    &w.binding.project,
                    w.binding.environment.as_deref(),
                    &w.binding.alias,
                    false,
                )?;
                if b.id != w.binding.id || b.destination.is_some_and(|d| d != ids) {
                    return Err(Code::BindingChanged);
                }
                if b.destination.is_none() {
                    self.storage()?
                        .pin_destination(&b.id, ids)
                        .map_err(|_| Code::Unavailable)?;
                }
                Ok(body)
            });
            let outcome = if result.is_ok() { "delivered" } else { "failed" };
            let audit = self.finish(&w.event, outcome, None);
            w.route.send(w.epoch, audit.and(result));
        }
        changed
    }
}
/// How long a declined project request stays quiet: the same pair naming the same project
/// again receives the terminal outcome without a new request. Short, so a person who declined by
/// mistake can run `setup` again and see the request. A time window was chosen over
/// tracking the asking connection because it needs no per-connection state.
const DECLINED_QUIET: Duration = Duration::from_secs(30);
/// Longest project path the desktop stores or shows.
const MAX_PROJECT_PATH: usize = 1024;

/// One row of the Projects area: a canonical folder and one of its environments.
#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub(crate) struct ProjectKey {
    pub path: PathBuf,
    /// `None` is the default template.
    pub environment: Option<String>,
}

/// The directory the user opened the binding picker for. Keeping it open prevents
/// inode reuse while the user is choosing a vault field.
#[derive(Clone, Debug)]
pub(crate) struct BindingProject {
    key: ProjectKey,
    directory: Arc<fs::File>,
}

impl BindingProject {
    pub(crate) fn open(key: &ProjectKey) -> Result<Self, String> {
        use std::os::unix::fs::OpenOptionsExt as _;
        let directory = fs::OpenOptions::new()
            .read(true)
            .custom_flags(nix::libc::O_DIRECTORY | nix::libc::O_NOFOLLOW)
            .open(&key.path)
            .map_err(|_| "The selected project folder is unavailable.")?;
        let selection = Self {
            key: key.clone(),
            directory: Arc::new(directory),
        };
        selection.check()?;
        Ok(selection)
    }

    fn check(&self) -> Result<(), String> {
        use std::os::unix::fs::MetadataExt as _;
        let changed = "The project folder changed. Reopen it before saving a binding.";
        let meta = self.directory.metadata().map_err(|_| changed)?;
        if launch::project(&self.key.path).ok().as_ref() != Some(&self.key.path)
            || launch::directory_identity(&self.key.path).ok() != Some((meta.dev(), meta.ino()))
        {
            return Err(changed.into());
        }
        Ok(())
    }
}

struct ProjectAsk {
    offer: Option<Box<worktree::Offer>>,
    route: Arc<Route>,
    pair: String,
    key: ProjectKey,
}

/// A client as a card names it: the label the desktop gave it, then the label the client chose
/// for itself in curly quotes, as in `Terminal “second”`. The text is escaped where it is drawn.
fn named_by_client(label: &str, client: Option<&str>) -> String {
    match client.filter(|client| !client.is_empty()) {
        Some(client) => format!("{label} \u{201c}{client}\u{201d}"),
        None => label.to_owned(),
    }
}

/// A folder request, or a separate offer after folder consent.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct ProjectRequest {
    pub offer: Option<worktree::Summary>,
    pub id: u64,
    pub project: ProjectKey,
    /// Label of the pair that asked.
    pub client: String,
    pub remaining: Duration,
}

/// Whether a known project's folder and template can be used now.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum ProjectState {
    Ready,
    /// The folder was moved, removed or replaced by a link.
    FolderMissing,
    TemplateMissing,
    /// Unreadable, too large, malformed, or it sets a forbidden key.
    TemplateInvalid,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct ProjectRow {
    pub project: ProjectKey,
    pub state: ProjectState,
    /// Template aliases whose run binding resolves now, as `check` reports them.
    pub ready: usize,
    /// Template aliases, or bound aliases when the template cannot be read.
    pub total: usize,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum AliasState {
    Unbound,
    Ready,
    EntryMissing,
    EntryRecycled,
    EntryExpired,
    /// The bound field no longer exists or may no longer be selected.
    FieldMissing,
    /// A binding whose alias the template no longer declares. It can only be unbound.
    NotInTemplate,
}

/// What an alias is bound to. The screen resolves the entry title when it draws the row.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct BoundField {
    /// Binding identifier, for [`DesktopAccess::unbind`].
    pub binding: String,
    /// `None` when the stored entry identifier cannot be read.
    pub entry: Option<EntryId>,
    pub field: String,
    pub purpose: BindingPurpose,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct AliasRow {
    pub alias: String,
    /// Template keys assigned from this alias. Never a literal value.
    pub keys: Vec<String>,
    pub state: AliasState,
    pub bound: Option<BoundField>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct ProjectAliases {
    pub state: ProjectState,
    /// One row per template alias and binding. When the template cannot be read, one row
    /// per stored binding with its vault state and no keys.
    pub rows: Vec<AliasRow>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct ClientRow {
    pub id: String,
    pub role: Role,
    pub label: String,
    /// UTC, RFC 3339. `None` for a pair stored before the time was recorded.
    pub created: Option<String>,
    /// The label the client chose for itself at pairing, when it sent one.
    pub client_label: Option<String>,
    /// Who works through a terminal's pairing. `None`: paired before the use existed, or a
    /// browser, which has none.
    pub pairing_use: Option<PairingUse>,
    /// Why the limiter pauses this client, and until when.
    pub pause: Option<(PauseReason, Instant)>,
    /// When the client last made a request, in any vault. UTC, RFC 3339. `None` when the
    /// record holds none, which is not the same as never: see [`Self::record_from`].
    pub last_request: Option<String>,
    /// The time from which the record of requests is complete. `None`: the whole record is
    /// kept. `Some(t)`: older records were trimmed, so a request before `t` may be missing and
    /// no request in the record does not prove the client unused.
    pub record_from: Option<String>,
}

/// Accept a client-supplied folder for display without touching the disk: absolute, with no
/// `.`, `..`, doubled or trailing separator. Resolving links waits for the user's confirmation.
fn lexical_project(text: &str) -> Result<PathBuf, Code> {
    use std::path::Component;
    let path = Path::new(text);
    let plain = text.len() <= MAX_PROJECT_PATH
        && path.is_absolute()
        && protocol::displayable(text)
        && path
            .components()
            .all(|c| matches!(c, Component::RootDir | Component::Normal(_)))
        // Iteration drops `/./` and repeated or trailing separators. Compare with the text.
        && path.components().collect::<PathBuf>().as_os_str() == std::ffi::OsStr::new(text);
    if plain {
        Ok(path.to_path_buf())
    } else {
        Err(Code::InvalidRequest)
    }
}

fn field_state(svc: &VaultService, binding: &Binding) -> AliasState {
    entry_state(svc, field_id(binding).ok(), &binding.field)
}

/// Whether a stored entry and field can be used now. `None` is an identifier that cannot be read.
fn entry_state(svc: &VaultService, entry: Option<EntryId>, field: &str) -> AliasState {
    let Some(entry) = entry else {
        return AliasState::EntryMissing;
    };
    match svc.check_access_field(entry, field, clock()) {
        Ok(()) => AliasState::Ready,
        Err(AccessFieldError::EntryMissing) => AliasState::EntryMissing,
        Err(AccessFieldError::Recycled) => AliasState::EntryRecycled,
        Err(AccessFieldError::Expired) => AliasState::EntryExpired,
        Err(AccessFieldError::IneligibleField | AccessFieldError::FieldMissing) => AliasState::FieldMissing,
    }
}

fn bound(binding: &Binding) -> BoundField {
    BoundField {
        binding: binding.id.clone(),
        entry: field_id(binding).ok(),
        field: binding.field.clone(),
        purpose: binding.purpose.clone(),
    }
}

/// Projects, clients and history as the local access screen shows them.
impl DesktopAccess {
    fn project_bindings<'a>(&'a self, project: &'a Path, environment: Option<&'a str>) -> Vec<&'a Binding> {
        let (Some(store), Some((vault, root))) = (&self.store, &self.vault_scope) else {
            return vec![];
        };
        store
            .state
            .bindings
            .iter()
            .filter(|b| {
                b.vault_path == *vault
                    && b.vault_root == *root
                    && b.project == project
                    && b.environment.as_deref() == environment
            })
            .collect()
    }

    /// A project is known for the open vault when the user added it or it has a binding.
    fn known(&self, project: &Path, environment: Option<&str>) -> bool {
        let (Some(store), Some((vault, root))) = (&self.store, &self.vault_scope) else {
            return false;
        };
        store.state.projects.iter().any(|p| {
            p.vault_path == *vault
                && p.vault_root == *root
                && p.project == project
                && p.environment.as_deref() == environment
        }) || !self.project_bindings(project, environment).is_empty()
    }

    fn stored_project(&self, key: &ProjectKey) -> Result<store::Project, String> {
        let (vault, root) = self.vault_scope.clone().ok_or("Local access is off.")?;
        Ok(store::Project {
            vault_path: vault,
            vault_root: root,
            project: key.path.clone(),
            environment: key.environment.clone(),
        })
    }

    // @see docs/specs/310-project-bindings/spec.md [FR-2]
    // @see docs/specs/310-project-bindings/design.md [DES-ADD]
    /// Answer `show_project`. A known project becomes the focus hint. An unknown one is held
    /// as a request for the user, one per pair. It shares the pair's one prompt slot with
    /// approvals: neither starts while the other is pending. The folder is not opened,
    /// listed or resolved.
    fn show_project(
        &mut self,
        route: &Arc<Route>,
        pair: &str,
        project: &str,
        environment: Option<String>,
        now: Instant,
    ) -> Result<(), Refusal> {
        if environment
            .as_deref()
            .is_some_and(|name| !template::valid_environment(name))
        {
            return Err(Code::InvalidRequest.into());
        }
        let key = ProjectKey {
            path: lexical_project(project)?,
            environment,
        };
        if self.known(&key.path, key.environment.as_deref()) {
            self.remember_project(pair, &key.path, key.environment.as_deref());
            self.focus = Some(key);
            return Ok(());
        }
        if let Some(ask) = self.queue.live(now).find_map(|(_, decision)| match decision {
            Decision::Project(ask) if ask.pair == pair => Some(ask),
            _ => None,
        }) {
            // Idempotence belongs to the connection that owns this request.
            return if ask.route.connection == route.connection && ask.key == key {
                Ok(())
            } else {
                Err(Code::Busy.into())
            };
        }
        // In the quiet time after the person's answer no card is made, so nothing is
        // announced either.
        if let Some(refusal) = self.project_outcome(pair, &key.path, key.environment.as_deref(), now) {
            return Err(refusal);
        }
        // A new request is a prompt, and a pair has one prompt at a time: it waits until
        // the pair's pending approval is answered or ends.
        let ask = ProjectAsk {
            offer: None,
            route: route.clone(),
            pair: pair.to_owned(),
            key,
        };
        self.queue
            .enqueue(route.connection, Some(pair), Decision::Project(ask), now)
            .map_err(|_| Code::Busy)?;
        Ok(())
    }

    // @see docs/specs/310-project-bindings/spec.md [FR-2]
    // @see docs/specs/310-project-bindings/design.md [DES-ADD]
    /// The answer for a project the person answered a moment ago, during its quiet time.
    /// After **Not now** it is `declined` with the whole seconds left, so the client can
    /// say how long to wait. After a card that ran out unanswered it stays `expired`.
    fn project_outcome(&self, pair: &str, path: &Path, environment: Option<&str>, now: Instant) -> Option<Refusal> {
        let (key, code, until) = self.declined.get(pair)?;
        if key.path != path || key.environment.as_deref() != environment || now >= *until {
            return None;
        }
        Some(if code.needs_retry_after() {
            Refusal::Wait(*code, retry_seconds(until.saturating_duration_since(now)))
        } else {
            Refusal::Code(*code)
        })
    }

    // @see docs/specs/300-local-access/spec.md [FR-4] [NFR-1]
    // @see docs/specs/300-local-access/design.md [DES-STATUS]
    /// [`Self::registered_project`], except that an unknown project in its quiet time is
    /// answered as [`Self::project_outcome`] says, for `setup` and `run` alike.
    /// Answer `doctor_probe`. A peer that has not authenticated learns the protocol version
    /// and the build, and nothing about the vault. A project that is not added and a folder
    /// that does not exist get the same answer.
    fn probe(
        &self,
        s: Option<&Session>,
        conn: u64,
        project: Option<&str>,
        environment: Option<&str>,
    ) -> Result<ResultBody, Code> {
        let stated = self.peers.get(&conn).and_then(|(pair, _)| self.pairing_use(pair));
        let answer = |paired, vault, project| ResultBody::Probe {
            pairing_use: stated.filter(|_| paired),
            protocol: protocol::VERSION,
            build: desktop_build(),
            paired,
            vault,
            project,
        };
        let Some((_, role)) = self.peers.get(&conn) else {
            return Ok(answer(false, None, None));
        };
        if *role != Role::Terminal {
            return Err(Code::WrongCapability);
        }
        let open = s.is_some_and(|s| {
            !self.locked
                && !s.is_covered()
                && vault(s).is_ok_and(|(_, path, root)| {
                    self.vault_scope.as_ref().is_some_and(|(p, r)| *p == path && *r == root)
                })
        });
        if !open {
            return Ok(answer(true, Some(protocol::VaultState::Locked), None));
        }
        if self.paused {
            return Err(Code::Suspended);
        }
        let state = project
            .and_then(|path| self.registered_project(path, environment).ok())
            .map(|path| {
                if self.served(&path, environment).is_err() {
                    protocol::ProjectState::Paused
                } else if launch::read_template(&path, environment).is_err() {
                    protocol::ProjectState::Unreadable
                } else {
                    protocol::ProjectState::Active
                }
            });
        Ok(answer(true, Some(protocol::VaultState::Unlocked), state))
    }

    fn registered_or_quiet(
        &self,
        pair: &str,
        project: &str,
        environment: Option<&str>,
        now: Instant,
    ) -> Result<PathBuf, Refusal> {
        self.registered_project(project, environment).map_err(|code| {
            let quiet = (code == Code::MissingBinding)
                .then(|| lexical_project(project).ok())
                .flatten()
                .and_then(|path| self.project_outcome(pair, &path, environment, now));
            quiet.unwrap_or(Refusal::Code(code))
        })
    }

    /// Show only the head of the shared approval FIFO. Reading it starts its visible window.
    pub(crate) fn project_requests(&mut self, now: Instant) -> Vec<ProjectRequest> {
        let Some((id, Decision::Project(ask))) = self.queue.visible(now) else {
            return vec![];
        };
        let project = ask.key.clone();
        let client = self
            .store
            .as_ref()
            .and_then(|store| store.state.pairs.iter().find(|pair| pair.id == ask.pair))
            .map(|pair| named_by_client(&pair.label, pair.client.as_deref()))
            .unwrap_or_default();
        vec![ProjectRequest {
            offer: ask.offer.as_ref().map(|offer| offer.summary.clone()),
            id: id.0,
            project,
            client,
            remaining: self.queue.remaining(id, now),
        }]
    }

    fn take_project_request(&mut self, id: u64, now: Instant) -> Result<ProjectAsk, String> {
        let id = ApprovalId(id);
        if !self
            .queue
            .live(now)
            .any(|(ticket, decision)| ticket == id && matches!(decision, Decision::Project(_)))
        {
            return Err("This request is no longer active.".into());
        }
        let Decision::Project(ask) = self
            .queue
            .dismiss(id, now)
            .map_err(|_| "This request is no longer active.")?
        else {
            return Err("This is not a project request.".into());
        };
        Ok(ask)
    }

    // @see docs/specs/310-project-bindings/spec.md [FR-2]
    // @see docs/specs/310-project-bindings/design.md [DES-ADD]
    /// Decline a folder request or a later copy. Only a folder refusal starts
    /// [`DECLINED_QUIET`]. Declining a copy keeps ordinary setup available.
    ///
    /// # Errors
    /// The request has expired or was already answered.
    pub(crate) fn decline_project(&mut self, id: u64, now: Instant) -> Result<(), String> {
        let ask = self.take_project_request(id, now)?;
        if ask.offer.is_some() {
            self.count_denial(Some(ask.pair.clone()), now);
            return describe(self.storage())?
                .worktree_result(&ask.pair, ask.key.environment, "denied", vec![])
                .map_err(|_| "Could not record the declined offer.".into());
        }
        self.declined
            .insert(ask.pair.clone(), (ask.key, Code::Declined, now + DECLINED_QUIET));
        // **Not now** refuses a card, as **Deny** does.
        self.count_denial(Some(ask.pair), now);
        Ok(())
    }

    // @see docs/specs/310-project-bindings/spec.md [FR-2]
    // @see docs/specs/310-project-bindings/design.md [DES-ADD]
    /// Add the folder, or confirm a subsequent offer to copy bindings.
    /// Only the first action permits reading the new folder. Each consumes its own ticket.
    ///
    /// # Errors
    /// The request is gone, the folder is missing or is not the path shown, the template
    /// is missing or invalid, or the store cannot be written.
    pub(crate) fn confirm_project(&mut self, s: &Session, id: u64, now: Instant) -> Result<ProjectKey, String> {
        let mut ask = self.take_project_request(id, now)?;
        if let Some(offer) = ask.offer.take() {
            if let Err(error) = self.copy_worktree(s, &ask, &offer, now) {
                if let Ok(store) = self.storage() {
                    let _ = store.worktree_result(&ask.pair, ask.key.environment, "failed", vec![]);
                }
                return Err(error);
            }
            return Ok(ask.key);
        }
        self.limiter.allowed(&ask.pair);
        if !ask.route.peer_connected() || !self.peers.contains_key(&ask.route.connection) {
            return Err("The requesting terminal disconnected.".into());
        }
        let folder = launch::project(&ask.key.path).map_err(|_| "The folder is missing or cannot be read.")?;
        if folder != ask.key.path {
            // The user approved the path on screen, not the place a link leads to.
            return Err("The folder resolves to a different location. Run setup from the folder itself.".into());
        }
        let key = self.add_known(s, ask.key.clone())?;
        self.remember_project(&ask.pair, &key.path, key.environment.as_deref());
        if let Some(offer) = self.worktree_offer(s, &key)
            && self.limiter.admit(&ask.pair, now).is_ok()
        {
            ask.offer = Some(offer);
            let pair = ask.pair.clone();
            // The folder is already enrolled. A busy queue leaves ordinary setup available.
            let _ = self
                .queue
                .enqueue(ask.route.connection, Some(&pair), Decision::Project(ask), now);
        }
        Ok(key)
    }

    /// Add a folder chosen in the desktop's folder picker, with an optional environment.
    ///
    /// # Errors
    /// The environment name is invalid, the folder or its template cannot be used, or the
    /// store cannot be written.
    pub(crate) fn add_project(
        &mut self,
        s: &Session,
        folder: &Path,
        environment: Option<&str>,
    ) -> Result<ProjectKey, String> {
        if environment.is_some_and(|name| !template::valid_environment(name)) {
            return Err("Enter a valid environment name.".into());
        }
        let path = launch::project(folder).map_err(|_| "The folder is missing or cannot be read.")?;
        if !path.to_str().is_some_and(oxidevault_access::protocol::displayable) {
            return Err("Choose a folder with a displayable path.".into());
        }
        if path.as_os_str().len() > MAX_PROJECT_PATH {
            return Err("The folder path is too long.".into());
        }
        self.add_known(
            s,
            ProjectKey {
                path,
                environment: environment.map(str::to_owned),
            },
        )
    }

    fn add_known(&mut self, s: &Session, key: ProjectKey) -> Result<ProjectKey, String> {
        let (_, vault, root) = describe(vault(s))?;
        let file = template::file_name(key.environment.as_deref()).ok_or("Enter a valid environment name.")?;
        match launch::read_template(&key.path, key.environment.as_deref()) {
            Ok(_) => {}
            Err(launch::TemplateFault::Missing) => return Err(format!("This folder has no {file} file.")),
            Err(launch::TemplateFault::Invalid) => {
                return Err(format!("The {file} file in this folder cannot be used."));
            }
        }
        describe(self.storage())?
            .add_project(store::Project {
                vault_path: vault,
                vault_root: root,
                project: key.path.clone(),
                environment: key.environment.clone(),
            })
            .map_err(|_| "Could not save the project.")?;
        self.focus = Some(key.clone());
        Ok(key)
    }

    /// Forget a project and remove its bindings in one journal write. History receives an
    /// `unbind` record for each. The screen asks for confirmation before calling this.
    ///
    /// # Errors
    /// The project is not known for the open vault, or the store cannot be written.
    pub(crate) fn remove_project(&mut self, key: &ProjectKey) -> Result<(), String> {
        if !self.known(&key.path, key.environment.as_deref()) {
            return Err("This project is no longer listed.".into());
        }
        let project = self.stored_project(key)?;
        describe(self.storage())?
            .remove_project(&project)
            .map_err(|_| "Could not remove the project.")?;
        for scopes in self.observed.values_mut() {
            scopes.remove(key);
        }
        if self.focus.as_ref() == Some(key) {
            self.focus = None;
        }
        self.paused_projects.remove(key);
        self.end_grants(GrantEndReason::ProjectRemoved, |grant| {
            grant.terms.scope.project == key.path && grant.terms.scope.environment == key.environment
        });
        // A waiting approval may name one of the removed bindings.
        self.invalidate();
        Ok(())
    }

    /// The project a terminal last asked to show, or the one just added. Read once.
    pub(crate) fn take_focus(&mut self) -> Option<ProjectKey> {
        self.focus.take()
    }

    fn project_keys(&self) -> Vec<ProjectKey> {
        let (Some(store), Some((vault, root))) = (&self.store, &self.vault_scope) else {
            return vec![];
        };
        let added = store
            .state
            .projects
            .iter()
            .filter(|p| p.vault_path == *vault && p.vault_root == *root)
            .map(|p| (&p.project, &p.environment));
        let bound = store
            .state
            .bindings
            .iter()
            .filter(|b| b.vault_path == *vault && b.vault_root == *root)
            .map(|b| (&b.project, &b.environment));
        let keys: std::collections::BTreeSet<_> = added
            .chain(bound)
            .map(|(path, environment)| ProjectKey {
                path: path.clone(),
                environment: environment.clone(),
            })
            .collect();
        keys.into_iter().collect()
    }

    /// Projects of the open vault, one row per folder and environment, sorted by path.
    /// Reads each known project's template. Empty while local access is off or locked.
    pub(crate) fn projects(&self, s: &Session) -> Vec<ProjectRow> {
        self.project_keys()
            .into_iter()
            .map(|project| {
                let aliases = self.project_aliases(s, &project);
                let listed = |row: &&AliasRow| aliases.state != ProjectState::Ready || !row.keys.is_empty();
                let mut names: Vec<_> = aliases.rows.iter().filter(listed).map(|row| &row.alias).collect();
                names.dedup();
                let ready = aliases
                    .rows
                    .iter()
                    .filter(|row| {
                        aliases.state == ProjectState::Ready
                            && row.state == AliasState::Ready
                            && row.bound.as_ref().is_some_and(|b| b.purpose == BindingPurpose::Run)
                    })
                    .count();
                ProjectRow {
                    project,
                    state: aliases.state,
                    ready,
                    total: names.len(),
                }
            })
            .collect()
    }

    // @see docs/specs/310-project-bindings/spec.md [FR-3]
    // @see docs/specs/310-project-bindings/design.md [DES-BIND]
    /// Every alias of one known project with its keys, state and bound field. A project that
    /// is not known is reported as a missing folder and is not read.
    pub(crate) fn project_aliases(&self, s: &Session, key: &ProjectKey) -> ProjectAliases {
        let environment = key.environment.as_deref();
        let bindings = self.project_bindings(&key.path, environment);
        let svc = s.access_service();
        let row = |b: &Binding, keys: Vec<String>, in_template: bool| AliasRow {
            alias: b.alias.clone(),
            keys,
            state: match svc {
                Some(_) if !in_template => AliasState::NotInTemplate,
                Some(svc) => field_state(svc, b),
                None => AliasState::EntryMissing,
            },
            bound: Some(bound(b)),
        };
        // Check that the project is known first, so an unknown path is never opened.
        let parsed =
            if !self.known(&key.path, environment) || launch::project(&key.path).ok().as_ref() != Some(&key.path) {
                Err(ProjectState::FolderMissing)
            } else {
                launch::read_template(&key.path, environment).map_err(|fault| match fault {
                    launch::TemplateFault::Missing => ProjectState::TemplateMissing,
                    launch::TemplateFault::Invalid => ProjectState::TemplateInvalid,
                })
            };
        let (parsed, _) = match parsed {
            Ok(parsed) => parsed,
            Err(state) => {
                return ProjectAliases {
                    state,
                    rows: bindings.iter().map(|b| row(b, vec![], true)).collect(),
                };
            }
        };
        let mut rows = vec![];
        for alias in parsed.aliases() {
            let keys: Vec<String> = parsed
                .entries()
                .iter()
                .filter(|(_, value)| matches!(value, Value::Alias(name) if name == alias))
                .map(|(key, _)| key.clone())
                .collect();
            let mut any = false;
            for b in bindings.iter().filter(|b| b.alias == alias) {
                rows.push(row(b, keys.clone(), true));
                any = true;
            }
            if !any {
                rows.push(AliasRow {
                    alias: alias.into(),
                    keys,
                    state: AliasState::Unbound,
                    bound: None,
                });
            }
        }
        let declared = parsed.aliases();
        rows.extend(
            bindings
                .iter()
                .filter(|b| !declared.contains(b.alias.as_str()))
                .map(|b| row(b, vec![], false)),
        );
        ProjectAliases {
            state: ProjectState::Ready,
            rows,
        }
    }

    /// Field names of an entry that may be bound, sorted. This is the core's
    /// `access_field_names` projection: user name, password, URL and custom fields appear.
    /// Title, notes, one-time-code and passkey fields do not. No value is read.
    ///
    /// # Errors
    /// The vault is locked, or the entry is missing, recycled or expired.
    pub(crate) fn eligible_fields(&self, s: &Session, entry: EntryId) -> Result<Vec<String>, String> {
        let (svc, _, _) = describe(vault(s))?;
        svc.access_field_names(entry, clock()).map_err(|e| e.to_string())
    }

    /// Remove one binding of the open vault. History receives an `unbind` record in the
    /// same journal write.
    ///
    /// # Errors
    /// The identifier is not a binding of this vault, or the store cannot be written.
    pub(crate) fn unbind(&mut self, id: &str) -> Result<(), String> {
        let (Some(store), Some((vault, root))) = (&self.store, &self.vault_scope) else {
            return Err("Local access is off.".into());
        };
        if !store
            .state
            .bindings
            .iter()
            .any(|b| b.id == id && b.vault_path == *vault && b.vault_root == *root)
        {
            return Err("This binding is no longer available.".into());
        }
        self.remove_record(id).map(|_| ())
    }

    // @see docs/specs/300-local-access/spec.md [FR-2]
    // @see docs/specs/300-local-access/design.md [DES-PAIR]
    /// Revoke one pair. Its connections close, its project request is dropped and history
    /// receives a `revoke` record in the same journal write.
    ///
    /// # Errors
    /// The identifier is not a pair, or the store cannot be written.
    pub(crate) fn revoke_client(&mut self, id: &str) -> Result<(), String> {
        if !self.clients().iter().any(|client| client.id == id) {
            return Err("This client is no longer paired.".into());
        }
        self.remove_record(id)?;
        self.limiter.forget(id);
        Ok(())
    }

    /// The use the person gave this pairing, or `None` when they have not said.
    fn pairing_use(&self, pair: &str) -> Option<PairingUse> {
        self.store
            .as_ref()?
            .state
            .pairs
            .iter()
            .find(|known| known.id == pair)?
            .pairing_use
    }

    /// The use a launch answer names. One that is not set counts as a person's.
    fn stated_use(&self, pair: &str) -> PairingUse {
        self.pairing_use(pair).unwrap_or(PairingUse::Person)
    }

    // @see docs/specs/300-local-access/spec.md [FR-2]
    // @see docs/specs/300-local-access/design.md [DES-PAIR]
    /// The masking level that applies to a request of `pair`. An agent's pairing always masks
    /// everything, and `None` refuses its request for no masking.
    fn applied(&self, pair: &str, asked: Masking) -> Option<Masking> {
        match (self.stated_use(pair), asked) {
            (PairingUse::Person, level) => Some(level),
            (PairingUse::Agent, Masking::Off) => None,
            (PairingUse::Agent, _) => Some(Masking::Full),
        }
    }

    // @see docs/specs/300-local-access/spec.md [FR-2]
    // @see docs/specs/300-local-access/design.md [DES-PAIR]
    /// Say who works through a terminal's pairing. Its timed approvals end and its waiting
    /// request is cancelled, because both name the old use.
    ///
    /// # Errors
    /// The client is no longer paired, is not a terminal, or the store cannot be written.
    /// Then nothing has changed.
    pub(crate) fn set_client_use(&mut self, id: &str, pairing_use: PairingUse, now: Instant) -> Result<(), String> {
        if !self
            .clients()
            .iter()
            .any(|client| client.id == id && client.role == Role::Terminal)
        {
            return Err("This client is no longer paired.".into());
        }
        describe(
            self.storage()
                .and_then(|store| store.set_pairing_use(id, pairing_use).map_err(|_| Code::Unavailable)),
        )?;
        self.end_grants(GrantEndReason::Stopped, |grant| grant.terms.pair == id);
        if self.scan_job.as_ref().is_some_and(|job| job.peer == id) {
            self.cancel_scan();
        }
        self.cancel_waiting(Code::Cancelled, now, |plan| plan.peer == id);
        self.cancel_project_asks(id, now);
        self.close_unheld();
        Ok(())
    }

    /// The pairing whose card this is. A client that is still pairing has none.
    fn asking(&self, id: ApprovalId, now: Instant) -> Option<String> {
        self.queue
            .live(now)
            .find(|(ticket, _)| *ticket == id)
            .map(|(_, decision)| decision.pair().to_owned())
    }

    fn is_terminal(&self, pair: &str) -> bool {
        self.store.as_ref().is_some_and(|store| {
            store
                .state
                .pairs
                .iter()
                .any(|known| known.id == pair && known.role == Role::Terminal)
        })
    }

    // @see docs/specs/320-approvals/spec.md [FR-5]
    // @see docs/specs/320-approvals/design.md [DES-LIMIT]
    /// Count the person's refusal and pause what it says to pause.
    fn count_denial(&mut self, pair: Option<String>, now: Instant) {
        let Some(pair) = pair.filter(|pair| self.is_terminal(pair)) else {
            return;
        };
        let before: BTreeSet<String> = self
            .clients()
            .into_iter()
            .filter(|client| client.pause.is_some_and(|(_, until)| now < until))
            .map(|client| client.id)
            .collect();
        match self.limiter.denied(&pair, now) {
            limiter::Change::Nothing => {}
            limiter::Change::Client => self.record_pause(&pair),
            limiter::Change::All => {
                self.end_waiting_terminals(now);
                for client in self.clients() {
                    if client.role == Role::Terminal && !before.contains(&client.id) {
                        self.record_pause(&client.id);
                    }
                }
            }
        }
    }

    /// Every terminal is paused: no card that already waits is shown either.
    fn end_waiting_terminals(&mut self, now: Instant) {
        self.cancel_offers(|_| true);
        let ended: Vec<_> = self
            .queue
            .live(now)
            .filter(|(_, decision)| self.is_terminal(decision.pair()))
            .map(|(id, decision)| match decision {
                Decision::Release(_) => (id, None),
                Decision::Project(ask) => (id, Some((ask.pair.clone(), ask.key.clone(), ask.route.connection))),
            })
            .collect();
        let until = now + limiter::PAUSE;
        for (id, project) in ended {
            if let Some((pair, key, connection)) = project {
                self.queue.disconnect(connection);
                self.declined.insert(pair, (key, Code::CoolingDown, until));
            } else if let Some(i) = self.waiting.iter().position(|w| w.id == id) {
                let w = self.waiting.remove(i);
                self.queue.disconnect(w.route.connection);
                w.route
                    .send_wait(self.epoch(), Code::CoolingDown, retry_seconds(limiter::PAUSE));
                let _ = self.finish(&w.event, "cancelled", None);
            }
        }
    }

    fn record_pause(&mut self, pair: &str) {
        self.record_client(pair, AdminRecord::ClientPaused);
    }

    /// A pause holds whether or not the history can be written.
    fn record_client(&mut self, pair: &str, record: fn(PairTarget) -> AdminRecord) {
        let target = PairTarget {
            pair: pair.to_owned(),
            role: Role::Terminal,
        };
        if let Ok(store) = self.storage() {
            let _ = store.admin(record(target));
        }
    }

    // @see docs/specs/320-approvals/spec.md [FR-5]
    // @see docs/specs/320-approvals/design.md [DES-LIMIT]
    /// **Resume** on the Clients tab: lift the pause of one client, whatever its reason.
    ///
    /// # Errors
    /// The client is not paused now.
    pub(crate) fn resume_client(&mut self, id: &str, now: Instant) -> Result<(), String> {
        if !self.limiter.resume(id, now) {
            return Err("This client is not paused.".into());
        }
        // A folder that was asked for during the pause may be asked for again.
        self.declined
            .retain(|pair, (_, code, _)| pair != id || *code != Code::CoolingDown);
        self.record_client(id, AdminRecord::ClientResumed);
        Ok(())
    }

    /// The person used the window, as the idle timer counts it.
    pub(crate) fn person_is_back(&mut self, now: Instant) {
        for pair in self.limiter.person_is_back(now) {
            self.record_client(&pair, AdminRecord::ClientResumed);
        }
    }

    /// Answer every waiting approval that `ends` names with `code`, so it cannot be answered
    /// later. Every other request keeps waiting.
    fn cancel_waiting(&mut self, code: Code, now: Instant, ends: impl Fn(&Plan) -> bool) {
        let ended: Vec<ApprovalId> = self
            .queue
            .live(now)
            .filter_map(|(id, decision)| match decision {
                Decision::Release(plan) => ends(plan).then_some(id),
                Decision::Project(_) => None,
            })
            .collect();
        for id in ended {
            if let Some(i) = self.waiting.iter().position(|w| w.id == id) {
                let w = self.waiting.remove(i);
                self.queue.disconnect(w.route.connection);
                w.route.send(self.epoch(), Err(code));
                let _ = self.finish(&w.event, "cancelled", None);
            }
        }
    }

    /// Drop each folder that `pair` asked to add and that still waits. Such a request has no
    /// answer of its own: its client asks again, and is then told once that it was cancelled.
    fn cancel_project_asks(&mut self, pair: &str, now: Instant) {
        self.cancel_offers(|ask| ask.pair == pair);
        let asked: Vec<_> = self
            .queue
            .live(now)
            .filter_map(|(_, decision)| match decision {
                Decision::Project(ask) if ask.pair == pair => Some((ask.key.clone(), ask.route.connection)),
                _ => None,
            })
            .collect();
        for (key, connection) in asked {
            // A client has one request at a time, so this ends nothing else.
            self.queue.disconnect(connection);
            self.declined
                .insert(pair.to_owned(), (key, Code::Cancelled, now + DECLINED_QUIET));
        }
    }

    /// Terminal and browser pairs in the order they were created.
    pub(crate) fn clients(&self) -> Vec<ClientRow> {
        let Some(store) = &self.store else { return vec![] };
        store
            .state
            .pairs
            .iter()
            .map(|pair| ClientRow {
                id: pair.id.clone(),
                role: pair.role,
                label: pair.label.clone(),
                created: pair.created.clone(),
                client_label: pair.client.clone(),
                pairing_use: pair.pairing_use,
                pause: self.limiter.standing(&pair.id),
                last_request: store.last_request(&pair.id),
                record_from: store.request_record_from(),
            })
            .collect()
    }

    /// History of the open vault, newest first, with a typed operation and outcome to filter on.
    pub(crate) fn history_rows(&self) -> Vec<HistoryRow> {
        self.store.as_ref().map(Store::history_rows).unwrap_or_default()
    }
}
/// How often every grant is compared with the disk and the vault when no request arrives.
const GRANT_RECHECK: Duration = Duration::from_secs(2);
/// After the last holder ends while locked, how long the endpoint stays open so the answer
/// and acknowledgement of the final release can pass. It serves nothing else in that time.
const CLOSE_SETTLE: Duration = Duration::from_secs(1);
/// The longest the endpoint waits for that acknowledgement.
const CLOSE_GRACE: Duration = Duration::from_secs(5);
// @see docs/specs/320-approvals/spec.md [FR-3]
// @see docs/specs/320-approvals/design.md [DES-GRANT]
/// Shown when the grant clock could not be read and every grant it was asked about ended.
const CLOCK_FAILED: &str = "Timed approvals ended because the system clock could not be read.";
// @see docs/specs/320-approvals/spec.md [FR-4]
// @see docs/specs/320-approvals/design.md [DES-LOCK]
/// Shown when another user took the console and local access was turned off.
const USER_SWITCHED: &str =
    "Local access was turned off because another user took over this computer. Turn it on to use it again.";

/// One active grant as the grants list shows it. It names keys and never holds a value.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct GrantRow {
    /// For [`DesktopAccess::stop_grant`]. Counted per desktop process and never sent to a client.
    pub id: u64,
    pub project: ProjectKey,
    pub program: String,
    pub arguments: Vec<String>,
    /// Label of the pair the grant belongs to.
    pub client: String,
    /// End as wall-clock Unix seconds, for display as a clock time.
    pub expires_at: u64,
    /// Time left on the clock that decides the end.
    pub remaining: Duration,
    pub used: u32,
    pub use_limit: u32,
    /// Marked to keep working after the vault locks.
    pub held: bool,
    /// How the output of each run is protected, as it was approved.
    pub masking: Masking,
    /// Template keys that receive a vault field.
    pub keys: Vec<String>,
}

/// What ran under one held grant while nobody was watching: the vault was locked or
/// local access was idle. Shown once at the next unlock.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct HeldRun {
    pub project: ProjectKey,
    pub program: String,
    pub arguments: Vec<String>,
    pub count: u32,
    /// UTC, RFC 3339.
    pub first: String,
    pub last: String,
    /// Why the grant ended, when it has.
    pub ended: Option<GrantEndReason>,
}

/// Whether a grant of this lifetime, not marked to keep working, would end at the idle
/// lock first. The approval card warns when this holds.
#[allow(dead_code, reason = "the approval card calls this")]
pub(crate) fn ends_at_idle_lock(lifetime_secs: u32, idle_minutes: u64) -> bool {
    u64::from(lifetime_secs) > idle_minutes.saturating_mul(60)
}

// @see docs/specs/320-approvals/spec.md [FR-3] [FR-4]
// @see docs/specs/320-approvals/design.md [DES-GRANT]
/// Approvals for a limited time. Only the desktop's own actions create, mark or stop one.
#[allow(
    dead_code,
    reason = "the approval card, grants list, lock screen and unlock report call these"
)]
impl DesktopAccess {
    // @see docs/specs/320-approvals/spec.md [FR-3]
    // @see docs/specs/320-approvals/design.md [DES-GRANT]
    /// Approve the visible run request and keep the approval for `lifetime_secs`. With
    /// `keep_after_lock` the grant copies the values of its own bindings into a holder
    /// and outlasts the vault lock. A refusal leaves the request waiting, so **Allow once**
    /// and **Deny** still answer it.
    ///
    /// # Errors
    /// The request is gone or is not a run, the lifetime is outside the allowed values,
    /// eight grants are active, the card has been visible for less than the guard time,
    /// or the release failed. A failed release consumes the request like **Allow once**.
    pub(crate) fn approve_for(
        &mut self,
        id: ApprovalId,
        lifetime_secs: u32,
        keep_after_lock: bool,
        s: &Session,
        now: Instant,
    ) -> Result<(), String> {
        let run = self.queue.live(now).any(|(ticket, decision)| {
            ticket == id && matches!(decision, Decision::Release(plan) if matches!(plan.action, Action::Launch { .. }))
        });
        if !run || !self.waiting.iter().any(|w| w.id == id) {
            return Err("Only a waiting run request can be allowed for a time.".into());
        }
        // Grants that ran out no longer count toward the cap.
        self.keep_grants(Some(s), now);
        match self.grants.admits(lifetime_secs) {
            Ok(_) => {}
            Err(grants::Refused::Lifetime) => return Err("Choose a time from 5 minutes to 12 hours.".into()),
            Err(grants::Refused::Full) => {
                return Err("Eight timed approvals are active. Allow once, or stop one first.".into());
            }
        }
        // The same guard as Allow once, measured from the moment the broker showed the card.
        if self
            .queue
            .shown_for(id, now)
            .is_none_or(|shown| shown < ui::ALLOW_GUARD)
        {
            return Err("This request appeared a moment ago. Read it, then answer.".into());
        }
        self.answer(id, true, Some((lifetime_secs, keep_after_lock)), s, now)
    }

    /// Whether eight grants are active, so a new request offers **Allow once** only.
    pub(crate) fn grant_cap_reached(&self) -> bool {
        self.grants.full()
    }

    /// Active grants in the order they were approved.
    pub(crate) fn grants(&mut self) -> Vec<GrantRow> {
        // Display only. A failed read shows no time left; the next check ends the grant.
        let clock = self.grant_clock.now().unwrap_or(Duration::MAX);
        self.grants
            .iter()
            .map(|grant| GrantRow {
                id: grant.ordinal,
                project: ProjectKey {
                    path: grant.terms.scope.project.clone(),
                    environment: grant.terms.scope.environment.clone(),
                },
                program: grant.terms.program.display().to_string(),
                arguments: grant.terms.argv.clone(),
                client: self.pair_label(&grant.terms.pair),
                expires_at: grant.terms.expires_at,
                remaining: grant.ends.saturating_sub(clock),
                used: grant.used,
                use_limit: grant.limit,
                held: grant.held(),
                masking: grant.terms.masking,
                keys: grant.terms.keys.clone(),
            })
            .collect()
    }

    /// Grants that keep working while the vault is locked. The lock screen shows this count.
    pub(crate) fn held_grants(&self) -> usize {
        self.grants.held()
    }

    /// How many held grants a request is served from while the idle vault `s` is covered. None is
    /// after a save or another vault action suspended local access, or while one has the vault.
    pub(crate) fn held_grants_served(&self, s: &Session) -> usize {
        if self.server.is_none() || self.frozen || Self::vault_unavailable(s) {
            0
        } else {
            self.grants.held()
        }
    }

    /// The vault is locked and the endpoint is open for held grants only.
    pub(crate) fn serving_locked(&self) -> bool {
        self.locked && self.server.is_some()
    }

    /// Stop one grant. Needs no vault and no password: it only reduces access.
    ///
    /// # Errors
    /// The grant has already ended.
    pub(crate) fn stop_grant(&mut self, id: u64) -> Result<(), String> {
        if self.grants.get(id).is_none() {
            return Err("This timed approval has already ended.".into());
        }
        self.end_grant(id, GrantEndReason::Stopped);
        self.close_unheld();
        Ok(())
    }

    // @see docs/specs/320-approvals/spec.md [FR-4]
    // @see docs/specs/320-approvals/design.md [DES-LOCK]
    /// Stop every grant and report how many ended. Works while the vault is locked.
    pub(crate) fn stop_all_grants(&mut self) -> usize {
        let ended = self.end_grants(GrantEndReason::Stopped, |_| true);
        self.close_unheld();
        ended
    }

    /// What held grants released with nobody watching since the last report. Read once,
    /// at unlock. It names commands, counts and times, never a value.
    pub(crate) fn take_unlock_report(&mut self) -> Vec<HeldRun> {
        let mut report = std::mem::take(&mut self.report);
        self.report_scope = None;
        for ordinal in self.grants.matching(|grant| grant.unattended.count > 0) {
            if let Some(grant) = self.grants.get_mut(ordinal) {
                let seen = std::mem::take(&mut grant.unattended);
                report.extend(held_run(grant, seen, None));
            }
        }
        report
    }

    // @see docs/specs/310-project-bindings/spec.md [FR-3]
    // @see docs/specs/310-project-bindings/design.md [DES-BIND]
    /// Pause one project and environment: its requests are answered `suspended` and its
    /// grants end, held or not. Kept in memory until **Resume**, turn-off or lock.
    pub(crate) fn pause_project(&mut self, key: &ProjectKey, now: Instant) {
        self.end_grants(GrantEndReason::Paused, |grant| {
            grant.terms.scope.project == key.path && grant.terms.scope.environment == key.environment
        });
        self.paused_projects.insert(key.clone());
        self.cancel_offers(|ask| {
            &ask.key == key || ask.offer.as_ref().is_some_and(|offer| &offer.summary.source == key)
        });
        if self
            .scan_job
            .as_ref()
            .is_some_and(|job| job.plan.scope.project == key.path && job.plan.scope.environment == key.environment)
        {
            self.cancel_scan();
        }
        // A waiting approval for this project is answered `suspended` now, so it cannot be
        // answered after the pause. Requests of every other project keep waiting and their
        // connections stay open: pausing one project interrupts no other.
        let asked =
            |project: &Path, environment: &Option<String>| project == key.path && *environment == key.environment;
        self.cancel_waiting(Code::Suspended, now, |plan| match &plan.action {
            Action::Launch { scope, .. } | Action::Scan(exact::Plan { scope, .. }) => {
                asked(&scope.project, &scope.environment)
            }
            Action::Workflow { binding, .. } => asked(&binding.project, &binding.environment),
            _ => false,
        });
    }

    pub(crate) fn resume_project(&mut self, key: &ProjectKey) {
        self.paused_projects.remove(key);
    }

    pub(crate) fn project_paused(&self, key: &ProjectKey) -> bool {
        self.paused_projects.contains(key)
    }

    /// The person's **Pause** for every project: every request is answered `suspended`
    /// and every grant ends, held or not. [`Self::resume`] lifts it.
    pub(crate) fn pause_all(&mut self) {
        self.end_grants(GrantEndReason::Paused, |_| true);
        self.suspend();
    }

    /// The vault session ended. A switch to another vault ends everything. A lock ends
    /// every grant that is not marked to keep working, and keeps the endpoint open only
    /// while a holder exists. Nothing here can delay the lock: the session is already gone.
    ///
    /// # Errors
    /// Local access is off, but the store could not record that.
    pub(crate) fn vault_left(&mut self, switched: bool) -> Result<(), String> {
        if self.server.is_none() {
            return Ok(());
        }
        if switched {
            return self.shutdown(GrantEndReason::VaultSwitched);
        }
        self.end_grants(GrantEndReason::Locked, |grant| !grant.held());
        if self.grants.is_empty() {
            return self.shutdown(GrantEndReason::Locked);
        }
        self.invalidate();
        self.declined.clear();
        self.focus = None;
        self.paused = false;
        self.frozen = false;
        self.locked = true;
        self.unheld = None;
        self.grants_checked = None;
        Ok(())
    }

    // @see docs/specs/320-approvals/spec.md [FR-4]
    // @see docs/specs/320-approvals/design.md [DES-LOCK]
    /// A vault was unlocked. Held grants stay only for the vault they were approved in.
    pub(crate) fn vault_opened(&mut self, s: &Session) {
        if !self.locked {
            return;
        }
        if !self.same_vault(s) {
            let _ = self.shutdown(GrantEndReason::VaultSwitched);
            return;
        }
        // The vault is readable again. Compare every held value with it now, before
        // anything else is served, so a field that changed elsewhere ends its grant here.
        self.grants_checked = None;
        self.keep_grants(Some(s), Instant::now());
    }

    /// Whether `s` is the vault local access was turned on for. Ask before [`Self::vault_opened`]:
    /// a different vault ends the held approvals there.
    pub(crate) fn is_scoped_to(&self, s: &Session) -> bool {
        let scope = self.report_scope.as_ref().or(self.vault_scope.as_ref());
        vault(s).is_ok_and(|(_, path, root)| scope.is_some_and(|v| v.0 == path && v.1 == root))
    }

    /// The window came to the front: the visible card's guard starts again, so no allow
    /// action answers until [`ui::ALLOW_GUARD`] has passed. **Deny** is not held back.
    pub(crate) fn window_activated(&mut self, now: Instant) {
        self.queue.restart_shown(now);
    }

    /// Whether `s` is the vault local access was turned on for.
    fn same_vault(&self, s: &Session) -> bool {
        vault(s).is_ok_and(|(_, path, root)| self.vault_scope.as_ref().is_some_and(|v| v.0 == path && v.1 == root))
    }

    /// The desktop is quitting. Every grant ends and every holder is wiped.
    pub(crate) fn quit(&mut self) {
        let _ = self.shutdown(GrantEndReason::Quit);
    }

    // @see docs/specs/320-approvals/spec.md [FR-4]
    // @see docs/specs/320-approvals/design.md [DES-LOCK]
    /// The person is leaving their session: every grant ends with `logout`, every holder is
    /// wiped and the endpoint closes. Only **Turn on** in the desktop window opens it again.
    pub(crate) fn logout(&mut self) {
        let _ = self.shutdown(GrantEndReason::Logout);
    }

    // @see docs/specs/320-approvals/spec.md [FR-4]
    // @see docs/specs/320-approvals/design.md [DES-LOCK]
    /// Fast user switching. While the endpoint is open, compare the owner of the console
    /// device with this process's user on the grant recheck interval. When another user
    /// has the console, or its owner cannot be read, run [`Self::logout`] and report that
    /// it did. Local access stays off when the person switches back.
    ///
    /// No `unsafe` code is needed for this, unlike the system's session notifications. If
    /// an attended switch shows that the console owner does not change, remove this check
    /// and its call in [`Self::tick`] and state user switching as a limit instead.
    fn end_on_user_switch(&mut self, now: Instant) -> bool {
        if self.server.is_none()
            || self
                .console_checked
                .is_some_and(|at| now.saturating_duration_since(at) < GRANT_RECHECK)
        {
            return false;
        }
        self.console_checked = Some(now);
        // Fail closed: an owner that cannot be read is not known to be this user.
        if (self.console_owner)() == Some(nix::unistd::geteuid().as_raw()) {
            return false;
        }
        self.logout();
        self.notice = Some(USER_SWITCHED);
        true
    }

    /// The notice for the desktop window, read once: a grant clock failure or a user switch.
    pub(crate) fn take_notice(&mut self) -> Option<&'static str> {
        self.notice.take()
    }

    /// The notice for approvals that ended because an entry they cover changed, read once.
    /// `None` when none did.
    pub(crate) fn take_ended_notice(&mut self) -> Option<String> {
        (!self.ended_notes.is_empty()).then(|| std::mem::take(&mut self.ended_notes).join(" "))
    }

    // @see docs/specs/320-approvals/spec.md [FR-3]
    // @see docs/specs/320-approvals/design.md [DES-GRANT]
    /// After a change the app made to the vault, compare every timed approval with it now and
    /// end each whose covered entry changed, so the screen and the list of approvals tell the
    /// truth at once and not at the next look. This is the comparison made before each
    /// release, unchanged, run earlier: that one stays the control, and an approval that
    /// survives here is still compared again before its next release. An approval whose
    /// entry did not change stays. While a save or another vault action holds the vault, the
    /// comparison waits as it always did and runs after it.
    ///
    /// Returns whether anything ended.
    pub(crate) fn compare_after_change(&mut self, s: &Session, now: Instant) -> bool {
        if self.grants.is_empty() {
            return false;
        }
        self.grants_checked = None;
        self.keep_grants(Some(s), now)
    }

    fn pair_label(&self, pair: &str) -> String {
        self.store
            .as_ref()
            .and_then(|store| store.state.pairs.iter().find(|p| p.id == pair))
            .map(|p| p.label.clone())
            .unwrap_or_default()
    }

    /// A paused project answers `suspended` before its template or bindings are read.
    fn served(&self, project: &Path, environment: Option<&str>) -> Result<(), Code> {
        if self
            .paused_projects
            .iter()
            .any(|key| key.path == project && key.environment.as_deref() == environment)
        {
            Err(Code::Suspended)
        } else {
            Ok(())
        }
    }

    /// End one grant now. Dropping it wipes its holder. The end is recorded when the
    /// store still accepts writes.
    fn end_grant(&mut self, ordinal: u64, reason: GrantEndReason) {
        let Some(mut grant) = self.grants.remove(ordinal) else {
            return;
        };
        let seen = std::mem::take(&mut grant.unattended);
        let before = self.report.len();
        self.report.extend(held_run(&grant, seen, Some(reason)));
        if self.report.len() > before && self.vault_scope.is_some() {
            // Remember the vault these runs were for. Local access may be turned off before
            // the next unlock, as when the last held approval ends while the vault is locked.
            self.report_scope.clone_from(&self.vault_scope);
        }
        let (name, pair) = (grant.name(), grant.terms.pair.clone());
        if reason == grants::ENTRY_CHANGED {
            let project = ui::project_label(&ProjectKey {
                path: grant.terms.scope.project.clone(),
                environment: grant.terms.scope.environment.clone(),
            });
            self.ended_notes.push(format!(
                "The timed approval for {project} ended because a vault entry it covers was changed. \
                 Nothing more is released under it."
            ));
        }
        drop(grant);
        if let Some(store) = self.store.as_mut().filter(|store| store.writable()) {
            let _ = store.grant(&pair, GrantRecord::GrantEnded { grant: name, reason });
        }
    }

    fn end_grants(&mut self, reason: GrantEndReason, ends: impl Fn(&grants::Grant) -> bool) -> usize {
        let ending = self.grants.matching(ends);
        for ordinal in &ending {
            self.end_grant(*ordinal, reason);
        }
        ending.len()
    }

    // @see docs/specs/320-approvals/spec.md [FR-3]
    // @see docs/specs/320-approvals/design.md [DES-GRANT]
    /// The grant clock could not be read. Without the elapsed time no grant can be shown to
    /// be inside its lifetime, so every grant the reading was for ends, recorded as expired,
    /// and the desktop says why.
    fn clock_failed(&mut self, ends: impl Fn(&grants::Grant) -> bool) {
        if self.end_grants(GrantEndReason::Lifetime, ends) > 0 {
            self.notice = Some(CLOCK_FAILED);
        }
    }

    /// With the vault locked and no holder left, close the endpoint unless the answer to
    /// a final release is still on its way.
    fn close_unheld(&mut self) {
        if self.locked && self.grants.held() == 0 && self.receipts.values().all(|d| d.acked) {
            let _ = self.shutdown(GrantEndReason::Locked);
        }
    }

    // @see docs/specs/320-approvals/spec.md [FR-3]
    // @see docs/specs/320-approvals/design.md [DES-GRANT]
    /// The session has no vault service to compare with, only because a save or an upgrade
    /// holds it. The vault is unchanged in the meantime as far as the broker can tell, which
    /// is not the same as a comparison that was made and failed.
    fn vault_unavailable(s: &Session) -> bool {
        s.is_busy() || s.access_service().is_none()
    }

    /// End every grant that ran out or whose plan changed, and close the endpoint when
    /// the last holder has ended while the vault is locked.
    fn keep_grants(&mut self, s: Option<&Session>, now: Instant) -> bool {
        let mut changed = false;
        let clock = if self.grants.is_empty() {
            None
        } else {
            let clock = self.grant_clock.now();
            if clock.is_none() {
                self.clock_failed(|_| true);
                changed = true;
            }
            clock
        };
        if let Some(clock) = clock {
            // Compare with the vault whenever it is open, also after an unlock that has
            // not turned local access back on: a held value must not outlive a change.
            // An idle suspension leaves the vault readable, so held grants are compared with
            // it then too. Only a vault action, which may be rewriting it, skips the look.
            // A save or upgrade that began during an idle suspension is such an action, yet
            // the desktop never freezes the broker for it: the session has no vault service
            // for the time, so the look is skipped as it is for a freeze. It is not a
            // comparison that failed, so no grant ends for it, and it is not recorded as a
            // comparison made, so the first look after it compares every grant.
            // @see docs/specs/320-approvals/spec.md [FR-3]
            // @see docs/specs/320-approvals/design.md [DES-GRANT]
            let paused = !self.locked && s.is_some_and(Self::vault_unavailable);
            let vault = s.filter(|s| !self.frozen && !paused && (!self.locked || self.same_vault(s)));
            let revision = vault.map_or(0, |s| s.revision);
            let due = self
                .grants_checked
                .is_none_or(|(checked, at)| checked != revision || now.saturating_duration_since(at) >= GRANT_RECHECK);
            for ordinal in self.grants.matching(|_| true) {
                let fault = if due {
                    self.grant_fault(vault, ordinal, clock)
                } else {
                    self.grants.spent(ordinal, clock)
                };
                if let Some(reason) = fault {
                    self.end_grant(ordinal, reason);
                    changed = true;
                }
            }
            if due {
                self.grants_checked = (!paused).then_some((revision, now));
            }
        }
        if self.locked && self.server.is_some() {
            if self.grants.held() > 0 {
                self.unheld = None;
            } else {
                let waited = now.saturating_duration_since(*self.unheld.get_or_insert(now));
                if waited >= CLOSE_GRACE || (waited >= CLOSE_SETTLE && self.receipts.values().all(|d| d.acked)) {
                    let _ = self.shutdown(GrantEndReason::Locked);
                    changed = true;
                }
            }
        }
        changed
    }

    fn stored_run_binding(&self, like: &Binding) -> Option<&str> {
        self.store
            .as_ref()?
            .state
            .bindings
            .iter()
            .find(|b| b.same_identity(like))
            .map(|b| b.id.as_str())
    }

    // @see docs/specs/320-approvals/spec.md [FR-3]
    // @see docs/specs/320-approvals/design.md [DES-GRANT]
    /// Why a grant must end now, or `None` when its whole plan still holds: time, count,
    /// program identity, project folder, template digest and bindings. `s` is the open
    /// vault, or `None` when only the holder may be used.
    fn grant_fault(&self, s: Option<&Session>, ordinal: u64, elapsed: Duration) -> Option<GrantEndReason> {
        if let Some(reason) = self.grants.spent(ordinal, elapsed) {
            return Some(reason);
        }
        let grant = self.grants.get(ordinal)?;
        let terms = &grant.terms;
        if terms.program.canonicalize().ok().as_ref() != Some(&terms.program)
            || launch::Identity::executable(&terms.program).ok().as_ref() != Some(&terms.identity)
        {
            return Some(GrantEndReason::ProgramChanged);
        }
        if terms.scope.recheck().is_err() {
            return Some(GrantEndReason::TemplateChanged);
        }
        let Some(s) = s else {
            // No vault to compare with: the stored bindings and the holder are checked. The
            // entry revisions and the bound values cannot be read without the vault, so they
            // are compared at the first look at the open vault, before anything is served.
            let kept = terms.bindings.iter().all(|b| {
                self.stored_run_binding(b) == Some(b.id.as_str())
                    && terms.holder.as_ref().is_none_or(|holder| holder.value(&b.id).is_some())
            });
            if !kept {
                return Some(GrantEndReason::BindingChanged);
            }
            // Without a holder a grant waits out a suspension, and never outlasts a lock.
            return (terms.holder.is_none() && self.locked).then_some(GrantEndReason::Locked);
        };
        // Fail closed: a vault that cannot be read is a comparison that cannot be made.
        let Ok((svc, _, _)) = vault(s) else {
            return Some(GrantEndReason::BindingChanged);
        };
        // Every covered entry must be exactly as it was at approval: not moved, nor a group
        // above it, not recycled, deleted or expired, and no field, tag or attachment edited,
        // whether the binding reads it or not. This runs before the bindings are looked up,
        // so an entry that is gone ends the grant as a change to the entry. A revision that
        // cannot be computed is a change. With no vault open the check waits: see above.
        let unchanged = covered_entries(&terms.bindings).is_ok_and(|entries| {
            entries.len() == terms.revisions.len()
                && entries
                    .iter()
                    .zip(&terms.revisions)
                    .all(|(entry, (approved_entry, approved))| {
                        entry == approved_entry
                            && svc
                                .access_entry_revision(*entry, &terms.salt, clock())
                                .is_ok_and(|current| current == *approved)
                    })
        });
        if !unchanged {
            return Some(grants::ENTRY_CHANGED);
        }
        for b in &terms.bindings {
            let current = self.binding(
                s,
                &terms.scope.project,
                terms.scope.environment.as_deref(),
                &b.alias,
                true,
            );
            if !current.is_ok_and(|current| current.id == b.id) {
                return Some(GrantEndReason::BindingChanged);
            }
            // The bound field must hold what it held at approval. A changed, missing or
            // unreadable field ends the grant, so a held value is never served stale and
            // a new value is never released without a prompt. Any failure counts as changed.
            // The entry revision above already covers this field. This check is kept: it
            // compares the bound value itself, whatever the revision's encoding, and it is
            // the direct proof that a holder's copy still equals the vault.
            let same = field_id(b)
                .ok()
                .and_then(|entry| svc.read_access_field(entry, &b.field, clock()).ok())
                .zip(terms.marks.get(&b.id))
                .is_some_and(|(current, approved)| grants::mark(&terms.salt, &current) == *approved);
            if !same {
                return Some(GrantEndReason::BindingChanged);
            }
        }
        None
    }

    /// Record a new grant and count the approved release as its first use. Both records
    /// are written before the grant can release anything.
    fn open_grant(&mut self, terms: grants::Terms) -> Result<(Release, u64), Code> {
        // A lifetime needs a start. Without a clock reading no grant is created and the
        // approved request fails.
        let Some(now) = self.grant_clock.now() else {
            self.notice = Some(CLOCK_FAILED);
            return Err(Code::Unavailable);
        };
        let (pair, expires_at, lifetime_secs, after_lock) = (
            terms.pair.clone(),
            terms.expires_at,
            terms.lifetime_secs,
            terms.holder.is_some(),
        );
        let project = terms.scope.project.display().to_string();
        let environment = terms.scope.environment.clone();
        let ordinal = self.grants.create(terms, now).map_err(|_| Code::Unavailable)?;
        let Some((grant, use_limit)) = self.grants.get(ordinal).map(|grant| (grant.name(), grant.limit)) else {
            return Err(Code::Unavailable);
        };
        let created = GrantRecord::GrantCreated(GrantCreated {
            grant: grant.clone(),
            pair: pair.clone(),
            project,
            environment,
            lifetime_secs,
            use_limit,
            after_lock,
        });
        let recorded = self
            .grants
            .take_use(ordinal, now)
            .map_err(|_| Code::Unavailable)
            .and_then(|used| {
                let store = self.storage()?;
                store.grant(&pair, created).map_err(|_| Code::Unavailable)?;
                store
                    .grant(&pair, GrantRecord::GrantUsed { grant, used })
                    .map_err(|_| Code::Unavailable)?;
                Ok(used)
            });
        match recorded {
            Ok(used) => Ok((
                Release::Granted {
                    expires_at,
                    used,
                    use_limit,
                },
                ordinal,
            )),
            Err(code) => {
                self.end_grant(ordinal, GrantEndReason::HistoryWriteFailed);
                Err(code)
            }
        }
    }

    // @see docs/specs/320-approvals/spec.md [FR-3]
    // @see docs/specs/320-approvals/design.md [DES-GRANT]
    /// Release under a grant that covers this exact plan, with no prompt. `Ok(None)`: no
    /// grant covers the request, or the one that did has just ended.
    ///
    /// The steps are those of an approved release: the pair's pending slot is respected,
    /// the intent is journalled, the plan is rechecked, the use is recorded under the
    /// grant's name, and only then is a value read. `s` is the open vault. With `None` the
    /// values come from the grant's holder.
    fn grant_release(
        &mut self,
        s: Option<&Session>,
        route: &Arc<Route>,
        asked: &grants::Asked<'_>,
    ) -> Result<Option<ResultBody>, Code> {
        let (pair, environment) = (asked.pair, asked.environment);
        // Without the vault only a holder can serve. Any other grant waits.
        let Some(ordinal) = self.grants.covering(asked, s.is_none()) else {
            return Ok(None);
        };
        // One release at a time per connection. A client that takes releases and never
        // acknowledges them would otherwise pile up unresolved records, which are never
        // rotated out, until the journal accepts no write from anyone.
        if self
            .receipts
            .iter()
            .any(|((connection, _), delivery)| *connection == route.connection && !delivery.acked)
        {
            return Err(Code::Busy);
        }
        let Some(clock) = self.grant_clock.now() else {
            // The lifetime cannot be checked, so the grant ends and the request is treated
            // as one no grant covers.
            self.clock_failed(|grant| grant.ordinal == ordinal);
            return Ok(None);
        };
        // Before anything is written: a grant that ran out or whose plan changed ends
        // here, and the request is treated as one no grant covers.
        if let Some(reason) = self.grant_fault(s, ordinal, clock) {
            self.end_grant(ordinal, reason);
            // Another approval of the same command, at another level, may still cover it.
            return self.grant_release(s, route, asked);
        }
        let Some(grant) = self.grants.get(ordinal) else {
            return Ok(None);
        };
        let scope: Vec<String> = grant.terms.bindings.iter().map(|b| b.id.clone()).collect();
        let name = grant.name();
        let intent = self.storage().and_then(|store| {
            store
                .granted_intent(pair, scope, environment.map(str::to_owned))
                .map_err(|_| Code::Unavailable)
        });
        let event = match intent {
            Ok(event) => event,
            Err(code) => {
                self.end_grant(ordinal, GrantEndReason::HistoryWriteFailed);
                return Err(code);
            }
        };
        // The recheck of an approved release, after the intent is durable.
        if let Some(reason) = self.grant_fault(s, ordinal, clock) {
            let _ = self.finish(&event, "failed", None);
            self.end_grant(ordinal, reason);
            return Err(Code::PlanChanged);
        }
        let used = match self.grants.take_use(ordinal, clock) {
            Ok(used) => used,
            Err(reason) => {
                let _ = self.finish(&event, "failed", None);
                self.end_grant(ordinal, reason);
                return Err(Code::PlanChanged);
            }
        };
        let recorded = self.storage().and_then(|store| {
            store
                .grant(pair, GrantRecord::GrantUsed { grant: name, used })
                .map_err(|_| Code::Unavailable)
        });
        if let Err(code) = recorded {
            // No record, no release. The store accepts nothing more, so the grant ends too.
            self.end_grant(ordinal, GrantEndReason::HistoryWriteFailed);
            return Err(code);
        }
        let body = self.grant_body(s, ordinal, used, &route.id);
        let body = match body {
            Ok(body) => body,
            Err(code) => {
                let _ = self.finish(&event, "failed", None);
                self.end_grant(ordinal, GrantEndReason::BindingChanged);
                return Err(code);
            }
        };
        let mut last = false;
        if let Some(grant) = self.grants.get_mut(ordinal) {
            if s.is_none() {
                let at = jiff::Timestamp::now().to_string();
                grant.unattended.count += 1;
                grant.unattended.first.get_or_insert_with(|| at.clone());
                grant.unattended.last = Some(at);
            }
            last = grant.used >= grant.limit;
        }
        if last {
            // The count is spent. End now, so the holder does not outlive its last use.
            self.end_grant(ordinal, GrantEndReason::UseCount);
        }
        // Acknowledged releases of this connection are settled. Only the new one is kept.
        self.receipts
            .retain(|(connection, _), delivery| *connection != route.connection || !delivery.acked);
        self.receipts
            .insert((route.connection, route.id.clone()), Delivery { event, acked: false });
        Ok(Some(body))
    }

    /// Build the answer of one use. Literals come from the template that was just
    /// rechecked. Bound values come from the open vault, or from the holder without one.
    fn grant_body(&self, s: Option<&Session>, ordinal: u64, used: u32, request: &str) -> Result<ResultBody, Code> {
        let grant = self.grants.get(ordinal).ok_or(Code::PlanChanged)?;
        let terms = &grant.terms;
        let parsed = terms.scope.recheck()?;
        let mut env = BTreeMap::new();
        for (key, val) in parsed.entries() {
            let value = match val {
                Value::Literal(v) => Secret::new(v.to_string()),
                Value::Alias(alias) => {
                    let b = terms
                        .bindings
                        .iter()
                        .find(|b| &b.alias == alias)
                        .ok_or(Code::MissingBinding)?;
                    match (s, &terms.holder) {
                        (Some(s), _) => Secret::new(
                            vault(s)?
                                .0
                                .read_access_field(field_id(b)?, &b.field, clock())
                                .map_err(|_| Code::BindingChanged)?
                                .as_str()
                                .into(),
                        ),
                        (None, Some(holder)) => {
                            Secret::new(holder.value(&b.id).ok_or(Code::BindingChanged)?.as_str().into())
                        }
                        (None, None) => return Err(Code::Locked),
                    }
                }
            };
            env.insert(key.clone(), value);
        }
        bounded(
            request,
            ResultBody::Released {
                pairing_use: self.stated_use(&terms.pair),
                env,
                release: Release::Granted {
                    expires_at: terms.expires_at,
                    used,
                    use_limit: grant.limit,
                },
            },
        )
    }

    // @see docs/specs/320-approvals/spec.md [FR-4]
    // @see docs/specs/320-approvals/design.md [DES-LOCK]
    /// Requests while the vault is locked or local access is idle. A run that a held
    /// grant covers is released from its holder, and its receipt is accepted. Every other
    /// request receives `refusal`, whatever it names, so nothing is learned from the answer.
    fn held_only(
        &mut self,
        route: &Arc<Route>,
        op: Operation,
        refusal: Code,
        _now: Instant,
    ) -> Result<Option<ResultBody>, Code> {
        let conn = route.connection;
        let Some((pair, Role::Terminal)) = self.peers.get(&conn).cloned() else {
            return Err(refusal);
        };
        match op {
            Operation::Launch {
                project,
                environment,
                executable,
                argv,
                masking,
            } => {
                self.admit(conn, Some(&pair))?;
                // No answer of its own: a locked desktop tells nothing.
                let masking = self.applied(&pair, masking).ok_or(refusal)?;
                let (Ok(project), Ok(program)) = (
                    launch::project(Path::new(&project)),
                    PathBuf::from(executable).canonicalize(),
                ) else {
                    return Err(refusal);
                };
                let asked = grants::Asked {
                    pair: &pair,
                    project: &project,
                    environment: environment.as_deref(),
                    program: &program,
                    argv: &argv,
                    masking,
                };
                self.grant_release(None, route, &asked)?.map(Some).ok_or(refusal)
            }
            Operation::LaunchAck { .. } | Operation::LaunchFailed { .. } => self.receipt(conn, op),
            _ => Err(refusal),
        }
    }

    // @see docs/specs/300-local-access/spec.md [FR-5]
    // @see docs/specs/300-local-access/design.md [DES-STORE]
    // @see docs/specs/320-approvals/spec.md [FR-2]
    // @see docs/specs/320-approvals/design.md [DES-RELEASE]
    /// Record the client's receipt of a release, or its report that the program did not start.
    fn receipt(&mut self, conn: u64, op: Operation) -> Result<Option<ResultBody>, Code> {
        match op {
            Operation::LaunchAck { request } => {
                let d = self
                    .receipts
                    .get_mut(&(conn, request))
                    .filter(|d| !d.acked)
                    .ok_or(Code::Replay)?;
                d.acked = true;
                let event = d.event.clone();
                self.finish(&event, "delivered", Some("received"))?;
                Ok(Some(ResultBody::Authenticated))
            }
            Operation::LaunchFailed { request } => {
                let key = (conn, request);
                let d = self.receipts.get(&key).filter(|d| d.acked).ok_or(Code::Replay)?;
                let event = d.event.clone();
                self.receipts.remove(&key);
                self.finish(&event, "delivered", Some("received; execution failed"))?;
                Ok(Some(ResultBody::Authenticated))
            }
            _ => Err(Code::WrongCapability),
        }
    }

    /// Answer `list_projects`: every project and environment of the open vault with its
    /// template declarations. Names and states only. No value, title, entry or field.
    fn listed_projects(&self, s: &Session, only: Option<&BTreeSet<ProjectKey>>) -> Vec<protocol::ListedEnvironment> {
        self.project_keys()
            .into_iter()
            .filter(|key| only.is_none_or(|keys| keys.contains(key)))
            .filter_map(|key| {
                let project = key.path.to_str()?.to_owned();
                let environment = key.environment.as_deref();
                let readable = launch::project(&key.path).ok().as_ref() == Some(&key.path);
                let aliases = readable
                    .then(|| launch::read_template(&key.path, environment).ok())
                    .flatten()
                    .and_then(|(parsed, _)| {
                        let rows: Vec<_> = parsed
                            .entries()
                            .iter()
                            .filter_map(|(name, value)| match value {
                                Value::Alias(alias) => Some(protocol::ListedAlias {
                                    name: alias.clone(),
                                    key: name.clone(),
                                    state: if self.binding(s, &key.path, environment, alias, true).is_ok() {
                                        BindingState::Ready
                                    } else {
                                        BindingState::Missing
                                    },
                                }),
                                Value::Literal(_) => None,
                            })
                            .collect();
                        let fits = rows.len() <= protocol::MAX_LISTED_ALIASES
                            && rows.iter().all(|row| {
                                row.name.len() <= protocol::MAX_LISTED_NAME
                                    && row.key.len() <= protocol::MAX_LISTED_NAME
                            });
                        fits.then_some(rows)
                    });
                let state = if self.served(&key.path, environment).is_err() {
                    protocol::ProjectState::Paused
                } else if aliases.is_none() {
                    protocol::ProjectState::Unreadable
                } else {
                    protocol::ProjectState::Active
                };
                Some(protocol::ListedEnvironment {
                    project,
                    environment: key.environment,
                    state,
                    aliases: aliases.unwrap_or_default(),
                })
            })
            .collect()
    }
}

fn held_run(grant: &grants::Grant, seen: grants::Unattended, ended: Option<GrantEndReason>) -> Option<HeldRun> {
    let (first, last) = (seen.first?, seen.last?);
    Some(HeldRun {
        project: ProjectKey {
            path: grant.terms.scope.project.clone(),
            environment: grant.terms.scope.environment.clone(),
        },
        program: grant.terms.program.display().to_string(),
        arguments: grant.terms.argv.clone(),
        count: seen.count,
        first,
        last,
        ended,
    })
}

/// Test access to grants. Debug builds only: local access itself is not offered in others.
#[cfg(debug_assertions)]
impl DesktopAccess {
    /// Replace the grant clock with one the test moves, in milliseconds.
    pub(crate) fn set_grant_clock(&mut self, millis: Arc<std::sync::atomic::AtomicU64>) {
        self.grant_clock = grants::Continuous::new(Box::new(move || {
            Some(Duration::from_millis(millis.load(std::sync::atomic::Ordering::Acquire)))
        }));
    }

    /// SHA-256 of every value in every holder: all the field values this broker keeps.
    /// A test compares digests, so no value leaves the process.
    pub(crate) fn held_value_digests(&self) -> Vec<[u8; 32]> {
        use sha2::Digest as _;
        self.grants
            .iter()
            .filter_map(|grant| grant.terms.holder.as_ref())
            .flat_map(grants::Holder::values)
            .map(|value| sha2::Sha256::digest(value.as_str().as_bytes()).into())
            .collect()
    }
}
fn bounded(id: &str, body: ResultBody) -> Result<ResultBody, Code> {
    use oxidevault_access::protocol::{Outcome, Reply, write_reply};
    let reply = Reply::success(id, body).map_err(|_| Code::InvalidRequest)?;
    write_reply(&mut std::io::sink(), &reply).map_err(|_| Code::ResultTooLarge)?;
    if let Outcome::Success(body) = reply.into_outcome() {
        Ok(body)
    } else {
        Err(Code::Unavailable)
    }
}

// These tests drive the real broker, which `enable` refuses outside Apple silicon development
// builds, so they carry the same gate as the workflow end-to-end test. The plain `cfg(test)` stays
// on its own line so that tooling still recognises a test module.
#[cfg(test)]
#[cfg(all(target_os = "macos", target_arch = "aarch64", debug_assertions))]
mod tests {
    mod exact_tests;
    mod git_tests;
    mod grant_tests;
    mod worktree_tests;

    use std::os::unix::net::UnixStream;

    use gpui::{AppContext as _, Entity, TestAppContext};
    use oxidevault_access::protocol::{Outcome as Answer, Reply};
    use oxidevault_core::{Command, Credentials, CustomField, EntryEdit};

    use super::*;

    #[test]
    fn pending_count_uses_the_same_deadline_as_the_desktop() {
        let mut access = DesktopAccess::at(PathBuf::new());
        let (route, _client, _replies) = Route::for_test(1, "r1");
        let start = Instant::now();
        access
            .show_project(&Arc::new(route), "synthetic", "/synthetic/project", None, start)
            .expect("queue a project request");
        // Advance only the desktop clock. The queue still holds the request for expiry auditing.
        let deadline = start + policy::TIMEOUT;
        assert_eq!(access.pending_approvals(deadline - Duration::from_millis(1)), 1);
        assert_eq!(access.pending_approvals(deadline), 0);
    }

    struct Desk {
        setup_connections: Vec<UnixStream>,
        temp: tempfile::TempDir,
        access: DesktopAccess,
        session: Entity<Session>,
        project: PathBuf,
        entries: [EntryId; 2],
    }

    /// A broker over a copy of the synthetic vault, with a private profile and an empty project.
    fn desk(cx: &mut TestAppContext) -> Desk {
        desk_from("interop-sample.kdbx", cx)
    }

    fn desk_from(fixture: &str, cx: &mut TestAppContext) -> Desk {
        let temp = tempfile::Builder::new()
            .prefix("ov-model-")
            .tempdir_in("/private/tmp")
            .expect("short private directory");
        crate::prefs::set_file_override(temp.path().join("prefs.conf"));
        let vault = temp.path().join("vault.kdbx");
        let source = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../fixtures/kdbx")
            .join(fixture);
        fs::copy(source, &vault).expect("synthetic vault");
        let service = VaultService::unlock(&vault, Credentials::password("ov-fixture-password".to_owned().into()))
            .expect("unlock synthetic vault");
        let session = cx.new(|cx| Session::new(service, cx));
        let entries = session.read_with(cx, |s, _| [s.results[0].id, s.results[1].id]);
        fs::create_dir(temp.path().join("project")).expect("project");
        let project = temp.path().join("project").canonicalize().expect("canonical project");
        let mut access = DesktopAccess::at(temp.path().join("profile"));
        // The console belongs to this user whoever runs the tests. The user switch tests
        // set their own owner.
        access.console_owner = Box::new(|| Some(nix::unistd::geteuid().as_raw()));
        // Most tests answer many cards in a moment. The limiter's own tests turn it on.
        access.limiter = limiter::Limiter::off();
        session.read_with(cx, |s, _| access.enable(s)).expect("enable");
        Desk {
            setup_connections: vec![],
            temp,
            access,
            session,
            project,
            entries,
        }
    }

    // @see docs/specs/310-project-bindings/spec.md [FR-3]
    // @see docs/specs/310-project-bindings/design.md [DES-BIND]
    #[gpui::test]
    fn binding_requires_the_enrolled_directory_that_the_picker_opened(cx: &mut TestAppContext) {
        let mut desk = desk(cx);
        desk.template(None, "SAMPLE={{sample}}\n");
        let key = desk.key(None);
        let picker = BindingProject::open(&key).unwrap();
        let id = desk.entries[0];
        let save = |desk: &mut Desk, cx: &mut TestAppContext| {
            desk.session.read_with(cx, |s, _| {
                desk.access
                    .bind(s, &picker, "sample", id, "Password", BindingPurpose::Run)
            })
        };
        assert!(save(&mut desk, cx).is_err());
        desk.session
            .read_with(cx, |s, _| desk.access.add_project(s, &key.path, None))
            .unwrap();
        let old = desk.temp.path().join("moved");
        fs::rename(&key.path, &old).unwrap();
        fs::create_dir(&key.path).unwrap();
        desk.template(None, "SAMPLE={{sample}}\n");
        assert!(save(&mut desk, cx).is_err());
        fs::rename(&key.path, desk.temp.path().join("replacement")).unwrap();
        std::os::unix::fs::symlink(&old, &key.path).unwrap();
        assert!(save(&mut desk, cx).is_err());
        assert!(desk.access.project_bindings(&key.path, None).is_empty());
        assert!(!desk.access.known(&old, None));
    }

    #[gpui::test]
    fn workflow_bindings_require_the_unnamed_environment(cx: &mut TestAppContext) {
        let mut desk = desk(cx);
        desk.template(Some("default"), "CI={{ci_status}}\n");
        let key = desk.key(Some("default"));
        let picker = BindingProject::open(&key).unwrap();
        desk.session.read_with(cx, |s, _| {
            desk.access.add_project(s, &key.path, Some("default")).unwrap();
            let workflow = BindingPurpose::Workflow {
                owner: "fixture".into(),
                repo: "sample".into(),
                workflow: "check.yml".into(),
            };
            assert!(
                desk.access
                    .bind(s, &picker, "ci_status", desk.entries[0], "Password", workflow)
                    .is_err()
            );
        });
        assert!(desk.access.project_bindings(&key.path, Some("default")).is_empty());
    }

    impl Desk {
        fn template(&self, environment: Option<&str>, text: &str) {
            let name = template::file_name(environment).expect("environment name");
            fs::write(self.project.join(name), text).expect("template");
        }

        fn bind(&mut self, environment: Option<&str>, alias: &str, entry: usize, field: &str, cx: &mut TestAppContext) {
            let (key, id) = (self.key(environment), self.entries[entry]);
            let access = &mut self.access;
            self.session
                .read_with(cx, |s, _| {
                    if !access.known(&key.path, environment) {
                        access.add_project(s, &key.path, environment)?;
                    }
                    access.bind(s, &BindingProject::open(&key)?, alias, id, field, BindingPurpose::Run)
                })
                .expect("bind");
        }

        /// Pair a client in the store and authenticate one connection as it.
        fn client(&mut self, connection: u64, role: Role, label: &str) -> String {
            let pair = self
                .access
                .storage()
                .expect("store")
                .add_pair(role, label, &random_id())
                .expect("pair");
            self.access.peers.insert(connection, (pair.clone(), role));
            pair
        }

        fn send(&mut self, connection: u64, op: Operation, cx: &mut TestAppContext) -> Sent {
            self.send_at(connection, op, Instant::now(), cx)
        }

        fn send_at(&mut self, connection: u64, op: Operation, now: Instant, cx: &mut TestAppContext) -> Sent {
            let (route, peer, replies) = Route::for_test(connection, "r1");
            if matches!(op, Operation::ShowProject { .. }) {
                self.setup_connections.push(peer.try_clone().unwrap());
            }
            let route = Arc::new(route);
            let access = &mut self.access;
            let result = self
                .session
                .read_with(cx, |s, _| access.request(Some(s), &route, op, now));
            Sent {
                result,
                _peer: peer,
                replies,
            }
        }

        fn show(&mut self, connection: u64, path: &Path, environment: Option<&str>, cx: &mut TestAppContext) -> Sent {
            self.send(
                connection,
                Operation::ShowProject {
                    project: path.to_str().expect("test path").into(),
                    environment: environment.map(str::to_owned),
                },
                cx,
            )
        }

        fn key(&self, environment: Option<&str>) -> ProjectKey {
            ProjectKey {
                path: self.project.clone(),
                environment: environment.map(str::to_owned),
            }
        }

        fn aliases(&self, environment: Option<&str>, cx: &mut TestAppContext) -> ProjectAliases {
            let key = self.key(environment);
            self.session.read_with(cx, |s, _| self.access.project_aliases(s, &key))
        }

        fn projects(&self, cx: &mut TestAppContext) -> Vec<ProjectRow> {
            self.session.read_with(cx, |s, _| self.access.projects(s))
        }

        fn edit(&self, entry: usize, change: impl FnOnce(&mut EntryEdit), cx: &mut TestAppContext) {
            let id = self.entries[entry];
            self.session.update(cx, |s, cx| {
                let Ok(oxidevault_core::Outcome::Entry(detail)) = s.execute(Command::Entry(id), cx) else {
                    panic!("entry detail");
                };
                let mut edit = EntryEdit::from(&*detail);
                change(&mut edit);
                s.execute(Command::UpdateEntry { id, edit }, cx).expect("update entry");
            });
        }

        /// After a failed write every request is refused, since no intent can be recorded.
        fn client_refused(&mut self) {
            assert_eq!(self.access.storage().err(), Some(Code::Unavailable));
            assert!(self.access.unbind("any").is_err());
        }

        fn journal(&self) -> String {
            fs::read_to_string(self.temp.path().join("profile/policy.log")).expect("journal")
        }
    }

    struct Sent {
        result: Result<Option<ResultBody>, Refusal>,
        _peer: UnixStream,
        replies: mpsc::Receiver<(u64, Reply)>,
    }

    impl Sent {
        fn code(&self) -> Option<Code> {
            match self.result {
                Err(Refusal::Code(code) | Refusal::Wait(code, _)) => Some(code),
                Ok(_) => None,
            }
        }

        fn shown(&self) -> bool {
            matches!(self.result, Ok(Some(ResultBody::Shown)))
        }

        fn reply(&self) -> Answer {
            self.replies.try_recv().expect("reply").1.into_outcome()
        }
    }

    fn operations(access: &DesktopAccess) -> Vec<HistoryOperation> {
        access.history_rows().iter().map(|row| row.operation).collect()
    }

    #[derive(Default)]
    struct Posted(usize);

    impl notify::Sink for Posted {
        fn ask_permission(&mut self) {}

        fn request_waiting(&mut self) {
            self.0 += 1;
        }

        fn pending_count(&mut self, _: usize) {}
    }

    impl Desk {
        /// Authenticate another connection as an existing pair.
        fn attach(&mut self, connection: u64, pair: &str, role: Role) {
            self.access.peers.insert(connection, (pair.to_owned(), role));
        }

        fn run(&mut self, connection: u64, project: &Path, executable: &str, cx: &mut TestAppContext) -> Sent {
            self.send(
                connection,
                Operation::Launch {
                    masking: oxidevault_access::protocol::Masking::Off,
                    project: project.to_str().expect("test path").into(),
                    environment: None,
                    executable: executable.into(),
                    argv: vec![],
                },
                cx,
            )
        }

        fn launch(&mut self, connection: u64, cx: &mut TestAppContext) -> Sent {
            let project = self.project.clone();
            self.run(connection, &project, "/bin/echo", cx)
        }

        fn fill(&mut self, connection: u64, cx: &mut TestAppContext) -> Sent {
            self.send(
                connection,
                Operation::PrepareFill {
                    tab_id: 1,
                    document_id: "d1".into(),
                    origin: "https://login.example.com".into(),
                    action: "https://login.example.com/login".into(),
                    nonce: "n1".into(),
                    fields: FillFields::Both,
                },
                cx,
            )
        }

        fn decide(&mut self, id: ApprovalId, allow: bool, now: Instant, cx: &mut TestAppContext) -> Result<(), String> {
            let access = &mut self.access;
            self.session.read_with(cx, |s, _| access.decide(id, allow, s, now))
        }

        fn tick(&mut self, now: Instant, cx: &mut TestAppContext) -> bool {
            let access = &mut self.access;
            self.session.read_with(cx, |s, _| access.tick(Some(s), now))
        }

        /// What the desktop's watch does on each look: announce every new waiting request once.
        fn announce(&self, watch: &mut notify::Watch, sink: &mut Posted) -> usize {
            watch.observe(self.access.waiting_requests(Instant::now()), sink);
            sink.0
        }

        /// One history row per intent. A refused request must not add one.
        fn intents(&self, operation: HistoryOperation) -> usize {
            operations(&self.access).iter().filter(|op| **op == operation).count()
        }

        /// A desk whose project is ready to run, with pair A on connections 1 and 2.
        fn ready(cx: &mut TestAppContext) -> (Self, String) {
            let mut desk = desk(cx);
            desk.template(None, "SAMPLE={{sample}}\n");
            desk.bind(None, "sample", 0, "Password", cx);
            let pair = desk.client(1, Role::Terminal, "Terminal A");
            desk.attach(2, &pair, Role::Terminal);
            (desk, pair)
        }
    }

    /// The pair a run prompt names as its recipient.
    fn recipient(prompt: &PromptSummary) -> String {
        prompt.run.as_ref().expect("run prompt").recipient.clone()
    }

    #[gpui::test]
    fn overview_reports_the_queued_request_countdown_behind_another_card(cx: &mut TestAppContext) {
        let (mut desk, _) = Desk::ready(cx);
        desk.client(3, Role::Terminal, "Terminal B");
        let start = Instant::now();
        let project = desk.project.to_str().unwrap().to_owned();
        let launch = || Operation::Launch {
            masking: oxidevault_access::protocol::Masking::Off,
            project: project.clone(),
            environment: None,
            executable: "/bin/echo".into(),
            argv: vec![],
        };
        let first = desk.send_at(3, launch(), start, cx);
        let second = desk.send_at(1, launch(), start, cx);
        assert!(matches!(first.result, Ok(None)) && matches!(second.result, Ok(None)));
        let card = desk.access.pending(start + Duration::from_secs(5)).expect("first card");
        assert!(recipient(&card).starts_with("Terminal B"));
        let now = start + Duration::from_secs(19);
        let reply = desk.send_at(2, Operation::ClientOverview {}, now, cx);
        let Ok(Some(ResultBody::Overview { waiting: Some(row), .. })) = reply.result else {
            panic!("expected a waiting row for Terminal A");
        };
        assert_eq!(row.seconds_left, 41);
        assert_eq!(desk.access.pending(now).expect("same card").id, card.id);
    }

    #[gpui::test]
    fn one_pair_holds_one_pending_approval_while_it_is_queued_and_while_it_is_visible(cx: &mut TestAppContext) {
        // `behind`: pair A's request waits behind another pair's visible prompt.
        for behind in [false, true] {
            let (mut desk, pair) = Desk::ready(cx);
            desk.client(3, Role::Terminal, "Terminal B");
            desk.client(4, Role::Terminal, "Terminal C");
            let browser = desk.client(5, Role::Browser, "Browser D");
            desk.attach(6, &browser, Role::Browser);
            let (mut watch, mut sink) = (notify::Watch::default(), Posted::default());
            let now = Instant::now();
            let _head = behind.then(|| {
                let head = desk.launch(4, cx);
                assert!(matches!(head.result, Ok(None)));
                assert!(recipient(&desk.access.pending(now).expect("head")).starts_with("Terminal C"));
                head
            });
            let first = desk.launch(1, cx);
            assert!(matches!(first.result, Ok(None)), "behind: {behind}");
            let visible = desk.access.pending(now).expect("visible prompt");
            assert_eq!(recipient(&visible).starts_with("Terminal A"), !behind);
            let held = desk.access.queue.holder(&pair).expect("pair A holds its slot");
            assert_eq!(held == visible.id, !behind);
            let posted = desk.announce(&mut watch, &mut sink);
            assert_eq!(posted, 1 + usize::from(behind));
            let (journal, cards) = (desk.journal(), desk.access.waiting.len());

            // Every request from pair A's other connection that needs a decision is refused.
            // Each would fail with another code if the broker had looked at the project, the
            // template, the program or a binding first, so `busy` shows it looked at nothing.
            let absent = desk.temp.path().join("absent");
            let project = desk.project.clone();
            let refused = [
                desk.launch(2, cx),
                desk.run(2, &absent, "/bin/echo", cx),
                desk.run(2, &project, "/synthetic/missing-program", cx),
                desk.send(
                    2,
                    Operation::WorkflowStatus {
                        project: project.to_str().expect("test path").into(),
                        binding: "unbound".into(),
                        revision: "0".repeat(40),
                    },
                    cx,
                ),
                // A new project request is a prompt too.
                desk.show(2, &absent, None, cx),
            ];
            for sent in &refused {
                assert_eq!(sent.code(), Some(Code::Busy), "behind: {behind}");
                assert!(sent.replies.try_recv().is_err(), "nothing was dispatched");
            }
            // No intent, no card and no notification: the journal is byte for byte the same.
            assert_eq!(desk.journal(), journal);
            assert_eq!(desk.access.waiting.len(), cards);
            assert!(
                desk.access
                    .queue
                    .live(Instant::now())
                    .all(|(_, item)| !matches!(item, Decision::Project(_)))
            );
            assert_eq!(desk.announce(&mut watch, &mut sink), posted);
            assert_eq!(desk.access.queue.holder(&pair), Some(held));
            assert_eq!(desk.intents(HistoryOperation::Run), cards);
            assert!(first.replies.try_recv().is_err(), "the first request still waits");
            // Requests that need no decision are not refused by the slot.
            let check = desk.send(
                2,
                Operation::CheckBindings {
                    project: project.to_str().expect("test path").into(),
                    environment: None,
                },
                cx,
            );
            assert!(matches!(check.result, Ok(Some(ResultBody::Bindings { .. }))));

            // A different pair queues and is announced once.
            let other = desk.launch(3, cx);
            assert!(matches!(other.result, Ok(None)));
            assert_eq!(desk.announce(&mut watch, &mut sink), posted + 1);
            assert_eq!(desk.access.waiting.len(), cards + 1);

            // The same holds for a browser pair asking to fill.
            let fill = desk.fill(5, cx);
            assert!(matches!(fill.result, Ok(None)));
            let journal = desk.journal();
            let second = desk.fill(6, cx);
            assert_eq!(second.code(), Some(Code::Busy));
            assert_eq!(desk.journal(), journal);
            assert_eq!(desk.announce(&mut watch, &mut sink), posted + 2);
            assert_eq!(desk.access.waiting.len(), cards + 2);
        }
    }

    #[derive(Clone, Copy, Debug, Eq, PartialEq)]
    enum End {
        Approved,
        ApprovedThenRefusedAtRelease,
        Denied,
        TimedOut,
        ExpiredInQueue,
        Disconnected,
        Disabled,
        Suspended,
        Revoked,
        BindingEdited,
        VaultChanged,
    }

    #[gpui::test]
    fn each_terminal_path_frees_the_pair_slot_for_a_new_request(cx: &mut TestAppContext) {
        for end in [
            End::Approved,
            End::ApprovedThenRefusedAtRelease,
            End::Denied,
            End::TimedOut,
            End::ExpiredInQueue,
            End::Disconnected,
            End::Disabled,
            End::Suspended,
            End::Revoked,
            End::BindingEdited,
            End::VaultChanged,
        ] {
            let (mut desk, pair) = Desk::ready(cx);
            let now = Instant::now();
            // For expiry in the queue, another pair's prompt is the visible one.
            let _head = (end == End::ExpiredInQueue).then(|| {
                desk.client(4, Role::Terminal, "Terminal C");
                let head = desk.launch(4, cx);
                assert!(matches!(head.result, Ok(None)));
                head
            });
            let first = desk.launch(1, cx);
            assert!(matches!(first.result, Ok(None)), "{end:?}");
            let prompt = desk.access.pending(now).expect("prompt");
            let old = desk.access.queue.holder(&pair).expect("slot");
            assert_eq!(old == prompt.id, end != End::ExpiredInQueue);
            assert_eq!(desk.launch(2, cx).code(), Some(Code::Busy), "{end:?}");
            let intents = desk.intents(HistoryOperation::Run);

            let mut later = now;
            let mut answer = None;
            let mut first = Some(first);
            let reply = |first: &Option<Sent>| first.as_ref().expect("first request").reply();
            match end {
                End::Approved => {
                    desk.decide(old, true, now, cx).expect("approve");
                    assert!(matches!(reply(&first), Answer::Success(ResultBody::Released { .. })));
                }
                End::ApprovedThenRefusedAtRelease => {
                    desk.template(None, "SAMPLE={{sample}}\nCHANGED=yes\n");
                    assert!(desk.decide(old, true, now, cx).is_err());
                    answer = Some(Code::PlanChanged);
                }
                End::Denied => {
                    desk.decide(old, false, now, cx).expect("deny");
                    answer = Some(Code::Denied);
                }
                End::TimedOut | End::ExpiredInQueue => {
                    later = now + Duration::from_secs(61);
                    assert!(desk.tick(later, cx));
                    answer = Some(Code::Expired);
                }
                End::Disconnected => {
                    // The client goes away. The next tick notices and cancels its request.
                    first = None;
                    assert!(desk.tick(now, cx));
                }
                End::Disabled => {
                    // Lock and vault switch end here too.
                    desk.access.disable().expect("disable");
                    let access = &mut desk.access;
                    desk.session.read_with(cx, |s, _| access.enable(s)).expect("enable");
                }
                End::Suspended => {
                    desk.access.suspend();
                    assert_eq!(desk.launch(2, cx).code(), Some(Code::Unpaired));
                    desk.access.resume();
                }
                End::Revoked => desk.access.revoke_client(&pair).expect("revoke"),
                End::BindingEdited => desk.bind(None, "sample", 1, "Password", cx),
                End::VaultChanged => {
                    desk.edit(1, |edit| edit.title = "Synthetic changed title".into(), cx);
                    let revision = desk.session.read_with(cx, |s, _| s.revision);
                    assert!(desk.access.observe_revision(revision));
                }
            }
            if let Some(code) = answer {
                assert!(matches!(reply(&first), Answer::Failure(c) if c == code), "{end:?}");
            }
            assert_eq!(desk.access.queue.holder(&pair), None, "{end:?}");
            assert!(desk.access.waiting.iter().all(|w| w.id != old), "{end:?}");

            // The same pair claims the freed slot from its other connection, when it is
            // still authorized. A revoked pair is not, and another pair can queue.
            let next = if end == End::Revoked {
                assert!(desk.access.clients().is_empty());
                assert_eq!(desk.launch(2, cx).code(), Some(Code::Unpaired));
                desk.client(2, Role::Terminal, "Terminal E")
            } else {
                desk.attach(2, &pair, Role::Terminal);
                pair.clone()
            };
            let second = desk.launch(2, cx);
            assert!(matches!(second.result, Ok(None)), "{end:?}: {:?}", second.code());
            let new = desk.access.queue.holder(&next).expect("new slot");
            assert_ne!(new, old, "{end:?}");
            assert_eq!(desk.intents(HistoryOperation::Run), intents + 1, "{end:?}");
            // The earlier ticket cannot decide or release the new request.
            assert!(desk.decide(old, true, later, cx).is_err(), "{end:?}");
            assert!(desk.decide(old, false, later, cx).is_err(), "{end:?}");
            assert_eq!(desk.access.queue.holder(&next), Some(new), "{end:?}");
            desk.attach(7, &next, Role::Terminal);
            assert_eq!(desk.launch(7, cx).code(), Some(Code::Busy), "{end:?}");
            assert!(second.replies.try_recv().is_err(), "{end:?}");
        }
    }

    #[gpui::test]
    fn a_late_cleanup_from_the_previous_request_cannot_clear_the_new_slot(cx: &mut TestAppContext) {
        let (mut desk, pair) = Desk::ready(cx);
        let now = Instant::now();
        let first = desk.launch(1, cx);
        let old = desk.access.pending(now).expect("first prompt").id;
        desk.decide(old, false, now, cx).expect("deny");
        assert!(matches!(first.reply(), Answer::Failure(Code::Denied)));
        let second = desk.launch(2, cx);
        assert!(matches!(second.result, Ok(None)));
        let new = desk.access.queue.holder(&pair).expect("new slot");
        assert_ne!(new, old);
        let journal = desk.journal();

        // The first connection closes only now, after the new request claimed the slot.
        drop(first);
        desk.access.closed(1);
        // A click on the old card and an expiry sweep for the old ticket arrive late too.
        assert!(desk.decide(old, true, now, cx).is_err());
        assert!(desk.decide(old, false, now, cx).is_err());
        assert!(desk.access.queue.expire(now).is_empty());

        assert_eq!(desk.access.queue.holder(&pair), Some(new));
        assert_eq!(desk.access.waiting.len(), 1);
        assert_eq!(desk.journal(), journal, "the late cleanup recorded nothing");
        assert!(second.replies.try_recv().is_err(), "the new request still waits");
        desk.attach(3, &pair, Role::Terminal);
        assert_eq!(desk.launch(3, cx).code(), Some(Code::Busy));
        // The new request is the one the user decides, and its own end frees the slot.
        assert_eq!(desk.access.pending(now).expect("new prompt").id, new);
        desk.decide(new, true, now, cx).expect("approve");
        assert!(matches!(second.reply(), Answer::Success(ResultBody::Released { .. })));
        assert_eq!(desk.access.queue.holder(&pair), None);
        assert!(matches!(desk.launch(3, cx).result, Ok(None)));
    }

    // @see docs/specs/310-project-bindings/spec.md [FR-5]
    // @see docs/specs/310-project-bindings/design.md [DES-RUN]
    #[gpui::test]
    fn a_template_that_sets_a_reserved_key_is_refused_before_any_card(cx: &mut TestAppContext) {
        let (mut desk, pair) = Desk::ready(cx);
        for line in [
            "PATH=/synthetic/bin",
            "DYLD_INSERT_LIBRARIES=/synthetic/lib",
            "Path=/synthetic/bin",
            "node_options=--synthetic",
        ] {
            // The project was bound with a valid template. The reserved key arrives later.
            desk.template(None, &format!("SAMPLE={{{{sample}}}}\n{line}\n"));
            let journal = desk.journal();
            let sent = desk.launch(1, cx);
            assert_eq!(sent.code(), Some(Code::InvalidTemplate), "{line}");
            assert!(sent.replies.try_recv().is_err());
            assert!(!desk.access.has_pending() && desk.access.pending(Instant::now()).is_none());
            assert_eq!(
                desk.access.queue.holder(&pair),
                None,
                "a refused template holds no slot"
            );
            assert_eq!(desk.journal(), journal, "no intent for {line}");
        }
        desk.template(None, "SAMPLE={{sample}}\nMY_PATH=/synthetic/bin\n");
        assert!(matches!(desk.launch(1, cx).result, Ok(None)));
    }

    #[gpui::test]
    fn a_project_request_and_an_approval_share_the_pair_slot(cx: &mut TestAppContext) {
        let (mut desk, _pair) = Desk::ready(cx);
        desk.client(3, Role::Terminal, "Terminal B");
        let (absent, other) = (desk.temp.path().join("absent"), desk.temp.path().join("other"));
        let now = Instant::now();
        // An unanswered "add this project?" request holds the pair's slot.
        assert!(desk.show(1, &absent, None, cx).shown());
        let journal = desk.journal();
        assert_eq!(desk.launch(2, cx).code(), Some(Code::Busy));
        assert_eq!(desk.journal(), journal);
        assert!(desk.access.has_pending());
        // Another pair is not held back, and its approval does not hold pair A back later.
        let theirs = desk.launch(3, cx);
        assert!(matches!(theirs.result, Ok(None)));
        // Answering the request frees the slot.
        let ask = desk.access.project_requests(now)[0].id;
        desk.access.decline_project(ask, now).expect("decline");
        let run = desk.launch(2, cx);
        assert!(matches!(run.result, Ok(None)));
        // While the approval is pending, a new project request is refused. Showing a
        // project the desktop already knows asks nothing, so it is still answered.
        assert_eq!(desk.show(1, &other, None, cx).code(), Some(Code::Busy));
        assert!(desk.access.project_requests(now).is_empty());
        assert!(desk.show(1, &desk.project.clone(), None, cx).shown());
        let head = desk.access.pending(now).expect("pair B first").id;
        desk.decide(head, false, now, cx).expect("deny B");
        let mine = desk.access.pending(now).expect("pair A next").id;
        desk.decide(mine, false, now, cx).expect("deny A");
        assert!(desk.show(1, &other, None, cx).shown());
        assert_eq!(desk.access.project_requests(now).len(), 1);
    }

    #[gpui::test]
    fn mixed_requests_share_capacity_and_only_the_head_is_actionable(cx: &mut TestAppContext) {
        let (mut desk, pair) = Desk::ready(cx);
        let first = desk.launch(1, cx);
        let unknown = desk.temp.path().join("unknown");
        for conn in 3..=9 {
            desk.client(conn, Role::Terminal, "Synthetic terminal");
            assert!(desk.show(conn, &unknown, None, cx).shown());
        }
        desk.client(10, Role::Terminal, "Last terminal");
        assert_eq!(desk.show(10, &unknown, None, cx).code(), Some(Code::Busy));
        assert_eq!(desk.launch(10, cx).code(), Some(Code::Busy));
        let now = Instant::now();
        assert!(desk.access.project_requests(now).is_empty());
        let head = desk.access.pending(now).expect("release first").id;
        assert_eq!(desk.access.queue.holder(&pair), Some(head));
        desk.decide(head, false, now, cx).unwrap();
        assert!(matches!(first.reply(), Answer::Failure(Code::Denied)));
        let ask = desk.access.project_requests(now)[0].id;
        let later = desk.access.queue.live(now).nth(1).unwrap().0;
        assert!(desk.access.decline_project(later.0, now).is_err());
        desk.access.closed(3);
        assert!(desk.access.decline_project(ask, now).is_err());
        assert_eq!(desk.access.project_requests(now)[0].id, later.0);
        assert!(desk.show(10, &unknown, None, cx).shown());
        desk.access.closed(3);
        assert_eq!(desk.access.project_requests(now)[0].id, later.0);
    }

    #[gpui::test]
    fn checks_use_the_template_and_bindings_of_the_requested_environment(cx: &mut TestAppContext) {
        let mut desk = desk(cx);
        desk.template(None, "SAMPLE={{sample}}\n");
        desk.template(Some("staging"), "SAMPLE={{sample}}\nEXTRA={{extra}}\n");
        desk.template(Some("prod"), "SAMPLE={{sample}}\n");
        desk.bind(None, "sample", 0, "Password", cx);
        desk.bind(Some("staging"), "sample", 1, "Password", cx);
        desk.client(1, Role::Terminal, "Synthetic terminal");
        let check = |desk: &mut Desk, environment: Option<&str>, cx: &mut TestAppContext| {
            let project = desk.project.to_str().expect("test path").to_owned();
            desk.send(
                1,
                Operation::CheckBindings {
                    project,
                    environment: environment.map(str::to_owned),
                },
                cx,
            )
            .result
        };
        let Ok(Some(ResultBody::Bindings { bindings })) = check(&mut desk, None, cx) else {
            panic!("default readiness");
        };
        assert_eq!(bindings.len(), 1);
        assert_eq!(bindings.get("sample"), Some(&BindingState::Ready));
        let Ok(Some(ResultBody::Bindings { bindings })) = check(&mut desk, Some("staging"), cx) else {
            panic!("staging readiness");
        };
        assert_eq!(bindings.get("sample"), Some(&BindingState::Ready));
        assert_eq!(bindings.get("extra"), Some(&BindingState::Missing));
        // No binding and no added project for this environment. The default never stands in.
        assert_eq!(
            check(&mut desk, Some("prod"), cx).err(),
            Some(Refusal::Code(Code::MissingBinding))
        );
        let stored = &desk.access.store.as_ref().expect("store").state.bindings;
        assert_eq!(stored.len(), 2);
        assert_ne!(stored[0].entry, stored[1].entry);
    }

    #[gpui::test]
    fn an_approval_covers_one_environment_and_the_prompt_names_it(cx: &mut TestAppContext) {
        let mut desk = desk(cx);
        desk.template(Some("staging"), "SAMPLE={{sample}}\n");
        desk.template(Some("prod"), "SAMPLE={{sample}}\n");
        desk.bind(Some("staging"), "sample", 0, "UserName", cx);
        desk.bind(Some("prod"), "sample", 1, "UserName", cx);
        desk.client(1, Role::Terminal, "Synthetic terminal");
        desk.client(2, Role::Terminal, "Second terminal");
        let launch = |desk: &mut Desk, connection: u64, environment: &str, cx: &mut TestAppContext| {
            let project = desk.project.to_str().expect("test path").to_owned();
            desk.send(
                connection,
                Operation::Launch {
                    masking: oxidevault_access::protocol::Masking::Off,
                    project,
                    environment: Some(environment.into()),
                    executable: "/bin/echo".into(),
                    argv: vec![],
                },
                cx,
            )
        };
        let staging = launch(&mut desk, 1, "staging", cx);
        let prod = launch(&mut desk, 2, "prod", cx);
        assert!(matches!(staging.result, Ok(None)) && matches!(prod.result, Ok(None)));
        let now = Instant::now();
        let prompt = desk.access.pending(now).expect("staging prompt");
        assert_eq!(prompt.environment.as_deref(), Some("staging"));
        assert_eq!(prompt.project.as_deref(), Some(desk.project.as_path()));
        assert!(prompt.details.contains(&"Environment: staging".to_owned()));
        let access = &mut desk.access;
        desk.session
            .read_with(cx, |s, _| access.decide(prompt.id, true, s, now))
            .expect("approve staging");
        let Answer::Success(ResultBody::Released { env: first, .. }) = staging.reply() else {
            panic!("staging release");
        };
        // Approving staging released nothing for prod. Its own prompt is still waiting.
        assert!(prod.replies.try_recv().is_err());
        let prompt = desk.access.pending(now).expect("prod prompt");
        assert_eq!(prompt.environment.as_deref(), Some("prod"));
        assert!(prompt.details.contains(&"Environment: prod".to_owned()));
        let access = &mut desk.access;
        desk.session
            .read_with(cx, |s, _| access.decide(prompt.id, true, s, now))
            .expect("approve prod");
        let Answer::Success(ResultBody::Released { env: second, .. }) = prod.reply() else {
            panic!("prod release");
        };
        // Each run received the field bound for its own environment.
        let (first, second) = (
            first.get("SAMPLE").expect("value"),
            second.get("SAMPLE").expect("value"),
        );
        assert!(
            first.expose() != second.expose(),
            "environments must release their own bindings"
        );
        let runs: Vec<_> = desk
            .access
            .history_rows()
            .into_iter()
            .filter(|row| row.operation == HistoryOperation::Run)
            .map(|row| (row.environment, row.caller))
            .collect();
        assert_eq!(runs.len(), 2);
        assert_eq!(runs[0].0.as_deref(), Some("prod"));
        assert!(runs[0].1.starts_with("Second terminal"));
        assert_eq!(runs[1].0.as_deref(), Some("staging"));
    }

    #[gpui::test]
    fn a_default_run_prompt_names_the_default_environment(cx: &mut TestAppContext) {
        let mut desk = desk(cx);
        desk.template(None, "SAMPLE={{sample}}\n");
        desk.template(Some("staging"), "SAMPLE={{sample}}\n");
        desk.bind(None, "sample", 0, "Password", cx);
        desk.client(1, Role::Terminal, "Synthetic terminal");
        let project = desk.project.to_str().expect("test path").to_owned();
        let launch = |environment: Option<&str>| Operation::Launch {
            masking: oxidevault_access::protocol::Masking::Off,
            project: project.clone(),
            environment: environment.map(str::to_owned),
            executable: "/bin/echo".into(),
            argv: vec![],
        };
        // The default binding does not make the staging template runnable.
        assert_eq!(
            desk.send(1, launch(Some("staging")), cx).code(),
            Some(Code::MissingBinding)
        );
        assert!(desk.access.pending(Instant::now()).is_none());
        let sent = desk.send(1, launch(None), cx);
        assert!(matches!(sent.result, Ok(None)));
        let prompt = desk.access.pending(Instant::now()).expect("prompt");
        assert_eq!(prompt.environment, None);
        assert!(prompt.details.contains(&"Environment: default".to_owned()));
    }

    // @see docs/specs/310-project-bindings/spec.md [FR-2]
    // @see docs/specs/310-project-bindings/design.md [DES-ADD]
    #[gpui::test]
    fn show_project_holds_one_request_per_pair_and_reads_nothing_until_confirmed(cx: &mut TestAppContext) {
        let mut desk = desk(cx);
        let absent = desk.temp.path().join("absent/project");
        // No pair on the connection, and a browser pair, are refused before anything is kept.
        assert_eq!(desk.show(9, &absent, None, cx).code(), Some(Code::Unpaired));
        desk.client(3, Role::Browser, "Synthetic browser");
        assert_eq!(desk.show(3, &absent, None, cx).code(), Some(Code::WrongCapability));
        let first = desk.client(1, Role::Terminal, "First terminal");
        desk.client(2, Role::Terminal, "Second terminal");
        for text in [
            "relative/project",
            "/synthetic/../project",
            "/synthetic/project/",
            "/synthetic//project",
            "/synthetic/./project",
            // Marks that reorder or hide text would make the card show another path.
            "/synthetic/\u{202e}tcejorp",
            "/synthetic/\u{2066}project\u{2069}",
            "/synthetic/\u{200f}project",
            "/synthetic/project\u{200e}",
            "/synthetic/\u{061c}project",
            "/synthetic/\u{feff}project",
        ] {
            assert_eq!(
                desk.show(1, Path::new(text), None, cx).code(),
                Some(Code::InvalidRequest),
                "{text}"
            );
        }
        assert!(desk.access.project_requests(Instant::now()).is_empty());
        // The folder does not exist. Accepting it for display proves nothing was resolved or read.
        assert!(desk.show(1, &absent, Some("staging"), cx).shown());
        assert_eq!(desk.show(1, &desk.project.clone(), None, cx).code(), Some(Code::Busy));
        assert!(desk.show(2, &absent, None, cx).shown());
        let now = Instant::now();
        let asks = desk.access.project_requests(now);
        assert_eq!(asks.len(), 1);
        assert_eq!(asks[0].client, "First terminal");
        assert_eq!(asks[0].project.path, absent);
        assert_eq!(asks[0].project.environment.as_deref(), Some("staging"));
        assert!(asks[0].remaining <= policy::TIMEOUT);
        let journal = desk.journal();
        desk.access.decline_project(asks[0].id, now).expect("decline");
        assert!(desk.access.decline_project(asks[0].id, now).is_err());
        // Declining wrote nothing and added nothing. The pair may ask again.
        assert_eq!(desk.journal(), journal);
        assert!(desk.projects(cx).is_empty());
        assert!(desk.show(1, &absent, None, cx).shown());
        // Only confirming reaches the disk, and a missing folder fails there.
        let next = desk.access.project_requests(now)[0].id;
        let access = &mut desk.access;
        let confirmed = desk.session.read_with(cx, |s, _| access.confirm_project(s, next, now));
        assert!(confirmed.is_err());
        assert!(desk.projects(cx).is_empty());
        assert_eq!(desk.access.project_requests(now).len(), 1);
        // Revoking the pair drops its request.
        desk.access.revoke_client(&first).expect("revoke");
        assert!(desk.access.project_requests(now).is_empty());
    }

    #[gpui::test]
    fn a_repeated_show_project_keeps_one_card_and_a_declined_one_stays_away(cx: &mut TestAppContext) {
        let mut desk = desk(cx);
        let absent = desk.temp.path().join("absent/project");
        let other = desk.temp.path().join("absent/other");
        let first = desk.client(1, Role::Terminal, "First terminal");
        // The same pair on a second connection, as a second `setup` in the same folder.
        desk.access.peers.insert(2, (first.clone(), Role::Terminal));
        let start = Instant::now();
        let show = |desk: &mut Desk, connection: u64, path: &Path, at: Instant, cx: &mut TestAppContext| {
            let (route, _peer, _replies) = Route::for_test(connection, "r1");
            let op = Operation::ShowProject {
                project: path.to_str().expect("test path").into(),
                environment: None,
            };
            let access = &mut desk.access;
            desk.session
                .read_with(cx, |s, _| access.request(Some(s), &Arc::new(route), op, at))
                .map(|body| matches!(body, Some(ResultBody::Shown)))
        };
        assert_eq!(show(&mut desk, 1, &absent, start, cx), Ok(true));
        let id = desk.access.project_requests(start)[0].id;
        // A repeat is answered `shown` and leaves the one request, with its expiry, as it was.
        let later = start + Duration::from_secs(5);
        assert_eq!(show(&mut desk, 1, &absent, later, cx), Ok(true));
        assert_eq!(show(&mut desk, 2, &absent, later, cx), Err(Refusal::Code(Code::Busy)));
        let asks = desk.access.project_requests(later);
        assert_eq!((asks.len(), asks[0].id), (1, id));
        assert_eq!(asks[0].remaining, policy::TIMEOUT - Duration::from_secs(5));
        // Another project from that pair still waits for the first answer.
        assert_eq!(show(&mut desk, 1, &other, later, cx), Err(Refusal::Code(Code::Busy)));

        // Declined: the same project stays away for the quiet time, on either connection, and
        // the answer says how many whole seconds are left, rounded up.
        desk.access.decline_project(id, later).expect("decline");
        let quiet = later + DECLINED_QUIET - Duration::from_millis(1);
        for connection in [1, 2] {
            assert_eq!(
                show(&mut desk, connection, &absent, quiet, cx),
                Err(Refusal::Wait(Code::Declined, 1))
            );
        }
        assert!(desk.access.project_requests(quiet).is_empty());
        assert!(desk.access.take_focus().is_none() && desk.projects(cx).is_empty());
        // Past it, a new `setup` shows the request again, as a new one.
        let after = later + DECLINED_QUIET;
        assert_eq!(show(&mut desk, 1, &absent, after, cx), Ok(true));
        let again = desk.access.project_requests(after);
        assert_eq!(again.len(), 1);
        assert_ne!(again[0].id, id);

        // The memory holds one project per pair, and only the declined one is quiet.
        desk.access.decline_project(again[0].id, after).expect("decline");
        assert_eq!(show(&mut desk, 1, &other, after, cx), Ok(true));
        let pending = desk.access.project_requests(after)[0].id;
        desk.access.decline_project(pending, after).expect("decline");
        assert_eq!(desk.access.declined.len(), 1);
        assert_eq!(show(&mut desk, 1, &absent, after, cx), Ok(true));
        assert_eq!(desk.access.project_requests(after)[0].project.path, absent);

        // It is dropped by the tick once it is over, and with the pair, a suspension or a lock.
        let pending = desk.access.project_requests(after)[0].id;
        desk.access.decline_project(pending, after).expect("decline");
        let access = &mut desk.access;
        desk.session
            .read_with(cx, |s, _| access.tick(Some(s), after + DECLINED_QUIET));
        assert!(desk.access.declined.is_empty());
        // The tick also forgets this test's connection, which has no worker behind it.
        desk.access.peers.insert(1, (first.clone(), Role::Terminal));
        let late = after + policy::TIMEOUT;
        let decline_one = |desk: &mut Desk, cx: &mut TestAppContext| {
            assert_eq!(show(desk, 1, &absent, late, cx), Ok(true));
            let pending = desk.access.project_requests(late)[0].id;
            desk.access.decline_project(pending, late).expect("decline");
            assert_eq!(desk.access.declined.len(), 1);
        };
        decline_one(&mut desk, cx);
        desk.access.suspend();
        assert!(desk.access.declined.is_empty());
        desk.access.resume();
        desk.access.peers.insert(1, (first.clone(), Role::Terminal));
        decline_one(&mut desk, cx);
        desk.access.revoke_client(&first).expect("revoke");
        assert!(desk.access.declined.is_empty());
        desk.client(1, Role::Terminal, "Second terminal");
        decline_one(&mut desk, cx);
        desk.access.disable().expect("disable");
        assert!(desk.access.declined.is_empty());
    }

    // @see docs/specs/310-project-bindings/spec.md [FR-2]
    // @see docs/specs/310-project-bindings/design.md [DES-ADD]
    /// After **Not now**, `show_project`, `check_bindings` and `launch` for that folder are each
    /// answered `declined` with the whole seconds left, rounded up. No card is made and nothing
    /// is announced. Once the quiet time is over the card is shown again.
    #[gpui::test]
    fn after_not_now_the_folder_is_declined_with_the_wait_and_no_card(cx: &mut TestAppContext) {
        let mut desk = desk(cx);
        let folder = desk.temp.path().canonicalize().expect("temp").join("declined");
        fs::create_dir(&folder).expect("folder");
        fs::write(folder.join(".env.oxidevault"), "SAMPLE={{sample}}\n").expect("template");
        let pair = desk.client(1, Role::Terminal, "Terminal A");
        desk.attach(2, &pair, Role::Terminal);
        let path = folder.to_str().expect("test path").to_owned();
        let ask = |desk: &mut Desk, op: Operation, at: Instant, cx: &mut TestAppContext| {
            let (route, _peer, _replies) = Route::for_test(2, "r1");
            let access = &mut desk.access;
            desk.session
                .read_with(cx, |s, _| access.request(Some(s), &Arc::new(route), op, at))
                .map(|body| matches!(body, Some(ResultBody::Shown)))
        };
        let show = || Operation::ShowProject {
            project: path.clone(),
            environment: None,
        };
        let (mut watch, mut posted) = (notify::Watch::default(), Posted::default());

        let start = Instant::now();
        assert_eq!(ask(&mut desk, show(), start, cx), Ok(true));
        let id = desk.access.project_requests(start)[0].id;
        assert_eq!(desk.announce(&mut watch, &mut posted), 1);
        desk.access.decline_project(id, start).expect("not now");
        desk.announce(&mut watch, &mut posted);

        let during = start + Duration::from_millis(10_500);
        let requests = [
            ("show_project", show()),
            (
                "check_bindings",
                Operation::CheckBindings {
                    project: path.clone(),
                    environment: None,
                },
            ),
            (
                "launch",
                Operation::Launch {
                    masking: oxidevault_access::protocol::Masking::Off,
                    project: path.clone(),
                    environment: None,
                    executable: "/bin/echo".into(),
                    argv: vec![],
                },
            ),
        ];
        for (name, op) in requests {
            // 19.5 seconds are left, which is stated as 20.
            assert_eq!(
                ask(&mut desk, op, during, cx),
                Err(Refusal::Wait(Code::Declined, 20)),
                "{name}"
            );
            assert!(desk.access.project_requests(during).is_empty(), "{name}: no card");
            assert!(desk.access.pending(during).is_none(), "{name}: no approval");
            assert!(desk.access.waiting_requests(during).is_empty(), "{name}");
            assert_eq!(desk.announce(&mut watch, &mut posted), 1, "{name}: nothing announced");
        }
        // The last moment of the quiet time still states a whole second.
        let last = start + DECLINED_QUIET - Duration::from_millis(1);
        assert_eq!(ask(&mut desk, show(), last, cx), Err(Refusal::Wait(Code::Declined, 1)));
        // After the wait the card is shown again, as a new request.
        let after = start + DECLINED_QUIET;
        assert_eq!(ask(&mut desk, show(), after, cx), Ok(true));
        let again = desk.access.project_requests(after);
        assert_eq!(again.len(), 1);
        assert_ne!(again[0].id, id);
        assert_eq!(desk.announce(&mut watch, &mut posted), 2);
    }

    #[test]
    fn a_wait_is_whole_seconds_rounded_up_and_at_least_one() {
        assert_eq!(retry_seconds(Duration::ZERO), 1);
        assert_eq!(retry_seconds(Duration::from_nanos(1)), 1);
        assert_eq!(retry_seconds(Duration::from_secs(1)), 1);
        assert_eq!(retry_seconds(Duration::from_millis(1_001)), 2);
        assert_eq!(retry_seconds(DECLINED_QUIET), 30);
        assert_eq!(retry_seconds(Duration::MAX), protocol::MAX_RETRY_AFTER);
    }

    // @see docs/specs/300-local-access/spec.md [FR-3]
    // @see docs/specs/300-local-access/design.md [DES-WIRE]
    /// The answer to `authenticate` is the version 4 `session` answer with the desktop's build.
    #[gpui::test]
    fn authenticate_is_answered_with_the_desktop_build(cx: &mut TestAppContext) {
        let mut desk = desk(cx);
        let token = random_id();
        desk.access
            .storage()
            .expect("store")
            .add_pair(Role::Terminal, "Terminal A", &token)
            .expect("pair");
        let sent = desk.send(
            1,
            Operation::Authenticate {
                role: Role::Terminal,
                bearer: Bearer::new(token).expect("bearer"),
                build: "synthetic-client-build".into(),
            },
            cx,
        );
        let Ok(Some(ResultBody::Session { build })) = sent.result else {
            panic!("expected the session answer");
        };
        assert_eq!(build, oxidevault_access::build_id::current());
        assert!(protocol::valid_build(&build));
        assert!(desk.access.peers.contains_key(&1));
    }

    // @see docs/specs/300-local-access/spec.md [FR-4] [NFR-1]
    // @see docs/specs/300-local-access/design.md [DES-STATUS]
    /// The probe tells an unpaired peer nothing about the vault, and a pair only the state.
    #[gpui::test]
    fn the_probe_answers_by_what_the_peer_may_know(cx: &mut TestAppContext) {
        use protocol::{ProjectState, VaultState};
        let (mut desk, _) = Desk::ready(cx);
        desk.client(8, Role::Browser, "Browser");
        let known = desk.project.to_str().expect("test path").to_owned();
        let probe = |desk: &mut Desk, conn, path: Option<&str>, cx: &mut TestAppContext| {
            let op = Operation::DoctorProbe {
                project: path.map(str::to_owned),
                environment: None,
            };
            match desk.send(conn, op, cx).result {
                Ok(Some(ResultBody::Probe {
                    pairing_use: None,
                    protocol,
                    build,
                    paired,
                    vault,
                    project,
                })) => {
                    assert_eq!((protocol, build), (protocol::VERSION, desktop_build()));
                    Ok((paired, vault, project))
                }
                Err(Refusal::Code(code)) => Err(code),
                _ => panic!("unexpected answer"),
            }
        };
        let open = Some(VaultState::Unlocked);
        assert_eq!(probe(&mut desk, 77, Some(&known), cx), Ok((false, None, None)));
        assert_eq!(probe(&mut desk, 8, None, cx), Err(Code::WrongCapability));
        assert_eq!(probe(&mut desk, 1, None, cx), Ok((true, open, None)));
        assert_eq!(
            probe(&mut desk, 1, Some("/synthetic/absent"), cx),
            Ok((true, open, None))
        );
        assert_eq!(
            probe(&mut desk, 1, Some(&known), cx),
            Ok((true, open, Some(ProjectState::Active)))
        );
        fs::remove_file(desk.project.join(".env.oxidevault")).expect("template");
        assert_eq!(
            probe(&mut desk, 1, Some(&known), cx),
            Ok((true, open, Some(ProjectState::Unreadable)))
        );
        let key = desk.key(None);
        desk.access.paused_projects.insert(key);
        assert_eq!(
            probe(&mut desk, 1, Some(&known), cx),
            Ok((true, open, Some(ProjectState::Paused)))
        );
        // Asking raised no card.
        assert!(desk.access.pending(Instant::now()).is_none());
        desk.access.locked = true;
        assert_eq!(
            probe(&mut desk, 1, Some(&known), cx),
            Ok((true, Some(VaultState::Locked), None))
        );
        assert_eq!(probe(&mut desk, 77, None, cx), Ok((false, None, None)));
    }

    // @see docs/specs/310-project-bindings/spec.md [FR-1] [NFR-1]
    // @see docs/specs/310-project-bindings/design.md [DES-OVR]
    /// `describe` lists the fixture project, releases nothing and raises no card.
    #[gpui::test]
    fn describe_lists_keys_and_purposes_and_no_value(cx: &mut TestAppContext) {
        use protocol::KeyKind;
        let (mut desk, _) = Desk::ready(cx);
        desk.client(8, Role::Browser, "Browser");
        desk.template(
            None,
            "# Which mode\nMODE=SYNTHETIC_LITERAL\n# Token for the API\nSAMPLE={{sample}}\nOTHER={{other}}\n",
        );
        let path = desk.project.to_str().expect("test path").to_owned();
        let op = |project: &str| Operation::Describe {
            project: project.to_owned(),
            environment: None,
        };
        let Ok(Some(ResultBody::Described { keys })) = desk.send(1, op(&path), cx).result else {
            panic!("expected the listing");
        };
        let shown: Vec<_> = keys
            .iter()
            .map(|key| {
                (
                    key.name.as_str(),
                    key.kind,
                    key.alias.as_deref(),
                    key.purpose.as_deref(),
                    key.state,
                )
            })
            .collect();
        assert_eq!(
            shown,
            [
                ("MODE", KeyKind::Literal, None, Some("Which mode"), BindingState::Ready),
                ("OTHER", KeyKind::Vault, Some("other"), None, BindingState::Missing),
                (
                    "SAMPLE",
                    KeyKind::Vault,
                    Some("sample"),
                    Some("Token for the API"),
                    BindingState::Ready
                ),
            ]
        );
        let encoded = serde_json::to_string(&keys).expect("keys");
        for hidden in ["SYNTHETIC_LITERAL", "Example Login", "Password"] {
            assert!(!encoded.contains(hidden));
        }
        assert!(desk.access.pending(Instant::now()).is_none(), "no approval is asked");
        assert_eq!(desk.send(1, op("/private/tmp"), cx).code(), Some(Code::MissingBinding));
        assert_eq!(desk.send(8, op(&path), cx).code(), Some(Code::WrongCapability));
        assert_eq!(desk.send(77, op(&path), cx).code(), Some(Code::Unpaired));
        desk.access.locked = true;
        assert_eq!(desk.send(1, op(&path), cx).code(), Some(Code::Locked));
    }

    // @see docs/specs/310-project-bindings/spec.md [FR-1] [NFR-1]
    // @see docs/specs/310-project-bindings/design.md [DES-OVR]
    /// No form of a commented-out assignment leaves the desktop, and a name is
    /// listed up to the length the protocol carries.
    #[gpui::test]
    fn describe_withholds_commented_assignments_and_bounds_names(cx: &mut TestAppContext) {
        let (mut desk, _) = Desk::ready(cx);
        let path = desk.project.to_str().expect("test path").to_owned();
        let mut describe = |template: &str, cx: &mut TestAppContext| {
            desk.template(None, template);
            let op = Operation::Describe {
                project: path.clone(),
                environment: None,
            };
            desk.send(1, op, cx).result
        };
        let text = "# export\tOLD=SYNTHETIC_OLD\nSAMPLE={{sample}}\n# # OLD=SYNTHETIC_OLD\nB=1\n# Set MODE=test\nC=1\n";
        let Ok(Some(ResultBody::Described { keys })) = describe(text, cx) else {
            panic!("expected the listing");
        };
        let encoded = serde_json::to_string(&keys).expect("keys");
        assert!(!encoded.contains("SYNTHETIC_OLD") && !format!("{keys:?}").contains("SYNTHETIC_OLD"));
        assert!(encoded.contains("Set MODE=test"));
        for (length, listed) in [(128, true), (129, false)] {
            let answer = describe(&format!("{}=1\n", "K".repeat(length)), cx);
            assert_eq!(
                matches!(answer, Ok(Some(ResultBody::Described { .. }))),
                listed,
                "{length}"
            );
        }
    }

    // @see docs/specs/310-project-bindings/spec.md [FR-1] [NFR-1]
    // @see docs/specs/310-project-bindings/design.md [DES-OVR]
    /// The sample project of the walkthrough: three vault-backed keys and one literal,
    /// each with the purpose its comment gives.
    #[gpui::test]
    fn describe_lists_the_sample_project(cx: &mut TestAppContext) {
        use protocol::KeyKind;
        let (mut desk, _) = Desk::ready(cx);
        desk.template(None, include_str!("../../../../fixtures/local-access/.env.oxidevault"));
        let op = Operation::Describe {
            project: desk.project.to_str().expect("test path").to_owned(),
            environment: None,
        };
        let Ok(Some(ResultBody::Described { keys })) = desk.send(1, op, cx).result else {
            panic!("expected the listing");
        };
        let shown: Vec<_> = keys
            .iter()
            .map(|key| {
                (
                    key.name.as_str(),
                    key.kind,
                    key.alias.as_deref(),
                    key.purpose.as_deref(),
                )
            })
            .collect();
        assert_eq!(
            shown,
            [
                (
                    "APP_MODE",
                    KeyKind::Literal,
                    None,
                    Some("Which mode the sample project runs in")
                ),
                (
                    "DEMO_TOKEN",
                    KeyKind::Vault,
                    Some("demo_value"),
                    Some("Token for the example service")
                ),
                (
                    "DEMO_USER",
                    KeyKind::Vault,
                    Some("demo_user"),
                    Some("User name for the example service")
                ),
                (
                    "MAIL_TOKEN",
                    KeyKind::Vault,
                    Some("mail_value"),
                    Some("Token for the example mail service")
                ),
            ]
        );
        assert!(
            !serde_json::to_string(&keys).expect("keys").contains("local"),
            "the literal is not shown"
        );
    }

    #[gpui::test]
    fn the_tick_forgets_a_connection_whose_closing_message_was_lost(cx: &mut TestAppContext) {
        let mut desk = desk(cx);
        // Authenticated on a connection no worker serves, as after a dropped `Closed`.
        desk.client(41, Role::Terminal, "Synthetic terminal");
        assert!(desk.access.peers.contains_key(&41));
        let access = &mut desk.access;
        assert!(desk.session.read_with(cx, |s, _| access.tick(Some(s), Instant::now())));
        assert!(desk.access.peers.is_empty());
        // The pair itself is untouched: only the connection is forgotten.
        assert_eq!(desk.access.clients().len(), 1);
        let access = &mut desk.access;
        assert!(!desk.session.read_with(cx, |s, _| access.tick(Some(s), Instant::now())));
    }

    #[gpui::test]
    fn a_confirmed_project_survives_restart_and_a_known_one_is_focused(cx: &mut TestAppContext) {
        let mut desk = desk(cx);
        desk.template(Some("staging"), "SAMPLE={{sample}}\nLITERAL=plain\n");
        desk.client(1, Role::Terminal, "Synthetic terminal");
        let project = desk.project.clone();
        // A link to the folder is not the path the user would be shown as canonical.
        let link = desk.temp.path().join("link");
        std::os::unix::fs::symlink(&project, &link).expect("link");
        assert!(desk.show(1, &link, Some("staging"), cx).shown());
        let now = Instant::now();
        let id = desk.access.project_requests(now)[0].id;
        let access = &mut desk.access;
        let refused = desk.session.read_with(cx, |s, _| access.confirm_project(s, id, now));
        assert!(refused.expect_err("link").contains("different location"));
        // No template for the default environment, so confirming it adds nothing.
        assert!(desk.show(1, &project, None, cx).shown());
        let id = desk.access.project_requests(now)[0].id;
        let access = &mut desk.access;
        let missing = desk.session.read_with(cx, |s, _| access.confirm_project(s, id, now));
        assert!(missing.expect_err("no template").contains(".env.oxidevault"));
        assert!(desk.projects(cx).is_empty());
        assert!(desk.show(1, &project, Some("staging"), cx).shown());
        assert!(desk.access.take_focus().is_none());
        let id = desk.access.project_requests(now)[0].id;
        let access = &mut desk.access;
        let key = desk
            .session
            .read_with(cx, |s, _| access.confirm_project(s, id, now))
            .expect("confirm");
        assert_eq!(key, desk.key(Some("staging")));
        assert_eq!(desk.access.take_focus(), Some(key.clone()));
        assert!(desk.access.project_requests(now).is_empty());
        let rows = desk.projects(cx);
        assert_eq!(rows.len(), 1);
        assert_eq!(
            (rows[0].state, rows[0].ready, rows[0].total),
            (ProjectState::Ready, 0, 1)
        );
        // Known now: the next request asks nothing and leaves a focus hint.
        assert!(desk.show(1, &project, Some("staging"), cx).shown());
        assert!(desk.access.project_requests(now).is_empty());
        assert_eq!(desk.access.take_focus(), Some(key.clone()));
        assert_eq!(desk.access.take_focus(), None);
        // The project has no binding. It is still listed after the broker restarts.
        desk.access.disable().expect("disable");
        assert!(desk.projects(cx).is_empty());
        let access = &mut desk.access;
        desk.session
            .read_with(cx, |s, _| access.enable(s))
            .expect("enable again");
        assert_eq!(desk.projects(cx)[0].project, key);
        desk.access.remove_project(&key).expect("remove");
        assert!(desk.projects(cx).is_empty());
        assert!(desk.access.remove_project(&key).is_err());
    }

    #[gpui::test]
    fn project_requests_expire_are_capped_and_drop_with_the_session(cx: &mut TestAppContext) {
        let mut desk = desk(cx);
        let absent = desk.temp.path().join("absent");
        for connection in 0..=policy::LIMIT as u64 {
            desk.client(connection, Role::Terminal, "Synthetic terminal");
        }
        for connection in 0..policy::LIMIT as u64 {
            assert!(desk.show(connection, &absent, None, cx).shown());
        }
        assert_eq!(
            desk.show(policy::LIMIT as u64, &absent, None, cx).code(),
            Some(Code::Busy)
        );
        let now = Instant::now();
        assert_eq!(desk.access.project_requests(now).len(), 1);
        assert_eq!(desk.access.waiting_requests(now).len(), policy::LIMIT);
        // Past the bounded time the list is empty, and the next tick drops the requests.
        let late = now + policy::TIMEOUT + Duration::from_secs(1);
        assert!(desk.access.project_requests(late).is_empty());
        let access = &mut desk.access;
        assert!(desk.session.read_with(cx, |s, _| access.tick(Some(s), late)));
        assert!(!desk.access.has_pending());
        // The polling caller learns the request expired. Other folders can still be requested.
        let owner = desk.access.clients()[1].id.clone();
        assert_eq!(
            desk.access.project_outcome(&owner, &absent, None, late),
            Some(Refusal::Code(Code::Expired))
        );
        let absent = desk.temp.path().join("another-folder");
        // Suspension, as on idle or a vault action, drops a request and refuses new ones.
        desk.access
            .peers
            .insert(1, (desk.access.clients()[1].id.clone(), Role::Terminal));
        assert!(desk.show(1, &absent, None, cx).shown());
        desk.access.suspend();
        assert!(!desk.access.has_pending());
        desk.access
            .peers
            .insert(1, (desk.access.clients()[1].id.clone(), Role::Terminal));
        assert_eq!(desk.show(1, &absent, None, cx).code(), Some(Code::Suspended));
        desk.access.resume();
        assert!(desk.show(1, &absent, None, cx).shown());
        // Lock and vault switch disable the broker, which drops the request too.
        desk.access.disable().expect("disable");
        assert!(!desk.access.has_pending());
        assert_eq!(desk.show(1, &absent, None, cx).code(), Some(Code::Unavailable));
    }

    #[gpui::test]
    fn alias_rows_show_keys_states_and_bindings_the_template_dropped(cx: &mut TestAppContext) {
        // This vault has its recycle bin on, so a deleted entry is recycled before it is gone.
        let mut desk = desk_from("recycle-bin-sample.kdbx", cx);
        desk.template(
            None,
            "API_KEY={{api}}\nAPI_COPY={{api}}\nDB={{db}}\nOLD={{old}}\nLITERAL=plain-text\n",
        );
        let access = &mut desk.access;
        let (session, project) = (&desk.session, &desk.project);
        assert!(
            session
                .read_with(cx, |s, _| access.add_project(s, project, Some("Not Valid")))
                .is_err()
        );
        assert!(
            session
                .read_with(cx, |s, _| access.add_project(s, project, Some("staging")))
                .is_err()
        );
        let key = session
            .read_with(cx, |s, _| access.add_project(s, project, None))
            .expect("add from the folder picker");
        assert_eq!(key, desk.key(None));
        let listed = desk.aliases(None, cx);
        assert_eq!(listed.state, ProjectState::Ready);
        assert_eq!(
            listed
                .rows
                .iter()
                .map(|r| (r.alias.as_str(), r.keys.join(","), r.state))
                .collect::<Vec<_>>(),
            [
                ("api", "API_COPY,API_KEY".to_owned(), AliasState::Unbound),
                ("db", "DB".to_owned(), AliasState::Unbound),
                ("old", "OLD".to_owned(), AliasState::Unbound),
            ]
        );
        assert!(listed.rows.iter().all(|r| r.bound.is_none()));
        // A custom field can be bound. Title, notes, one-time-code and passkey fields cannot.
        desk.edit(
            0,
            |edit| {
                for name in ["Synthetic token", "otp", "KPEX_PASSKEY_SYNTHETIC"] {
                    edit.custom_fields.push(CustomField {
                        name: name.into(),
                        value: "synthetic-marker-value".to_owned().into(),
                        protected: true,
                    });
                }
            },
            cx,
        );
        let fields = desk
            .session
            .read_with(cx, |s, _| desk.access.eligible_fields(s, desk.entries[0]))
            .expect("fields");
        for name in ["Password", "UserName", "Synthetic token"] {
            assert!(fields.iter().any(|f| f == name), "{name}");
        }
        for name in ["Title", "Notes", "otp", "KPEX_PASSKEY_SYNTHETIC"] {
            assert!(!fields.iter().any(|f| f == name), "{name}");
        }
        let access = &mut desk.access;
        let entry = desk.entries[0];
        for field in ["Title", "otp", "KPEX_PASSKEY_SYNTHETIC", "Absent field"] {
            let refused = desk.session.read_with(cx, |s, _| {
                access.bind(
                    s,
                    &BindingProject::open(&key)?,
                    "api",
                    entry,
                    field,
                    BindingPurpose::Run,
                )
            });
            assert!(refused.is_err(), "{field}");
        }
        desk.bind(None, "api", 0, "Synthetic token", cx);
        desk.bind(None, "db", 1, "Password", cx);
        desk.bind(None, "old", 1, "UserName", cx);
        desk.template(None, "API_KEY={{api}}\nDB={{db}}\nNEW={{new}}\n");
        let rows = desk.aliases(None, cx).rows;
        assert_eq!(
            rows.iter().map(|r| (r.alias.as_str(), r.state)).collect::<Vec<_>>(),
            [
                ("api", AliasState::Ready),
                ("db", AliasState::Ready),
                ("new", AliasState::Unbound),
                ("old", AliasState::NotInTemplate),
            ]
        );
        let api = rows[0].bound.clone().expect("bound field");
        assert_eq!(
            (api.entry, api.field.as_str()),
            (Some(desk.entries[0]), "Synthetic token")
        );
        assert_eq!(api.purpose, BindingPurpose::Run);
        let row = &desk.projects(cx)[0];
        assert_eq!((row.state, row.ready, row.total), (ProjectState::Ready, 2, 3));
        // The dropped alias can be unbound by its binding identifier.
        let old = rows[3].bound.clone().expect("stale binding").binding;
        desk.access.unbind(&old).expect("unbind");
        assert!(desk.access.unbind(&old).is_err());
        assert_eq!(desk.aliases(None, cx).rows.len(), 3);
        // Each way a bound field stops resolving has its own state.
        desk.edit(0, |edit| edit.custom_fields.retain(|f| f.name != "Synthetic token"), cx);
        assert_eq!(desk.aliases(None, cx).rows[0].state, AliasState::FieldMissing);
        desk.edit(1, |edit| edit.expires = Some(1), cx);
        assert_eq!(desk.aliases(None, cx).rows[1].state, AliasState::EntryExpired);
        let row = &desk.projects(cx)[0];
        assert_eq!((row.ready, row.total), (0, 3));
        let id = desk.entries[1];
        desk.session
            .update(cx, |s, cx| s.execute(Command::DeleteEntry(id), cx))
            .expect("recycle");
        assert_eq!(desk.aliases(None, cx).rows[1].state, AliasState::EntryRecycled);
        desk.session
            .update(cx, |s, cx| s.execute(Command::DeleteEntry(id), cx))
            .expect("delete");
        assert_eq!(desk.aliases(None, cx).rows[1].state, AliasState::EntryMissing);
        // An unusable template, then a moved folder, are project states. Bindings stay listed.
        desk.template(None, "PATH={{api}}\n");
        assert_eq!(desk.aliases(None, cx).state, ProjectState::TemplateInvalid);
        fs::remove_file(desk.project.join(template::FILE_NAME)).expect("remove template");
        let listed = desk.aliases(None, cx);
        assert_eq!(listed.state, ProjectState::TemplateMissing);
        assert_eq!(listed.rows.len(), 2);
        assert!(listed.rows.iter().all(|r| r.keys.is_empty() && r.bound.is_some()));
        fs::rename(&desk.project, desk.temp.path().join("moved")).expect("move project");
        assert_eq!(desk.aliases(None, cx).state, ProjectState::FolderMissing);
        let row = &desk.projects(cx)[0];
        assert_eq!((row.state, row.ready, row.total), (ProjectState::FolderMissing, 0, 2));
        // A project the desktop does not know is never read.
        let unknown = ProjectKey {
            path: desk.temp.path().join("moved"),
            environment: None,
        };
        let listed = desk
            .session
            .read_with(cx, |s, _| desk.access.project_aliases(s, &unknown));
        assert!(listed.state == ProjectState::FolderMissing && listed.rows.is_empty());
        // History and the journal name aliases and identifiers, never a title or a value.
        let journal = desk.journal();
        assert!(!journal.contains("synthetic-marker-value"));
        let titles = desk
            .session
            .read_with(cx, |s, _| s.results.iter().map(|e| e.title.clone()).collect::<Vec<_>>());
        assert!(
            titles
                .iter()
                .all(|title| title.is_empty() || !journal.contains(title.as_str()))
        );
    }

    #[gpui::test]
    fn administrative_actions_reach_history_with_their_kind(cx: &mut TestAppContext) {
        let mut desk = desk(cx);
        desk.template(Some("staging"), "SAMPLE={{sample}}\n");
        assert_eq!(operations(&desk.access), [HistoryOperation::Admin(AdminKind::Enable)]);
        let pair = desk.client(1, Role::Terminal, "Synthetic terminal");
        let clients = desk.access.clients();
        assert_eq!(clients.len(), 1);
        assert_eq!(
            (clients[0].id.as_str(), clients[0].role),
            (pair.as_str(), Role::Terminal)
        );
        assert_eq!(clients[0].label, "Synthetic terminal");
        assert!(clients[0].created.as_deref().is_some_and(|utc| utc.ends_with('Z')));
        desk.bind(Some("staging"), "sample", 0, "Password", cx);
        // Binding the same identity again replaces it: one unbind and one bind.
        desk.bind(Some("staging"), "sample", 1, "Password", cx);
        let binding = desk.aliases(Some("staging"), cx).rows[0]
            .bound
            .clone()
            .expect("binding")
            .binding;
        // The screen removes a binding and a pair through their own calls. Neither accepts
        // the other's identifier.
        assert!(desk.access.unbind(&pair).is_err());
        assert!(desk.access.revoke_client(&binding).is_err());
        desk.access.unbind(&binding).expect("unbind");
        desk.access.revoke_client(&pair).expect("revoke pair");
        assert!(desk.access.revoke_client(&pair).is_err());
        desk.access.disable().expect("disable");
        let access = &mut desk.access;
        desk.session
            .read_with(cx, |s, _| access.enable(s))
            .expect("enable again");
        use AdminKind::{Bind, Disable, Enable, Pair, Revoke, Unbind};
        assert_eq!(
            operations(&desk.access),
            [Enable, Disable, Revoke, Unbind, Bind, Unbind, Bind, Pair, Enable].map(HistoryOperation::Admin)
        );
        let rows = desk.access.history_rows();
        assert!(
            rows.iter()
                .all(|row| row.outcome == HistoryOutcome::Done && row.time.ends_with('Z'))
        );
        assert_eq!(rows[3].environment.as_deref(), Some("staging"));
        assert!(rows[3].scope.starts_with("sample · "));
        assert!(rows[2].scope.contains("Terminal"));
        assert_eq!(desk.access.history().len(), rows.len());
        assert!(HistoryOperation::ALL.iter().all(|op| !op.label().is_empty()));
        // A store that cannot be written refuses the change and stays closed.
        desk.bind(Some("staging"), "sample", 0, "Password", cx);
        let log = desk.temp.path().join("profile/policy.log");
        let saved = desk.temp.path().join("profile/saved");
        fs::rename(&log, &saved).expect("move journal");
        std::os::unix::fs::symlink(&saved, &log).expect("swap journal");
        let before = fs::read(&saved).expect("journal");
        let binding = desk.aliases(Some("staging"), cx).rows[0]
            .bound
            .clone()
            .expect("binding")
            .binding;
        assert!(desk.access.unbind(&binding).is_err());
        assert_eq!(desk.aliases(Some("staging"), cx).rows[0].state, AliasState::Ready);
        assert_eq!(fs::read(&saved).expect("journal"), before);
        desk.client_refused();
    }
}
