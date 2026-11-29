#!/usr/bin/env bash
# Publish this tree to GitHub WITHOUT persisting a credential in the repo.
set -euo pipefail
cd "$(dirname "$0")/.."

REPO="${REPO:-wcvjk8tnz8-create/uracle}"
: "${GITHUB_TOKEN:?Set a freshly rotated token via GITHUB_TOKEN env var. Never commit it.}"

git init -b main
git remote remove origin 2>/dev/null || true
git remote add origin "https://github.com/${REPO}.git"
git add .
git commit -m "feat: uracle — Rust download core + iOS/iPadOS shell" || true

# GIT_ASKPASS keeps the token out of remotes, logs and `git config`.
ASKPASS="$(mktemp)"
cat > "$ASKPASS" <<'SH'
#!/bin/sh
case "$1" in
  *Username*) echo "x-access-token" ;;
  *) printf '%s' "$GITHUB_TOKEN" ;;
esac
SH
chmod +x "$ASKPASS"
export GITHUB_TOKEN
GIT_ASKPASS="$ASKPASS" GIT_TERMINAL_PROMPT=0 git push -u origin main
rm -f "$ASKPASS"
echo "Pushed to https://github.com/${REPO}"
