# Architecture

900API is a Tauri 2 desktop application with a Svelte 5 interface and a Rust backend. It is local-first: the desktop app does not require a 900 Labs account or hosted service.

## Runtime Boundaries

```text
Svelte interface
  -> Tauri command bridge
    -> Rust request engines -> endpoint chosen by the user
    -> SQLite -> local API workspace data
    -> optional JSON state -> Git settings, plugin metadata, workspace plans
    -> filesystem -> explicit import, export, docs, and Git operations

900API CLI
  -> shared collection parser and bounded script worker
    -> endpoint described by the collection
```

The frontend calls Rust commands through `src/lib/tauri.ts`. In a Tauri runtime, the wrapper delegates to the real command and event APIs. In a plain Vite browser preview, read-only commands return isolated empty values and desktop-only actions return a clear runtime error. Browser preview is for interface work, not API execution.

## Main Modules

- `src/components/requests/RequestBuilder.svelte`: REST tabs, request editing, save/send flow, scripts, response rendering, examples, cURL import, and snippets
- `src/components/collections/CollectionTree.svelte`: nested collection navigation and request movement
- `src/components/workspace/`: workbench layout, menu, command palette, history, and environment selection
- `src-tauri/src/commands/mod.rs`: Tauri command boundary
- `src-tauri/src/db/`: SQLite schema, migrations, transactions, and queries
- `src-tauri/src/http/`: REST, GraphQL, variables, request settings, and shared clients
- `src-tauri/src/export/` and `src-tauri/src/import/`: portable formats and external format adapters
- `src-tauri/src/sync/`: configured Git directory and Git command execution
- `src-tauri/src/persistence.rs`: recoverable atomic writes for optional local JSON state
- `crates/900api-core/`: versioned collection format and bounded script worker shared by desktop and CLI
- `crates/900api-cli/`: headless collection runner, exports, and documentation generation

## Storage

SQLite stores:

```text
collections(id, name, description, parent_id, sort_order, created_at, updated_at)
requests(id, collection_id, name, method, url, headers, params, body_type, body,
         auth_type, auth_config, pre_request_script, test_script, settings,
         sort_order, created_at, updated_at)
response_examples(id, request_id, name, status, status_text, headers, body,
                  time_ms, size_bytes, created_at)
environments(id, name, variables, created_at, updated_at)
history(id, method, url, status, time_ms, size_bytes, request_snapshot, created_at)
settings(key, value)
```

SQLite uses foreign keys and WAL mode. Collection imports run in one transaction. Importing a portable collection with an existing collection ID replaces its requests and examples together. Request and collection deletion cascades to owned data.

Request history is capped at 500 entries. WebSocket messages and SSE events shown by the frontend are also capped at 500 per connection.

Optional JSON state includes Git Sync configuration, plugin manifest metadata, and local workspace plans. Writes use a temporary file and recoverable previous file. Malformed JSON is moved to a timestamped `.corrupt-*` backup and defaults are loaded.

### Collection reads

The embedded tree loads the collection list once and tells the workspace whether to show the welcome screen. Expanding a group reads its requests. Collapsing it releases those rows and invalidates late results. The command palette asks for a five-column projection across all requests when opened and retrieves the selected record by ID. A history event invalidates search results without loading that projection while the palette is closed.

### REST response display

`src/components/requests/ResponseBody.svelte` keeps the full display text in the document for selection. It groups complete lines for deferred layout and keeps segments of long lines inline so wrapping is unchanged. The formatted body is shared with the comparison view. Copy and export read the original response.

`src/lib/responseSearch.ts` counts non-overlapping literal matches once per query or body change. A bitmap tracks matched positions in the lowercase text. The viewer converts positions to original text ranges for visible sections, including matches spanning sections and characters that expand when lowercased. Scrolling does not repeat the search.

The desktop and CLI reuse valid UTF-8 response buffers. When a CLI request has no test script, it still reads to the end and checks for transport errors and the decoded size limit, discarding body chunks as it goes.

### REST recovery

The REST workbench stays mounted while other tools are visible. `src/lib/restDraftStorage.ts` selects editable request fields for the versioned WebView record `900api.rest-drafts`. It restores valid tabs and reports skipped records or failed writes. If a write fails, the app attempts to invalidate the older recovery copy. If invalidation also fails, that older copy may remain and the interface warns the user. Automatic snapshots exclude response bodies, pending sends and resolved environment values. They scrub recognized credentials while preserving variable references. Free-form content can still contain secrets. The environment selector persists the ID separately in `900api-active-environment`. A deleted selection resolves to no environment. Refreshing variables preserves the last selection, including an empty selection. Explicit selection and creation events carry the intended ID across overlapping loads.

