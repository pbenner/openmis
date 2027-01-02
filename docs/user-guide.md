# Researcher guide

OpenMIS organizes research records, their relationships and files. The browser and
Linux desktop share these workflows; available actions depend on your permissions,
the connected server's capabilities and its current write mode. Current builds are
under evaluation; see [compatibility status](compatibility.md). Your administrator
supplies the server address and the workflows enabled for your installation.

## Standalone workspaces

A new standalone installation starts empty. Your administrator must enroll
your exact provider account before you sign in. Other accounts cannot claim
the site by signing in first. The first release supports one enrolled
administrator and the space list, detail and creation workflow. Search,
datasets, file transfers and native administration are outside this scope.

Use your configured client to list spaces. If the server advertises
`create_entity`, choose a unique space code and an optional description.
The code is normalized to uppercase and serves as the permanent ID.
Check the returned operation until it completes before relying on the new
space. If a response is lost, retry the same request with the same
idempotency key. A conflicting request needs its own key. When saves are
unavailable, ask the operator to check worker status and outstanding
operations. Restarting a client cannot clear a blocked installation.

## Sign in and choose where to work

Open the supplied browser address and choose a sign-in provider. For the Linux app,
first save and select a workspace connection as described in [desktop.md](desktop.md).
Use the identity already assigned by your administrator. Signing in does not create
a research account or grant access to another workspace.

The workspace screen lists accessible locations. Choose the space/project/collection
for your work, or create a permitted location using the offered action. Record kinds
have different placement rules; the form shows the choices available for that kind.
An empty list can mean no records match or no locations are accessible. Follow the
displayed guidance or ask the workspace administrator for access.

## Create and edit records

Choose the record kind and type, then its location. If your work follows an approved
data model, select its published process revision and workflow node. This adds that
node's guidance and required information while preserving the metadata type's rules.
The resulting record keeps its selected process context. Ordinary records can also
be created when no process binding is required.

Complete the labeled fields using their help, units, vocabulary choices and permitted
reference targets. Generated values are supplied by the system. Keep large integers
exact and follow the displayed date/time formats. Missing, null and empty values can
have distinct meanings; use the provided controls rather than substituting a string.
Save, then wait for the recorded operation to complete.

Validation errors retain entered values and identify the affected fields. A revision
conflict means the record changed after you opened it: review the current record before
deciding which edits to apply. An uncertain reply means the outcome is not yet known.
Use the offered status refresh or retry for that existing save. Closing the page can
discard unsaved form state; inspect Operations before repeating a previously submitted
change. A pending or recovering receipt is not a successful save.

Open a record's detail page to inspect its location, identifiers, properties,
attribution and relationships. Choose edit when permitted. Unedited fields are preserved.
Lifecycle controls distinguish trash, restoration and supported permanent deletion;
inspect the displayed impact and wait for the terminal outcome. Deleting a record is
not a way to undo a pending save.

## Relationships

Use a typed reference property for a semantic relationship defined by the metadata
model. Use parent/child controls for native lineage. These have different meanings;
choose the relation your workflow calls for. Search/select an authorized target and
inspect it before submitting. References cannot grant access to a hidden target.
After the operation completes, check the relationship on the source record and use
contextual navigation to return to your work.

## Find records and open results

Use search to select record kinds, text and typed filters such as a property value,
date or permitted location. Vocabulary, number, date and reference filters retain
their types. Refine the query or move through the supplied pages, then open a result
to inspect canonical details. Only currently authorized results are shown.

Search can report rebuilding or temporarily unavailable after an ownership change.
Wait for ready status instead of interpreting that condition as “no records”. A
changed result view may require restarting pagination. A saved link or cursor does
not preserve access after permissions change.

For result files, open the relevant record/dataset's file view and inspect the
displayed availability. Archived, external or otherwise unavailable content can have
metadata without a downloadable file. OpenMIS does not automatically fetch an external
reference. Use download on available regular files and verify that the transfer finishes.

## Files and transfers

In the record's file view, navigate folders and use permitted upload, folder, rename,
move, copy and lifecycle actions. A name conflict requires an explicit choice; do not
assume an existing file was replaced. Trash and restoration preserve their distinct
states. Purge is permanent and requires the displayed permission/confirmation flow.
Snapshots preserve the selected file view according to the available actions; they
do not replace an installation backup.

Uploads have a transfer receipt and a separate finalization outcome. Sending all bytes
does not yet publish the file. Wait for successful finalization before using it as a
completed result. After interruption, inspect the existing transfer and resume with
the same file when offered. Confirmed chunks are retained; changed source bytes cannot
silently be substituted. Cancellation may require server cleanup, and a durable commit
can make cancellation too late. Keep the receipt until its outcome is known.

The desktop uses native file choosers and retains recoverable transfer information.
Its [upload/recovery](desktop.md#upload-pause-and-recover) and
[download/export](desktop.md#download-and-export) instructions cover local permissions,
source selection and destinations. Browser transfer state has the page/session limits
shown by its controls; do not assume closing a tab preserves an unsaved upload selection.
Downloads and exports complete only after the selected destination has been written.

## Operations, access and help

Operations lists work visible to you. Open the receipt to distinguish pending,
recovering, completed, failed, cancelled and pruned outcomes. A cancellation receipt
confirms the request was registered; inspect the original operation for final cleanup.
Keep its identifier and the displayed error/trace identifier when reporting a problem.
Do not include passwords or session credentials in a report.

Keyboard navigation, labeled controls, visible focus and 200% zoom are supported by
the shared UI. Use the skip link to reach page content. Representative-user evaluation
and final accessibility acceptance remain pending, so report any observed obstacle.

For composing data models or changing definitions, use the
[metadata governance guide](metadata-governance.md). Administrators manage existing
identities, groups, memberships and grants through [access administration](access-administration.md).
Workflow responsibilities describe work; they do not grant access.
