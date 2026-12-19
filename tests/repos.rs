//! Users, tokens and repositories through the REST API.

mod common;

use common::{Api, UNSET_TIME, assert_date_times};
use ninot_forgejo::Server;
use serde_json::json;

#[test]
fn version_and_authenticated_user() {
    let server = Server::start().unwrap();
    let admin = Api::admin(&server);
    let version = admin.get("/version");
    assert_eq!(version.status, 200);
    assert!(
        version.body["version"]
            .as_str()
            .unwrap()
            .starts_with("16.0.3")
    );
    let me = admin.get("/user");
    assert_eq!(me.status, 200);
    assert_eq!(me.body["login"], "admin");
    assert_eq!(me.body["is_admin"], true);
}

#[test]
fn requests_without_a_valid_token_are_unauthorized() {
    let server = Server::start().unwrap();
    assert_eq!(Api::new(&server, None).get("/user").status, 401);
    assert_eq!(Api::new(&server, Some("nope")).get("/user").status, 401);
}

#[test]
fn added_users_authenticate_with_their_tokens() {
    let server = Server::start().unwrap();
    server.create_user("alice");
    let token = server
        .user("alice")
        .unwrap()
        .create_token(&["write:repository", "write:user"])
        .unwrap();
    let me = Api::new(&server, Some(&token)).get("/user");
    assert_eq!(me.body["login"], "alice");
    assert_eq!(me.body["is_admin"], false);
}

#[test]
fn create_get_list_and_delete_a_repository() {
    let server = Server::start().unwrap();
    let admin = Api::admin(&server);
    let created = admin.post(
        "/user/repos",
        json!({ "name": "tool", "private": true, "description": "A tool" }),
    );
    assert_eq!(created.status, 201);
    assert_eq!(created.body["full_name"], "admin/tool");
    assert_eq!(created.body["owner"]["login"], "admin");
    assert_eq!(created.body["private"], true);
    assert_eq!(created.body["empty"], true);
    assert_eq!(created.body["default_branch"], "main");
    assert_eq!(
        created.body["clone_url"],
        format!("{}/admin/tool.git", server.url())
    );

    assert_eq!(
        admin.post("/user/repos", json!({ "name": "tool" })).status,
        409
    );
    assert_eq!(admin.get("/repos/admin/tool").body["description"], "A tool");
    let mine = admin.get("/user/repos");
    assert_eq!(mine.body.as_array().unwrap().len(), 1);

    assert_eq!(admin.delete("/repos/admin/tool").status, 204);
    assert_eq!(admin.get("/repos/admin/tool").status, 404);
}

#[test]
fn owner_lists_page_only_visible_repositories() {
    let server = Server::start().unwrap();
    let alice = server.create_user("Alice");
    let org = server.create_organization("Tools").unwrap();
    for (name, private) in [("alpha", false), ("hidden", true), ("omega", false)] {
        alice
            .create_repository(name, private, "main", false)
            .unwrap();
        org.create_repository(name, private, "main", false).unwrap();
    }
    let token = server
        .create_user("bob")
        .create_token(&["read:repository"])
        .unwrap();
    let reader = Api::new(&server, Some(&token));
    for (path, owner) in [
        ("/users/alice/repos", "Alice"),
        ("/orgs/tools/repos", "Tools"),
    ] {
        let first = reader.get(&format!("{path}?limit=1"));
        assert_eq!(first.status, 200);
        assert_eq!(first.header("x-total-count"), Some("2"));
        assert_eq!(first.body.as_array().unwrap().len(), 1);
        assert_eq!(first.body[0]["full_name"], format!("{owner}/alpha"));
        assert_eq!(first.body[0]["permissions"]["push"], false);
        let link = first.header("link").unwrap();
        assert!(
            link.contains(&format!("{path}?limit=1&page=2>; rel=\"next\"")),
            "{link}"
        );

        let last = reader.get(&format!("{path}?limit=1&page=2"));
        assert_eq!(last.body[0]["full_name"], format!("{owner}/omega"));
        let link = last.header("link").unwrap();
        assert!(link.contains("page=1>; rel=\"prev\""), "{link}");
        assert!(!link.contains("rel=\"next\""), "{link}");

        let all = Api::admin(&server).get(path);
        assert_eq!(all.header("x-total-count"), Some("3"));
        assert_eq!(all.body[1]["private"], true);
    }
}

