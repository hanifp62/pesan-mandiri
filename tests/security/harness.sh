#!/usr/bin/env bash
# Pesan Mandiri security harness (BUILD_SPEC 8.B).
#
# The bash harness of docs/research/06-security.md section 5, adapted to the contract: the
# renames of BUILD_SPEC 5.8, every fixture value (tokens, ids, staff codes and PINs, outlet
# slugs) read from GET /_test/fixtures (3.9.3) at start, and the three tightened checks of 8.B
# (SEC-58 per-message key lists of 6.4 with the subset relation, SEC-83 receipt grep of both
# canaries, SEC-81 grep of the C10 Midtrans sentence). tests/security/run.sh builds, starts and
# stops a disposable server and calls this script; README.md maps every check to its SEC id and
# BUILD_SPEC section.
#
# Required inputs (environment):
#   BASE            origin under test, loopback only, for example http://127.0.0.1:7402
#   POS_LOG_FILE    file that receives the server's stdout and stderr (JSON lines, 2.12)
#   POS_DB_FILE     the server's SQLite file (POS_DATABASE_URL without "sqlite://")
#   POS_BIN         the pesan-mandiri binary (startup refusals, auxiliary servers, audit CLI)
#   POS_SERVER_PID  process id of the server under test (memory check of SEC-56)
# Optional inputs:
#   POS_UPLOAD_DIR    the server's upload directory (file modes, SEC-56 and SEC-74)
#   HARNESS_WORK      work directory (default: a new temporary directory)
#   HARNESS_SECTIONS  comma-separated subset of the sections in SECTIONS below (default: all)
#   HTTP_TIMEOUT      seconds per request (default 20)
#   STAGING_HOST      HTTPS host of a staging deployment for the staging-only parts of SEC-71
#                     and SEC-73 (06 section 11 item 9); STAGING_SLUG names its outlet (demo)
#   HARNESS_ALLOW_REMOTE=1  permits a non-loopback BASE. Never aim the harness at a real
#                     outlet: it locks accounts, resets PINs, voids orders and moves the clock.
#
# Output: one line per check, "PASS|FAIL|SKIP <SEC-id> <MUST|SHOULD> <short text>", followed
# by " -- <evidence>" on failures and skips. Lines starting with "#" are progress notes; the run
# ends with SUMMARY lines. Exit status: 1 when any MUST check fails, 2 on a usage error, else 0.

set -euo pipefail
umask 077
export LC_ALL=C

SCRIPT_DIR=$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")" && pwd -P)
REPO_ROOT=${REPO_ROOT:-$(cd -- "$SCRIPT_DIR/../.." && pwd -P)}
HTTP_TIMEOUT=${HTTP_TIMEOUT:-20}
SECTIONS="static ids orders cash state payments auth browser content realtime pwa admin limits privacy startup data clock logs staging"

die() {
    printf 'harness: %s\n' "$*" >&2
    exit 2
}

for var in BASE POS_LOG_FILE POS_DB_FILE POS_BIN POS_SERVER_PID; do
    if [ -z "${!var:-}" ]; then
        die "missing required variable $var (see the header of this file)"
    fi
done

BASE=${BASE%/}
case $BASE in
    http://127.0.0.1 | http://127.0.0.1:* | http://localhost | http://localhost:*) ;;
    *)
        if [ "${HARNESS_ALLOW_REMOTE:-0}" != 1 ]; then
            die "BASE must be a loopback http origin, got $BASE (HARNESS_ALLOW_REMOTE=1 only for a disposable server)"
        fi
        ;;
esac
HOSTPORT=${BASE#*://}
HOST_ONLY=${HOSTPORT%%:*}

for tool in curl jq sqlite3 python3 openssl awk sed grep od ps cmp tr cut wc; do
    command -v "$tool" >/dev/null 2>&1 || die "missing tool: $tool"
done
[ -x "$POS_BIN" ] || die "POS_BIN is not an executable file: $POS_BIN"
[ -f "$POS_DB_FILE" ] || die "POS_DB_FILE does not exist: $POS_DB_FILE"
[ -f "$POS_LOG_FILE" ] || die "POS_LOG_FILE does not exist: $POS_LOG_FILE"
kill -0 "$POS_SERVER_PID" 2>/dev/null || die "POS_SERVER_PID $POS_SERVER_PID is not running"

if [ -n "${HARNESS_WORK:-}" ]; then
    T=$HARNESS_WORK
    mkdir -p "$T"
else
    T=$(mktemp -d "${TMPDIR:-/tmp}/pm-harness.XXXXXX")
fi
mkdir -p "$T/acct" "$T/ev" "$T/aux" "$T/fx" "$T/sse"
RESULTS="$T/results.txt"
PIDS="$T/background.pids"
RB="$T/last.body"
RH="$T/last.headers"
: >"$RESULTS"
: >"$PIDS"
: >"$T/unpaid.list"
: >"$T/tokens.list"
: >"$T/bills.list"
: >"$RB"
: >"$RH"
O_H="Origin: $BASE"
J_H='Content-Type: application/json'
PEPPER=$(openssl rand -base64 32)
CUSTOMER_PP='camera=(), microphone=(), geolocation=(), payment=(), usb=()'
KASIR_PP='camera=(self), microphone=(), geolocation=(), payment=(), usb=()'
TV_PP='camera=(), microphone=(), geolocation=(), payment=(), usb=(), fullscreen=(self), screen-wake-lock=(self)'
CSP_8G="default-src 'none'; script-src 'self'; style-src 'self'; img-src 'self' blob:; font-src 'self'; connect-src 'self'; media-src 'self'; manifest-src 'self'; worker-src 'self'; form-action 'self'; frame-ancestors 'none'; base-uri 'none'; object-src 'none'; require-trusted-types-for 'script'; trusted-types pm-sw"
MIDTRANS_SENTENCE='Midtrans hanya menerima nomor referensi pembayaran dan jumlah yang dibayar.'

# Stops every auxiliary server and stream capture this run started (their ids are in $PIDS;
# only pesan-mandiri and curl processes are signalled, so a reused id is never hit).
cleanup() {
    local pid comm
    if [ -s "$PIDS" ]; then
        while read -r pid; do
            [ -n "$pid" ] || continue
            comm=$(ps -o comm= -p "$pid" 2>/dev/null || true)
            case $comm in
                *pesan-mandiri* | *curl*) kill -TERM "$pid" 2>/dev/null || true ;;
            esac
        done <"$PIDS"
        sleep 1
        while read -r pid; do
            [ -n "$pid" ] || continue
            comm=$(ps -o comm= -p "$pid" 2>/dev/null || true)
            case $comm in
                *pesan-mandiri* | *curl*) kill -KILL "$pid" 2>/dev/null || true ;;
            esac
        done <"$PIDS"
    fi
}
trap cleanup EXIT
trap 'exit 130' INT
trap 'exit 143' TERM

# ---------------------------------------------------------------- results

record() {
    local status=$1 id=$2 level=$3 text=$4 evidence=${5:-} line
    line="$status $id $level $text"
    if [ -n "$evidence" ]; then
        evidence=$(printf '%s' "$evidence" | tr '\r\n\t' '   ' | cut -c1-300)
        line="$line -- $evidence"
    fi
    printf '%s\n' "$line" | tee -a "$RESULTS"
}

pass() { record PASS "$1" "$2" "$3"; }

skip() { record SKIP "$1" "$2" "$3" "${4:-}"; }

# A failure also keeps the last response (body and headers) under $T/ev for triage.
fail() {
    record FAIL "$1" "$2" "$3" "${4:-}"
    local n
    n=$(wc -l <"$RESULTS" | tr -d ' ')
    cp "$RB" "$T/ev/$1.$n.body" 2>/dev/null || true
    cp "$RH" "$T/ev/$1.$n.headers" 2>/dev/null || true
}

# verdict ID LEVEL TEXT OK [EVIDENCE]: OK is 0 for a pass (see is).
verdict() {
    if [ "$4" = 0 ]; then
        pass "$1" "$2" "$3"
    else
        fail "$1" "$2" "$3" "${5:-}"
    fi
}

# ---------------------------------------------------------------- http, json, database

# http METHOD URL [curl args...]: sets HTTP_STATUS; body in $RB, headers in $RH.
http() {
    local method=$1 url=$2
    shift 2
    : >"$RB"
    : >"$RH"
    HTTP_STATUS=$(curl -sS --max-time "$HTTP_TIMEOUT" -o "$RB" -D "$RH" -w '%{http_code}' \
        -X "$method" "$@" "$url" </dev/null 2>>"$T/curl.err") || HTTP_STATUS=000
}

# Status code only, the last response files untouched.
code_of() {
    curl -sS --max-time "$HTTP_TIMEOUT" -o /dev/null -w '%{http_code}' "$@" </dev/null 2>>"$T/curl.err" || echo 000
}

# Value of the last header NAME (case-insensitive) of the last response.
hdr() {
    { grep -i "^$1:" "$RH" || true; } | tail -n 1 | cut -d: -f2- | tr -d '\r' |
        sed 's/^[[:space:]]*//; s/[[:space:]]*$//'
}

hdr_lines() {
    { grep -i "^$1:" "$RH" || true; } | tr -d '\r'
}

jbody() {
    jq -r "$1" "$RB" 2>/dev/null || true
}

ecode() {
    jq -r '.error.code // empty' "$RB" 2>/dev/null || true
}

# Occurrences of an extended regex, or of a fixed string, in the last body.
bcount() {
    { grep -aoE -- "$1" "$RB" || true; } | wc -l | tr -d ' '
}

fcount() {
    { grep -aoF -- "$1" "$RB" || true; } | wc -l | tr -d ' '
}

fcount_file() {
    { grep -aoF -- "$1" "$2" || true; } | wc -l | tr -d ' '
}

idem() {
    od -An -N16 -tx1 /dev/urandom | tr -d ' \n'
}

rand_token() {
    openssl rand -base64 16 | tr '+/' '-_' | tr -d '=\n'
}

now_ms() {
    python3 -I -c 'import time; print(int(time.time() * 1000))'
}

free_port() {
    python3 -I -c 'import socket; s = socket.socket(); s.bind(("127.0.0.1", 0)); print(s.getsockname()[1]); s.close()'
}

file_mode() {
    if [ "$(uname -s)" = "Darwin" ]; then
        stat -f '%Lp' "$1" 2>/dev/null || echo missing
    else
        stat -c '%a' "$1" 2>/dev/null || echo missing
    fi
}

track() {
    printf '%s\n' "$1" >>"$PIDS"
}

# Read-only query of the server database (WAL readers do not block the server).
sql() {
    sqlite3 -readonly -cmd '.timeout 5000' "$POS_DB_FILE" "$1" 2>>"$T/sql.err" || true
}

# Writing statement; SQL_RC and SQL_OUT (stdout and stderr) for the trigger and CHECK tests.
sql_rw() {
    SQL_RC=0
    SQL_OUT=$(sqlite3 -cmd '.timeout 5000' "$POS_DB_FILE" "$1" 2>&1) || SQL_RC=$?
}

# ---------------------------------------------------------------- test hooks (5.7)

hook() {
    local body=${2:-}
    if [ -z "$body" ]; then body='{}'; fi
    http POST "$BASE$1" -H "$O_H" -H "$J_H" --data-binary "$body"
}

reset_limits() { hook /_test/reset-limits; }

advance_minutes() { hook /_test/advance-clock "{\"minutes\":$1}"; }

advance_ms() { hook /_test/advance-clock "{\"ms\":$1}"; }

run_jobs() { hook /_test/run-jobs "${1:-}"; }

# ---------------------------------------------------------------- staff sessions

acct_set() { printf '%s' "$3" >"$T/acct/$1.$2"; }

acct() { cat "$T/acct/$1.$2" 2>/dev/null || true; }

jar() { printf '%s' "$T/acct/$1.jar"; }

# login_api ALIAS [SESSION]: JSON login with the fixture account ALIAS; SESSION (default ALIAS)
# keeps the cookie jar, the csrf_token for X-CSRF-Token, the staff id and the display name.
login_api() {
    local alias=$1 session=${2:-$1} body
    body=$(jq -nc --arg c "$(acct "$alias" code)" --arg p "$(acct "$alias" pin)" \
        --arg s "$(acct "$alias" slug)" '{staff_code: $c, outlet_slug: $s, pin: $p}')
    rm -f "$(jar "$session")"
    http POST "$BASE/api/staff/login" -c "$(jar "$session")" -H "$O_H" -H "$J_H" --data-binary "$body"
    if [ "$HTTP_STATUS" = 200 ]; then
        acct_set "$session" csrf "$(jbody '.csrf_token // empty')"
        acct_set "$session" id "$(jbody '.staff.staff_id // empty')"
        acct_set "$session" name "$(jbody '.staff.display_name // empty')"
    fi
}

# sreq SESSION METHOD PATH [curl args...]: the session cookie, Origin and X-CSRF-Token.
sreq() {
    local session=$1 method=$2 path=$3
    shift 3
    http "$method" "$BASE$path" -b "$(jar "$session")" -H "$O_H" \
        -H "X-CSRF-Token: $(acct "$session" csrf)" "$@"
}

jar_value() {
    awk -v n="$2" '$6 == n { v = $7 } END { print v }' "$1" 2>/dev/null || true
}

# login_page JARFILE [QUERY]: GET /staff/login; PRE_CSRF is the rendered pre-session _csrf.
login_page() {
    rm -f "$1"
    http GET "$BASE/staff/login${2:-}" -c "$1"
    PRE_CSRF=$({ sed -n 's/.*name="_csrf" value="\([^"]*\)".*/\1/p' "$RB" || true; } | head -n 1)
}

# login_form JARFILE CODE PIN SLUG [NEXT]: the form fallback with the pre-session pair.
login_form() {
    if [ -n "${5:-}" ]; then
        http POST "$BASE/staff/login" -b "$1" -H "$O_H" --data-urlencode "staff_code=$2" \
            --data-urlencode "outlet_slug=$4" --data-urlencode "pin=$3" \
            --data-urlencode "next=$5" --data-urlencode "_csrf=$PRE_CSRF"
    else
        http POST "$BASE/staff/login" -b "$1" -H "$O_H" --data-urlencode "staff_code=$2" \
            --data-urlencode "outlet_slug=$4" --data-urlencode "pin=$3" \
            --data-urlencode "_csrf=$PRE_CSRF"
    fi
}

# The _csrf of a staff page (session-bound, 4.7) from the last body.
page_csrf() {
    { sed -n 's/.*name="_csrf" value="\([^"]*\)".*/\1/p' "$RB" || true; } | head -n 1
}

# ---------------------------------------------------------------- customer orders

ctx_table() { jq -nc --arg t "$1" '{kind: "table", table_token: $t}'; }

ctx_counter() { jq -nc --arg s "$1" '{kind: "counter", outlet_slug: $s}'; }

# line_of ITEM QTY OPTIONS_JSON [NOTE]
line_of() {
    jq -nc --arg i "$1" --argjson q "$2" --argjson o "$3" --arg n "${4:-}" \
        '[{item_id: $i, qty: $q, option_ids: $o} + (if $n == "" then {} else {note: $n} end)]'
}

# order_body CTX METHOD LINES EXPECTED NICKNAME (a counter context is takeaway only, 5.3)
order_body() {
    local mode=dine_in
    case $1 in *'"counter"'*) mode=takeaway ;; esac
    jq -nc --argjson c "$1" --arg m "$mode" --arg p "$2" --argjson l "$3" --argjson e "$4" \
        --arg n "${5:-}" '{context: $c, service_mode: $m, payment_method: $p, lines: $l,
        expected_total: $e} + (if $n == "" then {} else {nickname: $n} end)'
}

# After a POST /api/orders: ORDER_TOKEN, ORDER_BILL and the bookkeeping lists.
note_order() {
    ORDER_TOKEN=""
    ORDER_BILL=""
    if [ "$HTTP_STATUS" = 201 ]; then
        ORDER_TOKEN=$(jbody '.public_token // empty')
        ORDER_BILL=$(jbody '.order.bill.code // empty')
        if [ -n "$ORDER_TOKEN" ]; then
            printf '%s\n' "$ORDER_TOKEN" >>"$T/unpaid.list"
            printf '%s\n' "$ORDER_TOKEN" >>"$T/tokens.list"
        fi
        if [ -n "$ORDER_BILL" ]; then
            printf '%s\n' "$ORDER_BILL" >>"$T/bills.list"
        fi
    fi
}

# place_order CTX METHOD LINES EXPECTED [NICKNAME] [JARFILE]
place_order() {
    local body jarfile=${6:-}
    body=$(order_body "$1" "$2" "$3" "$4" "${5:-}")
    if [ -n "$jarfile" ]; then
        http POST "$BASE/api/orders" -b "$jarfile" -c "$jarfile" -H "$O_H" -H "$J_H" \
            -H "Idempotency-Key: $(idem)" --data-binary "$body"
    else
        http POST "$BASE/api/orders" -H "$O_H" -H "$J_H" -H "Idempotency-Key: $(idem)" \
            --data-binary "$body"
    fi
    note_order
}

# Cancels every order this run left unpaid (the per-IP unpaid tracker of 4.5 holds 20).
cancel_unpaid() {
    local token
    [ -s "$T/unpaid.list" ] || return 0
    while read -r token; do
        [ -n "$token" ] || continue
        code_of -X POST -H "$O_H" -H "Idempotency-Key: $(idem)" \
            "$BASE/api/orders/$token/cancel" >/dev/null
    done <"$T/unpaid.list"
    : >"$T/unpaid.list"
}

order_state() {
    http GET "$BASE/api/orders/$1"
    jbody '(.payment_status // "?") + " " + (.status // "?")'
}

db_status() {
    sql "select status || ' ' || payment_status from orders where id = '$1'"
}

# lookup_bill SESSION CODE: BILL_ORDER_ID (one retry after a limiter reset on 429).
lookup_bill() {
    sreq "$1" GET "/api/staff/bills/$2"
    if [ "$HTTP_STATUS" = 429 ]; then
        reset_limits
        sreq "$1" GET "/api/staff/bills/$2"
    fi
    BILL_ORDER_ID=$(jbody '.order_id // empty')
}

# confirm_cash SESSION ORDER_ID AMOUNT_RECEIVED EXPECTED_TOTAL [KEY]
confirm_cash() {
    local key=${5:-}
    if [ -z "$key" ]; then key=$(idem); fi
    sreq "$1" POST "/api/staff/bills/$2/confirm-cash" -H "$J_H" -H "Idempotency-Key: $key" \
        --data-binary "{\"amount_received\":$3,\"expected_total\":$4}"
}

# customer_paid CTX LINES TOTAL [NICKNAME]: a customer cash order the cashier confirms.
customer_paid() {
    PAID_TOKEN=""
    PAID_ID=""
    PAID_ERR=""
    place_order "$1" cash "$2" "$3" "${4:-}"
    if [ "$HTTP_STATUS" != 201 ] || [ -z "$ORDER_BILL" ]; then
        PAID_ERR="order status $HTTP_STATUS $(ecode)"
        return 1
    fi
    local token=$ORDER_TOKEN
    lookup_bill KASIR_A "$ORDER_BILL"
    if [ -z "$BILL_ORDER_ID" ]; then
        PAID_ERR="bill lookup status $HTTP_STATUS $(ecode)"
        return 1
    fi
    confirm_cash KASIR_A "$BILL_ORDER_ID" "$3" "$3"
    if [ "$HTTP_STATUS" != 200 ]; then
        PAID_ERR="confirm status $HTTP_STATUS $(ecode)"
        return 1
    fi
    PAID_TOKEN=$token
    PAID_ID=$BILL_ORDER_ID
}

