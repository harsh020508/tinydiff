use super::repo::{distill_git_error, friendly_stderr, Repo};
use super::{GitError, PushTarget, MAX_FILE_BYTES};

fn is_sensitive_env_path(path: &str, extra_patterns: &[String]) -> bool {
    crate::secrets::is_sensitive_filename(path, extra_patterns)
}

impl Repo {
    /// Staged file paths from `git diff --cached --name-status -z`.
    pub fn staged_paths(&self) -> Result<Vec<String>, GitError> {
        let out = self.git(&["diff", "--cached", "--name-status", "-z"])?;
        let fields: Vec<&str> = out.split('\0').filter(|field| !field.is_empty()).collect();
        let mut paths = Vec::new();
        let mut cursor = 0usize;
        while cursor < fields.len() {
            let status = fields[cursor].trim();
            cursor += 1;
            // Rename/copy records carry the old path first.
            if status.starts_with('R') || status.starts_with('C') {
                cursor += 1;
            }
            if let Some(path) = fields.get(cursor) {
                paths.push((*path).to_string());
                cursor += 1;
            }
        }
        Ok(paths)
    }

    /// Number of staged files.
    pub fn staged_file_count(&self) -> Result<usize, GitError> {
        Ok(self.staged_paths()?.len())
    }

    /// Stage every tracked and untracked change; returns the staged file count.
    pub fn stage_all(&self) -> Result<usize, GitError> {
        self.git(&["add", "-A"])?;
        self.staged_file_count()
    }

    /// Commit the current index; returns the short `HEAD` oid.
    pub fn commit_staged(&self, message: &str) -> Result<String, GitError> {
        if message.trim().is_empty() {
            return Err(GitError::Message("Commit message required".to_string()));
        }
        self.git(&["commit", "-m", message])?;
        Ok(self
            .git(&["rev-parse", "--short", "HEAD"])?
            .trim()
            .to_string())
    }

    /// Resolve the branch, remote and ahead count without contacting a remote.
    pub fn push_preview(&self) -> Result<PushTarget, GitError> {
        let branch = match self.git(&["symbolic-ref", "--quiet", "--short", "HEAD"]) {
            Ok(value) => value.trim().to_string(),
            Err(_) => {
                return Err(GitError::Message(
                    "Detached HEAD — switch to a branch first".to_string(),
                ))
            }
        };
        if branch.is_empty() {
            return Err(GitError::Message(
                "Detached HEAD — switch to a branch first".to_string(),
            ));
        }

        if let Ok(upstream) =
            self.git(&["rev-parse", "--abbrev-ref", "--symbolic-full-name", "@{u}"])
        {
            let upstream = upstream.trim();
            let remote = upstream
                .split_once('/')
                .map(|(remote, _)| remote)
                .unwrap_or("origin")
                .to_string();
            let ahead = self
                .git(&["rev-list", "--count", "@{u}..HEAD"])?
                .trim()
                .parse()
                .unwrap_or(0);
            return Ok(PushTarget {
                remote,
                branch,
                ahead,
                is_new: false,
            });
        }

        let remotes_out = self.git(&["remote"])?;
        let remotes: Vec<&str> = remotes_out
            .lines()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .collect();
        let key = format!("branch.{branch}.remote");
        let configured = self
            .git(&["config", "--get", key.as_str()])
            .ok()
            .map(|value| value.trim().to_string())
            .filter(|value| !value.is_empty());
        let remote = configured
            .filter(|value| remotes.iter().any(|remote| remote == value))
            .or_else(|| {
                if remotes.contains(&"origin") {
                    Some("origin".to_string())
                } else {
                    remotes.first().map(|remote| (*remote).to_string())
                }
            })
            .ok_or_else(|| {
                GitError::Message("No remote configured — add origin first".to_string())
            })?;
        let ahead = if self.head_oid()?.is_some() {
            self.git(&["rev-list", "--count", "HEAD"])?
                .trim()
                .parse()
                .unwrap_or(0)
        } else {
            0
        };
        Ok(PushTarget {
            remote,
            branch,
            ahead,
            is_new: true,
        })
    }

