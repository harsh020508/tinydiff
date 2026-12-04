use super::{DiffLine, FileChange, FileStatus, Hunk, LineKind};

pub(super) fn is_binary(bytes: &[u8]) -> bool {
    bytes.iter().take(8192).any(|byte| *byte == 0)
}

/// Flag every parsed change whose raw diff section is not valid UTF-8: the
/// section was decoded lossily, so its patch can never be replayed byte-exact.
pub(super) fn mark_non_utf8(changes: &mut [FileChange], output: &[u8]) {
    let sections = split_sections(output);
    for (change, section) in changes.iter_mut().zip(sections) {
        change.non_utf8 = std::str::from_utf8(section).is_err();
    }
}

/// Raw `diff --git` sections of a diff output, in output order.
fn split_sections(output: &[u8]) -> Vec<&[u8]> {
    const MARKER: &[u8] = b"diff --git ";
    let mut starts: Vec<usize> = Vec::new();
    let mut position = 0usize;
    for line in output.split_inclusive(|byte| *byte == b'\n') {
        if line.starts_with(MARKER) {
            starts.push(position);
        }
        position += line.len();
    }
    let mut sections = Vec::with_capacity(starts.len());
    for (index, start) in starts.iter().enumerate() {
        let end = starts.get(index + 1).copied().unwrap_or(output.len());
        sections.push(&output[*start..end]);
    }
    sections
}

pub(super) fn split_lines(text: &str) -> Vec<&str> {
    if text.is_empty() {
        return Vec::new();
    }
    let mut lines: Vec<&str> = text.split('\n').collect();
    if text.ends_with('\n') {
        lines.pop();
    }
    lines
}

/// Parse `git diff` output into per-file changes.
pub(super) fn parse_diff(output: &str) -> Vec<FileChange> {
    let mut changes: Vec<FileChange> = Vec::new();
    let lines: Vec<&str> = output.split('\n').collect();
    let mut i = 0usize;

    while i < lines.len() {
        let line = lines[i];
        if !line.starts_with("diff --git ") {
            i += 1;
            continue;
        }
        // File header region until first hunk `@@`.
        let mut header: Vec<String> = vec![line.to_string()];
        let mut path: Option<String> = None;
        let mut old_path: Option<String> = None;
        let mut status = FileStatus::Modified;
        let mut note: Option<String> = None;
        let mut j = i + 1;
        while j < lines.len() && !lines[j].starts_with("@@ ") {
            let h = lines[j];
            header.push(h.to_string());
            if h.starts_with("new file mode") {
                status = FileStatus::Added;
            } else if h.starts_with("deleted file mode") {
                status = FileStatus::Deleted;
            } else if h.starts_with("rename from ") {
                old_path = Some(h.trim_start_matches("rename from ").to_string());
                status = FileStatus::Renamed;
            } else if h.starts_with("rename to ") {
                path = Some(h.trim_start_matches("rename to ").to_string());
            } else if h.starts_with("Binary files") || h.starts_with("GIT binary patch") {
                status = FileStatus::Binary;
                note = Some("binary file".to_string());
            } else if h.starts_with("--- ") {
                let p = h.trim_start_matches("--- ");
                if p != "/dev/null" {
                    old_path = Some(strip_prefix(p));
                }
            } else if h.starts_with("+++ ") {
                let p = h.trim_start_matches("+++ ");
                if p != "/dev/null" {
                    path = Some(strip_prefix(p));
                }
            }
            // Stop at next file.
            if h.starts_with("diff --git ") {
                break;
            }
            j += 1;
        }

        // `diff --git a/X b/Y` fallback names.
        if let Some(rest) = line.strip_prefix("diff --git ") {
            let mut parts = rest.splitn(2, ' ');
            let a = parts.next().unwrap_or("").to_string();
            let b = parts.next().unwrap_or("").to_string();
            if old_path.is_none() {
                old_path = Some(strip_prefix(&a));
            }
            if path.is_none() {
                path = Some(strip_prefix(&b));
            }
        }
        let path =
            path.unwrap_or_else(|| strip_prefix(old_path.clone().unwrap_or_default().as_str()));
        let old_path_field = if old_path.as_deref() == Some(path.as_str()) {
            Some(path.clone())
        } else {
            old_path
        };

        // Hunks.
        let mut hunks: Vec<Hunk> = Vec::new();
        let mut k = j;
        while k < lines.len() && lines[k].starts_with("@@ ") {
            let (hunk, next) = parse_hunk(&lines, k);
            hunks.push(hunk);
            k = next;
        }

        if status == FileStatus::Binary {
            // binary
        } else if hunks.is_empty() && status == FileStatus::Modified && note.is_none() {
            // No textual changes (mode-only); still listed.
        }

        changes.push(FileChange {
            path,
            old_path: old_path_field,
            status,
            header,
            hunks,
            note,
            non_utf8: false,
        });

        i = k.max(j).max(i + 1);
    }

    changes
}

