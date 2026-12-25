//! Contracts of the attachments on issue comments.

mod common;

use common::Api;
use ninot_forgejo::{Repository, Server};
use serde_json::json;

/// Alice's repository `app` with an issue and a comment by the administrator on it; the comment's id.
fn setup(server: &Server, private: bool) -> (Repository, u64) {
    let repository = server
        .create_user("alice")
        .create_repository("app", private, "main", true)
        .unwrap();
    let api = Api::admin(server);
    api.post("/repos/alice/app/issues", json!({"title": "Preview"}));
    let comment = api.post(
        "/repos/alice/app/issues/1/comments",
        json!({"body": "images"}),
    );
    assert_eq!(comment.status, 201, "{}", comment.body);
    (repository, comment.body["id"].as_u64().unwrap())
}

#[test]
fn an_uploaded_file_is_listed_with_its_bytes_and_then_deleted() {
    let server = Server::start().unwrap();
    let (repository, comment) = setup(&server, true);
    let api = Api::admin(&server);
    let path = format!("/repos/alice/app/issues/comments/{comment}/assets");
    let png = b"\x89PNG\r\n\x1a\nbytes";
    let created = api.upload(&format!("{path}?name=after.png"), "ignored.png", png);
    assert_eq!(created.status, 201, "{}", created.body);
    assert_eq!(created.body["name"], "after.png");
    assert_eq!(created.body["size"], png.len());
    assert_eq!(created.body["type"], "attachment");
    assert_eq!(created.body["download_count"], 0);
    let uuid = created.body["uuid"].as_str().unwrap();
    assert!(
        created.body["browser_download_url"]
            .as_str()
            .unwrap()
            .ends_with(&format!("/attachments/{uuid}"))
    );
    let named_by_file = api.upload(&path, "before.png", b"first");
    assert_eq!(named_by_file.body["name"], "before.png");
    let listed = api.get(&path);
    assert_eq!(listed.status, 200);
    let names: Vec<_> = listed
        .body
        .as_array()
        .unwrap()
        .iter()
        .map(|a| a["name"].as_str().unwrap())
        .collect();
    assert_eq!(names, ["after.png", "before.png"]);
    assert_eq!(
        repository.comment_attachments(comment).unwrap(),
        [
            ("after.png".to_owned(), png.to_vec()),
            ("before.png".to_owned(), b"first".to_vec())
        ]
    );
    let shown = api.get(&format!("/repos/alice/app/issues/comments/{comment}"));
    assert_eq!(shown.body["assets"].as_array().unwrap().len(), 2);
    let id = created.body["id"].as_u64().unwrap();
    assert_eq!(api.delete(&format!("{path}/{id}")).status, 204);
    assert_eq!(api.get(&path).body.as_array().unwrap().len(), 1);
    assert_eq!(api.delete(&format!("{path}/{id}")).status, 404);
}

#[test]
fn a_file_type_that_is_not_allowed_is_unprocessable() {
    let server = Server::start().unwrap();
    let (_, comment) = setup(&server, false);
    let reply = Api::admin(&server).upload(
        &format!("/repos/alice/app/issues/comments/{comment}/assets"),
        "run.exe",
        b"MZ",
    );
    assert_eq!(reply.status, 422);
    assert_eq!(
        reply.body["message"],
        "This file extension or type is not allowed to be uploaded."
    );
}

#[test]
fn a_missing_comment_attachment_or_form_is_reported() {
    let server = Server::start().unwrap();
    let (_, comment) = setup(&server, false);
    let api = Api::admin(&server);
    assert_eq!(
        api.get("/repos/alice/app/issues/comments/9999/assets")
            .status,
        404
    );
    assert_eq!(
        api.get("/repos/alice/app/issues/comments/nope/assets")
            .status,
        404
    );
    assert_eq!(
        api.get("/repos/alice/missing/issues/comments/1/assets")
            .status,
        404
    );
    assert_eq!(
        api.upload(
            "/repos/alice/app/issues/comments/9999/assets",
            "a.png",
            b"x"
        )
        .status,
        404
    );
    let path = format!("/repos/alice/app/issues/comments/{comment}/assets");
    assert_eq!(api.delete(&format!("{path}/9999")).status, 404);
    assert_eq!(api.delete(&format!("{path}/nope")).status, 404);
    // Not multipart: Forgejo answers 500 although its description says 400.
    assert_eq!(api.post(&path, json!({})).status, 500);
}

