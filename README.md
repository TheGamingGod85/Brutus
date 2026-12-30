# Brutus

A fast, native API client in Rust — like Postman/Bruno, but a single small
`.exe`/binary with no Electron, no WebView and no Node. Opens instantly.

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

## Quality-of-life roadmap (suggested next, in priority order)

1. **Headless CLI runner for CI** — `brutus --run <collection> --env dev`
   runs every request + test, prints a pass/fail summary and exits non-zero
   on failure. Same binary, no GUI needed in pipelines.
2. **Run-all in the GUI** — run the whole collection and show one summary
   (passed/failed/duration), instead of pressing Send per request.
3. **Variable extraction / chaining** — "on response, save `data.token` to
   variable `token`": login → grab token → use it in the next request.
4. **Import** — Postman collection export, Bruno collections, *import cURL*
   from the clipboard, and generating requests from an **OpenAPI** spec.
5. **Code snippets** — Copy as fetch / Python `requests` / Go / Axios
   (cURL copy already exists; snippets are the same data, other templates).
6. **Dynamic variables** — `{{$timestamp}}`, `{{$guid}}`, `{{$randomInt}}`,
   `{{$randomEmail}}`… generated at send time.
7. **History + response QoL** — recent Sends per collection, search inside
   the response body, save/download the raw response (incl. binary files).
8. **Multipart file upload**, per-request proxy / client-certificate options.
9. **GraphQL introspection** — fetch schema and autocomplete fields.
10. **Golden-response diff** — pin a response as "expected" and diff later
    runs against it for regression checks.

No licensing system, no paywall, no account — by design, forever. Everything
above is additive on top of the plain-JSON storage format.

## Not in v1 (deliberately)

JS scripting (Bruno-style), OAuth2 flows, cookie jar, multipart/file upload,
Postman/Bruno *import*, request history, collection runner. The storage
format leaves room for all of these; they're additive, not rewrites.
