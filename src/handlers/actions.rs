//! Repository Actions task listing.

use std::sync::Mutex;

use super::Handler;
use super::repos::{find_repo, find_writable_repo};
use crate::api::{ApiRequest, ApiResponse, ApiResult};
use crate::operation::ops;
use crate::state::{OwnerKind, State, lock};

/// Parses the identifier routed by the pinned Actions operation.
fn run_id(request: &ApiRequest) -> Result<i64, ApiResponse> {
    request
        .param("run_id")
        .parse()
        .map_err(|_| ApiResponse::error(400, "invalid action run identifier"))
}

/// Tests repeated query parameters as alternatives, as Forgejo status filters do.
fn matches_query(request: &ApiRequest, key: &str, value: Option<&str>) -> bool {
    request.query(key).is_none()
        || request
            .query
            .iter()
            .any(|(name, expected)| name == key && value == Some(expected.as_str()))
}

/// Adds an instance-relative web URL without persisting a server address in state.
fn render_run(request: &ApiRequest, run: &crate::types::ActionRun) -> crate::types::ActionRun {
    let mut run = run.clone();
    run.html_url = Some(format!(
        "{}/{}/{}/actions/runs/{}",
        request.web_url,
        request.param("owner"),
        request.param("repo"),
        run.index_in_repo.unwrap_or_default()
    ));
    run
}

impl Handler for ops::ListActionRuns {
    fn handle(state: &Mutex<State>, request: &ApiRequest) -> ApiResult {
        request.require_scope("read:repository")?;
        let mut state = lock(state);
        let found = find_repo(&state, request)?;
        let repo = state
            .user_mut(&found.owner)
            .and_then(|user| user.repo_mut(&found.name))
            .expect("visible repository exists");
        for run in repo.action_runs.values_mut() {
            run.advance();
        }
        let limit = request
            .query("limit")
            .and_then(|value| value.parse::<usize>().ok())
            .unwrap_or(50)
            .clamp(1, 50);
        let page = request
            .query("page")
            .and_then(|value| value.parse::<usize>().ok())
            .unwrap_or(1)
            .max(1);
        let runs: Vec<_> = repo
            .action_runs
            .values()
            .rev()
            .filter(|run| {
                matches_query(request, "workflow_id", run.run.workflow_id.as_deref())
                    && matches_query(request, "event", run.run.event.as_deref())
                    && matches_query(request, "status", run.run.status.as_deref())
                    && matches_query(request, "branch", run.run.prettyref.as_deref())
                    && matches_query(request, "head_sha", run.run.commit_sha.as_deref())
            })
            .collect();
        Ok(ApiResponse::ok(crate::types::ListActionRunResponse {
            total_count: Some(runs.len() as i64),
            workflow_runs: runs
                .into_iter()
                .skip(page.saturating_sub(1).saturating_mul(limit))
                .take(limit)
                .map(|run| render_run(request, &run.run))
                .collect(),
        }))
    }
}

impl Handler for ops::ActionRun {
    fn handle(state: &Mutex<State>, request: &ApiRequest) -> ApiResult {
        request.require_scope("read:repository")?;
        let id = run_id(request)?;
        let mut state = lock(state);
        let found = find_repo(&state, request)?;
        let repo = state
            .user_mut(&found.owner)
            .and_then(|user| user.repo_mut(&found.name))
            .expect("visible repository exists");
        let run = repo
            .action_runs
            .get_mut(&id)
            .ok_or_else(ApiResponse::not_found)?;
        run.advance();
        Ok(ApiResponse::ok(render_run(request, &run.run)))
    }
}

