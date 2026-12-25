//! Files attached to the comments of an issue.
//!
//! Anyone who can read the comment lists its attachments. Uploading and deleting need a token
//! with `write:issue`, and are allowed to the comment's author and to whoever may write to the
//! repository. Quotas, archived repositories and the attachment size limit are not modelled.

use std::sync::Mutex;

use futures_util::stream;

use super::Handler;
use super::repos::{Found, find_repo};
use crate::api::{ApiRequest, ApiResponse, ApiResult};
use crate::operation::ops;
use crate::render;
use crate::state::{Attachment, State, lock, now};

/// What Forgejo's default configuration lets be attached.
const ALLOWED_EXTENSIONS: &[&str] = &[
    ".avif",
    ".cpuprofile",
    ".csv",
    ".dmp",
    ".docx",
    ".fodg",
    ".fodp",
    ".fods",
    ".fodt",
    ".gif",
    ".gz",
    ".jpeg",
    ".jpg",
    ".json",
    ".jsonc",
    ".log",
    ".md",
    ".mov",
    ".mp4",
    ".odf",
    ".odg",
    ".odp",
    ".ods",
    ".odt",
    ".patch",
    ".pdf",
    ".png",
    ".pptx",
    ".svg",
    ".tgz",
    ".txt",
    ".webm",
    ".webp",
    ".xls",
    ".xlsx",
    ".zip",
];

/// The UUID an attachment is downloaded by, derived from its id so that runs repeat: the
/// counter in the low bits, stamped with the version and variant of a UUID.
fn uuid_of(id: u64) -> String {
    let counter = u128::from(id) | (0x6e69_6e6f_7441_0000u128 << 64);
    uuid::Builder::from_u128(counter)
        .with_version(uuid::Version::Random)
        .with_variant(uuid::Variant::RFC4122)
        .into_uuid()
        .to_string()
}

/// The id of the comment the request addresses, which has to exist in the repository.
fn comment_of(state: &State, found: &Found, request: &ApiRequest) -> Result<u64, ApiResponse> {
    let id = request
        .param("id")
        .parse()
        .map_err(|_| ApiResponse::not_found())?;
    state
        .tracker(&found.owner, &found.name)
        .comment(id)
        .map(|comment| comment.id)
        .ok_or_else(ApiResponse::not_found)
}

/// Fails with Forgejo's 403 unless the caller wrote the comment or may write to the repository.
fn require_editor(
    state: &State,
    found: &Found,
    request: &ApiRequest,
    comment: u64,
) -> Result<(), ApiResponse> {
    let poster = &state
        .tracker(&found.owner, &found.name)
        .comment(comment)
        .expect("the comment was found")
        .poster;
    if super::may_change(found, request, poster) {
        Ok(())
    } else {
        Err(ApiResponse::error(
            403,
            "user should have permission to edit comment",
        ))
    }
}

impl Handler for ops::IssueListIssueCommentAttachments {
    fn handle(state: &Mutex<State>, request: &ApiRequest) -> ApiResult {
        request.optional_scope("read:issue")?;
        let state = lock(state);
        let found = find_repo(&state, request)?;
        let id = comment_of(&state, &found, request)?;
        let attachments: Vec<_> = state
            .tracker(&found.owner, &found.name)
            .comment(id)
            .expect("the comment was found")
            .attachments
            .iter()
            .map(|attachment| render::attachment_of(request, attachment))
            .collect();
        Ok(ApiResponse::ok(attachments))
    }
}

/// The file the multipart body of an upload carries in its `attachment` field, with the name
/// the client gave it.
fn uploaded_file(request: &ApiRequest) -> Result<(String, Vec<u8>), ApiResponse> {
    let content_type = request
        .content_type
        .as_deref()
        .ok_or_else(|| ApiResponse::error(500, "request Content-Type isn't multipart/form-data"))?;
    let boundary = multer::parse_boundary(content_type)
        .map_err(|_| ApiResponse::error(500, "request Content-Type isn't multipart/form-data"))?;
    let body = request.body.clone();
    let mut multipart = multer::Multipart::new(
        stream::once(async move { Ok::<_, std::io::Error>(body) }),
        boundary,
    );
    // Handlers run on a blocking thread of the server's runtime.
    tokio::runtime::Handle::current().block_on(async {
        while let Some(field) = multipart
            .next_field()
            .await
            .map_err(|error| ApiResponse::error(500, &error.to_string()))?
        {
            if field.name() == Some("attachment") {
                let name = field.file_name().unwrap_or_default().to_owned();
                let bytes = field
                    .bytes()
                    .await
                    .map_err(|error| ApiResponse::error(500, &error.to_string()))?;
                return Ok((name, bytes.to_vec()));
            }
        }
        Err(ApiResponse::error(500, "http: no such file"))
    })
}

impl Handler for ops::IssueCreateIssueCommentAttachment {
    fn handle(state: &Mutex<State>, request: &ApiRequest) -> ApiResult {
        request.require_scope("write:issue")?;
        let mut state = lock(state);
        let found = find_repo(&state, request)?;
        let comment = comment_of(&state, &found, request)?;
        require_editor(&state, &found, request, comment)?;
        let (file_name, content) = uploaded_file(request)?;
        let name = match request.query("name") {
            Some(name) if !name.is_empty() => name.to_owned(),
            _ => file_name,
        };
        let extension = name
            .rfind('.')
            .map(|dot| name[dot..].to_lowercase())
            .unwrap_or_default();
        if !ALLOWED_EXTENSIONS.contains(&extension.as_str()) {
            return Err(ApiResponse::error(
                422,
                "This file extension or type is not allowed to be uploaded.",
            ));
        }
        let id = state.next_id();
        let attachment = Attachment {
            id,
            uuid: uuid_of(id),
            name,
            content,
            created_at: now(),
        };
        let rendered = render::attachment_of(request, &attachment);
        state
            .tracker_mut(&found.owner, &found.name)
            .comment_mut(comment)
            .expect("the comment was found")
            .attachments
            .push(attachment);
        Ok(ApiResponse::json(201, rendered))
    }
}

impl Handler for ops::IssueDeleteIssueCommentAttachment {
    fn handle(state: &Mutex<State>, request: &ApiRequest) -> ApiResult {
        request.require_scope("write:issue")?;
        let mut state = lock(state);
        let found = find_repo(&state, request)?;
        let comment = comment_of(&state, &found, request)?;
        require_editor(&state, &found, request, comment)?;
        let attachments = &mut state
            .tracker_mut(&found.owner, &found.name)
            .comment_mut(comment)
            .expect("the comment was found")
            .attachments;
        let position = request
            .param("attachment_id")
            .parse::<u64>()
            .ok()
            .and_then(|id| {
                attachments
                    .iter()
                    .position(|attachment| attachment.id == id)
            })
            .ok_or_else(ApiResponse::not_found)?;
        attachments.remove(position);
        Ok(ApiResponse::no_content())
    }
}
