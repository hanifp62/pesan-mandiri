# Security harness (BUILD_SPEC 8.B)

`harness.sh` is the bash harness of `docs/research/06-security.md` section 5, adapted to this
build as BUILD_SPEC 8.B requires: the renames of BUILD_SPEC 5.8, every fixture value read from
`GET /_test/fixtures` (3.9.3) when the run starts, and the three tightened checks (SEC-58 against
the per-message key lists of 6.4 with the subset relation, SEC-83 grepping `ZXNOTE482` as well as
`ZXNICK481` on the receipt, SEC-81 grepping the C10 Midtrans sentence). `run.sh` builds the
release binary, starts it with the test configuration of 13.2 on a fresh data directory, runs
the harness and stops the server.

Every MUST check must pass (8.B). A failing SHOULD is reported with its reason. The harness is a
test asset, not product code; `tests/security/results/` belongs to WP-QA (12.9).

## What it covers

The harness runs 19 sections in this order; `HARNESS_SECTIONS` picks a subset.

| Section | 06 part | Checks |
|---|---|---|
| `static` | SEC-52, 53, 60, 76 | repository greps (DoD items 5, 8, 10) and `cargo deny` when installed |
| `ids` | 6.A | token sizes and handles, uniform 404 and probe throttle, tokens never logged, private token pages, `pm_dev` |
| `orders` | 6.B | strict schema, `expected_total`, bounds, modifiers, context from the token, sold out, idempotency, NAT-aware spam caps |
| `cash` | 6.D | bill codes and lookup scoping, exactly-once confirmation (5 rounds of 20 parallel requests), conflict answers, counter orders, cash per cashier |
| `state` | 6.E | compare-and-set transitions, undo window, permission matrix with the layer-ordering probes, tenant scoping |
| `payments` | 6.C | what the simulator configuration can show (see "Skipped by design") |
| `auth` | 7.F | PIN storage, login page, IP throttle, `next` allowlist, fixation, revocation, step-up, race-proof lockout, unknown-device ceiling |
| `browser` | 7.G | CSRF matrix (origin guard, `X-CSRF-Token`, form `_csrf`), no CORS, header matrix over 18 pages and APIs (exact 8.G CSP, framing, Permissions-Policy per surface, caching, robots), Host allowlist |
| `content` | 7.H, 7.I | escaping with numeric canaries, JSON island, input normalization, upload pipeline and serving isolation |
| `realtime` | 7.J | TV and customer stream projections, staff stream tenancy and logout, stream caps and headers |
| `pwa` | 7.K | `/sw.js` headers, offline page |
| `admin` | 8.L | table token regeneration, money bounds, admin mutations, CSV export, report parameters, nickname switch, "Hapus Nama" |
| `limits` | 8.M | body limit, forwarded-header rotation |
| `privacy` | 9 | data minimization, privacy notice, contact, hosting, anti-phishing cues |
| `startup` | 8.N | fail-closed configuration and other environments on auxiliary servers |
| `data` | SEC-74, 78 | file modes, append-only audit triggers, `audit verify` |
| `clock` | SEC-22, 31, 40, 82 | checks that move the test clock (last: sessions lock, bills expire) |
| `logs` | SEC-77 | the server log against every secret the run used |
| `staging` | SEC-71, 73 | HTTPS deployment checks, only with `STAGING_HOST` |

## How to run

```sh
tests/security/run.sh                                # build (cargo --locked) and run on port 7402
tests/security/run.sh target/release/pesan-mandiri    # run an existing binary
PORT=7410 RUN_DIR=/tmp/pm-sec tests/security/run.sh   # another port, a chosen run directory
HARNESS_SECTIONS=orders,cash tests/security/run.sh    # a subset (preflight always runs)
```

`run.sh` prints the log path first and repeats the `FAIL` and `SUMMARY` lines at the end. It
starts the binary with a clean environment (`env -i`): `POS_ENV=test POS_DEMO=true
POS_TEST_FIXTURES=true`, simulator gateway, `POS_BIND=127.0.0.1:$PORT`,
`POS_PUBLIC_BASE_URL=http://127.0.0.1:$PORT`, `POS_DATABASE_URL=sqlite://<run>/data/pos.db`,
`POS_UPLOAD_DIR=<run>/data/uploads`. Without a binary argument it runs
`cargo build --release -p pos-server --locked` with `$CARGO_TARGET_DIR` (default `target/`).

