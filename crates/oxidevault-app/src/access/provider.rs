//! Read-only GitHub Actions adapter. Production URLs are constructed here from validated
//! segments; response URLs and pagination links never determine the authenticated destination.
// @see docs/specs/320-approvals/spec.md [FR-6] [NFR-1]
// @see docs/specs/320-approvals/design.md [DES-SCOPE]
// @see docs/specs/410-agent-tools/spec.md [FR-6]
// @see docs/specs/410-agent-tools/design.md [DES-LOOKUP]

use std::io::Read;
use std::time::Duration;

use oxidevault_access::protocol::{Code, ResultBody};
use serde::Deserialize;
use serde::de::DeserializeOwned;
use zeroize::Zeroizing;

const LIMIT: usize = 1024 * 1024;
const PAGES: u32 = 5;
type Identity = (u64, u64);
type LookupResult = Result<(Identity, ResultBody), Code>;

pub(super) fn valid_target(owner: &str, repo: &str, workflow: &str) -> bool {
    let segment = |value: &str, max: usize| {
        !value.is_empty()
            && value.len() <= max
            && !matches!(value, "." | "..")
            && value
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'-' | b'_'))
    };
    segment(owner, 39)
        && owner.bytes().all(|byte| byte.is_ascii_alphanumeric() || byte == b'-')
        && !owner.starts_with('-')
        && !owner.ends_with('-')
        && segment(repo, 100)
        && segment(workflow, 255)
        && workflow
            .rsplit_once('.')
            .is_some_and(|(stem, ext)| !stem.is_empty() && matches!(ext, "yml" | "yaml"))
}

#[derive(Deserialize)]
struct Repository {
    id: u64,
    full_name: String,
}

#[derive(Deserialize)]
struct Run {
    id: u64,
    workflow_id: u64,
    run_number: u64,
    run_attempt: u64,
    repository: Repository,
    head_sha: String,
    path: String,
    status: String,
    conclusion: Option<String>,
}

#[derive(Deserialize)]
struct RunPage {
    total_count: u64,
    workflow_runs: Vec<Run>,
}

#[derive(Deserialize)]
struct Job {
    id: u64,
    run_id: u64,
    run_attempt: Option<u64>,
    head_sha: String,
    name: String,
    conclusion: Option<String>,
}

#[derive(Deserialize)]
struct JobPage {
    total_count: u64,
    jobs: Vec<Job>,
}

struct Page {
    body: Zeroizing<Vec<u8>>,
    next: bool,
}

fn http_status(status: u16, limited: bool) -> Result<(), Code> {
    match status {
        200 => Ok(()),
        401 => Err(Code::AuthenticationFailed),
        429 => Err(Code::RateLimited),
        403 if limited => Err(Code::RateLimited),
        403 => Err(Code::PermissionDenied),
        404 => Err(Code::NotFoundOrInaccessible),
        _ => Err(Code::ProviderUnavailable),
    }
}

fn fetch(agent: &ureq::Agent, route: &str, token: &str) -> Result<Page, Code> {
    let authorization = Zeroizing::new(format!("Bearer {token}"));
    let mut header = ureq::http::HeaderValue::from_str(&authorization).map_err(|_| Code::AuthenticationFailed)?;
    header.set_sensitive(true);
    let mut response = agent
        .get(format!("https://api.github.com{route}"))
        .header("authorization", header)
        .header("accept", "application/vnd.github+json")
        .header("accept-encoding", "identity")
        .header("x-github-api-version", "2026-03-10")
        .call()
        .map_err(|_| Code::ProviderUnavailable)?;
    let headers = response.headers();
    let limited = headers.contains_key("retry-after") || headers.get("x-ratelimit-remaining").is_some_and(|v| v == "0");
    http_status(response.status().as_u16(), limited)?;
    if headers.get("content-encoding").is_some_and(|v| v != "identity") {
        return Err(Code::ProviderUnavailable);
    }
    let next = headers.get_all("link").iter().any(|h| {
        h.to_str().ok().is_some_and(|v| {
            v.split(',')
                .any(|link| link.split(';').skip(1).any(|param| param.trim() == "rel=\"next\""))
        })
    });
    let mut body = Zeroizing::new(Vec::new());
    response
        .body_mut()
        .as_reader()
        .take(LIMIT as u64 + 1)
        .read_to_end(&mut body)
        .map_err(|_| Code::ProviderUnavailable)?;
    if body.len() > LIMIT {
        return Err(Code::Incomplete);
    }
    Ok(Page { body, next })
}

