use super::*;
use crate::state::Tracker;
use serde_json::json;

#[test]
fn a_colour_is_stored_the_way_forgejo_stores_it() {
    assert_eq!(wanted_color(PatchField::Missing).unwrap(), None);
    assert_eq!(
        wanted_color(PatchField::Value("00aabb".to_owned()))
            .unwrap()
            .unwrap(),
        "00aabb"
    );
    assert_eq!(
        wanted_color(PatchField::Value("#00aabb".to_owned()))
            .unwrap()
            .unwrap(),
        "00aabb"
    );
    assert_eq!(
        wanted_color(PatchField::Value("ABC".to_owned()))
            .unwrap()
            .unwrap(),
        "abc"
    );
    assert!(wanted_color(PatchField::Value("not a colour".to_owned())).is_err());
    assert!(wanted_color(PatchField::Value("#12345".to_owned())).is_err());
}

#[test]
fn a_name_must_be_given_and_may_not_be_too_long() {
    assert_eq!(wanted_name(PatchField::Missing).unwrap(), None);
    assert_eq!(
        wanted_name(PatchField::Value(" bug ".to_owned()))
            .unwrap()
            .unwrap(),
        "bug"
    );
    assert!(wanted_name(PatchField::Value(" ".to_owned())).is_err());
    let long = "x".repeat(NAME_LIMIT + 1);
    assert!(wanted_name(PatchField::Value(long)).is_err());
    let longest = "x".repeat(NAME_LIMIT);
    assert_eq!(
        wanted_name(PatchField::Value(longest.clone()))
            .unwrap()
            .unwrap(),
        longest
    );
}

#[test]
fn a_label_is_rendered_with_its_url() {
    let mut tracker = Tracker::default();
    tracker.add_label(
        3,
        NewLabel {
            name: "bug".to_owned(),
            color: "ff0000".to_owned(),
            description: String::new(),
            exclusive: false,
            is_archived: false,
        },
    );
    let rendered = render::label(
        "http://h/api/v1/repos/alice/tool",
        tracker.label(3).expect("the label was added"),
    );
    assert_eq!(rendered.id, 3);
    assert_eq!(rendered.name, "bug");
    assert_eq!(rendered.color, "ff0000");
    assert!(!rendered.is_archived);
    assert_eq!(rendered.url, "http://h/api/v1/repos/alice/tool/labels/3");
    assert_eq!(
        json!(rendered),
        json!({
            "id": 3,
            "name": "bug",
            "exclusive": false,
            "description": "",
            "color": "ff0000",
            "url": "http://h/api/v1/repos/alice/tool/labels/3",
            "is_archived": false,
        })
    );
}
