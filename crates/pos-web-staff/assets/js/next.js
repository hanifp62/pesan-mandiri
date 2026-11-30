// The `next` rule of the login page (06 SEC-50), the browser half of `login_target` in
// login.rs: a `/staff` path of lowercase segments, never the login or logout page itself, and
// only an area the role may open (pos-ui StaffNav::allowed_for). Anything else goes to the role
// home the server sends. Pure, so node --test checks it.

const NEXT_RE = /^\/staff(\/[a-z0-9-]+)*\/?$/;
const AREAS = Object.freeze({
  kasir: ["owner", "manager", "cashier"],
  antrean: ["owner", "manager", "cashier", "kitchen"],
  menu: ["owner", "manager"],
  meja: ["owner", "manager"],
  laporan: ["owner", "manager"],
  pengaturan: ["owner", "manager"],
});

/** The page to open after a login: an allowed `next`, else `home`. */
export function loginTarget(next, role, home) {
  if (typeof next !== "string" || !NEXT_RE.test(next) || /^\/staff\/log(in|out)/.test(next)) return home;
  const area = next.split("/")[2];
  if (!area) return home;
  const roles = AREAS[area];
  return roles && roles.includes(role) ? next : home;
}