### Shared sessions and file uploads

`src/lib/privacy.ts` controls WebView recovery, environment selection and the session preference. Shared test suites stay in memory across tool changes. REST and GraphQL sends pass `privateSession` to skip SQLite history. A reset advances the history generation under the database lock, cancels REST reservations, signals active Test Runner subscriptions, stops session WebSocket and SSE connections and mock servers, and replaces the shared cookie jar. A history deletion failure is reported after other cleanup has been attempted. A single subscription spans the whole batch. Each suite checks it before starting and while awaiting scripts and HTTP. Late completions from a previous generation cannot repopulate history.

`src-tauri/src/uploads.rs` reads a regular file selected through a native dialog into bounded memory. The WebView receives a token, basename and size. Rust resolves tokens at send time. While the picker reads a file, the editor blocks all Send actions for that tab. Late selections from a previous tab or body type are released. Attachment bytes remain separate from the text request configuration. Recovered tabs store only file field placeholders and require reattachment. Upload sends bypass history and use the guarded redirect policy even for GET.

### Workspace backups and migration

`src-tauri/src/backup.rs` exports a bounded SQLite snapshot through a native save dialog. It syncs a temporary sibling and publishes a new destination without replacing an existing file. Restore validates the selected file before issuing a window-bound, single-use token that expires after five minutes. `src-tauri/src/db/backup.rs` checks the version, record relationships, nesting and embedded data. Restore inserts parent collections first and remaps request and example references to fresh IDs. A failed insert rolls back the entire restore. A consumed token must be replaced by selecting the file again.

Postman imports create a collection and optional environment together. The importer resolves inherited authentication while walking folders and returns a summary of omissions. Invalid API key locations are not converted into another authentication location. No import or recovery flow automatically runs a request or script.

## Portable Collection Format

Desktop export, Git Sync, and CLI use `900api.collection/v1` from `api900-core`. The format keeps these fields as structured JSON:

- collection ID, name, description, parent ID, and sort order
- request ID, method, URL, headers, parameters, body type, and body
- authentication type and configuration
- pre-request and test scripts
- request timeout and related settings
- response examples

The parser accepts the legacy 0.1 format where headers, parameters, settings, authentication, and example headers were JSON-encoded strings. New exports always use structured values.

Binary bodies and multipart file paths are rejected by the portable schema. Supported request bodies are JSON, raw text, text-only multipart fields, URL-encoded fields, and no body.

## Script Runtime

The desktop and CLI start the same QuickJS script worker. Scripts can read:

- `api900.response.status`
- `api900.response.body`
- `api900.response.headers`

The JavaScript context has no filesystem, network, DOM, `process`, `require`, or module access. The worker limits script input, engine heap and stack, and captured output. The parent enforces an execution deadline and terminates an overdue worker. Failed `test()` assertions, unhandled errors, and scripting limit failures fail the runner. Pre-request scripts use the same runtime with an empty response and status `0`.

## Network Behavior

900API can connect to:

- REST, GraphQL, WebSocket, SSE, and gRPC endpoints entered by the user
- Git remotes configured by the user in the selected sync repository
- local mock server ports started by the user

Desktop and CLI response bodies have a 50 MiB decoded limit. Variable expansion has a 32 MiB output limit and a 160 MiB work limit. SSE buffers and individual events are limited to 1 MiB. Redirect-enabled multipart replay is limited to 32 MiB after encoding.

Git Sync requires a native directory selection and trust confirmation for the current session. Git still uses the trusted repository and user configuration, including configured helpers, hooks and remotes.

The application does not include telemetry, hosted account sync, remote logging, automatic update checks, or a 900 Labs API dependency.

Mock servers bind to `127.0.0.1` unless the user explicitly selects LAN exposure. TLS certificate validation is enabled by default. Per-request settings can change timeouts, redirects, proxy use, cookie persistence, and certificate verification. REST and CLI keep requests with custom data on their original origin while following redirects. All built-in HTTP redirect policies stop HTTPS downgrades.

## Release Architecture

CI runs the same `scripts/verify-local.sh` gate used by contributors. Tags matching `v*` start a read-only Tauri matrix build for macOS arm64, macOS x86_64, Ubuntu 22.04, and Windows x86_64. After assembly verifies the packages and creates SHA-256 checksums, an offline setup job tests the assembled Windows installer. Publication requires that job and verification of the full draft download.

Repository signing secrets are not required for the first release. Without them, Windows and macOS artifacts are unsigned. macOS CI uses an ad-hoc identity for bundle integrity, not Apple notarization.
