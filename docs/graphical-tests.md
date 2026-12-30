# Graphical test runner

`xtask test-ui` drives the same workflow functions through Playwright or the
packaged Linux application using WebKitGTK WebDriver. Both clients use the same
built WASM assets and the real service attached to a disposable, physically
fenced openBIS fixture. Fixture-issued sessions isolate workflow tests from the
separate authentication-protocol tests. Workflow responses are original service
responses. The unsupported-version negative test explicitly replaces only a
successful capabilities response's `api_version` with an unsupported value. It
records both response hashes and labels the injected response as negative-test
evidence; it is not evidence that an actual released server advertises that
version. Authentication errors and other routes are never rewritten. Session
expiration and revocation use actual persisted, server-issued sessions.

Select private fixture settings with an absolute path:

```sh
cargo run --locked -p xtask -- test-ui --client browser --suite core \
  --environment chromium-linux --case catalog-processes --settings "$GRAPHICAL_SETTINGS"
cargo run --locked -p xtask -- test-ui --client desktop --suite core \
  --environment ubuntu-24.04-x11-deb --case catalog-processes --settings "$GRAPHICAL_SETTINGS"
```

`OPENMIS_DESKTOP_SETTINGS` is the optional command-line loader alternative to
`--settings`. `--report` selects a fresh absolute report path. The default report
is `case.json` under a fresh directory in the configured evidence root.
`OPENMIS_SCENARIO_RUN_ID` can provide an explicit, unique evidence-directory name.

The private settings format is `openmis.graphical-fixture/1`, with `fixture_only`
set to `true`. It contains:

- `python`: absolute interpreter path with the locked project dependencies.
- `fixture_settings`: the isolated native file/collaboration fixture settings,
  including its immutable worker, compatibility profile, native patch evidence,
  supplied catalogs and controlled source-review authorities.
- `environment_manifest`: the absolute path to
  `fixtures/manifests/client-environments.json`.
- `browser_environment` and `desktop_environment`: default manifest identities.
- `ui` and `evidence_root`: absolute shared UI bundle and private evidence paths.
- `browser_cache`, `browser_library_path`, and optional
  `browser_extra_environment`: explicit Playwright/runtime inputs. Additional
  browser environment keys are limited to `FONTCONFIG_FILE`, `LANG` and `LC_ALL`.
- `native`: the package receipt, pinned driver executable and original driver
  `.deb`, private Secret Service executables, library path, optional NSS wrapper,
  display command and optional process-isolation command prefix.

The native object uses `package_manifest`, `webdriver`, `webdriver_archive`,
`keyring_daemon`, `secret_tool`, `dbus_daemon`, `gdbus`, `library_path`, optional
`nss_wrapper`, optional `environment`, optional `webdriver_library_path`, and
`display`. The driver library path may use `{application}` to reference the
extracted package; it applies only to the driver/application launch. The display object contains
a command argument array and, for X11, an explicit `xauth` executable. It receives
`{root}`, `{runtime}`, `{display}` and `{authority}` placeholders. No shell is
used to expand command arrays. X11 authorization is private to the test process;
Wayland uses its private runtime directory.

An optional absolute `session_parent` permits short Unix socket paths when the
evidence path is long. Each invocation creates a new private child directory and
records its location under `native-client/session-location.json`. An optional
`command_prefix` receives `{root}`, `{runtime}`, `{session}` and `{application}`;
it must preserve access to the selected display and private credential service.
The application directory is made read-only; preferences and caches are separate.
The runner refuses a WebKit sandbox-disable environment setting.

Native chooser automation requires explicit `dialog_python` (a system interpreter
with GI) and `dialog_typelibs` (the AT-SPI typelib directory). The supplied
`GSETTINGS_SCHEMA_DIR` must contain compiled schemas. The private D-Bus session
receives the owned display environment before accessibility services start.
AT-SPI operates only the attested application process's actual GTK controls;
selected absolute paths never enter the webview bridge. Metadata exports use the
same approved destination mechanism as native downloads.

The `packaged-relocation` case requires `native.relocation_parent` outside the
checkout and `native.relocation_runtime_roots` naming the cached runtime
directories that remain accessible. It creates a private application directory
there, hides the checkout with a private mount, and binds only the selected
runtime and fixture resources back into that namespace. The actual application
must see no repository source directories, have an effectively read-only
application mount, and run from an unrelated directory. The test compares package
content hashes before and after the workflow. It first displays sign-in, then
creates a fresh profile through the UI and installs an issued test session into
the private credential service; authentication-provider qualification is separate.
The helper's `client_root`, `probe_prefix` and `seed_initial_session` settings are
fixture controls, not application configuration.
Relocation preserves an explicitly separate host `probe_prefix`; an AppImage's
bundled driver libraries must not replace the distribution prerequisite probe.
Display namespaces also need a writable temporary mount to create their owned
directories when the application is relocated outside the checkout.

The runner separately measures the host libraries and the exact libraries mapped
by the owned packaged application process. It hashes the mapped files and reads
their version functions. AppImage entries pin their bundled application runtime
and matching WebDriver separately from the host runtime.

