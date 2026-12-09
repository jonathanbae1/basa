//! For each of the 50 probe cases in the LF, CRLF, byte-order-mark and no-final-newline variants, editing one top-level
//! block through `basa page edit` leaves every byte outside that block's span identical (a group: outside the group's
//! span). Spans are the `range` of `page read --format blocks` (AGENT-API 4.2; FORMAT ENV-5); the probe pages carry an
//! `id:` already, so no lazy `id:` touches the frontmatter.

mod support;

use support::probes::{self, Case, Probe, REPLACEMENT};
use support::*;

fn check_case(probe: &Probe, case: &Case) -> Result<(), String> {
    let label = format!("{}-{}", probe.variant, case.id);
    let (v, cli) = probe.vault(&format!("bytes-{label}"));
    let (blocks, base) = probes::read_blocks_checked(&cli, &probe.bytes)?;
    let block = probes::block_for(&blocks, case)?;
    let markdown = block.markdown.replacen(&case.find, &case.replace, 1);

    let reply = probes::replace_block(&cli, &base, block, &markdown);
    if reply.outcome() != Some("applied") || reply.exit != Some(0) {
        return Err(format!(
            "case {} ({}): the edit was not applied: {}",
            case.id,
            case.name,
            reply.describe()
        ));
    }

    let old = &probe.bytes;
    let new = v.read_bytes(probes::PAGE);
    let (start, end) = block.range;
    let suffix = old.len() - end;
    if new.len() < start + suffix {
        return Err(format!(
            "case {} ({}): the file shrank below its untouched parts",
            case.id, case.name
        ));
    }
    if new[..start] != old[..start] {
        let at = (0..start).find(|&i| new[i] != old[i]).unwrap();
        return Err(format!(
            "case {} ({}): a byte before the block's span [{start}, {end}) changed at offset {at}",
            case.id, case.name
        ));
    }
    if new[new.len() - suffix..] != old[end..] {
        return Err(format!(
            "case {} ({}): the bytes after the block's span [{start}, {end}) changed",
            case.id, case.name
        ));
    }
    let middle = &new[start..new.len() - suffix];
    let middle_text = String::from_utf8_lossy(middle);
    if !middle_text.contains(REPLACEMENT) {
        return Err(format!(
            "case {} ({}): the edited span does not hold the edit: {middle_text:?}",
            case.id, case.name
        ));
    }
    if reply.revision() != Some(sha256_hex(&new).as_str()) {
        return Err(format!(
            "case {} ({}): the reply's revision is not the SHA-256 of the file: {}",
            case.id,
            case.name,
            reply.describe()
        ));
    }

    // The result still reads as the intended block sequence: same count and types, and every
    // block outside the edited unit has the Markdown it had.
    let (after, _) = probes::read_blocks_checked(&cli, &new)
        .map_err(|e| format!("case {} ({}): reading the result: {e}", case.id, case.name))?;
    if after.len() != blocks.len() {
        return Err(format!(
            "case {} ({}): {} blocks before the edit, {} after",
            case.id,
            case.name,
            blocks.len(),
            after.len()
        ));
    }
    for (b, a) in blocks.iter().zip(&after) {
        if b.range == block.range {
            continue; // the edited unit
        }
        if b.markdown != a.markdown || b.kind != a.kind {
            return Err(format!(
                "case {} ({}): block {} outside the edited span changed from {:?} to {:?}",
                case.id, case.name, b.index, b.markdown, a.markdown
            ));
        }
    }
    Ok(())
}

fn run_variant(variant: &str) {
    let probe = probes::load(variant);
    assert_eq!(probe.cases.len(), 50);
    let failures: Vec<String> = probe
        .cases
        .iter()
        .filter_map(|case| check_case(&probe, case).err())
        .collect();
    assert!(
        failures.is_empty(),
        "{} of {} cases of the {variant} variant failed:\n{}",
        failures.len(),
        probe.cases.len(),
        failures.join("\n")
    );
}

#[test]
fn one_block_edit_changes_only_that_block_lf() {
    run_variant("lf");
}

#[test]
fn one_block_edit_changes_only_that_block_crlf() {
    run_variant("crlf");
}

#[test]
fn one_block_edit_changes_only_that_block_bom() {
    run_variant("bom");
}

#[test]
fn one_block_edit_changes_only_that_block_no_final_newline() {
    run_variant("noeol");
}
