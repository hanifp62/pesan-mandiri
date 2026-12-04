#!/usr/bin/env node
// Single-source builder for web-demo/dist/.
// Copies canonical CSS, fonts, icons, and audio/format JS directly from crates/ so the live
// Firebase Hosting simulation always stays visually and functionally aligned with Pesan Mandiri.

import { execFileSync } from "node:child_process";
import crypto from "node:crypto";
import fs from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";

const __dirname = path.dirname(fileURLToPath(import.meta.url));
const ROOT = path.resolve(__dirname, "..");
const SRC = path.join(__dirname, "src");
const DIST = path.join(__dirname, "dist");

function readWorkspaceVersion() {
  const cargoToml = fs.readFileSync(path.join(ROOT, "Cargo.toml"), "utf8");
  const match = cargoToml.match(/\[workspace\.package\][\s\S]*?^version\s*=\s*"([^"]+)"/m);
  if (!match) throw new Error("Failed to read [workspace.package].version from Cargo.toml");
  return match[1];
}

function copyFileEnsure(from, to) {
  fs.mkdirSync(path.dirname(to), { recursive: true });
  fs.copyFileSync(from, to);
}

function assertCleanSource(dir) {
  const forbiddenDash = /[\u2013\u2014]/;
  const inlineStyle = /\sstyle="/i;
  for (const name of fs.readdirSync(dir)) {
    const full = path.join(dir, name);
    if (!fs.statSync(full).isFile()) continue;
    const text = fs.readFileSync(full, "utf8");
    if (forbiddenDash.test(text)) {
      throw new Error(`Em/en dash found in ${path.relative(ROOT, full)}`);
    }
    if (name.endsWith(".js") && inlineStyle.test(text)) {
      throw new Error(`Inline style attribute found in ${path.relative(ROOT, full)} (violates strict CSP)`);
    }
    if (name.endsWith(".js")) {
      execFileSync(process.execPath, ["--check", full], { stdio: "pipe" });
    }
  }
}

