# Developer Documentation

This document is for developers and maintainers. User-facing notes live in [README_en.md](README_en.md).

---

## Contents

1. [Overview](#1-overview)
2. [Development / Build / Release](#2-development--build--release)
3. [Directory structure](#3-directory-structure)
4. [Architecture & modules](#4-architecture--modules)
5. [Cross-platform differences](#5-cross-platform-differences)
6. [Internationalization (i18n)](#6-internationalization-i18n)
7. [Appendix: formats & licenses](#7-appendix-formats--licenses)
8. [Appendix: detector export](#8-appendix-detector-export)
9. [Appendix: differences from Saber-Translator](#9-appendix-differences-from-saber-translator)

---

## 1. Overview

SuperManGa is a **Vue 3 + Tauri 2** desktop app: open one folder, archive, or ebook at a time; read as a continuous vertical webtoon scroll, or as single- / double-page flips. Optional neural upscaling and translation (text detection → OCR → online translation).

| Layer | Stack |
|---|---|
| Frontend | Vue 3, Vite, TypeScript, vue-i18n |
| Desktop shell | Tauri 2, Rust |
| Native deps | pdfium (fetched per platform), ONNX Runtime (downloaded on demand), UnRAR (RAR/CBR) |

Page images are served through a custom protocol (Windows / Android: `http://comic.localhost`; elsewhere: `comic://localhost`). Upscale results use the `neural` protocol the same way; book-directory covers and type icons use the `cover` protocol (Windows / Android: `http://cover.localhost`).

File associations, context menu, WebView2 checks, and Windows Media OCR are Windows-specific. Primary-instance locking exists on all desktop platforms.

---

## 2. Development / Build / Release

### 2.1 Prerequisites

| Dependency | Notes |
|---|---|
| **Node.js** | Version in [`.node-version`](../.node-version) (currently `22.22.2`) |
| **Rust** | Stable toolchain compatible with Tauri 2 |
| **Windows** | Visual Studio **C++ build tools**; **WebView2** Evergreen (usually present on Win10/11; startup checks and shows a native prompt + Microsoft download link if missing). Building the NSIS setup also needs NSIS (the Tauri CLI downloads it on first bundle) |
| **Linux** | `webkit2gtk-4.1` and build deps (see CI: `libwebkit2gtk-4.1-dev`, `libayatana-appindicator3-dev`, `librsvg2-dev`, `patchelf`, etc.) |
| **macOS** | Xcode CLT; system WKWebView |

### 2.2 Local development

```bash
npm install
npm run fetch:pdfium   # Fetch host-platform pdfium (Win: pdfium.dll / macOS: libpdfium.dylib / Linux: libpdfium.so)
npm run dev
```

- `npm run dev` runs `predev` first (`fetch-pdfium.mjs --optional`); a failed fetch does not block.
- Encrypted PDFs / PDF rasterization need pdfium; release `beforeBuildCommand` and CI fetch per target and bundle it. Packages ship only the platform library (`pdfium.dll` / `libpdfium.dylib` / `libpdfium.so`), without `README.md` or `.pdfium-stamp`. Windows installer and portable builds place `pdfium.dll` next to the exe; macOS places `libpdfium.dylib` in `SuperManGa.app/Contents/Resources/`; the Linux deb places `libpdfium.so` in `/usr/lib/SuperManGa/`.
- Dev server defaults to `http://localhost:1420` (`devUrl` in `tauri.conf.json`).

**Optional UI demo (session-only; no settings persistence):**

```
http://localhost:1420/?demo=1
```

Uses a synthetic 24-page book to exercise the UI. Settings/history persist only via the desktop `reader.json` / `history.json` stores — there is no browser-side storage path.

### 2.3 Local build and Windows artifacts

```bash
npm run build         # all platforms: tauri build --no-bundle (no installers)
npm run build:win     # Windows: NSIS setup + portable zip
npm run build:mac     # macOS: dmg (cross-compile with -- --target …)
npm run build:linux   # Linux: deb
```

| Script | Role |
|---|---|
| `build` | Frontend + Rust with `--no-bundle`; **safe on any host** |
| `build:win` | Windows only: `tauri build --bundles nsis`, then pack the portable zip and rename the setup to `SuperManGa-*-windows-x64-setup.exe` |
| `build:mac` | macOS only: `tauri build --bundles dmg` |
| `build:linux` | Linux only: `tauri build --bundles deb` |

Windows artifacts:

```
src-tauri/target/release/bundle/nsis/SuperManGa-*-windows-x64-setup.exe
src-tauri/target/release/bundle/portable/SuperManGa-*-windows-x64.zip
└── SuperManGa-*-windows-x64
    ├── SuperManGa.exe
    └── pdfium.dll
```

**Windows portable:** On first run the app creates `SuperManGaData/` next to the exe (falls back to the OS app-data directory if not writable).

**Windows installer / macOS / Linux:** Default is `SuperManGaData/` under the OS app-data directory (not inside the install dir or `.app`, so upgrades do not wipe data). An installed Windows build is detected by `uninstall.exe` next to the exe.

### 2.4 GitHub Actions release

Workflow: [`.github/workflows/release.yml`](../.github/workflows/release.yml)

1. Bump with npm (updates `package.json`, then the `version` hook syncs `Cargo.toml`, `tauri.conf.json`, and README download links, then commits and tags `v*`):

   ```bash
   npm version patch   # or minor / major
   git push origin HEAD --follow-tags
   ```

   If you only edited `package.json` and have not tagged yet: `npm run sync-version`.

2. On a `v*` tag push, CI verifies the tag matches all three versions, then builds and uploads:

| Platform | Artifacts | Min. OS |
|---|---|---|
| Windows x64 | `SuperManGa-*-windows-x64-setup.exe` (setup), `SuperManGa-*-windows-x64.zip` (portable) | Windows 10+ |
| macOS arm64 | `SuperManGa-*-macos-arm64.dmg` | macOS 11+ |
| macOS x64 | `SuperManGa-*-macos-x64.dmg` | macOS 10.15+ |
| Linux arm64 | `SuperManGa-*-linux-arm64.deb` | Ubuntu 22.04+ / Debian 12+ |
| Linux x64 | `SuperManGa-*-linux-x64.deb` | Ubuntu 22.04+ / Debian 12+ |

You can also run **Release** via `workflow_dispatch` to collect build artifacts without publishing a GitHub Release.

### 2.5 macOS install and usage

Current releases are not Developer ID–signed or notarized, so Gatekeeper may block launch (“cannot be verified” / unidentified developer).

`tauri.conf.json` sets `bundle.macOS.signingIdentity` to `"-"` (ad-hoc) and `hardenedRuntime` to `false`, and CI does not notarize. Downloaded `.dmg` / `.app` files get `com.apple.quarantine`.

**User workaround:**

1. Go to **System Settings → Privacy & Security**, scroll down, and click **Open Anyway** (confirm once more).
2. Or **Control-click → Open** the `.app` (more likely to prompt than a normal double-click).
3. Or clear quarantine, then open: `xattr -dr com.apple.quarantine /Applications/SuperManGa.app` (adjust the path).

**Proper fix (maintainers):**

Join the [Apple Developer Program](https://developer.apple.com/programs/), sign with a **Developer ID Application** certificate, enable `hardenedRuntime`, and **notarize + staple** the `.app` / `.dmg`. Wire certificate + `APPLE_ID` / Team ID / app-specific password (or API key) into CI secrets.

Until then, docs/FAQ should mention the workaround above.

### 2.6 Linux install and usage

`.deb` packages are built on Ubuntu 22.04 (glibc **2.35**) so they run on Debian 12 / Ubuntu 22.04+.

Run in the directory that contains the `.deb` (the leading `./` is required):

```bash
# x64
sudo apt install ./SuperManGa-*-linux-x64.deb

# arm64
sudo apt install ./SuperManGa-*-linux-arm64.deb
```

Or: `sudo dpkg -i SuperManGa-*-linux-*.deb`, then `sudo apt-get install -f` if dependencies are missing. After install, launch from the app menu or run `supermanga`.

### 2.7 ONNX runtime & models

Use [`tools/pack-data/`](../tools/pack-data/) to pack runtimes and models. Output is a set of `{stem}-v{ver}.zip` files plus a `manifest.json`, all published on GitHub Release tag **`data`**.

On disk:

```
<data root>/SuperManGaData/data/
├── {stem}-v{ver}/
└── manifest.json
```

Manifest entries are `{ version, bytes, sha256 }`:
- `version`: asset version
- `bytes`: download size shown in the UI
- `sha256`: reject corrupt zips after download

The app ships a seed manifest. Settings → General → Fetch Latest Asset Catalog on Startup (`fetchDataManifestOnStartup`, default on):
- On: after launch, silent background fetch with a short timeout
- Off: pull manually

Runtime selection (per-platform download; stem like `runtime-{os}-{arch}-{flavor}`, e.g. `runtime-macos-arm64-cpu`):

| Machine | Behavior |
|---|---|
| Matching local `runtime-*-cuda*-v…` | Use CUDA ORT; GPU EP when usable |
| No CUDA / no GPU pack, but local `runtime-*-cpu-v…` present | Auto-select CPU; shows Ready |
| CUDA pack only, no local CPU pack | Shows Initialize; must download CPU |

- ORT CUDA packs are Windows/Linux x64 only
- macOS uses the same CPU pack and enables the **CoreML** EP at inference time (Apple GPU / Neural Engine)
- macOS Intel (x64) uses the last official prebuild **ORT 1.23.0** (`runtime-macos-x64-cpu`); other platforms use 1.30
- ONNX model packs are cross-platform

### 2.8 Offline data pack

The app package and the data pack ship separately. When the data pack is unchanged, a new release is only the program.

`SuperManGaData.zip` contains every OS's ONNX runtime and every model. Unpacking yields `SuperManGaData/data/…`. Runtimes the current OS does not use can be deleted by hand.

```bash
# Optional: build the individual packs locally first
cd tools/pack-data && python pack.py && cd ../..

npm run bundle:data
# Output:
#   tools/pack-data/data/SuperManGaData.zip
```

Layout:

```
SuperManGaData.zip
└── SuperManGaData/
    └── data/
        ├── manifest.json
        ├── runtime-*
        ├── neural-*
        ├── detector-*
        ├── ocr-*
        └── …
```

The zip already includes the `SuperManGaData/` folder. Unpack it into the parent of the data root:

- Windows portable: next to the exe
- Windows installer: `%APPDATA%\dev.ssnangua.supermanga\`
- macOS: `~/Library/Application Support/dev.ssnangua.supermanga/`
- Linux: `~/.local/share/dev.ssnangua.supermanga/`

An existing `tools/pack-data/data/{pack}.zip` (and `manifest.json` beside it) is reused; missing packs fall back to Release tag `data`.

`SuperManGaData.zip` is published on a cloud drive, not as a GitHub Release asset. The per-pack zips and `manifest.json` that the app downloads stay on Release tag `data`.

---

## 3. Directory structure

```
SuperManGa/
├── package.json              # name: supermanga
├── .node-version
├── index.html / log.html / convert.html  # Vite multi-page entries (repo-root is Vite/Tauri convention)
├── README.md                 # Chinese user guide (repo homepage)
├── docs/
│   ├── README_en.md / README_ja.md / README_ko.md
│   ├── DOCS_zh.md / DOCS_en.md
│   └── screenshot.jpg
├── public/
│   └── icon.png
├── scripts/
│   ├── fetch-pdfium.mjs
│   ├── pack-portable.mjs
│   ├── pack-installer.mjs
│   ├── bundle-data.mjs
│   └── check-i18n.mjs
├── tools/                    # Offline tooling (not shipped in the app)
│   ├── pack-data/            # Build data Release zips + manifest
│   └── export-detectors/     # Text detectors → ONNX (for pack-data)
├── src/                      # Vue frontend
│   ├── main.ts               # Main window entry
│   ├── log-main.ts / LogApp.vue
│   ├── App.vue
│   ├── reader.ts             # Public entry: open comic, reading session, OCR, shortcuts
│   ├── reader/               # Settings, history, UI flags, comic view, session state
│   │   ├── types.ts / fits.ts / paths.ts / env.ts / runtime.ts
│   │   ├── settings.ts       # Settings reactive bag, persist, shortcuts, theme
│   │   ├── history.ts
│   │   ├── ui.ts             # Dialogs, sidebar, and fullscreen overlay flags
│   │   ├── view.ts           # Per-comic reading view
│   │   └── state.ts          # Open comic, page index, split-page session state
│   ├── i18n.ts               # Five UI locales
│   ├── components/           # Reader UI, BookDirView, settings, OCR/neural dialogs; shared App* controls and AppPageThumbGrid
│   ├── composables/
│   ├── assets/
│   └── lib/
│       ├── ocr/              # Detector/engine catalogs, availability, translate queue
│       ├── render/           # Neural upscale, resample worker, texture limits
│       ├── translation/      # Provider types, defaults, fonts
│       ├── bookDir.ts        # Book directory list / cover URLs / breadcrumbs
│       ├── chapters.ts / chapterRules.ts / bookmarks.ts
│       └── updateCheck.ts
└── src-tauri/
    ├── tauri.conf.json       # productName: SuperManGa
    ├── tauri.windows.conf.json / tauri.macos.conf.json / tauri.linux.conf.json
    ├── Cargo.toml            # package name: supermanga
    ├── capabilities/
    ├── icons/
    ├── windows/hooks.nsh     # NSIS: remove the old resources/pdfium layout
    ├── resources/pdfium/     # fetch output (often gitignored; packaging copies only the library)
    └── src/
        ├── main.rs / lib.rs  # Entry: protocols, invoke handlers, setup
        ├── commands.rs       # open_path, bookmarks, list_book_dir, system info, …
        ├── open.rs           # Launch args / open queue
        ├── protocol.rs       # comic / neural / cover URI scheme handlers
        ├── state.rs
        ├── app_cache.rs      # SuperManGaData root and subdirs
        ├── book_dir.rs       # Book directory listing, cover peek/compress, type icons
        ├── secrets.rs        # Translation keys (keyring + file fallback)
        ├── instance.rs       # Primary-instance lock (Win mutex / Unix flock)
        ├── ui_bus.rs         # Cross-reader UI bus (IPC beside data-root.json)
        ├── store_watch.rs    # OS file watch on reader.json / data-root.json
        ├── tool_process/     # Global tool hosts (convert today; bookshelf later)
        ├── macos_dock_menu.rs # macOS Dock “Open New Window”
        ├── windows_jumplist.rs # Windows taskbar Jump List “Open New Window”
        ├── linux/supermanga.desktop # deb Desktop Action “Open New Window”
        ├── update.rs         # GitHub Releases check; installed Windows builds can download/install in-app
        ├── association.rs    # File associations / context menu (Windows)
        ├── webview2_check.rs # WebView2 probe (Windows only)
        ├── window_state.rs   # Geometry restore; Windows HWND icons
        ├── system_fonts.rs
        ├── app_log.rs
        ├── convert/          # Batch convert to .cbz (pack + tool-process entry)
        ├── ocr_assets.rs
        ├── archive/          # Folder / zip / rar / 7z / epub / pdf / mobi
        ├── data_packs.rs / neural_sr/  # data Release manifest, ORT, infer
        ├── ocr/              # Detectors + OCR engines
        └── translation/      # Online translation providers
```

#### Helper scripts

| Script | Role |
|---|---|
| [`scripts/fetch-pdfium.mjs`](../scripts/fetch-pdfium.mjs) | Download pdfium for the host or `PDFIUM_TARGET` / `TAURI_ENV_TARGET_TRIPLE` into `src-tauri/resources/pdfium/`; packaging copies only the library to the resource root |
| [`scripts/pack-portable.mjs`](../scripts/pack-portable.mjs) | Pack `target/release/SuperManGa.exe` into a Windows portable zip (with pdfium when available) |
| [`scripts/pack-installer.mjs`](../scripts/pack-installer.mjs) | Rename the NSIS setup exe to `SuperManGa-*-windows-x64-setup.exe` |
| [`scripts/bundle-data.mjs`](../scripts/bundle-data.mjs) | Every runtime + model → `tools/pack-data/data/SuperManGaData.zip` (prefers local pack-data; missing packs fall back to Release tag `data`) |
| [`scripts/check-i18n.mjs`](../scripts/check-i18n.mjs) | Ensure locale key parity in `src/i18n.ts` and scan for undeclared `$t` / `t(` keys |
| [`scripts/sync-version.mjs`](../scripts/sync-version.mjs) | Copy `package.json` version to Cargo.toml, Cargo.lock, tauri.conf, and README; runs from `npm version` |
| [`scripts/build-resample-wasm.mjs`](../scripts/build-resample-wasm.mjs) | Build `crates/resample-wasm` (`wasm-pack` / `simd128`) into `src/lib/render/resample_wasm/`; `npm run build:resample-wasm` |
| [`scripts/bench-resample.mts`](../scripts/bench-resample.mts) | Time the JS resample kernel; write `.bench-out/*.rgba` for WASM / native comparison (see §4.C) |
| [`scripts/bench-resample-wasm.mts`](../scripts/bench-resample-wasm.mts) | Median WASM vs JS timings on the same raw buffer |
| [`scripts/bench-resample-native`](../scripts/bench-resample-native) | Native Rust timings for the same algorithm (kernel ceiling without IPC) |

Common npm scripts: `dev`, `fetch:pdfium`, `build:resample-wasm`, `build:win`, `build:mac`, `build:linux`, `bundle:data`, `sync-version`, `preview`.

---

## 4. Architecture & modules

### 4.0 Big picture

```mermaid
flowchart LR
  UI["Vue UI<br/>App.vue / reader.ts"]
  IPC["Tauri invoke / events"]
  RS["Rust backend<br/>lib.rs"]
  ARC["archive/"]
  PROT["protocol<br/>comic + neural"]
  NSR["neural_sr/"]
  OCR["ocr/ + translation/"]
  DATA["SuperManGaData"]

  UI --> IPC --> RS
  RS --> ARC
  RS --> PROT
  RS --> NSR
  RS --> OCR
  ARC --> DATA
  NSR --> DATA
  OCR --> DATA
  PROT --> ARC
  PROT --> NSR
  UI -->|"img src"| PROT
```

---

### A) Open-comic flow

UI invokes `open_path` → Rust picks a backend by extension → lists pages → optionally extracts / rasterizes in the background → frontend loads images via `protocol_origin` + page index. Extract only writes page files; `extract-progress` is emitted about 24 times per second. Dimensions are measured when display needs them: single / double page calls `measure_pages` for the current spread and prefetch neighbors; scroll mode runs `start_measure` in the background after extract finishes, and can still measure viewport pages on demand first. For RAR / CBR / solid 7z / PDF / extract-backed MOBI, a complete valid `comic-cache/` opens from the manifest paths and cached pages.

```mermaid
sequenceDiagram
  participant UI as Vue reader.ts
  participant CMD as commands::open_path
  participant ARC as archive::open
  participant PROT as comic protocol
  participant CACHE as SuperManGaData/comic-cache

  UI->>CMD: open_path(path, readSubfolder, locale, password?)
  CMD->>ARC: detect format and open
  alt Folder / ZIP / CBZ / EPUB (streamable)
    ARC-->>CMD: pages + Backend::Files|Zip|…
  else RAR / CBR / 7z / PDF / some formats with a valid cache
    ARC->>CACHE: read manifest and cached pages
    ARC-->>CMD: pages + Backend::Files
  else RAR / CBR / 7z / PDF / some formats without a valid cache
    ARC->>CACHE: extract or render into cache
    ARC-->>CMD: pages + extracting=true + CacheBackend
  end
  CMD-->>UI: OpenedComic{sessionId, pages, protocolOrigin, …}
  UI->>PROT: GET …/sessionId/index
  PROT->>ARC: Backend.read(index)
  ARC-->>PROT: image bytes
  PROT-->>UI: image/*

  opt Single / double: current spread and prefetch neighbors need sizes
    UI->>CMD: measure_pages(sessionId, indexes)
    CMD-->>UI: page-metrics events (width/height)
  end
  opt Scroll mode after extract: full-book sizes
    UI->>CMD: start_measure(sessionId)
    CMD-->>UI: page-metrics events (width/height)
  end
```

**Openable:** folders; `.zip` / `.cbz`; `.rar` / `.cbr`; solid `.7z`; `.epub`; `.pdf`; DRM-free `.mobi` / `.azw3` / `.azw` (no KFX). Every format that must extract, pull, or rasterize into local cache (RAR/CBR, solid 7z, PDF, MOBI that cannot be read randomly, and similar) uses the same path: extract only writes page files, progress is emitted about 24 times per second, and ready pages can be viewed early. `comic-cache/{name}-{hash}/` keeps archive-relative paths and folder structure when possible (same on-disk naming as convert-to-CBZ); unsafe or colliding paths fall back to numbered names. `manifest.json` stores `version` (currently `1`), `complete`, and page-ordered `files`. A mismatched version, incomplete flag, or missing page marks the cache invalid and triggers a fresh extract. Completed caches stay until comic cache is cleared manually in Settings.

On book switch / close: Rust `open_path` cancels the previous archive backend; the frontend `releaseReaderSessionResources()` clears the resample LRU, page-source ImageBitmaps, magnifier frames, neural queue/memory cache, and cancels OCR (so opening many books in a row does not balloon WebView memory into a crash).

---

### B) Reading modes & chapters

| Mode | Behavior |
|---|---|
| `single` | One page at a time |
| `double` | Two-page spread; LTR / RTL; fit width / height / page. **Show cover alone** (`isolateCover`): turning it on also switches to double if needed |
| `scroll` | Continuous vertical webtoon; mount images near the viewport; Up/Down scroll by configured step. Opening the thumbnails view unmounts the reader canvas. Closing thumbnails on the same page restores the previous in-page scroll position. Choosing another page in thumbnails, or jumping to another page with a shortcut or the side panel and then returning to reading, aligns the viewport top with the new page top |
| `splitDoublePages` | **Split into two pages**: splits each image in half by reading direction and recombines them in double-page mode |

Play / Stop defaults to `P`. `PageDown` goes to the next page. The fixed `Space` key matches a left click on the stage: it advances one screen while the view can still scroll, otherwise it turns the page. In the shortcuts list, `Space` is labeled Next Page / Next Screen and cannot be remapped.

Hovering a File → Recently Opened row shows Show in Explorer and a close button on the right. Show in Explorer reveals that path and closes the menu; close removes the entry from `history.json` and leaves the menu open. The list width is measured from every file name, so the menu can grow with the window until the longest name fits or the menu meets the window edge. When those hover buttons appear, the file name may ellipsize.

Reading mode, split-into-two-pages, show cover alone, the active mode’s fit / direction / fixed width / original scale plus zoom, resample profile, brightness / contrast / saturation, text detector, OCR engine, and OCR source language are stored on that comic’s `history.json` entry as `view`. Target language and translation provider stay in `reader.json` and are shared by every comic. Reopening a comic still in history restores `view` first, then seeks by physical page index so the first paint is that saved page, and writes the `reader.json` fields from that view so they match the last opened comic. A comic that is not in history uses the matching `reader.json` defaults left by the last opened comic; split and cover-alone default to off. Older history rows that lack the later fields fill them from `reader.json` on open. The translation toggle stays session-only and turns off when the comic is closed or replaced. When a comic falls off the history limit, its reading view is dropped with it.

Chapter detection (frontend [`src/lib/chapters.ts`](../src/lib/chapters.ts)):

```mermaid
flowchart TD
  P[Page list] --> D{Unique parent dirs > 1?}
  D -->|yes| F[Each distinct subfolder = one chapter<br/>title = relative directory]
  D -->|no| R[Apply filename regex rules from settings<br/>default roughly digits_digits]
  R --> C[First match of each title starts a chapter]
  F --> BM[Bookmarks: sibling .smbookmarks<br/>lines page:comment]
  C --> BM
```

Bookmarks are read/written by Rust `load_bookmarks` / `save_bookmarks` / `delete_bookmarks` beside the comic as `.smbookmarks`.

---

### B′) Book directory (bookDir)

Distinct from **bookshelf** host: **bookDir** is the in-reader **sibling-directory browser** (UI copy still says “Book Directory”).

| Item | Detail |
|---|---|
| Entry | Toolbar button / shortcut `D` (shortcut id `bookDir`); mutually exclusive with thumbnails |
| State | `reader/ui.ts`: `bookDirOpen`, `bookDirPath`; `reader.ts`: `bookDirHasCurrent`, `bookDirLocateRequest`, `bookDirCoverPickActive`, `bookDirCoverPickOpening` |
| Frontend | [`BookDirView.vue`](../src/components/BookDirView.vue), [`lib/bookDir.ts`](../src/lib/bookDir.ts), page grid [`AppPageThumbGrid.vue`](../src/components/AppPageThumbGrid.vue) |
| Backend | [`book_dir.rs`](../src-tauri/src/book_dir.rs): `list_book_dir`, `peek_book_cover`, `list_book_cover_pages`, `book_cover_pick_needs_extract`, `begin_book_cover_pick`, `peek_book_cover_page`, `set_book_cover_page`, `end_book_cover_pick`, `file_type_icon` |
| Protocol | `cover` (cover WebP / raw peek, cover-pick originals, extension type icons); keys like `covers/…`, `covers/pick/{index}`, `type-icons/…` |

```mermaid
flowchart TD
  TB[Toolbar / shortcut D] --> TOG[toggleBookDir]
  TOG --> DIR[bookDirPath = parent of current comic]
  DIR --> LIST[list_book_dir]
  LIST --> GRID[BookDirView virtual grid]
  GRID --> PEEK[peek_book_cover]
  PEEK -->|return .src.* first| RAW[Show raw on UI]
  PEEK --> COMP[Background WebP encode]
  COMP --> EVT[book-dir-cover-ready]
  EVT --> STACK[Stack WebP over raw after decode]
  STACK --> DEL[Delete on-disk .src.*]
```

Notes:

- **Listing**: openable archives / ebooks / subfolders; breadcrumbs + back / forward / up; context menu open / enter / choose cover / reveal in file manager. **Choose cover** is disabled when the listing tile has no cover.
- **Choose cover**: does not open a reader session or switch to the thumbnails view; breadcrumbs stay, and the right-hand toolbar keeps the Book Directory button highlighted. Left-hand tools switch to the thumbnails set (show page numbers, show names, thumbnail size) and read/write the page-thumbnail settings `thumbShowIndex` / `thumbShowName` / `thumbSize`. Cover pick has no current page, so **Locate current page** is hidden. Choosing cover enters the picker list immediately; if the book must be extracted/rasterized and `comic-cache/` is not complete, the **Opening** toast shows until extract finishes, then the page tiles appear. A complete comic cache supplies the page list from the page-ordered on-disk paths in `manifest.json`. The page list reuses [`AppPageThumbGrid.vue`](../src/components/AppPageThumbGrid.vue) to show that comic’s original pages (CSS-scaled into the tiles). Clicking a page returns to the directory listing immediately and shows the cover-loading shimmer on that tile; the chosen original is encoded to the cover WebP in the background, then the new cover appears once it is on disk. Folder page lists follow `readSubfolder`. Extract-backed books read pages from `comic-cache/` when present, otherwise reuse the reader extract path to fill that cache. The picker does not write page images into the cover cache; the cover cache keeps one cover image per comic.
- **Covers**: listing peeks extract only one image into `cover-cache/`; if that book already has a complete `comic-cache/`, page 0 is read from there. Listing covers never unpack the whole book into the comic cache. Opening a book or choosing a cover is what extracts every page into `comic-cache/`. Peek raw for a fast first paint; async WebP then `book-dir-cover-ready`; frontend keeps raw underneath and shows WebP as an overlay (same idea as `PageMedia`) before deleting raw so the cache does not bloat and the swap does not flash. Encrypted archives may try the password book (does not touch the reader session).
- **Type icons**: cached per extension (plus a folder sentinel) under `type-icon-cache/`; full shell icons on Windows, best-effort elsewhere. After startup, idle time force-refreshes reader-supported extensions + folder (so icons track default-app association changes).
- **Locate**: scroll to the current comic after listing; in minimalist / fullscreen the crumb bar floats and reveals with the menubar (`chromeTop`) so it is not covered.
- **Thumb size / show name**: the directory listing stores `settings.bookDirThumbSize` and `bookDirThumbShowName` independently of page-thumbnail `thumbSize` / `thumbShowName` / `thumbShowIndex`. The cover-pick page list uses the page-thumbnail settings.

---

### C) Image resampling (classic / Anime4K)

The Image menu offers **CSS interpolation**, **classic resample**, **Anime4K**, and **neural upscaling**. Classic resample and Anime4K run in frontend memory onto a canvas overlay — **no disk cache** (unlike neural results under `upscaled-cache/`).

| Profile | Implementation | Notes |
|---|---|---|
| `nearest` / `bilinear` | `<img>` + CSS `image-rendering` | No worker |
| `average` / `averageSharpWeak` / `averageSharpStrong` / `bicubic` / `lanczos` | WASM (`simd128`) via Web Worker | Traditional-reader look; sharp variants sharpen after area-average; neighbor prefetch |
| `anime4kWeak` / `anime4kStrong` | WebGL (`Anime4kPresenter`) | Neighbor prefetch |
| `neural:…` | Tauri + ONNX | See next section |

```mermaid
flowchart LR
  PM[PageMedia] --> DE[displayEnhance priority queue]
  DE --> WA[resample.worker]
  WA --> WASM[resample-wasm<br/>Rust / wasm-bindgen / simd128]
  WASM --> BM[ImageBitmap memory cache]
  BM --> CV[canvas overlay]
  PM --> IMG[base img shows original first]
  CV --> HIDE[hide base once overlay is ready]
```

**Pipeline** ([`src/lib/render/`](../src/lib/render/)):

1. `PageMedia` measures the display box (page `fill`; scroll `contain-top`) and enqueues through `displayEnhance` (current before next/prev). Classic and Anime4K both prefetch neighbors after the current page is ready.
2. The worker runs WASM only ([`crates/resample-wasm`](../crates/resample-wasm/)); there is no JS-kernel fallback — a missing `.wasm` should fail loudly.
3. **Area-average**: repeated 2× box pyramid toward the target, then an integer-bin final step; sharp profiles add a sharpen pass. **bicubic**: Keys a=−1.0 with scale-aware support when downscaling (stronger negative lobes so glyphs stay sharper than CSS “bilinear”; light ringing possible). **Lanczos-3**: separable kernel with scale-aware support. Note: menu “Bilinear” is `<img>` + CSS `image-rendering: auto`, not the same pipeline as WASM bicubic.
4. Why WASM instead of native Tauri Rust: pixels already live in frontend `ImageData`; an `invoke` round-trip copies full RGBA across processes and usually eats any kernel win. Neural SR is the path that belongs in Rust (ONNX + on-disk cache).
5. **UX**: show the decoded original first, then cover with the overlay; hide the base once the overlay is ready (transparent sources / scroll `contain-top` letterboxing would otherwise stack). Scrubbing cancels via `cancelDisplayEnhance` on warm/unmount (queued jobs drop; one in-flight WASM call may still finish, then discard). Cancel uses a per-key generation so a re-enqueue cannot revive an older in-flight result into the LRU.
6. **Cache / DPI**: key is `profile|src|objectFit|dpr|layout|canvasW|canvasH` (height included for contain-top too, so placeholder aspect ratios do not share a key with the settled box); lookups require an exact size match (no stretch blit). Canvas bitmaps are device pixels; CSS width/height are set explicitly to `bitmap/dpr` (not `inset:0` / `width:100%`) so a fractional layout box cannot CSS-scale the bitmap. Layout edges snap with `round(edge×dpr)`. Switching reading mode clears the cache. Scroll strips need the global `.page-rotate` rules in `styles.css` (do not keep them only on `PageView`, or scroll measures the wrong box after unmount).

**Build & benches**:

- Frontend artifact: `npm run build:resample-wasm` → `src/lib/render/resample_wasm/` (needs local `wasm-pack` and `wasm32-unknown-unknown`). `tauri build` / Release CI `beforeBuildCommand` runs this automatically; you may commit `src/lib/render/resample_wasm/` so local `vite` works without a rebuild — crate `pkg/` / `target/` stay gitignored.
- JS reference kernel is bench-only: [`scripts/lib/resample-js.ts`](../scripts/lib/resample-js.ts)
- In-app `resample.ts` keeps only `ResampleKind` and `imageToImageData`

Timing scripts (outputs under `scripts/.bench-out/`, gitignored):

```bash
# 1) JS kernel: decode sample → several target sizes → write sample.rgba / manga-ish.rgba / js-summary.json
npx tsx scripts/bench-resample.mts [imagePath] [runs=25]

# 2) Build WASM, then compare WASM vs JS (default: .bench-out/sample.rgba → width 1920)
npm run build:resample-wasm
npx tsx scripts/bench-resample-wasm.mts

# 3) Same algorithm, native Rust (default: sample.rgba, contain into 1920×1080, 30 runs)
cargo run --release --manifest-path scripts/bench-resample-native/Cargo.toml -- \
  scripts/.bench-out/sample.rgba [boxW=1920] [boxH=1080] [runs=30]
```

Related: `displayEnhance.ts`, `resample.worker.ts`, `resampleAsync.ts`, `PageMedia.vue`, `PageView.vue` / `ScrollView.vue`.

---

### D) Neural upscaling (Neural SR)

Download ORT and model packs on demand → `neural_upscale` inference → write into `upscaled-cache/` → frontend reads WebP via the `neural` protocol.

```mermaid
sequenceDiagram
  participant UI as Vue neural.ts
  participant RT as neural_sr::runtime / download
  participant INF as neural_sr::infer
  participant RES as upscaled cache
  participant PROT as neural protocol

  UI->>RT: init_neural_runtime / install_image_asset
  RT->>RT: Download ORT dylib + models into SuperManGaData
  UI->>INF: neural_upscale(session, page, model, …)
  INF->>INF: ORT inference
  INF->>RES: Write WebP result
  INF-->>UI: fingerprint / key
  UI->>PROT: GET neural…/key
  PROT->>RES: load_cached_webp
  PROT-->>UI: image/webp
```

Modules: `neural_sr/{download,runtime,infer,cache,results,models,ort_env,cuda}`;
frontend `lib/render/neural.ts`, `NeuralAssetsDialog`, `NeuralSettingsPanel`.
Protocol origin: `http://neural.localhost` on Windows/Android, `neural://localhost` elsewhere.

---

### E) OCR + translation pipeline

```mermaid
flowchart LR
  IMG[Page image] --> DET[Text detector<br/>off / CTD / DBNet / YOLO / SaberYOLO]
  DET --> OCR[OCR engine<br/>Windows Media / manga-ocr / Paddle / MIT-48 / EasyOCR]
  OCR --> TR[Translation providers<br/>Microsoft / Google / DeepL / AI / regional clouds…]
  TR --> OV[Frontend OcrOverlay]
  OCR --> OC[(ocr-cache JSON)]
  TR --> OC
```

- **Detectors** (optional aux YOLO merge, SaberYOLO OBB refine): weights downloaded from Release `data` into `SuperManGaData/data/`.
- **OCR:** Windows Media OCR is Windows-only; others are cross-platform ONNX.
- **Translation:** secrets prefer the OS keyring; on failure, an app-bound encrypted file under OS app-data `secrets/` (beside `data-root.json`, not under SuperManGaData). Windows Credential Manager caps one blob at 2560 bytes; a larger ciphertext is stored in that encrypted file, and a stale keyring copy is dropped so reload cannot refill fields such as the Youdao app secret as empty. Clearing the current AI provider’s API key also removes that provider’s saved key, and later persist or reload does not fill it back in. Clearing the key does not auto-fetch the model list. After a successful auto-fetch, an empty current model, or one missing from the returned list, is replaced with the first model. Switching AI vendors replaces the endpoint, API key, and model with that vendor’s currently saved values; an empty field on the new vendor is shown empty.
- **Proxy:** Settings → Proxy is pushed into process-wide [`http`](../src-tauri/src/http.rs); translate, update check, manifest/asset downloads, and pdfium fetch all use `agent_for_url` (`127.0.0.1` / `localhost` / `::1` bypass).
- Frontend can pre-translate the whole book or only the current page / neighbors; book pre-translate / pre-upscale background queues radiate from the current page (forward then backward). Results render in `OcrOverlay`.

Commands: `ocr_translate_page`, `cancel_ocr_translate`, `translate_text_cmd`, `list_ai_models`.

---

### F) Settings & SuperManGaData layout

**Release default root:**  
- Windows portable: `<exe_dir>/SuperManGaData` (falls back to OS app data if not writable)  
- Windows installer / macOS / Linux: `<OS app data>/SuperManGaData`  

**Debug** always uses `<OS app data>/SuperManGaData`.  
Custom path is recorded in `data-root.json` under the fixed OS app-data directory (locator always stays there). Runtime IPC lives beside that locator (`ipc/`), not under the movable data root.

```
<OS app data>/dev.ssnangua.supermanga/
├── data-root.json       # Optional custom SuperManGaData path
├── ipc/                 # Cross-process wake files / Unix sockets (runtime)
└── secrets/             # Translation API key file fallback (app-bound)

SuperManGaData/
├── reader.json          # theme / locale / passwordBook / app / reader / convert / *Window
├── history.json         # recent-open list (high churn; separate from prefs; per-comic view: mode / zoom / resample / color / OCR picks)
├── pdfium/              # Runtime-downloaded pdfium (if not bundled)
├── data/                # Runtime / upscale / detector / OCR packs + manifest.json
├── comic-cache/         # Archive extract, ebook extract, PDF rasterize (keeps relative paths; versioned manifest)
├── cover-cache/         # Book-directory cover peeks (WebP; brief .src.*)
├── type-icon-cache/     # Book-directory filetype / folder shell icons
├── upscaled-cache/      # Neural upscale image results
├── ocr-cache/           # Per-page OCR (+ translation) JSON
└── convert-tmp/         # Batch convert scratch
```

`app_cache.rs` exposes `get_cache_dir`, `set_cache_dir`, `migrate_cache_dir`, etc. Settings UI lives in `SettingsDialog` and related panels; `reader/settings.ts` merges one live reactive bag. On disk, `theme` / `locale` / `passwordBook` sit at the top level; `app` holds process-wide options (updates, proxy, translation services, shell integration); `reader` holds reading behavior and view prefs; `convert` holds convert options; `readerWindow` / `convertWindow` / `logWindow` hold each window’s geometry. Reads and writes of `reader.json` and `history.json` run on the backend. Startup only reads files that already exist; a missing file means in-memory defaults, and no empty file is created. A write locks, reads the current file, merges the keys being saved, and writes atomically; `app` and `reader` merge only the fields in that write. A missing file is created from that patch. Other processes reload shared fields when the OS watcher reports the file (or `data-root.json`) changed. `reader.translation` holds the shared translation provider, target language, and overlay text style, plus default OCR engine / detector / source language (comics already in history use that entry’s `view` for the OCR picks); `app.translation` holds secrets and service config. `ReaderPrefs` stores the reading-canvas colors in `themeBackgroundColors.{dark,light}`; runtime `backgroundColor` is the slot for the active theme. At startup Rust injects `theme`, `locale`, and `themeBackgroundColors` into `window.__SUPERMANGA_BOOT__`. First paint uses the canvas color for the current theme; when `locale` is saved, the UI starts in that language, otherwise it uses the system language. Settings → General can enable the shared password book (top-level `passwordBook`, reader switch `reader.passwordBookEnabled`, on by default): encrypted opens try the list first; `PasswordBookDialog` can add/remove entries and confirms before clear-all. Cover cache and type-icon cache can be cleared separately in settings (independent of comic cache, etc.).

Shared UI primitives (`AppButton` / `AppInput` / `AppSelect` / `AppSuggestInput` / `AppIcon`, …) follow an Element-like API: `AppButton` supports `type` / `plain` / `text` / `link`, `typeOnHover` (default chrome until hover applies type), and `underline`. Destructive clears typically use `plain` + `type="warning"` + `typeOnHover`. `AppIcon` sizes via CSS `--icon-size` (parents may override; the `size` prop only sets the variable when passed); raw SVGs go through `normalizeSvg` (strip xml / fixed width-height). Focus accent on buttons is `:focus-visible` only (no leftover ring after mouse click).

---

### G) Update check and Windows self-update

```mermaid
sequenceDiagram
  participant Boot as setup / reader boot
  participant INST as instance::claim_primary
  participant UI as updateCheck.ts
  participant API as update::check_app_update
  participant GH as GitHub Releases API

  Boot->>INST: claim_primary_instance()
  Note over INST: Windows: Local\\SuperManGa.PrimaryReader mutex<br/>Unix: flock(temp/supermanga-primary-reader.lock)
  UI->>UI: is_primary_instance?
  alt Not primary
    UI-->>UI: Skip startup update probe and auto-resume last comic
  else Primary and checkUpdateOnStartup
    UI->>API: check_app_update(network)
    API->>GH: GET …/repos/ssnangua/SuperManGa/releases/latest
    GH-->>API: tag_name / html_url / assets
    API-->>UI: UpdateCheckResult
    opt Newer release
      UI->>UI: UpdateAvailableDialog
    end
  end
```

The flow follows ColorTxt:

- **Installed Windows build** (`uninstall.exe` next to the exe): ask whether to download → in-app setup download with progress → ask to quit and install. The installer runs with `/P /UPDATE /R`. If the user chooses Later, quitting the app still installs (without relaunching).
- **Windows portable / macOS / Linux:** notify only and open the GitHub download page. Portable builds also say that in-app update is unavailable.

Manual “Check for updates” is not gated on primary; silent startup check and “auto-open last comic” share the primary-instance gate.

---

### H) Tools: batch convert to .cbz

Independent of the reader session: Tools → Batch Convert to .cbz opens a **separate OS process** that is a **global singleton** (not embedded in the reader, unlike per-owner `log-{owner}` windows). Readers call `open_convert_window` → `tool_process::open`; the host is `SuperManGa --tool-convert` (mutex / flock + wake IPC). The same `tool_process` registry is meant for a future bookshelf host. UI: `convert.html` / `ConvertApp.vue`; pack logic in Rust `convert/`.

- Files join the queue from drop or the top-bar Select Files / Select Folder actions, then convert serially to a sibling `.cbz` (skip if already CBZ; plain ZIP rename/copy; encrypted ZIP / RAR / CBR / 7z / PDF / ebooks extract then pack, **preserving archive folder structure**). Folder picks and dropped folders keep only convertible extensions; Read Subfolders (`recursiveSubdirs`) is off by default.
- Packing uses **Store** by default (images are already compressed; avoids a useless Deflate pass).
- Queue rows are flex: the name takes remaining width and may wrap; the status column shrinks to its label/icon (not a fixed percentage).
- Top bar left: Select Files (primary), Select Folder, Read Subfolders (off by default). Top bar right: always-on-top (`alwaysOnTop`, on by default). Footer left: Settings. Footer right: Clear (`clean` icon, warning on hover). Convert options live in the settings modal: enable password book (shared list with the reader; separate enable, on by default; manage via password-book dialog), rasterize PDF, encrypt .cbz (AES-256, off by default; password field only when on), recycle-bin delete of the source. Options persist under the `convert` key in `reader.json`.
- Encrypted sources try the password book first (status text on that row), then pause the queue for a password prompt (optional add-to-book); progress via `convert-progress` (UI shows percent).
- The log window (`log.html` / `LogApp.vue`) Clear control likewise uses the `clean` icon with warning-on-hover.

---

## 5. Cross-platform differences

| Capability | Windows | macOS | Linux | Notes |
|---|:---:|:---:|:---:|---|
| Reading core (open / navigate / chapters / bookmarks) | ✓ | ✓ | ✓ | |
| `comic` / `neural` / `cover` protocols | ✓ | ✓ | ✓ | **Origins differ:** Win/Android use `http://*.localhost`; others use `scheme://localhost` |
| Book-directory type icons | ✓ | best-effort | best-effort | Full shell icons on Windows; may fall back elsewhere |
| pdfium | ✓ | ✓ | ✓ | `fetch-pdfium` / CI per target triple; packages ship only the library (Windows next to the exe, macOS in `Contents/Resources/`, Linux in `/usr/lib/SuperManGa/`) |
| System font listing | ✓ | ✓ | ✓ | |
| Most OCR (manga-ocr, Paddle, MIT-48, EasyOCR) | ✓ | ✓ | ✓ | Needs ORT + asset packs |
| ORT / neural upscale | ✓ | ✓ | ✓ | CUDA etc. depend on platform/assets |
| **WebView2 startup check** | ✓ | — | — | Portable has no installer bootstrapper; exits if missing. The setup package can bootstrap WebView2 |
| **File associations / context menu** | ✓ | — | — | Registered in Settings; `association.rs` |
| **Windows Media OCR** | ✓ | — | — | `ocr/win_ocr.rs` |
| Primary-instance mutex | ✓ | ✓ | ✓ | Win mutex / Unix flock; only primary auto-resumes last comic |
| **Launcher opens new instance** | ✓ | ✗* | ✓† | Win Start / Linux app menu often start another process; *macOS Launchpad & Dock left-click both `'rapp'`-focus; †taskbar usually focuses |
| Taskbar/Dock “Open New Window” | ✓ | ✓ | ✓ | Win Jump List / macOS Dock menu / Linux `.desktop` Actions → new process |
| **HWND native window icons** | ✓ | — | — | `window_state::apply_native_window_icons` |
| **Windows setup / portable zip** | ✓ | — | — | NSIS `*-setup.exe` + `pack-portable.mjs`; installed builds can self-update in-app |
| Keyring secrets | ✓ | ✓ | ✓ | `keyring` enables native backends; **file encryption fallback** if keyring fails or the blob exceeds the OS credential size (portable-friendly) |

---

## 6. Internationalization (i18n)

UI locales: `zh-CN`, `zh-TW`, `en`, `ja`, `ko` (in [`src/i18n.ts`](../src/i18n.ts)). OS language tags map onto this set; unmatched tags fall back to `en`. When `reader.json` already has `locale`, startup injects it into `__SUPERMANGA_BOOT__` so the first paint uses that language.

After editing strings, run:

```bash
node scripts/check-i18n.mjs
```

The script:

1. Checks that all five locales share the same key set;
2. Scans `src/` for `$t('…')` / `t('…')` usages missing definitions.

Translation target languages are not limited to UI locales (OCR / translation may use a wider content-language chip set).

---

## 7. Appendix: formats & licenses

### Format summary

- Folders, `.zip`, `.cbz`, `.epub`: ready to page after open; EPUB pulls spine images (fixed-layout manga style); text-heavy EPUBs with almost no images report missing art.
- `.rar`, `.cbr`, solid `.7z`, `.pdf`, and `.mobi` / `.azw3` / `.azw` that cannot be read randomly: extract / pull / render into cache with progress about 24 times per second. Extract only writes page files; dimensions are measured on demand for the current reading mode. Cache dirs keep archive folders; a mismatched manifest version triggers a fresh extract. A complete valid cache opens the book from the cached pages.
- `.mobi` / `.azw3` / `.azw`: DRM-free books that support random reads pull resource-region images directly; books that cannot be read randomly use the cache extract above. DRM is rejected explicitly. No KFX.

Batch convert to `.cbz` is covered under [§4 H) Tools](#h-tools-batch-convert-to-cbz).

Extract progress is shown as warning-colored seek segments (priority: neural/translate → extract → measure). Progress events are rate-limited so they do not stall the UI. Single / double page measures sizes when rendering or prefetching; scroll mode fills the full book in the background and can measure viewport pages first.

### UnRAR

RAR / CBR reading uses the official [unrar](https://www.rarlab.com/) decompression library (via `unrar-ng`, extract-only).
UnRAR’s license terms are separate from this project’s code and must not be treated as part of the project license. See [RARLAB](https://www.rarlab.com/license.htm).

### PDF and pdfium

- Without pdfium
  - **Unencrypted** and **rasterize off**: scrape images directly (lopdf page-order, then byte-scrape) ← “Path A”
  - **Encrypted** or **rasterize on**: try downloading pdfium; on success use B1 or B2; on failure, error out (do not silently fall back to scrape)
- With pdfium
  - **Rasterize on**: full-page rasterize (cache key `pdf-r`) ← “Path B1”
  - **Rasterize off**: export embedded images (cache key `pdf-i`) ← “Path B2”

When rasterize is off, image streams wrapped by filters such as `FlateDecode` (for example `[/FlateDecode /DCTDecode]`) are unwrapped first, then the original jpg / png / gif / webp file is exported.

**Rasterize and encryption both require pdfium** — if download fails, error out; do not silently fall back to Path A scrape (Path A only when pdfium is missing, the PDF is unencrypted, and rasterize is off).

Cache keys are tagged `pdf-r` / `pdf-i`; toggling the setting purges the other mode’s cache and, if that PDF is open, cancels in-flight work and reopens with the new path.

B1 pre-renders the whole book in the background, fills MediaBox sizes on open, and orders the extract queue radiating from the current page (forward then backward).

---

## 8. Appendix: detector export

Export ONNX with [`tools/export-detectors`](../tools/export-detectors) → pack with [`tools/pack-data`](../tools/pack-data) into `detector-*-v*.zip` → upload Release tag **`data`**.

Requires Python 3.10+; source weights are not in this repo.

<details>
<summary>Where to get source weights</summary>

- **DBNet** (`detect-20241225.ckpt`): [detect-20241225.ckpt](https://github.com/zyddnys/manga-image-translator/releases/download/beta-0.3/detect-20241225.ckpt) from manga-image-translator. Or from [Saber-Translator](https://github.com/MashiroSaber03/Saber-Translator) `models/default/` / [BallonsTranslator](https://github.com/dmMaze/BallonsTranslator) `data/models`.
- **YSGYolo** (`ysgyolo_*.pt`): Hugging Face [`YSGforMTL/YSGYoloDetector`](https://huggingface.co/YSGforMTL/YSGYoloDetector).
- **SaberYOLO** (`saber_yolo.pt`): From [Saber-Translator Releases](https://github.com/MashiroSaber03/Saber-Translator/releases) `models.zip` volumes or a full install’s `models/saber_yolo/`.
- **CTD:** `pack-data` downloads the MIT public ONNX; no local export.

</details>

```bash
cd tools/export-detectors
pip install -r requirements.txt

python export_yolo.py --weights path/to/ysgyolo_*.pt --out out/ysgyolo.onnx
python export_yolo.py --weights path/to/saber_yolo.pt --out out/saber_yolo.onnx --obb
python export_default_dbnet.py --weights path/to/detect-20241225.ckpt --out out/detect-20241225.onnx --saber-root path/to/Saber-Translator-main

cd ../pack-data
python pack.py --only detector
# Upload data/detector-*-v*.zip and manifest.json to Release tag `data`
```

## 9. Appendix: differences from Saber-Translator

Detection and bubble merging are ported from [Saber-Translator](https://github.com/MashiroSaber03/Saber-Translator) `src/core/detector` (CTD / DBNet / YSGYolo / SaberYOLO, line merge, reading order, SaberYOLO second-pass split). The Rust port lives in [`src-tauri/src/ocr/detector`](../src-tauri/src/ocr/detector). Saber works in pixels with shapely; boxes here are page-normalized quads, and fixed pixel cutoffs such as “5 px” in the split are approximations.

From the primary detector through SaberYOLO refine, both sides follow the same optional path. **Enable auxiliary YSGYolo detection** is off by default, and it is skipped when the primary detector is already YSGYolo. Saber’s detector only produces boxes; a second Default (DBNet) pass supplies the precise text mask used later for inpainting.

```mermaid
block-beta
  columns 2
  s0["Saber-Translator"] m0["SuperManGa"]
  s1["Primary detector"] m1["Primary detector"]
  s2["Text lines"] m2["Text lines"]
  s3["Aux YSGYolo (optional)"] m3["Aux YSGYolo (optional)"]
  s4["Merge into bubbles"] m4["Merge into bubbles"]
  s5["Drop contained, merge overlaps, reading order"] m5["Drop contained, merge overlaps, reading order"]
  s6["SaberYOLO refine (optional)"] m6["SaberYOLO refine (optional)"]
  s7["OCR"] m7["OCR with the selected engine"]
  s8["Run 48px again, keep colors"] m8["No separate color pass"]
  s9["Translate"] m9["Translate"]
  s10["Solid fill or LaMA"] m10["Does not erase the page"]
  s11["Draw onto the clean page"] m11["Overlay on the original page"]
  s0 --> s1
  s1 --> s2
  s2 --> s3
  s3 --> s4
  s4 --> s5
  s5 --> s6
  s6 --> s7
  s7 --> s8
  s8 --> s9
  s9 --> s10
  s10 --> s11
  m0 --> m1
  m1 --> m2
  m2 --> m3
  m3 --> m4
  m4 --> m5
  m5 --> m6
  m6 --> m7
  m7 --> m8
  m8 --> m9
  m9 --> m10
  m10 --> m11
  classDef saber fill:#fff3bf,stroke:#e6c200,color:#332701
  classDef smg fill:#d3f9d8,stroke:#2f9e44,color:#0b3d1e
  classDef gap fill:#f1f3f5,stroke:#adb5bd,color:#495057
  class s0,s1,s2,s3,s4,s5,s6,s7,s8,s9,s10,s11 saber
  class m0,m1,m2,m3,m4,m5,m6,m7,m9,m11 smg
  class m8,m10 gap
```

| Stage | Saber-Translator | SuperManGa |
|---|---|---|
| Primary detector | Default (DBNet), CTD, YSGYolo, SaberYOLO | Same set, ids `dbnet` / `ctd` / `yolo` / `saber_yolo`; can be turned off |
| Auxiliary YSGYolo | Optional, off by default. Confidence 0.4. Adds boxes the primary missed; if one auxiliary box contains several smaller boxes and is large enough, it replaces them | Setting **Enable auxiliary YSGYolo detection**, same rules and default |
| Line merge | Pixel distances; optional edge-ratio cut for links much longer than the nearest one (default threshold 0, so the cut is off) | Same merge and minimum-spanning-tree split; no edge-ratio switch |
| SaberYOLO refine | A reference box joins the split only if its center lies inside the bubble or the overlap reaches the threshold; one unassigned line aborts that block | Same control flow. After NMS, one extra step: drop a box that contains the centers of at least two smaller boxes |
| MangaOCR | One recognition of the bubble AABB, resized to 224, via the official `manga-ocr` package | Same one-crop-per-bubble path; ONNX encoder plus greedy decoder |
| 48px | Each line is warped to height 48, then beam search (k=5). The color head reads decoder hidden states | `ocr-48px-ctc.onnx`, one CTC forward. When the export includes a color output, ink color comes from that same forward |
| Other recognizers | Paddle, Baidu OCR, PaddleOCR-VL, vision models | Paddle (per line when bubbles exist), Windows Media OCR, EasyOCR. No Baidu OCR, VL, or vision OCR |
| Text color | Separate step: run 48px again per line, discard the text, and average foreground and background. Written onto the bubble only when `useAutoTextColor` is on | MangaOCR / Paddle / system OCR / EasyOCR sample the box border: darker pixels are ink, lighter pixels are paper. Only MIT-48px replaces that with the model color when the color head returns one. **Text color → Auto detect** is off by default, so the overlay uses the fixed color from settings |
| Translation output | Stored on the bubble, with optional proofreading; source text is then erased and redrawn | Translated online and composited in the reader. No LaMA inpaint and no exported clean page |
