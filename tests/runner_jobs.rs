//! Contracts of the `runners/jobs` searches, which list the jobs a runner could take.

mod common;

use common::Api;
use ninot_forgejo::{ActionRun, Repository, Server};
use serde_json::{Value, json};

/// Seeds a run whose jobs are `(name, runs_on, status)` and returns its handle.
fn seed(repository: &Repository, jobs: &[(&str, &[&str], &str)]) -> ActionRun {
    let jobs = jobs
        .iter()
        .map(|(name, runs_on, status)| {
            serde_json::from_value(json!({"name": name, "runs_on": runs_on, "status": status}))
                .unwrap()
        })
        .collect();
    repository
        .create_action_run(serde_json::from_value(json!({})).unwrap(), jobs)
        .unwrap()
}

/// The names of the jobs in `body`, in order.
fn names(body: &Value) -> Vec<&str> {
    body.as_array()
        .unwrap()
        .iter()
        .map(|job| job["name"].as_str().unwrap())
        .collect()
}

#[test]
fn only_waiting_and_running_jobs_are_listed_newest_first() {
    let server = Server::start().unwrap();
    let repository = server
        .create_user("alice")
        .create_repository("app", true, "main", true)
        .unwrap();
    let run = seed(
        &repository,
        &[
            ("lint", &["linux"], "waiting"),
            ("build", &["linux"], "blocked"),
            ("test", &["linux"], "running"),
            ("done", &["linux"], "success"),
        ],
    );
    let reply = Api::admin(&server).get("/repos/alice/app/actions/runners/jobs");
    assert_eq!(reply.status, 200, "{}", reply.body);
    assert_eq!(names(&reply.body), ["test", "lint"]);
    let job = &reply.body[1];
    assert_eq!(job["run_id"], run.id());
    assert_eq!(job["status"], "waiting");
    assert_eq!(job["attempt"], 1);
    assert!(
        job["html_url"]
            .as_str()
            .unwrap()
            .ends_with("/alice/app/actions/runs/1/jobs/0/attempt/1"),
        "{job}"
    );
}

#[test]
fn labels_keep_the_jobs_a_runner_with_those_labels_could_take() {
    let server = Server::start().unwrap();
    let repository = server
        .create_user("alice")
        .create_repository("app", true, "main", true)
        .unwrap();
    seed(
        &repository,
        &[
            ("both", &["self-hosted", "linux"], "waiting"),
            ("one", &["linux"], "waiting"),
            ("none", &[], "waiting"),
        ],
    );
    let api = Api::admin(&server);
    let jobs = |query: &str| {
        api.get(&format!("/repos/alice/app/actions/runners/jobs{query}"))
            .body
    };
    assert_eq!(names(&jobs("")), ["none", "one", "both"]);
    assert_eq!(names(&jobs("?labels=self-hosted,linux")), ["one", "both"]);
    assert_eq!(names(&jobs("?labels=linux")), ["one"]);
    assert_eq!(names(&jobs("?labels=linux,other")), ["one"]);
    assert_eq!(names(&jobs("?labels=")), ["none"]);
    assert_eq!(jobs("?labels=other"), Value::Null);
}

#[test]
fn nothing_matching_is_null_not_an_empty_list() {
    let server = Server::start().unwrap();
    server
        .create_user("alice")
        .create_repository("app", true, "main", true)
        .unwrap();
    let reply = Api::admin(&server).get("/repos/alice/app/actions/runners/jobs");
    assert_eq!(reply.status, 200);
    assert_eq!(reply.body, Value::Null);
}

#[test]
fn a_scripted_frame_changes_what_is_listed() {
    let server = Server::start().unwrap();
    let repository = server
        .create_user("alice")
        .create_repository("app", true, "main", true)
        .unwrap();
    let run = seed(
        &repository,
        &[
            ("lint", &["linux"], "waiting"),
            ("test", &["linux"], "running"),
        ],
    );
    run.script_status_frames(vec![vec!["success".into(), "running".into()]])
        .unwrap();
    let api = Api::admin(&server);
    let list = || api.get("/repos/alice/app/actions/runners/jobs").body;
    assert_eq!(names(&list()), ["test", "lint"]);
    // Reading the run advances the frame; listing jobs does not.
    assert_eq!(names(&list()), ["test", "lint"]);
    api.get(&format!("/repos/alice/app/actions/runs/{}", run.id()));
    assert_eq!(names(&list()), ["test"]);
}

