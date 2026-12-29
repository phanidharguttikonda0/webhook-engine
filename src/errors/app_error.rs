//! Application error types and standardized JSON HTTP error responses.

use axum::Json;
use axum::http::{HeaderName, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use serde::Serialize;
use thiserror::Error;

/// Header used to propagate request correlation IDs across HTTP responses and logs.
pub const REQUEST_ID_HEADER: &str = "x-request-id";

/// Convenience result alias using [`AppError`].
pub type AppResult<T> = Result<T, AppError>;

/// Machine-readable error details inside the standard JSON error envelope.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ApiErrorDetail {
    pub code: &'static str,
    pub message: String,
}

/// Standardized JSON error envelope returned by all HTTP endpoints.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ApiErrorBody {
    pub success: bool,
    pub error: ApiErrorDetail,
    pub request_id: Option<String>,
}

/// Typed application errors mapped safely to HTTP status codes.
///
/// Internal errors (`Database`, `Queue`, `Internal`) are logged server-side and
/// replaced with generic client-facing messages so SQL, broker, or secret details
/// never leak in HTTP responses.
#[derive(Debug, Error)]
pub enum AppError {
    #[error("bad request: {0}")]
    BadRequest(String),

    #[error("unauthorized: {0}")]
    Unauthorized(String),

    #[error("not found: {0}")]
    NotFound(String),

    #[error("conflict: {0}")]
    Conflict(String),

    #[error("payload too large: {0}")]
    PayloadTooLarge(String),

    #[error("validation error: {0}")]
    Validation(String),

    #[error("service unavailable: {0}")]
    ServiceUnavailable(String),

