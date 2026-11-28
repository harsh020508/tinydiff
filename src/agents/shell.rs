//! Shell prompt hooks (bash, zsh, fish, PowerShell) and a tmux
//! `pane-focus-in` hook, all as fenced blocks that signal in the background.
//!
//! Blocks are delimited by `# >>> tinydiff shell hook >>>` and
//! `# <<< tinydiff shell hook <<<`, so re-running setup rewrites the region
//! instead of appending and uninstall removes exactly the managed lines.

use std::fs;
use std::path::{Path, PathBuf};

use super::{
    AdapterContext, AgentAdapter, AgentError, InstallReport, StdoutProtocol, VerifyStatus,
};

pub const START: &str = "# >>> tinydiff shell hook >>>";
pub const END: &str = "# <<< tinydiff shell hook <<<";

const POSIX: &str = r#"# >>> tinydiff shell hook >>>
_tinydiff_signal() {
  command -v tinydiff >/dev/null 2>&1 || return 0
  ( tinydiff signal --agent shell --event cwd </dev/null >/dev/null 2>&1 & )
}
case ";${PROMPT_COMMAND:-};" in
  *";_tinydiff_signal;"*) ;;
  *) PROMPT_COMMAND="_tinydiff_signal${PROMPT_COMMAND:+;$PROMPT_COMMAND}" ;;
esac

_tinydiff_launch() {
  command -v tinydiff >/dev/null 2>&1 || return 0
  local agent="$1"
  shift
  local cwd="$PWD"
  for arg in "$@"; do
    if [ -d "$arg" ]; then
      cwd="$(cd "$arg" && pwd)"
      break
    fi
  done
  ( cd "$cwd" && tinydiff signal --agent "$agent" --event launch </dev/null >/dev/null 2>&1 & )
}

opencode() { _tinydiff_launch opencode "$@"; command opencode "$@"; }
claude() { _tinydiff_launch claude "$@"; command claude "$@"; }
codex() { _tinydiff_launch codex "$@"; command codex "$@"; }
gemini() { _tinydiff_launch gemini "$@"; command gemini "$@"; }
qwen() { _tinydiff_launch qwen "$@"; command qwen "$@"; }
copilot() { _tinydiff_launch copilot "$@"; command copilot "$@"; }
cursor-agent() { _tinydiff_launch cursor "$@"; command cursor-agent "$@"; }
droid() { _tinydiff_launch droid "$@"; command droid "$@"; }
cline() { _tinydiff_launch cline "$@"; command cline "$@"; }
aider() { _tinydiff_launch aider "$@"; command aider "$@"; }
amp() { _tinydiff_launch amp "$@"; command amp "$@"; }
goose() { _tinydiff_launch goose "$@"; command goose "$@"; }
crush() { _tinydiff_launch crush "$@"; command crush "$@"; }
kiro() { _tinydiff_launch kiro "$@"; command kiro "$@"; }
# <<< tinydiff shell hook <<<
"#;

const ZSH: &str = r#"# >>> tinydiff shell hook >>>
_tinydiff_signal() {
  command -v tinydiff >/dev/null 2>&1 || return 0
  ( tinydiff signal --agent shell --event cwd </dev/null >/dev/null 2>&1 & )
}
autoload -Uz add-zsh-hook 2>/dev/null && add-zsh-hook precmd _tinydiff_signal 2>/dev/null

_tinydiff_launch() {
  command -v tinydiff >/dev/null 2>&1 || return 0
  local agent="$1"
  shift
  local cwd="$PWD"
  for arg in "$@"; do
    if [ -d "$arg" ]; then
      cwd="$(cd "$arg" && pwd)"
      break
    fi
  done
  ( cd "$cwd" && tinydiff signal --agent "$agent" --event launch </dev/null >/dev/null 2>&1 & )
}

