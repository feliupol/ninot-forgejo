//! Reading a public repository needs no token, as in Forgejo: only operations that need
//! authentication answer 401, a private repository is a 404 and a token without the read scope
//! a 403 (<https://forgejo.org/docs/latest/user/api-usage/#authentication>).

mod common;

use std::path::Path;

use common::Api;
use ninot_forgejo::Server;
use serde_json::json;

/// A repository `alice/<name>` with a file, an issue, a comment and a label; the sha of its commit
/// and the id of the label.
fn seed(server: &Server, name: &str, private: bool) -> (String, i64) {
    let repository = server
        .create_user("alice")
        .create_repository(name, private, "main", false)
        .unwrap();
    let sha = repository
        .commit_file("main", Path::new("a.txt"), b"a", "Add a")
        .unwrap();
    let api = Api::admin(server);
    let root = format!("/repos/alice/{name}");
    let mut label = 0;
    for (path, body) in [
        ("issues", json!({"title": "Bug"})),
        ("issues/1/comments", json!({"body": "Seen"})),
        ("labels", json!({"name": "bug", "color": "ff0000"})),
        ("issues/1/labels", json!({"labels": ["bug"]})),
    ] {
        let reply = api.post(&format!("{root}/{path}"), body);
        assert!(
            reply.status < 300,
            "{path}: {} {}",
            reply.status,
            reply.body
        );
        if path == "labels" {
            label = reply.body["id"].as_i64().unwrap();
        }
    }
    (sha, label)
}

/// Read paths of a repository that Forgejo serves to anyone, for the commit `sha` and the label.
fn read_paths(name: &str, (sha, label): &(String, i64)) -> Vec<String> {
    [
        "",
        "/topics",
        "/forks",
        "/issues",
        "/issues/1",
        "/issues/1/comments",
        "/issues/1/timeline",
        "/issues/comments",
        "/labels",
        "/issues/1/labels",
        "/pulls",
        "/branches",
        "/branches/main",
        "/contents/a.txt",
        "/raw/a.txt",
        "/git/trees/main",
        "/commits/main/status",
    ]
    .iter()
    .map(|path| format!("/repos/alice/{name}{path}"))
    .chain([
        format!("/repos/alice/{name}/labels/{label}"),
        format!("/repos/alice/{name}/commits/{sha}/statuses"),
    ])
    .collect()
}

#[test]
fn a_public_repository_is_readable_without_a_token() {
    let server = Server::start().unwrap();
    let seeded = seed(&server, "open", false);
    let anonymous = Api::new(&server, None);
    let refused: Vec<_> = read_paths("open", &seeded)
        .into_iter()
        .filter_map(|path| {
            let reply = anonymous.get(&path);
            (reply.status != 200).then(|| format!("{path}: {} {}", reply.status, reply.body))
        })
        .collect();
    assert!(refused.is_empty(), "{refused:#?}");
}

#[test]
fn a_private_repository_is_not_found_without_a_token() {
    let server = Server::start().unwrap();
    let seeded = seed(&server, "closed", true);
    let anonymous = Api::new(&server, None);
    for path in read_paths("closed", &seeded) {
        assert_eq!(anonymous.get(&path).status, 404, "{path}");
    }
}

#[test]
fn a_token_without_the_read_scope_is_forbidden() {
    let server = Server::start().unwrap();
    let seeded = seed(&server, "open", false);
    let token = server
        .create_user("bob")
        .create_token(&["read:user"])
        .unwrap();
    let narrow = Api::new(&server, Some(&token));
    for path in read_paths("open", &seeded) {
        assert_eq!(narrow.get(&path).status, 403, "{path}");
    }
}