impl Handler for ops::ListActionRunJobs {
    fn handle(state: &Mutex<State>, request: &ApiRequest) -> ApiResult {
        request.require_scope("read:repository")?;
        let id = run_id(request)?;
        let state = lock(state);
        let found = find_repo(&state, request)?;
        let run = state
            .user(&found.owner)
            .and_then(|user| user.repo(&found.name))
            .and_then(|repo| repo.action_runs.get(&id))
            .ok_or_else(ApiResponse::not_found)?;
        let jobs: Vec<_> = (0..run.jobs.len())
            .map(|position| render_job(request, &found.owner, &found.name, run, position))
            .collect();
        Ok(ApiResponse::ok(jobs))
    }
}

impl Handler for ops::RepoGetActionJobLogs {
    fn handle(state: &Mutex<State>, request: &ApiRequest) -> ApiResult {
        request.require_scope("read:repository")?;
        let id: i64 = request
            .param("job_id")
            .parse()
            .map_err(|_| ApiResponse::error(400, "invalid action job identifier"))?;
        let state = lock(state);
        let found = find_repo(&state, request)?;
        let runs = &state
            .user(&found.owner)
            .and_then(|user| user.repo(&found.name))
            .expect("visible repository exists")
            .action_runs;
        let run = runs
            .values()
            .find(|run| run.jobs.iter().any(|job| job.id == Some(id)))
            .ok_or_else(|| ApiResponse::error(404, "resource does not exist"))?;
        // Forgejo answers this for a job no runner has picked up yet.
        let log = run
            .logs
            .get(&id)
            .ok_or_else(|| ApiResponse::error(404, "job has not been executed yet"))?;
        Ok(ApiResponse::bytes(
            200,
            "text/plain; charset=utf-8",
            log.clone().into_bytes(),
        ))
    }
}

impl Handler for ops::CancelActionRun {
    fn handle(state: &Mutex<State>, request: &ApiRequest) -> ApiResult {
        request.require_scope("write:repository")?;
        let id = run_id(request)?;
        let mut state = lock(state);
        let found = find_writable_repo(&state, request)?;
        let run = state
            .user_mut(&found.owner)
            .and_then(|user| user.repo_mut(&found.name))
            .and_then(|repo| repo.action_runs.get_mut(&id))
            .ok_or_else(ApiResponse::not_found)?;
        run.cancel();
        Ok(ApiResponse::no_content())
    }
}

impl Handler for ops::ListActionTasks {
    fn handle(state: &Mutex<State>, request: &ApiRequest) -> ApiResult {
        request.require_scope("read:repository")?;
        let state = lock(state);
        let found = find_repo(&state, request)?;
        let repo = state
            .user(&found.owner)
            .and_then(|user| user.repo(&found.name))
            .expect("visible repository exists");
        let limit = request
            .query("limit")
            .and_then(|value| value.parse::<usize>().ok())
            .unwrap_or(50)
            .clamp(1, 50);
        let page = request
            .query("page")
            .and_then(|value| value.parse::<usize>().ok())
            .unwrap_or(1)
            .max(1);
        let tasks = repo
            .action_tasks
            .iter()
            .rev()
            .skip(page.saturating_sub(1).saturating_mul(limit))
            .take(limit)
            .cloned()
            .collect();
        Ok(ApiResponse::ok(crate::types::ActionTaskResponse {
            total_count: Some(repo.action_tasks.len() as i64),
            workflow_runs: tasks,
        }))
    }
}

/// Whether a job whose `runs_on` is given is kept by the `labels` query, as Forgejo's
/// `GetActionRunJobs` decides it: without the parameter every job is kept; with it, a job
/// is kept when every one of its labels is among the listed ones, which is what a runner
/// holding those labels could take. A job with no labels is kept only by an empty list.
fn matches_labels(request: &ApiRequest, runs_on: &[String]) -> bool {
    let Some(labels) = request.query("labels") else {
        return true;
    };
    let labels: Vec<&str> = labels.trim().split(',').collect();
    if labels == [""] && runs_on.is_empty() {
        return true;
    }
    !runs_on.is_empty() && runs_on.iter().all(|label| labels.contains(&label.as_str()))
}

