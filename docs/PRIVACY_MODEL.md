# Privacy Model

900API does not require an account and does not contain telemetry, advertising, hosted sync, remote logging, crash reporting, or an automatic update service.

## Data Kept on the Device

The desktop app keeps working data in its operating-system application data directory:

- SQLite database with collections, saved requests, response examples, environments, request history, and settings
- Git Sync configuration
- plugin manifest metadata
- local workspace planning metadata

In regular mode the WebView stores open REST tabs on this device. These drafts include literal request values, authentication fields, and scripts in plain text, even before you save a request. They exclude response data and in-flight work. The app remembers the selected environment ID separately. Close sensitive tabs before leaving a shared computer. A storage warning means recent edits may be unavailable on restart. If a failed write cannot invalidate the previous recovery copy, that older copy may remain on disk.

Optional JSON state uses recoverable file writes. A malformed optional file is preserved as a timestamped corrupt backup and the app continues with defaults.

The app can keep HTTP cookies locally when a request explicitly enables the cookie jar. Cookie persistence is off by default.

### Shared-computer mode

Enable this mode in **Settings** before starting sensitive work. The preference remains on across launches. The app skips REST draft recovery and new REST and GraphQL history, keeps test edits and the selected environment in memory, and bypasses the REST cookie jar. A confirmed mode change reloads the interface and discards current edits. Earlier history is retained unless you choose to remove it.

**Clear session and history** cancels pending REST work and active Test Runner suites, discards queued tests, stops session WebSocket and SSE connections and mock servers, clears file selections and REST cookies, deletes local request history and resets the interface. A server may still process a request it has received. It preserves saved workspace records, regular-mode test suites, preferences and exported files. This is application cleanup. It does not erase operating-system records, the clipboard, remote server logs or files outside the app. People sharing the same operating-system account can still open saved data.

A confirmed reset removes recovery data before storing the mode preference so a full store can make room. It attempts native cleanup even if the WebView cannot write preferences. If an error appears, the current session stays private. Retry before handing over the computer because some data or preferences may remain on disk.

### Desktop file uploads

The native picker reads the chosen file into memory at selection time. Binary requests send the bytes to the chosen API. Multipart requests send the basename and field name as well. A restored draft can retain the field name, with no selected file, path, token or bytes. Upload sends skip request history. Remove an attachment, close its tab, clear the session or quit to release the selection. A server may echo uploaded content in its response, so review examples before saving them.

## Data That Can Leave the Device

Data leaves the device only through an action the user initiates or configures:

- sending REST, GraphQL, WebSocket, SSE, or gRPC traffic to a chosen endpoint
- exposing a mock server to the LAN after changing the default bind setting
- exporting a collection, environment, response, documentation file, or other local content
- committing or pushing collection files through a configured Git repository
- using a configured HTTP proxy

Git Sync requires a fresh directory trust confirmation each app session. Git can use configured helpers and remotes in the trusted environment, so review the repository and Git configuration before trusting it.

900API sends request data directly from the local Rust process. It does not proxy requests through 900 Labs infrastructure.

The built-in REST example stays on the device. It uses a temporary listener on `127.0.0.1` and sends a fixed request without credentials, cookies, or a proxy.

## Credentials

Literal API keys, tokens, passwords and private URLs can be stored in local requests, environments, older history, exported collections, generated snippets and documentation. Current history filters known credential fields and sensitive names, but request bodies and unrecognized fields can still contain secrets. Replay may need credentials to be entered again. 900API does not claim to be a secret manager.

For repositories and shared exports:

- reference environment variables such as `{{token}}` instead of storing literal values
- review exported JSON, cURL, generated code, and documentation before sharing
- keep private environment files outside version control
- remove sensitive history entries when they are no longer needed

**Workspace backups are private files.** They include every environment value, even when requests use variable references. They also include saved examples and scripts. Keep the JSON outside version control and shared folders. Backup export creates a new file without overwriting an existing file. Restore adds copies and leaves existing records in place. Postman import can also add literal credentials to a local environment or saved request.

## Runtime Resources

The application bundles its interface resources. It does not load remote fonts, scripts, stylesheets, or analytics resources into the WebView.

## Verification

Run:

```bash
./scripts/verify-public-release.sh
```

The gate scans every tracked regular file and every untracked, nonignored regular file, regardless of its name or extension. This includes environment files, key files, text files, extensionless files, source, configuration, scripts, public documentation, and GitHub templates. Binary detection skips non-text payloads. The gate checks text files for known credential formats, likely assigned credentials, personal local paths, unintended email addresses, telemetry dependencies, and em dashes. Scanner or file-enumeration errors fail the gate. Failure output gives the rule without exposing matched values. The disposable self-test covers representative file types and scanner failures. Review files and repository metadata before publication.

The gate checks file content only. It does not inspect commit authors, committer identities, commit messages, branch names, tag annotations, remotes, or earlier Git history. Publication owners must review that metadata separately. The release preparation process does not rewrite Git history automatically.
