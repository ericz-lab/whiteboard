# Whiteboard - agent guide

Read this before touching code. Users read [README.md](README.md). This repository is an ai-space app written in Rust; the contract is ai-space `docs/app-spec.md` (spec 1). `space.yaml` is what the git deployment reads; `space.release.yaml` (spec 2) is the installation package's declaration, kept equal to it by `scripts/release.test.ts` (ai-space `docs/app-packages.md`). How a Rust app meets that contract is written up in ai-space `docs/rust-apps.md`.

## Rules

1. **All editing logic lives in `board-core`.** The browser editor, the server and the tests share it; a rule that only the UI knows (how an arrow binds, what a resize does) is a rule the server cannot validate and the tests cannot pin. The UI decides what the pointer means; core decides what the edit does.
2. **Recorded behaviour is the contract.** `crates/core/tests/golden/` holds a stored document and its SVG exports. A diff there is a behaviour change: look at it (render the SVG), then re-record with `UPDATE_GOLDEN=1 cargo test -p board-core` and commit the new files with the change that caused them. Never re-record to make a red test green without looking.
3. **The document format is versioned.** `Document.format` is 1. A field a reader cannot ignore needs format 2 and a migration; the server refuses documents newer than it knows.
4. **No panics in the product.** The workspace denies `unwrap`, `expect` and `panic!` outside tests and forbids `unsafe`; handle the error or explain the default.
5. **Loopback only.** The server binds `127.0.0.1:${PORT}`; exposure is the space's job.
6. **Page rules** (ai-space `docs/app-spec.md#app-pages`): full-bleed; every visible string through `Lang::t(en, zh)` with the 中 / EN switch; the theme button cycles system → light → dark, saved as `whiteboard.theme` and applied in `web/index.html` before the first paint; the panel's accent from `?accent=`. Check 1440 px and 390 px wide, both languages, both themes.
7. **Space scripts:** `web/index.html` loads `/_space/usage.js` and `/_space/feedback.js` at runtime. Feedback becomes an ai-todo task fixed by this file, so keep the gate and the deploy channel below current.

## Layout

```
space.yaml                   * the manifest: identity, service, widget, storage, deploy commands
space.release.yaml           * package declaration (spec 2): the same components, launch bin/whiteboard-server (native) on demand, build
package.json                   release tooling only: `bun run pack`, `bun test scripts`
scripts/pack.ts                `bun run pack`: this machine's per-platform .spaceapp packages (build in a scratch copy, `space app pack --target`)
scripts/release.test.ts        the two manifests agree; the source package's file list is complete
.github/workflows/release.yml  a v<version> tag builds, signs and attaches the linux/x64, linux/arm64 and darwin/arm64 packages
crates/core/                 * board-core: geometry, document model, edits, undo, SVG export (no UI, no I/O)
  tests/behavior.rs            behaviour tests; golden/ holds the recorded document and exports
crates/server/               * whiteboard-server: axum + rusqlite; /healthz, /api/boards, /api/widget, SVG export, serves dist/
crates/web/                  * board-web: the editor (eframe/egui), compiled to wasm
  src/editor.rs                camera, tools, pointer and keyboard, painting
  src/app.rs                   top bar, tool bar, style panel, board menu, autosave, i18n, theme
  src/api.rs                   the server API as messages; src/platform.rs: browser glue with native stand-ins
web/index.html               * the page shell: head script (theme, lang, accent), canvas, wasm loader
web/fonts/                     Shantell Sans Informal, Latin subset (built into the wasm) and LXGW WenKai cut to
                               GB2312 (loaded at start, the CJK fallback); both OFL, licences beside them
scripts/build.sh               release build of server + wasm, swapped into bin/ and dist/ only when both built
scripts/gate.sh                the gate: fmt, clippy -D warnings (host and wasm), tests, golden files clean
deploy/post-receive            the bare-repository hook on the host
```

## Commands

```bash
scripts/gate.sh                          # before every push
scripts/build.sh                         # needs the wasm32 target and wasm-bindgen-cli of Cargo.lock's version
PORT=9161 DATABASE_URL=sqlite://$PWD/data/dev.db bin/whiteboard-server
UPDATE_GOLDEN=1 cargo test -p board-core # re-record after looking at the diff
```

One-time toolchain on a machine that builds: `rustup target add wasm32-unknown-unknown` and `cargo install wasm-bindgen-cli --version <wasm-bindgen in Cargo.lock> --locked`. `build.sh` says so when they are missing.

