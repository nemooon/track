//! Candidates: unregistered time found in AI conversation logs, shown in the calendar until
//! they are registered or discarded.
pub mod allocate;

pub use allocate::{AllocInput, Group, Slice, allocate};
