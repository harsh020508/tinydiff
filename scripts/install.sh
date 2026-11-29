#!/bin/sh
# tinydiff one-line installer for macOS and Linux.
#
#   curl -fsSL https://raw.githubusercontent.com/harsh020508/tinydiff/main/scripts/install.sh | sh
#   curl -fsSL .../install.sh | sh -s -- --no-setup
#
# Overrides:
#   TINYDIFF_VERSION=v0.1.0     install a specific release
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
RUN_SETUP=1

for arg in "$@"; do
  case "$arg" in
    --no-setup) RUN_SETUP=0 ;;
    -h | --help)
      printf 'usage: install.sh [--no-setup]\n'
      exit 0
      ;;
    *)
      printf 'tinydiff: unknown option: %s\n' "$arg" >&2
      exit 2
      ;;
  esac
done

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

if [ "$VERSION" = "latest" ]; then
  base="https://github.com/$REPO/releases/latest/download"
else
  VERSION="${VERSION#v}"
  base="https://github.com/$REPO/releases/download/v$VERSION"
fi

archive="tinydiff-$target.tar.gz"
tmp="$(mktemp -d)"
trap 'rm -rf "$tmp"' EXIT

no_release() {
  die "no published release for $REPO yet; use 'npm i -g @tinydiff/cli && tinydiff setup' or 'cargo install tinydiff && tinydiff setup'"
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

tar -xzf "$tmp/$archive" -C "$tmp"
mkdir -p "$INSTALL_DIR"
install -m 0755 "$tmp/tinydiff" "$INSTALL_DIR/tinydiff" 2>/dev/null ||
  {
    cp "$tmp/tinydiff" "$INSTALL_DIR/tinydiff"
    chmod 0755 "$INSTALL_DIR/tinydiff"
  }

# Pick one rc file for this shell and add the install dir to PATH once.
case "${TINYDIFF_SHELL:-${SHELL:-}}" in
  *zsh | zsh) shell_rc="$HOME/.zshrc"; reload="source ~/.zshrc" ;;
  *bash | bash) shell_rc="$HOME/.bashrc"; reload="source ~/.bashrc" ;;
  *fish | fish)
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