#[test]
fn an_unknown_repository_or_organization_is_not_found() {
    let server = Server::start().unwrap();
    let api = Api::admin(&server);
    assert_eq!(api.get("/repos/alice/app/actions/runners/jobs").status, 404);
    assert_eq!(api.get("/orgs/tools/actions/runners/jobs").status, 404);
}

#[test]
fn only_the_owner_may_search_a_repository() {
    let server = Server::start().unwrap();
    server
        .create_user("alice")
        .create_repository("open", false, "main", true)
        .unwrap();
    server
        .create_user("alice")
        .create_repository("closed", true, "main", true)
        .unwrap();
    let bob = server
        .create_user("bob")
        .create_token(&["read:repository"])
        .unwrap();
    let alice = server
        .create_user("alice")
        .create_token(&["read:repository"])
        .unwrap();
    let as_bob = Api::new(&server, Some(&bob));
    let reply = as_bob.get("/repos/alice/open/actions/runners/jobs");
    assert_eq!(reply.status, 403);
    assert_eq!(
        reply.body["message"],
        "user should be the owner of the repo"
    );
    assert_eq!(
        as_bob
            .get("/repos/alice/closed/actions/runners/jobs")
            .status,
        404
    );
    assert_eq!(
        Api::new(&server, None)
            .get("/repos/alice/open/actions/runners/jobs")
            .status,
        401
    );
    assert_eq!(
        Api::new(&server, Some(&alice))
            .get("/repos/alice/open/actions/runners/jobs")
            .status,
        200
    );
    let narrow = server
        .create_user("alice")
        .create_token(&["read:issue"])
        .unwrap();
    assert_eq!(
        Api::new(&server, Some(&narrow))
            .get("/repos/alice/open/actions/runners/jobs")
            .status,
        403
    );
}

#[test]
fn the_list_is_not_paged() {
    let server = Server::start().unwrap();
    let repository = server
        .create_user("alice")
        .create_repository("app", true, "main", true)
        .unwrap();
    seed(
        &repository,
        &[
            ("a", &["x"], "waiting"),
            ("b", &["x"], "waiting"),
            ("c", &["x"], "waiting"),
        ],
    );
    let reply = Api::admin(&server).get("/repos/alice/app/actions/runners/jobs?limit=1&page=2");
    assert_eq!(names(&reply.body), ["c", "b", "a"]);
    assert_eq!(reply.header("link"), None);
    assert_eq!(reply.header("x-total-count"), None);
}

#[test]
fn user_org_and_admin_searches_cover_their_own_scope() {
    let server = Server::start().unwrap();
    let alice = server.create_user("alice");
    let bob = server.create_user("bob");
    let org = server.create_organization("tools").unwrap();
    seed(
        &alice.create_repository("one", true, "main", true).unwrap(),
        &[("alice-job", &["x"], "waiting")],
    );
    seed(
        &bob.create_repository("two", false, "main", true).unwrap(),
        &[("bob-job", &["x"], "running")],
    );
    seed(
        &org.create_repository("three", true, "main", true).unwrap(),
        &[("org-job", &["x"], "waiting")],
    );
    let token = |user: &ninot_forgejo::User, scopes: &[&str]| user.create_token(scopes).unwrap();
    let alice_api_token = token(&alice, &["read:user", "read:admin"]);
    let as_alice = Api::new(&server, Some(&alice_api_token));
    assert_eq!(
        names(&as_alice.get("/user/actions/runners/jobs").body),
        ["alice-job"]
    );
    let reply = as_alice.get("/admin/actions/runners/jobs");
    assert_eq!(reply.status, 403);
    assert_eq!(reply.body["message"], "user should be the site admin");
    assert_eq!(as_alice.get("/admin/runners/jobs").status, 403);
    let admin = Api::admin(&server);
    assert_eq!(
        names(&admin.get("/admin/actions/runners/jobs").body),
        ["org-job", "bob-job", "alice-job"]
    );
    assert_eq!(
        names(&admin.get("/admin/runners/jobs?labels=x").body),
        ["org-job", "bob-job", "alice-job"]
    );
    assert_eq!(
        names(&admin.get("/orgs/tools/actions/runners/jobs").body),
        ["org-job"]
    );
    let alice_org = token(&alice, &["read:organization"]);
    let reply = Api::new(&server, Some(&alice_org)).get("/orgs/tools/actions/runners/jobs");
    assert_eq!(reply.status, 403);
    assert_eq!(reply.body["message"], "Must be an organization owner");
    assert_eq!(
        Api::new(&server, None)
            .get("/user/actions/runners/jobs")
            .status,
        401
    );
}