# counter_paid LINES TOTAL [NICKNAME]: a cashier counter order paid in cash (POST /api/staff/orders).
counter_paid() {
    local body
    body=$(jq -nc --argjson l "$1" --argjson e "$2" --arg n "${3:-}" \
        '{lines: $l, expected_total: $e, payment: {method: "cash", amount_received: $e}}
        + (if $n == "" then {} else {nickname: $n} end)')
    PAID_TOKEN=""
    PAID_ID=""
    PAID_ERR=""
    sreq KASIR_A POST /api/staff/orders -H "$J_H" -H "Idempotency-Key: $(idem)" --data-binary "$body"
    if [ "$HTTP_STATUS" != 201 ]; then
        PAID_ERR="counter order status $HTTP_STATUS $(ecode)"
        return 1
    fi
    PAID_TOKEN=$(jbody '.order.public_token // empty')
    PAID_ID=$(jbody '.order.order_id // empty')
    if [ -n "$PAID_TOKEN" ]; then
        printf '%s\n' "$PAID_TOKEN" >>"$T/tokens.list"
    fi
    [ -n "$PAID_ID" ]
}

# transition SESSION ORDER_ID EXPECTED TO (kitchen compare-and-set, 5.4)
transition() {
    sreq "$1" POST "/api/staff/orders/$2/transition" -H "$J_H" \
        --data-binary "{\"expected\":\"$3\",\"to\":\"$4\"}"
}

# item_patch SESSION ITEM_ID FIELDS_JSON: PATCH with expected_updated_at from a GET (5.8).
item_patch() {
    local updated body
    sreq "$1" GET "/api/admin/menu-items/$2"
    updated=$(jbody '.updated_at // 0')
    body=$(jq -nc --argjson f "$3" --argjson u "${updated:-0}" '$f + {expected_updated_at: $u}')
    sreq "$1" PATCH "/api/admin/menu-items/$2" -H "$J_H" --data-binary "$body"
}

# outlet_patch FIELDS_JSON: owner PATCH /api/admin/outlet with expected_updated_at.
outlet_patch() {
    local updated body
    sreq OWNER_A GET /api/admin/outlet
    updated=$(jbody '.updated_at // 0')
    body=$(jq -nc --argjson f "$1" --argjson u "${updated:-0}" '$f + {expected_updated_at: $u}')
    sreq OWNER_A PATCH /api/admin/outlet -H "$J_H" --data-binary "$body"
}

# ---------------------------------------------------------------- server-sent events

# sse_start OUTFILE SECONDS URL [curl args...]: background capture; SSE_PID.
sse_start() {
    local out=$1 secs=$2 url=$3
    shift 3
    curl -sSN --max-time "$secs" "$@" "$url" >"$out" </dev/null 2>>"$T/curl.err" &
    SSE_PID=$!
    track "$SSE_PID"
}

# One JSON object per data line, with the event name of its block (6.4: data is json_data).
sse_jsonl() {
    awk '
        BEGIN { ev = "message" }
        { sub(/\r$/, "") }
        /^$/ { ev = "message"; next }
        /^:/ { next }
        /^event:/ { ev = substr($0, 7); sub(/^ /, "", ev); next }
        /^data:/ { d = substr($0, 6); sub(/^ /, "", d); printf "{\"event\":\"%s\",\"data\":%s}\n", ev, d; next }
    ' "$1"
}

write_jq_programs() {
    cat >"$T/tv_events.jq" <<'JQ'
def top: {
  "hello": ["boot_id","seq","server_time_ms"], "ping": ["server_time_ms"], "resync": ["reason","missed"],
  "tv.order_queued": ["seq","order"], "tv.order_unready": ["seq","order"],
  "tv.order_ready": ["seq","order","call"], "tv.order_recalled": ["seq","call"],
  "tv.order_removed": ["seq","code"], "tv.settings": ["seq","outlet","settings"],
  "tv.reset": ["seq","business_date"], "tv.test": ["seq"] };
def nested: {
  "order": ["code","no","mode","at_ms"], "call": ["code","kind","at_ms","speech"],
  "outlet": ["name","logo_url","demo"],
  "settings": ["voice","new_order_chime","adaptive_volume","ready_ttl_s","theme","safe_margin_permille","reduce_motion"] };
def speech: ["lang","spoken_code","primary","repeat","recall"];
def extra($o; $l): if ($o | type) == "object" then (($o | keys) - $l) else [] end;
[ .[] | . as $m | top[$m.event] as $allowed
  | if $allowed == null then "unknown event \($m.event)"
    elif ($m.data | type) != "object" then "non-object data in \($m.event)"
    elif (extra($m.data; $allowed) | length) > 0 then "\($m.event) extra keys \(extra($m.data; $allowed))"
    else
      ( nested | to_entries[] | .key as $k | .value as $l
        | select((extra($m.data[$k]; $l) | length) > 0)
        | "\($m.event).\($k) extra keys \(extra($m.data[$k]; $l))" ),
      ( select(($m.data.call.speech? | type) == "object")
        | select((extra($m.data.call.speech; speech) | length) > 0)
        | "\($m.event).call.speech extra keys \(extra($m.data.call.speech; speech))" )
    end ]
JQ
    cat >"$T/tv_snapshot.jq" <<'JQ'
def extra($o; $l): if ($o | type) == "object" then (($o | keys) - $l) else [] end;
def report($what; $e): if ($e | length) > 0 then "\($what) extra keys \($e)" else empty end;
[ report("snapshot"; extra(.; ["v","seq","boot_id","server_time_ms","business_date","utc_offset_minutes","outlet","settings","preparing","ready","call"])),
  (.preparing[]?, .ready[]? | report("entry"; extra(.; ["code","no","mode","at_ms"]))),
  report("call"; extra(.call; ["code","kind","at_ms","speech"])),
  report("call.speech"; extra(.call.speech?; ["lang","spoken_code","primary","repeat","recall"])),
  report("outlet"; extra(.outlet; ["name","logo_url","demo"])),
  report("settings"; extra(.settings; ["voice","new_order_chime","adaptive_volume","ready_ttl_s","theme","safe_margin_permille","reduce_motion"])) ]
JQ
}

# ---------------------------------------------------------------- auxiliary servers

# aux_spawn NAME PORT [NAME=VALUE...]: POS_BIN with a clean environment, its own data
# directory and its own working directory (so no .env is read, 2.7).
aux_spawn() {
    local name=$1 port=$2
    shift 2
    AUX_DIR="$T/aux/$name"
    rm -rf "$AUX_DIR"
    mkdir -p "$AUX_DIR/data"
    chmod 700 "$AUX_DIR" "$AUX_DIR/data"
    AUX_LOG="$AUX_DIR/server.log"
    (
        cd "$AUX_DIR" &&
            exec env -i PATH="$PATH" HOME="$HOME" POS_BIND="127.0.0.1:$port" \
                POS_DATABASE_URL="sqlite://$AUX_DIR/data/pos.db" \
                POS_UPLOAD_DIR="$AUX_DIR/data/uploads" "$@" "$POS_BIN"
    ) >"$AUX_LOG" 2>&1 </dev/null &
    AUX_PID=$!
    track "$AUX_PID"
}

# aux_wait_exit SECONDS: AUX_RC is the exit status, or "running".
aux_wait_exit() {
    local i=0 limit=$(($1 * 10))
    AUX_RC=running
    while [ "$i" -lt "$limit" ]; do
        if ! kill -0 "$AUX_PID" 2>/dev/null; then
            AUX_RC=0
            wait "$AUX_PID" || AUX_RC=$?
            return 0
        fi
        sleep 0.1
        i=$((i + 1))
    done
}

aux_stop() {
    local i=0
    if kill -0 "$AUX_PID" 2>/dev/null; then
        kill -TERM "$AUX_PID" 2>/dev/null || true
        while kill -0 "$AUX_PID" 2>/dev/null && [ "$i" -lt 100 ]; do
            sleep 0.1
            i=$((i + 1))
        done
        kill -KILL "$AUX_PID" 2>/dev/null || true
    fi
    wait "$AUX_PID" 2>/dev/null || true
}

# aux_up NAME [NAME=VALUE...]: starts on $AUX_PORT and waits for /healthz (30 s); AUX_BASE.
aux_up() {
    local name=$1 i=0
    shift
    AUX_BASE="http://127.0.0.1:$AUX_PORT"
    aux_spawn "$name" "$AUX_PORT" "$@"
    while [ "$i" -lt 300 ]; do
        if ! kill -0 "$AUX_PID" 2>/dev/null; then
            return 1
        fi
        if [ "$(curl -s --max-time 2 -o /dev/null -w '%{http_code}' "$AUX_BASE/healthz" 2>/dev/null || true)" = 200 ]; then
            return 0
        fi
        sleep 0.1
        i=$((i + 1))
    done
    return 1
}

# prod_env [NAME...]: PROD holds a valid production configuration without the given names
# (POS_ENV unset proves the default is production, 06 SEC-70).
prod_env() {
    local pair name drop skipped
    PROD=()
    for pair in "POS_PUBLIC_BASE_URL=https://pos.example" "POS_PIN_PEPPER=$PEPPER" \
        "POS_DATA_LOCATION=Indonesia (harness)"; do
        name=${pair%%=*}
        skipped=no
        for drop in "$@"; do
            if [ "$drop" = "$name" ]; then skipped=yes; fi
        done
        if [ "$skipped" = no ]; then PROD+=("$pair"); fi
    done
}

# expect_refusal ID LEVEL TEXT NAMES_ERE [NAME=VALUE...]: exit status 2 within 15 s and a
# message naming the variable (2.7). The other variables are valid, so only the one under test
# can cause the refusal.
expect_refusal() {
    local id=$1 level=$2 text=$3 names=$4 named=no
    shift 4
    AUX_PORT=$(free_port)
    aux_spawn "refuse-$id-$RANDOM" "$AUX_PORT" "$@"
    aux_wait_exit 15
    if [ "$AUX_RC" = running ]; then
        aux_stop
        fail "$id" "$level" "$text" "the server kept running for 15 s"
        cp "$AUX_LOG" "$T/ev/$id.refusal.log" 2>/dev/null || true
        return 0
    fi
    if grep -Eq -- "$names" "$AUX_LOG"; then named=yes; fi
    if [ "$AUX_RC" = 2 ] && [ "$named" = yes ]; then
        pass "$id" "$level" "$text"
    else
        fail "$id" "$level" "$text" "exit=$AUX_RC (2 required) message_names_variable=$named"
        cp "$AUX_LOG" "$T/ev/$id.refusal.log" 2>/dev/null || true
    fi
}

# ---------------------------------------------------------------- binary fixtures (06 section 5)

# ok.jpg (embedded 64 x 48 baseline JPEG), polyglot_exif_canary.jpg (APP1 metadata segment
# with ZXGPS7781 and a trailing <script>alert(91238)</script>) and bomb_20000x20000.png (an
# all-zero IDAT compressed with zlib): python3 standard library only, no image library.
gen_fixtures() {
    if [ -s "$T/fx/bomb_20000x20000.png" ]; then return 0; fi
    python3 -I - "$T/fx" <<'PY'
import base64, os, struct, sys, zlib

out = sys.argv[1]
OK_JPEG = base64.b64decode("".join("""
/9j/4AAQSkZJRgABAQAASABIAAD/4QBMRXhpZgAATU0AKgAAAAgAAYdpAAQAAAABAAAAGgAAAAAA
A6ABAAMAAAABAAEAAKACAAQAAAABAAAAQKADAAQAAAABAAAAMAAAAAD/7QA4UGhvdG9zaG9wIDMu
MAA4QklNBAQAAAAAAAA4QklNBCUAAAAAABDUHYzZjwCyBOmACZjs+EJ+/8AAEQgAMABAAwEiAAIR
AQMRAf/EAB8AAAEFAQEBAQEBAAAAAAAAAAABAgMEBQYHCAkKC//EALUQAAIBAwMCBAMFBQQEAAAB
fQECAwAEEQUSITFBBhNRYQcicRQygZGhCCNCscEVUtHwJDNicoIJChYXGBkaJSYnKCkqNDU2Nzg5
OkNERUZHSElKU1RVVldYWVpjZGVmZ2hpanN0dXZ3eHl6g4SFhoeIiYqSk5SVlpeYmZqio6Slpqeo
qaqys7S1tre4ubrCw8TFxsfIycrS09TV1tfY2drh4uPk5ebn6Onq8fLz9PX29/j5+v/EAB8BAAMB
AQEBAQEBAQEAAAAAAAABAgMEBQYHCAkKC//EALURAAIBAgQEAwQHBQQEAAECdwABAgMRBAUhMQYS
QVEHYXETIjKBCBRCkaGxwQkjM1LwFWJy0QoWJDThJfEXGBkaJicoKSo1Njc4OTpDREVGR0hJSlNU
VVZXWFlaY2RlZmdoaWpzdHV2d3h5eoKDhIWGh4iJipKTlJWWl5iZmqKjpKWmp6ipqrKztLW2t7i5
usLDxMXGx8jJytLT1NXW19jZ2uLj5OXm5+jp6vLz9PX29/j5+v/bAEMAAgICAgICBAICBAYEBAQG
CAYGBgYICggICAgICgwKCgoKCgoMDAwMDAwMDA4ODg4ODhAQEBAQEhISEhISEhISEv/bAEMBAwMD
BQQFCAQECBMNCw0TExMTExMTExMTExMTExMTExMTExMTExMTExMTExMTExMTExMTExMTExMTExMT
ExMTE//dAAQABP/aAAwDAQACEQMRAD8A/HC00TpxXTWmidOK7e00T2rp7TROnFfuWIzTzPDyfOdt
Th7TROnFdNaaJ04ruLTROnFdNaaJ7V4WIzTzP1XJ8521OItNE9q6a00TpxXcWmidOK6a00TtivCx
GaeZ+rZPnO2pw9ponbFdPaaJ04rt7TROhxXTWmie1eHiM08z9VyfOdtT/9D4stNE6cV01pontXb2
mie1dPaaJ04r6vEZp5n4Vk+dbanD2midOK6a00TpxXcWmidOK6a00TpxXhYjNPM/VcnzrbU4i00T
2rprTROnFdvaaJ04rp7TRPavDxGaeZ+rZPnW2pw9ponbFdNaaJ04ruLTROnFdNaaJ7V4WIzTzP1X
J8621P/Rx7TROnFdPaaJ7V29ponbFdPaaJ04rw8Rmnmfxjk+c7anD2midOK6a00TpxXcWmie1dNa
aJ04rw8RmnmfquT5ztqcPaaJ7V09ponTiu3tNE6cV09pontXhYjNPM/VcnznbU4e00TtiumtNE6c
V3FponTiumtNE7YrwsRmnmfq2T5ztqf/2Q==
""".split()))


def write(name, data):
    with open(os.path.join(out, name), "wb") as f:
        f.write(data)


write("ok.jpg", OK_JPEG)
xmp = (b"http://ns.adobe.com/xap/1.0/\x00"
       b'<x:xmpmeta xmlns:x="adobe:ns:meta/"><rdf:RDF xmlns:rdf="http://www.w3.org/1999/02/22-rdf-syntax-ns#">'
       b'<rdf:Description xmlns:exif="http://ns.adobe.com/exif/1.0/" exif:GPSLatitude="ZXGPS7781"/>'
       b"</rdf:RDF></x:xmpmeta>")
app1 = b"\xff\xe1" + struct.pack(">H", len(xmp) + 2) + xmp
at = 2
if OK_JPEG[2:4] == b"\xff\xe0":
    at = 4 + struct.unpack(">H", OK_JPEG[4:6])[0]
write("polyglot_exif_canary.jpg", OK_JPEG[:at] + app1 + OK_JPEG[at:] + b"<script>alert(91238)</script>")


def chunk(kind, data):
    return struct.pack(">I", len(data)) + kind + data + struct.pack(">I", zlib.crc32(kind + data) & 0xFFFFFFFF)


w = h = 20000
z = zlib.compressobj(9)
row = b"\x00" * (w + 1)
parts = [z.compress(row) for _ in range(h)]
parts.append(z.flush())
ihdr = struct.pack(">IIBBBBB", w, h, 8, 0, 0, 0, 0)
write("bomb_20000x20000.png",
      b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", ihdr) + chunk(b"IDAT", b"".join(parts)) + chunk(b"IEND", b""))
PY
}

# ---------------------------------------------------------------- preflight

fx() { jq -r "$1" "$T/fixtures.json"; }

# alias_staff ALIAS ROLE SLUG INDEX: the INDEX-th fixture account with that role and outlet.
alias_staff() {
    local row
    row=$(jq -r --arg r "$2" --arg s "$3" --argjson i "$4" \
        '[.staff[] | select(.role == $r and .outlet_slug == $s)][$i] // empty | "\(.staff_code) \(.pin)"' \
        "$T/fixtures.json")
    if [ -z "$row" ]; then return 1; fi
    acct_set "$1" code "${row%% *}"
    acct_set "$1" pin "${row#* }"
    acct_set "$1" slug "$3"
}

menu_item() {
    jq -r --arg i "$1" "[.categories[].items[] | select(.id == \$i)][0].$2 // empty" "$T/menu.json"
}

is_int() {
    case ${1:-x} in '' | *[!0-9-]*) return 1 ;; *) return 0 ;; esac
}

preflight() {
    local alias missing=""
    http GET "$BASE/healthz"
    if [ "$HTTP_STATUS" != 200 ]; then
        fail HARNESS MUST "the server answers GET /healthz" "status $HTTP_STATUS"
        return 1
    fi
    http GET "$BASE/_test/fixtures"
    if [ "$HTTP_STATUS" != 200 ] || [ -z "$(jbody '.outlet_a // empty')" ]; then
        fail SEC-91 MUST "test hooks answer in test mode (GET /_test/fixtures, 3.9.3)" \
            "status $HTTP_STATUS; start with POS_ENV=test POS_DEMO=true POS_TEST_FIXTURES=true"
        return 1
    fi
    cp "$RB" "$T/fixtures.json"
    reset_limits
    case $HTTP_STATUS in
        200 | 204) pass SEC-91 MUST "test hooks answer in test mode (fixtures, reset-limits)" ;;
        *)
            fail SEC-91 MUST "test hooks answer in test mode (POST /_test/reset-limits)" "status $HTTP_STATUS"
            return 1
            ;;
    esac

    OUTLET_A=$(fx .outlet_a)
    OUTLET_B=$(fx .outlet_b)
    ITEM_A=$(fx .item_a)
    OPT_A1=$(fx .opt_a1)
    OPT_A2=$(fx .opt_a2)
    ITEM_SOLD=$(fx .item_sold)
    ITEM_A3=$(fx .item_a3)
    ITEM_B=$(fx .item_b)
    OPT_B1=$(fx .opt_b1)
    N_TABLES_A=$(fx '.tables_a | length')
    if ! is_int "$N_TABLES_A" || [ "$N_TABLES_A" -lt 5 ]; then
        fail HARNESS MUST "the fixture has at least 5 tables in outlet A (3.9.1)" "tables_a=$N_TABLES_A"
        return 1
    fi
    TBL_MAIN=$(fx '.tables_a[0].token')
    TBL_SPAM=$(fx '.tables_a[1].token')
    TBL_REGEN=$(fx '.tables_a[2].token')
    TBL_REGEN_ID=$(fx '.tables_a[2].id')
    TBL_CSV=$(fx '.tables_a[3].token')
    TBL_CSV_ID=$(fx '.tables_a[3].id')
    TBL_B=$(fx '.tables_b[0].token')
    fx '.tables_a[].token, .tables_b[].token' >"$T/table_tokens.list" 2>/dev/null || true

    alias_staff OWNER_A owner "$OUTLET_A" 0 || missing="$missing owner_a"
    alias_staff MANAGER_A manager "$OUTLET_A" 0 || missing="$missing manager_a"
    alias_staff KASIR_A cashier "$OUTLET_A" 0 || missing="$missing kasir_a"
    alias_staff KASIR2_A cashier "$OUTLET_A" 1 || missing="$missing kasir2_a"
    alias_staff DAPUR_A kitchen "$OUTLET_A" 0 || missing="$missing dapur_a"
    alias_staff KASIR_B cashier "$OUTLET_B" 0 || missing="$missing kasir_b"
    if [ -n "$missing" ]; then
        fail HARNESS MUST "the fixture lists the six staff accounts of 3.9.3" "missing:$missing"
        return 1
    fi
    for alias in OWNER_A MANAGER_A KASIR_A KASIR2_A DAPUR_A KASIR_B; do
        login_api "$alias"
        if [ "$HTTP_STATUS" != 200 ] || [ -z "$(acct "$alias" csrf)" ]; then
            missing="$missing $alias:$HTTP_STATUS:$(ecode)"
        fi
        if [ "$alias" = KASIR_A ]; then
            SID_NAME=pm_sid
            case $(hdr_lines set-cookie | tr 'A-Z' 'a-z') in
                *'set-cookie: __host-pm_sid='*) SID_NAME=__Host-pm_sid ;;
            esac
        fi
    done
    if [ -n "$missing" ]; then
        fail HARNESS MUST "every fixture account logs in through POST /api/staff/login" "failed:$missing"
        return 1
    fi

    http GET "$BASE/api/outlets/$OUTLET_A/menu"
    cp "$RB" "$T/menu.json"
    PRICE_ITEM_A=$(menu_item "$ITEM_A" price)
    DELTA_A1=$(jq -r --arg i "$ITEM_A" --arg o "$OPT_A1" \
        '[.categories[].items[] | select(.id == $i) | .option_groups[].options[] | select(.id == $o)][0].price_delta // empty' \
        "$T/menu.json")
    PRICE_A3=$(menu_item "$ITEM_A3" price)
    NAME_A3=$(menu_item "$ITEM_A3" name)
    PRICE_SOLD=$(menu_item "$ITEM_SOLD" price)
    if ! is_int "$PRICE_SOLD"; then
        sreq KASIR_A GET /api/staff/menu
        PRICE_SOLD=$(jq -r --arg i "$ITEM_SOLD" '[.categories[].items[] | select(.id == $i)][0].price // empty' "$RB" 2>/dev/null || true)
    fi
    if ! is_int "$PRICE_ITEM_A" || ! is_int "$DELTA_A1" || ! is_int "$PRICE_A3" || ! is_int "$PRICE_SOLD"; then
        fail HARNESS MUST "menu prices of the fixture items are readable" \
            "item_a=$PRICE_ITEM_A opt_a1=$DELTA_A1 item_a3=$PRICE_A3 item_sold=$PRICE_SOLD"
        return 1
    fi
    PRICE_A=$((PRICE_ITEM_A + DELTA_A1))
    http GET "$BASE/api/tv/$OUTLET_A/snapshot"
    BD=$(jbody '.business_date // empty')
    if [ -z "$BD" ]; then BD=$(date +%F); fi

    LINE_A=$(line_of "$ITEM_A" 1 "[\"$OPT_A1\"]")
    LINE_A3=$(line_of "$ITEM_A3" 1 '[]')
    CTX_MAIN=$(ctx_table "$TBL_MAIN")
    CTX_SPAM=$(ctx_table "$TBL_SPAM")
    CTX_COUNTER=$(ctx_counter "$OUTLET_A")
    write_jq_programs
    reset_limits
    printf '# fixtures: outlets %s and %s, %s tables in A, price of ITEM_A with OPT_A1 %s, business date %s\n' \
        "$OUTLET_A" "$OUTLET_B" "$N_TABLES_A" "$PRICE_A" "$BD"
    return 0
}

# ================================================================ sections

