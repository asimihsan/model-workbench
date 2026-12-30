use model_workbench::Diagnostic;
use model_workbench_protocol::review::verification::Disposition;

use crate::args;

pub(super) fn coverage(
    prose: &str,
    sha256: &str,
    count: usize,
) -> Result<Vec<Disposition>, Diagnostic> {
    let mut seen = vec![None; count];
    let mut inventory = false;
    let mut block = None;
    for line in prose.lines() {
        if let Some(active) = block {
            if block_finished(active, line) {
                block = None;
            }
            continue;
        }
        let Some(marker) = line.trim_end().strip_prefix("<!-- workbench-") else {
            block = block_start(line);
            continue;
        };
        let marker = marker
            .strip_suffix("-->")
            .ok_or_else(|| args::input("invalid Workbench review marker"))?
            .trim_end();
        if marker.contains("<!--") || marker.contains("-->") {
            return Err(args::input("a review marker must be one complete comment"));
        }
        if let Some(value) = marker.strip_prefix("inventory: ") {
            if inventory || value != sha256 {
                return Err(args::input("review inventory digest differs or repeats"));
            }
            inventory = true;
            continue;
        }
        if let Some(id) = marker.strip_prefix("pending: ") {
            return Err(args::input(format!(
                "review check {id} is pending a citation or explained omission"
            )));
        }
        let (id, disposition) = if let Some(id) = marker.strip_prefix("cite: ") {
            (id, Disposition::Cited)
        } else if let Some(omission) = marker.strip_prefix("omit: ") {
            let (id, reason) = omission
                .split_once(' ')
                .ok_or_else(|| args::input("review omission needs a reason"))?;
            if reason.trim().is_empty() {
                return Err(args::input("review omission needs a reason"));
            }
            (id, Disposition::Omitted)
        } else {
            return Err(args::input("unknown Workbench review marker"));
        };
        let position = id
            .parse::<usize>()
            .ok()
            .and_then(|id| id.checked_sub(1))
            .and_then(|index| seen.get_mut(index))
            .ok_or_else(|| args::input(format!("unknown review check {id:?}")))?;
        if position.replace(disposition).is_some() {
            return Err(args::input(format!(
                "review check {id} is accounted for twice"
            )));
        }
    }
    if !inventory {
        return Err(args::input("review omits the inventory digest"));
    }
    if let Some(index) = seen.iter().position(Option::is_none) {
        return Err(args::input(format!(
            "review does not account for check {}",
            index + 1
        )));
    }
    Ok(seen.into_iter().flatten().collect())
}

// A review marker is a top-level, single-line HTML comment, outside fenced examples.
fn fence_line(line: &str) -> Option<(u8, usize, bool)> {
    let content = line.trim_start_matches(' ');
    if line.len() - content.len() > 3 {
        return None;
    }
    let marker = *content.as_bytes().first()?;
    if marker != b'`' && marker != b'~' {
        return None;
    }
    let length = content.bytes().take_while(|&byte| byte == marker).count();
    let tail = &content[length..];
    (length >= 3 && (marker != b'`' || !tail.as_bytes().contains(&marker))).then_some((
        marker,
        length,
        tail.trim_matches([' ', '\t']).is_empty(),
    ))
}

#[derive(Clone, Copy)]
enum Block {
    Fence(u8, usize),
    RawUntil(&'static str),
    RawUntilBlank,
}

fn block_finished(block: Block, line: &str) -> bool {
    match block {
        Block::Fence(marker, minimum) => fence_line(line)
            .is_some_and(|(end, length, empty)| end == marker && length >= minimum && empty),
        Block::RawUntil(end) => line.to_ascii_lowercase().contains(end),
        Block::RawUntilBlank => line.trim_matches([' ', '\t']).is_empty(),
    }
}

fn block_start(line: &str) -> Option<Block> {
    if let Some((marker, length, _)) = fence_line(line) {
        return Some(Block::Fence(marker, length));
    }
    let html = line.trim_start();
    let after_bracket = html.as_bytes().strip_prefix(b"<")?.first().copied()?;
    // Comparisons and other plain text can begin with '<'.
    if !after_bracket.is_ascii_alphabetic() && !matches!(after_bracket, b'/' | b'!' | b'?') {
        return None;
    }
    let lower = html.to_ascii_lowercase();
    for (start, end) in [
        ("<!--", "-->"),
        ("<pre", "</pre>"),
        ("<script", "</script>"),
        ("<style", "</style>"),
        ("<textarea", "</textarea>"),
        ("<?", "?>"),
        ("<![cdata[", "]]>"),
    ] {
        if lower.starts_with(start) {
            return (!lower.contains(end)).then_some(Block::RawUntil(end));
        }
    }
    if html
        .as_bytes()
        .strip_prefix(b"<!")
        .and_then(|rest| rest.first())
        .is_some_and(u8::is_ascii_alphabetic)
    {
        return (!html.contains('>')).then_some(Block::RawUntil(">"));
    }
    Some(Block::RawUntilBlank)
}
