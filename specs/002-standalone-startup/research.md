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
  documentation and defines recovery for that interval. Database creation is
  confined to the first server launch with explicit provisioning credentials.
