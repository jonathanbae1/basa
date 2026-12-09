//! A loss detector: every write carries a unique marker string, and afterwards the detector
//! says which markers are in the page, which survive only in a conflict copy and which are
//! gone. A marker in a conflict copy is recoverable; a gone marker is a lost update.

/// A marker that is never a prefix or a suffix of another: fixed-width sequence, closing `Z`,
/// and no character Markdown treats as syntax.
pub fn marker(writer: &str, kind: &str, seq: usize) -> String {
    assert!(
        writer.chars().all(|c| c.is_ascii_alphanumeric())
            && kind.chars().all(|c| c.is_ascii_alphanumeric()),
        "marker parts must be alphanumeric"
    );
    format!("MK-{writer}-{kind}-{seq:04}-Z")
}

#[derive(Debug, Default, PartialEq, Eq)]
pub struct LossReport {
    /// Markers found in the page text.
    pub in_page: Vec<String>,
    /// Markers found only in a conflict copy: both versions are on disk.
    pub in_copies: Vec<String>,
    /// Markers found nowhere: updates that were silently lost.
    pub lost: Vec<String>,
}

pub fn detect_loss(markers: &[String], page_text: &str, copies: &[String]) -> LossReport {
    let mut report = LossReport::default();
    for m in markers {
        if page_text.contains(m.as_str()) {
            report.in_page.push(m.clone());
        } else if copies.iter().any(|c| c.contains(m.as_str())) {
            report.in_copies.push(m.clone());
        } else {
            report.lost.push(m.clone());
        }
    }
    report
}

#[test]
fn markers_are_unique_and_never_prefixes() {
    let a = marker("wa", "d", 1);
    let b = marker("wa", "d", 10);
    assert!(!b.contains(&a) && !a.contains(&b));
}

#[test]
fn detector_separates_page_copy_and_lost() {
    let markers = vec![
        marker("wa", "d", 1),
        marker("wa", "d", 2),
        marker("wa", "d", 3),
    ];
    let page = format!("text {}", markers[0]);
    let copies = vec![format!("copy {}", markers[1])];
    let report = detect_loss(&markers, &page, &copies);
    assert_eq!(report.in_page, vec![markers[0].clone()]);
    assert_eq!(report.in_copies, vec![markers[1].clone()]);
    assert_eq!(report.lost, vec![markers[2].clone()]);
    let all = detect_loss(&markers, &markers.join(" "), &[]);
    assert!(all.lost.is_empty() && all.in_copies.is_empty());
}
