//! Rules and storage for the clinic timeclock. No UI here.
//!
//! Code is in English; every string that reaches the screen, a report or the audit log is in Spanish,
//! because the people reading it are clinic staff.

pub mod auth;
pub mod backup;
pub mod clock;
pub mod error;
pub mod export;
pub mod model;
pub mod report;
pub mod shifts;
pub mod store;

pub use error::{Error, Result};
