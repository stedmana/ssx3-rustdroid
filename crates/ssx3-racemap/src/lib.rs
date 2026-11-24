//! The live race map's data, read from SSX 3's guest RAM (never written).
//!
//! - [`race`]: the riders (position, heading, race position, finished,
//!   character) from the "AI" race manager, and the course being played.
//! - [`paths`]: the course's shape: the path system's track paths (the race
//!   line and its branches) and AI paths (the CPU racing lines).
//! - [`trail`]: for events without paths, the riders' trajectories, kept per
//!   course so later runs show the whole map.
//! - [`dump`]: a text form of both, for the headless runner and the preview.
//!
//! Findings and addresses: `docs/m7-live-map.md`.

pub mod dump;
pub mod guest;
pub mod paths;
pub mod race;
pub mod trail;

pub use guest::Ram;
