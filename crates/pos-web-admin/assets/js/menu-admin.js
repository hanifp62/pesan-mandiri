// S5 Menu (BUILD_SPEC 10.2 S5, 03 S5): progressive enhancement of the server-rendered pages.
// Without this module every action is a plain form post. With it:
// - the inline price editor shows "Dibaca sebagai Rp15.500" and the 5x or one-fifth caution
//   while typing, saves with PATCH /api/admin/menu-items/{id} (expected_updated_at, 409
//   EDIT_CONFLICT with "Muat Ulang"), Enter saves and Escape cancels;
// - the Ada or Habis switch saves at once (POST /api/staff/menu-items/{id}/availability), says
//   "Menyimpan…" after 300 ms and that the connection is slow after 3 s, keeps an unsure answer
//   on the row with "Periksa Status", and follows the kitchen's changes over the staff stream
//   (menu.availability_changed); after each change the row reads the item's new version, so the
//   next price save is not a false EDIT_CONFLICT;
// - "Arsipkan" replaces the row with an inline "Urungkan" that takes the focus, next to the
//   10 s "Urungkan" toast (archive, then restore);
// - categories move with "Naikkan" and "Turunkan" (POST /api/admin/categories/sort);
// - search and the Semua, Ada, Habis filter work without a reload;
// - the item form previews the customer card, checks name, category and price when a field is
//   left, asks before leaving with unsaved edits, checks a chosen photo's format and size at
//   once (keeping the current photo), downscales a large photo on the device (longest side
//   1600 px) and uploads it with progress; on the create page a chosen photo is uploaded right
//   after the item is created;
// - the option group form adds and removes option rows and explains the rule in plain words.
// All copy comes from the page's data island (#pm-admin), written by the server.

import { csrfToken, request } from "../../ui/js/api.js";
import { announce, cloneTemplate, h, qs, qsa } from "../../ui/js/dom.js";
import { parseRupiahInput, rupiah } from "../../ui/js/format.js";
import { connect } from "../../ui/js/sse.js";
import { toast } from "../../ui/js/toast.js";
import { setBusy } from "../../ui/js/ui.js";
import { fill, fitWithin, groupProblems, moveId, priceCaution, priceProblem, ruleText } from "./admin-lib.js";
import { guardUnsaved, initPage } from "./admin-page.js";

// the server's photo limit in bytes (pos_core::domain::limits::PHOTO_MAX_BYTES, 5.9 "3 MB",
// 05 8.6), not 3 MiB: a bigger file is re-encoded on the device before it is sent
const MAX_UPLOAD = 3000000;
const PHOTO_TYPES = ["image/jpeg", "image/png", "image/webp"];

function island() {
  try {
    const el = document.getElementById("pm-admin");
    return el ? JSON.parse(el.textContent || "{}") : {};
  } catch (_) {
    return {};
  }
}

const T = island().copy || {};
const page = qs("[data-page]");
const kind = page ? page.dataset.page : "";

for (const el of qsa("[data-js-hide]")) el.hidden = true;
// the error summary of a failed form takes the focus (admin-page.js focusFirstError)
initPage({ ownsBanner: kind !== "menu-list" });

/** An inline error paragraph under a field (created once, text only). */
function fieldError(field, message) {
  const wrap = field.closest(".field") || field.parentElement;
  let p = wrap ? qs("[data-js-error]", wrap) : null;
  // the server's message of a re-rendered form gives way to the live check
  const server = field.id ? document.getElementById(`${field.id}-error`) : null;
  if (server) server.hidden = true;
  if (!message) {
    if (p) p.remove();
    field.removeAttribute("aria-invalid");
    return;
  }
  if (!p && wrap) {
    p = h("p", { class: "field-error", "data-js-error": "", id: `${field.id}-js-error`, role: "alert" });
    wrap.append(p);
  }
  if (p) p.textContent = message;
  field.setAttribute("aria-invalid", "true");
  const ids = new Set((field.getAttribute("aria-describedby") || "").split(" ").filter(Boolean));
  ids.add(`${field.id}-js-error`);
  field.setAttribute("aria-describedby", [...ids].join(" "));
}

