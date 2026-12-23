//! Turning a model answer into validated items (SRS FR-EXT).

mod dates;
mod pieces;
mod prompt;
mod types;
mod validate;

pub use dates::{resolve_date, DateError};
pub use pieces::{extract_block, Found, Unreadable, MAY_HOLD_MORE};
pub use prompt::{max_items, messages, request_body, schema, user_message};
pub use types::*;
pub mod guard;
pub(crate) use guard::is_the_same_task;
pub use guard::{guard, section_of, Source};
pub(crate) use validate::plausible_range;
pub use validate::{canonical_value, validate, InvalidReason, ValidItem, ValidationSettings};