fn production_config() -> ureq::config::Config {
    ureq::Agent::config_builder()
        .https_only(true)
        .proxy(None)
        .max_redirects(0)
        .max_idle_connections(0)
        .http_status_as_error(false)
        .timeout_global(Some(Duration::from_secs(10)))
        .user_agent("OxideVault")
        .build()
}

/// Resolve a first-use binding from a matching run, or verify already-pinned IDs. The caller
/// must commit both returned IDs together against the unchanged binding and vault generation.
#[derive(Default, Clone)]
pub(super) struct Client {
    #[cfg(test)]
    pub(super) fixture: Option<Fixture>,
}

#[cfg(test)]
pub(super) type Fixture = std::sync::Arc<dyn Fn(&str, &str) -> Result<(Vec<u8>, bool), Code> + Send + Sync>;

impl Client {
    // @see docs/specs/320-approvals/spec.md [FR-6]
    // @see docs/specs/320-approvals/design.md [DES-SCOPE]
    pub(super) fn lookup(
        &self,
        target: Target<'_>,
        token: &str,
        still_authorized: impl Fn() -> bool + Send + Sync,
    ) -> LookupResult {
        #[cfg(test)]
        if let Some(fixture) = &self.fixture {
            return lookup_with(target, token, &still_authorized, |route| {
                let (body, next) = fixture(route, token)?;
                Ok(Page {
                    body: Zeroizing::new(body),
                    next,
                })
            });
        }
        let agent: ureq::Agent = production_config().into();
        lookup_with(target, token, &still_authorized, |route| fetch(&agent, route, token))
    }
}

#[derive(Clone, Copy)]
pub(super) struct Target<'a> {
    pub(super) owner: &'a str,
    pub(super) repo: &'a str,
    pub(super) workflow: &'a str,
    pub(super) revision: &'a str,
    pub(super) pinned: Option<Identity>,
}

struct Pages<'a, F, C> {
    fetch: F,
    authorized: &'a C,
}

impl<F, C> Pages<'_, F, C>
where
    F: FnMut(&str) -> Result<Page, Code>,
    C: Fn() -> bool,
{
    /// Always compute the next URL locally and recheck the live session before each GET.
    fn read<T: DeserializeOwned>(&mut self, route: &str) -> Result<(T, bool), Code> {
        if !(self.authorized)() {
            return Err(Code::Cancelled);
        }
        let page = (self.fetch)(route)?;
        if !(self.authorized)() {
            return Err(Code::Cancelled);
        }
        if page.body.len() > LIMIT {
            return Err(Code::Incomplete);
        }
        let parsed = serde_json::from_slice(&page.body).map_err(|_| Code::ProviderUnavailable)?;
        Ok((parsed, page.next))
    }
}

