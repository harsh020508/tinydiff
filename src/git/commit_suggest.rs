use std::path::Path;

use super::Repo;

fn is_doc(path: &str) -> bool {
    let lower = path.to_ascii_lowercase();
    lower.starts_with("docs/")
        || lower.starts_with("doc/")
        || lower.ends_with(".md")
        || lower.contains("changelog")
        || lower == "license"
}

fn is_test(path: &str) -> bool {
    let lower = path.to_ascii_lowercase();
    lower.starts_with("tests/")
        || lower.contains("test")
        || lower.contains("spec")
        || lower.ends_with("_test.rs")
}

fn fit_message(message: String) -> String {
    if message.chars().count() <= 59 {
        return message;
    }
    message
        .chars()
        .take(59)
        .collect::<String>()
        .trim_end()
        .to_string()
}

/// Deterministic, offline commit-message suggestion.
///
/// `paths = None` reads the staged diff; `Some(paths)` lets the stage-all
/// confirmation suggest from the files it is about to save.
pub fn suggest_commit_message(root: &Path, paths: Option<&[String]>) -> String {
    let staged;
    let selected: &[String] = match paths {
        Some(paths) => paths,
        None => {
            staged = Repo::open(root)
                .and_then(|repo| repo.staged_paths())
                .unwrap_or_default();
            &staged
        }
    };
    if selected.is_empty() {
        return "Update files".to_string();
    }
    let message = if selected.iter().all(|path| is_doc(path)) {
        "Update documentation".to_string()
    } else if selected.iter().all(|path| is_test(path)) {
        "Update tests".to_string()
    } else if selected.len() == 1 {
        let name = selected[0].rsplit('/').next().unwrap_or(&selected[0]);
        format!("Update {name}")
    } else {
        format!("Update {} files", selected.len())
    };
    fit_message(message)
}