opencode() { _tinydiff_launch opencode "$@"; command opencode "$@"; }
claude() { _tinydiff_launch claude "$@"; command claude "$@"; }
codex() { _tinydiff_launch codex "$@"; command codex "$@"; }
gemini() { _tinydiff_launch gemini "$@"; command gemini "$@"; }
qwen() { _tinydiff_launch qwen "$@"; command qwen "$@"; }
copilot() { _tinydiff_launch copilot "$@"; command copilot "$@"; }
cursor-agent() { _tinydiff_launch cursor "$@"; command cursor-agent "$@"; }
droid() { _tinydiff_launch droid "$@"; command droid "$@"; }
cline() { _tinydiff_launch cline "$@"; command cline "$@"; }
aider() { _tinydiff_launch aider "$@"; command aider "$@"; }
amp() { _tinydiff_launch amp "$@"; command amp "$@"; }
goose() { _tinydiff_launch goose "$@"; command goose "$@"; }
crush() { _tinydiff_launch crush "$@"; command crush "$@"; }
kiro() { _tinydiff_launch kiro "$@"; command kiro "$@"; }
# <<< tinydiff shell hook <<<
"#;

const FISH: &str = r#"# >>> tinydiff shell hook >>>
function _tinydiff_signal --on-event fish_prompt
    command -q tinydiff; or return 0
    tinydiff signal --agent shell --event cwd </dev/null >/dev/null 2>&1 &
end
# <<< tinydiff shell hook <<<
"#;

// Windows Terminal opens PowerShell at the profile directory, not in the repo
// the user `cd`s into, so the hook has to run on every prompt change. It wraps
// the existing prompt function instead of loading once, keeps the user's own
// prompt output, and detaches the signal so the prompt never waits on it.
const POWERSHELL: &str = r#"# >>> tinydiff shell hook >>>
if (-not (Get-Variable -Name TinydiffOriginalPrompt -Scope Global -ErrorAction SilentlyContinue)) {
    $global:TinydiffLastLocation = $null
    $global:TinydiffOriginalPrompt = $null
    $current = $function:prompt
    if ($current -and ($current.ToString() -notmatch 'Invoke-TinydiffSignal')) {
        $global:TinydiffOriginalPrompt = $current
    }
}
function global:Invoke-TinydiffSignal {
    $exe = Get-Command tinydiff -CommandType Application -ErrorAction SilentlyContinue | Select-Object -First 1
    if (-not $exe) { return }
    try {
        $start = New-Object System.Diagnostics.ProcessStartInfo
        $start.FileName = $exe.Source
        $start.Arguments = 'signal --agent shell --event cwd'
        $start.UseShellExecute = $false
        $start.CreateNoWindow = $true
        $start.WorkingDirectory = $PWD.ProviderPath
        $null = [System.Diagnostics.Process]::Start($start)
    } catch { }
}
function global:Invoke-TinydiffLaunch {
    param([string]$Agent, [string[]]$Arguments)
    $exe = Get-Command tinydiff -CommandType Application -ErrorAction SilentlyContinue | Select-Object -First 1
    if (-not $exe) { return }
    $cwd = $PWD.ProviderPath
    foreach ($arg in $Arguments) {
        if (Test-Path -PathType Container $arg 2>$null) {
            $cwd = (Resolve-Path $arg).ProviderPath
            break
        }
    }
    try {
        $start = New-Object System.Diagnostics.ProcessStartInfo
        $start.FileName = $exe.Source
        $start.Arguments = "signal --agent $Agent --event launch"
        $start.UseShellExecute = $false
        $start.CreateNoWindow = $true
        $start.WorkingDirectory = $cwd
        $null = [System.Diagnostics.Process]::Start($start)
    } catch { }
}
function global:prompt {
    try {
        $here = $PWD.ProviderPath
        if ($here -ne $global:TinydiffLastLocation) {
            $global:TinydiffLastLocation = $here
            Invoke-TinydiffSignal
        }
    } catch { }
    if ($global:TinydiffOriginalPrompt) { & $global:TinydiffOriginalPrompt }
    else { "PS $($executionContext.SessionState.Path.CurrentLocation)$('>' * ($nestedPromptLevel + 1)) " }
}

