# Access administration

Open **Access administration** in the shared browser or Linux desktop client.
The page appears when the server advertises its identity directory. Advertised
operations describe server capabilities; your current native permissions determine
which reads and changes are allowed.

Use the directory buttons to browse identities, groups, memberships, roles and
grants. Lists are paginated. Memberships require selecting a group. Refresh access
starts a new page sequence; a continuation can expire when the access directory
changes. Selecting an entry displays its revision and available editing actions.

An identity links an existing external sign-in account to a native username. Its
provider identifier, external subject and username must exactly match a binding in
the operator-selected authentication configuration. Adding an identity does not
provision a password, change that configuration, or grant access. Instance
administrators can edit identities; the native instance ETL role can also create
identities. Unchanged email values are preserved verbatim, including older native
values that are not email addresses. Changing an email requires a valid address;
clearing it explicitly removes the address. Deactivation is checked on subsequent
authenticated requests, including existing sessions.

Instance administrators manage groups and memberships. A group membership conveys
the group's grants; it does not create an administrator grant. Group deletion is
permanent and removes its native memberships and grants. Native dependencies can
prevent identity deletion. Review the displayed consequences and confirm before
deleting an entry.

For **Grant access**, choose the recipient type and identity or group, select a role,
and explicitly choose the scope. Space and project scopes require selecting an
accessible destination. Installation scope applies throughout the installation.
The role directory describes each assignable role's actions and supported scopes.
The server requires native administration of the actual requested scope. A space
administrator can inspect the administration directory, but cannot administer
another space, create groups, or promote an identity to installation administrator.

Saves and deletions produce durable operations. A pending status does not mean the
change completed. Keep the same request when retrying an uncertain response; use
**Inspect recorded operation** to follow its outcome. Successful changes refresh
the directory. Updates and deletions use the displayed revision. After a conflict,
inspect the latest state before deciding whether to discard edits and reload.
Validation errors retain the form. An observed permission denial clears cached
administration information, and an expired or deactivated session returns to sign-in.

Server assembly must attach authenticated canonical access readers and, for writes,
the matching access dispatcher and durable queue. Both use the same validated
operator-selected authentication configuration. Read-only assembly advertises only
read operations. The isolated graphical fixture opts in with
`access_administration: true`; its controlled issued sessions are test inputs, not
evidence of authentication against an external provider. Full native handback and
browser/desktop/SDK qualification are tracked separately in US7 acceptance.
