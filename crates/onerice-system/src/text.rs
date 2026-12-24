use std::fmt::Write;

pub fn percent_encode(text: &str) -> String {
    let mut output = String::with_capacity(text.len());
    for byte in text.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'.' | b'_' | b'~') {
            output.push(char::from(byte));
        } else {
            let _ = write!(output, "%{byte:02X}");
        }
    }
    output
}

pub fn percent_decode(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut output = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        let decoded = (bytes[index] == b'%')
            .then(|| text.get(index + 1..index + 3))
            .flatten()
            .and_then(|digits| u8::from_str_radix(digits, 16).ok());
        output.push(decoded.unwrap_or(bytes[index]));
        index += if decoded.is_some() { 3 } else { 1 };
    }
    String::from_utf8_lossy(&output).into_owned()
}

pub fn clean_line(text: &str) -> String {
    let mut output = String::with_capacity(text.len());
    let mut characters = text.chars();
    while let Some(character) = characters.next() {
        if character == '\u{1b}' {
            if characters.next() == Some('[') {
                characters
                    .by_ref()
                    .find(|character| ('@'..='~').contains(character));
            }
        } else if character == '\t' {
            output.push(' ');
        } else if !character.is_control() {
            output.push(character);
        }
    }
    output.trim().to_owned()
}

pub fn strip_markup(text: &str) -> String {
    let mut output = String::with_capacity(text.len());
    let text = text.replace(['\n', '\r', '\t'], " ");
    let mut rest = text.as_str();
    while let Some(start) = rest.find('<') {
        output.push_str(&rest[..start]);
        rest = &rest[start..];
        let Some(end) = rest.find('>') else {
            break;
        };
        match &rest[1..end] {
            "p" | "ul" | "ol" => {}
            "/p" | "/ul" | "/ol" | "/li" | "br" | "br/" | "br /" => output.push('\n'),
            "li" => output.push_str("- "),
            tag if tag.starts_with(|character: char| character.is_ascii_alphabetic())
                || tag.starts_with('/') => {}
            _ => output.push_str(&rest[..=end]),
        }
        rest = &rest[end + 1..];
    }
    output.push_str(rest);
    let decoded = output
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&apos;", "'")
        .replace("&#39;", "'")
        .replace("&nbsp;", " ")
        .replace("&amp;", "&");
    let mut lines: Vec<String> = decoded
        .lines()
        .map(|line| line.split_whitespace().collect::<Vec<_>>().join(" "))
        .collect();
    lines.dedup_by(|next, previous| next.is_empty() && previous.is_empty());
    lines.join("\n").trim().to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn percent_encoding_round_trips() {
        assert_eq!(percent_encode("a b/ü&"), "a%20b%2F%C3%BC%26");
        assert_eq!(percent_decode("a%20b%2F%C3%BC%26"), "a b/ü&");
        assert_eq!(percent_decode("100%é%z"), "100%é%z");
    }

    #[test]
    fn markup_and_control_sequences_are_removed() {
        assert_eq!(
            strip_markup("<p>One\n  <b>two</b></p>\n<ul>\n<li>A &amp; B</li>\n<li>C</li></ul>"),
            "One two\n- A & B\n- C"
        );
        assert_eq!(strip_markup("1 < 2 and 3 > 2"), "1 < 2 and 3 > 2");
        assert_eq!(strip_markup("open <b"), "open <b");
        assert_eq!(
            clean_line("\u{1b}[1;32m==>\u{1b}[0m Building\r"),
            "==> Building"
        );
    }
}
