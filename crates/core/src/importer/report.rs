use crate::report::Report;

pub fn file_times_not_set(path: &str, cause: &str) -> Report {
    finding(
        "file_times_not_set",
        format!("{path}: the creation and edit times could not be set: {cause}"),
    )
}

pub(super) fn finding(code: &str, message: String) -> Report {
    Report::Other {
        code: code.into(),
        message,
    }
}

pub(super) fn skip(entry: &str, cause: &str) -> Report {
    Report::NotImported {
        entry: entry.into(),
        cause: cause.into(),
    }
}