`harness.sh` can also run against a server started by hand. It needs `BASE` (loopback only),
`POS_LOG_FILE` (the server's stdout and stderr), `POS_DB_FILE`, `POS_BIN` (for the startup
refusals, the auxiliary servers and `audit verify`) and `POS_SERVER_PID`; optional inputs are
listed in its header. Tools: bash 3.2 or newer, curl, jq, sqlite3, python3 (standard library
only), openssl.

Never point the harness at a real outlet: it locks accounts, resets a PIN, voids an order,
regenerates a table QR, changes menu names and prices (and restores them) and moves the test
clock by 31 days. A non-loopback `BASE` is refused unless `HARNESS_ALLOW_REMOTE=1`.

Auxiliary servers (startup refusals, production, development, trusted proxy) bind free ports
chosen at run time, each with its own data and working directory, and are stopped by the
harness's exit trap; `run.sh` also stops anything the harness recorded in
`work/background.pids`.

## How to read the output

Each check prints one line:

```text
PASS SEC-45 MUST unsafe request with a foreign Origin: 403 CSRF_REJECTED
FAIL SEC-30 MUST 20 parallel confirmations by two cashiers, 5 rounds: exactly one payment and one queue number -- [round 2: 200=2 409=18 db=2|2 ]
SKIP SEC-17 MUST settlement only after a fresh status check with the exact amount -- 06 assumes POS_PAYMENT_GATEWAY=midtrans ...
```

The format is `PASS|FAIL|SKIP <SEC-id> <MUST|SHOULD> <short text>`, with ` -- <evidence>` on
failures and skips. A SEC id can have several lines, one per observable expectation. Lines
starting with `#` are progress notes. `HARNESS` as the id marks a harness precondition or a
section that stopped early; it counts as a failed MUST because checks did not run.

The run ends with:

```text
SUMMARY checks=N pass=P fail=F skip=S must_fail=MF must_skip=MS should_fail=SF
SUMMARY failed_ids=...
SUMMARY work_dir=...
SUMMARY verdict=PASS|FAIL ...
```

Exit status: 1 when any MUST check failed, 2 on a usage or startup error, 0 otherwise. The work
directory keeps `results.txt`, `fixtures.json`, the last response of every failure
(`ev/<id>.<line>.body` and `.headers`), refusal logs (`ev/<id>.refusal.log`), stream captures
(`sse/`), the CSV export and each auxiliary server's log (`aux/<name>/server.log`).

A failure is a candidate finding, not a confirmed one. Triage follows 06 section 11: reproduce
from a fresh session, check the layer order (the matrix of SEC-36 already sends both a malformed
body and `{}`), compare bodies and database rows rather than status codes, repeat race tests
(SEC-30 runs 5 rounds), treat encoded output as correct, and keep disproved candidates in a
retraction appendix. A raw client forging `Origin` is expected and not a finding.

## How the checks avoid false results

- Every refusal check of section `startup` changes one variable of a production configuration
  that is first proven to start (the SEC-70 control line), and passes only on exit status 2 with
  a message naming that variable (BUILD_SPEC 2.7), so a refusal for another reason cannot pass.
- 403 checks also compare the error code, so a `CSRF_REJECTED` cannot pass for a permission
  denial; every staff API request carries the session's `X-CSRF-Token` unless the check is about
  that token.
- Leak checks have positive controls: the TV stream must carry the canary order's events, outlet
  A's staff stream must see the order that outlet B's must not, the order must still hold the
  nickname the receipt hides, the nickname field must appear again when collection is switched
  back on, and the log must contain the route template of the request whose token must be absent.
- Payment, transition, upload and lockout checks read the database row as well as the HTTP code
  (body-diff rule).
