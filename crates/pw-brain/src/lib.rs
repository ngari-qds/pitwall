//! # pw-brain: typed client for the WorldQuant BRAIN API
//!
//! Covers authentication (including biometric challenges), simulations and multi-simulations, alphas,
//! record sets, submission checks, correlations, properties, submission, alpha listing and the catalog.
//! The endpoint contract and its verification status are documented in `docs/BRAIN-API.md`.
//!
//! The client never retries or sleeps on its own. It reports `Retry-After` as [`Fetch::Wait`] and rate
//! limits as [`BrainError::RateLimited`], so the governor decides what to do. That keeps an hour-long
//! `Retry-After` from blocking anything else.

pub mod account;
pub mod client;
pub mod error;
pub mod limits;
pub mod model;
pub mod options;
pub mod paging;
pub mod recordset;

pub use account::{Activity, ActivityKind, PyramidCount, PyramidKey, PyramidMultiplier};
pub use client::{
    BrainClient, CallRecord, CatalogScope, Correlations, Created, DEFAULT_BASE_URL, Fetch, Observer,
    Observers, ProbeMethod, ProbeResponse,
};
pub use error::{BrainError, Result};
pub use limits::RateLimits;
pub use model::*;
pub use options::{Access, Choice, SettingSpec, SettingsSchema};
pub use recordset::{Column, ColumnData, PropertyType, RecordSet, RecordTable, TableColumn};
