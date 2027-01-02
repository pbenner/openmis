# Standalone startup data model

These are logical fields. Reuse the [foundation model](../001-openmis-foundation/data-model.md)
for existing operations, sessions, grants and spaces. No fields are added to
any openBIS database. The control installation remains the authority for
admission and epoch. Store only non-secret identity and version information.

| Field | Type and invariant |
| --- | --- |
| Startup.mode | Required discriminator `standalone` or `openbis`. Absent in an old configuration means `openbis`. Never infer from a failed connection. |
| Startup.research_database | Required standalone PostgreSQL database name, nonempty, safe unquoted ASCII identifier of at most 63 bytes. Reject system, template and maintenance names. |
| Startup.control_database | Same naming rules as the research database. Must be distinct and match the existing control connection setting. |
| Startup.maintenance_database | Explicit name of the existing maintenance database shared by all setup sessions on this cluster. Must match the maintenance URL and differ from both targets. Required for creation and setup recovery. |
| Startup.bootstrap_url_env | Name of the maintenance secret source. Required for creation and recovery of proven incomplete setup, including when both databases exist. Never persist or display its value. Ready attachment, workers, offline inspection and administrator enrollment do not consume it. |
| Startup.expected_installation_id | Optional nonempty exact installation ID from an established deployment. Required to attach a replacement host without a local binding or active setup reservation. When supplied, permits attachment to that ready identity only. Never permits creation or recovery. |
| Startup.administrator | Optional, unique provider and immutable verified subject pair. Both parts required together. Enroll at creation or by the one-time offline procedure. No first-login default, privilege reset or silent rebinding on restart. |
| BootstrapReservation.targets | Immutable cluster identity, maintenance database, installation ID, ordered control and research names and designated owners. Reserve each target name uniquely across both roles in one transaction. Retain the reservation independently of both stores. |
| BootstrapReservation.phase | One of `reserved`, `creating_control`, `control_bound`, `creating_research`, `pair_bound`, `sealed` in that order. Transitions are conditional on the prior phase and matching ownership evidence. Never remove or roll back a reservation on startup. |
| StoreIdentity.installation_id | Opaque nonempty installation identifier generated once at reservation and shared by both stores. Unique singleton in each, immutable across restarts. |
| StoreIdentity.kind | Exactly `research` or `control`, matching the connection. Immutable. |
| StoreIdentity.version | Positive, supported schema version for that store with matching ordered migration checksums. No downgrade or automatic repair of unknown drift. |
| StoreIdentity.peer | Immutable binding to the other configured store in the same installation. Verify both directions before serving. |
| StoreIdentity.state | Durable `initializing` or `ready`. Only proven initialization may advance to ready. Never regress on ordinary restart. |

Each store has its own identity and migration history. Reuse the control store's
existing version, identity and installation data where possible. A standalone
descriptor records the engine and schema provenance without a forged openBIS
release digest. No public request can create or change a store binding.

The [reservation](contracts/startup.md#first-launch-and-reuse) records creation
progress outside the application databases. Store readiness is local to each
database. The [recovery table](contracts/startup.md#recovery-decisions) defines
valid combinations. A sealed reservation permanently consumes both names even
when the final ready publication is interrupted.

The [administrator enrollment](contracts/startup.md#first-administrator) record
is separate from current access grants. Its durable history distinguishes never
enrolled from revoked. The [writer protocol](contracts/startup.md#writer-admission)
uses the existing installation row, operation identities and fencing evidence.
