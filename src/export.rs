//! Export a repository's diff scope as Markdown, unified patch, or JSON.

use clap::ValueEnum;
use serde::Serialize;

use crate::config::scope_key;
use crate::git::{FileChange, Hunk, LineKind, Repo, Scope};
use crate::patch::hunk_patch;
use crate::reviewed::{hunk_hash, ReviewedStore};

/// Output formats supported by `tinydiff export`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, ValueEnum)]
pub enum ExportFormat {
    Md,
    Patch,
    Json,
}

#[derive(Serialize)]
struct JsonExport<'a> {
    repo: String,
    scope: &'static str,
    counts: JsonCounts,
    files: Vec<JsonFile<'a>>,
}

#[derive(Serialize)]
struct JsonCounts {
    files: usize,
    added: usize,
    removed: usize,
}

#[derive(Serialize)]
struct JsonFile<'a> {
    path: &'a str,
    old_path: Option<&'a str>,
    status: &'static str,
    note: Option<&'a str>,
    hunks: Vec<JsonHunk<'a>>,
}

#[derive(Serialize)]
struct JsonHunk<'a> {
    header: String,
    start_line: u32,
    end_line: u32,
    reviewed: bool,
    lines: Vec<JsonLine<'a>>,
}

#[derive(Serialize)]
struct JsonLine<'a> {
    kind: &'static str,
    old_lineno: Option<u32>,
    new_lineno: Option<u32>,
    content: &'a str,
}

/// Render `changes` in `scope` for `repo` in the requested `format`.
pub fn render(repo: &Repo, scope: Scope, changes: &[FileChange], format: ExportFormat) -> String {
    let reviewed = ReviewedStore::load(repo.root());
    match format {
        ExportFormat::Md => render_markdown(scope, changes, &reviewed),
        ExportFormat::Patch => render_patch(changes),
        ExportFormat::Json => render_json(repo, scope, changes, &reviewed),
    }
}

fn diff_counts(changes: &[FileChange]) -> JsonCounts {
    let mut added = 0usize;
    let mut removed = 0usize;
    for file in changes {
        for hunk in &file.hunks {
            for line in &hunk.lines {
                match line.kind {
                    LineKind::Add => added += 1,
                    LineKind::Remove => removed += 1,
                    LineKind::Context => {}
                }
            }
        }
    }
    JsonCounts {
        files: changes.len(),
        added,
        removed,
    }
}

fn hunk_span(hunk: &Hunk) -> (u32, u32) {
    let start = hunk
        .lines
        .iter()
        .filter_map(|l| l.new_lineno.or(l.old_lineno))
        .min()
        .unwrap_or(hunk.new_start.max(1));
    let end = hunk
        .lines
        .iter()
        .filter_map(|l| l.new_lineno.or(l.old_lineno))
        .max()
        .unwrap_or(start);
    (start, end.max(start))
}

fn render_markdown(scope: Scope, changes: &[FileChange], reviewed: &ReviewedStore) -> String {
    let counts = diff_counts(changes);
    let mut out = format!(
        "## tinydiff export ({})\n\n{} file(s), +{} -{}\n",
        scope.label(),
        counts.files,
        counts.added,
        counts.removed
    );
    if changes.is_empty() {
        out.push_str("\n_No changes in this scope._\n");
        return out;
    }
    for change in changes {
        out.push_str(&format!("\n### {} {}", change.status.label(), change.path));
        if let Some(old) = &change.old_path {
            out.push_str(&format!(" (from {old})"));
        }
        out.push('\n');
        if let Some(note) = &change.note {
            out.push_str(&format!("\n> {note}\n"));
        }
        for hunk in &change.hunks {
            let (start, end) = hunk_span(hunk);
            let rev = reviewed.contains(&hunk_hash(&change.path, hunk));
            let badge = if rev { " [reviewed]" } else { "" };
            out.push_str(&format!(
                "\n@{}:{start}-{end}{badge}\n\n```diff\n",
                change.path
            ));
            out.push_str(&hunk.header());
            out.push('\n');
            for line in &hunk.lines {
                let sign = match line.kind {
                    LineKind::Add => '+',
                    LineKind::Remove => '-',
                    LineKind::Context => ' ',
                };
                out.push(sign);
                out.push_str(&line.content);
                out.push('\n');
            }
            out.push_str("```\n");
        }
    }
    out
}

fn render_patch(changes: &[FileChange]) -> String {
    let mut out = String::new();
    for change in changes {
        if change.hunks.is_empty() {
            continue;
        }
        for idx in 0..change.hunks.len() {
            if let Ok(patch) = hunk_patch(change, idx) {
                out.push_str(&patch);
                if !out.ends_with('\n') {
                    out.push('\n');
                }
            }
        }
    }
    out
}

fn render_json(
    repo: &Repo,
    scope: Scope,
    changes: &[FileChange],
    reviewed: &ReviewedStore,
) -> String {
    let payload = JsonExport {
        repo: repo.root().display().to_string(),
        scope: scope_key(scope),
        counts: diff_counts(changes),
        files: changes
            .iter()
            .map(|file| JsonFile {
                path: &file.path,
                old_path: file.old_path.as_deref(),
                status: file.status.label(),
                note: file.note.as_deref(),
                hunks: file
                    .hunks
                    .iter()
                    .map(|hunk| {
                        let (start_line, end_line) = hunk_span(hunk);
                        JsonHunk {
                            header: hunk.header(),
                            start_line,
                            end_line,
                            reviewed: reviewed.contains(&hunk_hash(&file.path, hunk)),
                            lines: hunk
                                .lines
                                .iter()
                                .map(|line| JsonLine {
                                    kind: match line.kind {
                                        LineKind::Add => "+",
                                        LineKind::Remove => "-",
                                        LineKind::Context => " ",
                                    },
                                    old_lineno: line.old_lineno,
                                    new_lineno: line.new_lineno,
                                    content: &line.content,
                                })
                                .collect(),
                        }
                    })
                    .collect(),
            })
            .collect(),
    };
    serde_json::to_string_pretty(&payload).unwrap_or_else(|_| "{}".to_string()) + "\n"
}
