//! Source coordinates for a parser failure, with a bounded excerpt.

pub(crate) fn at(source: &str, offset: usize, description: &str) -> String {
    let Some(before) = source.get(..offset) else {
        return description.to_owned();
    };
    let line = before.bytes().filter(|&byte| byte == b'\n').count() + 1;
    let prefix = before.rsplit('\n').next().unwrap_or("");
    let column = prefix.chars().count() + 1;
    let suffix = source[offset..].split('\n').next().unwrap_or("");
    let start = prefix
        .char_indices()
        .rev()
        .nth(47)
        .map_or(0, |(index, _)| index);
    let end = suffix
        .char_indices()
        .nth(48)
        .map_or(suffix.len(), |(index, _)| index);
    let leading = if start == 0 { "" } else { "…" };
    let trailing = if end == suffix.len() { "" } else { "…" };
    let excerpt: String = prefix[start..]
        .chars()
        .chain(suffix[..end].trim_end_matches('\r').chars())
        .map(|character| {
            if character.is_control() && character != '\t' {
                '�'
            } else {
                character
            }
        })
        .collect();
    format!("{description} at line {line}, column {column}\n  {leading}{excerpt}{trailing}")
}
