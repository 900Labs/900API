# Changelog

All notable changes to this project will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [0.4.2] - 2026-12-30

### Changed

- REST search counts matches across the entire formatted or raw response and paints highlights as you scroll. The viewer can defer layout for offscreen lines.
- Comparing a response with a saved example reuses the formatted body and stops after 200 differences without building two complete lists of lines.
- Desktop and CLI requests reuse the buffer for valid UTF-8. CLI runs without a test script discard incoming body data as they read it and still enforce the 50 MiB decoded limit.
- Updated the Linux GTK dependency `field-offset` from the withdrawn 0.3.6 to 0.3.8.

### Fixed

- REST search uses the correct singular and plural forms in French, Spanish and English, including when switching languages with a search open.
- Case-insensitive matches after characters such as `İ` now highlight the correct part of the original text.

## [0.4.1] - 2026-12-26

### Fixed

- The language menu stays visible and clickable in compact windows. Escape returns focus to the language button.
- The save dialog, validation and suggested offline names use the selected language. Cancelling a rename leaves the editor unchanged.
- Leaving REST or switching request tabs while the collection list loads cancels the pending Save dialog. A late reply can no longer block the new view.
- Updating a saved request keeps it in its existing collection. The Update dialog no longer offers to create or choose a destination that it cannot use.

### Changed

- Expanded translations across workspace menus, collections, history, environment selection, common REST controls, backup and shared-computer settings in all six existing languages.
- The welcome screen previews the local GET request and links to privacy settings. Compact controls, keyboard focus and contrast have been improved.
- Added an [installation guide](docs/INSTALL.md) with package sizes, offline transfer, checksum verification and upgrade steps.

## [0.4.0] - 2026-12-26

### Added

- Use shared-computer mode to keep new REST drafts, environment selections and test edits temporary, skip new REST and GraphQL history, and bypass the REST cookie jar.
- Clear the current session and request history with confirmation while keeping saved collections and environments.
- Attach files to multipart REST forms or send a single binary file with the desktop picker. Uploads skip history and require fresh selections after restart.
- Recover open REST tabs after restart and confirm before discarding unsaved changes.
- Save a private workspace backup from Settings and restore collections, folders, requests, saved examples, and environments as copies.
- Review a Postman import summary and choose whether to activate its new local environment.
- Cancel a REST request from its tab and send again immediately.
- Windows x64 offline setup package with the Microsoft Edge WebView2 Evergreen Standalone Installer bundled.
- A localized REST welcome screen with actions to try the local example, import a collection, or start a request.

### Changed

- Load request groups on expansion and search a compact index on demand. Sending a request no longer reloads all collections when search is closed.

### Fixed

- Reject invalid Postman API key locations until the user corrects them. Keep missing locations compatible with the header default.
- Keep delayed saved request and example results attached to the right selection. Recover from blocked storage, stale autosaves and out-of-range ordering on restore.
- Report failed numeric assertions safely for multilingual text. Limit variable expansion, CLI response size, unfinished SSE events and memory used by multipart redirects.
- Stop active and queued Test Runner suites when clearing a session. Clear recovery data even when browser storage is full and report any incomplete reset.
- Keep the current environment selection when saving variable edits.
- Wait for a pending file replacement before allowing Send through the button, keyboard or menu.
- Name imported requests that need review for missing credentials or an invalid API key location.
- Replay multipart requests with the original method, body and boundary on same-origin 307 and 308 redirects when enabled.
- Show the Collections sidebar when importing or creating a collection from the File menu or command palette so warnings and the new environment are visible.
- Preserve unsaved REST edits across tool switches and repeated opens of a saved request. Detect deleted requests on save and keep the draft editable.
- Remember the selected environment across restarts. A missing selection falls back to **No environment**.
- Preserve Postman collection variables and inherited Basic, Bearer, and API key authentication. Flag skipped or incomplete content.
- Keep delayed REST responses, errors, and script results in the tab that started the request.

### Security

