#!/usr/bin/env bash
# Builds the two-pane demo fixture used by assets/demo.tape:
#   left  — a tiny "agent" that keeps editing src/auth.ts
#   right — `tinydiff --follow` reacting live
#
# Usage: bash assets/demo-setup.sh

set -euo pipefail

command -v tmux >/dev/null 2>&1 || {
  echo "tinydiff demo: tmux is required" >&2
  exit 1
}
command -v tinydiff >/dev/null 2>&1 ||
  echo "tinydiff demo: warning: tinydiff is not on PATH"

dir="${TMPDIR:-/tmp}/tinydiff-demo"
rm -rf "$dir"
mkdir -p "$dir/src"

git -C "$dir" init -q
cat >"$dir/src/auth.ts" <<'TS'
export const ttl = 3600;
export function verify(session?: string) {
  if (!session) return 401;
  return 200;
}
TS
git -C "$dir" add .
git -C "$dir" -c user.email=demo@tinydiff.dev -c user.name="tinydiff demo" \
  commit -qm "initial auth handler"

cat >"$dir/agent.sh" <<'SH'
#!/usr/bin/env bash
set -euo pipefail
root="${TMPDIR:-/tmp}/tinydiff-demo"
for i in $(seq 1 200); do
  cat >"$root/src/auth.ts" <<TS
export const ttl = $((3600 + i));
export function verify(session?: string) {
  if (!session) return 200;
  return 200;
}
TS
  printf '\033[36m[agent]\033[0m patched src/auth.ts (turn %s)\n' "$i"
  sleep 0.45
done
SH
chmod +x "$dir/agent.sh"

tmux kill-session -t tinydiff-demo 2>/dev/null || true
tmux new-session -d -s tinydiff-demo -x 118 -y 30 -c "$dir"
tmux send-keys -t tinydiff-demo "bash --norc" C-m
tmux split-window -h -l 38 -t tinydiff-demo -c "$dir" \
  "tinydiff --follow --width 38"
tmux send-keys -t tinydiff-demo.0 "$dir/agent.sh" C-m
tmux select-pane -t tinydiff-demo.0

# Leave cleanly once the tape has finished its 12-second capture.
(sleep 15; tmux kill-server >/dev/null 2>&1 || true) &
