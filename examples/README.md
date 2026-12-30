# SDK workflows — package 0.1.0, API v1

The Python and Rust programs execute the same public HTTP workflows using typed
requests. Each has a synchronous and an asynchronous implementation. All inputs are
explicit; neither program requires a database connection. The operation catalog is
currently versioned `0.1.0-design`. These examples do not certify a production deployment.

From the repository root, install the locked development environment with `make setup`.
The Rust example additionally uses the workspace's pinned Rust toolchain. Build it with
`cargo build --locked -p openmis-client --features blocking --example workflows`.
Clap parses example command-line arguments; Tokio's filesystem support supplies async
file streams. These are example dependencies, not new SDK runtime requirements.

Use a bearer session obtained through the configured authentication provider. Store its
token in a private file; the examples read that file without displaying it. All paths
supplied below are relative to the invocation working directory. Scripts resolve their
supporting modules beside the script; the built Rust binary needs no checkout at runtime.
Do not put credentials in the endpoint URL.

```sh
uv run --frozen --package openmis python examples/python/workflows.py \
  --mode sync --endpoint https://your-installation.example/api/v1/ \
  --token-file session.token --timeout-seconds 30 --retry-budget-seconds 60 catalog

uv run --frozen --package openmis python examples/python/workflows.py \
  --mode async --endpoint https://your-installation.example/api/v1/ \
  --token-file session.token catalog

cargo run --locked -p openmis-client --features blocking --example workflows -- \
  --mode blocking --endpoint https://your-installation.example/api/v1/ \
  --token-file session.token catalog

cargo run --locked -p openmis-client --features blocking --example workflows -- \
  --mode async --endpoint https://your-installation.example/api/v1/ \
  --token-file session.token catalog
```

Replace the illustrative hostname with your installation. Numeric loopback HTTP requires
`--allow-loopback-http`; this option is intended for local development. Run `--help`
for the complete command list. Use the same command arguments after either entry point.
The examples emit JSON results to stdout and accepted operation IDs to stderr. Catalog
and file listings emit one JSON object per line, following bounded pages. Redirect
review exports to a new file when you need to save them.

## Metadata and processes

Run `catalog` to discover available release IDs. A preview request references an approved
catalog release or an approved proposal; it does not treat an arbitrary bundle as approved.
For example, save this as `preview.json`, substituting an available release ID and the current `model_revision` from capabilities:

```json
{"source":{"kind":"catalog_release","schema_release_id":"release-id"},"expected_model_revision":"model-revision"}
```

Run `preview-model preview.json --key preview-intent-0001`. Retain the returned
preview ID, revision, current model revision and blockers. Apply only an applicable
preview with `apply-model PREVIEW_ID apply.json --revision PREVIEW_REVISION
--key apply-intent-000001`. The typed `ApplyModelPreviewRequest` JSON contains
`expected_model_revision` and `bundle_revision`, both taken from the reviewed preview. Recompute the preview
when its model revision changes or it expires.

A process draft is a `ProcessDraftRequest`: name, purpose, workspace reference, approved
schema release IDs, proposal IDs and ordered steps. Step type/property references must
exist in the referenced releases. Draft proposals can be attached for discussion;
publication requires the server's review and schema-readiness checks to pass.

Run `process-create process.json --key process-intent-0001`. To publish the reviewed
draft, save `{"expected_draft_revision":"draft-revision"}` as `publish.json` and run
`process-publish PROCESS_ID publish.json --revision draft-revision
--key publish-intent-0001`. The expected draft revision and conditional header must
refer to the same draft. No command silently fetches a newer revision to bypass a conflict.

## Schema review

A `SchemaProposalDraftRequest` JSON contains `title`, `rationale`,
`base_schema_release_ids` and the complete `candidate_bundle`. Create it with
`review-create proposal.json --key proposal-intent-001`, then use
`review-export PROPOSAL_ID` to obtain the review package, diff and source submission
instructions. Submit the exported contribution through the configured source repository's
review process; the SDK does not approve it locally.

After an authority has reviewed that exact candidate, save a `CheckSchemaReviewRequest`:

```json
{"candidate_revision":"candidate-revision","evidence_uris":["https://your-source.example/review/123"]}
```

Run `review-check PROPOSAL_ID review.json --revision PROPOSAL_REVISION
--key review-check-000001`. The server validates the configured authority, exact
candidate digest/revision, base releases and policy. A completed check may still return
pending, rejected or unavailable review evidence; inspect the returned proposal state.
It does not necessarily mean approval or activation.

