#!/bin/sh
set -eu

REPO="KaizenSoftwareEC/agent-presence"
BIN_DIR="$(CDPATH= cd -- "$(dirname -- "$0")/.." && pwd)/bin"
mkdir -p "$BIN_DIR"

detect_target() {
  os="$(uname -s)"
  arch="$(uname -m)"

  case "$os" in
    Linux) os_triple="unknown-linux-gnu" ;;
    Darwin) os_triple="apple-darwin" ;;
    *)
      echo "Unsupported OS: $os" >&2
      return 1
      ;;
  esac

  case "$arch" in
    x86_64|amd64) arch_triple="x86_64" ;;
    aarch64|arm64) arch_triple="aarch64" ;;
    *)
      echo "Unsupported architecture: $arch" >&2
      return 1
      ;;
  esac

  printf '%s-%s' "$arch_triple" "$os_triple"
}

download_file() {
  url="$1"
  dest="$2"
  if command -v curl >/dev/null 2>&1; then
    curl -fsSL "$url" -o "$dest"
  elif command -v wget >/dev/null 2>&1; then
    wget -qO "$dest" "$url"
  else
    return 1
  fi
}

is_wsl() {
  [ -n "${WSL_DISTRO_NAME:-}" ] && return 0
  [ -r /proc/version ] && grep -qi microsoft /proc/version
}

install_from_release() {
  target="$1"
  archive="agent-presence-${target}.tar.gz"
  url="https://github.com/${REPO}/releases/latest/download/${archive}"
  tmp_dir="$(mktemp -d)"
  trap 'rm -rf "$tmp_dir"' EXIT

  echo "Downloading ${archive}..."
  if ! download_file "$url" "${tmp_dir}/${archive}"; then
    return 1
  fi

  tar -xzf "${tmp_dir}/${archive}" -C "$tmp_dir"
  mv "${tmp_dir}/agent-presence" "${BIN_DIR}/agent-presence"
  chmod +x "${BIN_DIR}/agent-presence"

  if is_wsl; then
    win_zip="agent-presence-x86_64-pc-windows-msvc.zip"
    win_url="https://github.com/${REPO}/releases/latest/download/${win_zip}"
    echo "WSL detected: downloading Windows pipe bridge (${win_zip})..."
    if download_file "$win_url" "${tmp_dir}/${win_zip}" && command -v unzip >/dev/null 2>&1; then
      unzip -qo "${tmp_dir}/${win_zip}" agent-presence.exe -d "$BIN_DIR" || true
      chmod +x "${BIN_DIR}/agent-presence.exe" 2>/dev/null || true
    else
      echo "Warning: could not fetch agent-presence.exe; WSL Discord bridge requires it." >&2
    fi
  fi

  return 0
}

install_from_source() {
  echo "Falling back to building from source with cargo..."
  if ! command -v cargo >/dev/null 2>&1; then
    echo "error: prebuilt release unavailable and cargo is not installed." >&2
    exit 1
  fi

  repo_root="$(CDPATH= cd -- "$(dirname -- "$0")/.." && pwd)"
  cargo build --release --manifest-path "${repo_root}/Cargo.toml"
  cp "${repo_root}/target/release/agent-presence" "${BIN_DIR}/agent-presence"
  chmod +x "${BIN_DIR}/agent-presence"
}

TARGET="$(detect_target)"
if ! install_from_release "$TARGET"; then
  install_from_source
fi

echo "Installed agent-presence to ${BIN_DIR}/agent-presence"
