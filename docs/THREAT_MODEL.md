# Threat Model

## Protected Assets

- collections, environments, scripts, history, response examples, and workspace metadata
- literal API keys, tokens, passwords, private URLs, and response bodies stored by the user
- exported files and configured Git repositories
- network traffic sent to target APIs, proxies, Git remotes, and local mock clients

## Trust Boundaries

The Svelte interface is not trusted to perform privileged work directly. Filesystem, database, network, script, mock-server, and Git operations cross the Tauri command boundary into Rust.

The user controls target URLs, request data, imports, scripts, export destinations, proxy settings, mock-server exposure, and Git repository configuration. Target APIs, imported files, API responses, and Git remotes are untrusted inputs.

## Main Threats and Controls

### Script access to the machine

Imported or saved scripts could try to read files, start network requests, or interfere with the interface. The desktop and CLI use a separate QuickJS worker process. The context exposes response values, logging, and assertions and has no filesystem, network, DOM, process, or module API. The worker bounds script input, engine heap and stack, and captured output. The parent terminates overdue workers.

The limits do not make arbitrary scripts harmless. Users should review scripts before importing a collection.

### Malicious API responses

Response text and structured views do not execute scripts. Optional HTML preview uses an iframe with an empty `sandbox` attribute. The application content security policy limits script and resource sources. Generated HTML documentation escapes user-controlled collection and request content.

Desktop and CLI HTTP response bodies are limited to 50 MiB after decoding. SSE buffers and individual events are limited to 1 MiB. Variable expansion has output and work limits. Large or endless responses can still consume resources up to these limits and streaming large-body views remain roadmap work.

### Malicious imports

Importers parse data into typed structures. Portable collection imports validate schema, HTTP methods, and body types before a database transaction. Legacy structured fields are parsed as JSON rather than concatenated into commands. Imported scripts remain inert until the user runs the request or suite.

Workspace restore limits file size, record count, and nesting. It validates IDs, ownership, and embedded fields before inserting copies in a transaction. Select only trusted backup files and review saved scripts, URLs, and authentication before sending. Postman import skips external scripts and reports unsupported content.

### Desktop file selection

A saved or imported request cannot supply a path for the upload command. The user selects a regular file in a native dialog. A bounded in-memory snapshot has a random token and is released on removal or session reset. The client limits file count and total bytes, rejects stale tokens, controls multipart framing and prevents cross-origin upload redirects. A multipart 307 or 308 can resend a file to another path on the same origin if redirects are enabled. Review destinations before sending. Neither cancellation nor local cleanup can recall bytes a server already received.

### Shared computers

Shared mode limits automatic retention. A session reset drops attachment references, replaces the cookie jar, cancels active and queued Test Runner work and stops session WebSocket and SSE connections and mock servers. An incomplete reset displays an error and stays private for the current session. Retry before leaving a shared device. A generation check prevents earlier network replies from adding history after cleanup. Saved credentials, old history retained by choice, exported files and other account data can still be accessible to the next user. Separate operating-system accounts provide stronger separation.

### Credential disclosure

Literal credentials can appear in SQLite, WebView draft storage, workspace backups, older history, collection exports, environment files, generated cURL or source snippets, documentation and Git commits. Current history filters known credential fields and names, but it does not identify every secret in a request body or unusual field. 900API does not encrypt these fields or act as a secret manager.

Documentation directs users to use variable references, keep private environment files outside Git, and review every export. The repository privacy gate protects project source, not a user's exported collection.

### Optional-state corruption

Interrupted writes could damage Git settings, plugin metadata, or workspace plans. These files use a recoverable temporary-file flow. Malformed state is preserved as a timestamped corrupt backup and defaults are loaded. SQLite uses WAL mode and transactions for collection replacement.

Draft recovery reads only recognized editor fields and skips invalid tabs with a warning. A full or unavailable WebView store can prevent recovery of recent edits. A workspace backup excludes unsaved drafts. Export syncs a temporary sibling and publishes a new file without replacing an existing destination. If a failed draft write cannot invalidate the older recovery copy, that copy may remain and the interface warns the user.

### Mock server exposure

Mock servers bind to `127.0.0.1` and do not enable permissive CORS by default. LAN binding and permissive CORS require explicit settings. A user who enables LAN exposure is responsible for local network trust and firewall rules.

### Git command execution

Git Sync requires a native selection and confirmation of a dedicated directory for the current session. A stored path alone does not grant trust on a later launch. Commit selects matching collection snapshots in that directory, and pull or push can contact configured remotes. Git may also use configured helpers and other Git configuration. The app disables Git hooks and filesystem monitoring and limits the Git process to 30 seconds. A configured helper can outlive that process. The confirmation does not sandbox Git or protect against another process changing the repository during an operation. Users should review the repository, configuration and status before trusting or committing.

### Transport configuration

HTTPS certificate verification is enabled by default. Users can disable it or configure a proxy per request, which changes the trust boundary. The interface exposes these choices in request settings.

### Supply chain

Cargo and npm dependencies are locked. CI runs npm and Rust dependency audits, but automated advisories are not complete protection. Release review includes lockfile changes, action versions, generated bundles, and known transitive warnings.

## Out of Scope

- protection from an attacker who already controls the user's operating-system account
- security of target APIs and Git providers
- encrypted storage or enterprise secret management
- code signing guarantees for unsigned initial release artifacts
- preventing a user from intentionally sending data to a configured endpoint or remote
