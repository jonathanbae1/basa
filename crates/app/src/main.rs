//! The `basa` binary: CLI with JSON output, `basa mcp`, `basa serve`, the hub, and `basa sync`, a device's
//! sync cycle.

// `Failure` (door.rs) carries the reply's `detail` map and is returned on the cold path of a call that is refused;
// boxing it at every `?` would cost more readability than the move it saves.
#![allow(clippy::result_large_err)]
#![deny(unsafe_op_in_unsafe_fn)]

mod cli;
mod door;
mod grants;
mod guide;
mod mcp;
mod serve;

fn main() {
    std::process::exit(cli::run(std::env::args().skip(1).collect()));
}
