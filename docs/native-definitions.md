# Native metadata-definition API

The read-only API exposes entity types, property definitions, vocabularies and
vocabulary terms from the pinned openBIS catalog. These are reusable metadata
schema definitions; they do not define a process model or a workflow. Native type
groups are retained as groups and are not interpreted as inheritance.

The seven routes are `GET /types/{kind}`, `GET /types/{kind}/{type_code}`,
`GET /property-definitions`, `GET /property-definitions/{property_code}`,
`GET /vocabularies`, `GET /vocabularies/{vocabulary_code}`, and
`GET /vocabularies/{vocabulary_code}/terms`, under `/api/v1`. Types apply to
collections, objects and datasets. Spaces and projects have no native type catalog.

Each request checks current native permissions and the shared definition/access
publication barrier. Internal definitions require the applicable administrator
permission. Hidden and nonexistent definitions both return 404. Hidden nested
property definitions are omitted from forms and flagged with the generic
`restricted_assignments` requirement; their names and labels are not disclosed.

Lists use bounded native ID keyset paging. Limits range from 1 to 200. Cursors are
opaque, principal-bound, query-bound and shared across API replicas. They expire
after 15 minutes; changed publication views return `409 stale_cursor`. Unknown or
duplicate query parameters are rejected. The adapter limits candidate scans and
preflights nested definition bytes before materializing assignments, annotations
or scripts. An unsettled publication or exhausted read budget returns an error,
not a partial catalog or successful empty list.

Strong ETags include native definition state and publication state. Responses use
`Cache-Control: no-store`. Assignment/term ordinals retain their positive native
integer values as strings. Native datatype codes and the separate multi-value flag
are preserved: an ordered array datatype is distinct from an unordered native
multi-value property. Unit is null when the native catalog has no unit field.

Native labels are retained. When a type, vocabulary or term has no native label,
its code is the display label; a nullable term label is separately retained in
`native_metadata`. Business `metadata` remains the native metadata field.
Release-specific flags, type options, annotations, groups and behavior descriptors
are carried separately in `native_metadata` as JSON text.

Required behaviors describe catalog requirements, not verified execution support.
Script and transformation descriptors expose source digests rather than executable
source. Reading definitions never executes scripts, approves an extension, or
changes a schema. Assignment `editable` preserves the native edit-form flag; it
does not grant permission to write a managed property. Mutation services continue
to enforce verified native behavior and locked permissions.