// The server's three price messages (pos-core PriceParseError: Empty, Invalid, OutOfRange).
function priceMessage(raw) {
  const problem = priceProblem(raw);
  if (problem === "empty") return T.price_empty;
  return problem === "range" ? T.price_range : T.price_invalid;
}

// ================================================================ list page

function rowName(row) {
  const a = qs(".item-row-name", row);
  return a ? a.textContent.trim() : "";
}

function updateSummary() {
  const out = qs("[data-menu-summary]");
  if (!out) return;
  const rows = qsa("[data-item-list] [data-item-id]").filter((r) => r.dataset.archived !== "1");
  const soldOut = rows.filter((r) => r.dataset.available === "0").length;
  out.textContent = fill(T.summary, { n: rows.length, m: soldOut });
}

/**
 * Moves one archived (-1) or restored (+1) item in the category pane, so "Semua (n)" and the
 * item's category agree with the summary line. A delta, not a recount: with a category filter
 * the list holds only that category's rows.
 */
function shiftCounts(categoryId, delta) {
  const all = qs("[data-category-list] [data-count-all]");
  if (all) {
    const n = Math.max(0, (Number(all.dataset.countAll) || 0) + delta);
    all.dataset.countAll = String(n);
    all.textContent = fill(T.all_count, { n });
  }
  const cat = categoryId ? qsa("[data-category-list] [data-category-id]").find((li) => li.dataset.categoryId === categoryId) : null;
  const count = cat ? qs("[data-count]", cat) : null;
  if (count) {
    const n = Math.max(0, (Number(count.dataset.count) || 0) + delta);
    count.dataset.count = String(n);
    count.textContent = `(${n})`;
  }
}

function setAvailable(row, available) {
  row.dataset.available = available ? "1" : "0";
  const chip = qs("[data-soldout-chip]", row);
  if (chip) chip.hidden = available;
  const input = qs('[data-availability-form] input[type="checkbox"]', row);
  if (input) input.checked = available;
}

function initPriceEditor(details) {
  const row = details.closest("[data-item-id]");
  const form = qs("[data-price-form]", details);
  const input = form ? qs('input[name="price"]', form) : null;
  if (!row || !form || !input) return;
  const preview = qs("[data-price-preview]", form);
  const caution = qs("[data-price-caution]", form);
  const summary = qs("summary", details);
  const cancel = qs("[data-price-cancel]", form);
  const update = () => {
    const value = parseRupiahInput(input.value);
    if (value === null) {
      if (preview) preview.textContent = priceMessage(input.value);
      if (caution) caution.hidden = true;
      return;
    }
    if (preview) preview.textContent = fill(T.read_as, { amount: rupiah(value) });
    const old = Number(row.dataset.price);
    const c = priceCaution(old, value);
    if (!caution) return;
    if (c.kind === "high") caution.textContent = fill(T.caution_high, { k: c.factor, old: rupiah(old), new: rupiah(value) });
    else if (c.kind === "low") caution.textContent = fill(T.caution_low, { old: rupiah(old), new: rupiah(value) });
    else if (c.kind === "zero") caution.textContent = T.caution_zero;
    caution.hidden = !c.kind;
  };
  const close = () => {
    details.open = false;
    fieldError(input, "");
    if (summary) summary.focus();
  };
  input.addEventListener("input", update);
  details.addEventListener("toggle", () => {
    if (!details.open) return;
    update();
    input.focus();
    input.select();
  });
  details.addEventListener("keydown", (ev) => {
    if (ev.key === "Escape" && details.open) {
      ev.preventDefault();
      close();
    }
  });
  if (cancel) cancel.addEventListener("click", close);
  form.addEventListener("submit", async (ev) => {
    ev.preventDefault();
    const value = parseRupiahInput(input.value);
    if (value === null) {
      fieldError(input, priceMessage(input.value));
      input.focus();
      return;
    }
    const btn = qs('button[type="submit"]', form);
    setBusy(btn, true);
    const res = await request("PATCH", `/api/admin/menu-items/${row.dataset.itemId}`, {
      body: { price: value, expected_updated_at: Number(row.dataset.updatedAt) },
    });
    setBusy(btn, false);
    if (!res.ok) {
      fieldError(input, res.error.message);
      if (res.error.code === "EDIT_CONFLICT" && !qs("[data-reload]", form)) {
        form.append(h("a", { class: "btn btn-secondary", href: `${location.pathname}#item-${row.dataset.itemId}`, "data-reload": "" }, T.reload));
      }
      input.focus();
      return;
    }
    const item = res.data || {};
    row.dataset.price = String(item.price ?? value);
    row.dataset.updatedAt = String(item.updated_at ?? row.dataset.updatedAt);
    const text = qs("[data-price-text]", details);
    if (text) text.textContent = rupiah(item.price ?? value);
    if (summary) summary.setAttribute("aria-label", fill(T.price_button, { item: rowName(row), amount: rupiah(item.price ?? value) }));
    close();
    toast(T.price_saved);
  });
}

