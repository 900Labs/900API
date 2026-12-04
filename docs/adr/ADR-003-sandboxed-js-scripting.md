# ADR-003: Sandboxed JS Scripting

## Date
2026-06-29

## Status
Accepted and amended on 2026-12-04

## Context

Pre-request scripts and test assertions need a JavaScript runtime. The project does not promise Postman script API compatibility.

1. **WebView JS engine**  -  Run scripts in the Svelte frontend's JS context. Risk: scripts can access the DOM, make fetch calls, and interfere with the app.
2. **`boa_engine`**  -  Pure Rust JS engine. A newly created context has no application filesystem, network, or DOM bindings unless the host adds them.
3. **`deno_core`**  -  V8-based, fast, but heavier. Can be configured with no permissions but adds binary size.

## Decision

The original implementation selected Boa. The amended design uses a QuickJS worker process for each nonempty pre-request or test script. `api900-core` owns the worker so desktop and CLI share the same limits and script API. Each application starts its own executable in worker mode and exchanges bounded input and output over pipes.

The sandbox exposes response data and synchronous test helpers.

- `api900.response.status` contains the response status.
- `api900.response.body` contains the response body string.
- `api900.response.headers` contains the response headers as a JSON string.
- `console.log`, `console.info`, `console.warn`, and `console.error` capture log messages.
- `test(name, condition)` records the result of a boolean or synchronous callback.

Scripts have no application APIs for filesystem, network, DOM, module loading, or process management. The worker bounds script source, response data supplied to the script, QuickJS heap and stack, and captured results. The engine can interrupt long scripts, and the parent terminates a worker that exceeds its deadline.

## Consequences

- Saved scripts use 900API's own API. Callback assertions run synchronously.
- Failing assertions, script errors, and exhausted budgets fail request tests visibly.
- The bundled engine keeps scripting independent of the desktop WebView and of externally installed runtimes.
