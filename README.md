# Brutus

A fast, native API client in Rust — like Postman/Bruno, but a single small
`.exe`/binary with no Electron, no WebView and no Node. Opens instantly.

The UI follows the **Brutus — API Studio** design from Stitch
(https://stitch.google.com/projects/11667946101247573770): charcoal surfaces
(`#121316`…`#353842`), sky primary (`#5CC8FF`/`#0284C7`), orange secondary,
the design's logo (`assets/logo.jpg`), and embedded fonts — Instrument Sans,
Red Hat Text and Spline Sans Mono (OFL, see `assets/fonts/OFL.txt`).

## Features (v1)

- Requests stored as **plain JSON files** in a collection folder — one file per
  request, recursively. Diff-friendly, so the folder is a normal Git repo:
  requests, headers, bodies and **tests** are all versioned as text.
- Methods GET/POST/PUT/PATCH/DELETE/HEAD, URL, query **Params** tab, headers,
  raw or form body, and a **GraphQL** body kind (query + variables JSON, sent
  as a proper `{"query","variables"}` payload).
- **Auth helper**: Bearer token, Basic auth, or API-key header templates
  (all support `{{variables}}`), plus arbitrary manual headers.
- **Copy as cURL** (with variables already substituted) and **Copy body**
  on the response. Response shows status, time, size, headers, pretty JSON.
- **Environments**: `environments/<name>.json` maps variables; use
  `{{baseUrl}}`, `{{token}}`, … in URL, headers and body.
- **Tests per request** (saved in the same file, run right after Send):
  status equals, body contains / does not contain, header equals,
  JSON path equals (`user.id`, `0.id`).
- **Git panel**: shows branch and changed-file count for the collection
  folder, and can `git add -A` + commit with your message (uses your `git`).
- **Export to Postman**: writes a Postman Collection v2.1 JSON; tests become
  real Postman `pm.test(...)` scripts.
- HTTPS via your OS TLS stack (Windows Schannel / Linux OpenSSL) — no bundled
  crypto, no OpenSSL source builds on Windows.
- **Run all** (GUI runner with pass/fail summary) and a **headless CLI
  runner** for CI: `brutus --run <collection> [--env NAME]` prints per-request
  results and exits non-zero on any failure. `Ctrl+Shift+R` also runs all.
- **Extractors**: after a send, save a JSON path or header into a variable
  (e.g. login → `data.token` → `{{token}}`), optionally persisted to the
  active environment file. Works in GUI, Run all and CLI (chaining).
- **Imports** (top-bar Import menu / import dialog): Postman Collection v2.1,
  Bruno collections (`.bru` files + environments), OpenAPI 3.x / Swagger
  (JSON or YAML, also via spec URL), and pasted **cURL** commands — all
  converted into Brutus's plain-JSON storage. Tests in imported Postman/Bruno
  scripts are converted to Brutus assertions where recognised.
- **Dynamic variables**: `{{$timestamp}}`, `{{$timestampMs}}`,
  `{{$isoTimestamp}}`, `{{$guid}}`/`{{$randomUUID}}`, `{{$randomInt}}`,
  `{{$randomEmail}}`, `{{$randomString}}`, `{{$randomBoolean}}`,
  `{{$randomFirstName}}`, `{{$randomLastName}}` — generated at send time.
- **Code snippets**: Copy as cURL / fetch / Python `requests` / Go / Axios.
- **Multipart form-data** bodies with file uploads, per-request **proxy**
  and **client certificate** (combined PEM) in the Settings tab.
- **Golden responses**: capture a response as golden; later sends diff
  against it line-by-line in the Test Results panel.
- **GraphQL introspection**: fetch the schema, browse `Type.field` names and
  click to insert fields into the query.
- **Response QoL**: syntax-highlighted code view with line numbers, search
  inside the response, copy body, save/download the raw body (binary-safe),
  and a Recent (history) list in the sidebar.
- **Command palette** (`Ctrl+K` / rail button): fuzzy-pick requests with
  keyboard navigation, plus actions — run all (`Ctrl+Shift+R`), import
  (`Ctrl+I`), switch environment (`Ctrl+E`).
- **Environment selector** (rail bottom, `Ctrl+E`): switch between every
  `environments/*.json` file — `production`, `staging`, `local-dev`, or any
  custom name you create — with `globals.json` merged underneath.
- **Tauri desktop app** (`desktop/`): the Stitch screens implemented as a
  web frontend on the same Rust engine — Workspace home, Request Builder,
  Collection Runner, Environments & Variables, History & Network Console,
  API Docs & Schema, Monitors & Mock Servers, Workspace Settings, command
  palette and import dialog — with custom dropdowns and right-click context
  menus throughout, the design logo (incl. transparent PNG) and a splash
  screen. The egui app at the repo root remains as a fast native alternative;
  both share identical collection files.
- **MCP server for AI agents** (`brutus-mcp`, stdio JSON-RPC): 19 tools to
  list/search/get/create/update/delete/send requests, run-all, manage
  environments and history, import/export, and render snippets. See
  "MCP server" below.

## Build & run

Windows (this machine's Rust lives in `D:\Softwares\Rust`):

```bat
cmd /c "call D:\Softwares\Rust\rust-env.cmd && cargo build --release"
:: binary: target\release\brutus.exe
```

Any other Windows/Linux/macOS machine with a normal Rust install:

```sh
cargo build --release
./target/release/brutus            # Linux/macOS
# Windows binary: target\release\brutus.exe
```

Linux build dependencies (for `glow`/winit + OpenSSL): a C compiler plus
OpenSSL headers and X11/Wayland/OpenGL dev libraries, e.g. on Fedora:
`sudo dnf install gcc openssl-devel libX11-devel libxcb-devel wayland-devel libxkbcommon-devel mesa-libGL-devel`
On Debian/Ubuntu: `sudo apt install build-essential libssl-dev pkg-config libx11-dev libxcb1-dev libwayland-dev libxkbcommon-dev libgl1-mesa-dev`

**Linux binary without a Linux toolchain**: push this repo to GitHub and run
the included *Release* workflow (Actions tab → Run workflow, or push a tag
like `v0.1.0`). It builds `brutus.exe` (Windows) and `brutus` (Linux) and
uploads them as artifacts. Building natively inside WSL with a Linux Rust
install also works — the code has no Windows-specific APIs.

## Quick start

1. Run the binary, press **Open collection…**, pick `sample-collection/`.
2. Select *Get users* → **Send**. You should see HTTP 200 and PASS/PASS tests.
3. `cd sample-collection && git init && git add -A && git commit -m "start"`
   — from now on the Git panel (and plain `git`) manages everything.

### Start inside an existing project (recommended)

Press **New Brutus project…** and pick your project's root folder. Brutus:

- creates a `brutus/` folder inside it (your collections, tests and
  environments live there, nothing else in your project is touched);
- if the project is already inside a Git repository, uses that repo — the
  Git panel then shows/commits your `brutus/` changes along with your code;
- otherwise runs `git init` in the project folder for you.

Delete the `brutus/` folder and Brutus is fully removed from the project.

Or open a collection from the command line / it reopens your last folder:

```sh
brutus /path/to/my-collection
```

App config (last opened folder) is saved next to the executable as
`brutus-config.json`.

## Request file format

```json
{
  "name": "Get users",
  "method": "GET",
  "url": "{{baseUrl}}/users",
  "headers": [{ "key": "Accept", "value": "application/json" }],
  "body_kind": "none",
  "body": "",
  "form": [],
  "tests": [
    { "kind": "status", "target": "", "value": "200" },
    { "kind": "json_path", "target": "0.id", "value": "1" }
  ]
}
```

Rename the file in the UI? Renaming the request renames its file (slugified).
Edit files by hand any time — Brutus rescans on Refresh.

## Security note

Environment files are plain JSON. If an environment holds tokens/secrets, add
it to that collection's `.gitignore` (e.g. `environments/local.json`) and keep
a committed `dev.json` with placeholders only. There is no built-in secret
encryption in v1.

### Tauri desktop app

```bat
:: Windows (uses scripts\build-desktop.cmd for the EWDK INCLUDE/PATH fix):
scripts\build-desktop.cmd build --release --manifest-path desktop\src-tauri\Cargo.toml
:: -> desktop\src-tauri\target\release\brutus-desktop.exe (+ brutus-mcp.exe)
```

```sh
# Linux (Fedora; Debian/Ubuntu package names differ slightly):
sudo dnf install webkit2gtk4.1-devel libsoup3-devel gtk3-devel librsvg2-devel \
  libappindicator-gtk3-devel openssl-devel libx11-devel libxcb-devel \
  wayland-devel libxkbcommon-devel mesa-libGL-devel patchelf
cargo build --release --manifest-path desktop/src-tauri/Cargo.toml
```

The Tauri backend (`desktop/src-tauri/src/engine.rs`) is assembled from the
shared egui engine plus `desktop/src-tauri/tauri_backend.rs` by
`scripts/assemble-engine.py` — re-run it after editing either source. Both
apps read/write the same collections, environments, config and history files.

### Android app (Tauri mobile)

The same Tauri frontend/backend builds for Android
(`desktop/src-tauri/gen/android/`, generated by `tauri android init` and
committed). Prerequisites: JDK 17, the Android SDK + NDK, the Rust Android
targets (`rustup target add aarch64-linux-android armv7-linux-androideabi
i686-linux-android x86_64-linux-android`) and `cargo-ndk`.

```bat
:: Windows (wrapper sets EWDK INCLUDE + JAVA_HOME/ANDROID_HOME/NDK_HOME):
scripts\build-android.cmd build --debug --apk --target aarch64
:: -> desktop\src-tauri\gen\android\app\build\outputs\apk\universal\debug\app-universal-debug.apk
```

Release signing (NorthPine Labs upload key, alias `brutus`): drop a
`keystore.properties` (storePassword/keyPassword/keyAlias/storeFile) into
`desktop/src-tauri/gen/android/` — it is gitignored, as is the `.jks`
itself; never commit either. Then build without `--debug`
(`scripts\build-android.cmd build --apk --target aarch64`) for a
release APK signed with that key. In CI the same file is generated from
the `ANDROID_KEYSTORE_BASE64` / `ANDROID_KEYSTORE_PASSWORD` /
`ANDROID_KEY_ALIAS` repo secrets; without them the workflow falls back
to a debug-signed APK.

**In-app updates:** on launch the Tauri app (desktop and Android) checks
GitHub Releases once (`check_update`); if a newer release exists it shows
a dismissible banner with a direct download link to the right asset for
your platform (Windows/Linux desktop binary or the Android APK). CI bakes
the release tag into the binary (`BRUTUS_RELEASE_TAG`) for the comparison;
local builds report as `dev`. The egui binary does not self-check — grab
its update from the same GitHub Release if you use it.

Mobile differences (no desktop folder picker exists on Android): the
collection lives in app-private storage (`<app_data>/brutus/`, seeded on
first launch), config/history/settings sit next to it via `BRUTUS_DATA_DIR`,
file-picker actions (open folder, pick import/upload file, Bruno folder
import) are stubbed because `rfd` is compiled out on Android — import by
pasting a cURL command or fetching an OpenAPI/Postman URL instead — and the
Git panel reports unavailable (there is no `git` binary in the sandbox).
The Release workflow also builds a debug-signed `aarch64` APK and attaches
it to the GitHub Release (`brutus-android-aarch64.apk`).

## MCP server (for AI agents)

`brutus-mcp` speaks MCP over stdio (JSON-RPC 2.0, protocol 2024-11-05) and
shares the same engine and collection storage as the apps. Tools:
`list_requests`, `search_requests`, `get_request`, `create_request`,
`update_request`, `delete_request`, `send_request`, `run_all`,
`list_environments`, `get_environment`, `set_environment`,
`set_environment_var`, `list_history`, `open_collection`, `export_postman`,
`import_curl`, `import_file`, `import_bruno`, `snippet`.

Register it with your agent (OpenCode example — adjust the paths):

```json
{
  "mcp": {
    "brutus": {
      "type": "local",
      "command": ["D:\\path\\to\\Brutus\\dist\\brutus-mcp.exe", "D:\\path\\to\\your-collection"],
      "enabled": true
    }
  }
}
```

Passing a collection path as the first argument opens it on startup;
otherwise the last-opened collection from `brutus-config.json` is used.
All output goes to stdout as JSON-RPC; logs would go to stderr.

## Branching

- **`main`** — release branch only. It always holds the latest released
  build; any push to it automatically runs the Release workflow (which
  also runs on `v*` tags and manual dispatch).
- **`dev`** — integration branch where finished work lands.
- **`dev-<feature-name>`** — one branch per feature, cut from `dev`
  (e.g. `dev-oauth2`, `dev-mock-server-ui`; git cannot host `dev` and
  `dev/<name>` side by side, so features use the `dev-` prefix). Merge
  back into `dev` when done, then **delete the feature branch**
  (`git branch -d dev-<name>`, plus `git push origin --delete dev-<name>`
  if it was pushed) so only `dev` and `main` remain.

Typical flow: branch `dev-<feature>` from `dev` → work → merge into `dev`
→ delete the feature branch → when a release is ready, fast-forward
`main` to `dev` (`git checkout main && git merge --ff-only dev`), tag
`vX.Y.Z`, push — the Release action then builds and publishes the
binaries. No direct commits on `main`. Note: any push to `main` (incl. a
promotion fast-forward) automatically runs the Release workflow and
publishes a dated release.

## CLI runner

```sh
brutus --run <collection> [--env NAME]   # NAME defaults to dev.json if present
```

Runs every request in the collection (with extractor chaining), prints
`PASS`/`FAIL` per request with test counts, and exits `0` only if every
request succeeded and every test passed (`1` failures, `2` usage/IO errors).
Wire it into CI:

```yaml
- run: ./brutus --run ./brutus --env ci
```

## Not in v1 (deliberately)

JS scripting (Bruno-style), OAuth2 flows, cookie jar, and GraphQL schema
*autocomplete* (introspection listing + click-to-insert ships instead). The
storage format leaves room for all of these; they're additive, not rewrites.

No licensing system, no paywall, no account — by design, forever.