/**
 * Reads the item again and keeps the row's version (and price) in step with the server: an
 * availability change, a restore or a change on another device moves `updated_at`, which the
 * next price save sends as `expected_updated_at`.
 */
async function refreshVersion(row) {
  const res = await request("GET", `/api/admin/menu-items/${row.dataset.itemId}`, { background: true });
  if (!res.ok || !res.data) return null;
  if (res.data.updated_at !== undefined) row.dataset.updatedAt = String(res.data.updated_at);
  if (res.data.price !== undefined) row.dataset.price = String(res.data.price);
  return res.data;
}

/** The line under a row's switch: busy, slow, or an unsure answer with "Periksa Status". */
function availabilityNote(row) {
  let note = qs("[data-availability-note]", row);
  if (!note) {
    // a full-width line of the row, under its actions
    note = h("p", { class: "adm-avail-note text-caption", "data-availability-note": "", role: "status" });
    row.append(note);
  }
  return note;
}

function clearAvailabilityNote(row) {
  const note = qs("[data-availability-note]", row);
  if (note) note.remove();
}

function initAvailability(form) {
  const row = form.closest("[data-item-id]");
  const input = qs('input[type="checkbox"]', form);
  if (!row || !input) return;
  form.addEventListener("submit", (ev) => ev.preventDefault());
  const recheck = async () => {
    const item = await refreshVersion(row);
    if (!item) return;
    setAvailable(row, Boolean(item.available));
    updateSummary();
    clearAvailabilityNote(row);
    announce(T.availability_checked);
    input.focus();
  };
  input.addEventListener("change", async () => {
    const available = input.checked;
    input.disabled = true;
    clearAvailabilityNote(row);
    const busy = setTimeout(() => {
      availabilityNote(row).textContent = T.availability_busy;
    }, 300);
    const slow = setTimeout(() => {
      availabilityNote(row).textContent = T.availability_slow;
    }, 3000);
    const res = await request("POST", `/api/staff/menu-items/${row.dataset.itemId}/availability`, { body: { available } });
    clearTimeout(busy);
    clearTimeout(slow);
    input.disabled = false;
    if (res.ok) {
      clearAvailabilityNote(row);
      setAvailable(row, available);
      updateSummary();
      toast(T.availability_saved);
      refreshVersion(row);
    } else if (res.error.code === "TIMEOUT") {
      // the change may or may not have reached the server: say so on the row until checked
      input.checked = !available;
      const note = availabilityNote(row);
      note.replaceChildren(
        h("span", {}, T.availability_unsure),
        " ",
        h("button", { class: "btn btn-ghost", type: "button", "data-availability-recheck": "" }, T.availability_check),
      );
      const btn = qs("[data-availability-recheck]", note);
      if (btn) btn.addEventListener("click", recheck);
    } else {
      clearAvailabilityNote(row);
      input.checked = !available;
      toast(res.error.message);
    }
    input.focus();
  });
}

