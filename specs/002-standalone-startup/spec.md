# Feature Specification — Standalone OpenMIS startup

**Requested 2027-01-02.** A new installation must be able to start OpenMIS
without an openBIS database. Starting the server creates an empty database.
This is a new installation path alongside [existing database compatibility](../001-openmis-foundation/spec.md).
Its acceptance does not require the unfinished foundation release gates.

## Scope

Assume a reachable PostgreSQL service, configured database roles and writable
locations for new OpenMIS data. No pre-created application database, legacy
configuration, openBIS software, Java, native services, release artifacts, copied
schema, fixture data or separate initialization command is required. Existing
openBIS deployments retain their behavior. A connection failure never instructs
the server to provision replacement data.

### User Story 1 — Start a new installation (P1, MVP)

As an operator I can select standalone operation, supply my PostgreSQL settings
and launch the normal server. It initializes its own persistent stores and
serves requests without going through the compatibility setup.

**Independent test.** On a clean PostgreSQL cluster with roles only, launch the
installed server in an unrelated working directory without a checkout or openBIS.
Observe creation of the configured research database and separate control database,
one installation, a healthy API, and an empty research catalog. Restart with
runtime credentials alone and verify the same installation, schemas and data.

1. **FR-001** Select standalone explicitly for new installations. Existing
   configurations without a mode retain the legacy behavior. Reject conflicting
   settings before mutation. Configuration inspection is side-effect free.
2. **FR-002** On the first `serve`, create both missing databases on the same
   configured cluster, install versioned OpenMIS schema and minimum system state,
   initialize owned directories and register one installation. Do not populate
   demo records or claim a native release, handover or certification.
3. **FR-003** Start the ordinary HTTP service only after validating the result.
   Normal restart requires no creation privilege. The worker can attach to that
   store, but neither a worker nor a health probe provisions anything.
   Startup must succeed without an external identity provider. Unauthenticated
   clients cannot read or modify research data.

### User Story 2 — Protect existing data and recover first launch (P1)

As an operator I can start multiple replicas, retry an interrupted launch and
recognize a configuration error without risking another installation.

**Independent test.** Race two real servers on a fresh pair, stop the winner
at each durable transition, and retry. Separately point them at wrong, partial
and legacy targets. Compare database identities, sentinel data and storage
before and after each attempt.

4. **FR-004** Concurrent starts yield one installation with one migration history
   per store. Resume only verifiably owned incomplete work. If ownership cannot be
   proved, stop with actionable recovery instructions. Never reset data.
5. **FR-005** Fail closed on missing privileges, an unreachable cluster, unknown
   or newer schemas, a swapped or lost store, ownership mismatch, unsafe roots or
   a legacy outage. Preserve all existing data. Emit a redacted diagnostic,
   return failure and never report ready. Keep legacy validation and fencing intact.

### User Story 3 — Use the empty installation (P2)

As the designated administrator I can sign in to a new installation and save
the first workspace without importing users or definitions from openBIS.

**Independent test.** Start a fresh server and worker with a controlled identity
provider and an explicitly mapped administrator. Verify an empty list, create a
space, wait for the operation, restart both processes and read it back by ID.
A different subject must receive no administrator rights.

6. **FR-006** Use the existing authentication, session, authorization and operation
   contracts. Bind only the designated verified subject. No default password,
   first-login promotion, public setup route or fixture session is permitted.
7. **FR-007** Advertise only working operations. Support authenticated space
   creation, listing and retrieval, with stable IDs, attribution and idempotent
   retry. Preserve these across restart. Reject unimplemented capabilities.

## Success criteria

- **SC-001** A single server launch against roles-only PostgreSQL creates the
  configured stores. A second launch preserves both identities and adds no
  bootstrap rows, migrations or records.
- **SC-002** Two simultaneous starters, injected crashes, connection and
  permission errors, and legacy sentinel cases produce zero data loss, foreign
  schema changes, duplicate installations or false-ready responses.
- **SC-003** One acknowledged space creation and a replay have exactly one
  durable effect. The authorized subject reads the same record after restart
  and an unauthorized subject cannot access it.

Automated tests are required before implementation for each scenario, including
configuration precedence, failure paths and relocation. Keep the existing
[engineering and portability rules](../001-openmis-foundation/contracts/configuration.md).
Installing PostgreSQL itself, converting existing installations, certifying
standalone data for Java handover and extending every native-only workflow to
new storage are outside this startup increment.