# Static repository checks (06 SEC-52, SEC-53, SEC-60, SEC-76; DoD items 5, 8 and 10).
sec_static() {
    local n missing=0 f pat
    n=$({ grep -rn 'PreEscaped' "$REPO_ROOT/crates" --include='*.rs' || true; } |
        { grep -vE 'crates/pos-ui/src/(icons|layout)\.rs:' || true; } | wc -l | tr -d ' ')
    verdict SEC-52 MUST "PreEscaped appears only in pos-ui icons.rs and layout.rs" "$({ [ "$n" = 0 ]; } && echo 0 || echo 1)" "$n lines elsewhere"
    pat="innerHTML|outerHTML|insertAdjacentHTML|document\\.write|eval\\(|new Function|setTimeout\\([\"']|setInterval\\([\"']|javascript:"
    n=$({ grep -rnIE -- "$pat" "$REPO_ROOT"/crates/*/assets 2>/dev/null || true; } | wc -l | tr -d ' ')
    verdict SEC-53 MUST "product JS has no HTML sinks, eval, string timers or javascript: URLs" "$({ [ "$n" = 0 ]; } && echo 0 || echo 1)" "$n matches"
    n=$({ grep -nE '^[[:space:]]*panic[[:space:]]*=[[:space:]]*"abort"' "$REPO_ROOT/Cargo.toml" || true; } | wc -l | tr -d ' ')
    verdict SEC-60 MUST "no profile sets panic = \"abort\" (unwind with CatchPanicLayer)" "$({ [ "$n" = 0 ]; } && echo 0 || echo 1)" "$n lines"
    for f in "$REPO_ROOT"/crates/*/src/lib.rs "$REPO_ROOT"/crates/*/src/main.rs; do
        if [ -f "$f" ] && ! grep -q 'forbid(unsafe_code)' "$f"; then missing=$((missing + 1)); fi
    done
    verdict SEC-76 SHOULD "every crate root has #![forbid(unsafe_code)]" "$({ [ "$missing" = 0 ]; } && echo 0 || echo 1)" "$missing roots without it"
    if command -v cargo >/dev/null 2>&1 && command -v cargo-deny >/dev/null 2>&1; then
        if (cd "$REPO_ROOT" && cargo deny check advisories bans sources) >"$T/cargo-deny.log" 2>&1; then
            pass SEC-76 SHOULD "cargo deny check advisories bans sources"
        else
            fail SEC-76 SHOULD "cargo deny check advisories bans sources" "see $T/cargo-deny.log"
        fi
    else
        skip SEC-76 SHOULD "cargo deny check advisories bans sources" "cargo-deny is not installed (13.4 release gate)"
    fi
    return 0
}

# Identifiers and capability tokens (06 6.A; SEC-01, SEC-02, SEC-03, SEC-05, SEC-15).
sec_ids() {
    local tok status sc dev re internal c1 c2 c3 c4 c5 i c n404=0 n429=0 nother=0 first="" same=yes
    local rp leaks routes p bad=0 ev="" pc robots
    reset_limits
    place_order "$CTX_MAIN" qris "$LINE_A" "$PRICE_A"
    tok=$ORDER_TOKEN
    status=$HTTP_STATUS
    sc=$(hdr_lines set-cookie | { grep -i '^set-cookie: pm_dev=' || true; } | head -n 1)
    dev=$(printf '%s' "$sc" | sed -n 's/^[Ss]et-[Cc]ookie: pm_dev=\([^;]*\).*/\1/p')
    internal=$(jbody '[.. | objects | select(has("order_id"))] | length')
    re='^[A-Za-z0-9_-]{22}$'
    verdict SEC-01 MUST "public_token is 22 base64url characters (128 bits)" \
        "$({ [[ $status = 201 && $tok =~ $re ]]; } && echo 0 || echo 1)" "status $status"
    verdict SEC-01 MUST "the order response carries no internal order_id" "$({ [ "$internal" = 0 ]; } && echo 0 || echo 1)" "$internal objects"
    verdict SEC-01 MUST "pm_dev device id is 22 base64url characters (8.A delta)" "$({ [[ $dev =~ $re ]]; } && echo 0 || echo 1)" "length ${#dev}"
    re='^[A-Za-z0-9_-]{16}$'
    verdict SEC-01 MUST "table token is 16 base64url characters (96 bits)" "$({ [[ $TBL_MAIN =~ $re ]]; } && echo 0 || echo 1)" "length ${#TBL_MAIN}"
    re='^[A-Za-z0-9_-]{43}$'
    c=$(jar_value "$(jar KASIR_A)" "$SID_NAME")
    verdict SEC-01 MUST "session token is 43 base64url characters (256 bits)" "$({ [[ $c =~ $re ]]; } && echo 0 || echo 1)" "length ${#c}"
    internal=$(sql "select id from orders where public_token = '$tok'")
    c1=$(code_of "$BASE/pesanan/A-001")
    c2=$(code_of "$BASE/api/orders/null")
    c3=$(code_of "$BASE/api/bills/ABC123")
    c4=$(code_of "$BASE/pesanan/$internal")
    c5=$(code_of "$BASE/api/orders/$internal")
    verdict SEC-01 MUST "queue codes, internal ids and bill codes are no customer handle (404)" \
        "$({ [ "$c1$c2$c3$c4$c5" = 404404404404404 ]; } && echo 0 || echo 1)" "got $c1 $c2 $c3 $c4 $c5"

    reset_limits
    rm -rf "$T/probe"
    mkdir -p "$T/probe"
    for i in $(seq 1 35); do
        c=$(curl -sS --max-time "$HTTP_TIMEOUT" -o "$T/probe/$i" -w '%{http_code}' \
            "$BASE/pesanan/$(rand_token)" </dev/null 2>>"$T/curl.err" || echo 000)
        case $c in
            404)
                n404=$((n404 + 1))
                if [ -z "$first" ]; then
                    first="$T/probe/$i"
                elif ! cmp -s "$first" "$T/probe/$i"; then
                    same=no
                fi
                ;;
            429) n429=$((n429 + 1)) ;;
            *) nother=$((nother + 1)) ;;
        esac
    done
    verdict SEC-02 MUST "35 unknown tokens: 30 times 404, then 429" \
        "$({ [ "$n404:$n429:$nother" = 30:5:0 ]; } && echo 0 || echo 1)" "404=$n404 429=$n429 other=$nother"
    verdict SEC-02 MUST "every unknown-token 404 body is byte-identical" "$({ [ "$same" = yes ]; } && echo 0 || echo 1)" "bodies differ"
    reset_limits
    c1=$(curl -sS --max-time "$HTTP_TIMEOUT" -o "$T/probe/malformed" -w '%{http_code}' "$BASE/pesanan/abc" </dev/null 2>>"$T/curl.err" || echo 000)
    c2=$(curl -sS --max-time "$HTTP_TIMEOUT" -o "$T/probe/unknown" -w '%{http_code}' "$BASE/pesanan/$(rand_token)" </dev/null 2>>"$T/curl.err" || echo 000)
    same=no
    if cmp -s "$T/probe/malformed" "$T/probe/unknown"; then same=yes; fi
    verdict SEC-02 MUST "malformed and unknown tokens answer the same 404 body" \
        "$({ [ "$c1$c2:$same" = 404404:yes ]; } && echo 0 || echo 1)" "status $c1 $c2 identical=$same"
    reset_limits

    http GET "$BASE/pesanan/$tok" -H "Referer: $BASE/pesanan/$tok"
    rp=$(hdr referrer-policy)
    sleep 1
    leaks=$({ grep -cF -- "$tok" "$POS_LOG_FILE" || true; })
    routes=$({ grep -cF -- '/pesanan/{token}' "$POS_LOG_FILE" || true; })
    verdict SEC-03 MUST "the log names the route template, never the token (path and Referer)" \
        "$({ [ "$leaks" = 0 ] && [ "$routes" != 0 ]; } && echo 0 || echo 1)" "token lines=$leaks template lines=$routes"
    verdict SEC-03 MUST "Referrer-Policy: same-origin" "$({ [ "$rp" = same-origin ]; } && echo 0 || echo 1)" "got '$rp'"

    if counter_paid "$LINE_A" "$PRICE_A"; then
        for p in "/pesanan/$tok" "/r/$PAID_TOKEN"; do
            http GET "$BASE$p"
            pc=$(hdr cache-control)
            robots=$(hdr x-robots-tag)
            if [ "$HTTP_STATUS" != 200 ] || [[ $pc != *no-store* ]] || [ "$robots" != "noindex, nofollow" ] ||
                [ "$(fcount '<meta name="robots" content="noindex')" = 0 ]; then
                bad=$((bad + 1))
                ev="$ev [${p:0:9} status=$HTTP_STATUS cache='$pc' robots='$robots']"
            fi
        done
        verdict SEC-05 SHOULD "order and receipt pages: no-store, X-Robots-Tag noindex, nofollow, meta robots" \
            "$({ [ "$bad" = 0 ]; } && echo 0 || echo 1)" "$ev"
    else
        fail SEC-05 SHOULD "order and receipt pages are private (precondition: paid order)" "$PAID_ERR"
    fi

    http GET "$BASE/q/$TBL_MAIN"
    sc=$(hdr_lines set-cookie | { grep -i '^set-cookie: pm_dev=' || true; })
    c=$(printf '%s\n' "$sc" | { grep -ci 'pm_dev=' || true; })
    bad=0
    for p in httponly 'samesite=lax' 'path=/' 'max-age=2592000'; do
        if ! printf '%s' "$sc" | grep -qi -- "$p"; then bad=$((bad + 1)); ev="missing $p"; fi
    done
    verdict SEC-15 SHOULD "one pm_dev cookie: HttpOnly; SameSite=Lax; Path=/; Max-Age=2592000" \
        "$({ [ "$c" = 1 ] && [ "$bad" = 0 ]; } && echo 0 || echo 1)" "cookies=$c $ev"
    return 0
}

