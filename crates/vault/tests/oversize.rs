mod support;
use basa_core::{envelope::MAX_PAGE_BYTES, report::ReadOnlyReason};
use basa_vault::session::PageRef;
#[test]
fn lim1_page_limit_plus_and_minus_one() {
    let temp = support::Temp::new("");
    for (name, size) in [
        ("above.md", MAX_PAGE_BYTES + 1),
        ("below.md", MAX_PAGE_BYTES - 1),
    ] {
        let mut bytes = vec![b'a'; size];
        bytes[size - 1] = b'\n';
        std::fs::write(temp.root.join(name), bytes).unwrap();
    }
    let vault = temp.open();
    for (name, reason) in [
        ("above.md", Some(ReadOnlyReason::OverLimit)),
        ("below.md", None),
    ] {
        let page = vault.read_page(&PageRef::Path(name.into())).unwrap();
        assert_eq!(page.read_only, reason, "{name} read-only reason differs");
    }
}