function initArchive(form) {
  const row = form.closest("[data-item-id]");
  if (!row) return;
  form.addEventListener("submit", async (ev) => {
    ev.preventDefault();
    const id = row.dataset.itemId;
    const btn = qs("button", form);
    setBusy(btn, true);
    const res = await request("POST", `/api/admin/menu-items/${id}/archive`);
    setBusy(btn, false);
    if (!res.ok) {
      toast(res.error.message);
      return;
    }
    row.dataset.archived = "1";
    updateSummary();
    shiftCounts(row.dataset.categoryId, -1);
    let restoring = false;
    const restore = async () => {
      if (restoring) return;
      restoring = true;
      const back = await request("POST", `/api/admin/menu-items/${id}/restore`);
      restoring = false;
      if (!back.ok) {
        toast(back.error.message);
        return;
      }
      const undoRow = qs("[data-undo-row]", row);
      if (undoRow) undoRow.remove();
      row.classList.remove("is-undo");
      delete row.dataset.archived;
      if (back.data && back.data.updated_at !== undefined) row.dataset.updatedAt = String(back.data.updated_at);
      else refreshVersion(row);
      updateSummary();
      shiftCounts(row.dataset.categoryId, 1);
      toast(T.restored);
      const link = qs(".item-row-name", row);
      if (link) link.focus();
    };
    // keyboard and screen reader users get the undo where they are, without a time limit; the
    // 10 s toast of 10.2 S5 offers the same restore
    const undo = h("button", { class: "btn btn-secondary", type: "button" }, T.undo);
    undo.addEventListener("click", restore);
    row.classList.add("is-undo");
    row.append(h("div", { class: "adm-undo-row", "data-undo-row": "" },
      h("p", { class: "adm-undo-text" }, fill(T.archived_row, { name: rowName(row) })),
      undo));
    undo.focus();
    toast(T.archived, {
      announce: false,
      action: {
        label: T.undo,
        countdownS: 10,
        onClick: restore,
      },
    });
    announce(fill(T.archived_row, { name: rowName(row) }));
  });
}

function refreshMoveButtons(list) {
  const items = qsa("[data-category-id]", list);
  items.forEach((li, i) => {
    const up = qs('[data-move="up"]', li);
    const down = qs('[data-move="down"]', li);
    if (up) up.disabled = i === 0;
    if (down) down.disabled = i === items.length - 1;
  });
}

function initMove(form) {
  form.addEventListener("submit", async (ev) => {
    ev.preventDefault();
    const li = form.closest("[data-category-id]");
    const list = li ? li.parentElement : null;
    if (!li || !list) return;
    const dirInput = qs('input[name="direction"]', form);
    const dir = dirInput ? dirInput.value : "up";
    const ids = qsa("[data-category-id]", list).map((el) => el.dataset.categoryId);
    const next = moveId(ids, li.dataset.categoryId, dir);
    if (next.join() === ids.join()) return;
    const res = await request("POST", "/api/admin/categories/sort", { body: { ids: next } });
    if (!res.ok) {
      toast(res.error.message);
      return;
    }
    const sibling = dir === "up" ? li.previousElementSibling : li.nextElementSibling;
    if (sibling && sibling.dataset.categoryId) {
      if (dir === "up") list.insertBefore(li, sibling);
      else list.insertBefore(sibling, li);
    }
    refreshMoveButtons(list);
    const again = qs(`[data-move="${dir}"]`, li);
    const target = again && !again.disabled ? again : qs("[data-move]:not(:disabled)", li);
    if (target) target.focus();
    announce(T.sort_saved);
  });
}