- PIN leak greps match only quoted, `=` or `pin`-prefixed values, so a timestamp that happens to
  contain six fixture digits is not a hit.

## Adaptations of the 06 harness

The 5.8 mapping is applied as written: `context` instead of `entry`, `lines[].item_id`,
`amount_received`, `_csrf` and `X-CSRF-Token`, the `/api/admin/...` paths with
`expected_updated_at` from a preceding `GET`, `POST /api/orders/{t}/payment` and `/check`,
`/api/staff/bills/{order_id}/...` after a lookup by code, `/_test/run-jobs {"job":"purge_pii"}`,
`/_test/advance-clock {"minutes": n}`, the SCREAMING_SNAKE codes (`BILL_EXPIRED` and
`BILL_CANCELLED` are 410), `/api/tv/{slug}/events`, `/api/demo/orders/{token}/settle`, fixture
staff codes with `outlet_slug` in every login. Other values the 06 text left as placeholders come
from the binding contract and are listed here so the verify stage can see them:

| 06 text | This harness | Source |
|---|---|---|
| order creation answers 200 | 201 `OrderCreated` | 5.3 |
| error body `{"code"}` | `{"error":{"code","message","retryable","details","fields"}}` | `pos_core::error` |
| `brand_color`, `active`, `name`, `new_pin` | `brand_action_color`, `is_active`, `display_name`, `new_pin` | 5.2 DTOs |
| `POS_MIDTRANS_ENV`, `POS_MIDTRANS_SERVER_KEY` | `MIDTRANS_IS_PRODUCTION`, `MIDTRANS_SERVER_KEY`, `POS_PAYMENT_MODE` | 2.7 (5.8 lists only two env renames) |
| refusals: non-zero exit | exit status 2 and the variable named | 2.7 |
| customer qty limit 50 | 20 (also 51 is sent) | 8.A row 08, 3.8 |
| nickname 24, note 140 | 20 and 120 | 8.A row 55, 3.8 |
| upload bomb 422 | 413 `UPLOAD_TOO_LARGE` | 5.9 |
| report date 400 | 400 or 422 `REPORT_DATE_INVALID` | 5.5 |
| CSV formula in a menu name | in a table label (`=SUM(91235)`) | 5.10 has no item-name column |
| `grep -c` of three privacy phrases | each phrase must appear | maud renders a page on one line |
| `Kontak privasi` on `/privasi` | the outlet's `privacy_contact` value | C10 has no such heading |
| inline script regex | ignores `<script type="application/json">` data islands | 5.1 |
| logout with the login `csrf` | session `_csrf` from a staff page | 4.7 |
| SEC-36 manager void `{}` 403 | 403 `STEP_UP_REQUIRED` (a manager may initiate, D-19) | 4.7 |
| SEC-64 self role change 403 | 403 `FORBIDDEN` or 409 `SELF_CHANGE_NOT_ALLOWED` | 5.8, 4.7 |
| SEC-64 last owner | 409 `LAST_OWNER` or `SELF_CHANGE_NOT_ALLOWED` (the demo seed adds a second owner) | 3.9.3 |
| SEC-58 key set equality | per-message subset, nested objects included | 8.B, 6.4 |
| restart for SEC-39 persistence | the `login_guard` row with `locked_until` | 4.7 |

## Check map

Level is the 8.A level. Section numbers are BUILD_SPEC sections unless marked 06.