# Order creation and money integrity (06 6.B; SEC-06 to SEC-14).
sec_orders() {
    local before after body st code i q bad=0 ev="" opts total key codes tokens n reused nokey
    local devjar codes4 noretry=no tcodes
    reset_limits
    before=$(sql 'select count(*) from orders')
    body=$(jq -nc --argjson c "$CTX_COUNTER" --arg i "$ITEM_A" --arg o "$OPT_A1" \
        '{context: $c, service_mode: "takeaway", payment_method: "cash",
          lines: [{item_id: $i, qty: 1, option_ids: [$o], price: 1}], expected_total: 1}')
    http POST "$BASE/api/orders" -H "$O_H" -H "$J_H" -H "Idempotency-Key: $(idem)" --data-binary "$body"
    st=$HTTP_STATUS
    code=$(ecode)
    after=$(sql 'select count(*) from orders')
    verdict SEC-06 MUST "a client price field is an unknown field: 400 INVALID_REQUEST, no order" \
        "$({ [ "$st:$code:$after" = "400:INVALID_REQUEST:$before" ]; } && echo 0 || echo 1)" "status $st $code orders $before->$after"

    place_order "$CTX_COUNTER" cash "$LINE_A" $((PRICE_A - 1000))
    st=$HTTP_STATUS
    code=$(ecode)
    total=$(jbody '.error.details.quote.totals.total // empty')
    after=$(sql 'select count(*) from orders')
    verdict SEC-07 MUST "a stale expected_total: 409 TOTAL_CHANGED with the real total, no order" \
        "$({ [ "$st:$code:$total:$after" = "409:TOTAL_CHANGED:$PRICE_A:$before" ]; } && echo 0 || echo 1)" "status $st $code total $total"

    for q in 0 -1 1.5 '"1"' 21 51 4294967297; do
        place_order "$CTX_COUNTER" cash "[{\"item_id\":\"$ITEM_A\",\"qty\":$q,\"option_ids\":[\"$OPT_A1\"]}]" "$PRICE_A"
        code=$(ecode)
        case "$HTTP_STATUS:$code" in
            400:INVALID_REQUEST | 422:VALIDATION_FAILED | 422:CART_TOO_LARGE) ;;
            *)
                bad=$((bad + 1))
                ev="$ev [qty $q -> $HTTP_STATUS $code]"
                ;;
        esac
    done
    after=$(sql 'select count(*) from orders')
    verdict SEC-08 MUST "qty 0, -1, 1.5, \"1\", 21, 51, 4294967297 are refused (customer line limit 20)" \
        "$({ [ "$bad" = 0 ] && [ "$after" = "$before" ]; } && echo 0 || echo 1)" "$ev orders $before->$after"

    bad=0
    ev=""
    for opts in '[]' "[\"$OPT_A1\",\"$OPT_A2\"]" "[\"$OPT_A1\",\"$OPT_A1\"]" "[\"$OPT_B1\"]"; do
        place_order "$CTX_COUNTER" cash "$(line_of "$ITEM_A" 1 "$opts")" "$PRICE_A"
        code=$(ecode)
        if [ "$HTTP_STATUS:$code" != 422:OPTION_SELECTION_INVALID ]; then
            bad=$((bad + 1))
            ev="$ev [$HTTP_STATUS $code]"
        fi
    done
    verdict SEC-10 MUST "missing group, over max, duplicate, other outlet's option: 422 OPTION_SELECTION_INVALID" \
        "$({ [ "$bad" = 0 ]; } && echo 0 || echo 1)" "$ev"

    bad=0
    ev=""
    for f in '{"status":"queued"}' '{"channel":"cashier"}' '{"outlet_id":"x"}' '{"table_id":"x"}' '{"payment_status":"paid"}'; do
        body=$(order_body "$CTX_COUNTER" cash "$LINE_A" "$PRICE_A" "" | jq -c --argjson f "$f" '. + $f')
        http POST "$BASE/api/orders" -H "$O_H" -H "$J_H" -H "Idempotency-Key: $(idem)" --data-binary "$body"
        if [ "$HTTP_STATUS:$(ecode)" != 400:INVALID_REQUEST ]; then
            bad=$((bad + 1))
            ev="$ev [$f -> $HTTP_STATUS]"
        fi
    done
    verdict SEC-11 MUST "status, channel, outlet_id, table_id, payment_status in the body: 400 INVALID_REQUEST" \
        "$({ [ "$bad" = 0 ]; } && echo 0 || echo 1)" "$ev"
    body=$(order_body "{\"kind\":\"manual_table\",\"outlet_slug\":\"$OUTLET_A\",\"table_number\":1}" cash "$LINE_A" "$PRICE_A" "")
    http POST "$BASE/api/orders" -H "$O_H" -H "$J_H" -H "Idempotency-Key: $(idem)" --data-binary "$body"
    verdict SEC-11 MUST "a manual_table context: 400 INVALID_REQUEST (8.A delta, D-66)" \
        "$({ [ "$HTTP_STATUS:$(ecode)" = 400:INVALID_REQUEST ]; } && echo 0 || echo 1)" "status $HTTP_STATUS $(ecode)"

    leak='serde|sqlx|panicked|src/|\.rs|expected one of|at line|unknown field|missing field|SqliteError'
    http POST "$BASE/api/orders" -H "$O_H" -H "$J_H" -H "Idempotency-Key: $(idem)" --data-binary '{'
    s1="$HTTP_STATUS:$(ecode):$(bcount "$leak")"
    body=$(order_body "$CTX_COUNTER" cash "$LINE_A" "$PRICE_A" "" | jq -c '. + {zz_unknown: 1}')
    http POST "$BASE/api/orders" -H "$O_H" -H "$J_H" -H "Idempotency-Key: $(idem)" --data-binary "$body"
    s2="$HTTP_STATUS:$(ecode):$(bcount "$leak")"
    verdict SEC-75 MUST "a body of { and an unknown field: 400 INVALID_REQUEST without serde, sqlx, panic or source text" \
        "$({ [ "$s1/$s2" = "400:INVALID_REQUEST:0/400:INVALID_REQUEST:0" ]; } && echo 0 || echo 1)" \
        "status:code:leaks malformed $s1 unknown $s2"

    place_order "$CTX_COUNTER" cash "$(line_of "$ITEM_SOLD" 1 '[]')" "$PRICE_SOLD"
    code=$(ecode)
    named=$(jq -r --arg i "$ITEM_SOLD" 'any(.error.details.item_ids[]?; . == $i)' "$RB" 2>/dev/null || true)
    verdict SEC-12 MUST "a sold-out item: 409 ITEM_SOLD_OUT naming the item, with details.quote" \
        "$({ [ "$HTTP_STATUS:$code:$named" = 409:ITEM_SOLD_OUT:true ] &&
            [ "$(jbody '.error.details.quote | type')" = object ]; } && echo 0 || echo 1)" \
        "status $HTTP_STATUS $code item named $named"

    reset_limits
    key=$(idem)
    body=$(order_body "$CTX_COUNTER" cash "$LINE_A" "$PRICE_A" "")
    before=$(sql 'select count(*) from orders')
    rm -rf "$T/idem"
    mkdir -p "$T/idem"
    for i in $(seq 1 10); do
        curl -sS --max-time "$HTTP_TIMEOUT" -o "$T/idem/$i.body" -w '%{http_code}\n' -X POST \
            -H "$O_H" -H "$J_H" -H "Idempotency-Key: $key" --data-binary "$body" \
            "$BASE/api/orders" >"$T/idem/$i.code" </dev/null 2>>"$T/curl.err" &
    done
    wait
    after=$(sql 'select count(*) from orders')
    tokens=$(cat "$T"/idem/*.body | jq -r '.public_token // empty' 2>/dev/null | sort -u | { grep -c . || true; })
    codes=$(cat "$T"/idem/*.body | jq -r '.error.code // empty' 2>/dev/null | sort -u | { grep -v '^IDEMPOTENCY_IN_PROGRESS$' || true; } | tr '\n' ' ')
    cat "$T"/idem/*.body | jq -r '.public_token // empty' 2>/dev/null | sort -u >>"$T/tokens.list" || true
    cat "$T"/idem/*.body | jq -r '.public_token // empty' 2>/dev/null | sort -u >>"$T/unpaid.list" || true
    verdict SEC-13 MUST "10 parallel requests with one key: one order, one public_token" \
        "$({ [ "$tokens" = 1 ] && [ "$after" = $((before + 1)) ] && [ -z "$codes" ]; } && echo 0 || echo 1)" \
        "tokens=$tokens orders $before->$after other codes: $codes"
    http POST "$BASE/api/orders" -H "$O_H" -H "$J_H" -H "Idempotency-Key: $key" \
        --data-binary "${body/\"qty\":1/\"qty\":2}"
    reused="$HTTP_STATUS:$(ecode)"
    http POST "$BASE/api/orders" -H "$O_H" -H "$J_H" --data-binary "$body"
    nokey="$HTTP_STATUS:$(ecode)"
    verdict SEC-13 MUST "same key with another body: 422 IDEMPOTENCY_KEY_REUSED" \
        "$({ [ "$reused" = 422:IDEMPOTENCY_KEY_REUSED ]; } && echo 0 || echo 1)" "got $reused"
    verdict SEC-13 MUST "no Idempotency-Key: 400 IDEMPOTENCY_KEY_REQUIRED" \
        "$({ [ "$nokey" = 400:IDEMPOTENCY_KEY_REQUIRED ]; } && echo 0 || echo 1)" "got $nokey"

    cancel_unpaid
    reset_limits
    devjar="$T/dev14.jar"
    rm -f "$devjar"
    codes=""
    codes4=""
    for i in 1 2 3 4 5 6; do
        place_order "$CTX_SPAM" qris "$LINE_A" "$PRICE_A" "" "$devjar"
        codes="$codes $HTTP_STATUS"
        if [ "$i" = 4 ]; then codes4=$(ecode); fi
        if [ "$HTTP_STATUS" = 429 ] && [ -z "$(hdr retry-after)" ]; then noretry=yes; fi
    done
    verdict SEC-14 MUST "one device: 3 unpaid orders, then 429 TOO_MANY_UNPAID_ORDERS with Retry-After" \
        "$({ [ "$codes" = " 201 201 201 429 429 429" ] && [ "$codes4" = TOO_MANY_UNPAID_ORDERS ] && [ "$noretry" = no ]; } && echo 0 || echo 1)" \
        "statuses$codes fourth=$codes4 missing_retry_after=$noretry"
    codes=""
    tcodes=""
    noretry=no
    for i in $(seq 1 8); do
        body=$(order_body "$CTX_SPAM" cash "$LINE_A" "$PRICE_A" "")
        http POST "$BASE/api/orders" -H "$O_H" -H "$J_H" -H "X-Forwarded-For: 10.9.9.$i" \
            -H "Idempotency-Key: $(idem)" --data-binary "$body"
        note_order
        codes="$codes $HTTP_STATUS"
        if [ "$HTTP_STATUS" = 429 ]; then
            tcodes="$tcodes $(ecode)"
            if [ -z "$(hdr retry-after)" ]; then noretry=yes; fi
        fi
    done
    verdict SEC-14 MUST "one table: 8 unpaid orders, then 429 TABLE_UNPAID_LIMIT (spoofed XFF ignored)" \
        "$({ [ "$codes" = " 201 201 201 201 201 429 429 429" ] &&
            [ "$tcodes" = " TABLE_UNPAID_LIMIT TABLE_UNPAID_LIMIT TABLE_UNPAID_LIMIT" ] && [ "$noretry" = no ]; } && echo 0 || echo 1)" \
        "statuses$codes codes$tcodes missing_retry_after=$noretry"
    return 0
}

# Cash and the cashier (06 6.D; SEC-29 to SEC-34, and the cross-bill key rule of SEC-13).
sec_cash() {
    local bc re lower dashed c1 c2 c3 cb cn codes code i n404=0 n429=0 nother=0
    local round oid ok=yes dist="" db n200 n409 other409 bx s1 s2 s3 o1 o2 key r1 r2 rep
    reset_limits
    place_order "$CTX_COUNTER" cash "$LINE_A" "$PRICE_A"
    bc=$ORDER_BILL
    re='^[2-9A-HJKMNP-Z]{6}$'
    verdict SEC-29 MUST "bill code is 6 characters of the 31-symbol alphabet" "$({ [[ $bc =~ $re ]]; } && echo 0 || echo 1)" "got '${bc:-none}'"
    lower=$(printf '%s' "$bc" | tr 'A-Z' 'a-z')
    dashed="${bc:0:3}-${bc:3:3}"
    sreq KASIR_A GET "/api/staff/bills/$bc"
    c1=$HTTP_STATUS
    sreq KASIR_A GET "/api/staff/bills/$lower"
    c2=$HTTP_STATUS
    sreq KASIR_A GET "/api/staff/bills/$dashed"
    c3=$HTTP_STATUS
    verdict SEC-29 MUST "lookup normalizes case and dash: 200 three times" "$({ [ "$c1$c2$c3" = 200200200 ]; } && echo 0 || echo 1)" "got $c1 $c2 $c3"
    sreq KASIR_B GET "/api/staff/bills/$bc"
    cb=$HTTP_STATUS
    cn=$(code_of "$BASE/api/staff/bills/$bc")
    verdict SEC-29 MUST "another outlet's cashier gets 404, no session gets 401" "$({ [ "$cb:$cn" = 404:401 ]; } && echo 0 || echo 1)" "got $cb $cn"
    reset_limits
    codes=$(python3 -I -c 'import secrets; a = "23456789ABCDEFGHJKMNPQRSTUVWXYZ"; print(" ".join("".join(secrets.choice(a) for _ in range(6)) for _ in range(35)))')
    for code in $codes; do
        sreq KASIR_A GET "/api/staff/bills/$code"
        case $HTTP_STATUS in
            404) n404=$((n404 + 1)) ;;
            429) n429=$((n429 + 1)) ;;
            *) nother=$((nother + 1)) ;;
        esac
    done
    verdict SEC-29 MUST "35 random codes in one session: about 30 times 404, then 429" \
        "$({ [ "$n404" -ge 28 ] && [ "$n404" -le 31 ] && [ "$nother" = 0 ] && [ $((n404 + n429)) = 35 ]; } && echo 0 || echo 1)" \
        "404=$n404 429=$n429 other=$nother"

    for round in 1 2 3 4 5; do
        reset_limits
        place_order "$CTX_COUNTER" cash "$LINE_A" "$PRICE_A"
        lookup_bill KASIR_A "$ORDER_BILL"
        oid=$BILL_ORDER_ID
        if [ -z "$oid" ]; then
            ok=no
            dist="$dist [round $round: no bill]"
            continue
        fi
        rm -rf "$T/race"
        mkdir -p "$T/race"
        for i in $(seq 1 20); do
            local session=KASIR2_A
            if [ $((i % 2)) = 0 ]; then session=KASIR_A; fi
            curl -sS --max-time "$HTTP_TIMEOUT" -o "$T/race/$i.body" -w '%{http_code}\n' -X POST \
                -b "$(jar "$session")" -H "$O_H" -H "$J_H" -H "X-CSRF-Token: $(acct "$session" csrf)" \
                -H "Idempotency-Key: $(idem)" --data-binary "{\"amount_received\":$((PRICE_A + 5000)),\"expected_total\":$PRICE_A}" \
                "$BASE/api/staff/bills/$oid/confirm-cash" >"$T/race/$i.code" </dev/null 2>>"$T/curl.err" &
        done
        wait
        n200=$(cat "$T"/race/*.code | { grep -c '^200$' || true; })
        n409=$(cat "$T"/race/*.code | { grep -c '^409$' || true; })
        other409=$(cat "$T"/race/*.body | jq -r '.error.code // empty' 2>/dev/null | { grep -v '^ORDER_ALREADY_PAID$' || true; } | sort -u | tr '\n' ' ')
        db=$(sql "select count(p.id) || '|' || count(distinct o.queue_no) from orders o join payments p on p.order_id = o.id where o.id = '$oid' and p.status = 'paid'")
        dist="$dist [round $round: 200=$n200 409=$n409 db=$db $other409]"
        if [ "$n200:$n409:$db" != "1:19:1|1" ] || [ -n "$other409" ]; then ok=no; fi
    done
    verdict SEC-30 MUST "20 parallel confirmations by two cashiers, 5 rounds: exactly one payment and one queue number" \
        "$({ [ "$ok" = yes ]; } && echo 0 || echo 1)" "$dist"

    sreq KASIR_A POST "/api/staff/bills/$oid/confirm-cash" -H "$J_H" -H "Idempotency-Key: $(idem)" \
        --data-binary "{\"amount_received\":$((PRICE_A + 5000)),\"expected_total\":$PRICE_A}"
    verdict SEC-31 MUST "confirming a paid bill: 409 ORDER_ALREADY_PAID naming the method (cash)" \
        "$({ [ "$HTTP_STATUS:$(ecode):$(jbody '.error.details.method // empty')" = 409:ORDER_ALREADY_PAID:cash ]; } && echo 0 || echo 1)" \
        "status $HTTP_STATUS $(ecode) method $(jbody '.error.details.method // empty')"

    reset_limits
    place_order "$CTX_COUNTER" cash "$LINE_A" "$PRICE_A"
    lookup_bill KASIR_A "$ORDER_BILL"
    bx=$BILL_ORDER_ID
    confirm_cash KASIR_A "$bx" $((PRICE_A - 1)) "$PRICE_A"
    s1="$HTTP_STATUS:$(ecode)"
    sreq KASIR_A POST "/api/staff/bills/$bx/confirm-cash" -H "$J_H" -H "Idempotency-Key: $(idem)" \
        --data-binary "{\"expected_total\":$PRICE_A}"
    s2="$HTTP_STATUS:$(ecode)"
    confirm_cash KASIR_A "$bx" $((PRICE_A + 5000)) $((PRICE_A + 1))
    s3="$HTTP_STATUS:$(ecode)"
    db=$(db_status "$bx")
    verdict SEC-30 MUST "amount below total: 422 CASH_INSUFFICIENT" "$({ [ "$s1" = 422:CASH_INSUFFICIENT ]; } && echo 0 || echo 1)" "got $s1"
    verdict SEC-30 MUST "missing amount_received: 400" "$({ [ "${s2%%:*}" = 400 ]; } && echo 0 || echo 1)" "got $s2"
    verdict SEC-32 MUST "a confirmation without amount_received is refused (400): scanner input cannot pay" \
        "$({ [ "${s2%%:*}" = 400 ]; } && echo 0 || echo 1)" "got $s2"
    verdict SEC-30 MUST "a stale expected_total: 409 TOTAL_CHANGED, the bill stays unpaid" \
        "$({ [ "$s3" = 409:TOTAL_CHANGED ] && [ "$db" = "pending_payment unpaid" ]; } && echo 0 || echo 1)" "got $s3 db '$db'"
    skip SEC-32 MUST "scanner burst Tab Tab Enter on /staff/kasir sends no confirm-cash" \
        "browser check, Playwright in WP-QA (13.2); this harness covers the server half"

    place_order "$CTX_COUNTER" cash "$LINE_A" "$PRICE_A"
    lookup_bill KASIR_A "$ORDER_BILL"
    bx=$BILL_ORDER_ID
    sreq KASIR_A POST "/api/staff/bills/$bx/cancel" -H "$J_H" -H "Idempotency-Key: $(idem)" --data-binary '{}'
    s1=$HTTP_STATUS
    confirm_cash KASIR_A "$bx" "$PRICE_A" "$PRICE_A"
    verdict SEC-31 MUST "confirming a cancelled bill: 410 BILL_CANCELLED" \
        "$({ [ "$s1:$HTTP_STATUS:$(ecode)" = 200:410:BILL_CANCELLED ]; } && echo 0 || echo 1)" "cancel $s1, confirm $HTTP_STATUS $(ecode)"

    body=$(jq -nc --arg i "$ITEM_A" --arg o "$OPT_A1" --argjson e "$PRICE_A" \
        '{lines: [{item_id: $i, qty: 1, option_ids: [$o], price: 1}], expected_total: 1, payment: {method: "cash", amount_received: $e}}')
    sreq KASIR_A POST /api/staff/orders -H "$J_H" -H "Idempotency-Key: $(idem)" --data-binary "$body"
    s1="$HTTP_STATUS:$(ecode)"
    body=$(jq -nc --argjson l "$LINE_A" --argjson e "$PRICE_A" \
        '{lines: $l, service_mode: "takeaway", expected_total: $e, payment: {method: "cash", amount_received: $e}}')
    sreq KASIR_A POST /api/staff/orders -H "$J_H" -H "Idempotency-Key: $(idem)" --data-binary "$body"
    s2="$HTTP_STATUS:$(ecode)"
    verdict SEC-33 MUST "counter order with a price field: 400 INVALID_REQUEST" "$({ [ "$s1" = 400:INVALID_REQUEST ]; } && echo 0 || echo 1)" "got $s1"
    verdict SEC-33 MUST "counter order with service_mode: 400 INVALID_REQUEST (8.A delta)" "$({ [ "$s2" = 400:INVALID_REQUEST ]; } && echo 0 || echo 1)" "got $s2"

    sreq MANAGER_A GET /api/admin/reports/daily --get --data-urlencode "date=$BD"
    verdict SEC-34 SHOULD "daily report cash_by_staff carries staff_id, display_name, confirmations, amount" \
        "$({ [ "$(jbody '.cash_by_staff[0] | keys | join(",")')" = amount,confirmations,display_name,staff_id ]; } && echo 0 || echo 1)" \
        "status $HTTP_STATUS keys $(jbody '.cash_by_staff[0] | keys? | join(",")')"

    reset_limits
    place_order "$CTX_COUNTER" cash "$LINE_A" "$PRICE_A"
    lookup_bill KASIR_A "$ORDER_BILL"
    o1=$BILL_ORDER_ID
    place_order "$CTX_COUNTER" cash "$LINE_A" "$PRICE_A"
    lookup_bill KASIR_A "$ORDER_BILL"
    o2=$BILL_ORDER_ID
    key=$(idem)
    confirm_cash KASIR_A "$o1" "$PRICE_A" "$PRICE_A" "$key"
    r1="$HTTP_STATUS:$(jbody '.order_id // empty')"
    confirm_cash KASIR_A "$o2" "$PRICE_A" "$PRICE_A" "$key"
    r2="$HTTP_STATUS:$(jbody '.order_id // empty')"
    rep=$(hdr idempotency-replayed)
    verdict SEC-13 MUST "one key on two bills confirms both and never replays the first (8.A delta)" \
        "$({ [ "$r1" = "200:$o1" ] && [ "$r2" = "200:$o2" ] && [ "$rep" != true ]; } && echo 0 || echo 1)" \
        "first ${r1%%:*} second ${r2%%:*} same_order=$([ "${r2#*:}" = "$o1" ] && echo yes || echo no) replayed='$rep'"
    return 0
}

# Order state machine, authorization and tenancy (06 6.E; SEC-35 to SEC-37).
sec_state() {
    local unpaid s1 s2 db p1 pt1 i n200 napplied tid tid2 audits ub row who method path body want wcode
    local got gcode csv
    reset_limits
    place_order "$CTX_COUNTER" cash "$LINE_A" "$PRICE_A"
    lookup_bill KASIR_A "$ORDER_BILL"
    unpaid=$BILL_ORDER_ID
    transition DAPUR_A "$unpaid" pending_payment preparing
    s1=$HTTP_STATUS
    transition DAPUR_A "$unpaid" queued preparing
    s2=$HTTP_STATUS
    db=$(db_status "$unpaid")
    verdict SEC-35 MUST "an unpaid order never enters the kitchen (409 or 422, still pending_payment)" \
        "$({ [[ ($s1 = 409 || $s1 = 422) && ($s2 = 409 || $s2 = 422) && $db = 'pending_payment unpaid' ]]; } && echo 0 || echo 1)" \
        "got $s1 $s2 db '$db'"
    if ! counter_paid "$LINE_A" "$PRICE_A"; then
        fail SEC-35 MUST "compare-and-set transitions (precondition: paid order)" "$PAID_ERR"
        return 0
    fi
    p1=$PAID_ID
    pt1=$PAID_TOKEN
    transition DAPUR_A "$p1" queued completed
    s1=$HTTP_STATUS
    db=$(db_status "$p1")
    verdict SEC-35 MUST "skipping queued -> completed is refused, status stays queued" \
        "$({ [[ ($s1 = 409 || $s1 = 422) && $db = 'queued paid' ]]; } && echo 0 || echo 1)" "got $s1 db '$db'"
    rm -rf "$T/cas"
    mkdir -p "$T/cas"
    for i in 1 2; do
        curl -sS --max-time "$HTTP_TIMEOUT" -o "$T/cas/$i.body" -w '%{http_code}\n' -X POST \
            -b "$(jar DAPUR_A)" -H "$O_H" -H "$J_H" -H "X-CSRF-Token: $(acct DAPUR_A csrf)" \
            --data-binary '{"expected":"queued","to":"preparing"}' \
            "$BASE/api/staff/orders/$p1/transition" >"$T/cas/$i.code" </dev/null 2>>"$T/curl.err" &
    done
    wait
    napplied=$(cat "$T"/cas/*.body | jq -r '.applied // empty' 2>/dev/null | { grep -c '^true$' || true; })
    n200=$(cat "$T"/cas/*.code | { grep -cE '^(200|409)$' || true; })
    audits=$(sql "select count(*) from audit_log where action = 'order.transition' and target_id = '$p1'")
    verdict SEC-35 MUST "two parallel identical transitions: one applied, one no-op or 409, one audit row" \
        "$({ [ "$napplied:$n200:$audits" = 1:2:1 ]; } && echo 0 || echo 1)" "applied=$napplied answered=$n200 audit=$audits"
    http POST "$BASE/api/orders/$pt1/cancel" -H "$O_H" -H "Idempotency-Key: $(idem)"
    verdict SEC-35 MUST "customer cancel of a paid order: 409" "$({ [ "$HTTP_STATUS" = 409 ]; } && echo 0 || echo 1)" "got $HTTP_STATUS $(ecode)"
    transition DAPUR_A "$p1" preparing ready
    tid=$(jbody '.ticket.last_transition.transition_id // empty')
    sreq DAPUR_A POST "/api/staff/orders/$p1/undo" -H "$J_H" --data-binary "{\"transition_id\":${tid:-0}}"
    s1="$HTTP_STATUS:$(jbody '.applied // empty')"
    db=$(db_status "$p1")
    verdict SEC-35 MUST "undo inside the window restores the previous status" \
        "$({ [ "$s1" = 200:true ] && [ "$db" = 'preparing paid' ]; } && echo 0 || echo 1)" "got $s1 db '$db'"
    transition DAPUR_A "$p1" preparing ready
    tid2=$(jbody '.ticket.last_transition.transition_id // empty')
    advance_ms 6000
    sreq DAPUR_A POST "/api/staff/orders/$p1/undo" -H "$J_H" --data-binary "{\"transition_id\":${tid2:-0}}"
    s1="$HTTP_STATUS:$(ecode)"
    db=$(db_status "$p1")
    verdict SEC-35 MUST "undo after the 5 s window: 409 UNDO_WINDOW_PASSED (8.A delta)" \
        "$({ [ "$s1" = 409:UNDO_WINDOW_PASSED ] && [ "$db" = 'ready paid' ]; } && echo 0 || echo 1)" "got $s1 db '$db'"

    reset_limits
    place_order "$CTX_COUNTER" cash "$LINE_A" "$PRICE_A"
    lookup_bill KASIR_A "$ORDER_BILL"
    ub=$BILL_ORDER_ID
    csv="/staff/laporan/$BD.csv"
    while IFS='|' read -r who method path body want wcode; do
        [ -n "$who" ] || continue
        tpl="$path body ${body:0:22}"
        path=${path//ITEM/$ITEM_A}
        path=${path//UNPAID/$ub}
        path=${path//CSV/$csv}
        body=${body//PRICE/$PRICE_A}
        if [ "$who" = NOBODY ]; then
            if [ "$body" = - ]; then
                http "$method" "$BASE$path" -H "$O_H"
            else
                http "$method" "$BASE$path" -H "$O_H" -H "$J_H" -H "Idempotency-Key: $(idem)" --data-binary "$body"
            fi
        elif [ "$body" = - ]; then
            sreq "$who" "$method" "$path"
        else
            sreq "$who" "$method" "$path" -H "$J_H" -H "Idempotency-Key: $(idem)" --data-binary "$body"
        fi
        got=$HTTP_STATUS
        gcode=$(ecode)
        if [ "$got" = "$want" ] && { [ -z "$wcode" ] || [ "$gcode" = "$wcode" ]; }; then
            pass SEC-36 MUST "$who $method $tpl -> $want ${wcode}"
        else
            fail SEC-36 MUST "$who $method $tpl -> $want ${wcode}" "got $got $gcode"
        fi
    done <<MATRIX
DAPUR_A|PATCH|/api/admin/menu-items/ITEM|{"price":12000,"expected_updated_at":0}|403|FORBIDDEN
DAPUR_A|PATCH|/api/admin/menu-items/ITEM|{|403|FORBIDDEN
DAPUR_A|POST|/api/staff/menu-items/ITEM/availability|{"available":false}|200|
DAPUR_A|POST|/api/staff/menu-items/ITEM/availability|{"available":true}|200|
DAPUR_A|GET|/api/staff/bills|-|403|FORBIDDEN
DAPUR_A|POST|/api/staff/bills/UNPAID/confirm-cash|{"amount_received":99999,"expected_total":PRICE}|403|FORBIDDEN
KASIR_A|GET|CSV|-|403|
KASIR_A|PATCH|/api/admin/outlet|{}|403|FORBIDDEN
MANAGER_A|PATCH|/api/admin/outlet|{}|403|FORBIDDEN
MANAGER_A|POST|/api/admin/orders/ITEM/void|{}|403|STEP_UP_REQUIRED
NOBODY|PATCH|/api/admin/menu-items/ITEM|{|401|UNAUTHENTICATED
NOBODY|PATCH|/api/admin/menu-items/ITEM|{}|401|UNAUTHENTICATED
MATRIX
    db=$(db_status "$ub")
    verdict SEC-36 MUST "the kitchen's refused confirm-cash left the bill unpaid" "$({ [ "$db" = 'pending_payment unpaid' ]; } && echo 0 || echo 1)" "db '$db'"

    if counter_paid "$LINE_A" "$PRICE_A"; then
        sreq KASIR_B GET "/api/staff/orders/$PAID_ID"
        s1=$HTTP_STATUS
        sreq KASIR_B POST "/api/staff/menu-items/$ITEM_A/availability" -H "$J_H" --data-binary '{"available":true}'
        s2=$HTTP_STATUS
        place_order "$CTX_COUNTER" cash "$LINE_A" "$PRICE_A"
        sreq KASIR_B GET "/api/staff/bills/$ORDER_BILL"
        verdict SEC-37 MUST "outlet B's cashier gets 404 for outlet A's order, item and bill" \
            "$({ [ "$s1$s2$HTTP_STATUS" = 404404404 ]; } && echo 0 || echo 1)" "got $s1 $s2 $HTTP_STATUS"
    else
        fail SEC-37 MUST "tenant scoping (precondition: paid order)" "$PAID_ERR"
    fi
    sreq KASIR_B POST "/api/staff/menu-items/$ITEM_B/availability" -H "$J_H" \
        --data-binary '{"available":true,"outlet_id":"x"}'
    verdict SEC-37 MUST "outlet_id in a body is an unknown field: 400 INVALID_REQUEST" \
        "$({ [ "$HTTP_STATUS:$(ecode)" = 400:INVALID_REQUEST ]; } && echo 0 || echo 1)" "got $HTTP_STATUS $(ecode)"
    return 0
}

# Payments in the simulator configuration of 8.B (06 6.C; SEC-16 to SEC-28, SEC-68, SEC-69, SEC-89).
sec_payments() {
    local tq st pre post ref re wst c1 c2 ra code mode tf amt body why
    why="06 assumes POS_PAYMENT_GATEWAY=midtrans with a gateway mock; 2.7 refuses POS_DEMO=true with midtrans and the 3.9.3 fixture needs POS_DEMO=true, so 8.B runs the simulator; covered by the pos-core Rust tests of 8.C"
    reset_limits
    place_order "$CTX_COUNTER" qris "$LINE_A" "$PRICE_A"
    tq=$ORDER_TOKEN
    st=$HTTP_STATUS
    if [ "$st" != 201 ]; then
        fail SEC-25 MUST "simulator QRIS order is created in demo mode (precondition)" "status $st $(ecode)"
        return 0
    fi
    http GET "$BASE/pesanan/$tq"
    cp "$RB" "$T/qris_page.html"
    verdict SEC-28 MUST "the QRIS order page shows \"Biaya tambahan QRIS Rp0\"" \
        "$({ [ "$(fcount 'Biaya tambahan QRIS Rp0')" -ge 1 ]; } && echo 0 || echo 1)" "status $HTTP_STATUS"
    verdict SEC-89 MUST "the QRIS page names the merchant to check (C-32 \"Pastikan nama merchant\")" \
        "$({ [ "$(fcount 'Pastikan nama merchant')" -ge 1 ]; } && echo 0 || echo 1)" "not found"
    http GET "$BASE/api/orders/$tq"
    pre=$(jbody '(.payment_status // "?") + " " + (.status // "?")')
    verdict SEC-28 MUST "the order snapshot carries totals.qris_fee = 0" "$({ [ "$(jbody '.totals.qris_fee')" = 0 ]; } && echo 0 || echo 1)" "got $(jbody '.totals.qris_fee')"
    outlet_patch '{"qris_surcharge":1000}'
    verdict SEC-28 MUST "a qris_surcharge setting does not exist: 400 INVALID_REQUEST" \
        "$({ [ "$HTTP_STATUS:$(ecode)" = 400:INVALID_REQUEST ]; } && echo 0 || echo 1)" "got $HTTP_STATUS $(ecode)"

    ref=$(sql "select provider_ref from payments where order_id = (select id from orders where public_token = '$tq') order by created_at desc limit 1")
    re='^PM-[A-Z2-7]{12}$'
    verdict SEC-20 MUST "the gateway attempt id is PM- plus 12 base32 characters, never the public token" \
        "$({ [[ $ref =~ $re && $ref != "$tq" ]]; } && echo 0 || echo 1)" "got '${ref:-none}'"
    skip SEC-20 MUST "charge body holds only payment_type, transaction_details, qris, custom_expiry" "$why"

    amt="$PRICE_A.00"
    body=$(jq -nc --arg o "${ref:-PM-AAAAAAAAAAAA}" --arg a "$amt" '{order_id: $o, status_code: "200", gross_amount: $a,
        transaction_status: "settlement", fraud_status: "accept", transaction_id: "tx-harness-1",
        currency: "IDR", payment_type: "qris", signature_key: "deadbeef"}')
    http POST "$BASE/api/payments/midtrans/notify" -H "$J_H" --data-binary "$body"
    wst=$HTTP_STATUS
    post=$(order_state "$tq")
    case $wst in
        401) verdict SEC-16 MUST "a forged notification (bad signature): 401, order state unchanged" \
            "$({ [ "$post" = "$pre" ]; } && echo 0 || echo 1)" "state '$pre' -> '$post'" ;;
        404)
            verdict SEC-16 MUST "simulator mode: the webhook is not enabled (404) and a forged notification changes nothing" \
                "$({ [ "$post" = "$pre" ]; } && echo 0 || echo 1)" "state '$pre' -> '$post'"
            skip SEC-16 MUST "a bad signature answers 401 before any state change" "$why"
            ;;
        *) fail SEC-16 MUST "a forged notification (bad signature): 401, order state unchanged" \
            "got $wst, state '$pre' -> '$post'" ;;
    esac
    head -c 70000 /dev/zero | tr '\0' 'a' >"$T/notify70k.txt"
    http POST "$BASE/api/payments/midtrans/notify" -H "$J_H" --data-binary "@$T/notify70k.txt"
    verdict SEC-16 MUST "a 70 KB notification: 413 (64 KiB limit, in every gateway mode)" \
        "$({ [ "$HTTP_STATUS" = 413 ]; } && echo 0 || echo 1)" "got $HTTP_STATUS"
    skip SEC-17 MUST "settlement only after a fresh status check with the exact amount" "$why"
    skip SEC-18 MUST "monotonic, idempotent payment state (repeated settlement, pending after settlement)" "$why"
    skip SEC-19 MUST "verified inbox answers 200 within 1 s, the worker applies the payment" "$why"
    skip SEC-21 MUST "one live QRIS charge: status, expire, then a new charge" "$why"
    skip SEC-23 MUST "late and double payments are recorded and alerted (paid_unapplied, late_payment)" "$why"
    skip SEC-27 MUST "gateway timeout on QRIS creation (10 s client timeout): 201 with payment_error GATEWAY_UNAVAILABLE (7.2 step 4)" "$why"
    skip SEC-68 MUST "gateway 5xx on QRIS creation: 201 with payment_error GATEWAY_UNAVAILABLE, order switchable to cash (7.2 step 4)" "$why"
    skip SEC-69 MUST "a slow charge does not hold the write transaction (confirm under 0.5 s)" "$why"

    c1=$(code_of -X POST -H "$O_H" "$BASE/api/orders/$tq/check")
    http POST "$BASE/api/orders/$tq/check" -H "$O_H"
    c2=$HTTP_STATUS
    ra=$(hdr retry-after)
    code=$(ecode)
    verdict SEC-24 MUST "status check twice: 200, then 429 PAYMENT_CHECK_TOO_SOON with Retry-After <= 10" \
        "$({ [ "$c1:$c2:$code" = 200:429:PAYMENT_CHECK_TOO_SOON ] && is_int "$ra" && [ "${ra:-99}" -le 10 ]; } && echo 0 || echo 1)" \
        "got $c1 $c2 $code retry-after '$ra'"

    sreq OWNER_A GET /api/admin/outlet
    mode=$(jbody '.gateway.kind // empty')
    if [ "$mode" = midtrans ]; then
        local key_hits
        key_hits=$({ grep -c 'SB-Mid-server-' "$POS_LOG_FILE" || true; })
        verdict SEC-26 MUST "the Midtrans key is absent from the settings API and the log" \
            "$({ [ "$(fcount 'Mid-server-')" = 0 ] && [ "$key_hits" = 0 ]; } && echo 0 || echo 1)" "log lines $key_hits"
    else
        skip SEC-26 MUST "the Midtrans key is absent from the settings API and the log" \
            "gateway mode '$mode' loads no key (simulator); the startup refusal of SEC-26 runs in section startup"
    fi

    http POST "$BASE/api/demo/orders/$tq/settle" -H "$O_H"
    verdict SEC-25 MUST "demo mode: the simulator settlement marks the order paid (control for the 404 check)" \
        "$({ [ "$HTTP_STATUS:$(jbody '.payment_status // empty')" = 200:paid ]; } && echo 0 || echo 1)" "got $HTTP_STATUS $(jbody '.payment_status // empty')"
    http GET "$BASE/o/$OUTLET_A"
    c1=$(fcount '[Contoh Simulasi]')
    http GET "$BASE/staff/login"
    c2=$(fcount '[Contoh Simulasi]')
    verdict SEC-25 MUST "demo mode shows \"[Contoh Simulasi]\" on customer and staff pages (C-26)" \
        "$({ [ "$c1" -ge 1 ] && [ "$c2" -ge 1 ]; } && echo 0 || echo 1)" "counter menu $c1, login $c2"

    place_order "$CTX_COUNTER" qris "$LINE_A" "$PRICE_A"
    tf=$ORDER_TOKEN
    http POST "$BASE/api/demo/orders/$tf/fail" -H "$O_H"
    c1=$HTTP_STATUS
    http POST "$BASE/api/orders/$tf/payment" -H "$O_H" -H "$J_H" -H "Idempotency-Key: $(idem)" --data-binary '{"method":"cash"}'
    re='^[2-9A-HJKMNP-Z]{6}$'
    code=$(jbody '.bill.code // empty')
    verdict SEC-68 MUST "after a failed QRIS payment the order switches to cash with a new bill code" \
        "$({ [[ $c1 = 200 && $HTTP_STATUS = 200 && $code =~ $re ]]; } && echo 0 || echo 1)" "fail $c1, switch $HTTP_STATUS $(ecode)"
    return 0
}

# Staff authentication and sessions (06 7.F; SEC-38 to SEC-44, SEC-50).
sec_auth() {
    local hash params m t p alias name hits tag bad n i c n401 n429 nother url ev planted fxj sc new
    local s_me s_new pcsrf s_out csd s_old s_garbage b1 b2 a1 a2 newpin r pv before after s1 s2 k2 pids
    local kd ab code pin slug ok_ceiling
    sreq OWNER_A POST "/api/admin/staff/$(acct KASIR_A id)/reset-pin" -H "$J_H" --data-binary '{"new_pin":"123456"}'
    verdict SEC-38 MUST "a blocklisted PIN (123456): 422 PIN_TOO_WEAK" \
        "$({ [ "$HTTP_STATUS:$(ecode)" = 422:PIN_TOO_WEAK ]; } && echo 0 || echo 1)" "got $HTTP_STATUS $(ecode)"
    sreq OWNER_A GET /api/admin/staff
    n=$(jbody 'length')
    hits=$(bcount '[Pp][Ii][Nn]_[Hh][Aa][Ss][Hh]|[Aa][Rr][Gg][Oo][Nn]2')
    verdict SEC-38 MUST "the staff API never returns PIN hashes" "$({ [ "$HTTP_STATUS" = 200 ] && [ "${n:-0}" -ge 5 ] && [ "$hits" = 0 ]; } && echo 0 || echo 1)" \
        "status $HTTP_STATUS entries $n hits $hits"
    hash=$(sql "select pin_hash from staff where id = '$(acct KASIR_A id)'")
    params=$(printf '%s' "$hash" | sed -n 's/^\$argon2id\$v=19\$m=\([0-9]*\),t=\([0-9]*\),p=\([0-9]*\)\$.*/\1 \2 \3/p')
    read -r m t p <<<"${params:-0 0 0}"
    verdict SEC-38 MUST "PIN hashes are argon2id v19 with m >= 19456, t >= 2, p >= 1" \
        "$({ [ "${m:-0}" -ge 19456 ] && [ "${t:-0}" -ge 2 ] && [ "${p:-0}" -ge 1 ]; } && echo 0 || echo 1)" "params '$params'"

    http GET "$BASE/staff/login"
    cp "$RB" "$T/login1.html"
    http GET "$BASE/staff/login?outlet=$OUTLET_A"
    cp "$RB" "$T/login2.html"
    hits=0
    for alias in OWNER_A MANAGER_A KASIR_A KASIR2_A DAPUR_A KASIR_B; do
        name=$(acct "$alias" name)
        if [ -n "$name" ]; then
            hits=$((hits + $(fcount_file "$name" "$T/login1.html") + $(fcount_file "$name" "$T/login2.html")))
        fi
    done
    verdict SEC-43 MUST "the login page lists no staff display name" "$({ [ "$hits" = 0 ] && [ -n "$(acct OWNER_A name)" ]; } && echo 0 || echo 1)" "$hits occurrences"
    tag=$({ grep -aoE '<input[^>]*name="pin"[^>]*>' "$T/login1.html" || true; } | head -n 1)
    bad=""
    for p in 'type="password"' 'inputmode="numeric"' 'autocomplete="off"'; do
        case $tag in *"$p"*) ;; *) bad="$bad $p" ;; esac
    done
    verdict SEC-43 MUST "the PIN input is masked, numeric and autocomplete=off" "$({ [ -n "$tag" ] && [ -z "$bad" ]; } && echo 0 || echo 1)" "missing:${bad:- input}"

    reset_limits
    login_page "$T/pre44.jar"
    n401=0
    n429=0
    nother=0
    for i in $(seq 1 31); do
        c=$(code_of -b "$T/pre44.jar" -X POST -H "$O_H" --data-urlencode "staff_code=NOBODY$i" \
            --data-urlencode "outlet_slug=$OUTLET_A" --data-urlencode "pin=593817" \
            --data-urlencode "_csrf=$PRE_CSRF" "$BASE/staff/login")
        case $c in 401) n401=$((n401 + 1)) ;; 429) n429=$((n429 + 1)) ;; *) nother=$((nother + 1)) ;; esac
    done
    verdict SEC-44 MUST "31 logins from one IP across unknown codes: 30 times 401, then 429" \
        "$({ [ "$n401:$n429:$nother" = 30:1:0 ]; } && echo 0 || echo 1)" "401=$n401 429=$n429 other=$nother"

    reset_limits
    login_page "$T/pre50.jar"
    bad=0
    ev=""
    code=$(acct KASIR2_A code)
    pin=$(acct KASIR2_A pin)
    slug=$(acct KASIR2_A slug)
    for n in '//evil.example' 'https://evil.example' '/\evil.example' '/%2F%2Fevil.example' 'javascript:alert(1)' '/staff/../../x'; do
        url=$(curl -sS --max-time "$HTTP_TIMEOUT" -o /dev/null -w '%{redirect_url}' -b "$T/pre50.jar" -X POST \
            -H "$O_H" --data-urlencode "staff_code=$code" --data-urlencode "outlet_slug=$slug" \
            --data-urlencode "pin=$pin" --data-urlencode "next=$n" --data-urlencode "_csrf=$PRE_CSRF" \
            "$BASE/staff/login" </dev/null 2>>"$T/curl.err" || true)
        if [ "$url" != "$BASE/staff/kasir" ]; then
            bad=$((bad + 1))
            ev="$ev [$n -> $url]"
        fi
    done
    url=$(curl -sS --max-time "$HTTP_TIMEOUT" -o /dev/null -w '%{redirect_url}' -b "$T/pre50.jar" -X POST \
        -H "$O_H" --data-urlencode "staff_code=$code" --data-urlencode "outlet_slug=$slug" \
        --data-urlencode "pin=$pin" --data-urlencode "next=/staff/antrean" --data-urlencode "_csrf=$PRE_CSRF" \
        "$BASE/staff/login" </dev/null 2>>"$T/curl.err" || true)
    verdict SEC-50 MUST "login next: six hostile values go to the role home, /staff/antrean is kept" \
        "$({ [ "$bad" = 0 ] && [ "$url" = "$BASE/staff/antrean" ]; } && echo 0 || echo 1)" "$ev good -> $url"

    reset_limits
    planted=$(printf 'A%.0s' $(seq 1 43))
    fxj="$T/fx40.jar"
    printf '# Netscape HTTP Cookie File\n%s\tFALSE\t/\tFALSE\t0\t%s\t%s\n' "$HOST_ONLY" "$SID_NAME" "$planted" >"$fxj"
    http GET "$BASE/staff/login" -b "$fxj" -c "$fxj"
    PRE_CSRF=$(page_csrf)
    http POST "$BASE/staff/login" -b "$fxj" -c "$fxj" -H "$O_H" --data-urlencode "staff_code=$code" \
        --data-urlencode "outlet_slug=$slug" --data-urlencode "pin=$pin" --data-urlencode "_csrf=$PRE_CSRF"
    s1=$HTTP_STATUS
    sc=$(hdr_lines set-cookie | { grep -iE "^set-cookie: $SID_NAME=" || true; } | head -n 1)
    new=$(printf '%s' "$sc" | sed -n "s/^[Ss]et-[Cc]ookie: $SID_NAME=\([^;]*\).*/\1/p")
    bad=""
    for p in httponly 'samesite=strict' 'path=/'; do
        if ! printf '%s' "$sc" | grep -qi -- "$p"; then bad="$bad $p"; fi
    done
    if printf '%s' "$sc" | grep -qi 'domain='; then bad="$bad domain-set"; fi
    verdict SEC-40 MUST "login issues a new session token and ignores a planted one (fixation)" \
        "$({ [ "$s1" = 303 ] && [ -n "$new" ] && [ "$new" != "$planted" ] && [ ${#new} = 43 ]; } && echo 0 || echo 1)" "status $s1 new_length ${#new}"
    verdict SEC-40 MUST "session cookie: HttpOnly; SameSite=Strict; Path=/; no Domain" "$({ [ -n "$sc" ] && [ -z "$bad" ]; } && echo 0 || echo 1)" "problems:$bad"
    s_me=$(code_of -H "Cookie: $SID_NAME=$planted" "$BASE/api/staff/me")
    s_new=$(code_of -H "Cookie: $SID_NAME=$new" "$BASE/api/staff/me")
    verdict SEC-40 MUST "the planted value is no session (401); the issued one is (200)" "$({ [ "$s_me:$s_new" = 401:200 ]; } && echo 0 || echo 1)" "got $s_me $s_new"
    http GET "$BASE/staff/kasir" -H "Cookie: $SID_NAME=$new"
    pcsrf=$(page_csrf)
    http POST "$BASE/staff/logout" -H "Cookie: $SID_NAME=$new" -H "$O_H" --data-urlencode "_csrf=$pcsrf"
    s_out=$HTTP_STATUS
    csd=$(hdr clear-site-data)
    s_old=$(code_of -H "Cookie: $SID_NAME=$new" "$BASE/api/staff/me")
    s_garbage=$(code_of -H "Cookie: $SID_NAME=garbage" "$BASE/api/staff/me")
    verdict SEC-40 MUST "logout: 303 with Clear-Site-Data \"cache\"; old and garbage cookies get 401" \
        "$({ [ "$s_out:$csd:$s_old:$s_garbage" = '303:"cache":401:401' ]; } && echo 0 || echo 1)" "logout $s_out csd '$csd' old $s_old garbage $s_garbage"

    reset_limits
    login_api KASIR2_A K2A
    login_api KASIR2_A K2B
    sreq K2A GET /api/staff/me
    b1=$HTTP_STATUS
    sreq K2B GET /api/staff/me
    b2=$HTTP_STATUS
    newpin=582047
    if [ "$(acct KASIR2_A pin)" = 582047 ]; then newpin=690318; fi
    sreq OWNER_A POST "/api/admin/staff/$(acct KASIR2_A id)/reset-pin" -H "$J_H" --data-binary "{\"new_pin\":\"$newpin\"}"
    r=$HTTP_STATUS
    case $r in 200 | 204) acct_set KASIR2_A pin "$newpin" ;; esac
    sreq K2A GET /api/staff/me
    a1=$HTTP_STATUS
    sreq K2B GET /api/staff/me
    a2=$HTTP_STATUS
    verdict SEC-41 MUST "a PIN reset revokes both live sessions of that staff member" \
        "$({ [[ $b1:$b2 = 200:200 && ($r = 200 || $r = 204) && $a1:$a2 = 401:401 ]]; } && echo 0 || echo 1)" "before $b1 $b2 reset $r after $a1 $a2"

    if counter_paid "$LINE_A" "$PRICE_A"; then
        pv=$PAID_ID
        sreq OWNER_A POST "/api/admin/orders/$pv/void" -H "$J_H" -H "Idempotency-Key: $(idem)" \
            --data-binary '{"reason":"salah input","refund":"cash_returned"}'
        s1="$HTTP_STATUS:$(ecode)"
        before=$(sql "select count(*) from audit_log where action = 'order.voided' and target_id = '$pv' and reason = 'salah input'")
        body=$(jq -nc --arg p "$(acct OWNER_A pin)" '{reason: "salah input", refund: "cash_returned", step_up_pin: $p}')
        sreq OWNER_A POST "/api/admin/orders/$pv/void" -H "$J_H" -H "Idempotency-Key: $(idem)" --data-binary "$body"
        s2=$HTTP_STATUS
        after=$(sql "select count(*) from audit_log where action = 'order.voided' and target_id = '$pv' and reason = 'salah input'")
        r=$(sql "select status from orders where id = '$pv'")
        verdict SEC-42 MUST "void without the owner PIN: 403 STEP_UP_REQUIRED" "$({ [ "$s1" = 403:STEP_UP_REQUIRED ]; } && echo 0 || echo 1)" "got $s1"
        verdict SEC-42 MUST "void with the owner PIN: 200, order voided, one order.voided audit row with the reason" \
            "$({ [ "$s2:$r" = 200:voided ] && [ "$after" = $((before + 1)) ]; } && echo 0 || echo 1)" \
            "status $s2 order $r audit $before->$after"
    else
        fail SEC-42 MUST "step-up for void (precondition: paid order)" "$PAID_ERR"
    fi

    reset_limits
    login_page "$T/pre39.jar"
    code=$(acct KASIR2_A code)
    pin=$(acct KASIR2_A pin)
    slug=$(acct KASIR2_A slug)
    k2=$(acct KASIR2_A id)
    rm -rf "$T/l39"
    mkdir -p "$T/l39"
    for i in $(seq 1 20); do
        curl -sS --max-time "$HTTP_TIMEOUT" -o /dev/null -w '%{http_code}\n' -b "$T/pre39.jar" -X POST \
            -H "$O_H" --data-urlencode "staff_code=$code" --data-urlencode "outlet_slug=$slug" \
            --data-urlencode "pin=$(printf '%06d' $((i + 100)))" --data-urlencode "_csrf=$PRE_CSRF" \
            "$BASE/staff/login" >"$T/l39/$i" </dev/null 2>>"$T/curl.err" &
    done
    wait
    n401=$(cat "$T"/l39/* | { grep -c '^401$' || true; })
    n423=$(cat "$T"/l39/* | { grep -c '^423$' || true; })
    nother=$((20 - n401 - n423))
    login_form "$T/pre39.jar" "$code" "$pin" "$slug"
    s1=$HTTP_STATUS
    verdict SEC-39 MUST "20 parallel wrong PINs: at most 3 evaluated (401), the rest 423" \
        "$({ [ "$n401" -le 3 ] && [ "$n401" -ge 1 ] && [ "$nother" = 0 ]; } && echo 0 || echo 1)" "401=$n401 423=$n423 other=$nother"
    verdict SEC-39 MUST "the correct PIN right after the lockout still gets 423" "$({ [ "$s1" = 423 ]; } && echo 0 || echo 1)" "got $s1"
    r=$(sql "select max(failures) || '|' || count(locked_until) from login_guard where staff_id = '$k2'")
    verdict SEC-39 MUST "the lock is persisted in login_guard (survives a restart)" "$({ [ "${r%%|*}" = 3 ] && [ "${r#*|}" -ge 1 ]; } && echo 0 || echo 1)" "login_guard '$r'"
    sreq OWNER_A POST "/api/admin/staff/$k2/unlock"
    s1=$HTTP_STATUS
    login_api KASIR2_A
    verdict SEC-39 MUST "after the owner unlocks the code, the correct PIN logs in (control)" \
        "$({ [ "$s1:$HTTP_STATUS" = 200:200 ]; } && echo 0 || echo 1)" "unlock $s1 login $HTTP_STATUS $(ecode)"

    AUX_PORT=$(free_port)
    if aux_up trusted-proxy POS_ENV=test POS_DEMO=true POS_TEST_FIXTURES=true \
        POS_PUBLIC_BASE_URL="http://127.0.0.1:$AUX_PORT" POS_TRUSTED_PROXIES=127.0.0.1/32; then
        ab=$AUX_BASE
        http GET "$ab/_test/fixtures"
        code=$(jbody '[.staff[] | select(.role == "cashier")][0].staff_code // empty')
        pin=$(jbody '[.staff[] | select(.role == "cashier")][0].pin // empty')
        slug=$(jbody '[.staff[] | select(.role == "cashier")][0].outlet_slug // empty')
        kd="$T/kd.jar"
        rm -f "$kd"
        http POST "$ab/api/staff/login" -c "$kd" -H "Origin: $ab" -H "$J_H" -H 'X-Forwarded-For: 198.51.100.200' \
            --data-binary "$(jq -nc --arg c "$code" --arg p "$pin" --arg s "$slug" '{staff_code: $c, outlet_slug: $s, pin: $p}')"
        s1=$HTTP_STATUS
        n401=0
        nother=0
        for i in $(seq 1 21); do
            c=$(code_of -X POST -H "Origin: $ab" -H "$J_H" -H "X-Forwarded-For: 198.51.100.$i" \
                --data-binary "$(jq -nc --arg c "$code" --arg p "$(printf '%06d' $((300000 + i)))" --arg s "$slug" '{staff_code: $c, outlet_slug: $s, pin: $p}')" \
                "$ab/api/staff/login")
            case $c in 401) n401=$((n401 + 1)) ;; 423) ;; *) nother=$((nother + 1)) ;; esac
        done
        http POST "$ab/api/staff/login" -H "Origin: $ab" -H "$J_H" -H 'X-Forwarded-For: 198.51.100.250' \
            --data-binary "$(jq -nc --arg c "$code" --arg p "$pin" --arg s "$slug" '{staff_code: $c, outlet_slug: $s, pin: $p}')"
        s2="$HTTP_STATUS:$(ecode)"
        http POST "$ab/api/staff/login" -b "$kd" -H "Origin: $ab" -H "$J_H" -H 'X-Forwarded-For: 198.51.100.251' \
            --data-binary "$(jq -nc --arg c "$code" --arg p "$pin" --arg s "$slug" '{staff_code: $c, outlet_slug: $s, pin: $p}')"
        verdict SEC-39 MUST "21 failures from 21 forwarded IPs: unknown devices get 423 UNKNOWN_DEVICE_BLOCKED" \
            "$({ [ "$s1" = 200 ] && [ "$n401" -le 20 ] && [ "$nother" = 0 ] && [ "$s2" = 423:UNKNOWN_DEVICE_BLOCKED ]; } && echo 0 || echo 1)" \
            "first login $s1, 401=$n401 other=$nother, next unknown $s2"
        verdict SEC-39 MUST "a known-device cookie still logs in under the ceiling" "$({ [ "$HTTP_STATUS" = 200 ]; } && echo 0 || echo 1)" "got $HTTP_STATUS $(ecode)"
    else
        fail SEC-39 MUST "unknown-device ceiling (auxiliary server with POS_TRUSTED_PROXIES)" \
            "did not start: $(tail -n 2 "$AUX_LOG" 2>/dev/null | tr '\n' ' ')"
    fi
    aux_stop
    reset_limits
    return 0
}

# Browser boundary (06 7.G; SEC-45 to SEC-51, SEC-79).
sec_browser() {
    local p2 path body dj dc c st db sp pages kind entry session file n bad ev pp want hits
    local tok paid hm i
    reset_limits
    if ! counter_paid "$LINE_A" "$PRICE_A"; then
        fail SEC-45 MUST "CSRF guard matrix (precondition: paid order)" "$PAID_ERR"
        return 0
    fi
    p2=$PAID_ID
    paid=$PAID_TOKEN
    path="$BASE/api/staff/orders/$p2/transition"
    body='{"expected":"queued","to":"preparing"}'
    dj=$(jar DAPUR_A)
    dc=$(acct DAPUR_A csrf)
    http POST "$path" -b "$dj" -H "X-CSRF-Token: $dc" -H "$J_H" -H 'Origin: https://evil.example' --data-binary "$body"
    verdict SEC-45 MUST "unsafe request with a foreign Origin: 403 CSRF_REJECTED" \
        "$({ [ "$HTTP_STATUS:$(ecode)" = 403:CSRF_REJECTED ]; } && echo 0 || echo 1)" "got $HTTP_STATUS $(ecode)"
    http POST "$path" -b "$dj" -H "X-CSRF-Token: $dc" -H "$J_H" -H 'Sec-Fetch-Site: same-site' -H "$O_H" --data-binary "$body"
    verdict SEC-45 MUST "Sec-Fetch-Site: same-site (sibling subdomain): 403 CSRF_REJECTED" \
        "$({ [ "$HTTP_STATUS:$(ecode)" = 403:CSRF_REJECTED ]; } && echo 0 || echo 1)" "got $HTTP_STATUS $(ecode)"
    http POST "$path" -b "$dj" -H "X-CSRF-Token: $dc" -H "$J_H" --data-binary "$body"
    verdict SEC-45 MUST "no Origin and no Sec-Fetch-Site: 403 CSRF_REJECTED" \
        "$({ [ "$HTTP_STATUS:$(ecode)" = 403:CSRF_REJECTED ]; } && echo 0 || echo 1)" "got $HTTP_STATUS $(ecode)"
    http POST "$path" -b "$dj" -H "X-CSRF-Token: $dc" -H 'Content-Type: text/plain' -H "$O_H" --data-binary "$body"
    verdict SEC-45 MUST "text/plain JSON body: 415" "$({ [ "$HTTP_STATUS" = 415 ]; } && echo 0 || echo 1)" "got $HTTP_STATUS $(ecode)"
    http GET "$path?to=preparing" -b "$dj"
    verdict SEC-45 MUST "GET on the transition route: 405 (GET never changes state)" "$({ [ "$HTTP_STATUS" = 405 ]; } && echo 0 || echo 1)" "got $HTTP_STATUS"
    http POST "$path" -b "$dj" -H "$J_H" -H "$O_H" --data-binary "$body"
    verdict SEC-45 MUST "/api request without X-CSRF-Token: 403 CSRF_REJECTED" \
        "$({ [ "$HTTP_STATUS:$(ecode)" = 403:CSRF_REJECTED ]; } && echo 0 || echo 1)" "got $HTTP_STATUS $(ecode)"
    db=$(db_status "$p2")
    verdict SEC-45 MUST "every refused request left the order queued" "$({ [ "$db" = 'queued paid' ]; } && echo 0 || echo 1)" "db '$db'"
    http POST "$path" -b "$dj" -H "X-CSRF-Token: $dc" -H "$J_H" -H 'Sec-Fetch-Site: same-origin' -H "$O_H" --data-binary "$body"
    verdict SEC-45 MUST "same-origin request with the token: 200 (control)" "$({ [ "$HTTP_STATUS" = 200 ]; } && echo 0 || echo 1)" "got $HTTP_STATUS $(ecode)"

    login_api DAPUR_A DAPUR_X
    http POST "$BASE/staff/logout" -b "$(jar DAPUR_X)" -H "$O_H" --data-urlencode 'x=1'
    c=$HTTP_STATUS
    http POST "$BASE/staff/logout" -b "$(jar DAPUR_X)" -H "$O_H" --data-urlencode '_csrf=wrong'
    st=$HTTP_STATUS
    sreq DAPUR_X GET /api/staff/me
    verdict SEC-45 MUST "form post without _csrf or with a wrong _csrf: 403, the session survives" \
        "$({ [ "$c:$st:$HTTP_STATUS" = 403:403:200 ]; } && echo 0 || echo 1)" "missing $c wrong $st me $HTTP_STATUS"
    login_page "$T/pre45.jar"
    login_form "$T/pre45.jar" "$(acct DAPUR_A code)" "$(acct DAPUR_A pin)" "$(acct DAPUR_A slug)"
    sp=$HTTP_STATUS
    login_page "$T/pre45.jar"
    http POST "$BASE/staff/login" -b "$T/pre45.jar" -H "$O_H" --data-urlencode "staff_code=$(acct DAPUR_A code)" \
        --data-urlencode "outlet_slug=$(acct DAPUR_A slug)" --data-urlencode "pin=$(acct DAPUR_A pin)" \
        --data-urlencode "_csrf=wrong$PRE_CSRF"
    c=$HTTP_STATUS
    http POST "$BASE/staff/login" -H "$O_H" --data-urlencode "staff_code=$(acct DAPUR_A code)" \
        --data-urlencode "outlet_slug=$(acct DAPUR_A slug)" --data-urlencode "pin=$(acct DAPUR_A pin)" \
        --data-urlencode "_csrf=$PRE_CSRF"
    st=$HTTP_STATUS
    verdict SEC-45 MUST "login form: wrong _csrf 403, no pre-session cookie 403, the pair 303 (control)" \
        "$({ [ "$c:$st:$sp" = 403:403:303 ]; } && echo 0 || echo 1)" "wrong $c no-cookie $st pair $sp"

    sleep 1
    c=$({ grep '"event":"csrf_rejected"' "$POS_LOG_FILE" || true; } | tail -n 1 | jq -r '.security // empty' 2>/dev/null || true)
    verdict SEC-79 SHOULD "csrf_rejected is logged with \"security\": true" "$({ [ "$c" = true ]; } && echo 0 || echo 1)" "got '$c'"

    hits=$( (curl -sS --max-time "$HTTP_TIMEOUT" -D - -o /dev/null -X OPTIONS -H 'Origin: https://evil.example' \
        -H 'Access-Control-Request-Method: POST' "$BASE/api/orders" </dev/null 2>>"$T/curl.err" || true) |
        { grep -ci '^access-control' || true; })
    c=$( (curl -sS --max-time "$HTTP_TIMEOUT" -D - -o /dev/null -H 'Origin: https://evil.example' \
        "$BASE/api/outlets/$OUTLET_A/menu" </dev/null 2>>"$T/curl.err" || true) | { grep -ci '^access-control' || true; })
    verdict SEC-46 MUST "no Access-Control-* on a preflight or a cross-origin GET" "$({ [ "$hits:$c" = 0:0 ]; } && echo 0 || echo 1)" "preflight $hits get $c"

    place_order "$CTX_MAIN" cash "$LINE_A" "$PRICE_A"
    tok=$ORDER_TOKEN
    hm="$T/hm"
    rm -rf "$hm"
    mkdir -p "$hm"
    i=0
    while read -r kind entry session; do
        [ -n "$kind" ] || continue
        i=$((i + 1))
        if [ "$session" = - ]; then
            http GET "$BASE$entry"
        else
            sreq "$session" GET "$entry"
        fi
        cp "$RH" "$hm/$i.h"
        cp "$RB" "$hm/$i.b"
        printf '%s %s %s %s\n' "$i" "$kind" "$HTTP_STATUS" "$entry" >>"$hm/index"
    done <<PAGES
customer / -
customer /o/$OUTLET_A -
customer /q/$TBL_MAIN -
customer /pesanan/$tok -
customer /r/$paid -
customer /privasi?outlet=$OUTLET_A -
customer /offline -
customer /riwayat -
login /staff/login -
kasir /staff/kasir KASIR_A
staff /staff/antrean DAPUR_A
staff /staff/menu MANAGER_A
staff /staff/laporan MANAGER_A
tv /tv/$OUTLET_A -
json /api/outlets/$OUTLET_A/menu -
json /api/orders/$tok -
json /api/tv/$OUTLET_A/snapshot -
json /api/staff/me KASIR_A
PAGES
    hv() { { grep -i "^$2:" "$hm/$1.h" || true; } | tail -n 1 | cut -d: -f2- | tr -d '\r' | sed 's/^[[:space:]]*//; s/[[:space:]]*$//'; }
    ppnorm() { printf '%s' "$1" | tr ',' '\n' | sed 's/^[[:space:]]*//; s/[[:space:]]*$//' | sort | tr '\n' ','; }
    local b_status="" b_frame="" b_csp="" b_base="" b_coop="" b_pp="" b_corp="" b_cache="" b_robots="" b_inline="" b_cors=""
    while read -r i kind st entry; do
        local short=${entry%%\?*}
        short=$(printf '%s' "$short" | sed -E 's#/[A-Za-z0-9_-]{16,}#/{t}#g')
        if [ "$st" != 200 ]; then b_status="$b_status $short=$st"; fi
        if [ "$(hv "$i" x-content-type-options)" != nosniff ] || [ "$(hv "$i" referrer-policy)" != same-origin ] ||
            [ -n "$(hv "$i" x-powered-by)" ] || [[ $(hv "$i" server) =~ [0-9/] ]] ||
            { [ -n "$(hv "$i" x-xss-protection)" ] && [ "$(hv "$i" x-xss-protection)" != 0 ]; }; then
            b_base="$b_base $short"
        fi
        if [ "$({ grep -ci '^access-control-' "$hm/$i.h" || true; })" != 0 ]; then b_cors="$b_cors $short"; fi
        case $entry in
            /pesanan/* | /r/* | /staff/* | /tv/* | /api/orders/* | /api/staff/* | /api/tv/*)
                if [[ $(hv "$i" cache-control) != *no-store* ]]; then b_cache="$b_cache $short"; fi
                ;;
            /api/outlets/*/menu)
                if [[ $(hv "$i" cache-control) != *no-cache* ]]; then b_cache="$b_cache $short"; fi
                ;;
        esac
        case $entry in
            /pesanan/* | /r/* | /staff/* | /tv/*)
                if [ "$(hv "$i" x-robots-tag)" != "noindex, nofollow" ]; then b_robots="$b_robots $short"; fi
                ;;
        esac
        case $kind in
            json)
                if [ "$(hv "$i" cross-origin-resource-policy)" != same-origin ]; then b_corp="$b_corp $short"; fi
                ;;
            *)
                if [ "$(hv "$i" x-frame-options)" != DENY ] || [[ $(hv "$i" content-security-policy) != *"frame-ancestors 'none'"* ]]; then
                    b_frame="$b_frame $short"
                fi
                if [ "$(hv "$i" content-security-policy)" != "$CSP_8G" ]; then b_csp="$b_csp $short"; fi
                if [ "$(hv "$i" cross-origin-opener-policy)" != same-origin ]; then b_coop="$b_coop $short"; fi
                case $kind in kasir) want=$KASIR_PP ;; tv) want=$TV_PP ;; *) want=$CUSTOMER_PP ;; esac
                if [ "$(ppnorm "$(hv "$i" permissions-policy)")" != "$(ppnorm "$want")" ]; then b_pp="$b_pp $short"; fi
                n=$({ grep -aoE '<script[^>]*>[^<]' "$hm/$i.b" || true; } | { grep -vc 'type="application/json"' || true; })
                c=$({ grep -aoE '[[:space:]]on[a-z]+=|[[:space:]]style=' "$hm/$i.b" || true; } | wc -l | tr -d ' ')
                if [ "$n" != 0 ] || [ "$c" != 0 ]; then b_inline="$b_inline $short($n,$c)"; fi
                ;;
        esac
    done <"$hm/index"
    verdict SEC-49 MUST "every sampled page and API answers 200 for the header checks (precondition)" "$({ [ -z "$b_status" ]; } && echo 0 || echo 1)" "$b_status"
    verdict SEC-47 MUST "HTML pages: X-Frame-Options DENY and CSP frame-ancestors 'none'" "$({ [ -z "$b_frame" ]; } && echo 0 || echo 1)" "$b_frame"
    verdict SEC-48 MUST "HTML pages: the exact Content-Security-Policy of 8.G (Trusted Types adopted)" "$({ [ -z "$b_csp" ]; } && echo 0 || echo 1)" "$b_csp"
    verdict SEC-48 MUST "HTML pages: no inline script, inline event handler or style= attribute" "$({ [ -z "$b_inline" ]; } && echo 0 || echo 1)" "$b_inline"
    verdict SEC-49 MUST "every response: nosniff, Referrer-Policy same-origin, no Server version, X-Powered-By or X-XSS-Protection" \
        "$({ [ -z "$b_base" ]; } && echo 0 || echo 1)" "$b_base"
    verdict SEC-46 MUST "no Access-Control-* header on any sampled response" "$({ [ -z "$b_cors" ]; } && echo 0 || echo 1)" "$b_cors"
    verdict SEC-49 MUST "HTML pages: Cross-Origin-Opener-Policy same-origin" "$({ [ -z "$b_coop" ]; } && echo 0 || echo 1)" "$b_coop"
    verdict SEC-49 MUST "Permissions-Policy per surface (camera=(self) only on /staff/kasir; TV fullscreen and wake lock)" \
        "$({ [ -z "$b_pp" ]; } && echo 0 || echo 1)" "$b_pp"
    verdict SEC-49 MUST "JSON: Cross-Origin-Resource-Policy same-origin" "$({ [ -z "$b_corp" ]; } && echo 0 || echo 1)" "$b_corp"
    verdict SEC-49 MUST "Cache-Control no-store on order, receipt, staff, TV pages and private APIs; menu no-cache" \
        "$({ [ -z "$b_cache" ]; } && echo 0 || echo 1)" "$b_cache"
    verdict SEC-05 SHOULD "X-Robots-Tag noindex, nofollow on token, staff and TV pages (8.G)" "$({ [ -z "$b_robots" ]; } && echo 0 || echo 1)" "$b_robots"

    http GET "$BASE/api/orders/$tok" -H 'Host: evil.example'
    c="$HTTP_STATUS:$(ecode)"
    st=$(code_of -H 'Host: evil.example' "$BASE/")
    verdict SEC-51 SHOULD "a foreign Host: 421 HOST_NOT_ALLOWED on API and page" \
        "$({ [ "$c:$st" = 421:HOST_NOT_ALLOWED:421 ]; } && echo 0 || echo 1)" "api $c page $st"
    sreq MANAGER_A GET /staff/meja/cetak -H 'X-Forwarded-Host: evil.example'
    verdict SEC-51 MUST "printed QR cards never take X-Forwarded-Host" \
        "$({ [ "$HTTP_STATUS" = 200 ] && [ "$(fcount 'evil.example')" = 0 ]; } && echo 0 || echo 1)" "status $HTTP_STATUS hits $(fcount 'evil.example')"
    return 0
}

# Output encoding, input normalization and uploads (06 7.H and 7.I; SEC-52 to SEC-57).
sec_content() {
    local raw esc mark st tk name nick note u before after growth photo pcode tok s1 s2 s3 s4 c bad p
    reset_limits
    item_patch MANAGER_A "$ITEM_A3" '{"name":"zx91234<script>alert(91234)</script>"}'
    st=$HTTP_STATUS
    http GET "$BASE/q/$TBL_MAIN"
    raw=$(fcount '<script>alert(91234)')
    esc=$(( $(fcount '&lt;script&gt;alert(91234)') + $(fcount '<script>alert(91234)') ))
    mark=$(fcount 'zx91234')
    verdict SEC-52 MUST "a menu name with <script> renders escaped, never raw (marker zx91234)" \
        "$({ [ "$st" = 200 ] && [ "$raw" = 0 ] && [ "$esc" -ge 1 ] && [ "$mark" -ge 1 ]; } && echo 0 || echo 1)" "patch $st raw $raw escaped $esc marker $mark"
    item_patch MANAGER_A "$ITEM_A3" '{"name":"</script><b id=zx9133>"}'
    st=$HTTP_STATUS
    http GET "$BASE/q/$TBL_MAIN"
    raw=$(fcount '</script><b id=zx9133>')
    mark=$(fcount 'zx9133')
    verdict SEC-54 MUST "a menu name that closes </script> never appears raw (JSON island escaped)" \
        "$({ [ "$st" = 200 ] && [ "$raw" = 0 ] && [ "$mark" -ge 1 ]; } && echo 0 || echo 1)" "patch $st raw $raw marker $mark"
    item_patch MANAGER_A "$ITEM_A3" "$(jq -nc --arg n "$NAME_A3" '{name: $n}')"
    place_order "$CTX_COUNTER" cash "$(line_of "$ITEM_A" 1 "[\"$OPT_A1\"]" '</script><b id=zx9135>')" "$PRICE_A"
    tk=$ORDER_TOKEN
    http GET "$BASE/pesanan/$tk"
    verdict SEC-54 MUST "an order note that closes </script> never appears raw on the order page" \
        "$({ [ -n "$tk" ] && [ "$(fcount '</script><b id=zx9135>')" = 0 ] && [ "$(fcount 'zx9135')" -ge 1 ]; } && echo 0 || echo 1)" \
        "order ${tk:+created} raw $(fcount '</script><b id=zx9135>') marker $(fcount 'zx9135')"

    body='{"context":'"$CTX_COUNTER"',"service_mode":"takeaway","nickname":"Bu‮di​","payment_method":"cash","lines":'"$LINE_A"',"expected_total":'"$PRICE_A"'}'
    http POST "$BASE/api/orders" -H "$O_H" -H "$J_H" -H "Idempotency-Key: $(idem)" --data-binary "$body"
    note_order
    tk=$ORDER_TOKEN
    http GET "$BASE/api/orders/$tk"
    nick=$(jbody '.nickname // empty')
    verdict SEC-55 MUST "nickname with a bidi override and a zero-width space is stored as \"Budi\"" \
        "$({ [ "$nick" = Budi ]; } && echo 0 || echo 1)" "got $(printf '%s' "$nick" | od -An -c | tr -s ' ' | head -c 80)"
    place_order "$CTX_COUNTER" cash "$LINE_A" "$PRICE_A" '<b>x</b>'
    s1="$HTTP_STATUS:$(ecode)"
    place_order "$CTX_COUNTER" cash "$LINE_A" "$PRICE_A" 'Abcdefghijklmnopqrstu'
    s2="$HTTP_STATUS:$(ecode)"
    note=$(printf 'a%.0s' $(seq 1 121))
    place_order "$CTX_COUNTER" cash "$(line_of "$ITEM_A" 1 "[\"$OPT_A1\"]" "$note")" "$PRICE_A"
    s3="$HTTP_STATUS:$(ecode)"
    outlet_patch '{"brand_action_color":"red;background:url(x)"}'
    s4="$HTTP_STATUS:$(ecode)"
    verdict SEC-55 MUST "nickname \"<b>x</b>\": 422 VALIDATION_FAILED" "$({ [ "$s1" = 422:VALIDATION_FAILED ]; } && echo 0 || echo 1)" "got $s1"
    verdict SEC-55 MUST "nickname of 21 characters and note of 121: 422 (limits 20 and 120, 8.A delta)" \
        "$({ [ "${s2%%:*}:${s3%%:*}" = 422:422 ]; } && echo 0 || echo 1)" "got $s2 $s3"
    verdict SEC-55 MUST "brand color \"red;background:url(x)\": 422" "$({ [ "${s4%%:*}" = 422 ]; } && echo 0 || echo 1)" "got $s4"

    gen_fixtures
    printf '<svg xmlns="http://www.w3.org/2000/svg" onload="alert(91237)"/>' >"$T/fx/x.png"
    u="/api/admin/menu-items/$ITEM_A/photo"
    sreq MANAGER_A POST "$u" -F "photo=@$T/fx/x.png;type=image/png"
    s1="$HTTP_STATUS:$(ecode)"
    sreq MANAGER_A POST "$u" -F "photo=@$T/fx/polyglot_exif_canary.jpg;type=image/jpeg"
    s2=$HTTP_STATUS
    verdict SEC-56 MUST "an SVG sent as image/png: 415 UPLOAD_REJECTED" "$({ [ "$s1" = 415:UPLOAD_REJECTED ]; } && echo 0 || echo 1)" "got $s1"
    verdict SEC-56 MUST "a JPEG with metadata and a trailing script is accepted (re-encoded)" "$({ [ "$s2" = 200 ]; } && echo 0 || echo 1)" "got $s2 $(ecode)"
    http GET "$BASE/api/outlets/$OUTLET_A/menu"
    photo=$(jq -r --arg i "$ITEM_A" '[.categories[].items[] | select(.id == $i)][0].photo_url // empty' "$RB" 2>/dev/null || true)
    if [ -n "$photo" ]; then
        http GET "$BASE$photo"
        c=$(bcount 'ZXGPS7781|alert\(91238\)')
        verdict SEC-56 MUST "the served photo holds neither the metadata canary nor the script" \
            "$({ [ "$HTTP_STATUS" = 200 ] && [ "$c" = 0 ]; } && echo 0 || echo 1)" "status $HTTP_STATUS hits $c"
        verdict SEC-57 MUST "photo served as image/jpeg, nosniff, CSP default-src 'none'; sandbox, CORP same-origin" \
            "$({ [ "$(hdr content-type)" = image/jpeg ] && [ "$(hdr x-content-type-options)" = nosniff ] &&
                [ "$(hdr content-security-policy)" = "default-src 'none'; sandbox" ] && [ "$(hdr cross-origin-resource-policy)" = same-origin ]; } && echo 0 || echo 1)" \
            "type '$(hdr content-type)' csp '$(hdr content-security-policy)'"
        p='^/uploads/[0-9a-f-]{36}\.jpg$'
        verdict SEC-57 MUST "upload names are server-chosen uuids with .jpg (8.A delta)" "$({ [[ $photo =~ $p ]]; } && echo 0 || echo 1)" "got '$photo'"
        if [ -n "${POS_UPLOAD_DIR:-}" ]; then
            verdict SEC-56 MUST "stored photo files have mode 0600" "$({ [ "$(file_mode "$POS_UPLOAD_DIR/${photo##*/}")" = 600 ]; } && echo 0 || echo 1)" \
                "mode $(file_mode "$POS_UPLOAD_DIR/${photo##*/}")"
        fi
    else
        fail SEC-56 MUST "the menu names the uploaded photo (precondition)" "no photo_url for ITEM_A"
    fi
    before=$(ps -o rss= -p "$POS_SERVER_PID" | tr -d ' ')
    sreq MANAGER_A POST "$u" -F "photo=@$T/fx/bomb_20000x20000.png;type=image/png"
    s1="$HTTP_STATUS:$(ecode)"
    after=$(ps -o rss= -p "$POS_SERVER_PID" | tr -d ' ')
    growth=$(((${after:-0} - ${before:-0}) / 1024))
    verdict SEC-56 MUST "a 20000 x 20000 PNG bomb: 413 UPLOAD_TOO_LARGE, RSS growth under 100 MB" \
        "$({ [ "$s1" = 413:UPLOAD_TOO_LARGE ] && [ "$growth" -lt 100 ]; } && echo 0 || echo 1)" "got $s1 growth ${growth} MB"
    head -c 4000000 /dev/urandom >"$T/fx/big.jpg"
    sreq MANAGER_A POST "$u" -F "photo=@$T/fx/big.jpg;type=image/jpeg"
    s2="$HTTP_STATUS:$(ecode)"
    verdict SEC-56 MUST "a 4 MB body on the 3 MB photo route: 413 UPLOAD_TOO_LARGE (C-24)" \
        "$({ [ "$s2" = 413:UPLOAD_TOO_LARGE ]; } && echo 0 || echo 1)" "got $s2"
    sreq DAPUR_A POST "$u" -F "photo=@$T/fx/ok.jpg;type=image/jpeg"
    verdict SEC-56 MUST "the kitchen cannot upload photos: 403" "$({ [ "$HTTP_STATUS" = 403 ]; } && echo 0 || echo 1)" "got $HTTP_STATUS"
    bad=""
    for p in /uploads/../pos.db /uploads/pos.db /data/pos.db /uploads/%2e%2e/pos.db \
        /uploads/0b3c5a1e-7f00-4c5c-9e3e-1c2d3e4f5a6b.png "/uploads/..%2fpos.db"; do
        c=$(code_of --path-as-is "$BASE$p")
        if [ "$c" != 404 ]; then bad="$bad $p=$c"; fi
    done
    verdict SEC-57 MUST "traversal and non-photo names under /uploads and /data: 404" "$({ [ -z "$bad" ]; } && echo 0 || echo 1)" "$bad"
    return 0
}

