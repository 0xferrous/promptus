# Promptus protocol v1

## Trust boundary

Agent Portal is the trusted broker. It authenticates callers, applies policy, assigns provenance, creates documents, and interprets results. Promptus validates and renders documents, maintains local interaction state, and emits typed outcomes. It performs no network, filesystem, clipboard, process, or policy operation.

## Transport

Messages are MessagePack maps prefixed by a four-byte unsigned big-endian payload length. Frames are limited to 1 MiB. The transport is a private Unix socket. A connection must send `hello` before surface messages.

## Handshake

```json
{
  "type": "hello",
  "protocol_versions": [1],
  "catalog_ids": ["dev.ash.promptus/core/1"]
}
```

The renderer returns the selected version, catalogs, and renderer features.

## Surface lifecycle

### Immutable interaction

```text
present_surface
  -> surface_ready
  -> exactly one surface_result
```

After `surface_ready`, an immutable interaction cannot be updated. Its result includes the exact presented revision. Closing, cancelling, timeout, disconnect, malformed data, and renderer failure never imply acceptance.

### Mutable status

```text
present_surface(revision N)
  -> surface_ready(revision N)
present_surface(revision N+1)
  -> atomic replacement
```

Revisions must increase. Mutable status surfaces cannot contain actions.

## Document

```text
SurfaceDocument
  protocol_version
  surface_id
  revision
  catalog_id
  mode
  presentation
  root
  elements[]
  initial_state{}
  deadline_unix_ms?
```

Elements form a rooted directed graph through explicit child IDs. V1 requires every element to be reachable and rejects cycles and missing references.

## Presentation

Presentation is outside the component catalog because it controls native window behavior:

- kind: `dialog`, `chooser`, `progress`, `notification`, `indicator`
- attention: `passive`, `normal`, `required`
- placement: `center`, `top`, `top_right`, `bottom`, `bottom_right`
- modality: `modeless`, `blocking`
- layer shell: `never`, `prefer`, `require`
- dismissibility and bounded width
- trusted title and subtitle

The renderer, not the document, chooses exact colors, focus behavior, spacing, action order, and compositor fallback.

## Core catalog

### Structure

- `stack`
- `inline`
- `group`
- `scroll`
- `action_bar`

### Content

- `heading`
- `text`
- `definition_list`
- `code_block`
- `notice`
- `divider`
- `resource_summary`

### Fields

- `text_input`: short text, long text, or integer
- `checkbox`
- `choice_group`: single or multiple

### Status

- `progress_bar`
- `spinner`
- `status`

### Actions

- `button`

Action roles are semantic: `cancel`, `accept`, `destructive`, `secondary`, and `help`. The renderer owns their visual and keyboard semantics.

## State and submission

Fields own absolute JSON Pointer-like paths. State never streams while the user edits it. A non-cancel button explicitly lists the paths it submits. The renderer returns only those paths.

```json
{
  "type": "surface_result",
  "surface_id": "permission.clipboard.42",
  "revision": 1,
  "outcome": {
    "type": "submitted",
    "action_id": "allow",
    "source_element_id": "allow",
    "values": {
      "/grant/duration": "once"
    },
    "timestamp_unix_ms": 1785699999000
  }
}
```

Cancellation has no `values` member.

## Conditions

V1 supports only:

- equality
- presence
- boolean negation
- all
- any

Conditions may control field visibility and action enablement. They cannot execute functions or perform side effects.

## Failure behavior

The renderer rejects the complete surface for:

- unsupported protocol or catalog
- duplicate or malformed IDs
- missing root or children
- cycles or unreachable elements
- unknown element variants
- invalid state paths or forbidden prototype-oriented segments
- initial state not owned by a field
- type mismatch
- duplicate actions or bindings
- cancel actions attempting to submit values
- status surfaces containing actions
- resource-limit violations

The Portal must independently validate every submitted value before interpreting an action.
