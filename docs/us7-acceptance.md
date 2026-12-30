# US7 measured acceptance

T141 combines complete installed SDK conformance, native access administration,
replica recovery and the same access/governance workflows on all 14 declared graphical
environments. It does not certify production deployment or replace the later load,
human evaluation, accessibility and final compatibility gates.

## Required inputs

- Qualified installed Rust async/blocking and Python sync/async packages, complete
  96-operation success/Problem evidence and all declared success statuses from T139.
  Retention requires unchanged package archives, drivers and current SDK source bytes.
- Both registered native administration cases: independent SQL comparisons for all
  17 routes, exact-key replay, native-supported attribution, Java follow-up edits,
  existing-session access changes and eight denied writes. Run
  `cargo test --locked -p xtask --test access-administration -- --test-threads=1` with
  the explicit SDK fixture settings described in [sdk-conformance.md](sdk-conformance.md).
- T140's four independent API processes, process loss, physically fenced worker
  recovery, original-key replays and Java readback with no lost or duplicate effects.
- `access-administration`, `catalog-processes` and `schema-review` on every environment
  in `fixtures/manifests/client-environments.json`: Chromium, Firefox, and deb/AppImage
  on Ubuntu 22.04/24.04 and Debian 12 under X11/Wayland. These are 42 measured cases.
- A successful current `make check`, plus the browser receipt-delivery regression on
  the original larger fixture. Unit tests alone cannot establish graphical acceptance.

Use a separately prepared physical native fixture and control database for each
concurrent runner. Cases sharing an installation run sequentially. Every fixture must
apply and verify the exact pinned null-array history patch before testing.

## Graphical execution and collection

For each explicit graphical settings file and matching environment, execute all three
cases with fresh run identities and output paths. For example:

```sh
OPENMIS_SCENARIO_RUN_ID=us7-chromium-access-001 \
  uv run --frozen python tools/ui_scenarios.py \
  --client browser --suite core \
  --settings /absolute/private/chromium-settings.json \
  --environment chromium-linux --case access-administration \
  --report /absolute/evidence/chromium-access-001.json
```

Desktop cases use `--client desktop --suite desktop` and the matching environment ID.
Settings supply the actual package, native runtime, display, service and evidence
bindings. A browser substitute does not qualify desktop behavior.

A runner's `matrix.json` records its actual case report paths, SHA-256 values, process
exit codes and all attempts. Adjacent `ready.json` records the separately prepared native
fixture; `inputs.json` records launch inputs and frozen scenario source hashes.
`tools/collect_us7_graphical_matrix.py --matrix /absolute/run/matrix.json` accepts repeated
`--matrix` arguments and `--output /absolute/evidence/combined.json`. It requires all 42
unique environment/case pairs, successful reports and distinct physical fixture inputs;
failed attempts remain in the combined report. It never turns an incomplete run into
acceptance.

The full `tools/collect_us7_evidence.py` command requires explicit paths for the SDK and
replica acceptance receipts, conformance report, native roundtrip/permission reports,
native test log, combined graphical matrix, both package manifests, UI directory,
server executable, qualified SDK packages, browser regression, full check log and fresh
output. `--help` lists the corresponding flags. It verifies artifact bytes, operation
call indices, native effects, actual archived executable bytes, runtime versions,
source stability, screenshots, requests and all required governance observations.

## Preserving evidence when the test transport changes

The synchronous Playwright transport must deliver a queued receipt to the page before
an independent operation-list read or native dispatch blocks its callback thread. The
maintained helper explicitly waits at both boundaries. This changes test scheduling;
it does not change application requests, success criteria or application timeout values.
The receipt-ordering tests reproduce starvation in the earlier helper.

Frozen T141 variants are compared by AST against the current helper. The sole allowed
difference is addition of these exact two waits; every existing workflow step and
assertion must remain unchanged, and all other frozen source files must be identical.
The separate browser regression must pass with the current helper. Each report retains
its own source bytes and hashes, including unsuccessful attempts.

Firefox must be able to read the fonts selected by fontconfig. When test fonts live in
explicit sysroots, declare those share directories in `XDG_DATA_DIRS` as well as the
fontconfig file. Firefox's [Linux sandbox policy](https://searchfox.org/firefox-main/source/security/sandbox/linux/broker/SandboxBrokerPolicyFactory.cpp)
allows their `fonts` subdirectories. Retain the launch environment and font hashes;
keep the browser sandbox enabled. A standalone rendering probe diagnoses missing
fonts before changing application layout or accepting zoom results.

Package provenance distinguishes the pre-bundling executable from the ELF bytes inside
the deb/AppImage archive, because bundling adjusts runtime library paths. The source
validator permits only the observed Tauri CLI addition of an explicit empty `features`
list to the otherwise byte-identical `tauri-build` dependency in its isolated copy.
Other dependency or source changes invalidate the receipt.

A failed test may leave an accepted job unresolved. Preserve its failure evidence,
resolve that exact job through the real dispatcher or the documented fenced recovery
path, verify no pending work remains, and perform normal physical handback before
reusing the fixture. A later rejection, including an expired preview, is not a successful
activation and cannot qualify the failed case.
