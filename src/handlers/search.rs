//! Cross-repository issue and pull-request search over visible repository state.

use std::sync::Mutex;

use super::Handler;
use crate::api::{ApiRequest, ApiResponse, ApiResult, paginate, paginate_into};
use crate::operation::ops;
use crate::render;
use crate::state::{State, lock};
use crate::types;

impl Handler for ops::IssueSearchIssues {
    fn handle(state: &Mutex<State>, request: &ApiRequest) -> ApiResult {
        let caller = request.require_scope("read:issue")?;
        let wanted = request.query("state").unwrap_or("open");
        let kind = request.query("type");
        if !matches!(kind, None | Some("pulls" | "issues")) {
            return Err(ApiResponse::error(422, "type must be pulls or issues"));
        }
        let state = lock(state);
        let mut results = Vec::new();
        for owner in state.users() {
            for repo in owner.repos.values() {
                if state
                    .permission(Some(caller), &owner.login, &repo.name)
                    .is_none()
                {
                    continue;
                }
                for issue in repo.tracker.issues() {
                    let pull = repo.tracker.pull(issue.index);
                    if (kind == Some("pulls") && pull.is_none())
                        || (kind == Some("issues") && pull.is_some())
                    {
                        continue;
                    }
                    if wanted != "all" && issue.state.as_str() != wanted {
                        continue;
                    }
                    if request.query("created") == Some("true")
                        && !issue.poster.eq_ignore_ascii_case(&caller.login)
                    {
                        continue;
                    }
                    if request.query("review_requested") == Some("true")
                        && !pull.is_some_and(|pull| {
                            pull.reviewers
                                .iter()
                                .any(|reviewer| reviewer.eq_ignore_ascii_case(&caller.login))
                        })
                    {
                        continue;
                    }
                    if request.query("q").is_some_and(|query| {
                        !format!("{} {}", issue.title, issue.body)
                            .to_lowercase()
                            .contains(&query.to_lowercase())
                    }) {
                        continue;
                    }
                    results.push(render::issue(&state, request, owner, repo, issue));
                }
            }
        }
        Ok(paginate(request, results))
    }
}

/// Forgejo's boolean query values, as Go's `ParseBool` reads them; anything else is false.
fn flag(value: &str) -> bool {
    matches!(value, "1" | "t" | "T" | "TRUE" | "true" | "True")
}

/// Sort keys Forgejo accepts, with the ordering each gives ascending.
const SORT_MODES: [&str; 9] = [
    "alpha", "created", "updated", "size", "git_size", "lfs_size", "id", "stars", "forks",
];