function initFilter() {
  const search = qs("#menu-search");
  const form = qs("[data-filter-form]");
  const params = new URLSearchParams(location.search);
  const category = params.get("kategori");
  let status = params.get("status") || "semua";
  const apply = () => {
    const q = search ? search.value.trim().toLowerCase() : "";
    let shown = 0;
    for (const row of qsa("[data-item-list] [data-item-id]")) {
      if (row.dataset.archived === "1") continue;
      const okCategory = !category || row.dataset.categoryId === category;
      const okStatus = status === "semua" || (status === "ada" ? row.dataset.available === "1" : row.dataset.available === "0");
      const okName = !q || (row.dataset.name || "").includes(q);
      row.hidden = !(okCategory && okStatus && okName);
      if (!row.hidden) shown += 1;
    }
    const empty = qs('[data-empty="search"]');
    if (empty) {
      empty.hidden = !(shown === 0 && q);
      const text = qs("[data-empty-text]", empty);
      if (text) text.textContent = fill(T.no_result, { query: search ? search.value.trim() : "" });
    }
    const habis = qs('[data-empty="habis"]');
    if (habis) habis.hidden = !(shown === 0 && !q && status === "habis");
  };
  if (search) search.addEventListener("input", apply);
  if (form) form.addEventListener("submit", (ev) => ev.preventDefault());
  for (const pill of qsa("[data-filter]")) {
    pill.addEventListener("click", (ev) => {
      ev.preventDefault();
      status = pill.dataset.filter;
      for (const p of qsa("[data-filter]")) {
        if (p === pill) p.setAttribute("aria-current", "true");
        else p.removeAttribute("aria-current");
      }
      apply();
      try {
        history.replaceState(null, "", pill.getAttribute("href"));
      } catch (_) {
        // a sandboxed frame without history: the filter still applies
      }
    });
  }
}

function initList() {
  for (const d of qsa("[data-price-editor]")) initPriceEditor(d);
  for (const f of qsa("[data-availability-form]")) initAvailability(f);
  for (const f of qsa("[data-archive-form]")) initArchive(f);
  for (const f of qsa("[data-move-form]")) initMove(f);
  initFilter();
  connect({
    url: "/api/staff/events",
    snapshotUrl: null,
    initial: {},
    events: {
      "menu.availability_changed": (d) => {
        if (!d || !d.item_id) return;
        const row = qs(`[data-item-list] [data-item-id="${d.item_id}"]`);
        if (row) {
          setAvailable(row, Boolean(d.available));
          updateSummary();
          refreshVersion(row);
        }
      },
    },
  });
}

// ================================================================ item form

function readFile(input) {
  return input && input.files && input.files.length ? input.files[0] : null;
}

/** Downscales a large photo on the device (longest side 1600 px, JPEG 0.85, 03 S5.7). */
async function preparePhoto(file) {
  if (!PHOTO_TYPES.includes(file.type)) return { error: T.photo_type };
  let bitmap = null;
  try {
    bitmap = await createImageBitmap(file);
  } catch (_) {
    return file.size > MAX_UPLOAD ? { error: T.photo_type } : { blob: file, name: file.name };
  }
  const size = fitWithin(bitmap.width, bitmap.height, 1600);
  if (!size.scaled && file.size <= MAX_UPLOAD) {
    bitmap.close();
    return { blob: file, name: file.name };
  }
  const canvas = document.createElement("canvas");
  canvas.width = size.width;
  canvas.height = size.height;
  const ctx = canvas.getContext("2d");
  if (!ctx) return { blob: file, name: file.name };
  ctx.drawImage(bitmap, 0, 0, size.width, size.height);
  bitmap.close();
  const blob = await new Promise((resolve) => canvas.toBlob(resolve, "image/jpeg", 0.85));
  return blob ? { blob, name: "foto.jpg" } : { blob: file, name: file.name };
}