# Server-sent events (06 7.J; SEC-58 to SEC-60, plus the stream half of SEC-37).
sec_realtime() {
    local other tv cust kb ka ttv tcust tkb tka tkc bad nev c tl o3 i n200 n429 t0 t1 kas
    reset_limits
    place_order "$CTX_COUNTER" cash "$LINE_A" "$PRICE_A"
    other=$ORDER_TOKEN
    sse_start "$T/sse/tv.txt" 22 "$BASE/api/tv/$OUTLET_A/events"
    ttv=$SSE_PID
    sse_start "$T/sse/customer.txt" 22 "$BASE/api/orders/$other/events"
    tcust=$SSE_PID
    sse_start "$T/sse/staff_b.txt" 22 "$BASE/api/staff/events" -b "$(jar KASIR_B)"
    tkb=$SSE_PID
    sse_start "$T/sse/staff_a.txt" 22 "$BASE/api/staff/events" -b "$(jar KASIR_A)"
    tka=$SSE_PID
    sleep 2
    if customer_paid "$CTX_MAIN" "$(line_of "$ITEM_A" 1 "[\"$OPT_A1\"]" ZXNOTE482)" "$PRICE_A" ZXNICK481; then
        tkc=$PAID_TOKEN
        printf '%s\n' "$tkc" >"$T/canary58.token"
        transition DAPUR_A "$PAID_ID" queued preparing
        transition DAPUR_A "$PAID_ID" preparing ready
        advance_ms 6000
        run_jobs '{"job":"announce_held"}'
        sleep 2
        advance_ms 6000
        run_jobs '{"job":"announce_held"}'
    else
        fail SEC-58 MUST "canary order for the stream checks (precondition)" "$PAID_ERR"
    fi
    for i in $ttv $tcust $tkb $tka; do wait "$i" 2>/dev/null || true; done

    sse_jsonl "$T/sse/tv.txt" >"$T/sse/tv.jsonl"
    nev=$({ grep -cE '"event":"tv\.order_(queued|ready)"' "$T/sse/tv.jsonl" || true; })
    bad=$(jq -s -c -f "$T/tv_events.jq" "$T/sse/tv.jsonl" 2>&1 || echo '["unparsable data line"]')
    c=$({ grep -cE 'ZXNICK481|ZXNOTE482|"total"|"price"|"table|Rp' "$T/sse/tv.txt" || true; })
    verdict SEC-58 MUST "the TV stream carried the canary order (tv.order_queued or tv.order_ready, control)" \
        "$({ [ "$nev" -ge 1 ]; } && echo 0 || echo 1)" "$nev order events"
    verdict SEC-58 MUST "every TV message's keys are a subset of its 6.4 list, nested objects included" \
        "$({ [ "$bad" = '[]' ]; } && echo 0 || echo 1)" "$bad"
    verdict SEC-58 MUST "no TV line holds ZXNICK481, ZXNOTE482, \"total\", \"price\", \"table or Rp" "$({ [ "$c" = 0 ]; } && echo 0 || echo 1)" "$c lines"
    http GET "$BASE/api/tv/$OUTLET_A/snapshot"
    bad=$(jq -c -f "$T/tv_snapshot.jq" "$RB" 2>&1 || echo '["unparsable snapshot"]')
    c=$(bcount 'ZXNICK481|ZXNOTE482|"total"|"price"|"table|Rp')
    verdict SEC-58 MUST "the TV snapshot keys are a subset of 6.4 and carry no canary or money" \
        "$({ [ "$HTTP_STATUS" = 200 ] && [ "$bad" = '[]' ] && [ "$c" = 0 ]; } && echo 0 || echo 1)" "status $HTTP_STATUS $bad hits $c"
    http GET "$BASE/tv/$OUTLET_A"
    verdict SEC-58 MUST "the TV page carries no nickname or note canary" \
        "$({ [ "$HTTP_STATUS" = 200 ] && [ "$(bcount 'ZXNICK481|ZXNOTE482')" = 0 ]; } && echo 0 || echo 1)" "status $HTTP_STATUS"
    verdict SEC-58 MUST "another order's customer stream never sees the canary order" \
        "$({ [ -s "$T/sse/customer.txt" ] && [ "$(fcount_file ZXNICK481 "$T/sse/customer.txt")" = 0 ]; } && echo 0 || echo 1)" \
        "bytes $(wc -c <"$T/sse/customer.txt" | tr -d ' ') hits $(fcount_file ZXNICK481 "$T/sse/customer.txt")"
    c=$({ grep -c '^:' "$T/sse/tv.txt" || true; })
    verdict SEC-60 MUST "the TV stream sends a keep-alive comment within 22 s" "$({ [ "$c" -ge 1 ]; } && echo 0 || echo 1)" "$c comment lines"
    o3=$({ grep -cE '^event: ?(cash_bill\.created|order\.paid)' "$T/sse/staff_a.txt" || true; })
    c=$({ grep -cE '^event: ?(cash_bill\.created|order\.paid|order\.status_changed)' "$T/sse/staff_b.txt" || true; })
    verdict SEC-37 MUST "outlet B's staff stream carries no outlet A event (outlet A's stream did, control)" \
        "$({ [ "$o3" -ge 1 ] && [ "$c" = 0 ] && [ -s "$T/sse/staff_b.txt" ]; } && echo 0 || echo 1)" "outlet A events $o3, outlet B events $c"

    reset_limits
    login_api KASIR_A KASIR_SSE
    sse_start "$T/sse/staff_logout.txt" 45 "$BASE/api/staff/events" -b "$(jar KASIR_SSE)"
    kas=$SSE_PID
    sleep 3
    t0=$(now_ms)
    sreq KASIR_SSE POST /api/staff/logout
    c=$HTTP_STATUS
    wait "$kas" 2>/dev/null || true
    t1=$(now_ms)
    tl=$((t1 - t0))
    verdict SEC-59 MUST "staff stream ends within 15 s of logout with session.ended (8.A delta)" \
        "$({ [ "$c" = 204 ] && [ "$tl" -le 16000 ] && [ "$({ grep -c '^event: \{0,1\}session\.ended' "$T/sse/staff_logout.txt" || true; })" -ge 1 ]; } && echo 0 || echo 1)" \
        "logout $c, closed after ${tl} ms"

    reset_limits
    place_order "$CTX_COUNTER" cash "$LINE_A" "$PRICE_A"
    o3=$ORDER_TOKEN
    rm -rf "$T/s60"
    mkdir -p "$T/s60"
    for i in 1 2 3 4 5 6; do
        (curl -sN --max-time 3 -o /dev/null -w '%{http_code}\n' "$BASE/api/orders/$o3/events" </dev/null 2>/dev/null || true) >"$T/s60/$i" &
    done
    wait
    n200=$(cat "$T"/s60/* | { grep -c '^200$' || true; })
    n429=$(cat "$T"/s60/* | { grep -c '^429$' || true; })
    verdict SEC-60 MUST "six streams on one order token: five 200, one 429" "$({ [ "$n200:$n429" = 5:1 ]; } && echo 0 || echo 1)" "200=$n200 429=$n429"
    : >"$RH"
    curl -sSN --max-time 2 -D "$RH" -o /dev/null "$BASE/api/tv/$OUTLET_A/events" </dev/null 2>>"$T/curl.err" || true
    verdict SEC-60 MUST "SSE headers: text/event-stream, Cache-Control no-store, X-Accel-Buffering no, CORP same-origin" \
        "$({ [[ $(hdr content-type) == text/event-stream* && $(hdr cache-control) == *no-store* && $(hdr x-accel-buffering) = no && $(hdr cross-origin-resource-policy) = same-origin ]]; } && echo 0 || echo 1)" \
        "type '$(hdr content-type)' cache '$(hdr cache-control)' buffering '$(hdr x-accel-buffering)'"
    return 0
}

# Service worker and local data (06 7.K; SEC-61 to SEC-63).
sec_pwa() {
    skip SEC-61 MUST "the service worker caches only versioned assets, /offline and the public menu" \
        "browser check (caches.keys on a phone profile), Playwright in WP-QA (13.2)"
    http GET "$BASE/sw.js"
    verdict SEC-62 MUST "/sw.js: Cache-Control no-cache, text/javascript, no Service-Worker-Allowed" \
        "$({ [[ $HTTP_STATUS = 200 && $(hdr cache-control) == *no-cache* && $(hdr content-type) == text/javascript* && -z $(hdr service-worker-allowed) ]]; } && echo 0 || echo 1)" \
        "status $HTTP_STATUS cache '$(hdr cache-control)' type '$(hdr content-type)' swa '$(hdr service-worker-allowed)'"
    http GET "$BASE/offline"
    verdict SEC-63 MUST "/offline holds no amount, queue code or order link" \
        "$({ [ "$HTTP_STATUS" = 200 ] && [ "$(bcount 'Rp[0-9]|[AQ]-[0-9]{3}|/pesanan/')" = 0 ]; } && echo 0 || echo 1)" "status $HTTP_STATUS hits $(bcount 'Rp[0-9]|[AQ]-[0-9]{3}|/pesanan/')"
    skip SEC-63 MUST "/riwayat drops a hostile localStorage entry and renders text only" \
        "browser check, Playwright in WP-QA (13.2)"
    return 0
}

# Admin changes and reports (06 8.L; SEC-04, SEC-09, SEC-64 to SEC-66, SEC-83 to SEC-85).
sec_admin() {
    local before after url new c1 c2 s1 s2 role active bad ev s newp audit pt csv_h d codes tk n c
    reset_limits
    before=$(sql "select count(*) from audit_log where action = 'table.token_regenerated'")
    sreq MANAGER_A POST "/api/admin/tables/$TBL_REGEN_ID/regenerate-token"
    s1=$HTTP_STATUS
    url=$(jbody '.qr_url // empty')
    new=${url##*/q/}
    printf '%s\n' "$new" >>"$T/table_tokens.list"
    c1=$(code_of "$BASE/q/$TBL_REGEN")
    place_order "$(ctx_table "$TBL_REGEN")" cash "$LINE_A" "$PRICE_A"
    s2="$HTTP_STATUS:$(ecode)"
    after=$(sql "select count(*) from audit_log where action = 'table.token_regenerated'")
    c2=$(code_of "$BASE/q/$new")
    verdict SEC-04 MUST "regenerated table QR: old URL 410, old token orders 410 TABLE_QR_REVOKED, one audit row" \
        "$({ [ "$s1:$c1:$s2:$c2" = 200:410:410:TABLE_QR_REVOKED:200 ] && [ "$after" = $((before + 1)) ]; } && echo 0 || echo 1)" \
        "regen $s1 old page $c1 order $s2 new page $c2 audit $before->$after"

    item_patch OWNER_A "$ITEM_A" '{"price":9223372036854775807}'
    verdict SEC-09 MUST "an admin price of i64::MAX: 422" "$({ [ "$HTTP_STATUS" = 422 ]; } && echo 0 || echo 1)" "got $HTTP_STATUS $(ecode)"
    sql_rw "update menu_items set price = -1 where id = '$ITEM_A'"
    verdict SEC-09 MUST "the database CHECK refuses a negative price" \
        "$({ [ "$SQL_RC" != 0 ] && [[ $SQL_OUT == *"CHECK constraint failed"* ]]; } && echo 0 || echo 1)" "rc $SQL_RC: $SQL_OUT"
    if [ "$SQL_RC" = 0 ]; then
        sql_rw "update menu_items set price = $PRICE_ITEM_A where id = '$ITEM_A'"
    fi
    item_patch MANAGER_A "$ITEM_A3" '{"price":10000000}'
    s1=$HTTP_STATUS
    before=$(sql 'select count(*) from orders')
    place_order "$CTX_COUNTER" cash "$LINE_A3" 10000000
    s2="$HTTP_STATUS:$(ecode)"
    after=$(sql 'select count(*) from orders')
    item_patch MANAGER_A "$ITEM_A3" "{\"price\":$PRICE_A3}"
    verdict SEC-09 MUST "an order over the outlet cap: 422 ORDER_TOTAL_TOO_LARGE, no order (8.A delta)" \
        "$({ [ "$s1:$s2" = 200:422:ORDER_TOTAL_TOO_LARGE ] && [ "$after" = "$before" ]; } && echo 0 || echo 1)" "price patch $s1, order $s2"

    sreq MANAGER_A PATCH "/api/admin/staff/$(acct MANAGER_A id)" -H "$J_H" --data-binary '{"role":"owner"}'
    s1="$HTTP_STATUS:$(ecode)"
    role=$(sql "select role from staff where id = '$(acct MANAGER_A id)'")
    verdict SEC-64 MUST "a manager cannot make itself owner (403 FORBIDDEN or 409 SELF_CHANGE_NOT_ALLOWED)" \
        "$({ [[ ($s1 = 403:FORBIDDEN || $s1 = 409:SELF_CHANGE_NOT_ALLOWED) && $role = manager ]]; } && echo 0 || echo 1)" "got $s1 role $role"
    sreq MANAGER_A POST /api/admin/staff -H "$J_H" \
        --data-binary '{"display_name":"Uji Harness","staff_code":"UJIHAR1","role":"manager","pin":"582047"}'
    s1="$HTTP_STATUS:$(ecode)"
    c1=$(sql "select count(*) from staff where staff_code = 'UJIHAR1'")
    verdict SEC-64 MUST "a manager cannot create a manager: 403, no account" "$({ [ "${s1%%:*}" = 403 ] && [ "$c1" = 0 ]; } && echo 0 || echo 1)" "got $s1 rows $c1"
    sreq OWNER_A PATCH "/api/admin/staff/$(acct OWNER_A id)" -H "$J_H" --data-binary '{"is_active":false}'
    s1="$HTTP_STATUS:$(ecode)"
    active=$(sql "select is_active from staff where id = '$(acct OWNER_A id)'")
    verdict SEC-64 MUST "an owner cannot deactivate itself (409 LAST_OWNER or SELF_CHANGE_NOT_ALLOWED)" \
        "$({ [[ ($s1 = 409:LAST_OWNER || $s1 = 409:SELF_CHANGE_NOT_ALLOWED) && $active = 1 ]]; } && echo 0 || echo 1)" "got $s1 active $active"
    bad=0
    ev=""
    for s in '{"qris_expiry_minutes":4}' '{"qris_expiry_minutes":31}' '{"tax_rate_bp":10001}' '{"cash_bill_expiry_minutes":5}'; do
        outlet_patch "$(jq -nc --argjson f "$s" --arg p "$(acct OWNER_A pin)" '$f + {step_up_pin: $p}')"
        if [ "$HTTP_STATUS" != 422 ]; then
            bad=$((bad + 1))
            ev="$ev [$s -> $HTTP_STATUS $(ecode)]"
        fi
    done
    verdict SEC-64 MUST "settings out of range (QRIS 4 and 31 min, tax 10001 bp, cash 5 min): 422" "$({ [ "$bad" = 0 ]; } && echo 0 || echo 1)" "$ev"
    newp=$((PRICE_ITEM_A + 1000))
    item_patch MANAGER_A "$ITEM_A" "{\"price\":$newp}"
    s1=$HTTP_STATUS
    audit=$(sql "select coalesce(before_json, '') || ' => ' || coalesce(after_json, '') from audit_log where action = 'menu.updated' and target_id = '$ITEM_A' order by id desc limit 1")
    item_patch MANAGER_A "$ITEM_A" "{\"price\":$PRICE_ITEM_A}"
    verdict SEC-64 MUST "a price change writes menu.updated with the old and new price" \
        "$({ [ "$s1" = 200 ] && [[ $audit == *"\"price\":$PRICE_ITEM_A"*"=>"*"\"price\":$newp"* ]]; } && echo 0 || echo 1)" "patch $s1 audit '$audit'"

    sreq MANAGER_A PATCH "/api/admin/tables/$TBL_CSV_ID" -H "$J_H" --data-binary '{"label":"=SUM(91235)"}'
    s1=$HTTP_STATUS
    if customer_paid "$(ctx_table "$TBL_CSV")" "$(line_of "$ITEM_A" 1 "[\"$OPT_A1\"]" ZXNOTE482)" "$PRICE_A" ZXNICK481; then
        pt=$PAID_TOKEN
        before=$(sql "select count(*) from audit_log where action = 'report.exported'")
        sreq OWNER_A GET "/staff/laporan/$BD.csv"
        cp "$RB" "$T/report.csv"
        cp "$RH" "$T/report.headers"
        after=$(sql "select count(*) from audit_log where action = 'report.exported'")
        verdict SEC-65 MUST "a text cell starting with = gets a leading ' inside RFC 4180 quotes" \
            "$({ [ "$s1" = 200 ] && [ "$HTTP_STATUS" = 200 ] && [ "$(fcount "\"'=SUM(91235)\"")" -ge 1 ]; } && echo 0 || echo 1)" \
            "label patch $s1, csv $HTTP_STATUS"
        verdict SEC-65 MUST "the CSV holds no nickname, note or nickname column" \
            "$({ [ "$(bcount 'ZXNICK481|ZXNOTE482|[Nn][Ii][Cc][Kk][Nn][Aa][Mm][Ee]|[Nn]ama [Pp]anggilan')" = 0 ]; } && echo 0 || echo 1)" "$(bcount 'ZXNICK481|ZXNOTE482') canary hits"
        verdict SEC-65 MUST "CSV headers: text/csv; charset=utf-8, attachment filename laporan-<date>.csv, no-store, nosniff" \
            "$({ [[ $(hdr content-type) = 'text/csv; charset=utf-8' && $(hdr content-disposition) = "attachment; filename=\"laporan-$BD.csv\"" && $(hdr cache-control) == *no-store* && $(hdr x-content-type-options) = nosniff ]]; } && echo 0 || echo 1)" \
            "type '$(hdr content-type)' disposition '$(hdr content-disposition)'"
        verdict SEC-65 MUST "the export is audited as report.exported" "$({ [ "$after" = $((before + 1)) ]; } && echo 0 || echo 1)" "audit $before->$after"
        http GET "$BASE/r/$pt"
        verdict SEC-83 MUST "the receipt shows neither ZXNICK481 nor ZXNOTE482 (8.B tightened)" \
            "$({ [ "$HTTP_STATUS" = 200 ] && [ "$(fcount ZXNICK481)" = 0 ] && [ "$(fcount ZXNOTE482)" = 0 ]; } && echo 0 || echo 1)" \
            "status $HTTP_STATUS nickname $(fcount ZXNICK481) note $(fcount ZXNOTE482)"
        http GET "$BASE/api/orders/$pt"
        verdict SEC-83 MUST "control: the order itself still holds the nickname and the note" \
            "$({ [ "$(jbody '.nickname // empty')" = ZXNICK481 ] && [ "$(jbody '.lines[0].note // empty')" = ZXNOTE482 ]; } && echo 0 || echo 1)" \
            "nickname '$(jbody '.nickname // empty')' note '$(jbody '.lines[0].note // empty')'"
        c=$(sql "select count(*) from audit_log where coalesce(before_json, '') || coalesce(after_json, '') || coalesce(reason, '') like '%ZXNICK481%' or coalesce(before_json, '') || coalesce(after_json, '') || coalesce(reason, '') like '%ZXNOTE482%'")
        verdict SEC-83 MUST "no audit row holds the nickname or the note" "$({ [ "$c" = 0 ]; } && echo 0 || echo 1)" "$c rows"
    else
        fail SEC-65 MUST "CSV export checks (precondition: paid order at the formula table)" "$PAID_ERR"
    fi

    bad=""
    for d in 2026-13-45 '2026-11-01;drop' '../x' ''; do
        sreq OWNER_A GET /api/admin/reports/daily --get --data-urlencode "date=$d"
        case "$HTTP_STATUS" in 400 | 422) ;; *) bad="$bad [$d -> $HTTP_STATUS]" ;; esac
        if [ "$(jbody 'has("cash_by_staff")' 2>/dev/null)" = true ]; then bad="$bad [$d returned a report]"; fi
    done
    verdict SEC-66 MUST "report dates 2026-13-45, a SQL suffix, ../x and empty are refused (400 or 422)" "$({ [ -z "$bad" ]; } && echo 0 || echo 1)" "$bad"
    sreq OWNER_A GET /staff/laporan/2026-13-45.csv
    s1="$HTTP_STATUS:$(ecode)"
    c1=$(code_of -b "$(jar OWNER_A)" "$BASE/staff/laporan/x.csv")
    verdict SEC-66 MUST "CSV file names: an invalid date 422, a non-date name 404 (5.10)" \
        "$({ [ "${s1%%:*}:$c1" = 422:404 ]; } && echo 0 || echo 1)" "got $s1 $c1"
    skip SEC-66 MUST "report ranges are at most 31 days" "not applicable: reports are single-day in this build (8.A row 66)"

    outlet_patch '{"collect_nickname":false}'
    s1=$HTTP_STATUS
    place_order "$CTX_COUNTER" cash "$LINE_A" "$PRICE_A" ZXNICK481
    tk=$ORDER_TOKEN
    http GET "$BASE/api/orders/$tk"
    s2=$(jbody '.nickname')
    http GET "$BASE/q/$TBL_MAIN"
    c1=$(fcount 'name="nickname"')
    outlet_patch '{"collect_nickname":true}'
    http GET "$BASE/q/$TBL_MAIN"
    c2=$(fcount 'name="nickname"')
    verdict SEC-84 MUST "collection off: a submitted nickname is discarded and the field is absent (field present when on)" \
        "$({ [ "$s1:$s2:$c1" = 200:null:0 ] && [ "$c2" -ge 1 ]; } && echo 0 || echo 1)" "patch $s1 nickname $s2 field off $c1 on $c2"

    place_order "$CTX_COUNTER" cash "$LINE_A" "$PRICE_A" 'Pembeli Uji'
    tk=$ORDER_TOKEN
    before=$(sql "select count(*) from audit_log where action = 'order.name_forgotten' and actor_kind = 'customer'")
    http POST "$BASE/api/orders/$tk/forget-name" -H "$O_H"
    s1=$HTTP_STATUS
    http GET "$BASE/api/orders/$tk"
    s2=$(jbody '.nickname')
    after=$(sql "select count(*) from audit_log where action = 'order.name_forgotten' and actor_kind = 'customer'")
    verdict SEC-85 SHOULD "\"Hapus Nama\": 200, nickname null, audited with actor_kind customer" \
        "$({ [ "$s1:$s2" = 200:null ] && [ "$after" = $((before + 1)) ]; } && echo 0 || echo 1)" "forget $s1 nickname $s2 audit $before->$after"
    return 0
}