#[test]
fn owner_lists_distinguish_empty_missing_and_wrong_kind() {
    let server = Server::start().unwrap();
    let admin = Api::admin(&server);
    server.create_organization("team").unwrap();
    assert_eq!(admin.get("/orgs/team/repos").body, json!([]));
    assert_eq!(admin.get("/orgs/unknown/repos").status, 404);
    assert_eq!(admin.get("/users/unknown/repos").status, 404);
    assert_eq!(admin.get("/users/team/repos").status, 404);
    assert_eq!(admin.get("/orgs/admin/repos").status, 404);
    assert!(server.create_organization("Admin").is_err());
    assert!(
        server
            .create_user("Team")
            .create_token(&["read:repository"])
            .is_err()
    );
}

#[test]
fn renamed_repository_api_paths_redirect_and_preserve_the_query() {
    let server = Server::start().unwrap();
    let admin = Api::admin(&server);
    admin.post("/user/repos", json!({ "name": "old" }));
    assert_eq!(
        admin
            .patch("/repos/admin/old", json!({ "name": "new" }))
            .status,
        200
    );

    let reply = admin.get("/repos/admin/old/issues?state=closed&labels=bug%2Cdocs");
    assert_eq!(reply.status, 301);
    assert_eq!(
        reply.header("location"),
        Some("/api/v1/repos/admin/new/issues?state=closed&labels=bug%2Cdocs")
    );
    assert!(reply.body.is_null());
}

#[test]
fn private_repositories_are_hidden_from_other_users() {
    let server = Server::start().unwrap();
    let admin = Api::admin(&server);
    admin.post("/user/repos", json!({ "name": "secret", "private": true }));
    server.create_user("alice");
    let token = server
        .user("alice")
        .unwrap()
        .create_token(&["read:repository"])
        .unwrap();
    assert_eq!(
        Api::new(&server, Some(&token))
            .get("/repos/admin/secret")
            .status,
        404
    );
}

#[test]
fn auto_init_creates_a_readme_commit_on_the_default_branch() {
    let server = Server::start().unwrap();
    let admin = Api::admin(&server);
    let created = admin.post("/user/repos", json!({ "name": "tool", "auto_init": true }));
    assert_eq!(created.body["empty"], false);
    let branches = admin.get("/repos/admin/tool/branches");
    assert_eq!(branches.status, 200);
    assert_eq!(branches.body[0]["name"], "main");
    let readme = admin.get("/repos/admin/tool/contents/README.md");
    assert_eq!(readme.status, 200);
    assert_eq!(readme.body["type"], "file");
    assert_eq!(readme.body["encoding"], "base64");
}

#[test]
fn an_empty_default_branch_is_no_branch_at_all() {
    let server = Server::start().unwrap();
    let admin = Api::admin(&server);
    // The spec declares `default_branch` as a plain string and an empty one means "unset" in
    // Forgejo, which then uses its default. `tea` sends one with every repository it creates.
    let created = admin.post(
        "/user/repos",
        json!({
            "name": "tool", "description": "", "private": false, "auto_init": false,
            "template": false, "default_branch": "", "trust_model": "",
        }),
    );
    assert_eq!(created.status, 201, "{}", created.body);
    assert_eq!(created.body["default_branch"], "main");
    assert_eq!(created.body["full_name"], "admin/tool");
    assert_eq!(
        admin.get("/repos/admin/tool").body["default_branch"],
        "main"
    );
    assert_eq!(
        admin.get("/repos/admin/tool/branches").body,
        json!([]),
        "an empty default branch is not created as a branch"
    );

    // A branch that is named is still taken as it is named, and one that is left out is main.
    let other = admin.post(
        "/user/repos",
        json!({ "name": "gear", "default_branch": "trunk" }),
    );
    assert_eq!(other.status, 201, "{}", other.body);
    assert_eq!(other.body["default_branch"], "trunk");
    let plain = admin.post("/user/repos", json!({ "name": "gadget" }));
    assert_eq!(plain.status, 201, "{}", plain.body);
    assert_eq!(plain.body["default_branch"], "main");
}

