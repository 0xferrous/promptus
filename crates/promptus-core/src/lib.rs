//! Protocol, validation, framing, and fixtures for the Promptus proof of concept.

pub mod protocol;
pub mod validate;
pub mod wire;

pub use protocol::*;
pub use validate::{
    Limits, ValidationError, evaluate_condition, validate_submitted_value, validate_surface,
};
