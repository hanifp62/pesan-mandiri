#!/usr/bin/env bash
# Runs the security harness (BUILD_SPEC 8.B) against a disposable Pesan Mandiri server.
#
# Usage: tests/security/run.sh [BINARY]
#
# Without BINARY it builds the release binary first:
#   cargo build --release -p pos-server --locked   (into $CARGO_TARGET_DIR, default target/)
# then starts BINARY with the test configuration of BUILD_SPEC 13.2 (POS_ENV=test POS_DEMO=true
# POS_TEST_FIXTURES=true, simulator) on 127.0.0.1:$PORT with a fresh data directory, waits for
# /healthz, runs tests/security/harness.sh against it and stops the server on exit, whatever
# happens. Everything goes to a log file whose path is printed first; the FAIL and SUMMARY lines
# are repeated on the console at the end. The exit status is the harness's: 1 when a MUST check
# failed, 0 when every MUST check that ran passed, 2 on a usage or startup error.
#
# Environment:
#   PORT              port of the server under test (default 7402)
#   RUN_DIR           directory for the log, the data directory and the harness work files
#                     (default: a new temporary directory; it is kept for the evidence)
#   CARGO_TARGET_DIR  build directory when BINARY is not given (default: <repo>/target)
#   HARNESS_SECTIONS, HTTP_TIMEOUT, STAGING_HOST, STAGING_SLUG  passed to harness.sh

set -euo pipefail
umask 077

SCRIPT_DIR=$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")" && pwd -P)
REPO_ROOT=$(cd -- "$SCRIPT_DIR/../.." && pwd -P)
PORT=${PORT:-7402}

case ${1:-} in
    -h | --help)
        sed -n '2,21p' "$0" | sed 's/^# \{0,1\}//'
        exit 0
        ;;
esac

case $PORT in '' | *[!0-9]*)
    printf 'run.sh: PORT must be a number, got %s\n' "$PORT" >&2
    exit 2
    ;;
esac

if [ -n "${RUN_DIR:-}" ]; then
    mkdir -p "$RUN_DIR"
else
    RUN_DIR=$(mktemp -d "${TMPDIR:-/tmp}/pm-security.XXXXXX")
fi
RUN_DIR=$(cd -- "$RUN_DIR" && pwd -P)
LOG="$RUN_DIR/run.log"
DATA="$RUN_DIR/data"
SERVER_LOG="$RUN_DIR/server.log"
WORK="$RUN_DIR/work"
SERVER_PID=""

exec 3>&1
printf 'security run: log %s\n' "$LOG"
exec >"$LOG" 2>&1

note() {
    printf '# run.sh %s: %s\n' "$(date '+%H:%M:%S')" "$*"
}

# Stops the server (TERM, then KILL after 15 s) and any auxiliary server or stream capture the
# harness left behind (only pesan-mandiri and curl processes from its pid file).
stop_all() {
    local pid comm i=0
    if [ -n "$SERVER_PID" ] && kill -0 "$SERVER_PID" 2>/dev/null; then
        kill -TERM "$SERVER_PID" 2>/dev/null || true
        while kill -0 "$SERVER_PID" 2>/dev/null && [ "$i" -lt 150 ]; do
            sleep 0.1
            i=$((i + 1))
        done
        kill -KILL "$SERVER_PID" 2>/dev/null || true
        wait "$SERVER_PID" 2>/dev/null || true
        note "server $SERVER_PID stopped"
    fi
    if [ -s "$WORK/background.pids" ]; then
        while read -r pid; do
            [ -n "$pid" ] || continue
            comm=$(ps -o comm= -p "$pid" 2>/dev/null || true)
            case $comm in
                *pesan-mandiri* | *curl*) kill -KILL "$pid" 2>/dev/null || true ;;
            esac
        done <"$WORK/background.pids"
    fi
    if command -v lsof >/dev/null 2>&1 && lsof -nP -iTCP:"$PORT" -sTCP:LISTEN >/dev/null 2>&1; then
        note "warning: port $PORT is still in use"
    fi
}

