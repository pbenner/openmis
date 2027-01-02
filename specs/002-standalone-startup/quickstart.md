# Standalone launch acceptance guide

These commands describe planned behavior. The current executable still
requires native settings. Use disposable PostgreSQL 18 and test-owned targets.
Keep database and process administration credentials in the test harness.
Never simulate failure on a shared installation.

## US1 launch and restart

Run these checks at T015. They require no provider, writer, Java or openBIS.

1. Run `source dev/environment.sh` and `cargo build --locked -p openmis-server`.
   Copy the executable to a read-only directory outside the checkout. Choose
   two unrelated roots containing spaces and non-ASCII names. Set `SERVER`
   and `CONFIG` to the absolute executable and configuration paths.
2. Start from the planned `dev/openmis.standalone.toml`. Select standalone,
   name the existing maintenance database and supply [R, M, O and C](contracts/startup.md#recovery-decisions)
   through the configured sources. Leave both target databases absent, the
   installation ID unset and writes off. Do not initialize a schema by hand.
3. Run `"$SERVER" config check --config "$CONFIG"`. Verify unchanged database
   and directory inventories. Run `"$SERVER" serve --config "$CONFIG"` from
   an unrelated working directory. Probe health and check anonymous denial.
   Use independent SQL to check the sealed reservation, matching store IDs,
   checksums, empty catalog and a single read-only installation with admission
   closed. Save the verified installation ID from `installation.json` under
   `storage.state_root` separately from the host and cluster.
4. Stop the service and remove maintenance and owner secrets. Restart the
   server with R only and attach the worker. Compare identities, histories,
   counts and grants. On the second host set `standalone.expected_installation_id`
   to the saved ID. Start from an empty state root and verify the same pair.
5. On separate disposable pairs, remove one or both stores after readiness.
   Try a new root, first with the saved ID and then without it, even with
   setup secrets available. Expect failure, unchanged reservation, no new
   database and no listener. Also verify conflicting pins and unmarked targets.
   If both stores are ready and only the local binding was lost, verify that
   supplying the saved ID restores attachment without setup secrets.

## US2 recovery and isolation

Run at T021. Use a fresh pair for each case. Race two starters on different
ports and exercise every [recovery decision](contracts/startup.md#recovery-decisions)
using the T016 barriers. Compare catalogs, reservation phase, migration
history, grants, files and readiness before and after each attempt. A retry
missing any required role must stop before mutation. After both markers
exist, verify that recovery succeeds without creation privileges. Confirm
that unproven ownership produces inspection instructions and missing ready
stores require restoration. Repeat with foreign targets and unrelated roots.

## US3 enrollment and saves

Run at T029. Use a controlled identity provider and two subjects. Supply a
restricted writer role at enrollment, worker-only credentials and the
[coordinator prerequisites](contracts/startup.md#writer-admission).

1. On a fresh pair configure the provider, exact administrator mapping,
   writer role and write setting before first launch. Verify that the API
   rejects writes until a qualified worker activates admission.
2. On a second pair start without a provider. Stop all replicas and workers.
   Set the saved expected ID, provider, administrator and writer role with
   writes disabled. Supply R and only the research owner secret for enrollment.
   Run `"$SERVER" standalone enroll-admin --config "$CONFIG"`. Verify a single
   grant and no issued session. Remove the owner secret, enable writes and
   launch the server and worker. Test duplicate, concurrent and revoked
   enrollment, incorrect authority and live-service refusal on isolated pairs.
3. On both paths, authenticate as the designated subject, list zero spaces,
   create one and poll its operation through completion. Restart both
   processes, replay the identical key and compare the operation ID, actor,
   space ID and one stored effect. A conflicting key reuse must be rejected.
   The other subject cannot access the space or gain administrator rights.
4. Run each [writer failure test](contracts/startup.md#writer-failure-tests)
   independently with the [fencing prerequisites](../../docs/writer-fencing.md).
   Capture observations before interruption, while blocked and after verified
   recovery. Keep an undecided operation pending until recovery resolves it.

## Final checks

Run `make check` and the planned `make test-standalone`. Separately exercise
the [native read-only deployment](../../docs/operations.md#read-only-deployment)
with its real fixture, using an unchanged legacy file without a mode. Verify
that the server and worker attach. Simulate an unavailable native connection
using a test configuration. Verify a nonzero exit and unchanged database
inventories. Record missing prerequisites as unrun or failed with their impact.
