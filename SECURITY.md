# Security model

## Assumptions

- Agent Portal is trusted and runs as the desktop user.
- The agent or VM cannot access the host user's runtime directory or Promptus socket.
- Promptus and Agent Portal agree on the fixed v1 catalog.
- Portal revalidates all outcomes before granting access or performing an operation.

Promptus does not defend against a fully compromised host desktop account.

## Controls in this proof of concept

### Transport

- If no daemon socket exists, the requesting CLI runs the renderer in-process for that request. This path exposes no listener and cannot outlive the requesting process.
- Socket directory mode `0700`.
- Socket mode `0600`.
- Existing non-socket paths are never replaced.
- Linux peers must have the daemon's effective UID through `SO_PEERCRED`.
- Frames are length-prefixed and capped at 1 MiB.
- Clients must negotiate protocol v1 before presenting surfaces.

### Document validation

- Only a compiled-in catalog is accepted.
- Unknown enum/component fields fail deserialization.
- Component IDs, action IDs, state paths, graph structure, field ownership, value types, and conditions are checked before display.
- Element count, child count, graph depth, text, state, option, window width, and frame size are bounded.
- `__proto__`, `prototype`, and `constructor` state segments are forbidden.
- A malformed document is never partially rendered.

### Interaction safety

- Security-relevant interactions are immutable after becoming ready.
- Every result contains the presented surface ID and revision.
- Renderer-controlled action roles determine styling.
- Cancel actions cannot return field values.
- Non-cancel actions return only explicitly allowlisted bindings.
- Unknown, missing, invalid, timed-out, or closed interactions do not produce acceptance.
- Required and destructive UI uses renderer-owned trusted chrome.
- Requester/external content has renderer-controlled provenance styling.

### Side effects

The catalog contains no URLs, arbitrary media, scripts, arbitrary expressions, callbacks, shell commands, filesystem paths, networking, clipboard access, navigation, or renderer-defined plugin execution.

## Integration requirements

Agent Portal must:

1. Construct every document itself rather than forwarding arbitrary renderer documents from an agent.
2. Assign provenance based on authenticated origin.
3. Keep security-critical summaries in authority-provenance elements.
4. Compare the returned revision with the still-current request.
5. Revalidate action IDs, submitted paths, values, and policy.
6. Treat socket disconnect, daemon crash, timeout, unknown outcomes, and parse errors as denial/cancellation.
7. Resolve opaque resource handles itself and scope them to a request/session.
8. Avoid placing secrets in ordinary text fields or initial state.

## Production hardening still required

- Prefer the implemented in-process path, or a socketpair/inherited file descriptor when Portal supervises a separate daemon, eliminating same-UID ambient socket access.
- Sandbox the renderer with no network and minimal filesystem visibility.
- Add fuzzing for MessagePack decoding, document validation, graph traversal, and state transitions.
- Add compositor-driven integration tests for layer-shell focus, close behavior, and fallback.
- Replace the simple text field with GPUI's complete IME/accessibility input path.
- Add explicit protocol-level daemon restart and surface recovery semantics.
- Add audit events on the Portal side; the renderer should not persist sensitive prompt contents.
