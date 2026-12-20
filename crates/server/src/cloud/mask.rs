//! Mask number-shaped identifiers before constructing any upstream payload.
use unicode_normalization::UnicodeNormalization;

fn separator(c: char) -> bool {
    c.is_whitespace() || "-‐‑‒–—―−.·/()[]+_".contains(c)
}

fn labeled(prefix: &str) -> bool {
    let value = prefix.trim_end_matches(|c: char| c.is_whitespace() || ":#=".contains(c));
    ["학번", "계좌", "계좌번호", "전화", "전화번호", "연락처"]
        .iter()
        .any(|label| value.ends_with(label))
}

fn hidden(c: char) -> bool {
    matches!(c, '\u{00ad}' | '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}'
        | '\u{2060}'..='\u{206f}' | '\u{feff}')
}

/// Treat long numeric sequences as sensitive even without a label. This
/// deliberately errs on the side of hiding dates and long unformatted amounts.
pub(super) fn redact(input: &str) -> String {
    let normalized: String = input.nfkc().filter(|c| !hidden(*c)).collect();
    let mut output = String::new();
    let mut copied = 0;
    let mut start = 0;
    let mut offset = 0;
    let mut digits = 0;
    for (i, c) in normalized.char_indices().chain([(normalized.len(), '\0')]) {
        if c.is_numeric() {
            if digits == 0 {
                start = i;
            }
            digits += 1;
            offset = i + c.len_utf8();
        } else if !separator(c) && digits > 0 {
            if digits >= 7 || (digits >= 4 && labeled(&normalized[..start])) {
                output.push_str(&normalized[copied..start]);
                output.push_str("[개인정보]");
                copied = offset;
            }
            digits = 0;
        }
    }
    output.push_str(&normalized[copied..]);
    output
}