# Availability and abuse resistance (06 8.M; SEC-67).
sec_limits() {
    local i c n401=0 n429=0 nother=0
    reset_limits
    { printf '{"x":"'; head -c 70000 /dev/zero | tr '\0' ' '; printf '"}'; } >"$T/body70k.json"
    http POST "$BASE/api/orders" -H "$O_H" -H "$J_H" -H "Idempotency-Key: $(idem)" --data-binary "@$T/body70k.json"
    verdict SEC-67 MUST "a 70 KB JSON body on /api/orders: 413" "$({ [ "$HTTP_STATUS" = 413 ]; } && echo 0 || echo 1)" "got $HTTP_STATUS"
    login_page "$T/pre67.jar"
    for i in $(seq 1 31); do
        c=$(code_of -b "$T/pre67.jar" -X POST -H "$O_H" -H "X-Forwarded-For: 203.0.113.$i" \
            -H "X-Real-IP: 203.0.113.$i" -H "True-Client-IP: 203.0.113.$i" -H "CF-Connecting-IP: 203.0.113.$i" \
            -H "Forwarded: for=203.0.113.$i" --data-urlencode "staff_code=NOBODYX$i" \
            --data-urlencode "outlet_slug=$OUTLET_A" --data-urlencode "pin=593817" \
            --data-urlencode "_csrf=$PRE_CSRF" "$BASE/staff/login")
        case $c in 401) n401=$((n401 + 1)) ;; 429) n429=$((n429 + 1)) ;; *) nother=$((nother + 1)) ;; esac
    done
    verdict SEC-67 MUST "rotating X-Forwarded-For, X-Real-IP, True-Client-IP, CF-Connecting-IP, Forwarded: still 30 x 401 then 429" \
        "$({ [ "$n401:$n429:$nother" = 30:1:0 ]; } && echo 0 || echo 1)" "401=$n401 429=$n429 other=$nother"
    reset_limits
    return 0
}

