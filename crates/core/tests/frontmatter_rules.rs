//! Locating, splitting, reading and joining frontmatter, the key tables and the tag rules.
//! Probe output is compared with the snapshots under `tests/data/probes/`.
#![allow(unused, clippy::all)]

#[macro_use]
mod probe_harness;

snapshots!(
    p_fm_misc,
    p_tag,
    p_tag2,
    p_extra,
    p_read,
    p_unreadable,
    p_unreadable2
);
