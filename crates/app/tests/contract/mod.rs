//! Helpers of `door_contract.rs`, the additive-only guard of the agent doors.
//!
//! - `shape`: reply shapes (object -> key -> shape, arrays as the union of their elements).
//! - `compare`: the comparators (input schemas, call records) and the unit tests that show each
//!   kind of breaking change fails.
//! - `doors`: the four doors (command line, `basa mcp`, hub `POST /v1/call`, hub `POST /mcp`).
//! - `script`: the scripted call set run through every door.
//! - `http_door`: the replay of an agent's calls through the hub's HTTP door.

pub mod compare;
pub mod doors;
pub mod http_door;
pub mod script;
pub mod shape;
