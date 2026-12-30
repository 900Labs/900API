# Quality Gate

Every pull request and release commit must pass:

```bash
./scripts/verify-local.sh
```

The script runs these checks in order:

1. `cargo fmt --all -- --check`
2. `cargo clippy --workspace --all-targets --locked -- -D warnings`
3. `npm ci`
4. `npm test`
5. `npm run check`
6. `npm run build`
7. `cargo test --workspace --locked`
8. `npm run check:docs`
9. `./scripts/test-privacy-gate.sh`
10. `./scripts/verify-public-release.sh`

The repository pins Rust 1.97.0, Rustfmt, and Clippy in `rust-toolchain.toml`. The test suite includes collection schema compatibility, root fallback for missing or cyclic portable parents, SQLite collection replacement, malformed optional state recovery, incremental SSE decoding with standards-correct end-of-stream handling, bounded JavaScript execution, browser-safe Tauri wrappers, delayed connection teardown races, privacy scanner file coverage, CLI process regressions for exit codes `1` and `2`, and positive and negative release artifact-set validation.

## Language and save checks

`npm test` checks the message catalogs for complete language coverage, matching placeholders and missing literal keys. CI also runs the production UI checks in Chromium and WebKit after the local gate. To exercise the production UI on a Mac or Linux machine with the browser prerequisites installed, use a temporary Playwright installation. The setup downloads the browsers once. Run the following from the repository root.

```bash
npm ci
npm run build
browser_dir=$(mktemp -d)
npm install --prefix "$browser_dir" --no-save playwright@1.61.1
"$browser_dir/node_modules/.bin/playwright" install chromium webkit
NODE_PATH="$browser_dir/node_modules" node scripts/check-usability.cjs
```

The check loads local build files, blocks external requests and simulates desktop commands. It tests both rendering engines at widths of 900, 1024, 1279 and 1280 pixels. At 900 × 600 it checks language persistence, privacy navigation, Send, Cancel, blank names and Save in all six languages. It also checks that Update preserves the saved request ID, offers no new destination and keeps the renamed request visible across language changes.

The test holds a collection lookup while leaving REST or switching tabs. Returning before the reply must still discard it. Late errors must stay out of the new view. A fresh keyboard Save from Settings must open a visible REST dialog.

