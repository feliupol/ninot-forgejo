//! Issue and pull request timeline responses.

mod common;

use std::path::Path;

use common::Api;
use ninot_forgejo::{PullFixture, Server, server::TimelineEventSeed};
use serde_json::{Value, json};

#[test]
fn labels_and_comments_are_recorded_in_order() {
    let server = Server::start().unwrap();
    let admin = Api::admin(&server);
    assert_eq!(
        admin.post("/user/repos", json!({"name": "tool"})).status,
        201
    );
    let author = server.create_user("author");
    let token = author.create_token(&["write:issue"]).unwrap();
    let author_api = Api::new(&server, Some(&token));
    let root = "/repos/admin/tool";
    for name in ["first", "second", "third"] {
        assert_eq!(
            admin
                .post(&format!("{root}/labels"), json!({"name": name}))
                .status,
            201
        );
    }
    assert_eq!(
        author_api
            .post(&format!("{root}/issues"), json!({"title": "Issue"}))
            .status,
        201
    );
    let timeline = format!("{root}/issues/1/timeline");
    let labels = format!("{root}/issues/1/labels");
    assert_eq!(admin.get(&timeline).body, Value::Null);
    assert_eq!(
        admin.post(&labels, json!({"labels": ["first"]})).status,
        200
    );
    assert_eq!(
        admin.post(&labels, json!({"labels": ["first"]})).status,
        200
    );
    assert_eq!(
        author_api
            .post(
                &format!("{root}/issues/1/comments"),
                json!({"body": "Hello"})
            )
            .status,
        201
    );
    assert_eq!(
        admin.post(&labels, json!({"labels": ["second"]})).status,
        200
    );
    let events = admin.get(&timeline).body;
    let events = events.as_array().unwrap();
    assert_eq!(events.len(), 3);
    assert_eq!(events[0]["type"], "label");
    assert_eq!(events[0]["body"], "1");
    assert_eq!(events[0]["user"]["login"], "admin");
    assert_eq!(events[0]["label"]["name"], "first");
    assert_eq!(events[1]["type"], "comment");
    assert_eq!(events[1]["body"], "Hello");
    assert_eq!(events[1]["user"]["login"], "author");
    assert!(events[1]["ref_comment"].is_null());
    assert_eq!(events[2]["label"]["name"], "second");
    assert_eq!(
        admin
            .get(&format!("{timeline}?limit=2"))
            .body
            .as_array()
            .unwrap()
            .len(),
        3
    );
    let page = admin.get(&format!("{timeline}?limit=2&page=2"));
    assert_eq!(page.body.as_array().unwrap().len(), 1);
    assert_eq!(page.header("x-total-count"), Some("1"));
    let past_end = admin.get(&format!("{timeline}?limit=2&page=3"));
    assert_eq!(past_end.body, Value::Null);
    assert_eq!(past_end.header("x-total-count"), Some("0"));
    assert_eq!(admin.put(&labels, json!({"labels": ["third"]})).status, 200);
    let events = admin.get(&timeline).body;
    let events = events.as_array().unwrap();
    assert_eq!(events.len(), 6);
    assert_eq!(events[3]["label"]["name"], "third");
    assert_eq!(events[3]["body"], "1");
    assert_eq!(events[4]["label"]["name"], "first");
    assert_eq!(events[4]["body"], "");
    assert_eq!(events[5]["label"]["name"], "second");
    assert_eq!(events[5]["body"], "");
    assert_eq!(admin.delete(&format!("{labels}/third")).status, 204);
    assert_eq!(
        admin.post(&labels, json!({"labels": ["third"]})).status,
        200
    );
    assert_eq!(admin.delete(&labels).status, 204);
    let events = admin.get(&timeline).body;
    assert_eq!(events[6]["body"], "");
    assert_eq!(events[7]["body"], "1");
    assert_eq!(events[8]["body"], "");
    let id = admin.get(&format!("{root}/labels")).body[0]["id"]
        .as_u64()
        .unwrap();
    assert_eq!(admin.delete(&format!("{root}/labels/{id}")).status, 204);
    let events = admin.get(&timeline).body;
    assert_eq!(events.as_array().unwrap().len(), 7);
    assert_eq!(events[0]["type"], "comment");
}

#[test]
fn creation_with_labels_records_events() {
    let server = Server::start().unwrap();
    let api = Api::admin(&server);
    assert_eq!(api.post("/user/repos", json!({"name": "tool"})).status, 201);
    assert_eq!(
        api.post("/repos/admin/tool/labels", json!({"name": "first"}))
            .status,
        201
    );
    assert_eq!(
        api.post(
            "/repos/admin/tool/issues",
            json!({"title": "Issue", "labels": ["first", "first"]})
        )
        .status,
        201
    );
    let events = api.get("/repos/admin/tool/issues/1/timeline").body;
    assert_eq!(events[0]["type"], "label");
    assert_eq!(events[0]["body"], "1");
    assert_eq!(events.as_array().unwrap().len(), 1);
    assert_eq!(api.delete("/repos/admin/tool/issues/1/labels").status, 204);
    let events = api.get("/repos/admin/tool/issues/1/timeline").body;
    assert_eq!(events.as_array().unwrap().len(), 2);
    assert_eq!(events[1]["body"], "");
}

#[test]
fn unpaged_timeline_returns_more_than_the_default_page() {
    let server = Server::start().unwrap();
    let api = Api::admin(&server);
    assert_eq!(api.post("/user/repos", json!({"name": "tool"})).status, 201);
    let root = "/repos/admin/tool/issues";
    assert_eq!(api.post(root, json!({"title": "Issue"})).status, 201);
    for _ in 0..31 {
        assert_eq!(
            api.post(&format!("{root}/1/comments"), json!({"body": "Hello"}))
                .status,
            201
        );
    }
    let response = api.get(&format!("{root}/1/timeline"));
    assert_eq!(response.body.as_array().unwrap().len(), 31);
    assert_eq!(response.header("x-total-count"), Some("31"));
}

#[test]
fn pull_timeline_keeps_seeded_and_label_events() {
    let server = Server::start().unwrap();
    let repository = server
        .create_user("author")
        .create_repository("tool", false, "main", false)
        .unwrap();
    repository
        .commit_file("main", Path::new("a"), b"a", "Initial")
        .unwrap();
    repository.create_branch("feature", "main").unwrap();
    let pull = repository
        .create_pull_request(PullFixture {
            title: "Pull".into(),
            head: "feature".into(),
            base: "main".into(),
            ..Default::default()
        })
        .unwrap();
    let seed: TimelineEventSeed = serde_json::from_value(json!({"type": "pull_push"})).unwrap();
    pull.create_timeline_event(seed).unwrap();
    let api = Api::admin(&server);
    assert_eq!(
        api.post("/repos/author/tool/labels", json!({"name": "first"}))
            .status,
        201
    );
    assert_eq!(
        api.post(
            "/repos/author/tool/issues/1/labels",
            json!({"labels": ["first"]})
        )
        .status,
        200
    );
    let events = api.get("/repos/author/tool/issues/1/timeline").body;
    assert_eq!(events[0]["type"], "pull_push");
    assert_eq!(events[1]["type"], "label");
    assert_eq!(events[1]["user"]["login"], "admin");
}
