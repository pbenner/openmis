# Architecture, Configuration, and Path Contract

This contract refines NFR-001–NFR-004 and SC-017–SC-018 in [spec.md](../spec.md)
under [constitution v1.1.0](../../../.specify/memory/constitution.md). It specifies
required behavior. The implemented server settings and current verification scope are
documented in [server configuration](../../../docs/server-configuration.md); client,
storage publication and full relocation acceptance remain subsequent tasks.

## 1. Ownership and dependency boundaries

| Boundary | Responsibility | Prohibited dependency or behavior |
| --- | --- | --- |
| `domain` | Entities, policies, validation, narrow use-case interfaces | Database, filesystem, HTTP/UI implementations, environment reads, global service lookup |
| `contracts` | Wire types and serialization constraints | Deployment discovery, transport/storage implementations, independent business policy |
| `compatibility` | Versioned native SQL, history, file layout and behavior | UI dependencies, configuration discovery, assumed installation roots |
| `coordination` | Durable operations, transactions, recovery and publication | UI dependencies, transport routing, process-global configuration |
| `server` | Configuration loading, dependency assembly, HTTP/worker entry points | Domain policy duplicated in handlers or layout logic copied from adapters |
| `ui`, `desktop`, SDKs | Presentation, client transport and explicitly selected profiles | Direct native database access, server-only policy, compiled deployment endpoints |
| Project tools | Fixture/build/model preparation through explicit inputs | Assumed developer home, unreported environment dependencies, guessed native roots |

Compile-time dependencies MUST follow these boundaries. Domain interfaces may be
implemented by outer adapters; the domain MUST NOT import their implementations.
The server assembles concrete dependencies. Share configuration parsing/path rules where
they have the same owner and meaning; do not introduce a generic framework or move
infrastructure into the domain solely for reuse. Each significant module has a documented
responsibility, public interface, and reason for its dependencies.

## 2. Configuration resolution

Server and worker settings MUST have one typed definition and one validation path.
Their precedence, from highest to lowest, is explicit command-line options, documented
`OPENMIS_*` environment overrides, the selected configuration file, then documented
portable defaults. Every setting documents its type, source names, default or required
status, sensitivity and path base. Reject unknown keys and malformed provided values;
an invalid override MUST NOT silently fall back to a lower-priority source.

The entry point selects the file and resolves configuration once before accepting work.
A relative configuration-file argument is resolved once at that boundary. Paths within
the configuration, including relative environment/option overrides of those path settings,
are relative to the selected file's directory. Without a file, relative root settings
require an explicitly supplied absolute base directory; otherwise reject them. Never
search arbitrary working-directory ancestors for an application configuration file.

Validated settings are immutable for the running process and injected through
constructors. Core libraries MUST NOT read environment variables or change the process
working directory behind callers' backs. SDK constructors take the server URL and options
explicitly; opt-in loaders may construct those options through the same documented rules.
Two clients in one process MUST retain independent endpoints and settings. Browser
deployment configuration uses runtime bootstrap/same-origin discovery; the desktop uses
selected server profiles. Neither requires recompilation to change the server location.

Defaults may cover portable limits and opt-in local development examples. Required native
storage roots, production endpoints and credentials have no guessed fallback. Credentials
come from configured secret sources and MUST NOT be included in logs, checked-in examples,
or effective-configuration diagnostics. Error messages name the setting and source, not
its secret value. Settings that affect storage or writer ownership change only through
the documented stop/reconfigure/start and handover procedure; implicit hot reload is
outside this feature.

Worker queue controls use the same precedence and validation rules. Portable defaults
are `worker.max_pending_jobs=1024`, `max_running_jobs=64` across the installation,
`max_concurrent_jobs=8` per process, `lease_seconds=30`,
`heartbeat_interval_seconds=10`, `poll_interval_ms=100`, `max_job_seconds=300` and
`shutdown_grace_seconds=30`. Heartbeats must fit at least three times inside a lease.
Queue request bytes use `http.max_request_bytes`; all active/queued limits are positive.
Worker dispatch allows at most 64 local slots. API replicas enqueue validated wire input
without native mutation credentials. A queued admission request is not an accepted
operation and cannot itself justify HTTP 202. Only the worker's durable operation link
does that. Expired claims require verified physical fencing before takeover; neither
configuration nor a timeout can replace that proof. Native handlers stay unregistered
until their corresponding compatibility gates pass.

