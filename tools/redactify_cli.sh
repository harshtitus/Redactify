#!/bin/sh
# Redactify CLI shim for the test-suite adapter on macOS and Linux; the Windows
# one is redactify_cli.cmd. Forwards every argument to `python -m redactify`.
#
#     REDACTIFY_ENGINE=cli REDACTIFY_BIN="$PWD/tools/redactify_cli.sh"

# The output holds block characters that a non-UTF-8 locale cannot encode.
PYTHONUTF8=1 exec "$(dirname "$0")/../.venv/bin/python" -m redactify "$@"