## Files

Use `files objects OBJECT_ID` to list logical files on an accessible record. Use
`download FILE_ID destination.bin` to stream bytes to a new file. Existing destinations
are refused. A failed download leaves a partial file; it is not reported as complete.
For range resume in your own program use `ByteRange` and a pinned file version, verifying
the saved length and revision before appending. The example never silently appends.

The `upload` command reads a `CreateTransferRequest` with exactly one file matching the
local source size. For an entity file, substitute the actual owner ID and byte count:

```json
{
  "target":{"kind":"entity_files","owner":{"kind":"objects","id":"object-id"},"parent_id":null},
  "files":[{"file_key":"measurement","logical_path":"results/measurement.bin","size_bytes":"123"}]
}
```

Run `upload upload.json measurement.bin --key upload-create-0001
--finalize-key upload-finalize-01`. The helpers stream bounded chunks, verify receipt
and whole-file checksums, and wait for committed publication. Empty files are supported.
Retain both keys and the exact manifest/bytes. After interruption, rerunning the same
intent replays creation and resumes the same transfer. A changed input is a new intent.
For multiple files, pass multiple `UploadFile`/`AsyncUploadFile` values in your own program.
A committed result contains stable published resource IDs.

## Administration

Create a group with `group-create group.json --key group-create-00001`:

```json
{"code":"LAB_READERS","description":"Read access for the laboratory team"}
```

Creating a group grants no access. Discover supported roles using `list_roles`, then
submit a separate scoped `CreateGrantRequest` using the created group's ID:

```json
{
  "subject":{"kind":"group","id":"group-id"},
  "role":"OBSERVER",
  "scope":{"kind":"space","entity_id":"space-id"}
}
```

Run `grant-create grant.json --key scoped-grant-00001`. Instance, space and project
administration remain native permission checks. Members are added through
`create_membership`; identity creation requires a preconfigured external subject binding
and does not provision credentials or implicitly grant a role. See the
[administration guide](../docs/access-administration.md) for all 17 access operations.

## Handover and durable progress

`handover-status HANDOVER_ID` reports the current state, required/completed checks and
blockers. Only the operator responsible for a verified handover should run
`handover-request handover.json --key handover-intent-001`, supplying:

```json
{"target_family":"openbis","expected_epoch":"42","compatibility_report_id":"verified-report-id"}
```

Replace the illustrative epoch `42` with the actual decimal string from the current installation.
A created handover does not fence writers or activate the target family by itself.
Follow the configured operator/broker procedure and its required evidence. Never
invent a compatibility report ID or evidence to advance the state machine.

Mutation examples print the accepted operation ID before waiting. `--wait-seconds`
controls that wait (600 seconds by default); request and retry budgets are separate.
Run `wait OPERATION_ID` to resume polling after a timeout. No timeout or closed client
cancels work. On an uncertain submission, reuse the exact original key/body/revision.
For `ResultPruned`, inspect its retained identity and read the canonical resource.
A nonzero exit indicates failure; structured API errors include their trace identifier.

## Independent client instances

Configuration belongs to each client. Supplying two independent options objects and
endpoints creates independent sessions; there is no ambient configuration precedence.
In a Python application:

```python
from openmis import Client, ClientOptions

with Client(first_endpoint, options=ClientOptions(bearer_token=first_token)) as first:
    with Client(second_endpoint, options=ClientOptions(bearer_token=second_token)) as second:
        first_capabilities = first.get_capabilities()
        second_capabilities = second.get_capabilities()
```

The Rust equivalent constructs two `Client::new` values from separate `ClientOptions`.
A Rust clone shares the original endpoint/session; it is not a new installation client.
Use async clients within Tokio/asyncio applications. Construct and call the Rust blocking
client outside any entered Tokio runtime, including Tokio's blocking thread pool.

The generated [Python reference](../docs/api/python.md) and
[Rust reference](../docs/api/rust.md) enumerate all 96 operations on both surfaces,
including exact signatures and query option types. Rebuild them with
`uv run --frozen python tools/generate_sdk_reference.py`; `make check` rejects stale
references and checks both executable example languages. Local HTTP-peer example tests
validate all command branches on all four surfaces, denied requests, streaming bytes,
conditional headers and polling from a different directory containing spaces and Unicode.
Native SDK parity and installed-package qualification are recorded separately.
