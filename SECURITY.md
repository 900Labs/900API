# Security Policy

## Supported Versions

Security fixes are applied to the latest public release and the current `main` branch. Older binaries may not receive patches.

## Report a Vulnerability

Do not open a public GitHub issue for a vulnerability, exposed credential, or private endpoint.

Email `security@900labs.com` with:

- affected version and operating system
- a clear description of the issue
- minimal reproduction steps or a proof of concept
- expected impact
- any suggested mitigation

Avoid sending real customer data, production credentials, or unrelated personal information. The maintainers will confirm receipt and coordinate disclosure based on severity and release availability.

## Security Boundaries

- API traffic goes directly from the local process to endpoints configured by the user.
- The app has no hosted account service, telemetry, remote logging, or automatic crash reporting.
- Pre-request and test scripts run in a bounded QuickJS worker without filesystem, network, DOM, process, or module APIs.
- Built-in HTTP transports stop cross-origin redirects for requests carrying credentials or custom request data and stop HTTPS-to-HTTP redirects.
- Mock servers bind to `127.0.0.1` by default. LAN binding and permissive CORS require explicit settings.
- HTTPS certificate verification is enabled by default but can be disabled per request.
- Generated HTML documentation escapes user-controlled content.
- Portable collection files can contain credentials if users save literal values. They are not encrypted secret containers.
- Git Sync requires directory selection and trust confirmation each app session. Git can use configured hooks, helpers and remotes, so review the repository and Git configuration before trusting it.

See [Threat Model](docs/THREAT_MODEL.md) and [Privacy Model](docs/PRIVACY_MODEL.md) for more detail.
