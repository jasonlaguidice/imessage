#!/usr/bin/env bash
# macos-launchagent.sh — run the bridge at login on macOS via a LaunchAgent.
#
#   scripts/macos-launchagent.sh install   [--binary PATH] [--config PATH] [--label LABEL]
#   scripts/macos-launchagent.sh uninstall [--label LABEL]
#   scripts/macos-launchagent.sh status    [--label LABEL]
#   scripts/macos-launchagent.sh print     [--binary PATH] [--config PATH] [--label LABEL]
#
# `print` writes the plist to stdout and touches nothing (no launchctl), so it
# can be inspected or linted anywhere.
#
# Defaults: --binary is matrix-rustpush.app/Contents/MacOS/matrix-rustpush next
# to this script's parent directory (the layout of both `make build` and the
# release tarball); --config is ./config.yaml. The bridge runs with the config's
# directory as its working directory, so a relative sqlite path in the config
# keeps resolving the way it does when you start the bridge by hand.
#
# A LaunchAgent only runs while the user is logged in. Stdout/stderr go to
# ~/Library/Logs/matrix-rustpush/.

set -euo pipefail

LABEL="org.shadowdrake.imessage-bridge"
BINARY=""
CONFIG="config.yaml"

die() { echo "error: $*" >&2; exit 1; }

usage() { sed -n '2,19p' "$0" | sed 's/^# \{0,1\}//'; exit "${1:-0}"; }

[ $# -ge 1 ] || usage 1
CMD="$1"; shift
case "$CMD" in install|uninstall|status|print) ;; -h|--help|help) usage 0 ;; *) usage 1 ;; esac

while [ $# -gt 0 ]; do
  case "$1" in
    --binary) [ $# -ge 2 ] || die "--binary needs a value"; BINARY="$2"; shift 2 ;;
    --config) [ $# -ge 2 ] || die "--config needs a value"; CONFIG="$2"; shift 2 ;;
    --label)  [ $# -ge 2 ] || die "--label needs a value";  LABEL="$2";  shift 2 ;;
    -h|--help) usage 0 ;;
    *) die "unknown argument: $1" ;;
  esac
done

PLIST="$HOME/Library/LaunchAgents/$LABEL.plist"
LOG_DIR="$HOME/Library/Logs/matrix-rustpush"

abs_path() { # abs_path <path-to-existing-or-future-file>
  local d b
  d="$(dirname -- "$1")"; b="$(basename -- "$1")"
  [ -d "$d" ] || die "directory does not exist: $d"
  printf '%s/%s\n' "$(cd -- "$d" && pwd)" "$b"
}

xml_escape() { sed -e 's/&/\&amp;/g' -e 's/</\&lt;/g' -e 's/>/\&gt;/g'; }

resolve_binary() {
  if [ -z "$BINARY" ]; then
    local root
    root="$(cd -- "$(dirname -- "$0")/.." && pwd)"
    BINARY="$root/matrix-rustpush.app/Contents/MacOS/matrix-rustpush"
  fi
  [ -f "$BINARY" ] || die "bridge binary not found: $BINARY (build with 'make build' or pass --binary)"
  [ -x "$BINARY" ] || die "bridge binary is not executable: $BINARY"
  BINARY="$(abs_path "$BINARY")"
}

resolve_config() {
  [ -f "$CONFIG" ] || die "config not found: $CONFIG (create it with: matrix-rustpush -c config.yaml -e)"
  CONFIG="$(abs_path "$CONFIG")"
}

render_plist() {
  local bin cfg wd out err label
  bin="$(printf '%s' "$BINARY"  | xml_escape)"
  cfg="$(printf '%s' "$CONFIG"  | xml_escape)"
  wd="$(printf '%s' "$(dirname -- "$CONFIG")" | xml_escape)"
  out="$(printf '%s' "$LOG_DIR/bridge.out.log" | xml_escape)"
  err="$(printf '%s' "$LOG_DIR/bridge.err.log" | xml_escape)"
  label="$(printf '%s' "$LABEL" | xml_escape)"
  cat <<PLIST_EOF
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
    <key>Label</key>
    <string>$label</string>
    <key>ProgramArguments</key>
    <array>
        <string>$bin</string>
        <string>-c</string>
        <string>$cfg</string>
    </array>
    <key>WorkingDirectory</key>
    <string>$wd</string>
    <key>EnvironmentVariables</key>
    <dict>
        <key>PATH</key>
        <string>/opt/homebrew/bin:/opt/homebrew/sbin:/usr/local/bin:/usr/bin:/bin:/usr/sbin:/sbin</string>
    </dict>
    <key>RunAtLoad</key>
    <true/>
    <key>KeepAlive</key>
    <true/>
    <key>ThrottleInterval</key>
    <integer>10</integer>
    <key>StandardOutPath</key>
    <string>$out</string>
    <key>StandardErrorPath</key>
    <string>$err</string>
</dict>
</plist>
PLIST_EOF
}

require_macos() { [ "$(uname -s)" = "Darwin" ] || die "$CMD only works on macOS (use 'print' to render the plist elsewhere)"; }
require_user()  { [ "$(id -u)" -ne 0 ] || die "run as your normal user, not root: a LaunchAgent belongs to the logged-in user"; }

DOMAIN="gui/$(id -u)"

case "$CMD" in
  print)
    resolve_binary; resolve_config
    render_plist
    ;;
  install)
    require_macos; require_user
    resolve_binary; resolve_config
    mkdir -p "$LOG_DIR" "$(dirname -- "$PLIST")"
    render_plist > "$PLIST.tmp"
    plutil -lint "$PLIST.tmp" >/dev/null || { rm -f "$PLIST.tmp"; die "generated plist failed plutil -lint"; }
    mv "$PLIST.tmp" "$PLIST"
    # Replace a running instance, if any.
    launchctl bootout "$DOMAIN/$LABEL" 2>/dev/null || true
    launchctl bootstrap "$DOMAIN" "$PLIST"
    echo "Installed and started: $LABEL"
    echo "  plist:   $PLIST"
    echo "  logs:    $LOG_DIR/bridge.{out,err}.log"
    echo "  restart: launchctl kickstart -k $DOMAIN/$LABEL"
    echo "  stop:    $0 uninstall"
    ;;
  uninstall)
    require_macos; require_user
    launchctl bootout "$DOMAIN/$LABEL" 2>/dev/null || true
    rm -f "$PLIST"
    echo "Stopped and removed: $LABEL (logs in $LOG_DIR left in place)"
    ;;
  status)
    require_macos; require_user
    if launchctl print "$DOMAIN/$LABEL" >/dev/null 2>&1; then
      launchctl print "$DOMAIN/$LABEL" | grep -E '^\s*(state|pid|last exit code|program) ' || true
    else
      echo "$LABEL is not loaded"
      [ -f "$PLIST" ] && echo "(plist exists at $PLIST; run '$0 install' to load it)"
      exit 1
    fi
    ;;
esac