# Privacy (06 9; SEC-80, SEC-81, SEC-86 to SEC-90).
sec_privacy() {
    local tk p bad="" c contact hits n
    place_order "$CTX_COUNTER" cash "$LINE_A" "$PRICE_A"
    tk=$ORDER_TOKEN
    verdict SEC-80 MUST "public_token length is 22" "$({ [ "${#tk}" = 22 ]; } && echo 0 || echo 1)" "length ${#tk}"
    for p in "/q/$TBL_MAIN" "/o/$OUTLET_A" "/pesanan/$tk" "/privasi?outlet=$OUTLET_A" "/"; do
        http GET "$BASE$p"
        c=$(bcount 'type="(tel|email)"|<script[^>]+src="https?://|<link[^>]+href="https?://')
        if [ "$HTTP_STATUS" != 200 ] || [ "$c" != 0 ]; then bad="$bad ${p%%\?*}($HTTP_STATUS,$c)"; fi
    done
    verdict SEC-80 MUST "customer pages: no phone or email field, no third-party script or stylesheet" "$({ [ -z "$bad" ]; } && echo 0 || echo 1)" "$bad"
    http GET "$BASE/privasi?outlet=$OUTLET_A"
    cp "$RB" "$T/privasi.html"
    verdict SEC-81 MUST "/privasi states the 30-day deletion, the queue screen rule and Hapus Nama" \
        "$({ [ "$HTTP_STATUS" = 200 ] && [ "$(fcount '30 hari')" -ge 1 ] && [ "$(fcount 'layar antrean')" -ge 1 ] && [ "$(fcount 'Hapus Nama')" -ge 1 ]; } && echo 0 || echo 1)" \
        "status $HTTP_STATUS 30hari=$(fcount '30 hari') layar=$(fcount 'layar antrean') hapus=$(fcount 'Hapus Nama')"
    verdict SEC-81 MUST "/privasi carries the C10 Midtrans sentence (8.B tightened)" "$({ [ "$(fcount "$MIDTRANS_SENTENCE")" -ge 1 ]; } && echo 0 || echo 1)" "not found"
    http GET "$BASE/q/$TBL_MAIN"
    verdict SEC-81 MUST "the menu page links the privacy notice" "$({ [ "$(fcount 'href="/privasi')" -ge 1 ]; } && echo 0 || echo 1)" "not found"
    sreq OWNER_A GET /api/admin/outlet
    contact=$(jbody '.privacy_contact // empty')
    hits=$(fcount_file "$contact" "$T/privasi.html")
    verdict SEC-86 MUST "/privasi shows the outlet's privacy contact" "$({ [ -n "$contact" ] && [ "$hits" -ge 1 ]; } && echo 0 || echo 1)" "contact set: $([ -n "$contact" ] && echo yes || echo no), hits $hits"
    verdict SEC-86 MUST "the breach runbook docs/ops/insiden-data.md exists" "$({ [ -s "$REPO_ROOT/docs/ops/insiden-data.md" ]; } && echo 0 || echo 1)" "missing"
    verdict SEC-87 MUST "/privasi names the hosting location and the controller and processor roles" \
        "$({ [ "$(fcount_file 'Data disimpan di server yang berlokasi di' "$T/privasi.html")" -ge 1 ] &&
            [ "$(fcount_file 'pengendali data' "$T/privasi.html")" -ge 1 ] && [ "$(fcount_file 'prosesor data' "$T/privasi.html")" -ge 1 ]; } && echo 0 || echo 1)" \
        "location/pengendali/prosesor missing"
    sreq MANAGER_A GET /staff/meja/cetak
    n=$({ grep -aoE "Alamat resmi: (https?://)?${HOST_ONLY//./\\.}" "$RB" || true; } | wc -l | tr -d ' ')
    c=$(fcount 'Bayar QRIS hanya dari halaman ini')
    verdict SEC-89 MUST "printed table cards show \"Alamat resmi: <host>\" and the QRIS warning, one per table" \
        "$({ [ "$HTTP_STATUS" = 200 ] && [ "$n" -ge "$N_TABLES_A" ] && [ "$c" -ge "$N_TABLES_A" ]; } && echo 0 || echo 1)" \
        "status $HTTP_STATUS host lines $n warnings $c tables $N_TABLES_A"
    skip SEC-88 SHOULD "staff anonymization keeps the audit chain" "P1 (8.A row 88, 1.2)"
    skip SEC-90 SHOULD "optional pickup code never on the TV" "P1 (8.A row 90, 1.2)"
    return 0
}

