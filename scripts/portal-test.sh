#!/bin/sh
# Tests following the desktop's appearance and font settings, file dialogs and global shortcuts on
# Linux against a mock desktop portal:
#   scripts/portal-test.sh [cargo test options]
# Needs dbus (dbus-run-session), python3-dbus and python3-gi.
set -eu
cd "$(dirname "$0")/.."
dbus-run-session -- sh -c '
    python3 scripts/mock_portal.py &
    portal=$!
    sleep 1
    cargo test -p cpui --lib "$@" platform::linux -- --include-ignored
    status=$?
    cargo test -p cpui-desktop --lib "$@" portal -- --include-ignored || status=$?
    kill $portal
    exit $status
' sh "$@"
