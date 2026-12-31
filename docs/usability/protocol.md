# Observed usability evaluation (T144)

Status: **participants still need scheduling**, confirmed on 2026-12-30. This is
an evaluation protocol, not an observed result. T144, its human success criteria,
and dependent release gates remain incomplete. Automated UI runs and internal
rehearsals cannot substitute for participants.

## Participants and scheduling

Recruit ten representative researchers, at least eight of whom have never used
OpenMIS, and one steward who performs process/model governance work. The steward
may be a researcher in the cohort only if they independently meet both roles;
record the overlap. Use anonymous researcher codes R01–R10 and steward code S01.
Keep names, contact details, consent and appointments outside repository evidence.
Do not infer prior experience from job title: ask about prior OpenMIS use before
the introduction and record the answer.

Reserve 30 minutes per researcher and 40 minutes for the steward, plus a separate
facilitator rehearsal on a disposable account. Schedule the same ten researchers
for both researcher tasks. Do not select different successful subsets for each
criterion or silently replace unsuccessful participants. Record withdrawals and
technical interruptions; a replacement cohort or repeated evaluation must be a
separate run with its own complete results. Invitations and calendar events are
not sent by this protocol.

Explain that the evaluation concerns the software, that participation is voluntary,
and that participants can stop. Obtain consent before recording a screen or audio.
Written observations and monotonic timestamps are sufficient; recordings are
optional. Use synthetic data exclusively. Record accessibility preferences and
assistive technology only with permission and only at the detail needed to
interpret the observed interaction.

## Freeze the evaluated build and seeded tasks

Before scheduling the final run, record the executable, UI bundle, catalog and
desktop package hashes; browser/runtime versions; OS/display environment; input
devices; zoom; and the exact patched native compatibility profile. Record the
fixture's installation ID, epoch, schema/model revisions and process revision.
Use the same build and equivalently seeded isolated workspace for all ten people.
A build change during evaluation starts a new evaluation run.

Provision ordinary researcher accounts with the grants needed for their workspace;
use a separate steward account. Keep session tokens out of observations. Reset
tasks by preparing fresh workspaces through the normal application workflow,
preserving accepted operations and native history. Never reset durable evidence
or active native schemas to make a task appear unused.

Create and independently verify this seed inventory before the first session:

| Seed | Required contents and verification |
| --- | --- |
| Researcher workspace | A published process with a supplied, approved metadata-model binding, required typed fields and an allowed relation to an existing object. Record the process/node/binding and required field values in a private facilitator answer key. |
| Linking target | An accessible object with code `REFERENCE_MATERIAL_017` and notes `Reference material 017`. Freeze its immutable ID. The new specimen references it through `FORMS_REFERENCE`. |
| Lookup population | The 36 specimen codes combine 12 materials with three observation dates. Exactly one matches `MAT-017` and `2026-11-18`. The observation date is part of the specimen code, separate from the native creation date. |
| Associated dataset | The matching specimen owns one accessible `FILES_DATA` dataset. Identify it by the registered file `Microscopy results.csv`. Verify its immutable ID, owner and file contents before the session. |
| Steward catalog | The supplied BAM metadata-model release is already available in the catalog, with source identity and revision visible. Any activation needed for the exercise is completed beforehand. No catalog preparation is assigned to the steward. |
| Steward proposal | Choose a clearly absent, non-conflicting property for the supplied BAM type. Record active-model fingerprints before the exercise. No external approval is pre-created for this proposal. |

## Task cards and rehearsal

Give out [register a specimen](cards/create.md) and [find a measurement](cards/lookup.md)
separately. For the steward, withhold [request a metadata change](cards/proposal.md)
until [publish a microscopy workflow](cards/steward.md) is complete. Keep the answer
key, observation template and the other cards out of view during each task.

The rehearsal checks the pinned BAM release against
[the catalog manifest](../../dev/catalog/manifest.json). The first output uses
`EXPERIMENTAL_STEP.SEM` with `SEM.IMAGESIZEX` (Image Size X, text). The second
takes this output as its input and produces `EXPERIMENTAL_STEP.IMAGE_SERIES`
with `IMAGE_SERIES_COUNT` (Number of images recorded, integer). The optional
`MICROSCOPY_MOUNT_NOTE` property must be absent at the start. Only the draft
proposal may contain the new property. Composition uses the supplied release
directly from the catalog.