In an isolated desktop profile, choose a non-English language and follow the [offline example](INSTALL.md#try-and-save-a-local-request). Verify a local 200 response, a localized save dialog and the suggested names. Cancel an edit, reopen the dialog and confirm the original name remains. Save, quit, reopen the collection and send again. Check that the selected language and saved names survive restart.

To check an update, clear the saved request name in the editor and select **Save**. Confirm that the dialog explains where to move a request and has no collection picker or new collection field. Rename the request, select **Update**, then quit and reopen. Check that the original collection contains one renamed request, that no extra collection appeared and that the request still sends.

## Response search

Use the production build and the temporary Playwright installation from the previous section. CI runs the first command. Run the second on an idle machine for the timing check.

```bash
NODE_PATH="$browser_dir/node_modules" node scripts/check-response-search.cjs
NODE_PATH="$browser_dir/node_modules" node scripts/check-response-search.cjs --benchmark
```

Both commands use a local 1,107,781-byte JSON response with 10,000 rows and simulated desktop commands in Chromium and WebKit at 900 × 600. Each browser searches the formatted body for `status` five times, clearing the field between searches. The timer starts at input and ends on the second animation frame. The count must show all 10,000 matches, a highlight must be visible and the response must contain fewer than 2,000 descendant elements at that point.

The benchmark requires a median below 100 ms in each browser. Record the machine and samples when comparing builds. Shared CI runners check correctness and element counts because scheduling delays affect frame timings. The result describes this fixture and browser setup. It excludes network latency, native command execution and installation.

The checks also cover zero, one and multiple results when switching between French, Spanish and English, the last section after scrolling, full text selection, raw mode, literal punctuation, tab changes, Copy and Export. For a desktop smoke test, open a large JSON response, search a common key, scroll to the end, switch to Raw and clear the search. Compare the exported text with the original response.

## Dependency Review

Before a public release, also run:

```bash
npm audit --audit-level=high
cargo audit
```

High and critical npm findings block release. Rust advisories and unmaintained transitive dependencies must be reviewed against actual reachability and documented before a release decision. An allowlist must be specific and kept in version control.

### 0.4.2 dependency review

The only dependency version change since 0.4.1 is the Linux GTK dependency `field-offset`, updated from the withdrawn 0.3.6 to 0.3.8. Check the Linux build before release. The remaining Rust warnings are listed below. No advisory is suppressed.

| Dependency | Use and follow-up |
| --- | --- |
| `chrono` | Direct dependency for timestamps, including request signing. Plan a maintained replacement and retain the signing fixtures. |
| `proc-macro-error`, `proc-macro-error2` | Unmaintained macro diagnostics. The former comes through Linux GLib macros. The latter is locked through `defmt-macros` and absent from the default desktop dependency trees checked. |
| `unic-char-property`, `unic-char-range`, `unic-common`, `unic-ucd-ident`, `unic-ucd-version` | Unmaintained Unicode tables reached through Tauri’s `urlpattern` dependency. Review with the Tauri runtime update. |
| `glib` 0.18.5 | Linux GTK uses this version. No direct use of the [affected iterator](https://rustsec.org/advisories/RUSTSEC-2024-0429.html) was found in 900API. Indirect use remains possible. Retest on Linux when the GTK bindings support the fix. |
| `tao` 0.35.3 | Linux window setup can fail when an [X11 display is unavailable](https://rustsec.org/advisories/RUSTSEC-2026-0717.html). Upgrading to a fixed version requires a Tauri runtime update. Verify X11 and Wayland startup as part of that update. |

## Native Build

CI checks the portable code paths. A release also requires a native Tauri bundle smoke test on at least one available platform before tagging. The tag workflow then builds all supported release targets.

On macOS:

```bash
npm run tauri:build:dmg
```

The deterministic DMG helper is provided for local builds. The GitHub release workflow uses Tauri Action for standard platform packaging and builds the offline NSIS installer separately on Windows x64.

After all release build jobs finish, the workflow runs:

```bash
npm run validate:release-assets -- release-assets <release-tag>
```

The validator requires exactly one nonempty canonical file for each package type:

- `900API_<version>_aarch64.dmg`
- `900API_<version>_x64.dmg`
- `900API_<version>_amd64.AppImage`
- `900API_<version>_amd64.deb`
- `900API-<version>-<rpm release>.x86_64.rpm`
- `900API_<version>_x64_<locale>.msi`
- `900API_<version>_x64-setup.exe`
- `900API_<version>_x64-offline-setup.exe`

The package set may also contain nonempty `900API_<version>_aarch64.app.tar.gz` and `900API_<version>_x64.app.tar.gz` archives. The workflow generates `SHA256SUMS.txt` after assembly. Publication requires a matching Microsoft-signed WebView2 runtime, a successful offline installation of the assembled Windows setup and exact manifest validation before and after draft upload. Every stale, duplicate, differently named, or unexpected package fails validation. Use the [platform smoke tests](PUBLIC_RELEASE.md#install-and-upgrade-smoke-test) to verify installation, offline setup, and upgrades.

## Desktop recovery and migration checks

Use an isolated app profile and synthetic values.

1. Edit two REST tabs. Switch to GraphQL and back, quit fully and reopen. Check both edits, active tab, and environment. Verify no automatic send or response replay.
2. Close an edited tab. Try Escape, **Keep editing**, then **Discard changes**. Restart and confirm only the discarded tab is gone. Delete a saved request while editing it and verify that saving preserves the changes for a new copy.
3. Hide the sidebar on History, switch to GraphQL and choose **File → Import collection**. Check for one chooser and a visible Collections pane. Repeat from the command palette with Vars selected. Import a Postman collection with variables, inherited authentication, a request with `noauth`, and a file field that needs local selection. Review warnings, select **Use environment**, and check the request configuration. Delete that environment and verify **No environment** after restart.
4. Save a workspace backup containing nested folders, a request, a saved example, and an environment. Cancel a restore, then restore twice. Verify distinct copies, intact originals, and unchanged history. Try a malformed file and confirm nothing was added.

## Collection, session and upload checks

Use a disposable profile, local fixtures and synthetic values. Record command counts separately from elapsed time.

1. With 100 collapsed collections, count `list_requests` at startup and after one send with the palette closed. Expect zero in both cases. Expanding one collection should fetch only that group. Open search, select a request from a collapsed folder and verify one summary query followed by a full lookup of the selected record.
2. Send the local example in regular mode. Cancel enabling shared mode once and check that the draft remains. Enable it, send again and verify no new history, cookie sharing or draft recovery. Confirm test edits survive navigation only. Clear the session during a delayed response and verify history stays empty while saved collections survive.
3. Send a fixture containing null and non-UTF-8 bytes to a loopback listener as binary and multipart with text fields. Compare bytes, field names, basename and boundary. Verify uploads skip history and a cross-origin redirect receives no file.
4. Cancel the picker, replace and remove a file, exceed the size limit and switch tabs with a pending picker. Reopen or duplicate a draft and require reattachment. Verify no file paths, names, bytes or live tokens entered persisted request data.

### 0.4.0 regression checks

Use a disposable profile. Use loopback endpoints for every send.

1. In shared mode run two test suites. Hold the first response, clear session and history, wait for the interface to reload, then release the response. The second endpoint must receive nothing. A fresh run must succeed.
2. With **No environment** selected, open Environments and save the automatically displayed values. Verify that REST still shows **No environment** after restarting. Change the selection during a delayed save and check that the latest choice wins.
3. Enter a recoverable draft, fill the disposable WebView store to quota and enable shared mode. Check that the native reset runs and a restart cannot restore the draft. Simulate an unavailable store and check the warning and native cleanup.
4. Delay a replacement file read. Try Send by button, shortcut, Enter and menu. No send should start. Cancel to keep the previous file, then replace it successfully and verify the next send uses the new bytes.
5. Enter synthetic credentials, including a custom API key. Verify live values remain usable. Inspect draft, test and history copies. Fail a regular autosave, reload and verify that stale content does not return. Restore write access and check a subsequent save.
6. Start a mock server, WebSocket and SSE connection. Clear the session during active traffic and pending starts. Verify disconnection, immediate port reuse and refusal of old starts.
7. Cancel a native export, decline Git folder trust and try an existing backup name. Check that existing files are intact. Approve a dedicated test repository and reimport a second export. Restart and confirm a saved path requires approval again.
8. Check Unicode assertion failures, excessive variable expansion, oversized CLI replies and unfinished SSE events. Check both memory limits and successful multipart replay. Restore extreme sort positions, then create and move records.
9. Import incomplete Bearer, Basic and API key settings alongside a valid variable reference and a No Auth override. Check the named warnings and ensure they contain no credential values.
10. Send a multipart file and text field through same-origin 307 and 308 redirects. Compare method, boundary, length and exact bytes at both endpoints. Disable redirects and repeat. Also redirect to another origin. Neither case may reach the second endpoint.

## Review Standard

- User-facing behavior and documentation must agree.
- Errors must be visible and actionable.
- Imports and persistence changes need round-trip or recovery tests.
- New network behavior requires a privacy and threat-model review.
- No generated files, personal paths, credentials, or unrelated local state may enter a commit.
- A passing build does not replace functional review.