A complete distribution filesystem can be selected through the explicit mount
namespace prefix. `probe_python` selects its interpreter; `runtime_probe_prefix`
selects the environment used to load the attested libraries. The parent reads the
application's actual mappings and hashes their files. The namespace helper must
match those hashes both before and after querying the version functions. It does
not substitute its own system libraries for the application's files. Prefixes
set the guest loader environment inside the namespace, so the host launcher does
not load another distribution's libc. Runtime receipts also record the kernel;
distribution namespaces share the host kernel and are not separate guest-kernel
or hardware qualification.

The current X11 matrix enables GLX with Mesa software rendering. Disabling GLX
reproduced a WebKitGTK screenshot stall on Debian 12; enabling it passed repeated
snapshots and the real relocation workflow with the same application package.
This configuration does not qualify hardware graphics drivers.
Wayland runs use the configured distribution's Weston compositor with its X11
backend on an owned, privately authorized X server. This supplies a keyboard and
pointer seat absent from the headless backend. The application still connects
through Wayland with `GDK_BACKEND=wayland` and no `DISPLAY`; it does not use
Xwayland. Native input diagnostics retain the failed seatless case and successful
Tab navigation with the unchanged focus stylesheet.

Each case records the pinned environment, actual engine/runtime versions, package
and executable hashes, the service executable hash, shared asset hashes, scenario source hashes, completed UI
actions, original-response request metadata, public readbacks and screenshots.
It also records whether scenario sources changed during a run; parity
qualification requires stable sources. Form values and authentication headers are omitted from the action/request logs.
Failure screens and tracebacks remain private fixture evidence. Browser event
monitoring and native DOM/resource monitoring have different scopes, which the
report states explicitly. Native startup diagnostics remain in `driver.log`.

The runner returns the fixture to Java after a case. A failed or unresolved
handover fails the case; it is never counted as acceptance. Keep failed evidence
and resolve any unfinished native operation before reusing its fixture.

Currently registered cases are `catalog-processes`, `schema-review`,
`records-collaboration`, `keyboard-zoom`, `packaged-relocation`, `session-and-version`, and
`access-administration`, and `native-transfers`. Review, record and keyboard/zoom cases passed in
Chromium. Packaged relocation passed with the local Debian runtime overlay;
native keyboard/zoom and all ten native source-review cases also passed in
development runs. Browser and native session cases also passed. Native records and the updated
keyboard/200% zoom case passed on the link-layout fix as
`t123-records-desktop-third` and `t123-keyboard-desktop-link-areas`. The record
scenario uses the displayed status-refresh control if a canonical operation read
is temporarily unavailable; it never resubmits that mutation. Reports distinguish
stable sources from development runs changed during execution; final parity
requires identical, stable sources. The access case checks that administration is unavailable
before US7 and explicitly reports `deferred-to-US7`; it does not qualify
administration. Full-suite orchestration is implemented. The complete native transfer case passed
with stable sources as `t123-transfers-desktop-sixth` in the local Debian/X11
runtime environment. It writes and transfers a real 10 GiB file, uses actual GTK
choosers, verifies pause/resume and accepted-chunk checksums, waits for durable
publication, downloads through a bounded native stream and checks the resulting
SHA-256. A pause closes that response; resume requests only the unwritten range
with the original digest. The case checks both HTTP requests and every confirmed
write offset. It also
checks cancellation and re-selection after explicitly evaluated expiry. Its native
fixture must explicitly permit at least 10 GiB per file and in its preservation
budget; smaller settings are rejected before starting a case.
`native-transfer-ipc.json` records only selection metadata, status and measured
native payload Vec capacities; no file payload is routed through JavaScript.
The capacity metric excludes allocator, HTTP and kernel overhead, which require
the separate T143 process-memory measurements. A full-suite invocation fails
rather than treating missing or failing cases as passes. Entries in the environment manifest describe required inputs, not
qualified environments. T125's complete matrix is recorded in
[US6 acceptance](../artifacts/acceptance/us6.json): 14 environments, 94 qualified
workflow cases and 14 explicitly deferred administration-unavailable checks.
Every desktop environment completed its real 10 GiB transfer and packaged
relocation cases. The report binds retained case, source, runtime, package and
handback evidence; failed attempts remain preserved. The selected suites use
identical service/UI builds and workflow definitions. Three reruns contain only
the reviewed WebDriver error-reporting change recorded in the receipt.
T150 retains final compatibility certification.

## Browser origin regression

The Firefox run exposed a real transport defect: `mode: same-origin` combined
with the application's `Referrer-Policy: no-referrer` produced `Origin: null` on
a mutation. The server correctly rejected it. The browser transport now uses
CORS fetch mode after its explicit URL-origin check, retaining same-origin
credentials and forbidden redirects. This preserves the origin needed by CSRF
validation while omitting the referrer, consistent with the
[Fetch origin-header algorithm](https://fetch.spec.whatwg.org/#append-a-request-origin-header).
The server's verification rules are unchanged. The controlled WASM regression
runs both Chromium and Firefox, checks the actual outgoing headers, and requires
the mutation to complete.