impl Handler for ops::RepoSearch {
    fn handle(state: &Mutex<State>, request: &ApiRequest) -> ApiResult {
        request.optional_scope("read:repository")?;
        let mode = request.query("mode").unwrap_or_default();
        if !matches!(mode, "" | "source" | "fork" | "mirror" | "collaborative") {
            return Err(ApiResponse::error(
                422,
                &format!("Invalid search mode: \"{mode}\""),
            ));
        }
        let sort = request.query("sort").unwrap_or_default();
        let order = match request.query("order").unwrap_or_default() {
            "" => "asc",
            order => order,
        };
        if !sort.is_empty() {
            if !matches!(order, "asc" | "desc") {
                return Err(ApiResponse::error(
                    422,
                    &format!("Invalid sort order: \"{order}\""),
                ));
            }
            if !SORT_MODES.contains(&sort) {
                return Err(ApiResponse::error(
                    422,
                    &format!("Invalid sort mode: \"{sort}\""),
                ));
            }
        }
        let state = lock(state);
        let actor = request
            .caller
            .as_ref()
            .and_then(|caller| state.user(&caller.login));
        let private = actor.is_some()
            && request
                .query("private")
                .is_none_or(|v| v.is_empty() || flag(v));
        let flag_of = |name: &str| {
            request
                .query(name)
                .filter(|value| !value.is_empty())
                .map(flag)
        };
        let keyword = request.query("q").unwrap_or_default().trim().to_lowercase();
        let keywords: Vec<&str> = keyword.split(',').collect();
        let owner_and_name = (keyword.matches('/').count() == 1)
            .then(|| keyword.split_once('/'))
            .flatten();
        let include_description = flag_of("includeDesc") == Some(true);
        let owner_id = request
            .query("uid")
            .and_then(|uid| uid.parse::<u64>().ok())
            .unwrap_or(0);
        let priority_owner = request
            .query("priority_owner_id")
            .and_then(|id| id.parse::<u64>().ok())
            .unwrap_or(0);
        let positive_id = |name: &str| {
            request
                .query(name)
                .and_then(|id| id.parse::<i64>().ok())
                .is_some_and(|id| id > 0)
        };
        let forks_of = |id: u64| {
            state
                .users()
                .flat_map(|user| user.repos.values())
                .filter(|repo| repo.fork_parent == Some(id))
                .count()
        };
        let mut found = Vec::new();
        for owner in state.users() {
            for repo in owner.repos.values() {
                let permission =
                    state.permission(request.caller.as_ref(), &owner.login, &repo.name);
                let listed = if private {
                    // An administrator sees everything, anyone else what they can read.
                    permission.is_some()
                } else {
                    !repo.private
                };
                if !listed || permission.is_none() {
                    continue;
                }
                if flag_of("is_private").is_some_and(|wanted| repo.private != wanted)
                    // The fake has no templates and no archived repositories.
                    || flag_of("template") == Some(true)
                    || flag_of("archived") == Some(true)
                    || (owner_id != 0 && owner.id != owner_id)
                    || (owner_id != 0 && mode == "collaborative")
                    || positive_id("team_id")
                    || positive_id("starredBy")
                {
                    continue;
                }
                let fork = repo.fork_parent.is_some();
                if match mode {
                    "source" => fork || repo.mirror,
                    "fork" => !fork,
                    "mirror" => !repo.mirror,
                    "collaborative" => repo.mirror,
                    _ => false,
                } {
                    continue;
                }
                if !keyword.is_empty() {
                    let name = repo.name.to_lowercase();
                    let described = |word: &str| {
                        include_description
                            && repo
                                .description
                                .as_deref()
                                .is_some_and(|text| text.to_lowercase().contains(word))
                    };
                    let by_name = !request.query("topic").is_some_and(flag)
                        && (keywords
                            .iter()
                            .any(|word| name.contains(word) || described(word))
                            || owner_and_name.is_some_and(|(wanted_owner, wanted_name)| {
                                owner.login.to_lowercase().contains(wanted_owner)
                                    && name.contains(wanted_name)
                            }));
                    if !by_name {
                        continue;
                    }
                }
                found.push((
                    owner,
                    repo,
                    permission.expect("a listed repository is visible"),
                ));
            }
        }
        let by_key = |(owner, repo, _): &(&crate::state::User, &crate::state::Repo, _)| match sort {
            "created" => (0, repo.created_at.as_nanosecond(), String::new()),
            "updated" => (0, repo.updated_at.as_nanosecond(), String::new()),
            "id" => (0, i128::from(repo.id), String::new()),
            "forks" => (0, forks_of(repo.id) as i128, String::new()),
            // Sizes and stars are not modelled, so these tie and fall back to the id.
            "alpha" => (0, 0, format!("{}\0{}", owner.login, repo.name)),
            _ => (0, 0, String::new()),
        };
        found.sort_by(|one, other| {
            let ordering = by_key(one)
                .cmp(&by_key(other))
                .then_with(|| one.1.id.cmp(&other.1.id));
            if sort.is_empty() {
                one.1
                    .name
                    .cmp(&other.1.name)
                    .then_with(|| one.1.id.cmp(&other.1.id))
            } else if order == "desc" {
                ordering.reverse()
            } else {
                ordering
            }
        });
        // `priority_owner_id` and an `owner/name` keyword move their owner's repositories up.
        let rank = |owner: &crate::state::User| {
            if priority_owner != 0 {
                if owner.id == priority_owner {
                    0
                } else {
                    owner.id
                }
            } else if let Some((wanted_owner, _)) = owner_and_name {
                u64::from(!owner.login.eq_ignore_ascii_case(wanted_owner))
            } else {
                0
            }
        };
        found.sort_by_key(|(owner, _, _)| rank(owner));
        let results: Vec<types::Repository> = found
            .into_iter()
            .map(|(owner, repo, permission)| {
                render::repo(request, owner, repo, permission, repo.is_empty())
            })
            .collect();
        Ok(paginate_into(request, results, |data| {
            types::SearchResults { data, ok: true }
        }))
    }
}
