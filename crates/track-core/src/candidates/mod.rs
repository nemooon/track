//! Candidates: unregistered time found in AI conversation logs, shown in the calendar until
//! they are registered or discarded.
pub mod allocate;
pub mod scan;
pub mod sync;

pub use allocate::{AllocInput, Group, Slice, allocate};
pub use scan::LogScanner;
pub use sync::{sync_day, sync_day_cut};
