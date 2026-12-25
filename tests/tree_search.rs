//! Contracts of the recursive git tree, the root contents listing and repository search.

mod common;

use std::path::Path;

use common::Api;
use ninot_forgejo::{Repository, Server};
use serde_json::Value;

/// A private repository `alice/app` on `main` holding files in nested directories.
fn nested(server: &Server) -> (Repository, String) {
    let repository = server
        .create_user("alice")
        .create_repository("app", true, "main", false)
        .unwrap();
    let mut sha = String::new();
    for (path, content) in [
        ("README.md", "# app\n"),
        ("Cargo.lock", "lock\n"),
        ("crates/core/Cargo.lock", "inner lock\n"),
        ("crates/core/src/lib.rs", "pub fn f() {}\n"),
        ("docs/guide.md", "guide\n"),
    ] {
        sha = repository
            .commit_file("main", Path::new(path), content.as_bytes(), "Add file")
            .unwrap();
    }
    (repository, sha)
}

/// The `path` of every entry of a tree response.
fn paths(body: &Value) -> Vec<&str> {
    body["tree"]
        .as_array()
        .map_or(&[][..], Vec::as_slice)
        .iter()
        .map(|entry| entry["path"].as_str().unwrap())
        .collect()
}

#[test]
fn one_recursive_request_lists_every_nested_file() {
    let server = Server::start().unwrap();
    let (_, sha) = nested(&server);
    let api = Api::admin(&server);
    let reply = api.get("/repos/alice/app/git/trees/main?recursive=true");
    assert_eq!(reply.status, 200, "{}", reply.body);
    assert_eq!(
        paths(&reply.body),
        [
            "Cargo.lock",
            "README.md",
            "crates",
            "crates/core",
            "crates/core/Cargo.lock",
            "crates/core/src",
            "crates/core/src/lib.rs",
            "docs",
            "docs/guide.md",
        ]
    );
    assert_eq!(reply.body["sha"], sha);
    assert_eq!(reply.body["total_count"], 9);
    assert_eq!(reply.body["page"], 1);
    assert_eq!(reply.body["truncated"], false);
    assert_eq!(reply.header("x-total-count"), Some("9"));
    let lock = &reply.body["tree"][4];
    assert_eq!(lock["type"], "blob");
    assert_eq!(lock["mode"], "100644");
    assert_eq!(lock["size"], 11);
    assert!(
        lock["url"]
            .as_str()
            .unwrap()
            .contains("/repos/alice/app/git/blobs/")
    );
    let directory = &reply.body["tree"][2];
    assert_eq!(directory["type"], "tree");
    assert_eq!(directory["mode"], "040000");
    assert_eq!(directory["size"], 0);
    assert!(directory["url"].as_str().unwrap().contains("/git/trees/"));
}

#[test]
fn without_recursive_only_the_top_level_is_listed() {
    let server = Server::start().unwrap();
    let (_, sha) = nested(&server);
    let api = Api::admin(&server);
    let by_commit = api.get(&format!("/repos/alice/app/git/trees/{sha}"));
    assert_eq!(
        paths(&by_commit.body),
        ["Cargo.lock", "README.md", "crates", "docs"]
    );
    let tree = by_commit.body["tree"][2]["sha"]
        .as_str()
        .unwrap()
        .to_owned();
    let by_tree = api.get(&format!("/repos/alice/app/git/trees/{tree}"));
    assert_eq!(paths(&by_tree.body), ["core"]);
    assert_eq!(by_tree.body["sha"], tree);
}

#[test]
fn a_tree_is_paged_and_truncated_whenever_it_has_more_entries_than_a_page() {
    let server = Server::start().unwrap();
    nested(&server);
    let api = Api::admin(&server);
    let root = "/repos/alice/app/git/trees/main?recursive=true";
    let first = api.get(&format!("{root}&per_page=4"));
    assert_eq!(paths(&first.body).len(), 4);
    assert_eq!(first.body["truncated"], true);
    assert_eq!(first.body["total_count"], 9);
    let last = api.get(&format!("{root}&per_page=4&page=3"));
    assert_eq!(paths(&last.body), ["docs/guide.md"]);
    // Forgejo flags every page of a larger tree, the last one included.
    assert_eq!(last.body["truncated"], true);
    let beyond = api.get(&format!("{root}&per_page=4&page=4"));
    assert_eq!(beyond.status, 200);
    assert_eq!(beyond.body["tree"], Value::Null);
    assert_eq!(beyond.body["truncated"], false);
    assert_eq!(beyond.body["page"], 4);
    let whole = api.get(&format!("{root}&per_page=9"));
    assert_eq!(whole.body["truncated"], false);
}

