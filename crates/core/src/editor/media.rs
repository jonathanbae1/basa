use serde::{Deserialize, Serialize};

use super::js_whitespace;

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum PathMode {
    Any,
    DotPrefixed,
}

pub fn resolve_media_path(src: &str, page_path: Option<&str>, mode: PathMode) -> Option<String> {
    let src = src.trim_matches(js_whitespace);
    if mode == PathMode::DotPrefixed
        && !["./", ".\\", "../", "..\\"]
            .iter()
            .any(|prefix| src.starts_with(prefix))
    {
        return None;
    }
    if src.is_empty() || src.starts_with(['/', '\\']) || has_scheme(src) {
        return None;
    }
    let mut parts: Vec<_> = page_path
        .and_then(|page| page.rsplit_once('/'))
        .into_iter()
        .flat_map(|(folder, _)| folder.split('/'))
        .collect();
    for component in src.split(['/', '\\']) {
        match component {
            "" | "." => (),
            ".." => {
                parts.pop()?;
            }
            _ => parts.push(component),
        }
    }
    Some(parts.join("/"))
}

fn has_scheme(src: &str) -> bool {
    let Some((prefix, _)) = src.split_once(':') else {
        return false;
    };
    let mut bytes = prefix.bytes();
    bytes.next().is_some_and(|b| b.is_ascii_alphabetic())
        && bytes.all(|b| b.is_ascii_alphanumeric() || matches!(b, b'+' | b'.' | b'-'))
}

pub fn vault_file_url(path: &str) -> String {
    const PREFIX: &str = "basa://files/";
    const HEX: &[u8; 16] = b"0123456789ABCDEF";
    let mut url = String::with_capacity(PREFIX.len() + path.len());
    url.push_str(PREFIX);
    for b in path.bytes() {
        if b.is_ascii_alphanumeric() || b"/-_.!~*'()".contains(&b) {
            url.push(char::from(b));
        } else {
            url.push('%');
            url.push(char::from(HEX[usize::from(b >> 4)]));
            url.push(char::from(HEX[usize::from(b & 15)]));
        }
    }
    url
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum MediaKind {
    Audio,
    Video,
    Pdf,
    Html,
}

pub fn media_kind(name: &str) -> Option<MediaKind> {
    let (_, ext) = name.rsplit_once('.')?;
    for (kind, extensions) in [
        (
            MediaKind::Audio,
            &[
                "mp3", "m4a", "wav", "ogg", "oga", "flac", "aac", "opus", "weba",
            ][..],
        ),
        (MediaKind::Video, &["mp4", "m4v", "mov", "webm", "ogv"][..]),
        (MediaKind::Pdf, &["pdf"][..]),
        (MediaKind::Html, &["html", "htm"][..]),
    ] {
        if extensions
            .iter()
            .any(|candidate| ext.eq_ignore_ascii_case(candidate))
        {
            return Some(kind);
        }
    }
    None
}

fn strip_prefix_ascii<'a>(s: &'a str, prefix: &str) -> Option<&'a str> {
    s.get(..prefix.len())?
        .eq_ignore_ascii_case(prefix)
        .then(|| &s[prefix.len()..])
}

fn video_id(src: &str) -> Option<&str> {
    let id = src.get(..11)?;
    (id.bytes()
        .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-'))
        && matches!(
            src.as_bytes().get(11),
            None | Some(b'&' | b'?' | b'#' | b'/')
        ))
    .then_some(id)
}

pub fn youtube_id(src: &str) -> Option<String> {
    let tail =
        strip_prefix_ascii(src, "https://").or_else(|| strip_prefix_ascii(src, "http://"))?;
    let tail = strip_prefix_ascii(tail, "www.")
        .or_else(|| strip_prefix_ascii(tail, "m."))
        .unwrap_or(tail);
    if let Some(short) = strip_prefix_ascii(tail, "youtu.be/") {
        return video_id(short).map(str::to_owned);
    }
    let tail = strip_prefix_ascii(tail, "youtube.com/")?;
    if let Some(query) = strip_prefix_ascii(tail, "watch?") {
        // Only query parameters before the fragment count. Search backwards for the last valid id.
        let query = query.split_once('#').map_or(query, |(query, _)| query);
        return query
            .rsplit('&')
            .find_map(|part| video_id(strip_prefix_ascii(part, "v=")?))
            .map(str::to_owned);
    }
    ["shorts/", "embed/", "live/"]
        .into_iter()
        .find_map(|prefix| video_id(strip_prefix_ascii(tail, prefix)?))
        .map(str::to_owned)
}

#[cfg(test)]
mod tests;