fn lookup_with(
    target: Target<'_>,
    token: &str,
    authorized: &impl Fn() -> bool,
    fetch: impl FnMut(&str) -> Result<Page, Code>,
) -> LookupResult {
    let Target {
        owner,
        repo,
        workflow,
        revision,
        pinned,
    } = target;
    if !valid_target(owner, repo, workflow) || revision.len() != 40 || !revision.bytes().all(|b| b.is_ascii_hexdigit())
    {
        return Err(Code::InvalidRequest);
    }
    if token.is_empty() || token.len() > 4096 || !token.bytes().all(|b| b.is_ascii_graphic()) {
        return Err(Code::AuthenticationFailed);
    }
    if pinned.is_some_and(|(repository, workflow)| repository == 0 || workflow == 0) {
        return Err(Code::BindingChanged);
    }
    let mut pages = Pages { fetch, authorized };
    let full_name = format!("{owner}/{repo}");
    let workflow_path = format!(".github/workflows/{workflow}");
    let selector = pinned.map_or_else(|| workflow.to_owned(), |(_, id)| id.to_string());
    let mut identity = pinned;
    let mut best: Option<Run> = None;
    let mut seen = 0;
    for i in 1..=PAGES {
        let route = format!(
            "/repos/{owner}/{repo}/actions/workflows/{selector}/runs?head_sha={revision}&per_page=100&page={i}"
        );
        let (page, next): (RunPage, _) = pages.read(&route)?;
        if page.workflow_runs.len() > 100 {
            return Err(Code::Incomplete);
        }
        seen += page.workflow_runs.len() as u64;
        for run in page.workflow_runs {
            let path = run.path.split_once('@').map_or(run.path.as_str(), |(p, _)| p);
            let ids = (run.repository.id, run.workflow_id);
            if !run.repository.full_name.eq_ignore_ascii_case(&full_name)
                || path != workflow_path
                || !run.head_sha.eq_ignore_ascii_case(revision)
                || ids.0 == 0
                || ids.1 == 0
                || identity.is_some_and(|known| known != ids)
            {
                return Err(Code::BindingChanged);
            }
            if run.id == 0 || run.run_number == 0 || run.run_attempt == 0 {
                return Err(Code::ProviderUnavailable);
            }
            identity = Some(ids);
            let order = |r: &Run| (r.run_number, r.run_attempt, r.id);
            if best.as_ref().is_none_or(|prior| order(&run) > order(prior)) {
                best = Some(run);
            }
        }
        if !next && seen >= page.total_count {
            break;
        }
        if i == PAGES {
            return Err(Code::Incomplete);
        }
    }
    let run = best.ok_or(Code::NoRun)?;
    let identity = identity.ok_or(Code::NoRun)?;
    let complete = run.status == "completed";
    if !matches!(
        run.status.as_str(),
        "queued" | "in_progress" | "completed" | "requested" | "waiting" | "pending"
    ) || (complete
        && !matches!(
            run.conclusion.as_deref(),
            Some(
                "action_required"
                    | "cancelled"
                    | "failure"
                    | "neutral"
                    | "success"
                    | "skipped"
                    | "stale"
                    | "timed_out"
                    | "startup_failure"
            )
        ))
        || (!complete && run.conclusion.is_some())
    {
        return Err(Code::ProviderUnavailable);
    }
    let failed_job = if run.conclusion.as_deref() == Some("failure") {
        let mut first: Option<(u64, String)> = None;
        let mut seen_jobs = 0;
        for i in 1..=PAGES {
            let route = format!(
                "/repos/{owner}/{repo}/actions/runs/{}/attempts/{}/jobs?per_page=100&page={i}",
                run.id, run.run_attempt
            );
            let (page, next): (JobPage, _) = pages.read(&route)?;
            if page.jobs.len() > 100 {
                return Err(Code::Incomplete);
            }
            seen_jobs += page.jobs.len() as u64;
            for job in page.jobs {
                if job.run_id != run.id
                    || !job.head_sha.eq_ignore_ascii_case(revision)
                    || job.run_attempt.is_some_and(|a| a != run.run_attempt)
                {
                    return Err(Code::BindingChanged);
                }
                if job.id == 0 {
                    return Err(Code::ProviderUnavailable);
                }
                if job.conclusion.as_deref() == Some("failure") && first.as_ref().is_none_or(|(id, _)| job.id < *id) {
                    first = Some((job.id, job.name));
                }
            }
            if !next && seen_jobs >= page.total_count {
                break;
            }
            if i == PAGES {
                return Err(Code::Incomplete);
            }
        }
        first.and_then(|(_, name)| printable_name(&name, token))
    } else {
        None
    };
    Ok((
        identity,
        ResultBody::Workflow {
            status: run.status,
            conclusion: run.conclusion,
            failed_job,
        },
    ))
}

