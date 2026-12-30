# SDK implementation and local verification

The Rust SDK exposes all 96 public `operationId` names on `openmis_client::Client`.
Enable the optional `blocking` Cargo feature for `openmis_client::blocking::Client`.
Both surfaces use the shared contract DTOs and the same pooled Reqwest transport,
capability negotiation, structured errors, conditional headers and retry policy.

Construct each client with an explicit `/api/v1/` endpoint and `ClientOptions`.
Configuration is per client; the SDK reads no environment variables. HTTPS is the
default requirement. HTTP requires the explicit loopback development option.
`with_transport` accepts a caller-created Reqwest client; its TLS, proxy and
redirect policy belongs to the caller. The default transport disables proxies
and redirects. Tokens are omitted from debug output and marked sensitive in headers.

Use the async client on Tokio runtime threads. Blocking construction and calls
reject any entered Tokio runtime, including Tokio's blocking pool; use an ordinary
thread when integrating blocking-only code. The blocking client owns a runtime.
An owned download reader retains that runtime after the client is dropped.

Automatic retries are bounded by attempt count and a total time budget. Reads,
explicitly keyed mutations and indexed chunk writes are replayable; authentication
requests are not replayed automatically. Retries retain the exact encoded body,
key and precondition. A transport timeout does not cancel server work. Download
body failures are returned to the caller, which must explicitly resume by range.
The low-level chunk upload buffers one chunk of at most 8 MiB for exact replay.
The download adapter bounds individual accepted HTTP chunks at 8 MiB and validates
content length/ranges. These bounds are not total process-memory measurements.

`percent-encoding` encodes path segments independently, preserving IDs containing
slashes and Unicode. Tokio supplies timers, connection IO and the optional owned
blocking runtime. Reqwest provides pooling and transport; shared contract types
provide validation. No SDK code performs database or native-domain operations.

Regenerate Rust wrappers with `uv run --frozen python tools/generate_sdk_operations.py`,
then `cargo fmt --all`. Verify with
`cargo test --locked -p openmis-client --all-features --test sdk-contract`.
These local HTTP-peer tests validate SDK boundaries. Installed-package qualification
is recorded below; native four-client parity and release support have separate gates.

The Python package exposes matching `Client` and `AsyncClient` methods, typed
models and `py.typed`. Models are frozen dataclasses; optional fields use `UNSET`
and nullable fields retain `None`. Exact JSON numbers use `int` and `Decimal`.
JSON properties remain contract-defined strings. Duplicate keys and nonfinite
JSON constants are rejected. The packaged JSON Schema catalog resolves offline
through `importlib.resources`; no checkout or launch directory is required.
`jsonschema[format]` validates the same structural contracts as Rust, with the
shared prose-level wire invariants applied at the boundary. Domain authorization
and native validation remain server responsibilities.

Python constructors accept `ClientOptions` and an optional HTTPX transport.
Clients own their connection pool; close them using `with` or `async with`.
Transport injection is explicit. Environment proxies and redirects are disabled.
Use bearer authentication for SDK sessions. Capability negotiation runs before
protected operations and after session issuance/rotation. A continuing login
challenge is returned to the caller. Failed version renegotiation clears the
previous capability cache. Server authorization remains authoritative.

Regenerate Python models and operation wrappers using
`uv run --frozen python tools/generate_python_models.py` and
`uv run --frozen python tools/generate_python_operations.py`, then run
`uv run --frozen ruff check --fix python/openmis/src` and
`uv run --frozen ruff format python/openmis/src`. The generated schema files must
remain byte-identical to the authoritative contracts. Validate with `make check`.

`helpers` provides validated typed filter composition, bounded page iteration and
explicit `wait_operation` methods. Iterators retain one page and track at most the
configured page budget; a repeated cursor, changed index generation, oversized
page or unavailable index is an error. Capture fixed filters in the page callback.
Pass Python filter models through `list_entities(..., filters=condition)`; JSON query
parameters are encoded using their declared contract schema, preserving exact values.
Waiting returns the discriminated result or a typed `ResultPruned`, failure,
cancellation or timeout. Cancellation is a separate `cancel_operation` or
`cancel_transfer` request requiring the caller's key and strong precondition;
waiting and dropping a stream never send cancellation implicitly.

Rust `transfers` and Python `transfers` provide upload and resume helpers for all
four client surfaces. Supply file readers, sizes, logical paths, file keys and
separate creation/finalization idempotency keys. Resume reopens each reader at
byte zero, verifies the server's contiguous chunk map, hashes each bounded chunk
and skips only matching received receipts. Changed bytes fail with a typed
checksum error. Empty files have zero chunks and a complete-file checksum; an
empty manifest is rejected. Finalization waits for durable commitment and returns
the published resource identities. Cancelled, expired, failed or already-publishing
transfers cannot be resumed as new uploads. Poll an existing publication instead.
The caller retains transfer/operation IDs and keys across interruptions.

`TransferOptions` bounds resume metadata (100,000 receipts by default) and polling.
File payloads are processed in chunks of at most 8 MiB; encoding/replay and Python
buffer conversion can retain multiple bounded chunk allocations. This is not a
claim of an 8 MiB process-memory ceiling. `sha2` in Rust and Python's `hashlib`
compute the protocol-required SHA-256 integrity checksums. Native 10 GiB SDK
transfer and process-memory qualification remain the later acceptance tasks.

Versioned public references are generated in `docs/api/python.md` and `docs/api/rust.md`
from the exact package manifests, typed operation signatures and OpenAPI catalog.
`tools/generate_sdk_reference.py --check` is part of `make check`. The executable
`examples/python/workflows.py` and Rust `workflows` example demonstrate all four
surfaces; see `examples/README.md` for explicit inputs and configuration. Example
branches execute against a local HTTP peer in the normal test suite, including
streaming, polling, conditional requests, failures and alternate working directories.
This local example evidence is separate from native SDK parity and package support.

The Rust contract crate now embeds generated schema resources from its own package.
`generate_wire_types.py --check` verifies byte identity with the authoritative catalog.
Local wheel/crate construction and installed, read-only, checkout-hidden qualification
are documented in `docs/sdk-packages.md`; actual versions and test results are recorded
in `artifacts/acceptance/sdk-packages.json`. T139's corrected Python query serialization
is requalified in `artifacts/acceptance/sdk-packages-t139.json` against fresh archives.
Native parity remains a separate gate.

The [native conformance guide](sdk-conformance.md) describes the installed typed
driver, explicit fixture preparation, registered external tests and acceptance
collector. It distinguishes real native workflows, controlled protocol faults and
synthetic mapping checks. Complete parity requires every operation, G01–G14, client
boundary checks, native readback and clean physical handback on all four surfaces.
