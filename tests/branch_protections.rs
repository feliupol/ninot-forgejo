//! Contracts of the branch protection listing.

mod common;

use common::{Api, assert_date_times};
use ninot_forgejo::{Repository, Server};
use serde_json::{Value, json};

/// Seeds a rule from `fields`, which name at least its `rule_name`.
fn protect(repository: &Repository, fields: Value) {
    repository
        .create_branch_protection(serde_json::from_value(fields).unwrap())
        .unwrap();
}

/// A private repository `alice/app`, and a token of alice that reads repositories.
fn setup(server: &Server) -> (Repository, String) {
    let alice = server.create_user("alice");
    let repository = alice.create_repository("app", true, "main", true).unwrap();
    (
        repository,
        alice.create_token(&["read:repository"]).unwrap(),
    )
}

#[test]
fn a_repository_without_protections_lists_an_empty_array() {
    let server = Server::start().unwrap();
    setup(&server);
    let reply = Api::admin(&server).get("/repos/alice/app/branch_protections");
    assert_eq!(reply.status, 200, "{}", reply.body);
    assert_eq!(reply.body, json!([]));
}

#[test]
fn a_rule_lists_every_field_forgejo_sends() {
    let server = Server::start().unwrap();
    let (repository, token) = setup(&server);
    protect(
        &repository,
        json!({
            "rule_name": "main",
            "enable_push": true,
            "enable_push_whitelist": true,
            "push_whitelist_usernames": ["alice"],
            "required_approvals": 2,
            "enable_status_check": true,
            "status_check_contexts": ["check"],
        }),
    );
    let reply = Api::new(&server, Some(&token)).get("/repos/alice/app/branch_protections");
    assert_eq!(reply.status, 200, "{}", reply.body);
    let [rule] = reply.body.as_array().unwrap().as_slice() else {
        panic!("one rule expected: {}", reply.body);
    };
    assert_date_times("BranchProtection", rule);
    assert_eq!(rule["branch_name"], "main");
    assert_eq!(rule["rule_name"], "main");
    assert_eq!(rule["enable_push"], true);
    assert_eq!(rule["push_whitelist_usernames"], json!(["alice"]));
    assert_eq!(rule["required_approvals"], 2);
    assert_eq!(rule["status_check_contexts"], json!(["check"]));
    assert_eq!(rule["merge_whitelist_teams"], json!([]));
    assert_eq!(rule["apply_to_admins"], false);
    assert_eq!(rule["protected_file_patterns"], "");
    let spec: Value =
        serde_json::from_slice(&std::fs::read("spec/forgejo.v1.json").unwrap()).unwrap();
    for field in spec["definitions"]["BranchProtection"]["properties"]
        .as_object()
        .unwrap()
        .keys()
    {
        assert!(rule.get(field).is_some(), "{field} is missing from {rule}");
    }
}

#[test]
fn a_glob_rule_has_no_branch_name_and_plain_names_come_first() {
    let server = Server::start().unwrap();
    let (repository, _) = setup(&server);
    protect(&repository, json!({"rule_name": "release/*"}));
    protect(&repository, json!({"rule_name": "main"}));
    protect(&repository, json!({"rule_name": "dev"}));
    let reply = Api::admin(&server).get("/repos/alice/app/branch_protections");
    let rules = reply.body.as_array().unwrap();
    let names: Vec<_> = rules
        .iter()
        .map(|rule| rule["rule_name"].as_str().unwrap())
        .collect();
    assert_eq!(names, ["main", "dev", "release/*"]);
    assert_eq!(rules[2]["branch_name"], "");
}

#[test]
fn a_rule_needs_a_name_and_names_are_unique() {
    let server = Server::start().unwrap();
    let (repository, _) = setup(&server);
    protect(&repository, json!({"rule_name": "main"}));
    for fields in [json!({"rule_name": "main"}), json!({})] {
        assert!(
            repository
                .create_branch_protection(serde_json::from_value(fields).unwrap())
                .is_err()
        );
    }
    assert!(
        serde_json::from_value::<ninot_forgejo::server::BranchProtectionSeed>(
            json!({"rule_name": "x", "unknown": 1})
        )
        .is_err()
    );
}

#[test]
fn an_unknown_repository_is_not_found() {
    let server = Server::start().unwrap();
    assert_eq!(
        Api::admin(&server)
            .get("/repos/alice/missing/branch_protections")
            .status,
        404
    );
}

#[test]
fn only_a_repository_administrator_with_a_token_may_read_the_rules() {
    let server = Server::start().unwrap();
    let (_, alice) = setup(&server);
    server
        .create_user("alice")
        .create_repository("open", false, "main", true)
        .unwrap();
    let bob = server
        .create_user("bob")
        .create_token(&["read:repository"])
        .unwrap();
    let as_bob = Api::new(&server, Some(&bob));
    let reply = as_bob.get("/repos/alice/open/branch_protections");
    assert_eq!(reply.status, 403);
    assert_eq!(
        reply.body["message"],
        "user should be an owner or a collaborator with admin write of a repository"
    );
    assert_eq!(
        as_bob.get("/repos/alice/app/branch_protections").status,
        404
    );
    assert_eq!(
        Api::new(&server, None)
            .get("/repos/alice/open/branch_protections")
            .status,
        401
    );
    assert_eq!(
        Api::new(&server, None)
            .get("/repos/alice/app/branch_protections")
            .status,
        404
    );
    assert_eq!(
        Api::new(&server, Some(&alice))
            .get("/repos/alice/open/branch_protections")
            .status,
        200
    );
    let narrow = server
        .create_user("alice")
        .create_token(&["read:issue"])
        .unwrap();
    assert_eq!(
        Api::new(&server, Some(&narrow))
            .get("/repos/alice/app/branch_protections")
            .status,
        403
    );
}

#[test]
fn the_list_is_not_paged() {
    let server = Server::start().unwrap();
    let (repository, _) = setup(&server);
    for name in ["a", "b", "c"] {
        protect(&repository, json!({"rule_name": name}));
    }
    let reply = Api::admin(&server).get("/repos/alice/app/branch_protections?limit=1&page=2");
    assert_eq!(reply.body.as_array().unwrap().len(), 3);
    assert_eq!(reply.header("link"), None);
}