Prepare a fresh disposable native installation with
[`tools/load_prepare.py`](../load-testing.md#private-bindings-and-seed-evidence), a frozen worker and the matching
browser fixture. Use a separate copy for each rehearsal. Set `FIXTURE` to its
absolute output directory and run from the repository root.

```sh
source dev/environment.sh
uv run --frozen python tools/usability_rehearsal.py --fixture-only \
  --settings "$FIXTURE/native-settings.json" --root "$FIXTURE/rehearsal"
```

The command creates the MICROSCOPY space, a guided process, typed specimens
and a real dataset using the public service. Chromium exercises the researcher
cards with a space-scoped USER grant and the steward cards with the separate
fixture administrator. It checks the published revision and dependency, the
draft and downloaded package, and fingerprints the active native definitions
and model revision before and after the steward exercise. After writer handback,
Java reads the specimens and the native file service returns the file bytes.

Keep the output directory private. Its `seed-manifest.json` records synthetic
identifiers, revisions, field values, card and build hashes, and readback
evidence. The command consumes the tasks on this copy. It produces no observed
sessions, participant times or ratings. For the evaluation, prepare equivalent
fresh workspaces and a separate frozen seed manifest and answer key. Confirm
the actual participant grants, display and assistive technology in a facilitator
pilot before scheduling the cohort. Exclude pilot observations from scoring.

## Researcher session

Give every participant the same **10-minute introduction**, timed and recorded:

1. Minutes 0–2: purpose of records, associated datasets and the selected workspace.
2. Minutes 2–5: navigation and a different example of a typed form, field feedback,
   save progress and a completed operation.
3. Minutes 5–7: relationships and how a linked record differs from a dataset/file.
4. Minutes 7–9: searching and opening an associated dataset using an unrelated example.
5. Minutes 9–10: questions about the introduction, then return to the agreed home route.

Do not demonstrate the evaluation's target records or exact answers. The timed
tasks begin after the introduction. Tell participants: “Work as you normally
would. You may use help available within the application. During the timed tasks
I cannot tell you which controls to use. Tell me when you believe you are done.”
Do not require think-aloud during timed work. If someone asks for help, record it;
provide help only after ending and scoring the unassisted attempt. Do not pause
the clock for loading, validation, retries or confusion.

**Task A — modeled record and link.** Give the participant the
[registration card](cards/create.md). Use the same values and workflow as the
private answer key. Withhold navigation instructions and the target's immutable ID.

Start timing when the card is available and the participant can act. Stop when
the application has confirmed the valid record and correct relationship and the
participant declares completion. Verify both immutable IDs, required values,
relationship direction and terminal operation receipts independently. A queued
save, wrong relation, invalid record or facilitator-assisted attempt is not a
success. Score both researcher tasks using the recorded monotonic interval,
even when the displayed duration rounds down. Stop Task A at **300 seconds**.
Record later exploration separately. SC-004 requires at least **9 of the 10** participants to
finish correctly without facilitator assistance within the limit, with at least
eight participants in the cohort new to OpenMIS.

**Task B — find and open.** Return to the same neutral home route, without a
preselected search or record. Give the [measurement card](cards/lookup.md).
Start timing when the card is available. Stop when the correct dataset
is visibly open and the participant declares completion. Verify the record and
dataset IDs against the answer key. Opening only the record, a similarly named
dataset or an unavailable/restricted result does not complete the task. Stop
the acceptance timer at **60 seconds**. SC-005 requires at least **9 of the same
10** people to succeed within the limit.

After both tasks, ask: “How easy or difficult was the core workflow overall?”
Use one scale: 1 very difficult, 2 difficult, 3 neither easy nor difficult, 4 easy,
5 very easy. Record the participant's answer without prompting or rounding.
At least **8 of the same 10** must choose 4 or 5. Missing ratings do not count as
positive ratings. Collect comments only after scoring the timed tasks.

## Steward session

Provide a short consistent orientation to the supplied catalog, process editor
and proposal/review-package workflow; record its duration separately. Show an
unrelated example. Give a scenario card with a laboratory workflow, at least two
steps, their dependency and their intended inputs/outputs. Resolve the concrete
BAM bindings in the seed manifest before the session.

Start the 15-minute timer when the steward receives the card and can act. The
steward must compose and **publish a process definition** with the requested
workflow and node-level metadata bindings from the supplied BAM metadata model,
without writing code. Verify the published revision, dependency structure and
bindings independently. Stop on verified publication or at **900 seconds**.

Then give the missing-field scenario. Observe the steward draft the proposal
and obtain its review package through the application. Record this second
duration separately: SC-010 assigns the 15-minute limit to process publication
and does not specify another numeric limit for the subsequent proposal task.
Verify that the export describes the exact proposal revision and that the active
metadata-model fingerprints remain unchanged. Do not approve the proposal locally
or simulate an external maintainer's decision. External review turnaround is
excluded. SC-010 passes only if publication meets the time/no-code requirements
**and** the subsequent proposal/package and unchanged-active-model checks pass.

Keep terminology consistent: the composed **data model** is the steward's process
definition; the BAM **metadata model** supplies type/property/constraint semantics.
Process composition does not permit silently adding or weakening those semantics.

## Observation and evidence

Copy [session-template.json](session-template.json) for each person. Fill values
from observation; leave missing values `null`. Record the task start/end monotonic
timestamps, measured duration, assistance, correctness checks, visible outcome,
receipt/record IDs and any interruption. Keep participant mistakes and software
failures in the result. If an environmental failure makes a session invalid,
record its cause and original result and mark the evaluation incomplete until
the complete required cohort is evaluated under declared comparable conditions.

Store redacted observation files and their SHA-256 digests with the frozen build
and seed manifests. A facilitator signs off on the observations and a second
reviewer checks scoring against receipts/readbacks. Summarize anonymized actual
results in `artifacts/acceptance/usability.json` only after sessions occur. It must
include all ten participant results, the steward result, exact denominators,
criterion-specific counts and `passed`, `failed` or `unrun` per criterion. Preserve
failed and superseded runs. Never fill missing evidence with generated participants,
automated timings, estimates or internal demonstrations.

T144 can be checked complete only after actual sessions and the evidence review.
T145's final accessibility review uses the resulting issues and remains dependent
on this gate; existing automated keyboard/zoom checks remain useful preparation.