fn printable_name(name: &str, token: &str) -> Option<String> {
    if name.contains(token) {
        return None;
    }
    let name: String = name
        .chars()
        .filter(|ch| ch.is_ascii_graphic() || *ch == ' ')
        .take(128)
        .collect();
    let name = name.trim();
    (!name.is_empty() && !name.contains(token)).then(|| name.to_owned())
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;

    use super::*;
    use serde_json::{Value, json};

    const SHA: &str = "0123456789abcdef0123456789abcdef01234567";
    const TOKEN: &str = "fixture-only-token";

    fn target() -> Target<'static> {
        Target {
            owner: "demo",
            repo: "example",
            workflow: "build.yml",
            pinned: None,
            revision: SHA,
        }
    }

    fn page(value: &Value) -> Page {
        Page {
            body: Zeroizing::new(serde_json::to_vec(value).unwrap()),
            next: false,
        }
    }

    fn run(id: u64, number: u64, attempt: u64, state: &str, conclusion: Option<&str>) -> Value {
        json!({"id":id,"run_number":number,"run_attempt":attempt,"workflow_id":22,"head_sha":SHA,
            "repository":{"id":11,"full_name":"Demo/Example"},"path":".github/workflows/build.yml@main",
            "status":state,"conclusion":conclusion})
    }

    #[test]
    fn chooses_attempt_and_lowest_failed_job_across_pages_and_pins_verified_ids() {
        let mut routes = Vec::new();
        let replies = vec![
            page(
                &json!({"total_count":3,"workflow_runs":[run(3,3,1,"completed",Some("success")),run(7,4,1,"completed",Some("success"))]}),
            ),
            page(&json!({"total_count":3,"workflow_runs":[run(7,4,2,"completed",Some("failure"))]})),
            page(
                &json!({"total_count":2,"jobs":[{"id":9,"run_id":7,"run_attempt":2,"head_sha":SHA,"name":"job 9","conclusion":"failure"}]}),
            ),
            page(
                &json!({"total_count":2,"jobs":[{"id":1,"run_id":7,"run_attempt":2,"head_sha":SHA,"name":"fixture job","conclusion":"failure","steps":[{"name":"omitted"}]}]}),
            ),
        ];
        let mut replies = replies.into_iter();
        let (ids, result) = lookup_with(target(), TOKEN, &|| true, |route| {
            routes.push(route.to_owned());
            Ok(replies.next().unwrap())
        })
        .unwrap();
        assert_eq!(ids, (11, 22));
        assert!(
            matches!(result,ResultBody::Workflow{status,conclusion:Some(c),failed_job:Some(j)} if status=="completed" && c=="failure" && j=="fixture job")
        );
        assert_eq!(
            routes,
            [
                format!("/repos/demo/example/actions/workflows/build.yml/runs?head_sha={SHA}&per_page=100&page=1"),
                format!("/repos/demo/example/actions/workflows/build.yml/runs?head_sha={SHA}&per_page=100&page=2"),
                "/repos/demo/example/actions/runs/7/attempts/2/jobs?per_page=100&page=1".into(),
                "/repos/demo/example/actions/runs/7/attempts/2/jobs?per_page=100&page=2".into(),
            ]
        );
    }

    #[test]
    fn running_build_and_empty_result_use_only_the_runs_endpoint() {
        let mut fixed = target();
        fixed.pinned = Some((11, 22));
        let (_, result) = lookup_with(fixed, TOKEN, &|| true, |route| {
            assert!(route.contains("/workflows/22/runs?"));
            Ok(page(
                &json!({"total_count":1,"workflow_runs":[run(1,1,1,"in_progress",None)]}),
            ))
        })
        .unwrap();
        assert!(matches!(result,ResultBody::Workflow{status,conclusion:None,failed_job:None} if status=="in_progress"));
        assert_eq!(
            lookup_with(target(), TOKEN, &|| true, |_| Ok(page(
                &json!({"total_count":0,"workflow_runs":[]})
            )))
            .unwrap_err(),
            Code::NoRun
        );
    }

    #[test]
    fn changed_scope_invalid_input_and_injected_status_are_never_returned() {
        for key in ["repository", "path", "head_sha", "workflow_id"] {
            let mut fixed = target();
            fixed.pinned = Some((11, 22));
            let mut record = run(1, 1, 1, "completed", Some("success"));
            record[key] = match key {
                "repository" => json!({"id":12,"full_name":"Another/Repository"}),
                "path" => json!(".github/workflows/other.yml"),
                "head_sha" => json!("0000000000000000000000000000000000000000"),
                _ => json!(33),
            };
            assert_eq!(
                lookup_with(fixed, TOKEN, &|| true, |_| Ok(page(
                    &json!({"total_count":1,"workflow_runs":[record]})
                )))
                .unwrap_err(),
                Code::BindingChanged
            );
        }
        let mut bad = target();
        bad.workflow = "../alternate.yml";
        assert_eq!(
            lookup_with(bad, TOKEN, &|| true, |_| panic!("invalid route fetched")).unwrap_err(),
            Code::InvalidRequest
        );
        assert!(printable_name("build fixture-only-token debug", TOKEN).is_none());
        assert_eq!(printable_name("linux\ncheck", TOKEN).as_deref(), Some("linuxcheck"));
        assert!(printable_name("fixture-only-\ntoken", TOKEN).is_none());
        assert_eq!(
            lookup_with(target(), TOKEN, &|| true, |_| Ok(page(
                &json!({"total_count":1,"workflow_runs":[run(1,1,1,TOKEN,None)]})
            )))
            .unwrap_err(),
            Code::ProviderUnavailable
        );
    }

    #[test]
    fn limits_and_revocation_stop_additional_requests() {
        let calls = Cell::new(0);
        let result = lookup_with(target(), TOKEN, &|| true, |_| {
            calls.set(calls.get() + 1);
            let mut p = page(&json!({"total_count":2,"workflow_runs":[]}));
            p.next = true;
            Ok(p)
        });
        assert_eq!(result.unwrap_err(), Code::Incomplete);
        assert_eq!(calls.get(), PAGES);
        assert_eq!(
            lookup_with(target(), TOKEN, &|| false, |_| panic!(
                "denied request reached provider"
            ))
            .unwrap_err(),
            Code::Cancelled
        );
        let active = Cell::new(true);
        assert_eq!(
            lookup_with(target(), TOKEN, &|| active.get(), |_| {
                active.set(false);
                Ok(page(
                    &json!({"total_count":1,"workflow_runs":[run(1,1,1,"completed",Some("failure"))]}),
                ))
            })
            .unwrap_err(),
            Code::Cancelled
        );
        assert_eq!(
            lookup_with(target(), TOKEN, &|| true, |_| Ok(Page {
                body: Zeroizing::new(vec![0; LIMIT + 1]),
                next: false
            }))
            .unwrap_err(),
            Code::Incomplete
        );
    }

    #[test]
    fn production_http_gate_rejects_redirects_and_propagates_timeouts() {
        use std::sync::Arc;
        use std::sync::atomic::{AtomicUsize, Ordering};
        use ureq::middleware::MiddlewareNext;
        use ureq::{Body, SendBody};

        let config = production_config();
        assert!(config.https_only() && config.proxy().is_none());
        assert_eq!(config.max_redirects(), 0);
        assert_eq!(config.timeouts().global, Some(Duration::from_secs(10)));
        for timeout in [true, false] {
            let requests = Arc::new(AtomicUsize::new(0));
            let observed = requests.clone();
            let agent: ureq::Agent = ureq::Agent::config_builder()
                .middleware(
                    move |request: ureq::http::Request<SendBody>,
                          _: MiddlewareNext|
                          -> Result<ureq::http::Response<Body>, ureq::Error> {
                        observed.fetch_add(1, Ordering::SeqCst);
                        assert_eq!(request.method(), "GET");
                        assert_eq!(request.uri().host(), Some("api.github.com"));
                        assert!(request.headers()["authorization"].is_sensitive());
                        assert!(request.headers()["authorization"].as_bytes() == format!("Bearer {TOKEN}").as_bytes());
                        if timeout {
                            return Err(ureq::Error::Timeout(ureq::Timeout::Global));
                        }
                        Ok(ureq::http::Response::builder()
                            .status(307)
                            .header("Location", "https://different.invalid/redirect")
                            .body(Body::builder().data("fixture body must not reach the client"))?)
                    },
                )
                .build()
                .into();
            assert!(matches!(
                lookup_with(target(), TOKEN, &|| true, |route| fetch(&agent, route, TOKEN)),
                Err(Code::ProviderUnavailable)
            ));
            assert_eq!(requests.load(Ordering::SeqCst), 1);
        }
    }

    #[test]
    fn classify_http_errors_without_revealing_private_repository_information() {
        for (status, limited, code) in [
            (301, false, Code::ProviderUnavailable),
            (401, false, Code::AuthenticationFailed),
            (403, false, Code::PermissionDenied),
            (403, true, Code::RateLimited),
            (429, false, Code::RateLimited),
            (404, false, Code::NotFoundOrInaccessible),
            (500, false, Code::ProviderUnavailable),
        ] {
            assert_eq!(http_status(status, limited), Err(code));
        }
    }
}

#[cfg(test)]
mod live_transport {
    use super::{Client, Code, Target};

    /// Opt-in verification of TLS and the actual GET transport without reading an account token.
    #[test]
    #[ignore = "requires outbound TLS to the public GitHub API"]
    fn public_api_rejects_the_synthetic_credential() {
        let target = Target {
            owner: "rixrix",
            repo: "oxidevault",
            workflow: "platform-builds.yml",
            revision: "7b7699d35f486f688a09ed600b539a4cc7a78508",
            pinned: None,
        };
        let result = Client::default().lookup(target, "oxidevault-synthetic-invalid-credential", || true);
        assert!(matches!(result, Err(Code::AuthenticationFailed)));
    }
}
