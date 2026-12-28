# Shared UI foundation

The Leptos WASM package contains login, the workspace overview, operation lists,
operation status, compatibility assessments and handover guidance. It uses the public
authentication, capabilities, operation and management APIs.
Research records, metadata models and other story screens remain later tasks. The Linux
desktop will bundle this same UI and supply its native transport; its executable and
packaging are still T120–T124 work.

`ui::transport` owns explicit endpoint construction, typed wire boundaries, session CSRF
state and the public operation methods used by these screens. Each client owns its own
endpoint and transport. `ui::browser` implements same-origin fetch with HttpOnly cookies,
bounded streamed responses (8 MiB), eight active requests and a 15-second deadline. Drops
and deadlines abort pending fetches. It never follows API redirects or automatically
retries mutations. Future native transports implement the same interface and keep bearer
credentials in the trusted native bridge.

`ui::state` owns route interpretation, capability negotiation and session generations.
Authentication changes invalidate outstanding screen requests. Late replies cannot restore
data after logout or expiry. The UI accepts API major 1 and hides actions absent from the
server catalog. Backend authorization remains authoritative. OIDC state is bound to the
tab's saved challenge; callback query parameters are removed from history before completion.
PKCE, nonce, provider mapping and authoritative state verification remain server responsibilities.
LDAP credential forms clear the password on submission. Browser bearer tokens are not accepted
or stored in the shared session view.

The operation page polls at two-second intervals, for at most 30 minutes and 900 requests,
and offers explicit refresh. It distinguishes pending, recovering, committed, cancelled,
failed and pruned outcomes. Cancellation retains its original key/revision after an uncertain
response and polls the original operation; completing registration is not cleanup success.
Terminal status removes outdated pending messages. A network failure never creates a new
mutation. There are labeled controls, a skip link, visible focus, live status messages,
reduced-motion styling and layouts usable at 200% zoom.

The compatibility page lists only locally registered assessment profiles from the
capabilities response. Profile availability is not certification. Reports display actual
findings, remediation and certified capabilities; missing, incomplete and incompatible
reports cannot enable the transfer form. A compatible report still requires an enrolled
generation and fresh local verification before ownership can change.

Handover pages show the recorded transition, blockers and independently verified checks.
Operator notes do not mark checks complete. Requests to advance or abort are data-only
management operations; they never run host commands. A completed management receipt links
to the handover and explicitly distinguishes recording a request from activating a writer.
The page polls boundedly until activation or an error. Aborting does not reopen writes.

Every management submission retains its original random idempotency key, revision and
payload when a response is uncertain. Its form stays disabled until an explicit retry of
that same request resolves, or the user checks Operations. Known rejections retain editable
form text and ask for a refresh. This in-memory retry state lasts for the mounted page;
after closing the page, inspect Operations before submitting a replacement request.

The server loads the configured asset package once through an anchored directory descriptor,
rejects symlinks/non-files and enforces 64 MiB per file and 80 MiB per package limits.
Only its five named files are served. Runtime bootstrap is separate and non-cacheable.
Assets have digest ETags and revalidation; HTML has no-store. Content Security Policy,
frame restrictions, nosniff, same-origin resource policy and a no-referrer policy accompany
the package. No resource path depends on the source checkout or launch directory.

Build tools require a checkout; installed applications do not. From the workspace:

```bash
source dev/environment.sh
cargo install wasm-bindgen-cli --version 0.2.131 --locked --root .cache/wasm-tools
python3 tools/build_ui.py --output "$PWD/artifacts/ui/package" \
  --wasm-bindgen "$PWD/.cache/wasm-tools/bin/wasm-bindgen"
```

Select a new absolute output directory. Set `resources.static_assets_root` to that package
in the server configuration; the path follows the usual file-relative rules. Set the API
base and callback path there as needed; rebuilding the UI is unnecessary. The browser
uses the page's origin, and the configured OIDC redirect must match its callback URL.
HTTPS is required except explicitly enabled loopback development. See the
[configuration contract](../specs/001-openmis-foundation/contracts/configuration.md).

`make check` runs native transport/state and asset relocation tests. `make build-ui` compiles
WASM; also run WASM-target Clippy because browser code is target-specific:

```bash
cargo clippy --locked -p openmis-ui --target wasm32-unknown-unknown --all-features -- -D warnings
```

Browser tests need the pinned Playwright dependency, its installed Chromium build, and the
explicit `PLAYWRIGHT_BROWSERS_PATH`, `OPENMIS_UI_BUNDLE`, `OPENMIS_UI_EVIDENCE_ROOT` and
`OPENMIS_FIXTURE_MANIFEST` settings. Run
`uv run --frozen pytest -q tests/ui/test_browser.py tests/ui/test_management_browser.py`.
The native manifest is the repository's integration prerequisite; these browser cases use
controlled API fixtures and do not claim native database or provider compatibility. They
exercise the actual packaged WASM under the server's CSP. Real provider/HTTP tests are
separate, and T032 must combine the foundation acceptance evidence.

The current local browser setup uses Playwright 1.66.1 / Chromium 161.0.8219.4. One missing
ALSA runtime library was downloaded with APT verification and extracted under the local
browser sysroot; no system package scripts were run. Set its library path only for the
browser test process. Version/digest evidence is recorded with T031 acceptance.
