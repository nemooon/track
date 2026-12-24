//! Shared core for the Track GPUI app and CLI: SQLite storage, validation, reports, AI.
pub mod ai;
pub mod ai_registration;
pub mod backup;
pub mod candidates;
pub mod config;
pub mod dates;
pub mod edit;
pub mod db;
pub mod error;
pub mod fsx;
pub mod guard;
pub mod holidays;
pub mod integrations;
pub mod ids;
pub mod migrate;
pub mod ops;
pub mod prepare;
pub mod model;
pub mod report;
pub mod repo;
pub mod reports;
pub mod runtime;
pub mod validate;
pub mod time;
pub mod self_update;
pub mod update;
#[cfg(target_family = "wasm")]
mod wasm;

pub use db::Db;
pub use error::CoreError;
#[cfg(test)]
mod update_tests;
#[cfg(all(test, target_os = "macos"))]
mod self_update_tests;
#[cfg(test)]
mod db_tests;
#[cfg(test)]
mod reports_tests;
#[cfg(test)]
mod integrations_tests;
#[cfg(test)]
mod config_tests;
#[cfg(test)]
mod backup_tests;
#[cfg(test)]
mod ops_tests;
#[cfg(test)]
mod edit_tests;