    /// Push the current branch without `--force`.
    ///
    /// When Push Lock is ON this mints a one-time nonce, passes
    /// `TINYDIFF_PUSH_TOKEN` only to this child, and removes the allow file via
    /// a drop guard on success, failure and panic.
    pub fn push_current(&self) -> Result<String, GitError> {
        let target = self.push_preview()?;
        let refspec = format!("HEAD:refs/heads/{}", target.branch);
        let token = crate::push_lock::begin_owned_push(self.root())
            .map_err(|error| GitError::Message(format!("Push Lock: {error}")))?;
        let mut command = self.command(&["push", "--porcelain", &target.remote, &refspec]);
        if let Some(token) = &token {
            command.env(crate::push_lock::TOKEN_ENV, token.nonce());
        }
        let output = command.output().map_err(GitError::Spawn)?;
        // Drop before evaluating the result: no code path may leak the file.
        drop(token);
        if !output.status.success() {
            return Err(GitError::Message(friendly_stderr(
                &String::from_utf8_lossy(&output.stderr),
            )));
        }
        Ok(format!("Pushed to {}", target.label()))
    }

    /// Currently checked-out branch name, or `None` when `HEAD` is detached.
    pub fn current_branch(&self) -> Result<Option<String>, GitError> {
        match self.git(&["symbolic-ref", "--quiet", "--short", "HEAD"]) {
            Ok(name) => {
                let trimmed = name.trim().to_string();
                Ok(if trimmed.is_empty() {
                    None
                } else {
                    Some(trimmed)
                })
            }
            Err(_) => Ok(None),
        }
    }

    /// Sorted list of local branch names under `refs/heads/`.
    pub fn list_local_branches(&self) -> Result<Vec<String>, GitError> {
        let out = self.git(&["for-each-ref", "--format=%(refname:short)", "refs/heads/"])?;
        let mut branches: Vec<String> = out
            .lines()
            .map(str::trim)
            .filter(|line| !line.is_empty())
            .map(ToString::to_string)
            .collect();
        branches.sort();
        branches.dedup();
        Ok(branches)
    }

    /// Safely switch to `target` without discarding local edits.
    pub fn switch_branch(&self, target: &str, carry_changes: bool) -> Result<String, GitError> {
        let trimmed = target.trim();
        if trimmed.is_empty() {
            return Err(GitError::Message("Branch name cannot be empty".to_string()));
        }
        if self.current_branch()?.as_deref() == Some(trimmed) {
            return Err(GitError::Message(format!("Already on {trimmed}")));
        }
        let args = if carry_changes {
            vec!["switch", "--merge", trimmed]
        } else {
            vec!["switch", trimmed]
        };
        match self.git(&args) {
            Ok(_) => Ok(format!("Switched to {trimmed}")),
            Err(err) => Err(distill_git_error(err)),
        }
    }

    /// Return `true` when `path` is matched by `.gitignore` rules (`--no-index`).
    pub fn is_path_ignored(&self, path: &str) -> Result<bool, GitError> {
        let output = self
            .command(&["check-ignore", "-q", "--no-index", "--", path])
            .output()
            .map_err(GitError::Spawn)?;
        match output.status.code() {
            Some(0) => Ok(true),
            Some(1) => Ok(false),
            _ => Err(GitError::Git {
                args: vec![
                    "check-ignore".into(),
                    "-q".into(),
                    "--no-index".into(),
                    "--".into(),
                    path.into(),
                ],
                stderr: String::from_utf8_lossy(&output.stderr).into_owned(),
            }),
        }
    }

    /// Working-tree `.env`-style paths that are NOT ignored by Git (excluding templates).
    pub fn find_unignored_env_paths(&self) -> Result<Vec<String>, GitError> {
        self.find_unignored_env_paths_with(&[])
    }