- Filter recognized credentials from automatic draft, test and history copies. Stop live connections and mock servers when clearing a shared session.
- Use native file approvals, new export names and one-use backup restore confirmations. Require Git directory trust each session and keep a separate file for each export.
- Check WebView2 publisher and embedded bytes, test the assembled offline setup before publication and require exact release checksums.
- Update the locked JSON parser to `serde_json 1.0.157` to address [RUSTSEC-2026-0650](https://rustsec.org/advisories/RUSTSEC-2026-0650.html), [RUSTSEC-2026-0649](https://rustsec.org/advisories/RUSTSEC-2026-0649.html) and [RUSTSEC-2026-0659](https://rustsec.org/advisories/RUSTSEC-2026-0659.html).

## [0.3.0] - 2026-12-04

### Added
- Added a built-in local REST example that returns a JSON response without internet access.
- Create a collection from the request Save dialog.

### Changed
- Gave the REST URL field more room on smaller windows, consolidated duplicate request actions, and added a labeled Save button and a collapsible workspace sidebar.
- New REST drafts start with an empty URL.

### Fixed
- Collections expand and collapse in the sidebar so saved requests can be reopened.
- Failed JavaScript assertions now fail CLI runs, desktop test suites, and the REST workbench.

### Security
- Run saved JavaScript in a separate worker with input, heap, stack, capture, and execution-time limits.
- Generate cURL exports with literal POSIX shell arguments and avoid cURL options that treat collection data as local files.
- Keep credentials and custom request data on their original origin during redirects and block HTTPS downgrades.
- Stage and verify all release packages and checksums before publishing a draft. Fail the repository privacy gate if scanning fails, and keep matched private values out of the scan output.

## [0.2.2] - 2026-12-03

### Fixed
- Read unary gRPC status, error messages, and trailing metadata from HTTP/2 trailers. Require a confirmed status and valid unary message frame for success, with existing HTTP error mapping, request timeouts, and a 50 MiB response limit.
- Restored the release privacy self-test by allowing Git to see its temporary fixtures; the AWS signing test still uses the published example credentials without matching the credential scanner.
- Fixed a process-aborting stack overflow when importing OpenAPI documents with self-referencing schemas by adding a depth limit and cycle handling to schema sampling.
- Made the pre-request/test script engine functional: `console.log/info/warn/error` output and `test(name, condition)` assertions are now captured and reported, with caps on log and result volume.
- Fixed silent authentication degradation: invalid URLs, missing credentials, and malformed header values now surface errors instead of sending unauthenticated or unsigned requests.
- Corrected AWS SigV4 canonical path and query encoding (percent-decoding before canonical re-encoding, sorted parameters) and OAuth 1.0 signing (HMAC-SHA1 per spec, query parameters included, order-independent base string), with golden-value regression tests.
- Fixed WebSocket and SSE connection hangs with 30-second connect timeouts, and closed the check-then-act race that let concurrent connects with the same id clobber each other.
- WebSocket now notifies the UI when a stream ends without a Close frame (for example after an idle TCP reset), and outbound messages use a bounded buffer that errors when the peer stops consuming.
- SSE decoder now rejects streams that send more than 1 MB without a line break instead of growing memory without limit.
- Numeric assertions (`greater than`/`less than`) now fail with an explanatory message when the compared value is not a number instead of silently comparing against `0`.
- Export, import, and write commands no longer block the UI thread; blocking file, database, and Git work runs on background tasks, and Postman/OpenAPI imports commit atomically so failures leave no partial collections.
- Export and import commands validate paths with the same safeguards as file writes (absolute, inside the home directory, no traversal, no symlinks).
- Git sync stages only exported `*.json` files instead of `git add -A`, so unrelated or untrusted files in the sync directory are never committed.
- Database serialization failures now surface as serialization errors instead of misleading "not found" messages.
- Mock server request counter uses an atomic counter.
- Mock server view no longer leaks a polling timer after unmount and re-syncs running state from the backend on mount.
- Unhandled promise rejections in team unshare, Git sync, API docs export, and clipboard copy paths now surface errors in the UI.

### Security
- Updated Rust transport, TLS, and bundled SQLite dependencies, and refreshed frontend build and test dependencies to address dependency audit findings.
- Removed `'unsafe-inline'` from the Content Security Policy `script-src` directive.
- Scoped GitHub Actions workflows to least privilege: `ci.yml` now declares read-only permissions, release workflows grant write access only to jobs that publish, all actions are pinned to commit SHAs, and jobs run with concurrency groups and timeouts.

### Changed
- Updated the desktop crate's minimum Rust version to 1.89 for the SQLite dependency; the repository toolchain remains pinned to 1.97.0.
- Enforced TypeScript strict mode for the Vite config type-check and added a Node `>=22` engine requirement.

## [0.2.1] - 2026-07-11

### Added
- Strict cross-platform release asset validation for one canonical macOS arm64 and Intel DMG, Linux AppImage, Debian and RPM package, and Windows MSI and setup package.
- Vitest coverage for complete, missing, empty, stale, duplicate, masquerading, and unexpected release artifact sets.

### Changed
- Updated application, npm, Tauri, and Rust workspace versions to `0.2.1`.
- Pinned local and automated Rust builds to Rust `1.97.0` with the minimal rustup profile, Rustfmt, and Clippy.
- Updated official GitHub Actions versions used by CI and release workflows.
- Added a manual release workflow entry point for rebuilding an existing tag without creating or moving it.
- Bound every release job to the immutable commit resolved from the explicit tag by the quality job, with a fresh remote tag check before each tag-addressed release operation.
- Made artifact-set validation a prerequisite for generating and uploading `SHA256SUMS.txt`.

### Documentation
- Documented the `v0.2.1` packages, pinned toolchain, manual rerun path, artifact-set checks, and unsigned signing status.
- Clarified that package validation does not test installation or upgrade behavior.

## [0.2.0] - 2026-07-11

### Added
- Shared `api900-core` crate with the versioned `900api.collection/v1` format and bounded Boa script runner.
- Structured editors for text-only multipart fields and URL-encoded request forms.
- Browser-wrapper unit tests and a CLI process regression test for failing saved scripts.
- Recoverable atomic persistence for Git Sync settings, plugin manifests, and local workspace plans.
- GitHub issue forms, pull request template, support guide, code of conduct, and repository metadata guide.
- Tag-driven release workflow for macOS arm64, macOS x86_64, Ubuntu 22.04, and Windows x86_64, with SHA-256 checksums.

### Fixed
- Git Sync now exports actual SQLite collections and imports complete synced collections back into SQLite in one transaction.
- Portable nested collections import at the root when their parent is absent in the destination database.
- Desktop export, Git Sync, and CLI now use one compatible collection schema, while legacy string-encoded fields remain importable.
- The CLI executes saved scripts and exits with code `1` when a script fails, even when the HTTP response is successful.
- CLI help now lists only implemented export formats.
- Invalid structured request bodies now return clear errors instead of sending empty forms.
- Removed unsupported binary body and multipart file claims from the interface and documentation.
- Malformed optional JSON state is backed up and no longer prevents application startup.
- Collapsed navigation buttons now have accessible names and tooltips.
- WebSocket and SSE failures are visible in the interface, and displayed stream history is capped at 500 entries.
- SSE decoding now preserves fields, UTF-8 values, CRLF boundaries, multi-line data, and final buffered events across arbitrary network chunks.
- Live WebSocket and SSE backends are disconnected when their interface components are destroyed.
- CLI reporter and request configuration errors now exit with code `2`, while HTTP and saved-script failures remain exit code `1`.
- Workspace planning is labeled as local metadata rather than live collaboration.

### Changed
- Updated all application and package versions to `0.2.0`.
- Expanded the release gate to enforce Rust formatting, warnings-as-errors Clippy, clean frontend installation, frontend tests, type checks, production build, workspace tests, and privacy scanning.
- Expanded privacy scanning to tracked source, configuration, scripts, documentation, and GitHub templates.
- Updated the release matrix to the current Intel macOS runner and added a pre-publication tag and package-version guard.

### Documentation
- Rewrote the README around the 900 Labs and 900 Open mission, supported workflows, first request, collections, environments, Git Sync, CLI, privacy, and contribution paths.
- Added truthful unsigned-build, ad-hoc macOS signing, checksum, and release workflow guidance.
- Removed internal remediation and sprint diary documents from the public documentation set.

## [0.1.1] - 2026-06-29

### Security
- Fix HTML injection in docs generation (desktop and CLI)
- Bind mock server to loopback-only by default; disable permissive CORS unless explicit
- Add Boa runtime limits for sandboxed pre-request and test scripts
- Harden docs file writes against path traversal and symlink attacks
- Add CLI request timeouts to prevent hanging
- Add XML escaping in CLI docs output
- Add shell-safe cURL export (proper quoting)
- Add HTML escaping in generated API docs

### Fixed
- Wire test runner environments, pre-request scripts, and test scripts end-to-end
- Correct stale docs that claimed OpenAPI/cURL import/export and `api900.expect` were implemented

### Documentation
- Update README, security, API, architecture, threat model, and privacy documentation.

## [0.1.0] - 2026-06-29

### Added
- HTTP request builder with support for GET, POST, PUT, PATCH, DELETE, HEAD, OPTIONS
- GraphQL query builder with variables and operation names
- WebSocket client with real-time message handling
- Server-Sent Events (SSE) client
- gRPC unary call support with TLS and plaintext
- Mock server with configurable routes, status codes, headers, and delays
- Git sync for collection versioning
- Collection management with import/export (Postman and custom JSON formats)
- Environment variable management with `{{variable}}` interpolation
- Test runner with assertions (status, header, body, JSON path, response time)
- Pre-request and test scripts using sandboxed Boa JS engine
- API documentation generation (Markdown and HTML)
- Plugin manifest registry with permission and hook metadata
- Local workspace planning with members, roles, and activity notes
- Authentication support: Basic, Bearer, API Key, OAuth 1/2, AWS SigV4, Hawk
- Internationalization (i18n) with 6 locales: English, Spanish, French, German, Japanese, Chinese
- CLI tool (`900api`) for headless collection execution, export, and docs generation
- SQLite local storage with WAL mode
- Privacy gate CI check for hardcoded secrets, telemetry, and local paths
- Cargo audit in CI for dependency vulnerability scanning

### Security
- Path traversal prevention in `write_text_file` command (restricted to user home directory)
- Sandboxed JavaScript engine (Boa) for pre-request and test scripts
- TLS certificate validation enabled by default
- Minimal Tauri capabilities (core, shell, dialog only)
- No telemetry or analytics collection
- Mutex lock poison recovery to prevent panics on thread failures