#[test]
fn an_unknown_tree_is_a_bad_request_and_a_hidden_repository_is_not_found() {
    let server = Server::start().unwrap();
    nested(&server);
    let api = Api::admin(&server);
    let reply = api.get("/repos/alice/app/git/trees/nothing");
    assert_eq!(reply.status, 400);
    assert_eq!(reply.body["message"], "sha not found [nothing]");
    assert_eq!(
        api.get(&format!("/repos/alice/app/git/trees/{}", "0".repeat(40)))
            .status,
        400
    );
    assert_eq!(api.get("/repos/alice/missing/git/trees/main").status, 404);
    let bob = server
        .create_user("bob")
        .create_token(&["read:repository"])
        .unwrap();
    assert_eq!(
        Api::new(&server, Some(&bob))
            .get("/repos/alice/app/git/trees/main")
            .status,
        404
    );
    assert_eq!(
        Api::new(&server, None)
            .get("/repos/alice/app/git/trees/main")
            .status,
        404
    );
}

#[test]
fn a_public_tree_is_readable_without_a_token_but_not_with_the_wrong_scope() {
    let server = Server::start().unwrap();
    let repository = server
        .create_user("alice")
        .create_repository("open", false, "main", false)
        .unwrap();
    repository
        .commit_file("main", Path::new("a.txt"), b"a", "Add a")
        .unwrap();
    let anonymous = Api::new(&server, None).get("/repos/alice/open/git/trees/main");
    assert_eq!(anonymous.status, 200);
    let narrow = server
        .create_user("bob")
        .create_token(&["read:issue"])
        .unwrap();
    let reply = Api::new(&server, Some(&narrow)).get("/repos/alice/open/git/trees/main");
    assert_eq!(reply.status, 403);
}

#[test]
fn the_root_listing_names_the_entries_of_the_default_branch_or_a_ref() {
    let server = Server::start().unwrap();
    let (repository, _) = nested(&server);
    repository
        .commit_file("topic", Path::new("extra.txt"), b"x", "Add extra")
        .unwrap();
    let api = Api::admin(&server);
    let root = api.get("/repos/alice/app/contents");
    assert_eq!(root.status, 200, "{}", root.body);
    let names: Vec<_> = root
        .body
        .as_array()
        .unwrap()
        .iter()
        .map(|entry| entry["name"].as_str().unwrap())
        .collect();
    assert_eq!(names, ["Cargo.lock", "README.md", "crates", "docs"]);
    assert_eq!(root.body[2]["type"], "dir");
    let topic = api.get("/repos/alice/app/contents?ref=topic");
    assert_eq!(topic.body.as_array().unwrap().len(), 5);
    assert_eq!(api.get("/repos/alice/app/contents?ref=nothing").status, 404);
    assert_eq!(api.get("/repos/alice/missing/contents").status, 404);
}

#[test]
fn an_empty_repository_has_an_empty_root_listing() {
    let server = Server::start().unwrap();
    server
        .create_user("alice")
        .create_repository("blank", false, "main", false)
        .unwrap();
    let reply = Api::admin(&server).get("/repos/alice/blank/contents");
    assert_eq!(reply.status, 200);
    assert_eq!(reply.body, serde_json::json!([]));
}

#[test]
fn the_root_listing_follows_repository_visibility() {
    let server = Server::start().unwrap();
    nested(&server);
    let bob = server
        .create_user("bob")
        .create_token(&["read:repository"])
        .unwrap();
    assert_eq!(
        Api::new(&server, Some(&bob))
            .get("/repos/alice/app/contents")
            .status,
        404
    );
    assert_eq!(
        Api::new(&server, None)
            .get("/repos/alice/app/contents")
            .status,
        404
    );
    let reply = Api::admin(&server).get("/repos/alice/app/contents?limit=1&page=2");
    assert_eq!(
        reply.body.as_array().unwrap().len(),
        4,
        "the listing is not paged"
    );
}

/// Names of the repositories in a search reply, in order.
fn found(reply: &common::Reply) -> Vec<String> {
    assert_eq!(reply.status, 200, "{}", reply.body);
    assert_eq!(reply.body["ok"], true);
    reply.body["data"]
        .as_array()
        .unwrap()
        .iter()
        .map(|repo| repo["full_name"].as_str().unwrap().to_owned())
        .collect()
}

/// Alice owns `tool` (public), `Gear` (public, described) and `vault` (private); bob owns `tool2`.
fn world(server: &Server) {
    let alice = server.create_user("alice");
    alice
        .create_repository("tool", false, "main", false)
        .unwrap();
    let gear = alice
        .create_repository("Gear", false, "main", false)
        .unwrap();
    gear.set_description("Cogs for the tool shed").unwrap();
    alice
        .create_repository("vault", true, "main", false)
        .unwrap();
    server
        .create_user("bob")
        .create_repository("tool2", false, "main", false)
        .unwrap();
}