/// The job as Forgejo renders it, with the web link of the job's page.
fn render_job(
    request: &ApiRequest,
    owner: &str,
    repo: &str,
    run: &crate::state::ActionRun,
    position: usize,
) -> crate::types::ActionRunJob {
    let mut job = run.jobs[position].clone();
    job.html_url = Some(format!(
        "{}/{owner}/{repo}/actions/runs/{}/jobs/{position}/attempt/{}",
        request.web_url,
        run.run.index_in_repo.unwrap_or_default(),
        job.attempt.filter(|attempt| *attempt != 0).unwrap_or(1)
    ));
    job
}

/// Waiting and running jobs of the repositories `scope` selects, newest first, as Forgejo
/// answers `runners/jobs`: a search with no match is `null`, not an empty list.
fn search_jobs(
    state: &State,
    request: &ApiRequest,
    scope: impl Fn(&crate::state::User, &crate::state::Repo) -> bool,
) -> ApiResult {
    let mut jobs = Vec::new();
    for owner in state.users() {
        for repo in owner.repos.values().filter(|repo| scope(owner, repo)) {
            for run in repo.action_runs.values() {
                for (position, job) in run.jobs.iter().enumerate() {
                    if matches!(job.status.as_deref(), Some("waiting" | "running"))
                        && matches_labels(request, &job.runs_on)
                    {
                        jobs.push(render_job(request, &owner.login, &repo.name, run, position));
                    }
                }
            }
        }
    }
    jobs.sort_by_key(|job| std::cmp::Reverse(job.id));
    Ok(ApiResponse::ok((!jobs.is_empty()).then_some(jobs)))
}

impl Handler for ops::RepoSearchRunJobs {
    fn handle(state: &Mutex<State>, request: &ApiRequest) -> ApiResult {
        request.require_scope("read:repository")?;
        let state = lock(state);
        let found = find_repo(&state, request)?;
        if !found.permission.admin {
            return Err(ApiResponse::error(
                403,
                "user should be the owner of the repo",
            ));
        }
        search_jobs(&state, request, |owner, repo| {
            owner.login == found.owner && repo.name == found.name
        })
    }
}

impl Handler for ops::UserSearchRunJobs {
    fn handle(state: &Mutex<State>, request: &ApiRequest) -> ApiResult {
        let caller = request.require_scope("read:user")?;
        let state = lock(state);
        search_jobs(&state, request, |owner, _| owner.is(&caller.login))
    }
}

impl Handler for ops::OrgSearchRunJobs {
    fn handle(state: &Mutex<State>, request: &ApiRequest) -> ApiResult {
        let caller = request.require_scope("read:organization")?;
        let state = lock(state);
        let org = state
            .user(request.param("org"))
            .filter(|owner| owner.kind == OwnerKind::Organization)
            .ok_or_else(ApiResponse::not_found)?;
        // The fake has no organization memberships, so only an administrator owns one.
        if !state.user(&caller.login).is_some_and(|user| user.is_admin) {
            return Err(ApiResponse::error(403, "Must be an organization owner"));
        }
        search_jobs(&state, request, |owner, _| owner.is(&org.login))
    }
}

/// Jobs of every repository, for site administrators.
fn search_all_jobs(state: &Mutex<State>, request: &ApiRequest) -> ApiResult {
    let caller = request.require_scope("read:admin")?;
    let state = lock(state);
    if !state.user(&caller.login).is_some_and(|user| user.is_admin) {
        return Err(ApiResponse::error(403, "user should be the site admin"));
    }
    search_jobs(&state, request, |_, _| true)
}

impl Handler for ops::AdminGetActionRunJobs {
    fn handle(state: &Mutex<State>, request: &ApiRequest) -> ApiResult {
        search_all_jobs(state, request)
    }
}

impl Handler for ops::AdminSearchRunJobs {
    fn handle(state: &Mutex<State>, request: &ApiRequest) -> ApiResult {
        search_all_jobs(state, request)
    }
}
