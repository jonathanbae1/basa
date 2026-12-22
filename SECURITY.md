# Security policy

## Reporting a vulnerability

Report it privately through GitHub's private vulnerability reporting on this repository (the **Security** tab,
**Report a vulnerability**). Do not open a public issue. Include the version or commit, the steps that show the
problem, and what an attacker gains.

You get an acknowledgement within 7 days. A fix for a confirmed problem goes to `main` and into the next release.
There are no maintained release branches: only the latest release and `main` are supported.

## What Basa trusts and what it does not

These are the boundaries a report is most useful against.

- **The hub (`basa serve`).** It speaks plain HTTP and refuses to bind anything but a loopback address; TLS and
  network reach come from a proxy in front of it (for example `tailscale serve`, or a reverse proxy with TLS). Every
  route needs a bearer token. Tokens are stored only as SHA-256 hashes, each belongs to one device or agent, and each
  can be revoked alone. Agent tokens may use the agent door (`/v1/call`, `/mcp`) but not the sync routes. A request
  that reaches a sync route with an agent token, or any route without a valid token, is a vulnerability.
- **The agent doors (CLI, `basa mcp`, `/mcp`).** An agent can read and write pages of the workspace it was given, under
  its own writer name, through the write path: it cannot write outside the workspace, bypass the workspace lock, or overwrite
  a change it did not read without leaving a conflict copy. A path argument that reaches a file outside the workspace, or
  a write that loses another writer's change, is a vulnerability.
- **The editor and the `basa://` scheme.** The editor is a web view that loads workspace files through `basa://files/`.
  Embedded HTML files run in their own isolated origin with no access to the bridge or to other workspace files
  (`spec/BRIDGE.md`). A page or embed that reaches the bridge, reads a file outside its own folder, or navigates the
  app is a vulnerability.
- **Workspace contents are untrusted input.** A workspace may come from anyone (an import, a synced device, a shared folder).
  A crafted file that crashes the app, hangs a parse, or makes Basa write elsewhere than intended is in scope.

Out of scope: an attacker who already controls the user's account on the machine, the workspace folder's permissions as
the operating system enforces them, and programs outside Basa that write into the workspace directly (Basa reports such
writes but cannot prevent them).
