/// Decode Notion's permissive comma-separated records, preserving whitespace in nonblank rows.
pub fn parse_csv(text: &str) -> Vec<Vec<String>> {
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let mut chars = text.chars().peekable();
    let mut result = Vec::new();
    let (mut row, mut cell) = (Vec::new(), String::new());
    let mut quoted = false;
    fn finish(rows: &mut Vec<Vec<String>>, mut row: Vec<String>, cell: String) {
        row.push(cell);
        if row.iter().any(|s| !s.trim().is_empty()) {
            rows.push(row);
        }
    }
    while let Some(c) = chars.next() {
        match c {
            '"' if quoted && chars.next_if_eq(&'"').is_some() => cell.push('"'),
            '"' => quoted = !quoted,
            ',' if !quoted => row.push(std::mem::take(&mut cell)),
            '\r' | '\n' if !quoted => {
                if c == '\r' {
                    chars.next_if_eq(&'\n');
                }
                finish(
                    &mut result,
                    std::mem::take(&mut row),
                    std::mem::take(&mut cell),
                );
            }
            _ => cell.push(c),
        }
    }
    finish(&mut result, row, cell);
    result
}

#[cfg(test)]
mod tests {
    use super::parse_csv;

    #[test]
    fn mixed_line_endings_and_permissive_quote_boundaries() {
        let text =
            "\u{feff}a,b\r\n\"with\r\nnext\",\"has\"\"quote\"\r , \nlast,\r\"unclosed\nrecord";
        assert_eq!(
            parse_csv(text),
            [
                vec!["a", "b"],
                vec!["with\r\nnext", "has\"quote"],
                vec!["last", ""],
                vec!["unclosed\nrecord"]
            ]
        );
    }
}