## API

| Route | |
| --- | --- |
| `GET /api/boards` | `{ boards: [{ id, name, revision, shapes, updated_at }] }`, newest first |
| `POST /api/boards` `{ name }` | `201 { board }` |
| `GET /api/boards/:id` | `{ board: { id, name, revision, updated_at, doc } }` |
| `PUT /api/boards/:id` `{ revision, name?, doc? }` | `{ revision, updated_at }`; `409 { error: "conflict", revision }` when `revision` is not the stored one; `400` for a document board-core rejects |
| `DELETE /api/boards/:id` | `204` |
| `GET /api/boards/:id/export.svg?theme=light\|dark&download=1` | the board as SVG, rendered by board-core |
| `GET /api/widget` | the panel widget: recent boards |
| `POST /api/assets` (raw image bytes) | `201 { id, url, width, height }`, `200` when already stored; `415` unless PNG/JPEG/GIF/WebP whose magic bytes match `Content-Type`; `413` over 10 MB |
| `GET /api/assets/:id` | the image bytes with their mime, cached as immutable; `404` for an unknown or malformed id |

Images are content-addressed: the id is the lowercase hex SHA-256 of the bytes, stored in the `assets` table, so the same image uploaded twice is kept once and its URL never changes (`Cache-Control: public, max-age=31536000, immutable`, `X-Content-Type-Options: nosniff`). `url` is relative (`api/assets/<id>`) so it resolves under whatever path the page is served from; width and height come from the file header (`crates/server/src/image.rs`), not a decoder.

Times are UTC RFC 3339 with `Z` (ai-space `docs/time.md`); the page shows them in the viewer's zone.

## Deployment

- Channel: push `main` to the app's bare repository on the host that runs it (remote `deploy` in a maintainer's checkout). Its `post-receive` hook (`deploy/post-receive`) runs `space app deploy whiteboard`: checkout, `scripts/gate.sh deploy` (tests, release profile), `scripts/build.sh`, then restart. A failure keeps the running service.
- Which host that is, its workspace and its unit are machine-specific and stay out of git: read `AGENTS.local.md` in the checkout when it exists.
- Public URL: the space router gives `https://whiteboard.<SPACE_DOMAIN>/`; the manifest's `url` is a path, so it is right on every machine.
- Package (not yet the deployment): `bun run pack -- --out DIR [--sign-key FILE]` copies the source entries of `space.release.yaml` to a scratch directory, runs `scripts/build.sh` there and packs `whiteboard-<version>-<os>-<arch>.spaceapp` (bin/, dist/, icon.svg) and the `-source` variant with `space app pack --target` for the machine it runs on (`SPACE_CLI` names ai-space's `src/index.ts` or the `space` binary). The binary is native, so each platform's package is built on that platform; ai-space's `space app release` packs `any/any` only and cannot make it. The installed server gets `PORT` and `DATABASE_URL` from the Space and runs in the package directory, where it finds `dist/`; `WHITEBOARD_DIST` can still be set in `<workspace>/data/whiteboard/.env`. Release: raise the version in `Cargo.toml`, `package.json` and `space.release.yaml`, tag `v<version>`; the workflow needs the `SPACE_SIGN_KEY` secret. Never let the git hook and a package install own the same `apps/whiteboard` directory (ai-space `docs/package-migration.md`).
- Build artifacts on the host (`target/`, release profile and wasm only) take about 1.5 GB; do not add a debug-profile build there.

## Known pitfalls

- eframe 0.37's `App` has `ui(&mut self, ui, frame)`, not `update(ctx, frame)`; panels are `egui::Panel::top/left/bottom(..).show(ui, ..)`.
- egui has no system fonts in the browser. Without the WenKai subset every CJK glyph is a box; the app holds the page (spinner, at most 8 s) until the font arrives when the language is Chinese. Characters outside GB2312 still show as boxes.
- `Emulation.setDeviceMetricsOverride` with a lower device scale than the window halves egui's UI in screenshots; it is the emulation, not the app.
- ehttp sends fetches with `credentials: omit` by default, unlike the browser's `fetch`. Behind Cloudflare Access (in front of the space router) every API call then lands on the login page and fails; `api.rs` sets `SameOrigin` on every request. A local run has no access proxy and does not show this.
- The wasm-bindgen CLI must match the crate version exactly, or the generated JS does not load the module.
