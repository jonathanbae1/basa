use std::{collections::BTreeSet, fmt::Write};

pub const TRASH_DIR: &str = ".trash";
/// The vault's own folder, at the root: what Basa keeps inside the vault besides pages and attachments.
pub const OWN_DIR: &str = ".basa";
pub const ATTACHMENTS_DIR: &str = "attachments";
pub const IMAGE_EXTENSIONS: &[&str] = &[
    "png", "jpg", "jpeg", "gif", "webp", "svg", "avif", "bmp", "ico",
];

pub fn dirname(path: &str) -> &str {
    path.rfind('/').map_or("", |slash| &path[..slash])
}

pub fn basename(path: &str) -> &str {
    let start = path.rfind('/').map_or(0, |slash| slash + 1);
    &path[start..]
}

fn extension_offset(path: &str) -> Option<usize> {
    let name = basename(path);
    let dot = name.rfind('.').filter(|&dot| dot != 0)?;
    Some(path.len() - name.len() + dot)
}

pub fn extension(path: &str) -> String {
    extension_offset(path).map_or_else(String::new, |dot| path[dot + 1..].to_lowercase())
}

pub fn strip_extension(path: &str) -> &str {
    &path[..extension_offset(path).unwrap_or(path.len())]
}

pub fn join_path(parts: &[&str]) -> String {
    let mut result = String::new();
    for part in parts.iter().filter(|part| !part.is_empty()) {
        if !result.is_empty() {
            result.push('/');
        }
        result.push_str(part);
    }
    result
}

pub fn is_page_file(path: &str) -> bool {
    path.as_bytes()
        .last_chunk::<3>()
        .is_some_and(|suffix| suffix.eq_ignore_ascii_case(b".md"))
        && !is_conflict_copy(path)
}

pub fn is_image_path(path: &str) -> bool {
    let Some(dot) = extension_offset(path) else {
        return false;
    };
    IMAGE_EXTENSIONS
        .iter()
        .any(|ext| path[dot + 1..].eq_ignore_ascii_case(ext))
}

pub fn is_hidden_path(path: &str) -> bool {
    path.split('/')
        .enumerate()
        .any(|(i, part)| part.starts_with('.') && !(i == 0 && part == TRASH_DIR))
}

pub fn is_in_trash(path: &str) -> bool {
    path.split('/').next() == Some(TRASH_DIR)
}

pub fn resolve_relative(from_dir: &str, href: &str) -> Option<String> {
    let mut stack = from_dir
        .split('/')
        .take(if from_dir.is_empty() { 0 } else { usize::MAX })
        .collect::<Vec<_>>();
    for part in href.split('/') {
        match part {
            "" | "." => (),
            ".." => {
                stack.pop()?;
            }
            _ => stack.push(part),
        }
    }
    Some(stack.join("/"))
}

pub fn relative_path(from_dir: &str, to: &str) -> String {
    if from_dir.is_empty() {
        return to.to_owned();
    }
    let mut source = from_dir.split('/').peekable();
    let mut dest = to.split('/').peekable();
    for _ in 0..to.bytes().filter(|&c| c == b'/').count() {
        if source.peek() != dest.peek() {
            break;
        }
        source.next();
        dest.next();
    }
    let mut path = "../".repeat(source.count());
    if let Some(first) = dest.next() {
        path.push_str(first);
        for part in dest {
            path.push('/');
            path.push_str(part);
        }
    }
    path
}

pub fn safe_file_name(title: &str, max_length: usize) -> String {
    let mut clean = String::new();
    let mut gap = false;
    for c in title.chars() {
        if c.is_whitespace() || c <= '\u{1f}' || "<>:\"/\\|?*#^[]".contains(c) {
            gap = !clean.is_empty();
        } else {
            if gap {
                clean.push(' ');
            }
            clean.push(c);
            gap = false;
        }
    }
    let mut units = 0;
    let clean = clean.trim_matches(['.', ' ']);
    let end = clean
        .char_indices()
        .find_map(|(index, c)| {
            units += c.len_utf16();
            (units > max_length).then_some(index)
        })
        .unwrap_or(clean.len());
    let stem = clean[..end].trim_end();
    let device = ["CON", "PRN", "AUX", "NUL"]
        .iter()
        .any(|s| stem.eq_ignore_ascii_case(s))
        || stem.as_bytes().last_chunk::<4>().is_some_and(|bytes| {
            stem.len() == 4
                && bytes[3].is_ascii_digit()
                && (bytes[..3].eq_ignore_ascii_case(b"COM")
                    || bytes[..3].eq_ignore_ascii_case(b"LPT"))
        });
    if stem.is_empty() || device {
        crate::model::UNTITLED.to_owned()
    } else {
        stem.to_owned()
    }
}

pub fn unique_name(name: &str, used: &mut BTreeSet<String>, separator: &str) -> String {
    if used.insert(name.to_lowercase()) {
        return name.to_owned();
    }
    for suffix in 2.. {
        let candidate = format!("{name}{separator}{suffix}");
        if used.insert(candidate.to_lowercase()) {
            return candidate;
        }
    }
    unreachable!()
}

pub fn encode_path_for_url(path: &str) -> String {
    let mut encoded = String::with_capacity(path.len());
    for byte in path.bytes() {
        if byte.is_ascii_alphanumeric() || b"/-_.!~*'()".contains(&byte) {
            encoded.push(char::from(byte));
        } else {
            write!(encoded, "%{byte:02X}").unwrap();
        }
    }
    encoded
}

fn digits(text: &str, len: usize) -> bool {
    text.len() == len && text.bytes().all(|b| b.is_ascii_digit())
}

pub fn is_conflict_copy(path: &str) -> bool {
    let Some((stem, suffix)) = basename(path)
        .strip_suffix(").md")
        .and_then(|s| s.rsplit_once(" (conflict "))
    else {
        return false;
    };
    let fields: Vec<_> = suffix.split(' ').collect();
    let [writer, date, time, rest @ ..] = fields.as_slice() else {
        return false;
    };
    !stem.is_empty()
        && !writer.is_empty()
        && writer
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"_-".contains(&b))
        && crate::daily::date_parts(date).is_some()
        && digits(time, 6)
        && (rest.is_empty() || matches!(rest, [n] if !n.is_empty() && digits(n, n.len())))
}

pub fn conflict_original(path: &str) -> Option<(String, &'static str)> {
    let name = basename(path).strip_suffix(".md")?;
    let (stem, app) = if let Some((stem, marker)) = name.rsplit_once(".sync-conflict-") {
        let mut fields = marker.split('-');
        let (date, time, token) = (fields.next()?, fields.next()?, fields.next()?);
        if !digits(date, 8)
            || !digits(time, 6)
            || token.len() != 7
            || !token
                .bytes()
                .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit())
            || fields.next().is_some()
        {
            return None;
        }
        (stem, "Syncthing")
    } else {
        let (stem, description) = name.strip_suffix(')')?.rsplit_once(" (")?;
        if description.starts_with(crate::legacy_layout::CONFLICT_COPY_MARKER) {
            (stem, crate::legacy_layout::CONFLICT_COPY_SOURCE)
        } else if description.contains("conflicted copy") {
            (stem, "your sync app")
        } else {
            return None;
        }
    };
    if stem.is_empty() {
        return None;
    }
    let prefix = &path[..path.len() - basename(path).len()];
    Some((format!("{prefix}{stem}.md"), app))
}
