#!/bin/sh
# tinydiff one-line installer for macOS and Linux.
#
#   curl -fsSL https://github.com/harsh020508/tinydiff/releases/latest/download/install.sh | sh
#   curl -fsSL https://github.com/harsh020508/tinydiff/releases/download/v0.1.1/install.sh | sh
#
# `releases/latest/download/install.sh` always installs the newest release and
# the pinned `releases/download/vX.Y.Z` form installs exactly that release, so a
# copied command cannot drift with `main`.
#
# Overrides:
#   --version v0.1.1            install a specific release
#   TINYDIFF_VERSION=v0.1.1     same, as an environment variable
#   TINYDIFF_INSTALL_DIR=...    install somewhere other than ~/.local/bin
#   TINYDIFF_REPO=owner/repo    use a fork (directory paths are ignored)
#   TINYDIFF_SHELL=bash|zsh|fish  override shell detection

set -eu

REPO="harsh020508/tinydiff"
# The agent launcher also uses TINYDIFF_REPO, but there it means a project
# directory. Only an `owner/repo` slug is meaningful to the installer.
case "${TINYDIFF_REPO:-}" in
  */*/* | *:* | *\\*) ;;
  */*) REPO="$TINYDIFF_REPO" ;;
esac
VERSION="${TINYDIFF_VERSION:-latest}"
INSTALL_DIR="${TINYDIFF_INSTALL_DIR:-$HOME/.local/bin}"
# Installing the binary is all a `tinydiff <agent>` launch needs, so agent
# configs under $HOME are only edited when the user asks for it.
RUN_SETUP=0

usage() {
  printf 'usage: install.sh [--version <tag>] [--setup|--no-setup]\n\n'
  printf '  --version <tag>  install a specific release (e.g. v0.1.1)\n'
  printf '  --setup          also run '"'"'tinydiff setup'"'"' to wire agent hooks\n'
}

# `--version` takes the next argument; the env var stays the fallback.
while [ "$#" -gt 0 ]; do
  case "$1" in
    --version)
      [ "$#" -ge 2 ] || { printf 'tinydiff: --version needs a value\n' >&2; exit 2; }
      VERSION="$2"
      shift 2
      ;;
    --version=*)
      VERSION="${1#--version=}"
      shift
      ;;
    --setup) RUN_SETUP=1; shift ;;
    --no-setup) RUN_SETUP=0; shift ;;
    -h | --help) usage; exit 0 ;;
    *)
      printf 'tinydiff: unknown option: %s\n' "$1" >&2
      usage >&2
      exit 2
      ;;
  esac
done

case "$VERSION" in
  latest | v[0-9]*) ;;
  [0-9]*) VERSION="v$VERSION" ;;
  *)
    printf 'tinydiff: not a release version: %s\n' "$VERSION" >&2
    exit 2
    ;;
esac


info() { printf 'tinydiff: %s\n' "$*"; }
die() {
  printf 'tinydiff: %s\n' "$*" >&2
  exit 1
}

command -v curl >/dev/null 2>&1 || die "curl is required"
command -v tar >/dev/null 2>&1 || die "tar is required"
command -v grep >/dev/null 2>&1 || die "grep is required"

os="$(uname -s)"
arch="$(uname -m)"

case "$os" in
  Linux) os_part="linux" ;;
  Darwin) os_part="darwin" ;;
  *) die "unsupported operating system: $os (use the npm package or cargo install)" ;;
esac

case "$arch" in
  x86_64 | amd64) arch_part="x64" ;;
  arm64 | aarch64) arch_part="arm64" ;;
  *) die "unsupported architecture: $arch (use the npm package or cargo install)" ;;
esac

case "$os_part-$arch_part" in
  linux-x64) target="x86_64-unknown-linux-gnu" ;;
  linux-arm64) target="aarch64-unknown-linux-gnu" ;;
  darwin-x64) target="x86_64-apple-darwin" ;;
  darwin-arm64) target="aarch64-apple-darwin" ;;
  *) die "no prebuilt binary for $os_part-$arch_part" ;;
esac

# The gnu build targets an older glibc, but Alpine and very old distros still
# need the statically linked musl binary (published for linux-x64).
glibc_supports_gnu_build() {
  version="$(ldd --version 2>/dev/null | head -n 1 || true)"
  case "$version" in
    *musl*) return 1 ;;
    '') return 0 ;;
  esac
  printf '%s\n' "$version" | awk '
    {
      for (i = 1; i <= NF; i++) {
        if ($i ~ /^[0-9]+\.[0-9]+/) {
          split($i, v, ".")
          # The gnu asset is built on Ubuntu 22.04 (glibc 2.35), so anything
          # older needs the static musl binary.
          exit (v[1] > 2 || (v[1] == 2 && v[2] >= 35)) ? 0 : 1
        }
      }
      exit 1
    }
  '
}

