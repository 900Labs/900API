# Roadmap

This roadmap describes product direction, not a delivery promise. New work must preserve local-first operation, low-bandwidth usability, and support for older hardware.

## Available in 0.3.0

- REST workbench with tabs, collections, nested folders, environments, history, request settings, scripts, response search, and saved examples
- JSON, raw text, text-only multipart fields, and URL-encoded request bodies
- GraphQL requests, variables, introspection, query assistance, and schema exploration
- WebSocket and SSE clients with visible errors and bounded event history
- Unary gRPC over h2c or TLS with raw protobuf bytes and scalar field assistance
- Local mock server with loopback defaults
- Postman, OpenAPI, Swagger, cURL, and portable 900API import paths where documented
- Portable collection export, Git Sync round trips, and OpenAPI export
- Headless CLI collection runs with bounded saved scripts and console, JSON, or JUnit reporting
- Local API documentation generation
- Plugin manifest metadata and local workspace planning records
- Canonical, version-checked release packages for macOS arm64 and Intel, Linux, and Windows before checksum publication

## Changes in 0.4.0

- REST cancellation, delayed responses isolated by tab, draft recovery, and a localized welcome screen
- Postman collection variables, inherited authentication, and import warnings
- Private workspace backups with restore as copies
- On-demand collection reads and request summaries for command search
- Shared-computer mode and confirmed session cleanup
- Session-only multipart file attachments and binary file bodies in desktop REST requests
- Windows x64 installer with WebView2 included, tested on a fresh Windows Server 2022 runner with external internet access blocked

## Changes in 0.4.1

- A language selector that fits the minimum 900 × 600 window and a keyboard-accessible save dialog that cancels on navigation
- Six-language coverage for the first offline request, main REST controls, collection tree, workspace menus and privacy settings
- An offline request preview, a shortcut to privacy settings and clearer keyboard focus
- [Installation guidance](INSTALL.md) for connected and offline computers, including download sizes and checksum verification

## Changes in 0.4.2

- Faster display and search of large REST responses, with a [repeatable browser check](QUALITY_GATE.md#response-search) for 10,000 matches
- Lower memory use during searches, comparisons and CLI runs without response scripts
- Correct singular and plural search labels in English, French and Spanish

## Near-Term Work

- Signed and notarized release artifacts when project signing infrastructure is available
- Extend automated install and upgrade checks beyond the existing Windows offline test
- More frontend component and desktop IPC integration tests
- Better import diagnostics for partially compatible OpenAPI documents
- Data-driven CLI runs and request chaining
- Streaming views for very large payloads within the existing decoded response limit
- Full gRPC descriptors, server reflection, and streaming methods
- Accessibility testing across keyboard, screen reader, contrast, and localization paths

## Later Exploration

- File change review and conflict assistance for Git Sync
- More import and export adapters through reviewed local plugins
- Additional translations maintained by native speakers
- Optional workspace bundles for sharing templates without accounts or live collaboration

## Current Boundaries

- No hosted account, cloud workspace, or live multi-user collaboration
- No executable third-party plugin hooks
- No binary request body or multipart file-part persistence
- No automatic OAuth login flow
- No gRPC streaming or server reflection
- No automatic application update service
