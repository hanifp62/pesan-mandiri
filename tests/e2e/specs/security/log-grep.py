#!/usr/bin/env python3
"""BUILD_SPEC 2.12 never-logged grep over the server log of a tests/security/run.sh run.

WP-QA helper (test tooling only). Usage:
    python3 -I log-grep.py <run_dir> <out.json>

<run_dir> is the RUN_DIR of tests/security/run.sh (server.log, work/). The secrets come from
the harness work files: order tokens (tokens.list), table tokens (table_tokens.list), bill codes
(bills.list), the canaries (ZXNICK481, ZXNOTE482 and the rest of leak.patterns), the fixture and
demo PINs, and the session, csrf and pre-session values of every cookie jar and *.csrf file.
Table tokens are allowed only in "demo_link" lines (OA-11 a). Exit 0 when nothing leaked.
"""
import json
import os
import re
import sys

run_dir, out_path = sys.argv[1], sys.argv[2]
work = os.path.join(run_dir, "work")


def read_lines(path):
    try:
        with open(path, encoding="utf-8", errors="replace") as fh:
            return [ln.rstrip("\n") for ln in fh]
    except FileNotFoundError:
        return []


def values(path):
    return [v.strip() for v in read_lines(path) if v.strip()]


secrets = {}  # value -> kind


def add(kind, value):
    if value and len(value) >= 6:
        secrets.setdefault(value, kind)


for v in values(os.path.join(work, "tokens.list")):
    add("order_or_public_token", v)
table_tokens = set(values(os.path.join(work, "table_tokens.list")))
for v in table_tokens:
    add("table_token", v)
bills = values(os.path.join(work, "bills.list"))
for v in bills:
    add("bill_code", v.upper())
    if len(v) == 6:
        add("bill_code", (v[:3] + "-" + v[3:]).upper())
for v in values(os.path.join(work, "leak.patterns")):
    if v.upper().startswith("ZX"):
        add("canary", v)
for c in ("ZXNICK481", "ZXNOTE482"):
    add("canary", c)
# Everything else the harness itself greps for (cookie names with "=", the Idempotency header
# name, PIN aliases): kept as its own kind, after the specific kinds above.
for v in values(os.path.join(work, "leak.patterns")):
    add("harness_leak_pattern", v)
# "__Host-pm_" (a cookie name as a Cookie or Set-Cookie value carries it), not the bare "__Host-"
# prefix: the bare prefix also matched the BUILD_SPEC 2.7 startup refusal prose of SEC-70
# ("POS_COOKIE_SECURE: false is refused in production (Secure cookies with __Host- names)"),
# which names the variable as 2.7 requires and holds no header or cookie value (rerun-1 fix).
for v in ("pm_dev=", "__Host-pm_", "X-CSRF-Token", "Set-Cookie", "Referer:"):
    add("header_text", v)

# Cookie jars and csrf files of every account the harness used.
for root, _dirs, files in os.walk(work):
    for name in files:
        p = os.path.join(root, name)
        if name.endswith(".jar"):
            for ln in read_lines(p):
                if ln.startswith("#HttpOnly_"):
                    ln = ln[len("#HttpOnly_"):]
                elif ln.startswith("#") or not ln.strip():
                    continue
                parts = ln.split("\t")
                if len(parts) >= 7 and len(parts[6]) >= 16:
                    add("cookie_value:" + parts[5], parts[6])
        elif name.endswith(".csrf"):
            for v in values(p):
                if len(v) >= 16:
                    add("csrf_token", v)

pins = set()
try:
    fx = json.load(open(os.path.join(work, "fixtures.json"), encoding="utf-8"))
    for s in fx.get("staff", []):
        pins.add(str(s.get("pin")))
except (OSError, ValueError):
    pass
for name in os.listdir(os.path.join(work, "acct")) if os.path.isdir(os.path.join(work, "acct")) else []:
    if name.endswith(".pin"):
        for v in values(os.path.join(work, "acct", name)):
            if re.fullmatch(r"\d{6}", v):
                pins.add(v)
pins.update({"111111", "222222", "333333"})

