/// Mermaid reads `;` and `#` as syntax in message text, `<`/`>` as HTML, `%%{...}%%`
/// as a directive it strips from anywhere in the source, and a line break ends a
/// statement. Entity codes and spaces keep them literal.
pub(super) fn escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for ch in text.chars() {
        match ch {
            '#' => out.push_str("#35;"),
            '%' => out.push_str("#37;"),
            ';' => out.push_str("#59;"),
            '<' => out.push_str("#lt;"),
            '>' => out.push_str("#gt;"),
            '\n' | '\r' => out.push(' '),
            _ => out.push(ch),
        }
    }
    out
}

/// The front-matter title is YAML, where Mermaid decodes no entities.
pub(super) fn yaml_quoted(text: &str) -> String {
    text.replace('\\', "\\\\")
        .replace('"', "\\\"")
        .replace(['\n', '\r'], " ")
}

const NOTE_COLUMNS: usize = 50;

/// Wrap before escaping so entities cannot affect the visible width or split.
pub(super) fn note_text(lines: &[String]) -> String {
    let mut wrapped = Vec::new();
    for line in lines {
        let normalized = line.replace("\r\n", "\n").replace('\r', "\n");
        for paragraph in normalized.split('\n') {
            wrap_paragraph(paragraph, &mut wrapped);
        }
    }
    wrapped.join("<br/>")
}

fn wrap_paragraph(text: &str, wrapped: &mut Vec<String>) {
    let mut line = String::new();
    let mut width = 0;
    for word in text.split_whitespace() {
        let word_width = word.chars().count();
        if width != 0 && width + 1 + word_width > NOTE_COLUMNS {
            wrapped.push(escape(&line));
            line.clear();
            width = 0;
        }
        if width != 0 {
            line.push(' ');
            width += 1;
        }
        for ch in word.chars() {
            if width == NOTE_COLUMNS {
                wrapped.push(escape(&line));
                line.clear();
                width = 0;
            }
            line.push(ch);
            width += 1;
        }
    }
    wrapped.push(escape(&line));
}

#[cfg(test)]
mod tests {
    use super::{escape, note_text, yaml_quoted};

    #[test]
    fn escapes_mermaid_syntax_in_text() {
        assert_eq!(escape("a;b#c<d>e\nf"), "a#59;b#35;c#lt;d#gt;e f");
        assert_eq!(escape("%%{init}%%"), "#37;#37;{init}#37;#37;");
    }

    #[test]
    fn wraps_notes_before_escaping_and_preserves_explicit_breaks() {
        let raw = format!("{} words\r\n<b>;#%\rnext", "é".repeat(49));
        assert_eq!(
            note_text(&[raw]),
            format!(
                "{}<br/>words<br/>#lt;b#gt;#59;#35;#37;<br/>next",
                "é".repeat(49)
            )
        );
        assert_eq!(
            note_text(&["界".repeat(102)]),
            format!("{}<br/>{}<br/>界界", "界".repeat(50), "界".repeat(50)),
        );
        assert_eq!(
            note_text(&[format!("{}; extra", "x".repeat(49))]),
            format!("{}#59;<br/>extra", "x".repeat(49)),
        );
    }

    #[test]
    fn quotes_yaml_titles() {
        assert_eq!(yaml_quoted("a \"q\" \\ b\nc"), "a \\\"q\\\" \\\\ b c");
    }
}