finish() {
    local rc=$?
    stop_all
    {
        printf '\n'
        { grep -E '^(FAIL|SUMMARY) ' "$LOG" || true; }
        printf 'security run: exit %s, log %s\n' "$rc" "$LOG"
    } >&3
    exit "$rc"
}
trap finish EXIT
trap 'exit 130' INT
trap 'exit 143' TERM

BIN=${1:-}
if [ -z "$BIN" ]; then
    if [ -f "$HOME/.cargo/env" ]; then
        # shellcheck disable=SC1091
        . "$HOME/.cargo/env"
    fi
    export CARGO_BUILD_JOBS=${CARGO_BUILD_JOBS:-4}
    TARGET=${CARGO_TARGET_DIR:-$REPO_ROOT/target}
    note "building pos-server (release, --locked) into $TARGET"
    if ! (cd "$REPO_ROOT" && CARGO_TARGET_DIR="$TARGET" cargo build --release -p pos-server --locked); then
        note "the release build failed"
        exit 2
    fi
    BIN="$TARGET/release/pesan-mandiri"
fi
if [ ! -x "$BIN" ]; then
    note "not an executable: $BIN"
    exit 2
fi
BIN=$(cd -- "$(dirname -- "$BIN")" && pwd -P)/$(basename -- "$BIN")

if command -v lsof >/dev/null 2>&1 && lsof -nP -iTCP:"$PORT" -sTCP:LISTEN >/dev/null 2>&1; then
    note "port $PORT is already in use; set PORT to a free port"
    exit 2
fi
if [ "$(curl -s --max-time 2 -o /dev/null -w '%{http_code}' "http://127.0.0.1:$PORT/healthz" 2>/dev/null || true)" != 000 ]; then
    note "something already answers on 127.0.0.1:$PORT"
    exit 2
fi

rm -rf "$DATA" "$WORK"
mkdir -p "$DATA"
chmod 700 "$DATA"
: >"$SERVER_LOG"
note "starting $BIN on 127.0.0.1:$PORT (POS_ENV=test POS_DEMO=true POS_TEST_FIXTURES=true, data $DATA)"
(
    cd "$RUN_DIR" &&
        exec env -i PATH="$PATH" HOME="$HOME" \
            POS_ENV=test POS_DEMO=true POS_TEST_FIXTURES=true \
            POS_BIND="127.0.0.1:$PORT" POS_PUBLIC_BASE_URL="http://127.0.0.1:$PORT" \
            POS_DATABASE_URL="sqlite://$DATA/pos.db" POS_UPLOAD_DIR="$DATA/uploads" \
            POS_LOG="${POS_LOG:-info,sqlx=warn,tower_http=info}" \
            "$BIN"
) >"$SERVER_LOG" 2>&1 </dev/null &
SERVER_PID=$!

i=0
until [ "$(curl -s --max-time 2 -o /dev/null -w '%{http_code}' "http://127.0.0.1:$PORT/healthz" 2>/dev/null || true)" = 200 ]; do
    if ! kill -0 "$SERVER_PID" 2>/dev/null; then
        note "the server exited before /healthz answered; last log lines:"
        tail -n 20 "$SERVER_LOG" || true
        SERVER_PID=""
        exit 2
    fi
    if [ "$i" -ge 900 ]; then
        note "no /healthz answer within 90 s"
        exit 2
    fi
    sleep 0.1
    i=$((i + 1))
done
note "server $SERVER_PID is up"

rc=0
env BASE="http://127.0.0.1:$PORT" POS_LOG_FILE="$SERVER_LOG" POS_DB_FILE="$DATA/pos.db" \
    POS_BIN="$BIN" POS_SERVER_PID="$SERVER_PID" POS_UPLOAD_DIR="$DATA/uploads" \
    HARNESS_WORK="$WORK" REPO_ROOT="$REPO_ROOT" \
    bash "$SCRIPT_DIR/harness.sh" || rc=$?
note "harness exit $rc"
exit "$rc"
