use axum::http::{HeaderValue, Request};
use tower_http::request_id::{MakeRequestId, RequestId};
use ulid::Ulid;

/// Generates a ULID-based request ID for each incoming request.
#[derive(Clone)]
pub struct UlidRequestId;

impl MakeRequestId for UlidRequestId {
    fn make_request_id<B>(&mut self, _request: &Request<B>) -> Option<RequestId> {
        let id = Ulid::new().to_string();
        HeaderValue::from_str(&id).ok().map(RequestId::new)
    }
}
