//! # pw-auto: Long Run, automated research with the bar raised
//!
//! Missions turn what you ask for (or a recommendation) into pre-registered campaigns. Campaigns
//! generate candidates from archetypes with an economic rationale, simulate them through the
//! crash-safe queue, and push them through the quality funnel. The Pit Crew (role agents with
//! deterministic fallbacks) proposes, reviews, refines and writes. Every simulation is a counted
//! trial; every step is resumable. See `docs/AUTOMATION.md`.

pub mod advisor;
pub mod agents;
pub mod ai;
pub mod allocate;
pub mod aqp;
pub mod archetypes;
pub mod ask;
pub mod audit;
pub mod autopilot;
pub mod budget;
pub mod bundle;
pub mod catalog;
pub mod charter;
pub mod combos;
pub mod coverage;
pub mod crew;
pub mod decorrelate;
pub mod digest;
pub mod dossier;
pub mod driver;
pub mod engine;
pub mod ensemble;
pub mod explain;
pub mod features;
pub mod fieldrules;
pub mod gates;
pub mod generator;
pub mod genetic;
pub mod grammar;
pub mod harvest;
pub mod hypothesize;
pub mod invent;
pub mod judge;
pub mod ladder;
pub mod learning;
pub mod methods;
pub mod mutate;
pub mod opref;
pub mod oprules;
pub mod osmosis;
pub mod overfit;
pub mod powerpool;
pub mod probes;
pub mod profiles;
pub mod prompts;
pub mod properties;
pub mod pylane;
pub mod race;
pub mod recommend;
pub mod record;
pub mod refusals;
pub mod report;
pub mod repair;
pub mod rng;
pub mod robust;
pub mod semantics;
pub mod similar;
pub mod spc;
pub mod spc_listings;
pub mod spc_prompts;
pub mod spec;
pub mod strategy;
pub mod superalpha;
pub mod supercampaign;
pub mod templates;
pub mod timeline;
pub mod transfer;
pub mod untapped;
pub mod web;
pub mod write;
pub mod writeup;

pub use ai::{AiCrew, AiSettings, connect_crew};
pub use crew::{Crew, CrewSlot, RuleCrew, SpcRun};
pub use engine::{Engine, EngineError, RunOutcome};
pub use spec::{CampaignKind, CampaignSpec, MissionPlan, PlannedCampaign, SuperSpec};
