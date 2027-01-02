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
| Startup.bootstrap_url_env | Name of an explicitly selected secret source for the maintenance connection. Required for creation only, never persisted, displayed or consumed by workers. |
| Startup.administrator | Optional, unique provider and immutable verified subject pair. Both parts required together. No first-login default, privilege reset or silent rebinding on restart. |
| StoreIdentity.installation_id | Opaque nonempty installation identifier generated once and shared by both stores. Unique singleton in each, immutable across restarts. |
| StoreIdentity.kind | Exactly `research` or `control`, matching the connection. Immutable. |
| StoreIdentity.version | Positive, supported schema version for that store with matching ordered migration checksums. No downgrade or automatic repair of unknown drift. |
| StoreIdentity.peer | Immutable binding to the other configured store in the same installation. Verify both directions before serving. |
| StoreIdentity.state | Durable `initializing` or `ready`. Only proven initialization may advance to ready. Never regress on ordinary restart. |

Each store has its own identity and migration history. Reuse the control store's
existing version, identity and installation data where possible. A standalone
descriptor records the engine and schema provenance without a forged openBIS
release digest. No public request can create or change a store binding.
