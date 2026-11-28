#!/bin/sh
# tinydiff one-line installer for macOS and Linux.
#
#   curl -fsSL https://raw.githubusercontent.com/harsh020508/tinydiff/main/scripts/install.sh | sh
#
# Overrides:
#   TINYDIFF_VERSION=v0.1.0     install a specific release
#   TINYDIFF_INSTALL_DIR=...    install somewhere other than ~/.local/bin
#   TINYDIFF_REPO=owner/repo    use a fork

set -eu

REPO="${TINYDIFF_REPO:-harsh020508/tinydiff}"
VERSION="${TINYDIFF_VERSION:-latest}"
INSTALL_DIR="${TINYDIFF_INSTALL_DIR:-$HOME/.local/bin}"

info() { printf 'tinydiff: %s\n' "$*"; }
die() {
  printf 'tinydiff: %s\n' "$*" >&2
  exit 1
}

command -v curl >/dev/null 2>&1 || die "curl is required"
command -v tar >/dev/null 2>&1 || die "tar is required"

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

info "downloading $archive"
curl -fsSL "$base/$archive" -o "$tmp/$archive" ||
  die "download failed: $base/$archive"
curl -fsSL "$base/$archive.sha256" -o "$tmp/$archive.sha256" ||
  die "checksum download failed: $base/$archive.sha256"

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

info "installed $("$INSTALL_DIR/tinydiff" --version 2>/dev/null || echo tinydiff) to $INSTALL_DIR/tinydiff"
case ":$PATH:" in
  *":$INSTALL_DIR:"*) ;;
  *) info "add it to PATH: export PATH=\"$INSTALL_DIR:\$PATH\"" ;;
esac
info "configuring detected agents"
"$INSTALL_DIR/tinydiff" setup || info "setup skipped; run 'tinydiff setup' after installing an agent"
info "run your agent in a supported terminal; the rail opens automatically"
