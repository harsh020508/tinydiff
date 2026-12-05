#!/bin/sh
# Offline tests for scripts/install.sh.
#
#   sh scripts/install-test.sh
#
# `curl`, `gh` and the installed binary are stubbed, so this never touches the
# network. It pins the contract the README documents: the default URL is the
# `latest` release, `--version`/`TINYDIFF_VERSION` switch to a pinned release
# URL, the checksum stays mandatory, and an attestation failure refuses to
# install.

set -eu

here="$(CDPATH='' cd -- "$(dirname -- "$0")" && pwd)"
installer="$here/install.sh"
[ -f "$installer" ] || {
  printf 'install-test: missing %s\n' "$installer" >&2
  exit 1
}

work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT

fails=0
pass() { printf 'ok   %s\n' "$1"; }
fail() {
  printf 'FAIL %s\n' "$1" >&2
  fails=$((fails + 1))
}

# --- stubs -----------------------------------------------------------------

mkdir -p "$work/stub"
cat >"$work/stub/curl" <<'STUB'
#!/bin/sh
# Record every URL, and serve a fake archive/checksum pair.
out=""
url=""
while [ "$#" -gt 0 ]; do
  case "$1" in
    -o) out="$2"; shift 2 ;;
    -w) shift 2 ;;
    -*) shift ;;
    *) url="$1"; shift ;;
  esac
done
printf '%s\n' "$url" >>"$STUB_LOG/urls"
case "$url" in
  *.sha256)
    printf '%s  %s\n' "$STUB_SUM" "$(basename "$url" .sha256)" >"$out"
    ;;
  *)
    cp "$STUB_ARCHIVE" "$out"
    ;;
esac
printf '200'
STUB
chmod +x "$work/stub/curl"

cat >"$work/stub/gh" <<'STUB'
#!/bin/sh
printf '%s\n' "$*" >>"$STUB_LOG/gh"
exit "${STUB_GH_EXIT:-0}"
STUB
chmod +x "$work/stub/gh"

# The host here is often Windows (Git Bash reports MINGW64_NT); the installer
# under test is the Linux/macOS one, so report the platform it supports.
cat >"$work/stub/uname" <<'STUB'
#!/bin/sh
case "${1:-}" in
  -s) printf '%s\n' "${STUB_UNAME_S:-Linux}" ;;
  -m) printf '%s\n' "${STUB_UNAME_M:-x86_64}" ;;
  -r | -v) printf '6.0.0\n' ;;
  *) printf '%s\n' "${STUB_UNAME_S:-Linux}" ;;
esac
STUB
chmod +x "$work/stub/uname"

# A tar.gz whose `tinydiff` prints a version, like the real archive.
mkdir -p "$work/payload"
cat >"$work/payload/tinydiff" <<'STUB'
#!/bin/sh
echo "tinydiff test"
STUB
chmod +x "$work/payload/tinydiff"
tar -czf "$work/tinydiff-test.tar.gz" -C "$work/payload" tinydiff
sum="$(sha256sum "$work/tinydiff-test.tar.gz" | awk '{print $1}')"
# The real installer probes the C library when it picks the linux-x64 asset;
# this host may not be Linux, so give it a glibc-2.36 answer.
cat >"$work/stub/ldd" <<'STUB'
#!/bin/sh
printf 'ldd (GNU libc) 2.36\n'
STUB
chmod +x "$work/stub/ldd"

# --- harness ---------------------------------------------------------------

run_installer() {
  home="$work/home"
  rm -rf "$home" "$work/log"
  mkdir -p "$home" "$work/log"
  # The stub directory comes first, so the gh cases use the stub.
  # shellcheck disable=SC2086 # INSTALL_ARGS is split on purpose
  env -i \
    PATH="$work/stub:/usr/bin:/bin" \
    HOME="$home" \
    SHELL=/bin/bash \
    TINYDIFF_INSTALL_DIR="$home/bin" \
    STUB_LOG="$work/log" \
    STUB_ARCHIVE="$work/tinydiff-test.tar.gz" \
    STUB_SUM="$sum" \
    "$@" \
    sh "$installer" ${INSTALL_ARGS:-}
}

urls() { cat "$work/log/urls" 2>/dev/null || true; }

# --- cases -----------------------------------------------------------------

INSTALL_ARGS=""
if run_installer >/dev/null 2>&1; then
  if urls | grep -q 'releases/latest/download/tinydiff-x86_64-unknown-linux-gnu.tar.gz'; then
    pass "default install uses releases/latest/download"
  else
    fail "default install did not use releases/latest/download: $(urls | tr '\n' ' ')"
  fi
