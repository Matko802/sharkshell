#!/usr/bin/env bash
set -u

STATE_DIR="${XDG_STATE_HOME:-$HOME/.local/state}/sharkshell"
PID_FILE="$STATE_DIR/gamescope-clipboard.pid"
LOCK_FILE="$STATE_DIR/gamescope-clipboard.lock"
mkdir -p "$STATE_DIR" 2>/dev/null

gamescope_display() {
  local pid sock
  pid=$(pgrep -n -x gamescope-wl 2>/dev/null)
  [ -n "$pid" ] || return 1
  sock=$(ss -xlp 2>/dev/null | grep -F "pid=$pid," | grep -oE '/tmp/\.X11-unix/X[0-9]+' | head -n1)
  [ -n "$sock" ] || return 1
  printf ':%s\n' "${sock##*X}"
}

push_once() {
  local host display guest host_size guest_size
  host=$(timeout 2 wl-paste --type text --no-newline 2>/dev/null)
  [ -n "$host" ] || return 0
  display=$(gamescope_display) || return 0
  guest=$(DISPLAY="$display" timeout 2 xclip -selection clipboard -o 2>/dev/null) || guest=""
  [ "$guest" = "$host" ] && return 0
  host_size=$(printf '%s' "$host" | wc -c)
  guest_size=$(printf '%s' "$guest" | wc -c)
  if [ "$host_size" -ge 8192 ] && [ "$guest_size" -gt "$host_size" ] \
      && [ "${guest#"$host"}" != "$guest" ]; then
    return 0
  fi
  (
    exec 9>&-
    printf '%s' "$host" | DISPLAY="$display" xclip -selection clipboard -i 2>/dev/null
  )
}

case "${1:-}" in
  --push)
    exec 9>"$LOCK_FILE"
    flock -w 2 9 || exit 0
    push_once
    ;;
  --start)
    if [ -f "$PID_FILE" ] && kill -0 "$(cat "$PID_FILE" 2>/dev/null)" 2>/dev/null; then
      exit 0
    fi
    echo "$$" > "$PID_FILE"
    wl-paste --type text --no-newline --watch "$0" --push &
    WATCH_PID=$!
    trap 'kill "$WATCH_PID" 2>/dev/null; rm -f "$PID_FILE"' EXIT
    wait "$WATCH_PID"
    ;;
  *)
    exit 0
    ;;
esac