Browser resources use `resources.static_assets_root` (optional filesystem path, with
the normal configuration-file base). When set, startup requires the complete read-only
UI package and rejects missing, oversized or linked files. The same package accepts
`resources.api_base` (string, default `/api/v1/`), `resources.login_redirect_path`
(same-origin path, default `/login/callback`) and `resources.allow_loopback_http`
(boolean, default false) at runtime. Environment names are the corresponding uppercase
`OPENMIS_RESOURCES_*` names; CLI `--set` uses the dotted names. These settings contain
no credentials. Absolute API URLs must use HTTPS, except explicit loopback development;
the browser transport requires the configured API to share its page origin. Native
desktop profiles use their own injected transport. OIDC provider redirects must match
the selected public origin and login callback path. With no assets root, the executable
remains an API service and does not discover a UI directory from its working directory.


## 3. Resource locations and path handling

Configuration MUST distinguish native committed storage roots from OpenMIS-owned state,
staging, cache, temporary files, logs when file logging is enabled, and external resource
directories. Desktop preferences/cache use platform directory APIs with documented
override options. Packaged assets are embedded or discovered using package/resource APIs;
they MUST NOT depend on a build-time checkout path or writable executable directory.
Project tools may locate their checkout from the script/executable location and must
provide explicit overrides for input, output and scratch roots. Document their checkout
requirement separately from installed applications.

Use Rust path types and Python path APIs, not path-string concatenation or shell command
construction. Logical API file names and native relative layout rules are distinct from
physical roots; adapters resolve them against supplied roots. Validate containment and
relevant symbolic-link targets for untrusted relative names so they cannot escape an
authorized root. Preserve legitimate native share/mount mappings verified in the fixture.
Detect unsafe overlaps between committed storage and OpenMIS-owned writable directories.

Validate required locations, access permissions and ownership before admitting work.
Missing native roots MUST be reported, not automatically created or replaced with a
temporary/default tree. Creation is limited to explicitly configured OpenMIS-owned
directories after validation. A read-only native inspection must not probe permissions
by writing research data. Valid settings never override the existing writer-fencing rules.

Named API routes, file-format markers, verified native relative subpaths and immutable
reference digests may be constants. Each has an owner and rationale/evidence; deployment
addresses and absolute native roots do not become constants merely by giving them names.
Any required absolute reference already stored by openBIS is preserved and interpreted
by the adapter. This contract does not authorize relocating native content or rewriting
stored references to make a portability test pass.

The pinned BAM exporter's exclusion of paths with a `tmp` component is a documented
upstream limitation. The preparation adapter MUST validate an explicitly selected export
workspace and explain a conflict; it MUST NOT embed a developer path, silently skip
definitions, or impose that restriction on unrelated OpenMIS components.

## 4. Required evidence

| Case | Required observable result |
| --- | --- |
| Q01 Precedence and bases | Options/environment/file/default conflicts resolve as documented; invalid overrides fail; changing the working directory leaves configured resources unchanged. |
| Q02 Invalid configuration | Unknown keys, missing required values, malformed endpoints, missing/unreadable roots, unwritable required owned roots and unsafe overlaps fail explicitly before admission; secrets remain redacted and research data unchanged. |
| Q03 Deployment portability | Identical built artifacts run on two isolated installations with different configured roots/endpoints; include spaces and non-ASCII characters, an unrelated working directory and read-only application files. Native roots are inventoried separately in each installation. |
| Q04 Packaged resources and clients | Browser runtime configuration, packaged desktop assets/profiles and installed Python/Rust clients work without their source checkout; endpoints and supported directory overrides need no rebuild. |
| Q05 Instance isolation | Independently configured components/SDK clients coexist without global configuration leaking endpoints, roots or credentials between them. |
| Q06 Safe paths and legacy preservation | Absolute/parent traversal and escaping links in untrusted names cannot escape authorized roots; valid native layouts, stored references and file bytes retain round-trip compatibility. |
| Q07 Architecture | Dependency checks reject forbidden cross-layer imports; review confirms explicit dependency assembly and no duplicated authoritative policy or hidden environment/filesystem access in domain rules. |
| Q08 Constants and tooling | Source checks/review account for flagged machine paths and deployment constants; tools use explicit/derived roots. The BAM export limitation is isolated and fails with a corrective diagnostic. |

Register relevant Rust/Python tests with the existing runners and invoke architecture
checks through the same required local/CI check command. Scan first-party maintained
code/configuration; exclude downloaded upstream references, generated artifacts and
dependency caches. Review allowed protocol/layout/default constants with precise rationale;
do not blanket-exclude application modules. A path scan does not replace Q01–Q06.

T013 defines configuration/boundary tests before T017 implements loading and paths;
T015 supplies automated boundary checks. T032 records foundational results. Client/tool
tasks add their relevant cases, and T149 runs the full matrix. T148/T150 aggregate
Q01–Q08 with fixture identities, selected bases/roots, redacted configuration sources,
observations and limitations. Missing cases remain unrun or failed, never implied by
the setup smoke builds.
