//! Custom typed errors and HTTP error mapping.

pub mod app_error;

pub use app_error::{ApiErrorBody, ApiErrorDetail, AppError, AppResult, REQUEST_ID_HEADER};