    /// Working-tree sensitive paths matching `.env*` or `extra_patterns`, not ignored by Git.
    pub fn find_unignored_env_paths_with(
        &self,
        extra_patterns: &[String],
    ) -> Result<Vec<String>, GitError> {
        let tracked = self.git(&["diff", "--name-only", "-z"])?;
        let untracked = self.git(&["ls-files", "--others", "--exclude-standard", "-z"])?;
        let mut candidates: Vec<String> = tracked
            .split('\0')
            .chain(untracked.split('\0'))
            .map(str::trim)
            .filter(|path| !path.is_empty() && is_sensitive_env_path(path, extra_patterns))
            .map(ToString::to_string)
            .collect();
        self.filter_unignored_paths(&mut candidates)?;
        Ok(candidates)
    }

    /// Staged `.env`-style paths in the index that are NOT ignored by Git.
    pub fn find_staged_unignored_env_paths(&self) -> Result<Vec<String>, GitError> {
        self.find_staged_unignored_env_paths_with(&[])
    }

    /// Staged sensitive paths matching `.env*` or `extra_patterns`, not ignored by Git.
    pub fn find_staged_unignored_env_paths_with(
        &self,
        extra_patterns: &[String],
    ) -> Result<Vec<String>, GitError> {
        let staged = self.git(&["diff", "--cached", "--name-only", "-z"])?;
        let mut candidates: Vec<String> = staged
            .split('\0')
            .map(str::trim)
            .filter(|path| !path.is_empty() && is_sensitive_env_path(path, extra_patterns))
            .map(ToString::to_string)
            .collect();
        self.filter_unignored_paths(&mut candidates)?;
        Ok(candidates)
    }

    /// Working-tree sensitive files and added-line secret findings (offline).
    pub fn find_unstaged_secret_findings(
        &self,
        extra_patterns: &[String],
    ) -> Result<Vec<String>, GitError> {
        let mut findings = self.find_unignored_env_paths_with(extra_patterns)?;
        let diff = self.raw_diff_for_secrets(false)?;
        self.collect_diff_secret_findings(&diff, &mut findings);
        let untracked = self.git(&["ls-files", "--others", "--exclude-standard", "-z"])?;
        for rel in untracked
            .split('\0')
            .map(str::trim)
            .filter(|p| !p.is_empty())
        {
            let full = self.root.join(rel);
            let Ok(meta) = std::fs::metadata(&full) else {
                continue;
            };
            if meta.len() > MAX_FILE_BYTES {
                continue;
            }
            let Ok(text) = std::fs::read_to_string(&full) else {
                continue;
            };
            for line in text.lines() {
                if let Some(kind) = crate::secrets::scan_text_for_secret(line) {
                    let label = format!("{kind} in {rel}");
                    if !findings.contains(&label) {
                        findings.push(label);
                    }
                    break;
                }
            }
        }
        Ok(findings)
    }

    /// Staged sensitive files and added-line secret findings (offline).
    pub fn find_staged_secret_findings(
        &self,
        extra_patterns: &[String],
    ) -> Result<Vec<String>, GitError> {
        let mut findings = self.find_staged_unignored_env_paths_with(extra_patterns)?;
        let diff = self.raw_diff_for_secrets(true)?;
        self.collect_diff_secret_findings(&diff, &mut findings);
        Ok(findings)
    }

    fn raw_diff_for_secrets(&self, cached: bool) -> Result<String, GitError> {
        let mut args = vec!["diff", "--no-color", "--no-ext-diff", "-U0"];
        args.extend_from_slice(&crate::gitcmd::DIFF_OPTIONS);
        if cached {
            args.push("--cached");
        }
        self.git(&args)
    }

    fn collect_diff_secret_findings(&self, diff: &str, findings: &mut Vec<String>) {
        for hit in crate::secrets::scan_diff_for_secrets(diff) {
            if !self.is_path_ignored(&hit.path).unwrap_or(false) {
                let label = format!("{} in {}", hit.kind, hit.path);
                if !findings.contains(&label) {
                    findings.push(label);
                }
            }
        }
    }

    fn filter_unignored_paths(&self, candidates: &mut Vec<String>) -> Result<(), GitError> {
        candidates.sort();
        candidates.dedup();
        let mut unignored = Vec::with_capacity(candidates.len());
        for path in candidates.iter() {
            if !self.is_path_ignored(path)? {
                unignored.push(path.clone());
            }
        }
        *candidates = unignored;
        Ok(())
    }
}