    #[error("database error")]
    Database(#[from] sqlx::Error),

    #[error("message queue error")]
    Queue(#[from] lapin::Error),

    #[error("internal error: {0}")]
    Internal(String),
}

impl AppError {
    /// Returns the HTTP status code, stable error code, and safe public message.
    pub fn public_parts(&self) -> (StatusCode, &'static str, String) {
        match self {
            Self::BadRequest(msg) => (StatusCode::BAD_REQUEST, "BAD_REQUEST", msg.clone()),
            Self::Unauthorized(msg) => (StatusCode::UNAUTHORIZED, "UNAUTHORIZED", msg.clone()),
            Self::NotFound(msg) => (StatusCode::NOT_FOUND, "NOT_FOUND", msg.clone()),
            Self::Conflict(msg) => (StatusCode::CONFLICT, "CONFLICT", msg.clone()),
            Self::PayloadTooLarge(msg) => (
                StatusCode::PAYLOAD_TOO_LARGE,
                "PAYLOAD_TOO_LARGE",
                msg.clone(),
            ),
            Self::Validation(msg) => (
                StatusCode::UNPROCESSABLE_ENTITY,
                "VALIDATION_ERROR",
                msg.clone(),
            ),
            Self::ServiceUnavailable(msg) => (
                StatusCode::SERVICE_UNAVAILABLE,
                "SERVICE_UNAVAILABLE",
                msg.clone(),
            ),
            Self::Database(_) | Self::Internal(_) => (
                StatusCode::INTERNAL_SERVER_ERROR,
                "INTERNAL_ERROR",
                "An unexpected error occurred".to_owned(),
            ),
            Self::Queue(_) => (
                StatusCode::SERVICE_UNAVAILABLE,
                "SERVICE_UNAVAILABLE",
                "Messaging service is temporarily unavailable".to_owned(),
            ),
        }
    }

    /// Converts this error into a standardized JSON HTTP response, attaching
    /// `request_id` to both the JSON envelope and the `X-Request-Id` header when provided.
    pub fn into_response_with_request_id(self, request_id: Option<String>) -> Response {
        self.log_internal(request_id.as_deref());

        let (status, code, message) = self.public_parts();
        let body = ApiErrorBody {
            success: false,
            error: ApiErrorDetail { code, message },
            request_id: request_id.clone(),
        };

        let mut response = (status, Json(body)).into_response();
        if let Some(id) = request_id
            && let Ok(header_value) = HeaderValue::from_str(&id)
        {
            response
                .headers_mut()
                .insert(HeaderName::from_static(REQUEST_ID_HEADER), header_value);
        }

        response
    }

    fn log_internal(&self, request_id: Option<&str>) {
        match self {
            Self::Database(err) => {
                tracing::error!(
                    request_id = request_id.unwrap_or(""),
                    error_kind = "database",
                    error = %err,
                    "database operation failed"
                );
            }
            Self::Queue(err) => {
                tracing::error!(
                    request_id = request_id.unwrap_or(""),
                    error_kind = "queue",
                    error = %err,
                    "message queue operation failed"
                );
            }
            Self::Internal(detail) => {
                tracing::error!(
                    request_id = request_id.unwrap_or(""),
                    error_kind = "internal",
                    detail = %detail,
                    "internal error occurred"
                );
            }
            _ => {}
        }
    }
}

impl IntoResponse for AppError {
    fn into_response(self) -> Response {
        self.into_response_with_request_id(None)
    }
}

#[cfg(test)]
mod tests {
    use axum::body::to_bytes;
    use serde_json::Value;

    use super::*;

    async fn read_json(response: Response) -> (StatusCode, Value) {
        let status = response.status();
        let bytes = to_bytes(response.into_body(), 1024 * 16)
            .await
            .expect("body reads cleanly");
        let json = serde_json::from_slice(&bytes).expect("valid json error envelope");
        (status, json)
    }

    #[tokio::test]
    async fn maps_client_and_service_errors_to_expected_status_and_codes() {
        let cases = [
            (
                AppError::BadRequest("missing Idempotency-Key header".into()),
                StatusCode::BAD_REQUEST,
                "BAD_REQUEST",
                "missing Idempotency-Key header",
            ),
            (
                AppError::Unauthorized("invalid API key".into()),
                StatusCode::UNAUTHORIZED,
                "UNAUTHORIZED",
                "invalid API key",
            ),
            (
                AppError::NotFound("delivery not found".into()),
                StatusCode::NOT_FOUND,
                "NOT_FOUND",
                "delivery not found",
            ),
            (
                AppError::Conflict("only DEAD deliveries can be replayed".into()),
                StatusCode::CONFLICT,
                "CONFLICT",
                "only DEAD deliveries can be replayed",
            ),
            (
                AppError::PayloadTooLarge("request body exceeds limit".into()),
                StatusCode::PAYLOAD_TOO_LARGE,
                "PAYLOAD_TOO_LARGE",
                "request body exceeds limit",
            ),
            (
                AppError::Validation("subscribed_events cannot be empty".into()),
                StatusCode::UNPROCESSABLE_ENTITY,
                "VALIDATION_ERROR",
                "subscribed_events cannot be empty",
            ),
            (
                AppError::ServiceUnavailable("database unavailable".into()),
                StatusCode::SERVICE_UNAVAILABLE,
                "SERVICE_UNAVAILABLE",
                "database unavailable",
            ),
        ];

        for (error, expected_status, expected_code, expected_msg) in cases {
            let (status, json) = read_json(error.into_response()).await;
            assert_eq!(status, expected_status);
            assert_eq!(json["success"], false);
            assert_eq!(json["error"]["code"], expected_code);
            assert_eq!(json["error"]["message"], expected_msg);
            assert!(json["request_id"].is_null());
        }
    }

    #[tokio::test]
    async fn hides_internal_database_and_queue_error_details() {
        let db_err = AppError::Database(sqlx::Error::Protocol(
            "SELECT signing_secret FROM endpoints failed".into(),
        ));
        let (status, json) = read_json(db_err.into_response()).await;
        assert_eq!(status, StatusCode::INTERNAL_SERVER_ERROR);
        assert_eq!(json["error"]["code"], "INTERNAL_ERROR");
        assert_eq!(json["error"]["message"], "An unexpected error occurred");
        assert!(!json.to_string().contains("signing_secret"));
        assert!(!json.to_string().contains("endpoints"));

        let internal_err = AppError::Internal("postgres://admin:secret@db/prod crashed".into());
        let (status, json) = read_json(internal_err.into_response()).await;
        assert_eq!(status, StatusCode::INTERNAL_SERVER_ERROR);
        assert_eq!(json["error"]["code"], "INTERNAL_ERROR");
        assert_eq!(json["error"]["message"], "An unexpected error occurred");
        assert!(!json.to_string().contains("secret"));

        let queue_err = AppError::Queue(lapin::Error::from(std::io::Error::new(
            std::io::ErrorKind::ConnectionRefused,
            "amqp://user:broker_secret@rabbitmq:5672/%2F refused",
        )));
        let (status, json) = read_json(queue_err.into_response()).await;
        assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE);
        assert_eq!(json["error"]["code"], "SERVICE_UNAVAILABLE");
        assert_eq!(
            json["error"]["message"],
            "Messaging service is temporarily unavailable"
        );
        assert!(!json.to_string().contains("broker_secret"));
    }

    #[tokio::test]
    async fn attaches_request_id_to_body_and_header() {
        let response = AppError::NotFound("endpoint not found".into())
            .into_response_with_request_id(Some("req-12345".into()));

        assert_eq!(
            response
                .headers()
                .get(REQUEST_ID_HEADER)
                .and_then(|v| v.to_str().ok()),
            Some("req-12345")
        );

        let (status, json) = read_json(response).await;
        assert_eq!(status, StatusCode::NOT_FOUND);
        assert_eq!(json["request_id"], "req-12345");
    }
}