/** XHR upload to /api/admin/menu-items/{id}/photo with a determinate progress bar. */
function uploadPhoto(id, blob, name, progress) {
  return new Promise((resolve) => {
    const xhr = new XMLHttpRequest();
    const body = new FormData();
    body.append("photo", blob, name);
    xhr.open("POST", `/api/admin/menu-items/${id}/photo`);
    const token = csrfToken();
    if (token) xhr.setRequestHeader("X-CSRF-Token", token);
    xhr.setRequestHeader("Accept", "application/json");
    let shown = false;
    const timer = setTimeout(() => {
      shown = true;
      if (progress) progress.box.hidden = false;
    }, 1000);
    xhr.upload.addEventListener("progress", (ev) => {
      if (!progress || !ev.lengthComputable) return;
      const p = Math.round((ev.loaded / ev.total) * 100);
      progress.bar.value = p;
      progress.text.textContent = fill(T.uploading, { p });
    });
    xhr.addEventListener("load", () => {
      clearTimeout(timer);
      if (progress && shown) progress.box.hidden = true;
      let data = null;
      try {
        data = JSON.parse(xhr.responseText || "null");
      } catch (_) {
        data = null;
      }
      if (xhr.status >= 200 && xhr.status < 300) resolve({ ok: true, data });
      else resolve({ ok: false, message: data && data.error && data.error.message ? data.error.message : T.photo_network });
    });
    xhr.addEventListener("error", () => {
      clearTimeout(timer);
      if (progress) progress.box.hidden = true;
      resolve({ ok: false, message: T.photo_network });
    });
    xhr.send(body);
  });
}

function progressOf(root) {
  const box = qs("[data-photo-progress]", root);
  if (!box) return null;
  return { box, bar: qs("progress", box), text: qs("[data-progress-text]", box) };
}

function initPreview(form) {
  const name = qs("#item-name", form);
  const price = qs("#item-price", form);
  const desc = qs("#item-description", form);
  const readAs = qs("[data-price-preview]", form);
  const update = () => {
    const out = (sel, text) => {
      const el = qs(sel);
      if (el) el.textContent = text;
    };
    if (name) out("[data-preview-name]", name.value.trim());
    if (desc) out("[data-preview-description]", desc.value.trim());
    if (price) {
      const v = parseRupiahInput(price.value);
      out("[data-preview-price]", v === null ? "" : rupiah(v));
      if (readAs) {
        readAs.hidden = false;
        readAs.textContent = v === null ? priceMessage(price.value) : fill(T.read_as, { amount: rupiah(v) });
      }
    }
  };
  for (const el of [name, price, desc]) if (el) el.addEventListener("input", update);
}

function showPhotoPreview(file) {
  const box = qs("[data-photo-preview]");
  if (!box || !file) return;
  const before = Array.from(box.childNodes);
  const url = URL.createObjectURL(file);
  const img = h("img", { alt: "", width: "96", height: "96" });
  // a file the browser cannot show keeps the current photo or initials (no broken image)
  img.addEventListener("error", () => {
    URL.revokeObjectURL(url);
    box.replaceChildren(...before);
  }, { once: true });
  img.src = url;
  box.replaceChildren(img);
}

/** 03 S5.7: the device checks a chosen photo's format and size at once (no blank preview). */
function checkChosenPhoto(input) {
  const file = readFile(input);
  if (!file) {
    fieldError(input, "");
    return null;
  }
  if (!PHOTO_TYPES.includes(file.type)) {
    fieldError(input, T.photo_type);
    return null;
  }
  if (file.size > MAX_UPLOAD && typeof createImageBitmap !== "function") {
    fieldError(input, T.photo_big);
    return null;
  }
  fieldError(input, "");
  return file;
}