FORBIDDEN_KEYS = {"uri", "path", "query", "cookie", "set-cookie", "set_cookie", "authorization",
                  "referer", "idempotency-key", "idempotency_key", "headers", "body", "nickname",
                  "note", "notes", "pin", "signature_key", "user_agent"}


def walk_keys(obj, prefix=""):
    if isinstance(obj, dict):
        for k, v in obj.items():
            yield (prefix + k).lower(), v
            yield from walk_keys(v, prefix + k + ".")
    elif isinstance(obj, list):
        for v in obj:
            yield from walk_keys(v, prefix)


def scan(log_path, label):
    lines = read_lines(log_path)
    hits, key_hits, route_hits, pin_hits, raw_pin_substrings = [], [], [], [], 0
    routes = set()
    for i, ln in enumerate(lines, 1):
        is_demo_link = '"event":"demo_link"' in ln
        for val, kind in secrets.items():
            if val in ln:
                if kind == "table_token" and is_demo_link:
                    continue
                hits.append({"line": i, "kind": kind, "value_prefix": val[:4] + "...", "event": re.search(r'"event":"([^"]*)"', ln).group(1) if '"event":"' in ln else None})
        for pin in pins:
            if pin in ln:
                raw_pin_substrings += 1
                if re.search(r'["=]' + pin + r'(?![0-9])|pin[^,}]{0,12}' + pin, ln, re.I):
                    pin_hits.append({"line": i, "pin_prefix": pin[:2] + "****"})
        try:
            obj = json.loads(ln)
        except ValueError:
            continue
        for k, v in walk_keys(obj):
            leaf = k.rsplit(".", 1)[-1]
            if leaf in FORBIDDEN_KEYS:
                key_hits.append({"line": i, "key": k})
            if leaf == "route" and isinstance(v, str):
                routes.add(v)
                if "?" in v or re.search(r"/(q|pesanan|r|api/orders)/[A-Za-z0-9_-]{16,}", v):
                    route_hits.append({"line": i, "route": v})
    return {
        "log": label,
        "lines": len(lines),
        "secret_values_checked": len(secrets),
        "pins_checked": len(pins),
        "secret_hits": hits,
        "pin_hits": pin_hits,
        "raw_pin_substrings_ignored": raw_pin_substrings,
        "forbidden_key_hits": key_hits,
        "raw_route_hits": route_hits,
        "distinct_routes": sorted(routes),
        "demo_link_lines": sum(1 for ln in lines if '"event":"demo_link"' in ln),
    }


reports = [scan(os.path.join(run_dir, "server.log"), "server.log (main test server)")]
aux = os.path.join(work, "aux")
if os.path.isdir(aux):
    for name in sorted(os.listdir(aux)):
        p = os.path.join(aux, name, "server.log")
        if os.path.isfile(p):
            reports.append(scan(p, "aux/" + name + "/server.log"))

kinds = {}
for k in secrets.values():
    kinds[k.split(":")[0]] = kinds.get(k.split(":")[0], 0) + 1
result = {"secret_kinds": kinds, "bill_codes": len(bills), "table_tokens": len(table_tokens),
          "reports": reports}
leaked = any(r["secret_hits"] or r["pin_hits"] or r["forbidden_key_hits"] or r["raw_route_hits"]
             for r in reports)
result["verdict"] = "FAIL" if leaked else "PASS"
with open(out_path, "w", encoding="utf-8") as fh:
    json.dump(result, fh, indent=1)
main = reports[0]
print(json.dumps({"verdict": result["verdict"], "secret_kinds": kinds,
                  "main_lines": main["lines"], "main_secret_hits": len(main["secret_hits"]),
                  "main_pin_hits": len(main["pin_hits"]), "main_key_hits": len(main["forbidden_key_hits"]),
                  "main_route_hits": len(main["raw_route_hits"]), "demo_link_lines": main["demo_link_lines"],
                  "aux_logs": len(reports) - 1,
                  "aux_hits": sum(len(r["secret_hits"]) + len(r["pin_hits"]) + len(r["forbidden_key_hits"]) + len(r["raw_route_hits"]) for r in reports[1:])}))
sys.exit(1 if leaked else 0)
