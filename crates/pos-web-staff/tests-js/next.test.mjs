// node --test crates/pos-web-staff/tests-js: the login `next` rule (06 SEC-50) agrees with the
// server's (login.rs `login_target`): the /staff allowlist, never the login or logout page, and
// only an area the role may open.
import { test } from "node:test";
import assert from "node:assert/strict";

import { loginTarget } from "../assets/js/next.js";

const HOME = { owner: "/staff/kasir", manager: "/staff/kasir", cashier: "/staff/kasir", kitchen: "/staff/antrean" };
const target = (next, role) => loginTarget(next, role, HOME[role]);

test("allowed areas per role", () => {
  assert.equal(target("/staff/antrean", "cashier"), "/staff/antrean");
  assert.equal(target("/staff/kasir", "kitchen"), "/staff/antrean");
  assert.equal(target("/staff/laporan", "cashier"), "/staff/kasir");
  assert.equal(target("/staff/laporan", "manager"), "/staff/laporan");
  assert.equal(target("/staff/menu/baru", "owner"), "/staff/menu/baru");
  assert.equal(target("/staff/pengaturan", "owner"), "/staff/pengaturan");
});

test("anything off the allowlist goes home", () => {
  for (const bad of [
    "https://evil.example/staff",
    "//evil.example",
    "/staff/../admin",
    "/staff/Kasir",
    "/staff/kasir?tab=bungkus",
    "/staff/login",
    "/staff/logout",
    "/stafff",
    "/staff/orders/x",
    "",
    null,
    undefined,
    42,
  ]) {
    assert.equal(target(bad, "owner"), "/staff/kasir", String(bad));
  }
  assert.equal(target("/staff", "kitchen"), "/staff/antrean");
});
