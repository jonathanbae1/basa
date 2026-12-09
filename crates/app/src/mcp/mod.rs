//! `basa mcp`: the MCP door over stdio (`spec/AGENT-API.md` section 6). Protocol framing,
//! the tool list and the vault watcher are here; every tool call goes through `door::Door`,
//! which the command line shares.

pub(crate) mod host;
mod jsonrpc;
mod prompts;
mod resources;
pub(crate) mod schema;
pub mod server;

pub(crate) use jsonrpc::PROTOCOL_VERSION;
