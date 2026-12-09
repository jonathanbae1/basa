//! Reading and writing page fields and typed database property values.
//! Probe output is compared with the snapshots under `tests/data/probes/`.
#![allow(unused, clippy::all)]

#[macro_use]
mod probe_harness;

snapshots!(
    p_rp1,
    p_rp2,
    p_rp3,
    p_rp4,
    p_rp5,
    p_rp6,
    p_rp7,
    p_apply,
    p_apply2,
    p_title,
    p_cover,
    p_cover2,
    p_managed,
    p_managed2,
    p_compose,
    p_compose2,
    p_whole,
    p_forced2,
    p_dbyaml_pub,
    p_dbyaml2_pub,
    p_dbyaml3_pub,
    p_dbyaml4,
    p_prop_read,
    p_prop_write,
    p_take,
    p_take2,
    p_color2,
    p_date2,
    p_misc_pf,
);