function global:opencode { Invoke-TinydiffLaunch opencode $args; & (Get-Command opencode -CommandType Application | Select-Object -First 1) @args }
function global:claude { Invoke-TinydiffLaunch claude $args; & (Get-Command claude -CommandType Application | Select-Object -First 1) @args }
function global:codex { Invoke-TinydiffLaunch codex $args; & (Get-Command codex -CommandType Application | Select-Object -First 1) @args }
function global:gemini { Invoke-TinydiffLaunch gemini $args; & (Get-Command gemini -CommandType Application | Select-Object -First 1) @args }
function global:qwen { Invoke-TinydiffLaunch qwen $args; & (Get-Command qwen -CommandType Application | Select-Object -First 1) @args }
function global:copilot { Invoke-TinydiffLaunch copilot $args; & (Get-Command copilot -CommandType Application | Select-Object -First 1) @args }
function global:cursor-agent { Invoke-TinydiffLaunch cursor $args; & (Get-Command cursor-agent -CommandType Application | Select-Object -First 1) @args }
function global:droid { Invoke-TinydiffLaunch droid $args; & (Get-Command droid -CommandType Application | Select-Object -First 1) @args }
function global:cline { Invoke-TinydiffLaunch cline $args; & (Get-Command cline -CommandType Application | Select-Object -First 1) @args }
function global:aider { Invoke-TinydiffLaunch aider $args; & (Get-Command aider -CommandType Application | Select-Object -First 1) @args }
function global:amp { Invoke-TinydiffLaunch amp $args; & (Get-Command amp -CommandType Application | Select-Object -First 1) @args }
function global:goose { Invoke-TinydiffLaunch goose $args; & (Get-Command goose -CommandType Application | Select-Object -First 1) @args }
function global:crush { Invoke-TinydiffLaunch crush $args; & (Get-Command crush -CommandType Application | Select-Object -First 1) @args }
function global:kiro { Invoke-TinydiffLaunch kiro $args; & (Get-Command kiro -CommandType Application | Select-Object -First 1) @args }
# <<< tinydiff shell hook <<<
"#;

const TMUX: &str = r#"# >>> tinydiff shell hook >>>
set-hook -g pane-focus-in 'run-shell -b "tinydiff signal --agent shell --event cwd"'
# <<< tinydiff shell hook <<<
"#;

pub struct Shell;

/// PowerShell hosts every profile in `Documents`, which OneDrive can redirect.
/// All of them live under the home directory, so setup never writes outside it.
fn powershell_profiles(ctx: &AdapterContext) -> Vec<(PathBuf, &'static str)> {
    let mut entries = Vec::new();
    for root in ["Documents", "OneDrive/Documents"] {
        entries.push((
            ctx.path(&format!(
                "{root}/WindowsPowerShell/Microsoft.PowerShell_profile.ps1"
            )),
            POWERSHELL,
        ));
        entries.push((
            ctx.path(&format!(
                "{root}/PowerShell/Microsoft.PowerShell_profile.ps1"
            )),
            POWERSHELL,
        ));
    }
    entries.push((ctx.path(".config/powershell/profile.ps1"), POWERSHELL));
    entries
}

fn candidates(ctx: &AdapterContext) -> Vec<(PathBuf, &'static str)> {
    let mut entries = vec![
        (ctx.path(".zshrc"), ZSH),
        (ctx.path(".bashrc"), POSIX),
        (ctx.path(".profile"), POSIX),
        (ctx.path(".config/fish/config.fish"), FISH),
    ];
    entries.extend(powershell_profiles(ctx));
    entries.push((ctx.path(".tmux.conf"), TMUX));
    entries
}