if [ "$os_part-$arch_part" = "linux-x64" ] && ! glibc_supports_gnu_build; then
  target="x86_64-unknown-linux-musl"
  info "this system's C library is too old for the gnu build; using the static musl binary"
fi

if [ "$VERSION" = "latest" ]; then
  base="https://github.com/$REPO/releases/latest/download"
else
  base="https://github.com/$REPO/releases/download/$VERSION"
fi

archive="tinydiff-$target.tar.gz"
tmp="$(mktemp -d)"
trap 'rm -rf "$tmp"' EXIT

no_release() {
  die "no published release found for $REPO; install from a checkout with 'cargo install --path .' or see https://github.com/$REPO/releases"
}

download() {
  url="$1"
  dest="$2"
  code="$(curl -sSL -o "$dest" -w '%{http_code}' "$url" 2>/dev/null || printf '000')"
  if [ "$code" = "404" ]; then
    no_release
  elif [ "$code" != "200" ]; then
    die "download failed ($code): $url"
  fi
}

info "downloading $archive"
download "$base/$archive" "$tmp/$archive"
download "$base/$archive.sha256" "$tmp/$archive.sha256"

expected="$(awk 'NR==1 {print $1}' "$tmp/$archive.sha256")"
if command -v sha256sum >/dev/null 2>&1; then
  actual="$(sha256sum "$tmp/$archive" | awk '{print $1}')"
else
  actual="$(shasum -a 256 "$tmp/$archive" | awk '{print $1}')"
fi
[ -n "$expected" ] || die "empty checksum file"
[ "$expected" = "$actual" ] || die "checksum mismatch for $archive"

# The checksum file comes from the same release as the archive, so it only
# proves the download survived intact. When `gh` is installed, also verify the
# GitHub build-provenance attestation: that ties the bytes to this repository's
# release workflow. Without `gh` the checksum stays the baseline.
if command -v gh >/dev/null 2>&1; then
  info "verifying the build provenance attestation"
  if ! gh attestation verify "$tmp/$archive" --repo "$REPO" >/dev/null 2>&1; then
    die "the attestation for $archive did not verify; refusing to install (re-run with a newer gh, or install by hand from https://github.com/$REPO/releases)"
  fi
else
  info "gh is not installed; skipping attestation verification (checksum verified)"
fi

tar -xzf "$tmp/$archive" -C "$tmp"
mkdir -p "$INSTALL_DIR"
install -m 0755 "$tmp/tinydiff" "$INSTALL_DIR/tinydiff" 2>/dev/null ||
  {
    cp "$tmp/tinydiff" "$INSTALL_DIR/tinydiff"
    chmod 0755 "$INSTALL_DIR/tinydiff"
  }

# Pick one rc file for this shell and add the install dir to PATH once.
case "${TINYDIFF_SHELL:-${SHELL:-}}" in
  # `*zsh` already matches `zsh`, so an exact-name arm is redundant here.
  *zsh) shell_rc="$HOME/.zshrc"; reload="source ~/.zshrc" ;;
  *bash) shell_rc="$HOME/.bashrc"; reload="source ~/.bashrc" ;;
  *fish)
    shell_rc="$HOME/.config/fish/config.fish"
    reload="source ~/.config/fish/config.fish"
    ;;
  *)
    if [ -f "$HOME/.zshrc" ]; then
      shell_rc="$HOME/.zshrc"
      reload="source ~/.zshrc"
    elif [ -f "$HOME/.bashrc" ]; then
      shell_rc="$HOME/.bashrc"
      reload="source ~/.bashrc"
    else
      shell_rc="$HOME/.profile"
      reload="source ~/.profile"
    fi
    ;;
esac

case ":$PATH:" in
  *":$INSTALL_DIR:"*) ;;
  *)
    mkdir -p "$(dirname "$shell_rc")"
    [ -f "$shell_rc" ] || : >"$shell_rc"
    case "$shell_rc" in
      *fish/config.fish) path_line="fish_add_path $INSTALL_DIR" ;;
      *) path_line="export PATH=\"$INSTALL_DIR:\$PATH\"" ;;
    esac
    grep -Fq "$path_line" "$shell_rc" 2>/dev/null ||
      printf '\n# tinydiff\n%s\n' "$path_line" >>"$shell_rc"
    PATH="$INSTALL_DIR:$PATH"
    ;;
esac

info "installed $("$INSTALL_DIR/tinydiff" --version 2>/dev/null || printf 'tinydiff') to $INSTALL_DIR/tinydiff"
if [ "$RUN_SETUP" -eq 1 ]; then
  info "configuring detected agents"
  "$INSTALL_DIR/tinydiff" setup </dev/null ||
    info "setup skipped; run 'tinydiff setup' after installing an agent"
fi

printf 'tinydiff: ready — reload: %s\n' "$reload"
printf 'tinydiff: test:   cd <repo> && claude  (or opencode)\n'
printf 'tinydiff: manual: cd <repo> && tinydiff open\n'