else
  fail "default install failed"
fi

INSTALL_ARGS="--version v0.1.1"
if run_installer >/dev/null 2>&1; then
  if urls | grep -q 'releases/download/v0.1.1/tinydiff-'; then
    pass "--version v0.1.1 pins the release"
  else
    fail "--version v0.1.1 used the wrong URL: $(urls | tr '\n' ' ')"
  fi
else
  fail "--version v0.1.1 failed"
fi

INSTALL_ARGS="--version 0.1.2"
if run_installer >/dev/null 2>&1; then
  if urls | grep -q 'releases/download/v0.1.2/tinydiff-'; then
    pass "a bare version gets the v prefix"
  else
    fail "bare version used the wrong URL: $(urls | tr '\n' ' ')"
  fi
else
  fail "bare version install failed"
fi

INSTALL_ARGS="--version=v0.1.3"
if run_installer >/dev/null 2>&1; then
  if urls | grep -q 'releases/download/v0.1.3/tinydiff-'; then
    pass "--version=<tag> works"
  else
    fail "--version=<tag> used the wrong URL: $(urls | tr '\n' ' ')"
  fi
else
  fail "--version=<tag> failed"
fi

INSTALL_ARGS="--version nope"
if run_installer >/dev/null 2>&1; then
  fail "a malformed --version was accepted"
elif [ -s "$work/log/urls" ]; then
  fail "a malformed --version reached the network"
else
  pass "a malformed --version is rejected before any download"
fi

INSTALL_ARGS=""
if run_installer TINYDIFF_VERSION=v0.1.4 >/dev/null 2>&1; then
  if urls | grep -q 'releases/download/v0.1.4/tinydiff-'; then
    pass "TINYDIFF_VERSION still pins the release"
  else
    fail "TINYDIFF_VERSION used the wrong URL: $(urls | tr '\n' ' ')"
  fi
else
  fail "TINYDIFF_VERSION install failed"
fi

# The checksum is the baseline: a wrong one must abort.
INSTALL_ARGS=""
if run_installer STUB_SUM=0000000000000000000000000000000000000000000000000000000000000000 >/dev/null 2>&1; then
  fail "a checksum mismatch was accepted"
else
  pass "a checksum mismatch aborts the install"
fi

# With gh present, a failed attestation must refuse the install.
INSTALL_ARGS=""
if run_installer STUB_GH_EXIT=1 >/dev/null 2>&1; then
  fail "a failed attestation verification was accepted"
elif ! grep -q 'attestation verify' "$work/log/gh" 2>/dev/null; then
  fail "gh present but attestation was not verified"
else
  pass "a failed attestation verification aborts the install"
fi

# With gh present and valid, the install succeeds and verification ran.
INSTALL_ARGS=""
if run_installer >/dev/null 2>&1 && grep -q 'attestation verify' "$work/log/gh"; then
  pass "gh present verifies the attestation and installs"
else
  fail "gh present should verify the attestation and install"
fi

# With no gh, the checksum alone installs (documented baseline). Hosted images
# ship a real `gh` in /usr/bin, so when one is visible on the installer's PATH,
# this case runs with a PATH holding just the tools it needs and no gh at all.
INSTALL_ARGS=""
rm -f "$work/stub/gh"
nogh_path="$work/stub:/usr/bin:/bin"
for dir in /usr/bin /bin; do
  [ -x "$dir/gh" ] || continue
  no_gh="$work/nogh-bin"
  mkdir -p "$no_gh"
  for tool in sh curl tar gzip grep awk head uname ldd mktemp sha256sum shasum \
    install cp chmod mkdir rm dirname basename; do
    for src in "$work/stub" /usr/bin /bin; do
      if [ -x "$src/$tool" ] && [ ! -d "$src/$tool" ]; then
        cp -p "$src/$tool" "$no_gh/$tool" || fail "could not stage $tool for the no-gh case"
        break
      fi
    done
  done
  nogh_path="$no_gh"
  break
done
if run_installer PATH="$nogh_path" >/dev/null 2>&1; then
  pass "no gh installs on the checksum alone"
else
  fail "no gh should still install"
fi

if [ "$fails" -ne 0 ]; then
  printf 'install-test: %s failure(s)\n' "$fails" >&2
  exit 1
fi
printf 'install-test: all cases passed\n'
