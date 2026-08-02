# Promptus

Promptus is a proof-of-concept secure native prompt renderer for Agent Portal. It consists of:

- `promptus-core`: domain-independent protocol types, validation, conditions, framing, and limits.
- `promptusd`: a standalone GPUI renderer daemon with Wayland layer-shell and normal-window fallback.
- `promptus`: a validator/demo/client CLI.

The renderer does **not** understand permissions, shell commands, GitHub, VMs, or Portal policy. It renders a constrained interaction document and returns one typed outcome.

## Implemented

- Private Unix socket with mode `0600` and Linux `SO_PEERCRED` checks.
- Length-prefixed MessagePack frames with a 1 MiB limit.
- Protocol and fixed-catalog negotiation.
- Atomic surface validation before display.
- Flat ID-addressed element graph with cycle, reachability, depth, count, text, and state limits.
- Immutable interaction and monotonically revised mutable-status surfaces.
- Trusted/requester/external content presentation.
- Renderer-controlled accept, cancel, destructive, secondary, and help action styling.
- Local text, integer, checkbox, single-choice, and multiple-choice state.
- Declarative visibility and enabled conditions.
- Submit allowlists: cancellation returns no form values.
- Renderer validation plus integer coercion on submit.
- Deadline-driven fail-closed timeout outcomes.
- Dialog, chooser, progress, notification, and active-indicator presentations.
- Layer-shell attempt with normal GPUI window fallback.
- Eight golden example documents.

## Build

```sh
nix develop
cargo test --workspace
cargo build --workspace
```

GPUI is pinned to Zed commit `66ed3027b8ca7fed0feeee91d1ce6346ccd4ac39` because layer-shell support is newer than the published GPUI 0.2.2 API.

## Screenshots

### Overview

![Contact sheet showing every Promptus example](screenshots/contact-sheet.png)

### Individual examples

| Permission | Destructive confirmation |
| --- | --- |
| ![Permission prompt](screenshots/permission.png) | ![Destructive confirmation](screenshots/destructive.png) |

| Command review | Form |
| --- | --- |
| ![Command review](screenshots/command-review.png) | ![Form](screenshots/form.png) |

| Resource chooser | Progress |
| --- | --- |
| ![Resource chooser](screenshots/chooser.png) | ![Progress surface](screenshots/progress.png) |

| Notification | Active-access indicator |
| --- | --- |
| ![Notification](screenshots/notification.png) | ![Active-access indicator](screenshots/indicator.png) |

Regenerate all screenshots and the contact sheet with:

```sh
nix run .#screenshots
```

A subset can be regenerated directly from the development shell:

```sh
nix develop --command ./scripts/generate-screenshots.sh indicator
```

## Run

A persistent renderer daemon is optional. The client first tries the normal Unix socket. If no daemon is listening, it starts GPUI in the client process, serves only that request, and tears down the renderer when the request window exits.

Therefore this works directly:

```sh
nix develop --command cargo run -p promptus-cli -- demo permission
nix develop --command cargo run -p promptus-cli -- demo destructive
nix develop --command cargo run -p promptus-cli -- demo command-review
nix develop --command cargo run -p promptus-cli -- demo form
nix develop --command cargo run -p promptus-cli -- demo chooser
nix develop --command cargo run -p promptus-cli -- demo progress
nix develop --command cargo run -p promptus-cli -- demo notification
nix develop --command cargo run -p promptus-cli -- demo indicator
```

For repeated or concurrently managed surfaces, start the persistent daemon first:

```sh
nix develop --command cargo run -p promptusd
```

The same client commands will discover and use it. Connection failures other than “not found” or “connection refused” remain errors and do not silently bypass the configured socket.

Validate without displaying:

```sh
cargo run -p promptus-cli -- validate fixtures/permission.json
```

Present an arbitrary validated document:

```sh
cargo run -p promptus-cli -- present path/to/document.json
```

The default socket is `$XDG_RUNTIME_DIR/promptus/promptusd.sock`, or `/tmp/promptus-$UID/promptusd.sock` when no runtime directory is available.

## Proof-of-concept limitations

- The text field intentionally implements only basic append/backspace input. A production renderer should use GPUI's full `EntityInputHandler` API for IME, selection, clipboard, cursor movement, and accessibility.
- Renderer availability and layer-shell capability are currently discovered optimistically at runtime by attempting the preferred window and falling back.
- Mutable surfaces are replaced atomically but there is not yet persistent replay after daemon restart.
- Opaque resource handles are demonstrated as broker-provided choices; interactive nested picker RPC is reserved for a later catalog version.
- The Portal integration and matching OCaml protocol types are not part of this standalone repository yet.
- An embedded mutable status surface naturally keeps its client process alive until the surface is closed or the process is terminated; there is deliberately no detached renderer lifetime.

See [`docs/PROTOCOL.md`](docs/PROTOCOL.md) and [`SECURITY.md`](SECURITY.md).