function build() {
  assertCleanSource(SRC);
  const version = readWorkspaceVersion();

  fs.rmSync(DIST, { recursive: true, force: true });
  fs.mkdirSync(DIST, { recursive: true });

  // 1. Copy canonical CSS, fonts, icons, PWA images, and shared JS directly from crates/.
  const crateCopies = [
    ["crates/pos-ui/assets/css/fonts.css", "assets/ui/css/fonts.css"],
    ["crates/pos-ui/assets/css/tokens.css", "assets/ui/css/tokens.css"],
    ["crates/pos-ui/assets/css/base.css", "assets/ui/css/base.css"],
    ["crates/pos-ui/assets/css/components.css", "assets/ui/css/components.css"],
    ["crates/pos-ui/assets/css/ops.css", "assets/ui/css/ops.css"],
    ["crates/pos-ui/assets/fonts/inter-latin-wght-5.3.0.woff2", "assets/ui/fonts/inter-latin-wght-5.3.0.woff2"],
    ["crates/pos-ui/assets/fonts/dm-sans-latin-wght-5.3.0.woff2", "assets/ui/fonts/dm-sans-latin-wght-5.3.0.woff2"],
    ["crates/pos-ui/assets/icons/logo-mark.svg", "assets/ui/icons/logo-mark.svg"],
    ["crates/pos-ui/assets/pwa/apple-touch-icon.png", "assets/ui/pwa/apple-touch-icon.png"],
    ["crates/pos-ui/assets/pwa/icon-192.png", "assets/ui/pwa/icon-192.png"],
    ["crates/pos-ui/assets/pwa/icon-512.png", "assets/ui/pwa/icon-512.png"],
    ["crates/pos-ui/assets/pwa/icon-maskable-512.png", "assets/ui/pwa/icon-maskable-512.png"],
    ["crates/pos-ui/assets/js/audio.js", "assets/ui/js/audio.js"],
    ["crates/pos-ui/assets/js/announcer.js", "assets/ui/js/announcer.js"],
    ["crates/pos-ui/assets/js/format.js", "assets/ui/js/format.js"],
    ["crates/pos-web-customer/assets/customer.css", "assets/customer/customer.css"],
    ["crates/pos-web-staff/assets/staff.css", "assets/staff/staff.css"],
    ["crates/pos-web-admin/assets/admin.css", "assets/admin/admin.css"],
    ["crates/pos-web-display/assets/tv.css", "assets/tv/tv.css"],
  ];

  const hash = crypto.createHash("sha256");
  for (const [srcRel, dstRel] of crateCopies) {
    const srcAbs = path.join(ROOT, srcRel);
    const dstAbs = path.join(DIST, dstRel);
    copyFileEnsure(srcAbs, dstAbs);
    hash.update(fs.readFileSync(srcAbs));
  }

  // 2. Copy canonical demo menu photos from assets/demo/photos/ (shared single source with crates/pos-server).
  const photoDir = path.join(ROOT, "assets/demo/photos");
  const expectedPhotos = [
    "mie-goreng-pedas.jpg",
    "mie-kuah-ayam.jpg",
    "nasi-goreng-telur.jpg",
    "nasi-ayam-geprek.jpg",
    "pangsit-goreng.jpg",
    "tahu-crispy.jpg",
    "kentang-goreng.jpg",
    "lumpia-sayur.jpg",
    "es-teh-manis.jpg",
    "jeruk-peras.jpg",
    "kopi-susu.jpg",
    "air-mineral.jpg",
  ];
  for (const photo of expectedPhotos) {
    const srcAbs = path.join(photoDir, photo);
    if (!fs.existsSync(srcAbs)) {
      throw new Error(`Missing demo menu photo: ${path.relative(ROOT, srcAbs)}`);
    }
    const dstAbs = path.join(DIST, "assets/demo/photos", photo);
    copyFileEnsure(srcAbs, dstAbs);
    hash.update(fs.readFileSync(srcAbs));
  }

  // 3. Copy demo app sources.
  const srcFiles = fs.readdirSync(SRC).sort();
  for (const file of srcFiles) {
    const srcAbs = path.join(SRC, file);
    if (!fs.statSync(srcAbs).isFile()) continue;
    const dstAbs = path.join(DIST, "assets/demo", file);
    copyFileEnsure(srcAbs, dstAbs);
    hash.update(fs.readFileSync(srcAbs));
  }

  const buildHash = hash.digest("hex").slice(0, 12);

  // 4. Emit index.html (strict CSP: zero inline scripts, zero inline styles, self-hosted fonts).
  const indexHtml = `<!DOCTYPE html>
<html lang="id" data-theme="light" data-app-version="${version}">
<head>
  <meta charset="utf-8">
  <meta name="viewport" content="width=device-width, initial-scale=1, viewport-fit=cover">
  <meta name="description" content="Simulasi interaktif Pesan Mandiri v${version}: sistem kasir (POS), pemesanan QR meja, antrean dapur, dan monitor TV bersuara untuk UMKM.">
  <meta name="theme-color" content="#26345E">
  <title>Pesan Mandiri v${version} · Simulasi Interaktif</title>
  <link rel="preload" href="/assets/ui/fonts/inter-latin-wght-5.3.0.woff2" as="font" type="font/woff2" crossorigin>
  <link rel="stylesheet" href="/assets/ui/css/fonts.css?v=${buildHash}">
  <link rel="stylesheet" href="/assets/ui/css/tokens.css?v=${buildHash}">
  <link rel="stylesheet" href="/assets/ui/css/base.css?v=${buildHash}">
  <link rel="stylesheet" href="/assets/ui/css/components.css?v=${buildHash}">
  <link rel="stylesheet" href="/assets/ui/css/ops.css?v=${buildHash}">
  <link rel="stylesheet" href="/assets/customer/customer.css?v=${buildHash}">
  <link rel="stylesheet" href="/assets/staff/staff.css?v=${buildHash}">
  <link rel="stylesheet" href="/assets/admin/admin.css?v=${buildHash}">
  <link rel="stylesheet" href="/assets/tv/tv.css?v=${buildHash}">
  <link rel="stylesheet" href="/assets/demo/demo.css?v=${buildHash}">
  <link rel="icon" href="/assets/ui/icons/logo-mark.svg" type="image/svg+xml">
  <link rel="icon" href="/assets/ui/pwa/icon-192.png" type="image/png" sizes="192x192">
  <link rel="apple-touch-icon" href="/assets/ui/pwa/apple-touch-icon.png">
  <link rel="manifest" href="/manifest.webmanifest">
  <script type="module" src="/assets/demo/app.js?v=${buildHash}"></script>
</head>
<body class="surface-customer cs-body">
  <a class="skip-link" href="#main">Lewati ke konten utama</a>
  <div id="app-root"></div>
  <div id="dialog-host"></div>
  <div id="sr-status" class="sr-only" role="status" aria-live="polite" aria-atomic="true"></div>
  <div id="sr-alert" class="sr-only" role="alert" aria-live="assertive" aria-atomic="true"></div>
  <div id="toast-region" class="toast-region" aria-live="polite"></div>
</body>
</html>
`;
  fs.writeFileSync(path.join(DIST, "index.html"), indexHtml, "utf8");

  const manifest = {
    name: `Pesan Mandiri v${version} (Simulasi)`,
    short_name: "Pesan Mandiri",
    lang: "id",
    start_url: "/",
    display: "standalone",
    background_color: "#F5F7FA",
    theme_color: "#26345E",
    icons: [
      { src: "/assets/ui/pwa/icon-192.png", sizes: "192x192", type: "image/png" },
      { src: "/assets/ui/pwa/icon-512.png", sizes: "512x512", type: "image/png" },
      { src: "/assets/ui/pwa/icon-maskable-512.png", sizes: "512x512", type: "image/png", purpose: "maskable" },
    ],
  };
  fs.writeFileSync(path.join(DIST, "manifest.webmanifest"), JSON.stringify(manifest, null, 2) + "\n", "utf8");
  fs.writeFileSync(path.join(DIST, "robots.txt"), "User-agent: *\nDisallow: /pesanan/\nDisallow: /r/\nDisallow: /staff/\n", "utf8");
  fs.writeFileSync(
    path.join(DIST, "version.json"),
    JSON.stringify({ app: "pesan-mandiri-web-demo", version, buildHash }, null, 2) + "\n",
    "utf8"
  );

  console.log(`Built web-demo v${version} (${buildHash}) into ${path.relative(ROOT, DIST)}`);
}

build();
