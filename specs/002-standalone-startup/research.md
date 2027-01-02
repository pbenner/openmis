# Decisions for standalone startup

- Retain the project's PostgreSQL and SQLx stack. The operator supplies a running
  cluster. OpenMIS creates its own databases, so no openBIS database, backup or
  installer is needed. A second database engine would require new transaction,
  type and recovery behavior beyond this request.
- Keep the two existing ownership boundaries. `crates/coordination/src/control.rs`
  checks a control-only database, database owner, separate runtime role and
  migration history. Weakening this guard to mix research and control tables
  would change existing installations. Create both automatically for a fresh site.
- Use an explicit startup mode. Existing deployments rely on configuration
  errors being fatal. In particular, treating a missing legacy secret or network
  timeout as a fresh site could hide data and split writers.
- Use a new versioned OpenMIS baseline for fresh research stores. The native
  adapter remains responsible for verified openBIS databases. A standalone
  installation has no Java ownership history and cannot supply native release
  evidence. Its marker must keep those two cases distinguishable.
- PostgreSQL database creation and startup locking have different transaction
  lifetimes. The [startup contract](contracts/startup.md) links the PostgreSQL
  documentation and defines recovery for that interval. Only the server
  starting or resuming an authorized first installation can create a store.
- A replacement replica cannot use a missing local file as evidence that a
  site is new. Keep a permanent, non-secret reservation in a private schema
  in the existing maintenance database. This costs a setup-time schema grant
  and adds a backup responsibility. It avoids an extra service, shared
  filesystem or third application database. The whole cluster and its
  reservation can still be lost together. Keep the installation ID outside
  the cluster and pin replacement hosts to that ID. A deployment that loses
  all independent evidence cannot safely infer its history from empty storage.
- Setup credentials have different lifetimes. Resume under the same name locks
  even after both databases exist. Once no creation remains, recovery needs
  no database creation privilege. Routine startup needs neither maintenance
  nor migration credentials. A crash before ownership is provable requires
  inspection. This deliberately sacrifices automatic retry in that interval.
- A first login cannot establish administrator intent. Persist enrollment
  history separately from the grant. An operator who omitted authentication
  can enroll once with the research owner credential while services are
  stopped. This limits elevated access to an explicit maintenance operation.
- The [installation migration](../../crates/coordination/migrations/0013_handover.sql)
  defaults admission to open. Override it explicitly for standalone startup.
  [Coordinator ownership](../../crates/coordination/src/operation.rs#L270)
  requires OpenMIS, an enabled mode, a positive epoch and no pending fence.
  Enable the verified generation with admission closed before opening the
  coordinator. Open admission last. A lost lease cannot replace the physical
  proof required by the [queue contract](../001-openmis-foundation/contracts/configuration.md#L60).
