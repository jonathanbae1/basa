# Examples

Try Basa without touching your own notes. `demo-vault/` is a small vault: a job search tracked in a database (a
table, a board and a timeline), a weekly plan with tasks, a dashboard page with an embedded chart, and an archive.
Every name and number in it is invented.

`scripts/demo_vault.py` writes it; `scripts/check/demo-vault.sh` checks that the two still agree.

## From the command line

Reading changes nothing in the folder:

```sh
cargo run -p basa -- page list --vault examples/demo-vault
cargo run -p basa -- search "marketing" --vault examples/demo-vault
cargo run -p basa -- db rows "Job Search" --vault examples/demo-vault --format table
```

To try edits, work on a copy, so the repository stays clean:

```sh
cp -R examples/demo-vault /tmp/demo-vault
cargo run -p basa -- page create --title "First note" --content "Hello" --vault /tmp/demo-vault
cargo run -p basa -- mcp --vault /tmp/demo-vault --writer claude   # serve it to an MCP client
```

## In the Mac app

Open the app, choose **Open Vault…** and pick `examples/demo-vault` (or your copy of it).
