# Standalone launch acceptance guide

These commands describe the planned behavior. The current binary still
requires native settings. Use a disposable PostgreSQL cluster.
Never run destructive failure simulations on shared installations.

1. Build the ordinary server with `source dev/environment.sh` and
   `cargo build --locked -p openmis-server`. Copy the executable to a read-only
   directory without the checkout, fixtures, Java or openBIS resources. Use two
   unrelated directories with spaces and non-ASCII names for configuration and state.
2. Prepare ordinary PostgreSQL roles, a maintenance database and permissions per
   the [startup contract](contracts/startup.md). Leave both application databases
   absent. Use the planned `dev/openmis.standalone.toml` example and supply its
   named secret sources out of band. Set `SERVER` and `CONFIG` to absolute paths.
3. Run `"$SERVER" config check --config "$CONFIG"`. Compare database and directory
   inventories and verify zero changes. Run `"$SERVER" serve --config "$CONFIG"`.
   Wait for health at the configured origin. Inspect the new pair, migration
   checksums, empty space list and single installation using independent SQL.
   Check denial of anonymous protected requests.
4. Stop the process, remove provisioning credentials and start again. Compare
   identities, versions and row counts. Run the separate worker against that
   pair. Repeat with concurrent servers and the failure cases in the specification.
5. In a separate fresh run, prepare the writer and transaction capacity per
   the [startup contract](contracts/startup.md#selection-and-inputs). Configure
   a controlled OIDC or LDAP provider, the exact administrator identity and
   standalone writes from the outset. Launch
   `serve` and `worker`. Sign in, list spaces, create one via the documented
   entity operation, poll its receipt, restart, replay the key and compare API
   and SQL results. Repeat with a different identity and verify denial.
6. Run `make check` and the planned `make test-standalone`. Separately exercise
   the [native read-only deployment](../../docs/operations.md#read-only-deployment)
   with its real fixture, using an unchanged legacy file without a mode. Verify
   the server and worker attach, then simulate an unavailable native connection
   with a test configuration. Verify a nonzero exit and unchanged database
   inventories. Record missing prerequisites as unrun or failed.