fn strip_prefix(name: &str) -> String {
    let name = name.trim();
    let name = name
        .strip_prefix("a/")
        .or_else(|| name.strip_prefix("b/"))
        .unwrap_or(name);
    // Unquote git's C-style quoted paths minimally.
    name.trim_matches('"').to_string()
}

fn parse_hunk(lines: &[&str], start: usize) -> (Hunk, usize) {
    let header = lines[start];
    let (old_start, old_len, new_start, new_len, section) = parse_hunk_header(header);
    let mut old_lineno = old_start;
    let mut new_lineno = new_start;
    let mut diff_lines = Vec::new();
    let mut k = start + 1;
    while k < lines.len() {
        let line = lines[k];
        if line.starts_with("@@ ") || line.starts_with("diff --git ") {
            break;
        }
        let (tag, content) = line.split_at(line.chars().next().map(|c| c.len_utf8()).unwrap_or(0));
        match tag {
            "+" => {
                diff_lines.push(DiffLine {
                    kind: LineKind::Add,
                    old_lineno: None,
                    new_lineno: Some(new_lineno),
                    content: content.to_string(),
                    no_newline: false,
                });
                new_lineno += 1;
            }
            "-" => {
                diff_lines.push(DiffLine {
                    kind: LineKind::Remove,
                    old_lineno: Some(old_lineno),
                    new_lineno: None,
                    content: content.to_string(),
                    no_newline: false,
                });
                old_lineno += 1;
            }
            " " | "" => {
                diff_lines.push(DiffLine {
                    kind: LineKind::Context,
                    old_lineno: Some(old_lineno),
                    new_lineno: Some(new_lineno),
                    content: content.to_string(),
                    no_newline: false,
                });
                old_lineno += 1;
                new_lineno += 1;
            }
            "\\" => {
                // `\ No newline at end of file` applies to previous line.
                if let Some(last) = diff_lines.last_mut() {
                    last.no_newline = true;
                }
            }
            _ => break,
        }
        k += 1;
    }
    (
        Hunk {
            old_start,
            old_len,
            new_start,
            new_len,
            section,
            lines: diff_lines,
        },
        k,
    )
}

fn parse_hunk_header(header: &str) -> (u32, u32, u32, u32, String) {
    // `@@ -a,b +c,d @@ section`
    let mut old_start = 0;
    let mut old_len = 1;
    let mut new_start = 0;
    let mut new_len = 1;
    let mut section = String::new();
    let body = header.trim_start_matches("@@").trim();
    let mut rest = body;
    if let Some(end) = body.find("@@") {
        let section_part = body[end + 2..].trim();
        section = section_part.to_string();
        rest = body[..end].trim();
    }
    let mut parts = rest.split_whitespace();
    if let Some(old) = parts.next() {
        let old = old.trim_start_matches('-');
        let mut nums = old.splitn(2, ',');
        old_start = nums.next().and_then(|n| n.parse().ok()).unwrap_or(0);
        if let Some(len) = nums.next() {
            old_len = len.parse().unwrap_or(1);
        }
    }
    if let Some(new) = parts.next() {
        let new = new.trim_start_matches('+');
        let mut nums = new.splitn(2, ',');
        new_start = nums.next().and_then(|n| n.parse().ok()).unwrap_or(0);
        if let Some(len) = nums.next() {
            new_len = len.parse().unwrap_or(1);
        }
    }
    (old_start, old_len, new_start, new_len, section)
}
