//! The running example of spec/AGENT-API.md section 2.3: one small page and its revisions.
//! The bytes are rebuilt here, and `example_hashes_match_the_spec` checks them against the
//! SHA-256 values the specification prints, so a drift in either shows up.

use super::{TestVault, sha256_hex};

pub const PLAN_PATH: &str = "Projects/Plan.md";

/// R1: `Projects/Plan.md`, 146 bytes.
pub const R1: &str = "---\nid: k3f9a2\ntags:\n  - project\n---\n# Plan\n\nKickoff is on Monday. ^a1b2\n\n## Week 1\n\n- Draft the spec\n- Review the spec\n\n## Week 2\n\nShip the CLI.\n";
pub const R1_HASH: &str = "722d8895ec9b3c45e4913f3d08cfb2a69e38ef0e6b6836eea320d1309315c0f9";
/// R2: the last paragraph becomes `Ship the CLI and the MCP server.`
pub const R2_HASH: &str = "95b2b0380ab5be1db6f19808b474a6cb207dcfededc0f9cd59fc04aa225fcc58";
/// R3: `Budget is approved.` inserted after the Kickoff paragraph.
pub const R3_HASH: &str = "415fb05742e079dbb87fce94986926393795c9c54abbb636fa7d1a6b2c78e27c";
/// R4: R3 with the R2 change.
pub const R4_HASH: &str = "90ff6715c714da4bc51c6608f0731438e78f71e79c5c78b44261fad679412607";
/// R5: the last paragraph becomes `Ship the CLI first.`
pub const R5_HASH: &str = "d56e9e5d5a82a127f47524422608b631ca7cc193ee4ab6e1f10034379a7259b7";

pub fn r2() -> String {
    R1.replace("Ship the CLI.", "Ship the CLI and the MCP server.")
}

pub fn r3() -> String {
    R1.replace(
        "Kickoff is on Monday. ^a1b2\n",
        "Kickoff is on Monday. ^a1b2\n\nBudget is approved.\n",
    )
}

pub fn r4() -> String {
    r3().replace("Ship the CLI.", "Ship the CLI and the MCP server.")
}

pub fn r5() -> String {
    R1.replace("Ship the CLI.", "Ship the CLI first.")
}

/// A vault holding only `Projects/Plan.md` as R1.
pub fn plan_vault(label: &str) -> TestVault {
    TestVault::with_files(label, &[(PLAN_PATH, R1.as_bytes())])
}

#[test]
fn example_hashes_match_the_spec() {
    assert_eq!(R1.len(), 146);
    assert_eq!(sha256_hex(R1.as_bytes()), R1_HASH);
    assert_eq!(sha256_hex(r2().as_bytes()), R2_HASH);
    assert_eq!(sha256_hex(r3().as_bytes()), R3_HASH);
    assert_eq!(sha256_hex(r4().as_bytes()), R4_HASH);
    assert_eq!(sha256_hex(r5().as_bytes()), R5_HASH);
}
