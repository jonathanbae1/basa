//! Pure editor decisions shared by the native and Wasm builds.

pub mod media;
pub mod menu;
pub mod slash;
pub mod turn;

#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub struct EditorError(pub String);

impl std::fmt::Display for EditorError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for EditorError {}

// ECMAScript WhiteSpace and LineTerminator, not Unicode's White_Space property.
fn js_whitespace(c: char) -> bool {
    matches!(c, '\t'..='\r' | ' ' | '\u{A0}' | '\u{1680}' | '\u{2000}'..='\u{200A}'
        | '\u{2028}' | '\u{2029}' | '\u{202F}' | '\u{205F}' | '\u{3000}' | '\u{FEFF}')
}
