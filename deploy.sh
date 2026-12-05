#!/usr/bin/env bash
set -euo pipefail

BOLD='\033[1m'
DIM='\033[2m'
CYAN='\033[36m'
GREEN='\033[32m'
RED='\033[31m'
RESET='\033[0m'

PROJECT_DIR="$(cd "$(dirname "$0")" && pwd)"
INSTALL_DIR="/opt/sodium"
BIN_NAME="sodium"
TARGET_DIR="${CARGO_TARGET_DIR:-${PROJECT_DIR}/target}"

echo ""
echo -e "  ${CYAN}${BOLD}⚛ SODIUM — deploy${RESET}"
echo -e "  ${DIM}──────────────────────────${RESET}"
echo ""

# ── Kill running instance ──────────────────────────────────────────────
if pkill -x "${BIN_NAME}" 2>/dev/null; then
    echo -e "  ${DIM}Killed running ${BIN_NAME}${RESET}"
    sleep 0.2
fi

# ── Version bump (YY.MM.DDII) ─────────────────────────────────────────
CARGO_TOML="${PROJECT_DIR}/Cargo.toml"
VERSION_FILE="${PROJECT_DIR}/VERSION"
TODAY_PREFIX="$(date +%y).$(date +%-m).$(date +%-d)"
DISPLAY_PREFIX="$(date +%y).$(date +%m).$(date +%d)"

# Read current version from VERSION file (or Cargo.toml as fallback)
if [[ -f "$VERSION_FILE" ]]; then
    CURRENT_DISPLAY=$(cat "$VERSION_FILE")
    # Extract sequence from display version (last 2 chars)
    CURRENT_DATE_PART="${CURRENT_DISPLAY%??}"
    if [[ "$CURRENT_DATE_PART" == "${DISPLAY_PREFIX}" ]]; then
        CURRENT_SEQ="${CURRENT_DISPLAY: -2}"
        NEXT_SEQ=$(printf "%02d" $(( 10#${CURRENT_SEQ} + 1 )))
    else
        NEXT_SEQ="01"
    fi
else
    NEXT_SEQ="01"
fi

# Cargo.toml version (no leading zeros for semver compat)
NEW_VERSION="${TODAY_PREFIX}${NEXT_SEQ}"
# -i.bak : accepted by both GNU and BSD (macOS) sed
sed -i.bak "s/^version = \".*\"/version = \"${NEW_VERSION}\"/" "$CARGO_TOML" && rm -f "${CARGO_TOML}.bak"

# VERSION file (zero-padded display format: YY.MM.DDxx)
NEW_DISPLAY="${DISPLAY_PREFIX}${NEXT_SEQ}"
echo -n "$NEW_DISPLAY" > "$VERSION_FILE"
echo -e "  ${DIM}Version: ${NEW_DISPLAY}${RESET}"

# ── Clean ───────────────────────────────────────────────────────────────
echo -e "  ${DIM}Cleaning (cargo clean)...${RESET}"
cargo clean -p sodium --manifest-path "${PROJECT_DIR}/Cargo.toml"

# ── Build release ───────────────────────────────────────────────────────
echo -e "  ${DIM}Building release...${RESET}"
cargo build --release --manifest-path "${PROJECT_DIR}/Cargo.toml"

# ── Install ─────────────────────────────────────────────────────────────
# macOS: ~/.local/bin/sodium links to target/release, no /opt copy needed.
if [[ "$(uname -s)" == "Darwin" ]]; then
    BIN_PATH="${TARGET_DIR}/release/${BIN_NAME}"
    echo -e "  ${DIM}macOS: no /opt install, using ${BIN_PATH}${RESET}"
else
    BIN_PATH="${INSTALL_DIR}/${BIN_NAME}"
    echo -e "  ${DIM}Installing to ${INSTALL_DIR}...${RESET}"
    sudo mkdir -p "${INSTALL_DIR}"
    sudo cp "${TARGET_DIR}/release/${BIN_NAME}" "${BIN_PATH}"
    sudo chmod +x "${BIN_PATH}"

    # ── Symlink in PATH ────────────────────────────────────────────────
    if [[ ! -L "/usr/local/bin/${BIN_NAME}" ]] || [[ "$(readlink -f /usr/local/bin/${BIN_NAME})" != "${BIN_PATH}" ]]; then
        sudo ln -sf "${BIN_PATH}" "/usr/local/bin/${BIN_NAME}"
        echo -e "  ${DIM}Symlink: /usr/local/bin/${BIN_NAME} → ${BIN_PATH}${RESET}"
    fi
fi

echo ""
echo -e "  ${GREEN}${BOLD}Deployed.${RESET}"
echo -e "  ${DIM}Version: ${NEW_VERSION}${RESET}"
echo -e "  ${DIM}Binary : ${BIN_PATH}${RESET}"
echo -e "  ${DIM}Command: ${BIN_NAME}${RESET}"
echo ""

# ── Launch ──────────────────────────────────────────────────────────────
echo -e "  ${CYAN}Launching...${RESET}"
echo ""
exec "${BIN_PATH}"