fn upsert(text: &str, block: &str) -> String {
    if let (Some(start), Some(end)) = (text.find(START), text.find(END)) {
        let end = end + END.len();
        let mut result = text[..start].to_string();
        result.push_str(block);
        let rest = &text[end..];
        let rest = rest.strip_prefix('\n').unwrap_or(rest);
        result.push_str(rest);
        result
    } else {
        let mut result = text.to_string();
        if !result.is_empty() && !result.ends_with('\n') {
            result.push('\n');
        }
        result.push_str(block);
        result
    }
}

fn strip(text: &str) -> Option<String> {
    let start = text.find(START)?;
    let end = text.find(END)? + END.len();
    let mut result = text[..start].to_string();
    let rest = &text[end..];
    let rest = rest.strip_prefix('\n').unwrap_or(rest);
    result.push_str(rest);
    Some(result)
}

fn read(path: &Path) -> String {
    fs::read_to_string(path).unwrap_or_default()
}

impl AgentAdapter for Shell {
    fn id(&self) -> &'static str {
        "shell"
    }

    fn display_name(&self) -> &'static str {
        "Shell + tmux"
    }

    fn detect(&self, ctx: &AdapterContext) -> bool {
        candidates(ctx).iter().any(|(path, _)| path.exists())
    }

    fn stdout_protocol(&self) -> StdoutProtocol {
        StdoutProtocol::Empty
    }

    fn install(&self, ctx: &AdapterContext) -> Result<InstallReport, AgentError> {
        let mut targets: Vec<(PathBuf, &'static str)> = candidates(ctx)
            .into_iter()
            .filter(|(path, _)| path.exists())
            .collect();
        if targets.is_empty() {
            // No rc file yet: use the first PowerShell profile whose directory
            // exists (that is the host this machine actually loads), else the
            // platform default.
            let fallback = powershell_profiles(ctx)
                .into_iter()
                .find(|(path, _)| path.parent().is_some_and(Path::exists))
                .unwrap_or_else(|| {
                    if cfg!(windows) {
                        (
                            ctx.path("Documents/PowerShell/Microsoft.PowerShell_profile.ps1"),
                            POWERSHELL,
                        )
                    } else {
                        (ctx.path(".bashrc"), POSIX)
                    }
                });
            targets.push(fallback);
        }
        let mut files = Vec::new();
        let mut changed = false;
        for (path, block) in targets {
            let text = read(&path);
            let next = upsert(&text, block);
            if next != text {
                crate::session::write_atomic(&path, next.as_bytes())?;
                changed = true;
            }
            files.push(path);
        }
        Ok(InstallReport {
            id: self.id(),
            files,
            changed,
            note: None,
        })
    }

    fn uninstall(&self, ctx: &AdapterContext) -> Result<bool, AgentError> {
        let mut changed = false;
        for (path, _) in candidates(ctx) {
            let text = read(&path);
            if let Some(next) = strip(&text) {
                crate::session::write_atomic(&path, next.as_bytes())?;
                changed = true;
            }
        }
        Ok(changed)
    }

    fn verify(&self, ctx: &AdapterContext) -> VerifyStatus {
        for (path, _) in candidates(ctx) {
            if read(&path).contains(START) {
                return VerifyStatus::Installed { path };
            }
        }
        VerifyStatus::Missing
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blocks_are_rewritten_in_place_and_preserve_neighbours() {
        let original = "export PATH=/bin\nalias gs='git status'\n";
        let once = upsert(original, POSIX);
        assert!(once.starts_with("export PATH=/bin\n"));
        assert!(once.contains("alias gs='git status'"));
        assert_eq!(once.matches(START).count(), 1);

        let twice = upsert(&once, POSIX);
        assert_eq!(once, twice, "re-running setup must not duplicate");

        let stripped = strip(&once).expect("managed block");
        assert!(stripped.contains("alias gs='git status'"));
        assert!(!stripped.contains(START));
    }

    #[test]
    fn every_block_is_fenced_and_backgrounded() {
        for block in [POSIX, ZSH, FISH, POWERSHELL, TMUX] {
            assert!(block.starts_with(START));
            assert!(block.trim_end().ends_with(END));
        }
        assert!(POSIX.contains("& )"));
        assert!(ZSH.contains("add-zsh-hook"));
        assert!(FISH.contains("--on-event fish_prompt"));
        assert!(TMUX.contains("pane-focus-in"));
    }

    #[test]
    fn agent_wrappers_pass_through_to_real_binary() {
        // POSIX/Bash/Zsh use `command <agent>` to avoid recursion
        assert!(POSIX.contains("opencode() { _tinydiff_launch opencode"));
        assert!(POSIX.contains("command opencode \"$@\""));
        assert!(POSIX.contains("claude() { _tinydiff_launch claude"));
        assert!(POSIX.contains("command claude \"$@\""));
        assert!(POSIX.contains("codex() { _tinydiff_launch codex"));
        assert!(POSIX.contains("gemini() { _tinydiff_launch gemini"));
        assert!(POSIX.contains("copilot() { _tinydiff_launch copilot"));
        assert!(POSIX.contains("cursor-agent() { _tinydiff_launch cursor"));
        assert!(POSIX.contains("command cursor-agent \"$@\""));
        assert!(POSIX.contains("droid() { _tinydiff_launch droid"));
        assert!(POSIX.contains("cline() { _tinydiff_launch cline"));
        assert!(POSIX.contains("aider() { _tinydiff_launch aider"));

        assert!(ZSH.contains("command opencode \"$@\""));
        assert!(ZSH.contains("command claude \"$@\""));

        // PowerShell uses Get-Command -CommandType Application to skip functions
        assert!(POWERSHELL.contains("function global:opencode"));
        assert!(POWERSHELL.contains("Get-Command opencode -CommandType Application"));
        assert!(POWERSHELL.contains("function global:claude"));
        assert!(POWERSHELL.contains("function global:codex"));
        assert!(POWERSHELL.contains("function global:gemini"));
        assert!(POWERSHELL.contains("function global:copilot"));
        assert!(POWERSHELL.contains("function global:cursor-agent"));
        assert!(POWERSHELL.contains("function global:droid"));
        assert!(POWERSHELL.contains("function global:cline"));
        assert!(POWERSHELL.contains("function global:aider"));
    }

    #[test]
    fn launch_wrapper_fires_signal_before_invoking_agent() {
        assert!(POSIX.contains("_tinydiff_launch() {"));
        assert!(POSIX.contains("tinydiff signal --agent \"$agent\" --event launch"));
        assert!(ZSH.contains("_tinydiff_launch() {"));
        assert!(POWERSHELL.contains("function global:Invoke-TinydiffLaunch"));
        assert!(POWERSHELL.contains("signal --agent $Agent --event launch"));
    }

    #[test]
    fn launch_wrapper_resolves_directory_arguments() {
        // POSIX shells check each arg with `[ -d "$arg" ]`
        assert!(POSIX.contains("if [ -d \"$arg\" ]"));
        assert!(POSIX.contains("cwd=\"$(cd \"$arg\" && pwd)\""));
        assert!(ZSH.contains("if [ -d \"$arg\" ]"));

        // PowerShell uses Test-Path -PathType Container
        assert!(POWERSHELL.contains("Test-Path -PathType Container $arg"));
        assert!(POWERSHELL.contains("(Resolve-Path $arg).ProviderPath"));
    }

    #[test]
    fn powershell_hook_fires_on_directory_changes_and_keeps_the_prompt() {
        assert!(POWERSHELL.contains("function global:prompt"));
        // The user's prompt output survives; the hook only reads the location.
        assert!(POWERSHELL.contains("$global:TinydiffOriginalPrompt"));
        // One signal per directory change, not one per keystroke.
        assert!(POWERSHELL.contains("$here -ne $global:TinydiffLastLocation"));
        // Detached and windowless, so the prompt returns immediately.
        assert!(POWERSHELL.contains("UseShellExecute = $false"));
        assert!(POWERSHELL.contains("CreateNoWindow = $true"));
        assert!(POWERSHELL.contains("signal --agent shell --event cwd"));
    }
}