#[test]
fn an_attachment_of_another_comment_is_not_found() {
    let server = Server::start().unwrap();
    let (_, first) = setup(&server, false);
    let api = Api::admin(&server);
    let second = api
        .post(
            "/repos/alice/app/issues/1/comments",
            json!({"body": "more"}),
        )
        .body["id"]
        .as_u64()
        .unwrap();
    let created = api.upload(
        &format!("/repos/alice/app/issues/comments/{first}/assets"),
        "a.png",
        b"x",
    );
    let id = created.body["id"].as_u64().unwrap();
    let reply = api.delete(&format!(
        "/repos/alice/app/issues/comments/{second}/assets/{id}"
    ));
    assert_eq!(reply.status, 404);
}

#[test]
fn who_may_upload_delete_and_list_follows_the_comment_and_the_repository() {
    let server = Server::start().unwrap();
    let (_, comment) = setup(&server, false);
    let path = format!("/repos/alice/app/issues/comments/{comment}/assets");
    let token =
        |login: &str, scopes: &[&str]| server.create_user(login).create_token(scopes).unwrap();
    let alice = token("alice", &["write:issue"]);
    let carol = token("carol", &["write:issue"]);
    let reader = token("carol", &["read:issue"]);
    let as_carol = Api::new(&server, Some(&carol));
    let denied = as_carol.upload(&path, "a.png", b"x");
    assert_eq!(denied.status, 403);
    assert_eq!(
        denied.body["message"],
        "user should have permission to edit comment"
    );
    assert_eq!(
        Api::new(&server, None).upload(&path, "a.png", b"x").status,
        401
    );
    assert_eq!(
        Api::new(&server, Some(&reader))
            .upload(&path, "a.png", b"x")
            .status,
        403
    );
    let created = Api::new(&server, Some(&alice)).upload(&path, "a.png", b"x");
    assert_eq!(created.status, 201);
    let id = created.body["id"].as_u64().unwrap();
    assert_eq!(as_carol.delete(&format!("{path}/{id}")).status, 403);
    assert_eq!(
        Api::new(&server, None)
            .delete(&format!("{path}/{id}"))
            .status,
        401
    );
    // Reading a public repository's comment needs no token, but a token needs the scope.
    assert_eq!(Api::new(&server, None).get(&path).status, 200);
    assert_eq!(as_carol.get(&path).status, 200);
    let unrelated = token("carol", &["read:user"]);
    assert_eq!(Api::new(&server, Some(&unrelated)).get(&path).status, 403);
    assert_eq!(
        Api::new(&server, Some(&alice))
            .delete(&format!("{path}/{id}"))
            .status,
        204
    );
}

#[test]
fn a_private_repositorys_attachments_are_hidden_from_outsiders() {
    let server = Server::start().unwrap();
    let (_, comment) = setup(&server, true);
    let path = format!("/repos/alice/app/issues/comments/{comment}/assets");
    let carol = server
        .create_user("carol")
        .create_token(&["write:issue"])
        .unwrap();
    assert_eq!(Api::new(&server, Some(&carol)).get(&path).status, 404);
    assert_eq!(Api::new(&server, None).get(&path).status, 404);
    assert_eq!(
        Api::new(&server, Some(&carol))
            .upload(&path, "a.png", b"x")
            .status,
        404
    );
}

#[test]
fn the_list_is_not_paged() {
    let server = Server::start().unwrap();
    let (_, comment) = setup(&server, true);
    let api = Api::admin(&server);
    let path = format!("/repos/alice/app/issues/comments/{comment}/assets");
    for name in ["a.png", "b.png", "c.png"] {
        assert_eq!(api.upload(&path, name, b"x").status, 201);
    }
    let reply = api.get(&format!("{path}?limit=1&page=2"));
    assert_eq!(reply.body.as_array().unwrap().len(), 3);
    assert_eq!(reply.header("link"), None);
}