function initPhotoForm(form, itemId) {
  const input = qs('input[type="file"]', form);
  if (input) input.addEventListener("change", () => showPhotoPreview(checkChosenPhoto(input)));
  form.addEventListener("submit", async (ev) => {
    ev.preventDefault();
    const file = readFile(input);
    if (!file) {
      fieldError(input, T.photo_pick);
      return;
    }
    const prepared = await preparePhoto(file);
    if (prepared.error) {
      fieldError(input, prepared.error);
      return;
    }
    const btn = qs('button[type="submit"]', form);
    setBusy(btn, true);
    const res = await uploadPhoto(itemId, prepared.blob, prepared.name, progressOf(form));
    setBusy(btn, false);
    if (!res.ok) {
      fieldError(input, res.message);
      return;
    }
    if (guard) guard.release();
    location.assign(`/staff/menu/${itemId}?ok=photo-saved#foto`);
  });
}

function itemBody(form) {
  const v = (name) => {
    const el = form.elements.namedItem(name);
    return el && "value" in el ? String(el.value) : "";
  };
  const price = parseRupiahInput(v("price"));
  const prep = v("prep_minutes").trim();
  return {
    price,
    body: {
      category_id: v("category_id"),
      name: v("name"),
      description: v("description").trim() || null,
      price,
      prep_minutes: prep === "" ? null : Number(prep),
      sort_order: null,
      option_group_ids: qsa('input[name="group"]:checked', form).map((el) => el.value),
    },
  };
}

function initNewItem(form) {
  const later = qs("[data-photo-later]");
  if (later) later.hidden = false;
  const input = later ? qs('input[type="file"]', later) : null;
  if (input) input.addEventListener("change", () => showPhotoPreview(checkChosenPhoto(input)));
  form.addEventListener("submit", async (ev) => {
    const file = readFile(input);
    if (!file) return;
    ev.preventDefault();
    const prepared = await preparePhoto(file);
    if (prepared.error) {
      fieldError(input, prepared.error);
      return;
    }
    const { price, body } = itemBody(form);
    if (guard) guard.release();
    if (price === null || !body.category_id) {
      form.submit();
      return;
    }
    const btn = qs('button[type="submit"]', form);
    setBusy(btn, true);
    const res = await request("POST", "/api/admin/menu-items", { body });
    if (!res.ok || !res.data) {
      setBusy(btn, false);
      form.submit();
      return;
    }
    const id = res.data.id;
    const up = await uploadPhoto(id, prepared.blob, prepared.name, progressOf(later));
    location.assign(`/staff/menu/${id}?ok=menu-created${up.ok ? "" : "&foto=gagal"}`);
  });
}

function initArchiveOpen() {
  const form = qs("[data-archive-open]");
  if (form) form.addEventListener("submit", (ev) => ev.preventDefault());
}

/** Inline checks when a field is left (03 S5.4); the server repeats every check on save. */
function initBlurChecks(form) {
  // a field is checked once it was edited or the server marked it, never just for passing by
  const onLeave = (field, check) => {
    if (!field) return;
    let edited = field.getAttribute("aria-invalid") === "true";
    field.addEventListener("input", () => {
      edited = true;
    });
    field.addEventListener("change", () => {
      edited = true;
    });
    field.addEventListener("blur", () => {
      if (edited) fieldError(field, check(field.value));
    });
  };
  onLeave(qs("#item-name", form), (raw) => {
    const v = raw.trim();
    if (v === "") return T.name_empty;
    return [...v].length > Number(T.name_max || 60) ? T.name_long : "";
  });
  onLeave(qs("#item-category", form), (v) => (v ? "" : T.category_empty));
  onLeave(qs("#item-price", form), (v) => (parseRupiahInput(v) === null ? priceMessage(v) : ""));
}

let guard = null;

function initItem() {
  const form = qs("[data-item-form]");
  if (form) {
    initPreview(form);
    initBlurChecks(form);
    guard = guardUnsaved([form]);
  }
  const photo = qs("[data-photo-form]");
  if (photo && page.dataset.itemId) initPhotoForm(photo, page.dataset.itemId);
  if (kind === "menu-new" && form) initNewItem(form);
  initArchiveOpen();
}