#[test]
fn search_matches_names_and_optionally_descriptions() {
    let server = Server::start().unwrap();
    world(&server);
    let api = Api::admin(&server);
    assert_eq!(
        found(&api.get("/repos/search?q=tool")),
        ["alice/tool", "bob/tool2"]
    );
    assert_eq!(
        found(&api.get("/repos/search?q=TOOL&includeDesc=true")),
        ["alice/Gear", "alice/tool", "bob/tool2"]
    );
    assert_eq!(
        found(&api.get("/repos/search?q=gear,tool2")),
        ["alice/Gear", "bob/tool2"]
    );
    assert_eq!(found(&api.get("/repos/search?q=bob/tool")), ["bob/tool2"]);
    assert!(found(&api.get("/repos/search?q=nothing")).is_empty());
}

#[test]
fn search_shows_each_caller_what_they_may_see() {
    let server = Server::start().unwrap();
    world(&server);
    let alice = server
        .create_user("alice")
        .create_token(&["read:repository"])
        .unwrap();
    let bob = server
        .create_user("bob")
        .create_token(&["read:repository"])
        .unwrap();
    let all = |token: Option<&str>, query: &str| {
        found(&Api::new(&server, token).get(&format!("/repos/search{query}")))
    };
    assert_eq!(all(None, ""), ["alice/Gear", "alice/tool", "bob/tool2"]);
    assert_eq!(
        all(Some(&bob), ""),
        ["alice/Gear", "alice/tool", "bob/tool2"]
    );
    assert_eq!(
        all(Some(&alice), ""),
        ["alice/Gear", "alice/tool", "bob/tool2", "alice/vault"]
    );
    assert_eq!(
        all(Some(&alice), "?private=false"),
        ["alice/Gear", "alice/tool", "bob/tool2"]
    );
    assert_eq!(all(Some(&alice), "?is_private=true"), ["alice/vault"]);
    assert_eq!(
        all(Some(&alice), "?is_private=false"),
        ["alice/Gear", "alice/tool", "bob/tool2"]
    );
    assert_eq!(found(&Api::admin(&server).get("/repos/search")).len(), 4);
    let narrow = server
        .create_user("bob")
        .create_token(&["read:issue"])
        .unwrap();
    assert_eq!(
        Api::new(&server, Some(&narrow)).get("/repos/search").status,
        403
    );
}

#[test]
fn search_filters_by_owner_and_kind() {
    let server = Server::start().unwrap();
    world(&server);
    let api = Api::admin(&server);
    let bob = server.user("bob").unwrap().id().unwrap();
    assert_eq!(
        found(&api.get(&format!("/repos/search?uid={bob}"))),
        ["bob/tool2"]
    );
    assert_eq!(found(&api.get("/repos/search?mode=source")).len(), 4);
    assert!(found(&api.get("/repos/search?mode=fork")).is_empty());
    assert!(found(&api.get("/repos/search?mode=mirror")).is_empty());
    assert!(found(&api.get("/repos/search?template=true")).is_empty());
    assert!(found(&api.get("/repos/search?archived=true")).is_empty());
    assert_eq!(found(&api.get("/repos/search?archived=false")).len(), 4);
    assert_eq!(
        found(&api.get(&format!("/repos/search?q=tool&priority_owner_id={bob}"))),
        ["bob/tool2", "alice/tool"]
    );
}

#[test]
fn search_sorts_and_rejects_values_it_does_not_know() {
    let server = Server::start().unwrap();
    world(&server);
    let api = Api::admin(&server);
    assert_eq!(
        found(&api.get("/repos/search?sort=alpha&order=desc")),
        ["bob/tool2", "alice/vault", "alice/tool", "alice/Gear"]
    );
    assert_eq!(
        found(&api.get("/repos/search?sort=id&order=desc")),
        ["bob/tool2", "alice/vault", "alice/Gear", "alice/tool"]
    );
    assert_eq!(
        found(&api.get("/repos/search?sort=created")),
        ["alice/tool", "alice/Gear", "alice/vault", "bob/tool2"]
    );
    for (query, message) in [
        ("mode=odd", "Invalid search mode: \"odd\""),
        ("sort=odd", "Invalid sort mode: \"odd\""),
        ("sort=id&order=odd", "Invalid sort order: \"odd\""),
    ] {
        let reply = api.get(&format!("/repos/search?{query}"));
        assert_eq!(reply.status, 422, "{query}");
        assert_eq!(reply.body["message"], message);
    }
    // An order without a sort is ignored, as Forgejo ignores it.
    assert_eq!(api.get("/repos/search?order=odd").status, 200);
}

#[test]
fn search_is_paged_with_a_total_count_and_links() {
    let server = Server::start().unwrap();
    world(&server);
    let api = Api::admin(&server);
    let first = api.get("/repos/search?limit=3");
    assert_eq!(found(&first).len(), 3);
    assert_eq!(first.header("x-total-count"), Some("4"));
    assert!(first.header("link").unwrap().contains("rel=\"next\""));
    let second = api.get("/repos/search?limit=3&page=2");
    assert_eq!(found(&second), ["alice/vault"]);
    assert_eq!(
        found(&api.get("/repos/search?limit=3&page=3")),
        Vec::<String>::new()
    );
}