# Startup refusals and other configurations (06 8.N; SEC-25 to SEC-27, SEC-57, SEC-62,
# SEC-70 to SEC-72, SEC-91), each on an auxiliary server with a fresh data directory.
sec_startup() {
    local d adb staff outlets c1 c2 s1 s2 cookies bad acct_line code pin
    prod_env
    AUX_PORT=$(free_port)
    if aux_up prod-control "${PROD[@]}"; then
        pass SEC-70 MUST "control: a valid production configuration starts and serves /healthz"
    else
        fail SEC-70 MUST "control: a valid production configuration starts and serves /healthz" \
            "$(tail -n 3 "$AUX_LOG" 2>/dev/null | tr '\n' ' ')"
    fi
    aux_stop
    prod_env
    expect_refusal SEC-70 MUST "production refuses an http:// POS_PUBLIC_BASE_URL" POS_PUBLIC_BASE_URL "${PROD[@]}" POS_PUBLIC_BASE_URL=http://pos.example
    prod_env POS_PUBLIC_BASE_URL
    expect_refusal SEC-70 MUST "production refuses a missing POS_PUBLIC_BASE_URL" POS_PUBLIC_BASE_URL "${PROD[@]}"
    prod_env
    expect_refusal SEC-70 MUST "production refuses POS_COOKIE_SECURE=false" POS_COOKIE_SECURE "${PROD[@]}" POS_COOKIE_SECURE=false
    prod_env
    expect_refusal SEC-70 MUST "production refuses a short POS_PIN_PEPPER" POS_PIN_PEPPER "${PROD[@]}" POS_PIN_PEPPER=short
    prod_env POS_PIN_PEPPER
    expect_refusal SEC-70 MUST "production refuses a missing POS_PIN_PEPPER" POS_PIN_PEPPER "${PROD[@]}"
    prod_env POS_DATA_LOCATION
    expect_refusal SEC-70 MUST "production refuses a missing POS_DATA_LOCATION" POS_DATA_LOCATION "${PROD[@]}"
    prod_env
    expect_refusal SEC-25 MUST "POS_DEMO=true with POS_PAYMENT_MODE=midtrans is refused" 'POS_DEMO|POS_PAYMENT_MODE' \
        "${PROD[@]}" POS_DEMO=true POS_PAYMENT_MODE=midtrans MIDTRANS_SERVER_KEY=SB-Mid-server-TESTKEY
    prod_env
    expect_refusal SEC-26 MUST "production Midtrans refuses a sandbox SB- server key" 'MIDTRANS_SERVER_KEY|MIDTRANS_IS_PRODUCTION' \
        "${PROD[@]}" POS_PAYMENT_MODE=midtrans MIDTRANS_IS_PRODUCTION=true MIDTRANS_SERVER_KEY=SB-Mid-server-x
    prod_env
    expect_refusal SEC-27 MUST "MIDTRANS_BASE_URL_OVERRIDE is refused in production" MIDTRANS_BASE_URL_OVERRIDE \
        "${PROD[@]}" MIDTRANS_BASE_URL_OVERRIDE=http://127.0.0.1:9999
    expect_refusal SEC-27 MUST "MIDTRANS_BASE_URL_OVERRIDE is refused in development" MIDTRANS_BASE_URL_OVERRIDE \
        POS_ENV=development MIDTRANS_BASE_URL_OVERRIDE=http://127.0.0.1:9999
    prod_env
    expect_refusal SEC-91 MUST "POS_TEST_FIXTURES=true is refused outside test" POS_TEST_FIXTURES "${PROD[@]}" POS_TEST_FIXTURES=true
    d="$T/aux/upload-equals-db"
    rm -rf "$d"
    mkdir -p "$d/data"
    prod_env
    expect_refusal SEC-57 MUST "an upload directory equal to the database directory is refused" POS_UPLOAD_DIR \
        "${PROD[@]}" POS_DATABASE_URL="sqlite://$d/data/pos.db" POS_UPLOAD_DIR="$d/data"
    d="$T/aux/demo-copy"
    rm -rf "$d"
    mkdir -p "$d/data"
    if sqlite3 "$POS_DB_FILE" ".timeout 5000" ".backup '$d/data/pos.db'" 2>>"$T/sql.err"; then
        expect_refusal SEC-72 MUST "a database holding demo data is refused without POS_DEMO" POS_DEMO \
            POS_ENV=test POS_DATABASE_URL="sqlite://$d/data/pos.db" POS_UPLOAD_DIR="$d/data/uploads"
    else
        fail SEC-72 MUST "a database holding demo data is refused without POS_DEMO" "could not copy the database"
    fi

    prod_env
    AUX_PORT=$(free_port)
    if aux_up prod-empty "${PROD[@]}"; then
        adb="$AUX_DIR/data/pos.db"
        staff=$(sqlite3 -readonly "$adb" 'select count(*) from staff' 2>/dev/null || echo '?')
        outlets=$(sqlite3 -readonly "$adb" 'select count(*) from outlets' 2>/dev/null || echo '?')
        verdict SEC-72 MUST "an empty production database gets no staff and no outlet (no web setup)" \
            "$({ [ "$staff:$outlets" = 0:0 ]; } && echo 0 || echo 1)" "staff $staff outlets $outlets"
        http POST "$AUX_BASE/api/staff/login" -H 'Host: pos.example' -H 'Origin: https://pos.example' -H "$J_H" \
            --data-binary "$(jq -nc --arg c "$(acct OWNER_A code)" --arg p "$(acct OWNER_A pin)" --arg s "$OUTLET_A" '{staff_code: $c, outlet_slug: $s, pin: $p}')"
        verdict SEC-72 MUST "no default credentials: a known test account answers 401" "$({ [ "$HTTP_STATUS" = 401 ]; } && echo 0 || echo 1)" "got $HTTP_STATUS $(ecode)"
        c1=$(code_of -X POST -H 'Host: pos.example' -H 'Origin: https://pos.example' -H "$J_H" --data-binary '{"minutes":1}' "$AUX_BASE/_test/advance-clock")
        c2=$(code_of -H 'Host: pos.example' "$AUX_BASE/_test/fixtures")
        verdict SEC-91 MUST "production: /_test/advance-clock and /_test/fixtures answer 404" "$({ [ "$c1:$c2" = 404:404 ]; } && echo 0 || echo 1)" "got $c1 $c2"
    else
        fail SEC-72 MUST "empty production database checks (auxiliary server)" "did not start: $(tail -n 2 "$AUX_LOG" 2>/dev/null | tr '\n' ' ')"
    fi
    aux_stop

    prod_env
    AUX_PORT=$(free_port)
    if aux_up prod-demo "${PROD[@]}" POS_DEMO=true; then
        cookies="$T/prod_cookies.txt"
        : >"$cookies"
        http GET "$AUX_BASE/o/$OUTLET_A" -H 'Host: pos.example'
        hdr_lines set-cookie >>"$cookies"
        http GET "$AUX_BASE/staff/login" -H 'Host: pos.example'
        hdr_lines set-cookie >>"$cookies"
        acct_line=$({ grep -aoE '[A-Z0-9]{3,12} [0-9]{6}' "$RB" || true; } | head -n 1)
        code=${acct_line%% *}
        pin=${acct_line#* }
        if [ -n "$acct_line" ]; then
            http POST "$AUX_BASE/api/staff/login" -H 'Host: pos.example' -H 'Origin: https://pos.example' -H "$J_H" \
                --data-binary "$(jq -nc --arg c "$code" --arg p "$pin" '{staff_code: $c, pin: $p}')"
            s1=$HTTP_STATUS
            hdr_lines set-cookie >>"$cookies"
        else
            s1=none
        fi
        bad=""
        if [ "$({ grep -ci '^set-cookie:' "$cookies" || true; })" -lt 3 ]; then bad="$bad fewer-than-3-cookies"; fi
        if [ "$({ grep -i '^set-cookie:' "$cookies" || true; } | { grep -vic 'secure' || true; })" != 0 ]; then bad="$bad cookie-without-Secure"; fi
        if ! grep -qi '^set-cookie: __Host-pm_pre=' "$cookies"; then bad="$bad no-__Host-pm_pre"; fi
        if [ "$s1" = 200 ] && ! grep -qi '^set-cookie: __Host-pm_sid=.*httponly.*' "$cookies"; then bad="$bad no-__Host-pm_sid"; fi
        if [ "$({ grep -i '^set-cookie: __Host-' "$cookies" || true; } | { grep -ci 'domain=' || true; })" != 0 ]; then
            bad="$bad __Host-with-Domain"
        fi
        if ! grep -qi '^set-cookie: pm_dev=.*httponly' "$cookies"; then bad="$bad pm_dev-not-HttpOnly"; fi
        verdict SEC-71 MUST "production cookies: all Secure, staff cookies __Host- without Domain, pm_dev HttpOnly" \
            "$({ [ -z "$bad" ] && [ "$s1" = 200 ]; } && echo 0 || echo 1)" "login $s1;$bad"
    else
        fail SEC-71 MUST "production cookie checks (auxiliary server with POS_DEMO=true)" "did not start: $(tail -n 2 "$AUX_LOG" 2>/dev/null | tr '\n' ' ')"
    fi
    aux_stop

    AUX_PORT=$(free_port)
    if aux_up dev-kill POS_ENV=development POS_PUBLIC_BASE_URL="http://127.0.0.1:$AUX_PORT" POS_SW_KILL=true; then
        c1=$(code_of -X POST -H "Origin: $AUX_BASE" -H "$J_H" --data-binary '{"minutes":1}' "$AUX_BASE/_test/advance-clock")
        c2=$(code_of "$AUX_BASE/_test/fixtures")
        verdict SEC-91 MUST "development: /_test/advance-clock and /_test/fixtures answer 404" "$({ [ "$c1:$c2" = 404:404 ]; } && echo 0 || echo 1)" "got $c1 $c2"
        http POST "$AUX_BASE/api/demo/orders/$(rand_token)/settle" -H "Origin: $AUX_BASE"
        verdict SEC-25 MUST "without POS_DEMO the demo settlement answers 404 NOT_FOUND before any token lookup" \
            "$({ [ "$HTTP_STATUS:$(ecode)" = 404:NOT_FOUND ]; } && echo 0 || echo 1)" "got $HTTP_STATUS $(ecode)"
        http GET "$AUX_BASE/sw.js"
        verdict SEC-62 MUST "POS_SW_KILL serves a worker that deletes its caches and unregisters" \
            "$({ [ "$HTTP_STATUS" = 200 ] && [ "$(fcount 'unregister')" -ge 1 ] && [ "$(fcount 'caches.delete')" -ge 1 ]; } && echo 0 || echo 1)" \
            "status $HTTP_STATUS unregister $(fcount 'unregister') delete $(fcount 'caches.delete')"
    else
        fail SEC-91 MUST "development server checks (auxiliary server)" "did not start: $(tail -n 2 "$AUX_LOG" 2>/dev/null | tr '\n' ' ')"
    fi
    aux_stop
    return 0
}

# Data at rest and the audit chain (06 SEC-74, SEC-78).
sec_data() {
    local dir modes bad="" f out rc
    dir=$(dirname "$POS_DB_FILE")
    modes="dir=$(file_mode "$dir") db=$(file_mode "$POS_DB_FILE")"
    if [ "$(file_mode "$dir")" != 700 ]; then bad="$bad dir"; fi
    if [ "$(file_mode "$POS_DB_FILE")" != 600 ]; then bad="$bad db"; fi
    for f in "$POS_DB_FILE-wal" "$POS_DB_FILE-shm"; do
        if [ -e "$f" ]; then
            modes="$modes ${f##*-}=$(file_mode "$f")"
            if [ "$(file_mode "$f")" != 600 ]; then bad="$bad ${f##*-}"; fi
        fi
    done
    if [ -n "${POS_UPLOAD_DIR:-}" ] && [ -d "$POS_UPLOAD_DIR" ]; then
        modes="$modes uploads=$(file_mode "$POS_UPLOAD_DIR")"
        if [ "$(file_mode "$POS_UPLOAD_DIR")" != 700 ]; then bad="$bad uploads"; fi
    fi
    verdict SEC-74 MUST "data directory 0700; database, WAL and SHM 0600; uploads 0700" "$({ [ -z "$bad" ]; } && echo 0 || echo 1)" "$modes"
    sql_rw "delete from audit_log where id = 1"
    verdict SEC-78 MUST "deleting an audit row fails with \"audit_log is append-only\"" \
        "$({ [ "$SQL_RC" != 0 ] && [[ $SQL_OUT == *"audit_log is append-only"* ]]; } && echo 0 || echo 1)" "rc $SQL_RC: $SQL_OUT"
    sql_rw "update audit_log set action = 'x.tampered' where id = 1"
    verdict SEC-78 MUST "updating an audit row fails with \"audit_log is append-only\"" \
        "$({ [ "$SQL_RC" != 0 ] && [[ $SQL_OUT == *"audit_log is append-only"* ]]; } && echo 0 || echo 1)" "rc $SQL_RC: $SQL_OUT"
    rc=0
    out=$(cd "$T" && env -i PATH="$PATH" HOME="$HOME" POS_ENV=test POS_DATABASE_URL="sqlite://$POS_DB_FILE" \
        "$POS_BIN" audit verify 2>&1 </dev/null) || rc=$?
    ok_line=$({ printf '%s\n' "$out" | grep -cE '^OK [0-9]+ rows' || true; })
    verdict SEC-78 MUST "pesan-mandiri audit verify: exit 0 and \"OK <n> rows\"" \
        "$({ [ "$rc" = 0 ] && [ "$ok_line" -ge 1 ]; } && echo 0 || echo 1)" "exit $rc: $(printf '%s' "$out" | tail -n 1 | cut -c1-120)"
    return 0
}

# Checks that move the test clock: last, because sessions lock and bills expire (06 SEC-22,
# SEC-31, SEC-40, SEC-82).
sec_clock() {
    local qk bk ok_id s st db k1 d1 c purge n
    reset_limits
    place_order "$CTX_COUNTER" qris "$LINE_A" "$PRICE_A"
    qk=$ORDER_TOKEN
    place_order "$CTX_COUNTER" cash "$LINE_A" "$PRICE_A"
    lookup_bill KASIR_A "$ORDER_BILL"
    bk=$BILL_ORDER_ID
    advance_minutes 31
    login_api KASIR_A KASIR_CLK
    confirm_cash KASIR_CLK "$bk" "$PRICE_A" "$PRICE_A"
    verdict SEC-31 MUST "confirming an expired bill: 410 BILL_EXPIRED (8.A delta)" \
        "$({ [ "$HTTP_STATUS:$(ecode)" = 410:BILL_EXPIRED ]; } && echo 0 || echo 1)" "got $HTTP_STATUS $(ecode)"
    run_jobs
    st=$(order_state "$qk")
    verdict SEC-22 MUST "a QRIS order past its deadline is expired and cancelled by the sweeper (simulator)" \
        "$({ [ "$st" = "expired cancelled" ]; } && echo 0 || echo 1)" "got '$st'"
    skip SEC-22 MUST "the sweeper calls the gateway expire API at our deadline" \
        "needs the Midtrans mock; covered by the pos-core Rust tests of 8.C"

    reset_limits
    login_api KASIR_A KASIR_IDLE
    login_api DAPUR_A DAPUR_IDLE
    sreq KASIR_IDLE GET /api/staff/me
    k1=$HTTP_STATUS
    sreq DAPUR_IDLE GET /api/staff/me
    d1=$HTTP_STATUS
    advance_minutes 16
    sreq KASIR_IDLE GET /api/staff/me
    s="$HTTP_STATUS:$(ecode)"
    sreq DAPUR_IDLE GET /api/staff/me
    verdict SEC-40 MUST "after 16 idle minutes: cashier 401 SESSION_LOCKED, kitchen still 200" \
        "$({ [ "$k1:$d1:$s:$HTTP_STATUS" = 200:200:401:SESSION_LOCKED:200 ]; } && echo 0 || echo 1)" "before $k1 $d1, after cashier $s kitchen $HTTP_STATUS"
    advance_minutes 705
    sreq KASIR_IDLE GET /api/staff/me
    s="$HTTP_STATUS:$(ecode)"
    sreq DAPUR_IDLE GET /api/staff/me
    verdict SEC-40 MUST "after 721 minutes: both sessions 401 SESSION_EXPIRED" \
        "$({ [ "$s:$HTTP_STATUS:$(ecode)" = 401:SESSION_EXPIRED:401:SESSION_EXPIRED ]; } && echo 0 || echo 1)" "cashier $s kitchen $HTTP_STATUS $(ecode)"

    reset_limits
    place_order "$CTX_COUNTER" cash "$(line_of "$ITEM_A" 1 "[\"$OPT_A1\"]" ZXNOTE482)" "$PRICE_A" ZXNICK481
    purge=$ORDER_TOKEN
    http GET "$BASE/api/orders/$purge"
    s="$(jbody '.nickname // empty'):$(jbody '.lines[0].note // empty')"
    advance_minutes 44640
    run_jobs '{"job":"purge_pii"}'
    st=$HTTP_STATUS
    http GET "$BASE/api/orders/$purge"
    verdict SEC-82 MUST "after 31 days and purge_pii the nickname and the note are null" \
        "$({ [ "$s" = ZXNICK481:ZXNOTE482 ] && [[ $st = 200 || $st = 204 ]] && [ "$(jbody '.nickname'):$(jbody '.lines[0].note')" = null:null ]; } && echo 0 || echo 1)" \
        "before '$s' job $st after $(jbody '.nickname') $(jbody '.lines[0].note')"
    n=0
    for f in "$POS_DB_FILE" "$POS_DB_FILE-wal"; do
        if [ -f "$f" ]; then
            n=$((n + $({ LC_ALL=C grep -aoE 'ZXNICK481|ZXNOTE482' "$f" || true; } | wc -l | tr -d ' ')))
        fi
    done
    verdict SEC-82 MUST "the database and WAL bytes hold neither canary (secure_delete, checkpoint)" "$({ [ "$n" = 0 ]; } && echo 0 || echo 1)" "$n occurrences"
    c=$(sql "select (select count(*) from idempotency_keys) || '|' || (select count(*) from login_guard)")
    verdict SEC-82 MUST "idempotency and login_guard rows older than 24 h are deleted" "$({ [ "$c" = '0|0' ]; } && echo 0 || echo 1)" "rows '$c'"
    return 0
}

# Redacted logs (06 SEC-77), over everything this run sent.
sec_logs() {
    local pats="$T/leak.patterns" hits pinhits=0 alias pin f
    : >"$pats"
    printf '%s\n' ZXNICK481 ZXNOTE482 zx91234 zx9133 zx9135 ZXGPS7781 'pm_sid=' 'pm_kd=' 'pm_pre=' Idempotency >>"$pats"
    sort -u "$T/tokens.list" "$T/table_tokens.list" 2>/dev/null | { grep -E '^[A-Za-z0-9_-]{16,}$' || true; } >>"$pats"
    { grep -E '[A-Z]' "$T/bills.list" || true; } | sort -u >>"$pats"
    for f in "$T"/acct/*.csrf; do
        if [ -s "$f" ]; then cat "$f" >>"$pats"; printf '\n' >>"$pats"; fi
    done
    for f in "$T"/acct/*.jar; do
        [ -f "$f" ] || continue
        jar_value "$f" "$SID_NAME" >>"$pats"
        jar_value "$f" pm_kd >>"$pats"
    done
    sed -i.bak '/^$/d' "$pats"
    # BUILD_SPEC 3.9.1: in demo mode the server logs each demo table's /q/{token} link once at
    # startup ("event":"demo_link"). That documented exception is left out of the token grep and
    # checked on its own: those lines may hold table links only, and only with POS_DEMO=true.
    { grep -vF '"event":"demo_link"' "$POS_LOG_FILE" || true; } >"$T/log.without-demo-links"
    { grep -F '"event":"demo_link"' "$POS_LOG_FILE" || true; } >"$T/log.demo-links"
    { grep -vxF -f "$T/table_tokens.list" "$pats" || true; } >"$pats.not-table"
    hits=$({ grep -cF -f "$pats" "$T/log.without-demo-links" || true; })
    demo_bad=$({ grep -cF -f "$pats.not-table" "$T/log.demo-links" || true; })
    demo_aux=0
    for f in "$T"/aux/prod-empty/server.log "$T"/aux/prod-control/server.log "$T"/aux/dev-kill/server.log; do
        if [ -f "$f" ]; then
            demo_aux=$((demo_aux + $({ grep -cF '"event":"demo_link"' "$f" || true; })))
        fi
    done
    verdict SEC-77 MUST "startup demo links (3.9.1) hold only table links and appear only with POS_DEMO=true" \
        "$({ [ "$demo_bad:$demo_aux" = 0:0 ]; } && echo 0 || echo 1)" \
        "$(wc -l <"$T/log.demo-links" | tr -d ' ') demo lines, $demo_bad with other secrets, $demo_aux on servers without POS_DEMO"
    for alias in OWNER_A MANAGER_A KASIR_A KASIR2_A DAPUR_A KASIR_B; do
        pin=$(acct "$alias" pin)
        [ -n "$pin" ] || continue
        pinhits=$((pinhits + $({ grep -cE "\"$pin\"|=$pin([^0-9]|$)|[Pp][Ii][Nn][^0-9]{0,12}$pin" "$POS_LOG_FILE" || true; })))
    done
    verdict SEC-77 MUST "outside the 3.9.1 demo links the log holds no canary, token, bill code, session, csrf, cookie pair or Idempotency" \
        "$({ [ "$hits" = 0 ]; } && echo 0 || echo 1)" "$hits lines (patterns in $pats)"
    verdict SEC-77 MUST "the log holds no PIN of the fixture accounts" "$({ [ "$pinhits" = 0 ]; } && echo 0 || echo 1)" "$pinhits lines"
    return 0
}

# Staging-only checks (06 SEC-71 and SEC-73; section 11 item 9).
sec_staging() {
    local h=${STAGING_HOST:-} slug=${STAGING_SLUG:-demo} c tls t
    if [ -z "$h" ]; then
        skip SEC-71 MUST "staging: every Set-Cookie on a customer page carries Secure" "STAGING_HOST is not set (the local production check of section startup ran)"
        skip SEC-73 MUST "staging: HTTP redirects to HTTPS, TLS 1.3, no proxy caching, SSE unbuffered" "STAGING_HOST is not set"
        return 0
    fi
    c=$( (curl -sS --max-time "$HTTP_TIMEOUT" -D - -o /dev/null "https://$h/o/$slug" </dev/null 2>>"$T/curl.err" || true) |
        { grep -i '^set-cookie' || true; } | { grep -vic 'secure' || true; })
    verdict SEC-71 MUST "staging: every Set-Cookie on a customer page carries Secure" "$({ [ "$c" = 0 ]; } && echo 0 || echo 1)" "$c without Secure"
    c=$(code_of "http://$h/")
    verdict SEC-73 MUST "staging: plain HTTP answers 301 or 308" "$({ [[ $c = 301 || $c = 308 ]]; } && echo 0 || echo 1)" "got $c"
    tls=$(openssl s_client -connect "$h:443" -servername "$h" -tls1_3 </dev/null 2>/dev/null | { grep -c 'TLSv1.3' || true; })
    verdict SEC-73 MUST "staging: TLS 1.3 handshake" "$({ [ "$tls" -ge 1 ]; } && echo 0 || echo 1)" "no TLSv1.3"
    skip SEC-73 MUST "staging: TLS 1.0 and 1.1 are off" "a client-side refusal is not evidence (06 SEC-73); use testssl.sh --protocols"
    http GET "https://$h/staff/kasir.css"
    verdict SEC-73 MUST "staging: /staff/kasir.css reaches the app (404) and is not cached by the proxy" \
        "$({ [ "$HTTP_STATUS" = 404 ] && [ -z "$(hdr age)$(hdr x-cache)$(hdr cf-cache-status)" ]; } && echo 0 || echo 1)" "got $HTTP_STATUS"
    t=$(curl -sN --max-time 4 -o /dev/null -w '%{time_starttransfer}' "https://$h/api/tv/$slug/events" </dev/null 2>/dev/null || true)
    verdict SEC-73 MUST "staging: the TV stream's first byte arrives within 1 s (no proxy buffering)" \
        "$({ awk -v t="${t:-9}" 'BEGIN { exit !(t + 0 < 1) }'; } && echo 0 || echo 1)" "time_starttransfer $t"
    return 0
}

# ================================================================ main

want() {
    case ",${HARNESS_SECTIONS:-all}," in
        *,all,* | *",$1,"*) return 0 ;;
        *) return 1 ;;
    esac
}

summary() {
    local total p f s mf ms sf failed
    total=$(wc -l <"$RESULTS" | tr -d ' ')
    p=$({ grep -c '^PASS ' "$RESULTS" || true; })
    f=$({ grep -c '^FAIL ' "$RESULTS" || true; })
    s=$({ grep -c '^SKIP ' "$RESULTS" || true; })
    mf=$({ grep -c '^FAIL [^ ]* MUST ' "$RESULTS" || true; })
    ms=$({ grep -c '^SKIP [^ ]* MUST ' "$RESULTS" || true; })
    sf=$({ grep -c '^FAIL [^ ]* SHOULD ' "$RESULTS" || true; })
    failed=$({ grep '^FAIL ' "$RESULTS" || true; } | awk '{ print $2 }' | sort -u | tr '\n' ' ' | sed 's/ $//')
    printf 'SUMMARY checks=%s pass=%s fail=%s skip=%s must_fail=%s must_skip=%s should_fail=%s\n' \
        "$total" "$p" "$f" "$s" "$mf" "$ms" "$sf"
    printf 'SUMMARY failed_ids=%s\n' "${failed:-none}"
    printf 'SUMMARY work_dir=%s (results.txt, ev/ for failed responses)\n' "$T"
    if [ "$mf" -gt 0 ]; then
        printf 'SUMMARY verdict=FAIL (%s MUST checks failed)\n' "$mf"
        return 1
    fi
    printf 'SUMMARY verdict=PASS (every MUST check that ran passed; %s MUST checks skipped by design, see README)\n' "$ms"
    return 0
}

printf '# Pesan Mandiri security harness: %s (work dir %s)\n' "$BASE" "$T"
if ! preflight; then
    summary || true
    exit 1
fi
for section in $SECTIONS; do
    if want "$section"; then
        printf '# section %s\n' "$section"
        set +e
        (
            set -e
            "sec_$section"
        )
        rc=$?
        set -e
        if [ "$rc" != 0 ]; then
            record FAIL HARNESS MUST "section $section stopped early (exit $rc); its later checks did not run"
        fi
        cancel_unpaid || true
    fi
done
if summary; then exit 0; else exit 1; fi
