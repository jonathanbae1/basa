# Contract baseline of the agent doors

What an agent that writes through the hub depends on (`POST /v1/call/<tool>` and `/mcp`, and the same tools through
the command line and `basa mcp`), recorded so that every later change to a tool, an argument or a reply stays
additive. Compared by `crates/app/tests/door_contract.rs`; the helpers are in `crates/app/tests/contract/`.

| File | Holds |
|---|---|
| `schemas.json` | the input schema of each of the 19 tools from `tools/list` (stdio MCP and the hub's `/mcp`), without prose |
| `replies.json` | 142 scripted calls through the command line, `basa mcp`, `POST /v1/call` and the hub's `/mcp`: per door the exit code, `isError` or HTTP status; `outcome`, `code`, `detail.reason`, `detail.why`, boolean flags and the reply shape. Doors that answered alike share one entry of `variants` |
| `http_door.json` | the calls of one agent against a local hub, as writer `agent`: finding, reading and updating database rows, appending to and creating pages, an attachment, a multi-operation page edit and a replaced `<details>` toggle |

Revisions, ids, times and generated block ids are not stored. A change passes when each recorded tool and
property still exists with the same type, `required` is no larger, enums are no smaller, minimums no higher,
maximums no lower, patterns equal; and each recorded call gives the same exit code / `isError` / status,
`outcome`, `code`, `detail.reason`, `detail.why` and flags, with every recorded reply key at the same type
(new keys are allowed).

```
cargo test -p basa --test door_contract                         # compare
BASA_CONTRACT_RECORD=1 cargo test -p basa --test door_contract  # record (a reviewed, deliberate change only)
```
