#!/usr/bin/env bash
# rex-restore.sh: after Rex restarts, resume in every Rex pane the Claude session it last ran.
#
# Usage: rex-restore.sh [--go] [--verify SECONDS]
#   (no flags)      dry run: print, per pane, what it would do
#   --go            type `sessions resume <id>` + Enter into each pane that is at a shell prompt
#   --verify N      with --go: wait N seconds, then check every resumed session is running
#
# How a pane finds its session: Rex's SessionStart hook prints REX_BLOCK=<pane id> into
# every Claude transcript, so the newest transcript whose last REX_BLOCK is a pane is the
# session that pane ran. Rex keeps sessions, tabs and splits across a restart by itself.
#
# Per-pane status:
#   RESUMED / WOULD RESUME   the pane is at a shell prompt and its session is not running
#   RUNNING                  that session already has a claude attached somewhere; left alone
#   BUSY                     something other than a shell is in the foreground; left alone
#   DORMANT                  Rex has not started the pane's terminal yet: open that session in
#                            Rex.app (click it in the sidebar), then run this again
#   NO SESSION               no transcript names this pane (it never ran Claude)
#   DATALESS                 the project's .claude/settings.local.json is still an iCloud
#                            placeholder after 60s of brctl download; resuming would hang
# Exit: 0 done, 1 a pane needs attention (DORMANT, DATALESS, or a failed verify), 2 bad usage.
set -uo pipefail

go=0; verify=0
while [ $# -gt 0 ]; do
  case "$1" in
    --go) go=1 ;;
    --verify) verify="${2:?--verify needs seconds}"; shift ;;
    -h|--help) sed -n '2,/^set -uo/p' "$0" | sed '$d; s/^# \{0,1\}//'; exit 0 ;;
    *) echo "unknown argument: $1" >&2; exit 2 ;;
  esac
  shift
done
for c in rex jq rg sessions; do command -v "$c" >/dev/null || { echo "missing: $c" >&2; exit 1; }; done

projects="${CLAUDE_CONFIG_DIR:-$HOME/.claude}/projects"
tmp=$(mktemp -d); trap 'rm -rf "$tmp"' EXIT
attention=0

# transcript -> the last pane it was started in; then pane -> newest such transcript
# Anchored on the hook's REX_SESSION line, so a transcript that merely quotes a pane id
# (a restore session listing every pane, say) is not taken for that pane's session.
rg -o --max-depth 2 --glob '*.jsonl' -r '$1' 'REX_SESSION=session:[0-9a-f-]{36}\\nREX_BLOCK=(block:[0-9a-f-]{36})' "$projects" \
  | awk '{ i=index($0, ":block:"); last[substr($0, 1, i-1)]=substr($0, i+1) } END { for (f in last) print last[f] "\t" f }' \
  > "$tmp/map"
while IFS=$'\t' read -r blk f; do
  m=$(stat -f %m "$f" 2>/dev/null || stat -c %Y "$f")
  printf '%s\t%s\t%s\n' "$blk" "$m" "$f"
done < "$tmp/map" | sort -t$'\t' -k1,1 -k2,2nr | awk -F'\t' '!seen[$1]++' > "$tmp/latest"

sessions ls --running -n 0 --json | jq -r '.[].id' > "$tmp/running"
: > "$tmp/resumed"

dataless() { [ "$(uname)" = Darwin ] && [ -e "$1" ] && ls -lO "$1" | grep -q dataless; }

report() { printf '%-16s %-7s %-9s %-14s %s\n' "$1" "$2" "$3" "$4" "$5"; }
report SESSION PANE CLAUDE STATUS DETAIL

while IFS=$'\t' read -r sid label <&3; do
  while read -r blk <&4; do
    short=${blk: -6}
    if [ "$blk" = "${REX_BLOCK:-}" ]; then report "$label" "$short" - SKIPPED "this pane"; continue; fi
    line=$(grep -F "$blk"$'\t' "$tmp/latest" | head -1)
    if [ -z "$line" ]; then report "$label" "$short" - "NO SESSION" ""; continue; fi
    f=$(cut -f3 <<<"$line"); id=$(basename "$f" .jsonl)
    cwd=$(rg -m1 -o '"cwd":"[^"]*"' "$f" | head -1 | sed 's/^"cwd":"//; s/"$//')
    if grep -qx "$id" "$tmp/running"; then report "$label" "$short" "${id:0:8}" RUNNING "${cwd##*/}"; continue; fi
    if ! proc=$(rex block call -s "$sid" -b "$blk" process </dev/null 2>/dev/null); then
      report "$label" "$short" "${id:0:8}" DORMANT "open session '$label' in Rex.app, then rerun"; attention=1; continue
    fi
    fg=$(jq -r '.foreground.argv0 // .foreground.name // ""' <<<"$proc"); fg=${fg#-}
    case "${fg##*/}" in
      zsh|bash|fish|sh) ;;
      *) report "$label" "$short" "${id:0:8}" BUSY "$fg in the foreground"; continue ;;
    esac
    settings="$cwd/.claude/settings.local.json"
    if dataless "$settings"; then
      if [ $go = 1 ]; then
        brctl download "$settings" 2>/dev/null
        for _ in $(seq 60); do dataless "$settings" || break; sleep 1; done
      fi
      if [ $go = 0 ]; then
        report "$label" "$short" "${id:0:8}" "WOULD RESUME" "${cwd##*/} (settings is an iCloud placeholder; --go fetches it)"; continue
      fi
      if dataless "$settings"; then
        report "$label" "$short" "${id:0:8}" DATALESS "$settings (brctl download it)"; attention=1; continue
      fi
    fi
    if [ $go = 1 ]; then
      rex send -s "$sid" -b "$blk" "sessions resume $id" </dev/null >/dev/null \
        && rex send-key -s "$sid" -b "$blk" enter </dev/null >/dev/null \
        && { report "$label" "$short" "${id:0:8}" RESUMED "${cwd##*/}"; printf '%s\t%s\t%s\n' "$id" "$label" "$short" >> "$tmp/resumed"; } \
        || { report "$label" "$short" "${id:0:8}" FAILED "rex send failed"; attention=1; }
    else
      report "$label" "$short" "${id:0:8}" "WOULD RESUME" "${cwd##*/}"
    fi
  done 4< <(rex block ls -s "$sid" --json </dev/null | jq -r '.blocks[] | select(.flavor == "com.superlogical.terminal.shell") | .block_id')
done 3< <(rex session ls --json </dev/null | jq -r '.sessions[] | [.session_id, .label] | @tsv')

if [ $go = 1 ] && [ "$verify" -gt 0 ] && [ -s "$tmp/resumed" ]; then
  echo; echo "waiting ${verify}s, then checking..."; sleep "$verify"
  sessions ls --running -n 0 --json | jq -r '.[] | [.id, (.running.status // "null")] | @tsv' > "$tmp/now"
  while IFS=$'\t' read -r id label short; do
    st=$(awk -F'\t' -v i="$id" '$1 == i { print $2 }' "$tmp/now")
    if [ -z "$st" ]; then report "$label" "$short" "${id:0:8}" "NOT RUNNING" "look at the pane: rex capture -s <session> -b $short"; attention=1
    else report "$label" "$short" "${id:0:8}" LOADED "status $st"; fi
  done < "$tmp/resumed"
fi
exit $attention
