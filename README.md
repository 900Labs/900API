# 900API

900API is a local-first desktop client for building, sending, testing, and documenting API requests. It supports REST, GraphQL, WebSocket, Server-Sent Events, unary gRPC, local mock servers, collections, environments, saved response examples, and headless collection runs from the command line.

No account is required. There is no subscription, telemetry, hosted workspace, or vendor lock-in. Request data stays on your computer unless you choose to send a request, export a file, or push a configured Git repository.

## Why 900API Exists

[900 Labs](https://www.900labs.com) builds open source tools for people and organizations constrained by software cost, bandwidth, or older hardware. 900API is part of [900 Open](https://www.900labs.com/impact), guided by four practical principles:

- Free forever under a permissive license
- Quality that can support real work
- Local-first operation for low-bandwidth connections, intermittent internet, and older hardware
- Open development maintained with the community

900API uses Tauri, Rust, and the operating system WebView so it does not need to bundle a full browser engine. The app is designed to remain useful offline after installation. Network access is used only for endpoints and Git remotes that you configure.

## What You Can Do

**900API 0.4.2** · [Download the latest release](https://github.com/900Labs/900API/releases/latest) or see [what changed in 0.4.2](#what-changed-in-042).

- Send REST requests with query parameters, headers, authentication, JSON, raw text, multipart fields and files, binary uploads, and URL-encoded forms
- Organize requests in collections and nested folders
- Switch between local environments with `{{variable}}` substitution
- Save response examples and compare later responses
- Run bounded JavaScript pre-request and test scripts
- Run exported collections in CI with the `900api` command
- Query GraphQL APIs and inspect schemas
- Connect to WebSocket and SSE endpoints with bounded local event history
- Send unary gRPC requests from raw protobuf bytes or the scalar field helper
- Run local mock endpoints bound to `127.0.0.1` by default
- Import Postman, OpenAPI, Swagger, cURL, and 900API collection data where supported by the relevant screen
- Export portable 900API JSON or OpenAPI 3.0.3 JSON
- Keep portable collection files in a Git repository without a hosted sync account

### What changed in 0.4.2

Large REST responses open faster and use less memory during search. The count covers the entire response, and matches are highlighted as you scroll. **Copy** and **Export** still use the original response. See the [performance check](docs/QUALITY_GATE.md#response-search) for the test case and its limits.

Search counts use the correct singular and plural forms in English, French and Spanish, even when you switch languages during a search.

### What changed in 0.4.1

Use the globe at the bottom of the sidebar to select English, Spanish, French, German, Japanese or Simplified Chinese. You can try the local example, save it to a collection and review shared-computer settings in your language. Your saved names stay as you entered them. Some advanced tools and technical errors still appear in English.

Switching tools or tabs cancels a pending Save dialog. Updating a saved request keeps it in its collection. To move it, drag the request onto another collection in **Collections**.

### What changed in 0.4.0

You can cancel a slow REST request, recover your work after a restart, or move saved work to another computer with a [workspace backup](#back-up-or-move-your-workspace). The desktop app adds [file uploads](#send-files-from-the-desktop) and [shared-computer mode](#use-a-shared-computer). See the [changelog](CHANGELOG.md) for all changes.

**Upgrading from 0.3.0?** Save important requests before quitting the old app. Open the new version under the same operating-system account and check the selected environment before sending. Regular mode now keeps unsaved REST tabs on disk. Use variables for credentials. Some fields will be blank after restart. On a shared computer, turn on shared-computer mode before entering sensitive data.

## Install

Download the latest published build for your operating system from [GitHub Releases](https://github.com/900Labs/900API/releases/latest). See the [installation guide](docs/INSTALL.md) for choosing, transferring and verifying a package. Release packages cover macOS arm64 and Intel DMGs, Linux AppImage, Debian, and RPM, plus Windows MSI and setup packages. Each completed release includes `SHA256SUMS.txt`.

On Windows x64, choose the installer ending in `-offline-setup.exe` if the computer cannot download Microsoft Edge WebView2. Download it once on a connected computer and copy it to the target computer. Choose the smaller setup EXE or MSI for a connected machine or one that already has WebView2.

Before publishing a new release, the workflow checks the expected packages and verifies the draft download against its generated checksums. Current-version macOS app archives may also be included. It also tests the assembled Windows offline setup on a fresh hosted machine. Upgrades and other platforms have separate smoke tests.

Release builds lack a verified publisher signature. Windows SmartScreen and macOS Gatekeeper may warn before opening them. macOS builds use an ad-hoc identity so downloaded test builds are not treated as damaged, but they are not Apple-notarized. See [Public Releases](docs/PUBLIC_RELEASE.md) for verification and platform notes.

### Build From Source

You need:

- Rustup, using the repository-pinned Rust 1.97.0 toolchain
- Node.js 22
- The [Tauri 2 system prerequisites](https://v2.tauri.app/start/prerequisites/) for your operating system

```bash
git clone https://github.com/900Labs/900API.git
cd 900API
npm ci
npm run tauri:dev
```

Build a desktop bundle:

```bash
npm run tauri:build
```

`npm run dev` opens the interface in a normal browser for layout work. Sending requests, local persistence, imports, exports, mocks, and Git operations require `npm run tauri:dev` or a built desktop app.

## Send Your First Request

### Try It Offline

The steps below use English labels. New local examples and their suggested collection names use the selected language.

1. Open **REST** in the desktop app and choose **Try offline**. In `v0.3.0`, the toolbar calls this **Try a local request**.
2. Select **Send**. The built-in example returns `200 OK` and a JSON body from your own computer.
3. Select **Save** and choose a collection. If this is your first collection, keep the suggested **Getting Started** name or enter your own, then select **Save** again.

You can reopen the saved example and send it again in the desktop app. The command-line runner requires a regular HTTP or HTTPS address.

### Send a Request to Your API

1. Open **REST** in the left navigation.
2. Choose `GET` and enter `https://httpbin.org/get`, or use an endpoint you control.
3. Add query parameters, headers, authentication, or an environment if needed.
4. Select **Send**.
5. Review the response status, time, headers, and body.
6. Select **Save** to add the request to a collection.

While a request is running, choose **Cancel** to stop waiting and send again. You can switch tabs while a request runs and return to the original tab to see its result.

In regular mode, 900API keeps open REST tabs when you switch tools or restart. Reopening the app never sends a request. Closing a modified tab asks whether to keep editing or discard the changes. If someone deletes the saved request while you edit it, select **Save** again to choose a collection for your copy.

For low-bandwidth use, choose a small endpoint for the first test. 900API does not contact a 900 Labs service during this flow.

### Send files from the desktop

1. Open a REST request and check its method and destination. Use an endpoint that accepts files.
2. In **Body**, choose **form-data** for a multipart request. Use **Add Field** for text and **Add file** for each attachment. Enter the field name your API expects next to each file. For a raw file body, choose **binary** and add one file.
3. Check the names and sizes, then choose **Send**. The app reads the file when you select it. Choose **Replace** if you edit the original on disk. Send becomes available when the picker finishes reading your selection. Cancelling a replacement keeps the previous file.

You can send up to eight multipart files or one binary file, with a combined limit of 16 MiB per request. Binary defaults to `application/octet-stream`. Set a different **Content-Type** header if your endpoint needs it. The app sets the multipart boundary automatically.

With **Follow redirects** enabled, a 307 or 308 to the same origin resends the same multipart body. The app can hold up to 32 MiB per encoded form and 64 MiB across simultaneous replays. Turn off redirects to stream the form directly. Uploads stop at redirects to other origins.

Uploads skip history. A restored or duplicated tab requires **Reattach** before sending. To save a reusable request or generate a snippet, remove file attachments and switch out of binary mode first. The CLI and portable collection format support text bodies only.

### Use a shared computer

Open **Settings → Shared-computer mode** before entering sensitive data. Select **Turn on shared-computer mode**, review what will be discarded, then choose **Turn on and reset**. You can also delete earlier history if it is yours to remove. The app reloads and shows a banner while the mode is on.

REST tabs, test edits and your environment selection stay in memory. New REST and GraphQL sends skip history and REST bypasses the cookie jar. **Saved collections, environments, regular-mode test suites and earlier history remain accessible to people using this account.** To remove a saved suite, switch to regular mode and delete it in Test Runner. Avoid saving credentials on a shared computer.

Before handing over the computer, choose **Clear session** in Settings. Confirm **Clear session and history** only if you intend to delete all request history. This cancels pending REST sends and Test Runner suites, discards queued tests, and removes temporary work, attachments and REST cookies. Live WebSocket and SSE connections close, mock servers stop and Git Sync forgets the folder approval. Shared-computer mode stays on if enabled. If cleanup reports a failure, retry before leaving. A request that already reached a server can still have effects there. Switching the mode off also resets the session.

If reset reports an error, retry before leaving the computer. The app keeps the current session private, but the next launch may use earlier settings if storage is unavailable.

From the welcome screen, the privacy link opens Settings. Review what stays on the computer before enabling shared-computer mode. Following the link alone leaves the mode unchanged.

## Collections, Environments, and Git

Expand a collection to load its requests. Use the command palette to find requests inside collapsed folders without opening each one.

Collections store reusable requests, scripts, request settings, and saved response examples in local SQLite. Environments store local values that can be referenced as `{{baseUrl}}`, `{{token}}`, or another key.

In **Git Sync**, choose a dedicated folder you control and review the trust prompt. Git can run programs configured by the repository or by your account. Approval lasts until a session reset or restart. Each export writes a new `900api.collection/v1` JSON snapshot and leaves earlier files in place. Importing a synced file writes the complete collection back into SQLite. Existing collections with the same portable ID are replaced in one database transaction, which keeps Git round trips predictable.

Collection files can contain credentials if you save literal authentication values. Use environment variables for secrets and review files before committing them.

### Import a Postman collection

Choose **File → Import collection** and open a Postman v2.1 JSON file from your home folder. If the file is on a USB drive, copy it into your home folder first. 900API creates a collection and puts collection variables in a separate local environment. Choose **Use environment** to activate it. The previous selection stays active until you switch. Saving edits to an automatically opened environment leaves **No environment** unchanged. If the selected environment is deleted, REST uses **No environment**.

Check the summary before sending. Basic, Bearer, and API key authentication can come from the collection, a folder, or the request. The closest setting wins, including an explicit **No Auth**. Folders are flattened. Check the named requests for missing authentication values or an invalid API key location. Choose Header or Query Param for any invalid key location before sending, saving or exporting. Also review warnings about unsupported authentication, scripts, examples, file fields, unsupported methods, or incomplete URLs and bodies.

### Back up or move your workspace

1. Save any drafts you want to move. Open **Settings → Backup and restore → Save backup**. Choose a new JSON filename in your home folder. Exports never replace an existing file.
2. Keep the file private. It contains collections and folders, saved requests with their scripts and settings, saved examples, and all environments. Credentials and environment values are stored in plain text.
3. To move to another computer, copy the file into that computer's home folder. In **Settings**, select **Choose backup to restore**, check the filename, then select **Restore copies** within five minutes. Choose the file again to retry or restore another copy.
4. Check the counts and select the intended environment before sending. Existing data stays in place. Restored top-level collections and environments with matching names get a `(restored)` suffix.

Backups exclude request history, open drafts, and app preferences. They are limited to 64 MiB. Use a collection export for Git or the CLI.

## CLI

Build the runner:

```bash
cargo build --release -p api900-cli
```

Run a collection exported by the desktop app:

```bash
./target/release/900api run ./my-collection.json
./target/release/900api run ./my-collection.json --environment ./environment.json --reporter junit
```

The runner limits expanded request fields to 32 MiB in total, expansion work to 160 MiB and decoded responses to 50 MiB. The runner resolves variables, sends request headers and parameters, supports portable request body modes and common authentication types, and executes saved scripts in the same bounded worker used by the desktop app. Reporter values are `console`, `json`, and `junit`. It exits with code `1` for HTTP failures, failed script assertions, script errors, or exceeded scripting limits. It exits with code `2` for malformed files, unknown reporters, invalid request configuration, and other runner input errors.

Export options:

```bash
./target/release/900api export ./my-collection.json --format postman --output postman.json
./target/release/900api export ./my-collection.json --format curl
./target/release/900api docs ./my-collection.json --format markdown --output API.md
```

Run generated cURL commands in a POSIX shell such as Bash or zsh. Review the destination and request data before running an export from a shared collection.

## Local Data and Privacy

The desktop app stores working data in its operating-system application data directory:

- `900api.db` for collections, requests, examples, environments, and history
- `sync-config.json` for Git Sync settings
- `plugins.json` for plugin manifest metadata
- `team-workspaces.json` for local workspace planning metadata

In regular mode, automatic REST draft and Test Runner copies omit recognized credential values. History keeps URL templates where possible and filters known credential fields. You may need to re-enter credentials after a restart. Request bodies, scripts, custom fields and old history can still contain secrets. Saved requests and exports can include literal credentials. It remembers the selected environment ID separately. Close sensitive tabs before leaving a shared computer. When draft storage is unavailable or full, save important edits to a collection before quitting.

Optional JSON state is written through a recoverable temporary-file flow. If an optional state file is malformed, 900API moves it to a timestamped `.corrupt-*` backup, starts with defaults, and logs the problem.

Read [Privacy Model](docs/PRIVACY_MODEL.md) and [Security Policy](SECURITY.md) before using production credentials.

## Contributing

Community contributions are welcome, including bug reports from less common operating systems, accessibility fixes, import compatibility, translations, tests, and documentation improvements.

Start with [CONTRIBUTING.md](CONTRIBUTING.md), [SUPPORT.md](SUPPORT.md), and the [Documentation Index](docs/README.md). All pull requests must pass:

```bash
./scripts/verify-local.sh
```

## License

900API is free software under the [MIT License](LICENSE). You may use, modify, and distribute it, including for commercial work.

## Security

Do not open a public issue for a vulnerability or exposed credential. Follow [SECURITY.md](SECURITY.md) and contact `security@900labs.com`.