| SEC | Level | Harness section | Checks (short texts) | BUILD_SPEC |
|---|---|---|---|---|
| 01 | MUST | ids | public token 22 chars; no internal `order_id`; `pm_dev` 22; table token 16; session 43; queue code, internal id and bill code are no customer handle | 3.5, 8.A |
| 02 | MUST | ids | 30 x 404 then 429; identical 404 bodies; malformed equals unknown | 4.5 `TokenProbe`, 5.1 |
| 03 | MUST | ids | route template logged, token never; `Referrer-Policy` | 2.10, 2.12, 8.G |
| 04 | MUST | admin | old QR 410, old token 410 `TABLE_QR_REVOKED`, new QR 200, one audit row | 4.2, 5.3 |
| 05 | SHOULD | ids, browser | `no-store`, `X-Robots-Tag`, meta robots on order and receipt; robots header on staff and TV | 5.3, 8.G |
| 06 | MUST | orders | client `price` field 400, no order | 4.1 `ApiJson` |
| 07 | MUST | orders | stale total 409 `TOTAL_CHANGED` with the real total, no order | 4.2 |
| 08 | MUST | orders | seven bad quantities refused, no order | 3.8, 4.2 |
| 09 | MUST | admin | admin price i64::MAX 422; DB CHECK; order over the cap 422 `ORDER_TOTAL_TOO_LARGE` | 3.6, 3.1 |
| 10 | MUST | orders | four option faults 422 `OPTION_SELECTION_INVALID` | 4.2 |
| 11 | MUST | orders | five context fields 400; `manual_table` 400 | 5.2, D-66 |
| 12 | MUST | orders | 409 `ITEM_SOLD_OUT` naming the item with `details.quote` | 4.2 |
| 13 | MUST | orders, cash | one order for 10 parallel requests; reused key 422; missing key 400; one key on two bills | 4.6, D-68 |
| 14 | MUST | orders | 3 unpaid per device; 8 unpaid per table with spoofed XFF; `Retry-After` | 4.5 |
| 15 | SHOULD | ids | one `pm_dev` with HttpOnly, SameSite=Lax, Path, Max-Age | 8.F |
| 16 | MUST | payments | forged notification: 401 with Midtrans, or 404 (not enabled) in simulator mode, state unchanged either way; 70 KB 413 in every mode; the 401 signature path is skipped in simulator mode | 7.3 |
| 17 to 19, 21, 23 | MUST | payments | skipped by design (gateway mock) | 7.3, 7.4 |
| 20 | MUST | payments | gateway ref `PM-` + 12 base32 and not the token (database); charge body skipped | 3.5, 7.1 |
| 22 | MUST | clock | simulator QRIS past its deadline is `expired cancelled`; gateway expire call skipped | 7.5 |
| 24 | MUST | payments | check twice: 200 then 429 `PAYMENT_CHECK_TOO_SOON`, `Retry-After` at most 10 | 4.5, 7.4 |
| 25 | MUST | payments, startup | demo settle marks paid (control); `[Contoh Simulasi]` banner; demo with midtrans refused; without demo 404 `NOT_FOUND` | 7.7, 2.7 |
| 26 | MUST | payments, startup | key absent from settings and log (midtrans mode only); production refuses an `SB-` key | 2.7 |
| 27 | MUST | startup | override refused in production and development; timeout skipped | 2.7, 7.1 |
| 28 | MUST | payments | "Biaya tambahan QRIS Rp0"; `qris_fee` 0; no surcharge setting | 5.2 |
| 29 | MUST | cash | code alphabet; case and dash normalized; other outlet 404, no session 401; about 30 lookups then 429 | 3.5, 4.5 |
| 30 | MUST | cash | 5 rounds x 20 parallel: one payment, one queue number; `CASH_INSUFFICIENT`; missing amount 400; `TOTAL_CHANGED` | 4.2 |
| 31 | MUST | cash, clock | paid 409 `ORDER_ALREADY_PAID` with method; cancelled 410; expired 410 | 5.8, 4.2 |
| 32 | MUST | cash | confirmation without `amount_received` 400; browser half skipped | 10.2 S2 |
| 33 | MUST | cash | counter order with `price` or `service_mode` 400 | 5.2 |
| 34 | SHOULD | cash | `cash_by_staff` keys | 5.2 |
| 35 | MUST | state | unpaid never enters the kitchen; no skip; one of two parallel transitions; customer cancel of paid 409; undo inside and after 5 s | 3.4.1, 4.2 |
| 36 | MUST | state | 12-row permission matrix with malformed and `{}` bodies; refused kitchen confirm leaves the bill unpaid | 4.7 |
| 37 | MUST | state, realtime | other outlet's order, item, bill 404; `outlet_id` field 400; outlet B's staff stream sees nothing of A | 4.2, 3.9.3 |
| 38 | MUST | auth | weak PIN 422; no hashes in the staff API; argon2id parameters | 4.7, 3.8 |
| 39 | MUST | auth | 20 parallel wrong PINs: at most 3 evaluated; still 423; persisted; owner unlock (control); unknown-device ceiling and known-device bypass on a trusted-proxy server | 4.7 |
| 40 | MUST | auth, clock | new token on login; cookie attributes; planted 401, issued 200; logout `Clear-Site-Data`; idle lock 16 min (kitchen exempt); expiry 721 min | 4.7, 8.F |
| 41 | MUST | auth | PIN reset revokes two live sessions | 4.2, 4.7 |
| 42 | MUST | auth | void 403 `STEP_UP_REQUIRED`; with the owner PIN 200 and one audit row with the reason | 4.7, 7.6 |
| 43 | MUST | auth | no display name on the login page; PIN input attributes | 4.7 |
| 44 | MUST | auth | 31 logins: 30 x 401 then 429 | 4.5 |
| 45 | MUST | browser | foreign Origin, `same-site`, no origin, `text/plain`, GET, no `X-CSRF-Token`; state unchanged; control; form `_csrf` and login pre-session pair | 2.10, 4.7 |
| 46 | MUST | browser | no `Access-Control-*` on preflight, GET and every sampled response | 8.G |
| 47 | MUST | browser | `X-Frame-Options` and `frame-ancestors` on HTML | 8.G |
| 48 | MUST | browser | exact CSP; no inline script, handler or `style=` | 8.G, 5.1 |
| 49 | MUST | browser | base headers on every response; COOP; Permissions-Policy per surface; CORP; `Cache-Control` | 8.G, 5.1 |
| 50 | MUST | auth | six hostile `next` values to the role home, `/staff/antrean` kept | 4.7 |
| 51 | SHOULD (MUST part) | browser | foreign Host 421; print page ignores `X-Forwarded-Host` | 2.10 |
| 52 | MUST | static, content | `PreEscaped` allowlist; menu name escaped with marker | 9.x, DoD 10 |
| 53 | MUST | static | JS sink grep; browser half skipped | 9.7, DoD 8 |
| 54 | MUST | content | `</script>` in a menu name and in a note never raw | 5.1 |
| 55 | MUST | content | "Budi" normalization; markup nickname 422; 21 and 121 characters 422; brand color 422 | 3.8 |
| 56 | MUST | content | SVG 415; polyglot accepted and cleaned; file mode 0600; bomb 413 with RSS growth under 100 MB; 4 MB 413 `UPLOAD_TOO_LARGE` (C-24); kitchen 403 | 5.9 |
| 57 | MUST | content, startup | photo headers including the sandbox CSP; uuid `.jpg` names; traversal 404; upload dir equal to the database dir refused | 5.9, 2.7 |
| 58 | MUST | realtime | TV carried the canary (control); per-message subsets; no canary or money; snapshot; TV page; other customer's stream | 6.4, 5.2 |
| 59 | MUST | realtime | staff stream ends within 15 s of logout with `session.ended` | 6.4 |
| 60 | MUST | static, realtime | no `panic = "abort"`; keep-alive; 5 streams then 429; SSE headers | 6.2, 6.3 |
| 61 | MUST | pwa | skipped by design (browser) | 9.5 |
| 62 | MUST | pwa, startup | `/sw.js` headers; kill-switch worker | 9.5, 2.7 |
| 63 | MUST | pwa | `/offline` has no order data; browser half skipped | 10.1 C8 |
| 64 | MUST | admin | manager to owner refused; manager cannot create a manager; owner cannot deactivate itself; settings bounds; price audit | 4.2, 5.2 |
| 65 | MUST | admin | formula cell quoted with `'`; no nickname or note; headers; `report.exported` | 5.10 |
| 66 | MUST | admin | four bad dates; CSV names; ranges skipped (not applicable) | 3.7, 5.10 |
| 67 | MUST | limits | 70 KB body 413; five forwarding headers rotated, still throttled | 2.10, 2.7 |
| 68 | MUST | payments | switch to cash after a failed QRIS; 201 payment_error path skipped (pos-core test) | 7.4 |
| 69 | MUST | payments | skipped by design (gateway mock) | 7.2 |
| 70 | MUST | startup | control start; http, missing base URL; cookie secure false; short and missing pepper; missing data location | 2.7 |
| 71 | MUST | startup, staging | production server: every cookie Secure, `__Host-` without Domain, `pm_dev` HttpOnly; staging when set | 8.F |
| 72 | MUST | startup | demo data without demo refused; empty production database has no staff or outlet; a known account 401 | 2.11, 3.9.2 |
| 73 | MUST | staging | redirect, TLS 1.3, no proxy cache, SSE first byte (needs `STAGING_HOST`) | 8.D |
| 74 | MUST | data | modes 0700 and 0600 | 2.9 |
| 75 | MUST | orders | a body of `{` and an unknown field: 400 `INVALID_REQUEST` with no serde, sqlx, panic or source text | 4.1, 5.8 |
| 76 | SHOULD | static | `forbid(unsafe_code)`; `cargo deny` when installed | 13.4 |
| 77 | MUST | logs | no canary, token, bill code, session or csrf value, cookie pair, `Idempotency`, PIN; the startup demo links of 3.9.1 are the only lines allowed to hold table links, and only with `POS_DEMO=true` | 2.12, 3.9.1 |
| 78 | MUST | data | delete and update refused by the trigger; `audit verify` | 4.4, 2.11 |
| 79 | SHOULD | browser | `csrf_rejected` logged with `"security": true` | 2.12 |
| 80 | MUST | privacy | token length; no phone or email field, no third-party script or stylesheet | 3.8, 5.2 |
| 81 | MUST | privacy | three phrases; the C10 Midtrans sentence; link from the menu | 8.E, 10.1 C10 |
| 82 | MUST | clock | nickname and note null after 31 days; no canary bytes in database or WAL; idempotency and `login_guard` rows gone | 3.8, 2.11 |
| 83 | MUST | admin | receipt without either canary; the order still holds both (control); no canary in audit rows | 5.2, 4.4 |
| 84 | MUST | admin | nickname discarded and field absent when off; field back when on | 4.2 |
| 85 | SHOULD | admin | forget-name 200, null, audited as customer | 5.3 |
| 86 | MUST | privacy | privacy contact shown; `docs/ops/insiden-data.md` exists | 8.E, 12.8 |
| 87 | MUST | privacy | hosting sentence, controller and processor | 8.E |
| 88, 90 | SHOULD | privacy | skipped (P1, 8.A) | 1.2 |
| 89 | MUST | payments, privacy | QRIS page names the merchant; cards show "Alamat resmi" and the QRIS warning per table | 10.1 C4, 10.2 S6 |
| 91 | MUST | preflight, startup | hooks answer in test; 404 in production and development; fixture flag refused outside test | 5.7, 2.7 |

## Skipped by design

| SEC | Part | Why | Verified instead |
|---|---|---|---|
| 16 (401 signature path), 17, 18, 19, 20 (charge body), 21, 22 (expire call), 23, 26 (runtime grep), 27 (timeout), 68 (503), 69 | Midtrans flows | 06 needs `POS_PAYMENT_GATEWAY=midtrans` with a gateway mock and the fixture; 2.7 refuses `POS_DEMO=true` with midtrans and the 3.9.3 fixture is seeded only with `POS_DEMO=true`, so 8.B runs the simulator | pos-core Rust tests of 8.C (signature vectors, amount mismatch, late and double payment) |
| 32, 53, 61, 63 | browser halves | need a real browser (keystrokes, dialogs, `caches.keys`, `localStorage`) | Playwright in WP-QA (13.2) |
| 66 | ranges | reports are single-day in this build | 8.A row 66 |
| 71, 73 | staging | need HTTPS and the proxy | `STAGING_HOST`; SEC-71 also runs locally on a production auxiliary server |
| 76 | `cargo deny` | only when installed | 13.4 release gate |
| 88, 90 | | P1 | 1.2 |
