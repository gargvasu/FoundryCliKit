#!/usr/bin/env bash
# Redacted secret and public-repository privacy scanner for FoundryCliKit.
# Adapted from FoundryKit scripts/secrets-check.sh.
# Never prints matched secret values.
set -euo pipefail
cd "$(dirname "$0")/.."

fail=0
report() {
  echo "secrets-check: FAIL: $*" >&2
  fail=1
}

FORBIDDEN_FILES='(^|/)(secrets/.*|apple_auth\.env|credentials\.json|AuthKey_[^/]*\.p8|.*\.p8|.*\.pem|.*\.key|.*\.agekey|\.env(\..*)?|AGENTS\.md|CLAUDE\.md|GEMINI\.md|\.agents/.*|\.claude/.*|\.gemini/.*|\.codex/.*|\.cursor/.*|\.agy/.*)$'
check_paths() {
  local label=$1
  while IFS= read -r path; do
    [ -z "$path" ] && continue
    case "$path" in
      *.env.example) continue ;;
    esac
    if printf '%s\n' "$path" | grep -Eq "$FORBIDDEN_FILES"; then
      report "$label contains forbidden file path: $path"
    fi
  done
}
git ls-files | check_paths "tracked files"
git diff --cached --name-only | check_paths "staged files"

PATTERNS=(
  "private_key:-----BEGIN (EC |RSA |OPENSSH )?PRIVATE KEY-----"
  "age_secret_key:AGE-SECRET-KEY-(PQ-)?1[QPZRY9X8GF2TVDW0S3JN54KHCE6MUA7L]+"
  "apple_auth_key_id:AuthKey_[A-Z0-9]{10}\.p8"
  "jwt_token:eyJ[A-Za-z0-9_-]{15,}\.eyJ[A-Za-z0-9_-]{15,}\.[A-Za-z0-9_-]{15,}"
  "foundry_api_key:fk_[A-Za-z0-9]{8,}_[A-Za-z0-9_-]{24,}"
  "macos_home_path:/Users/[A-Za-z0-9._-]+/"
  "linux_home_path:/home/[A-Za-z0-9._-]+/"
)

for entry in "${PATTERNS[@]}"; do
  name=${entry%%:*}
  regex=${entry#*:}
  while IFS= read -r match; do
    [ -z "$match" ] && continue
    report "tracked file matches rule '$name': $match"
  done < <(git grep -l -E "$regex" -- . ':!scripts/secrets-check.sh' 2>/dev/null || true)
done

if git rev-parse --verify HEAD >/dev/null 2>&1; then
  diff_tmp=$(mktemp)
  trap 'rm -f "$diff_tmp"' EXIT
  git diff --cached -U0 -- . ':!scripts/secrets-check.sh' >"$diff_tmp"
  for entry in "${PATTERNS[@]}"; do
    name=${entry%%:*}
    regex=${entry#*:}
    if grep -Eq "^\+.*($regex)" "$diff_tmp"; then
      report "staged diff matches rule '$name' (content redacted)"
    fi
  done
fi

if command -v gitleaks >/dev/null 2>&1 && git rev-parse --verify HEAD >/dev/null 2>&1; then
  if ! gitleaks detect --source . --redact --no-banner >/dev/null 2>&1; then
    report "gitleaks detected potential secret(s) (run 'gitleaks detect --redact' for locations)"
  fi
fi

if [ "$fail" -ne 0 ]; then
  exit 1
fi
echo "secrets-check: PASS (no secrets, privacy leaks, or forbidden paths found)"
