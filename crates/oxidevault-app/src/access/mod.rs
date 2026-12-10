//! macOS desktop broker. Only the unlocked desktop can resolve a vault field.
//! @see docs/specs/900-sprint/09-browser-and-agent-access/09-browser-and-agent-access.md [DES-SESSION]
mod launch;
mod policy;
mod provider;
pub(crate) mod registration;
mod server;
mod store;
pub(crate) mod ui;

use crate::session::Session;
use oxidevault_access::protocol::{Bearer, BindingState, Code, FillOutcome, Operation, ResultBody, Role, Secret};
use oxidevault_access::template::Value;
use oxidevault_core::{EntryId, VaultService};
pub(crate) use policy::ApprovalId;
use policy::ApprovalQueue;
use serde::{Deserialize, Serialize};
use server::{Message, Route, Server};
use std::collections::BTreeMap;
use std::fs;
use std::os::unix::fs::{DirBuilderExt as _, PermissionsExt as _};
use std::path::{Path, PathBuf};
use std::sync::{Arc, mpsc};
use std::time::{Duration, Instant};
use store::{Binding, Store};

#[derive(Clone, Serialize, Deserialize)]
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
    pub choices: Vec<(EntryId, String)>,
}
struct Enrollment {
    label: String,
    role: Role,
    expires: Instant,
    challenge: Option<(u64, String)>,
}
struct Plan {
    peer: String,
    revision: u64,
    action: Action,
}
enum Action {
    Pair(Role, String, String),
    Launch {
        project: PathBuf,
        program: PathBuf,
        identity: launch::Identity,
        directory: (u64, u64),
        argv: Vec<String>,
        digest: [u8; 32],
        bindings: Vec<Binding>,
        keys: Vec<String>,
    },
    Fill {
        origin: String,
        action: String,
        tab: u32,
        document: String,
        nonce: String,
        choices: Vec<(EntryId, String)>,
    },
    Workflow {
        binding: Binding,
        revision: String,
    },
}
impl Action {
    fn operation(&self) -> &'static str {
        match self {
            Self::Pair(..) => "pair",
            Self::Launch { .. } => "launch",
            Self::Fill { .. } => "fill",
            Self::Workflow { .. } => "workflow",
        }
    }
    fn scope(&self) -> Vec<String> {
        match self {
            Self::Launch { bindings, .. } => bindings.iter().map(|b| b.id.clone()).collect(),
            Self::Workflow { binding, .. } => vec![binding.id.clone()],
            Self::Fill { origin, .. } => {
                use sha2::Digest as _;
                vec![data_encoding::HEXLOWER.encode(&sha2::Sha256::digest(origin.as_bytes()))]
            }
            _ => vec![],
        }
    }
}
struct Waiting {
    id: ApprovalId,
    route: Arc<Route>,
    event: String,
}
struct Ticket {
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
    server: Option<Server>,
    store: Option<Store>,
    paused: bool,
    vault_revision: u64,
    peers: BTreeMap<u64, (String, Role)>,
    enrollment: Option<Enrollment>,
    queue: ApprovalQueue<Plan>,
    waiting: Vec<Waiting>,
    selected: Option<(ApprovalId, EntryId)>,
    tickets: BTreeMap<String, Ticket>,
    receipts: BTreeMap<(u64, String), Delivery>,
    work: Vec<Workflow>,
}
fn random_id() -> String {
    data_encoding::HEXLOWER.encode(&rand::random::<[u8; 32]>())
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
fn logins(svc: &VaultService, site: &str) -> Vec<(EntryId, String)> {
    svc.access_candidates(clock())
        .into_iter()
        .filter(|c| {
            origin(&c.url).is_ok_and(|o| o == site)
                && ["UserName", "Password"]
                    .iter()
                    .all(|field| svc.check_access_field(c.id, field, clock()).is_ok())
        })
        .map(|c| (c.id, c.title))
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
        }
    }
    #[cfg(test)]
    pub(crate) fn fixture_pages(&mut self, fixture: provider::Fixture) {
        self.provider.fixture = Some(fixture);
    }
    pub(crate) fn enabled(&self) -> bool {
        self.server.is_some()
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
    pub(crate) fn enable(&mut self, s: &Session) -> Result<(), String> {
        if !cfg!(all(target_arch = "aarch64", debug_assertions)) {
            return Err("Local access is available for qualification in Apple silicon development builds.".into());
        }
        let (_, path, root) = describe(vault(s))?;
        if self.enabled() {
            return Ok(());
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
    fn invalidate(&mut self) {
        if let Some(server) = &self.server {
            server.invalidate();
        }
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
    pub(crate) fn disable(&mut self) {
        self.invalidate();
        self.server = None;
        self.store = None;
        self.vault_scope = None;
        self.paused = false;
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
    pub(crate) fn suspend(&mut self) {
        self.invalidate();
        self.paused = true;
    }
    pub(crate) fn resume(&mut self) {
        self.paused = false;
    }
    pub(crate) fn pairing_code(&self) -> Option<&str> {
        self.enrollment
            .as_ref()?
            .challenge
            .as_ref()
            .map(|(_, code)| code.as_str())
    }
    pub(crate) fn pair(&mut self, role: Role, label: &str, now: Instant) {
        let label: String = label
            .trim()
            .chars()
            .filter(|c| !c.is_control() && !matches!(c,'\u{202a}'..='\u{202e}'|'\u{2066}'..='\u{2069}'))
            .take(64)
            .collect();
        let label = if label.is_empty() { format!("{role:?}") } else { label };
        self.enrollment = Some(Enrollment {
            label,
            role,
            expires: now + Duration::from_secs(120),
            challenge: None,
        });
    }
    pub(crate) fn records(&self) -> Vec<(String, String)> {
        let Some(s) = &self.store else { return vec![] };
        s.state
            .pairs
            .iter()
            .map(|p| {
                (
                    p.id.clone(),
                    format!(
                        "{} · {:?} · {}",
                        p.label,
                        p.role,
                        p.id.chars().take(8).collect::<String>()
                    ),
                )
            })
            .chain(
                s.state
                    .bindings
                    .iter()
                    .filter(|b| {
                        self.vault_scope
                            .as_ref()
                            .is_some_and(|(p, r)| p == &b.vault_path && r == &b.vault_root)
                    })
                    .map(|b| (b.id.clone(), format!("{} · {}", b.alias, b.project.display()))),
            )
            .collect()
    }
    pub(crate) fn history(&self) -> Vec<String> {
        self.store.as_ref().map(Store::history).unwrap_or_default()
    }
    pub(crate) fn revoke(&mut self, id: &str) -> Result<(), String> {
        if !self.records().iter().any(|(key, _)| key == id) {
            return Err("This record is no longer available.".into());
        }
        describe(self.storage().and_then(|s| s.revoke(id).map_err(|_| Code::Unavailable)))?;
        self.invalidate();
        Ok(())
    }
    pub(crate) fn bind(
        &mut self,
        s: &Session,
        project: &Path,
        alias: &str,
        entry: EntryId,
        field: &str,
        purpose: BindingPurpose,
    ) -> Result<(), String> {
        let (svc, path, root) = describe(vault(s))?;
        let project = describe(launch::project(project))?;
        let parsed = describe(launch::template(&project))?.0;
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
            alias: alias.into(),
            purpose,
            entry: entry.uuid().to_string(),
            field: field.into(),
            destination: None,
        };
        describe(self.storage())?
            .bind(b)
            .map_err(|_| "Could not persist the binding.")?;
        self.invalidate();
        Ok(())
    }
    /// Check desktop-owned authority before opening a template at a client-supplied path.
    fn registered_project(&self, path: &str) -> Result<PathBuf, Code> {
        let project = launch::project(Path::new(path))?;
        let (vault, root) = self.vault_scope.as_ref().ok_or(Code::Locked)?;
        let registered = self.store.as_ref().is_some_and(|store| {
            store
                .state
                .bindings
                .iter()
                .any(|b| b.vault_path == *vault && b.vault_root == *root && b.project == project)
        });
        if registered {
            Ok(project)
        } else {
            Err(Code::MissingBinding)
        }
    }

    fn binding(&self, s: &Session, project: &Path, alias: &str, run: bool) -> Result<Binding, Code> {
        let (svc, path, root) = vault(s)?;
        let b = self
            .store
            .as_ref()
            .and_then(|st| {
                st.state.bindings.iter().find(|b| {
                    b.vault_path == path
                        && b.vault_root == root
                        && b.project == project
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
        !self.waiting.is_empty()
    }
    pub(crate) fn pending(&mut self, now: Instant) -> Option<PromptSummary> {
        let (id, p) = self.queue.visible(now)?;
        let caller = self
            .store
            .as_ref()
            .and_then(|store| store.state.pairs.iter().find(|pair| pair.id == p.peer))
            .map(|pair| {
                format!(
                    "{} ({:?} · {})",
                    pair.label,
                    pair.role,
                    pair.id.chars().take(8).collect::<String>()
                )
            })
            .unwrap_or_default();
        let (heading, details, choices) = match &p.action {
            Action::Pair(role, code, label) => (
                format!("Pair this {role:?} client?"),
                vec![label.clone(), format!("Comparison code: {code}")],
                vec![],
            ),
            Action::Launch {
                project,
                program,
                argv,
                keys,
                ..
            } => (
                "Release values to this terminal once?".into(),
                vec![
                    project.display().to_string(),
                    format!("Program: {}", program.display()),
                    format!("Arguments: {argv:?}"),
                    format!("Recipient: {caller}"),
                    format!("Environment: {}", keys.join(", ")),
                ],
                vec![],
            ),
            Action::Fill {
                origin,
                action,
                choices,
                ..
            } => (
                "Choose a login to fill once".into(),
                vec![
                    origin.clone(),
                    format!("Form action: {action}"),
                    format!("Browser: {caller}"),
                    "Fields: username and password".into(),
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
        };
        Some(PromptSummary {
            id,
            heading,
            details,
            choices,
        })
    }
    pub(crate) fn choose_login(&mut self, id: ApprovalId, entry: EntryId) -> Result<(), String> {
        self.selected = Some((id, entry));
        Ok(())
    }
    fn enqueue(
        &mut self,
        route: &Arc<Route>,
        peer: String,
        revision: u64,
        action: Action,
        now: Instant,
    ) -> Result<(), Code> {
        let event = self
            .storage()?
            .intent(&peer, action.operation(), action.scope())
            .map_err(|_| Code::Unavailable)?;
        match self
            .queue
            .enqueue(route.connection, Plan { peer, revision, action }, now)
        {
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
        let i = self
            .waiting
            .iter()
            .position(|w| w.id == id)
            .ok_or("This request is no longer active.")?;
        if !allow {
            self.queue.deny(id, now).map_err(|_| "This approval expired.")?;
            let w = self.waiting.remove(i);
            w.route.send(self.epoch(), Err(Code::Denied));
            return describe(self.finish(&w.event, "denied", None));
        }
        let conn = self.waiting[i].route.connection;
        self.queue.approve(id, now).map_err(|_| "This approval expired.")?;
        let plan = self
            .queue
            .dispatch(id, conn, now, |p| p)
            .map_err(|_| "This request is no longer active.")?;
        let w = self.waiting.remove(i);
        let choice = self.selected.take().filter(|(k, _)| *k == id).map(|(_, entry)| entry);
        let result =
            if !w.route.connected() || self.paused || s.access_service().is_none() || plan.revision != s.revision {
                Err(Code::Cancelled)
            } else {
                self.release(s, &w, plan, choice, now)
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
                describe(Err(code))
            }
        }
    }
    fn release(
        &mut self,
        s: &Session,
        w: &Waiting,
        plan: Plan,
        choice: Option<EntryId>,
        now: Instant,
    ) -> Result<Option<ResultBody>, Code> {
        let (svc, _, _) = vault(s)?;
        self.finish(&w.event, "intent", None)?;
        let conn = w.route.connection;
        match plan.action {
            Action::Pair(role, _, label) => {
                let bearer = Bearer::new(random_id()).map_err(|_| Code::Unavailable)?;
                self.storage()?
                    .add_pair(role, &label, bearer.expose())
                    .map_err(|_| Code::Unavailable)?;
                self.finish(&w.event, "approved", None)?;
                Ok(Some(ResultBody::Paired { bearer }))
            }
            Action::Launch {
                project,
                program,
                identity,
                directory,
                digest,
                bindings,
                ..
            } => {
                if launch::directory_identity(&project)? != directory
                    || launch::project(&project)? != project
                    || program.canonicalize().ok().as_ref() != Some(&program)
                    || launch::Identity::executable(&program)? != identity
                {
                    return Err(Code::PlanChanged);
                }
                let (parsed, current) = launch::template(&project)?;
                if current != digest {
                    return Err(Code::PlanChanged);
                }
                for b in &bindings {
                    if self.binding(s, &project, &b.alias, true)?.id != b.id {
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
                let body = ResultBody::Released { env };
                let body = bounded(&w.route.id, body)?;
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
                origin,
                action,
                tab,
                document,
                nonce,
                choices,
            } => {
                let entry = choice.ok_or(Code::Denied)?;
                if !choices.iter().any(|(id, _)| *id == entry)
                    || !logins(svc, &origin).iter().any(|(id, _)| *id == entry)
                {
                    return Err(Code::BindingChanged);
                }
                let ticket = random_id();
                self.tickets.insert(
                    ticket.clone(),
                    Ticket {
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
            Action::Workflow { binding, revision } => {
                let BindingPurpose::Workflow { owner, repo, workflow } = &binding.purpose else {
                    return Err(Code::WrongCapability);
                };
                if self.binding(s, &binding.project, &binding.alias, false)?.id != binding.id {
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
    fn request(
        &mut self,
        s: &Session,
        route: &Arc<Route>,
        op: Operation,
        now: Instant,
    ) -> Result<Option<ResultBody>, Code> {
        if !route.connected() {
            return Err(Code::Cancelled);
        }
        self.storage()?;
        let conn = route.connection;
        if let Operation::Authenticate { role, bearer } = op {
            if self.peers.contains_key(&conn) {
                return Err(Code::Replay);
            }
            let peer = self
                .storage()?
                .authenticate(role, bearer.expose())
                .ok_or(Code::Unpaired)?;
            self.peers.insert(conn, (peer, role));
            return Ok(Some(ResultBody::Authenticated));
        }
        let is_pair = matches!(op, Operation::PairBegin { .. } | Operation::PairConfirm { .. });
        if !is_pair && !self.peers.contains_key(&conn) {
            return Err(Code::Unpaired);
        }
        if self.paused || s.is_busy() || s.prompt.is_some() {
            return Err(if is_pair {
                Code::Denied
            } else if self.paused {
                Code::Suspended
            } else {
                Code::Busy
            });
        }
        let (svc, _, _) = vault(s)?;
        match op {
            Operation::PairBegin { role } => {
                if self.peers.contains_key(&conn) {
                    return Err(Code::Replay);
                }
                let en = self
                    .enrollment
                    .as_mut()
                    .filter(|e| e.role == role && now < e.expires && e.challenge.is_none())
                    .ok_or(Code::Denied)?;
                let code = format!("{:06}", rand::random_range(0..1_000_000));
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
                self.enrollment = None;
                self.enqueue(
                    route,
                    "enrollment".into(),
                    s.revision,
                    Action::Pair(role, code, label),
                    now,
                )?;
                Ok(None)
            }
            op => {
                let (peer, role) = self.peers.get(&conn).cloned().ok_or(Code::Unpaired)?;
                match op {
                    Operation::CheckBindings { project } if role == Role::Terminal => {
                        let project = self.registered_project(&project)?;
                        let parsed = launch::template(&project)?.0;
                        let bindings = parsed
                            .aliases()
                            .into_iter()
                            .map(|a| {
                                (
                                    a.into(),
                                    if self.binding(s, &project, a, true).is_ok() {
                                        BindingState::Ready
                                    } else {
                                        BindingState::Missing
                                    },
                                )
                            })
                            .collect();
                        Ok(Some(ResultBody::Bindings { bindings }))
                    }
                    Operation::Launch {
                        project,
                        executable,
                        argv,
                    } if role == Role::Terminal => {
                        let project = self.registered_project(&project)?;
                        let (parsed, digest) = launch::template(&project)?;
                        let program = PathBuf::from(executable)
                            .canonicalize()
                            .map_err(|_| Code::PlanChanged)?;
                        let identity = launch::Identity::executable(&program)?;
                        let bindings = parsed
                            .aliases()
                            .into_iter()
                            .map(|a| self.binding(s, &project, a, true))
                            .collect::<Result<Vec<_>, _>>()?;
                        let candidates = svc.access_candidates(clock());
                        let keys = parsed
                            .entries()
                            .iter()
                            .map(|(key, value)| match value {
                                Value::Literal(_) => Ok(format!("{key} (literal)")),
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
                                    Ok(format!("{key} = {{{{{alias}}}}} ({title:?}, {:?})", b.field))
                                }
                            })
                            .collect::<Result<Vec<_>, Code>>()?;
                        self.enqueue(
                            route,
                            peer,
                            s.revision,
                            Action::Launch {
                                directory: launch::directory_identity(&project)?,
                                project,
                                program,
                                identity,
                                argv,
                                digest,
                                bindings,
                                keys,
                            },
                            now,
                        )?;
                        Ok(None)
                    }
                    Operation::LaunchAck { request } if role == Role::Terminal => {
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
                    Operation::LaunchFailed { request } if role == Role::Terminal => {
                        let key = (conn, request);
                        let d = self.receipts.get(&key).filter(|d| d.acked).ok_or(Code::Replay)?;
                        let event = d.event.clone();
                        self.receipts.remove(&key);
                        self.finish(&event, "delivered", Some("received; execution failed"))?;
                        Ok(Some(ResultBody::Authenticated))
                    }
                    Operation::WorkflowStatus {
                        project,
                        binding,
                        revision,
                    } if role == Role::Terminal => {
                        let project = self.registered_project(&project)?;
                        let binding = self.binding(s, &project, &binding, false)?;
                        self.enqueue(route, peer, s.revision, Action::Workflow { binding, revision }, now)?;
                        Ok(None)
                    }
                    Operation::PrepareFill {
                        tab_id,
                        document_id,
                        origin: site,
                        action,
                        nonce,
                    } if role == Role::Browser => {
                        if origin(&site)? != site || origin(&action)? != site {
                            return Err(Code::InvalidRequest);
                        }
                        let choices = logins(svc, &site);
                        if choices.is_empty() {
                            return Err(Code::MissingBinding);
                        }
                        self.enqueue(
                            route,
                            peer,
                            s.revision,
                            Action::Fill {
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
                            return Err(Code::Expired);
                        }
                        if !logins(svc, &t.origin).iter().any(|(entry, _)| *entry == t.entry) {
                            return Err(Code::BindingChanged);
                        }
                        let read = |field: &str| {
                            svc.read_access_field(t.entry, field, clock())
                                .map(|v| Secret::new(v.as_str().into()))
                                .map_err(|_| Code::BindingChanged)
                        };
                        let body = bounded(
                            &route.id,
                            ResultBody::Login {
                                username: read("UserName")?,
                                password: read("Password")?,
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
                    _ => Err(Code::WrongCapability),
                }
            }
        }
    }
    fn closed(&mut self, conn: u64) {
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
    pub(crate) fn tick(&mut self, s: &Session, now: Instant) -> bool {
        let mut changed = false;
        if self.enrollment.as_ref().is_some_and(|en| now >= en.expires) {
            self.enrollment = None;
            changed = true;
        }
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
        for id in self.queue.expire(now) {
            if let Some(i) = self.waiting.iter().position(|w| w.id == id) {
                let w = self.waiting.remove(i);
                w.route.send(self.epoch(), Err(Code::Expired));
                let _ = self.finish(&w.event, "expired", None);
                changed = true;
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
                        Err(code) => {
                            route.send(self.epoch(), Err(code));
                        }
                        Ok(None) => {}
                    }
                }
            }
        }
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
                let mut b = self.binding(s, &w.binding.project, &w.binding.alias, false)?;
                if b.id != w.binding.id || b.destination.is_some_and(|d| d != ids) {
                    return Err(Code::BindingChanged);
                }
                if b.destination.is_none() {
                    b.destination = Some(ids);
                    self.storage()?.bind(b).map_err(|_| Code::Unavailable)?;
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
