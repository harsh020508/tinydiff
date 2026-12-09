#!/usr/bin/env bash
# Execute a packaged release artifact before it is published.
#
# Usage: smoke-release.sh <archive> <target> <version> <native|probe>
#
#   native  the runner executes the target; a failure fails the release
#   probe   try to execute, but skip with a warning when the OS refuses
#           (e.g. an x86_64 macOS build on an arm64 runner without Rosetta)
#
# The check is intentionally black-box: it unpacks the archive, then runs the
# shipped binary's `--version` and `doctor`. A packaging mistake (missing
# binary, wrong executable bit, broken dynamic linkage) fails here instead of
# in a user's very first run.
set -euo pipefail

archive="${1:?usage: smoke-release.sh <archive> <target> <version> <native|probe>}"
target="${2:?missing target}"
version="${3:?missing version}"
mode="${4:-native}"

case "$archive" in
  *.zip) kind=zip ;;
  *.tar.gz) kind=tar ;;
  *) echo "::error::unsupported archive format: $archive" >&2; exit 1 ;;
esac

exe=tinydiff
case "$target" in
  *windows*) exe=tinydiff.exe ;;
esac

tmp="$(mktemp -d)"
trap 'rm -rf "$tmp"' EXIT
mkdir -p "$tmp/bin" "$tmp/home" "$tmp/home/run"

echo "smoke: unpacking $archive ($kind)"
case "$kind" in
  tar) tar -xzf "$archive" -C "$tmp/bin" ;;
  zip)
    if command -v unzip >/dev/null 2>&1; then
      unzip -o -q "$archive" -d "$tmp/bin"
    else
      win_archive="$(cygpath -w "$archive")"
      win_dir="$(cygpath -w "$tmp/bin")"
      powershell.exe -NoProfile -Command \
        "Expand-Archive -LiteralPath '$win_archive' -DestinationPath '$win_dir' -Force"
    fi
    ;;
esac

bin="$tmp/bin/$exe"
if [ ! -f "$bin" ]; then
  echo "::error::$archive does not contain $exe" >&2
  exit 1
fi
chmod +x "$bin" 2>/dev/null || true

# A quarantined, empty HOME keeps the run independent of whatever agent
# configs happen to exist on the runner. TINYDIFF_AUTO=0 stops the `signal`
# contract probe from trying to open a window.
export HOME="$tmp/home"
export USERPROFILE="$tmp/home"
export XDG_CONFIG_HOME="$tmp/home/.config"
export XDG_RUNTIME_DIR="$tmp/home/run"
export TINYDIFF_AUTO=0
cd "$tmp"

echo "smoke: $bin --version"
set +e
out="$("$bin" --version 2>&1)"
version_status=$?
set -e
if [ "$version_status" -ne 0 ]; then
  # A probe runner may simply refuse to execute a foreign architecture
  # (an arm64 Windows binary on an x64 runner reports "Exec format error"
  # with status 126). That is not a packaging defect, so skip it; a
  # binary that runs but prints the wrong version still fails below.
  if [ "$mode" = "probe" ] && {
    [ "$version_status" -eq 126 ] || [ "$version_status" -eq 127 ] ||
    grep -qiE 'cannot execute binary file|exec format error|not a valid win32 application' <<<"$out"
  }; then
    echo "::warning::$target: cannot execute this artifact on this runner (exit $version_status); smoke skipped"
    exit 0
  fi
  echo "::error::$target: --version failed" >&2
  echo "$out" >&2
  exit 1
fi
echo "$out"
expected="tinydiff $version"
if [ "$out" != "$expected" ]; then
  echo "::error::$target: --version said '$out', expected '$expected'" >&2
  exit 1
fi

echo "smoke: $bin doctor"
set +e
doctor_out="$("$bin" doctor 2>&1)"
doctor_status=$?
set -e
echo "$doctor_out"

# A failing check is always a release blocker, even on a probe runner: it
# means the artifact itself is wrong, not that the OS refused to run it.
if grep -q '^fail ' <<<"$doctor_out"; then
  echo "::error::$target: doctor reported a failing check" >&2
  exit 1
fi
if [ "$doctor_status" -ne 0 ]; then
  if [ "$mode" = "probe" ]; then
    echo "::warning::$target: cannot execute this artifact on this runner (exit $doctor_status); smoke skipped"
    exit 0
  fi
  echo "::error::$target: doctor exited $doctor_status" >&2
  exit 1
fi

echo "smoke: $target ok"
