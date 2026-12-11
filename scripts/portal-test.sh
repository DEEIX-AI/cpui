#!/bin/sh
# Tests following the desktop's appearance and font settings, file dialogs, global shortcuts and
# status icons on Linux against a mock desktop portal and a mock panel for status icons:
#   scripts/portal-test.sh [cargo test options]
# Needs dbus (dbus-run-session), python3-dbus and python3-gi.
set -eu
cd "$(dirname "$0")/.."
dbus-run-session -- sh -c '
    python3 scripts/mock_portal.py &
    portal=$!
    python3 scripts/mock_status_notifier.py &
    panel=$!
    sleep 1
    cargo test -p cpui --lib "$@" platform::linux -- --include-ignored
    status=$?
    cargo test -p cpui-desktop --lib "$@" -- --include-ignored portal tray || status=$?
    kill $portal $panel
    exit $status
' sh "$@"