#[test]
fn the_date_times_of_a_repository_and_of_a_user_are_the_ones_forgejo_sends() {
    let server = Server::start().unwrap();
    let admin = Api::admin(&server);
    admin.post("/user/repos", json!({ "name": "tool" }));
    let repository = admin.get("/repos/admin/tool");
    assert_date_times("Repository", &repository.body);
    assert_date_times("User", &repository.body["owner"]);
    assert_date_times("User", &admin.get("/user").body);
    // A repository that is no mirror has never been mirrored, and Forgejo says so with the zero
    // time of a date-time. The empty string the fake sent is what made `tea` 0.9.2 answer
    // `cannot parse "\"" as "2006"` and refuse to list the repository at all.
    assert_eq!(repository.body["mirror_updated"], UNSET_TIME);
    // `mirror_interval` is a plain string in the spec, and empty is what it is without a mirror.
    assert_eq!(repository.body["mirror_interval"], "");
}

#[test]
fn unimplemented_operations_answer_501_with_their_operation_id() {
    let server = Server::start().unwrap();
    let reply = Api::admin(&server).get("/repos/admin/tool/milestones");
    assert_eq!(reply.status, 501);
    assert!(reply.body.to_string().contains("issueGetMilestonesList"));
}

#[test]
fn unknown_paths_are_not_found() {
    let server = Server::start().unwrap();
    assert_eq!(Api::admin(&server).get("/no/such/thing").status, 404);
}

#[test]
fn a_new_repository_has_no_topics() {
    let server = Server::start().unwrap();
    let admin = Api::admin(&server);
    admin.post("/user/repos", json!({ "name": "tool" }));
    let topics = admin.get("/repos/admin/tool/topics");
    assert_eq!(topics.status, 200);
    assert_eq!(topics.body, json!({ "topics": [] }));
    assert_eq!(admin.get("/repos/admin/none/topics").status, 404);
}

#[test]
fn a_zero_limit_means_the_default_page_size() {
    let server = Server::start().unwrap();
    let admin = Api::admin(&server);
    admin.post("/user/repos", json!({ "name": "one" }));
    admin.post("/user/repos", json!({ "name": "two" }));
    let listed = admin.get("/user/repos?limit=0");
    assert_eq!(listed.body.as_array().unwrap().len(), 2);
}

#[test]
fn migration_forks_and_push_mirrors_persist() {
    let server = Server::start().unwrap();
    let api = Api::admin(&server);
    let migrated = api.post(
        "/repos/migrate",
        json!({
            "clone_addr": "https://example.org/upstream.git", "repo_owner": "admin",
            "repo_name": "project-upstream", "service": "git", "mirror": true,
            "mirror_interval": "24h0m0s", "private": true
        }),
    );
    assert_eq!(migrated.status, 201);
    assert_eq!(migrated.body["mirror"], true);
    assert_eq!(
        api.get("/repos/admin/project-upstream").body["mirror_interval"],
        "24h0m0s"
    );
    assert_eq!(
        api.patch(
            "/repos/admin/project-upstream",
            json!({"mirror_interval": "12h0m0s"})
        )
        .body["mirror_interval"],
        "12h0m0s"
    );
    assert_eq!(
        api.post(
            "/repos/admin/project-upstream/forks",
            json!({"name": "project"})
        )
        .status,
        202
    );
    assert_eq!(api.get("/repos/admin/project").body["fork"], true);
    assert_eq!(
        api.get("/repos/admin/project-upstream/forks").body[0]["full_name"],
        "admin/project"
    );
    let mirror = api.post("/repos/admin/project/push_mirrors", json!({
        "remote_address": "https://example.org/project.git", "remote_username": "user",
        "remote_password": "test-password", "branch_filter": "main", "interval": "24h0m0s", "sync_on_commit": true
    }));
    assert_eq!(mirror.status, 200);
    assert_date_times("PushMirror", &mirror.body);
    assert!(mirror.body.get("remote_password").is_none());
    let name = mirror.body["remote_name"].as_str().unwrap();
    assert_eq!(
        api.get("/repos/admin/project/push_mirrors").body[0]["remote_address"],
        "https://example.org/project.git"
    );
    assert_eq!(
        api.post("/repos/admin/project/push_mirrors-sync", json!({}))
            .status,
        200
    );
    assert_eq!(
        api.delete(&format!("/repos/admin/project/push_mirrors/{name}"))
            .status,
        204
    );
    assert_eq!(
        api.get("/repos/admin/project/push_mirrors")
            .body
            .as_array()
            .unwrap()
            .len(),
        0
    );
    assert_eq!(
        api.delete(&format!("/repos/admin/project/push_mirrors/{name}"))
            .status,
        404
    );
}