// ================================================================ option groups

function rowNames(rows) {
  return qsa("[data-option-row]", rows).map((r) => {
    const n = qs('input[name^="opt_name_"]', r);
    return n ? n.value : "";
  });
}

function initGroupForm(form) {
  const rows = qs("[data-option-rows]", form);
  const add = qs("[data-add-option]", form);
  const min = qs("#group-min", form);
  const max = qs("#group-max", form);
  const preview = qs("[data-rule-preview]", form);
  const warning = qs("[data-group-warning]", form);
  const templates = {
    optional_one: T.rule_optional_one,
    optional_up_to: T.rule_optional_up_to,
    required_n: T.rule_required_n,
    required_range: T.rule_required_range,
  };
  const messages = (list) => list.map((p) => {
    if (p.key === "max_over_count") return fill(T.max_over_count, { n: p.n });
    if (p.key === "duplicate") return fill(T.duplicate, { name: p.name });
    return T[p.key];
  });
  // advisory warnings wait for the first edit (the server checks every rule on save)
  let touched = false;
  form.addEventListener("input", () => {
    touched = true;
  }, { capture: true });
  const update = () => {
    if (preview && min && max) preview.textContent = ruleText(Number(min.value), Number(max.value), templates);
    if (!warning || !rows) return;
    if (!touched) {
      warning.hidden = true;
      return;
    }
    const found = messages(groupProblems(min ? min.value : 0, max ? max.value : 1, rowNames(rows)));
    warning.textContent = found.join(" ");
    warning.hidden = found.length === 0;
  };
  const wireRow = (row) => {
    const remove = qs("[data-remove-option]", row);
    if (remove) {
      remove.hidden = false;
      remove.addEventListener("click", () => {
        const name = qs('input[name^="opt_name_"]', row);
        const price = qs('input[name^="opt_price_"]', row);
        if (name) name.value = "";
        if (price) price.value = "";
        row.hidden = true;
        update();
        if (add) add.focus();
      });
    }
    for (const input of qsa("input", row)) input.addEventListener("input", update);
  };
  if (rows) for (const row of qsa("[data-option-row]", rows)) wireRow(row);
  if (add && rows) {
    add.hidden = false;
    add.addEventListener("click", () => {
      const used = qsa("[data-option-row]", rows).map((r) => Number(r.dataset.index)).filter(Number.isFinite);
      const next = used.length ? Math.max(...used) + 1 : 0;
      const node = cloneTemplate("tpl-option-row");
      const row = node instanceof Element && node.matches("[data-option-row]") ? node : qs("[data-option-row]", node);
      if (!row) return;
      row.dataset.index = String(next);
      for (const el of qsa("[id], [for], [name], [aria-describedby], [aria-label]", row)) {
        for (const attr of ["id", "for", "name", "aria-describedby"]) {
          const val = el.getAttribute(attr);
          if (val) el.setAttribute(attr, val.split("__i__").join(String(next)));
        }
      }
      const labels = qsa("label.field-label", row);
      if (labels[0]) labels[0].textContent = fill(T.option_name, { n: next + 1 });
      if (labels[1]) labels[1].textContent = fill(T.option_price, { n: next + 1 });
      const remove = qs("[data-remove-option]", row);
      if (remove) remove.setAttribute("aria-label", `${T.remove} ${fill(T.option_name, { n: next + 1 })}`);
      rows.append(row);
      wireRow(row);
      const first = qs('input[name^="opt_name_"]', row);
      if (first) first.focus();
    });
  }
  for (const el of [min, max]) if (el) el.addEventListener("input", update);
  update();
}

// ================================================================ start

if (kind === "menu-list") initList();
if (kind === "menu-item" || kind === "menu-new") initItem();
if (kind === "menu-options") {
  const form = qs("[data-group-form]");
  if (form) {
    initGroupForm(form);
    guardUnsaved([form]);
  }
}
