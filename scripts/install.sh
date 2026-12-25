#!/bin/sh
set -eu

REPO="KaizenSoftwareEC/agent-presence"
INSTALL_DIR="${AGENT_PRESENCE_INSTALL_DIR:-$HOME/.local/bin}"
mkdir -p "$INSTALL_DIR"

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

stop_existing_daemon() {
  if [ -x "${INSTALL_DIR}/agent-presence" ]; then
    "${INSTALL_DIR}/agent-presence" stop >/dev/null 2>&1 || true
  fi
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
  stop_existing_daemon
  mv "${tmp_dir}/agent-presence" "${INSTALL_DIR}/agent-presence"
  chmod +x "${INSTALL_DIR}/agent-presence"

  if is_wsl; then
    win_zip="agent-presence-x86_64-pc-windows-msvc.zip"
    win_url="https://github.com/${REPO}/releases/latest/download/${win_zip}"
    echo "WSL detected: downloading Windows pipe bridge (${win_zip})..."
    if download_file "$win_url" "${tmp_dir}/${win_zip}" && command -v unzip >/dev/null 2>&1; then
      unzip -qo "${tmp_dir}/${win_zip}" agent-presence.exe -d "$INSTALL_DIR" || true
      chmod +x "${INSTALL_DIR}/agent-presence.exe" 2>/dev/null || true
    else
      echo "Warning: could not fetch agent-presence.exe; WSL Discord bridge requires it." >&2
    fi
  fi

  return 0
}

install_from_source() {
  script_dir="$(CDPATH= cd -- "$(dirname -- "$0")" && pwd)"
  repo_root="$(CDPATH= cd -- "${script_dir}/.." && pwd)"

  if [ ! -f "${repo_root}/Cargo.toml" ]; then
    echo "error: prebuilt release unavailable and no local Cargo.toml found." >&2
    exit 1
  fi

  echo "Falling back to building from source with cargo..."
  if ! command -v cargo >/dev/null 2>&1; then
    echo "error: prebuilt release unavailable and cargo is not installed." >&2
    exit 1
  fi

  cargo build --release --manifest-path "${repo_root}/Cargo.toml"
  stop_existing_daemon
  cp "${repo_root}/target/release/agent-presence" "${INSTALL_DIR}/agent-presence"
  chmod +x "${INSTALL_DIR}/agent-presence"
}

configure_autostart() {
  if [ "${AGENT_PRESENCE_NO_AUTOSTART:-0}" = "1" ]; then
    echo "Skipping autostart setup (AGENT_PRESENCE_NO_AUTOSTART=1)."
    return 0
  fi

  marker="# agent-presence autostart"
  targets=""
  [ -f "$HOME/.bashrc" ] && targets="$targets $HOME/.bashrc"
  [ -f "$HOME/.zshrc" ] && targets="$targets $HOME/.zshrc"
  if [ -z "$targets" ]; then
    targets="$HOME/.profile"
  fi

  for rc_file in $targets; do
    if [ -f "$rc_file" ] && grep -Fq "$marker" "$rc_file"; then
      echo "Autostart already configured in ${rc_file}"
      continue
    fi
    {
      printf '\n%s\n' "$marker"
      printf '[ -x "%s/agent-presence" ] && "%s/agent-presence" start >/dev/null 2>&1\n' "$INSTALL_DIR" "$INSTALL_DIR"
    } >> "$rc_file"
    echo "Configured autostart in ${rc_file}"
  done
}

TARGET="$(detect_target)"
if ! install_from_release "$TARGET"; then
  install_from_source
fi

echo "Installed agent-presence to ${INSTALL_DIR}/agent-presence"
case ":${PATH}:" in
  *":${INSTALL_DIR}:"*) ;;
  *) echo "Note: add ${INSTALL_DIR} to your PATH to run 'agent-presence' from anywhere." ;;
esac

configure_autostart
"${INSTALL_DIR}/agent-presence" start >/dev/null 2>&1 || true
echo "agent-presence daemon started."
