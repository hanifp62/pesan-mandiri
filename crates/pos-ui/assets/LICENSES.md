# Third-party assets in pos-ui

Every file below ships unmodified from its upstream package, except where noted. Nothing here
comes from a restaurant brand, and no file uses the name, logo, colors, sounds or photos of any
real company.

| Asset | Files | Source | License | License text |
|---|---|---|---|---|
| Inter (variable, latin subset, `wght` axis) | `fonts/inter-latin-wght-5.3.0.woff2` (48,256 bytes) | `@fontsource-variable/inter` 5.3.0 | SIL Open Font License 1.1 | `fonts/OFL-inter.txt` |
| DM Sans (variable, latin subset, `wght` axis) | `fonts/dm-sans-latin-wght-5.3.0.woff2` (36,932 bytes) | `@fontsource-variable/dm-sans` 5.3.0 | SIL Open Font License 1.1 | `fonts/OFL-dm-sans.txt` |
| Phosphor Icons (regular, fill and bold path data) | `src/icons_data.rs` (path strings only) | `@phosphor-icons/core` 2.1.1, `assets/{regular,fill,bold}/*.svg` | MIT | `icons/LICENSE-phosphor.txt` |
| PWA icons and logo mark | `pwa/icon-192.png`, `pwa/icon-512.png`, `pwa/icon-maskable-512.png`, `pwa/apple-touch-icon.png`, `icons/logo-mark.svg` | Made for this project: the Phosphor `bowl-food` regular path in white on `#26345E`, rendered from SVG with headless Chrome (BUILD_SPEC 9.5) | MIT (Phosphor path) | `icons/LICENSE-phosphor.txt` |

The fonts are self-hosted (no third-party font host) and loaded through `css/fonts.css`.
