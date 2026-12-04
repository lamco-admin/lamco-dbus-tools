# Mirrored sources

The capture format's code is owned by lamco-dsi-tools and mirrored here by
`scripts/mirror-capture-format`. These files are never edited in this repository: A change to the
format is made in lamco-dsi-tools and mirrored. `scripts/mirror-capture-format --check` fails
when a file here differs from this table.

**Canonical source:** lamco-dsi-tools, https://github.com/lamco-admin/lamco-dsi-tools.

**Commit:** `61fa088cf8a858c2b0dcda1c10579f938e3d7b79`, the release tag `v0.4.0`

**Mirrored:** 2026-12-04.

| File here | File there | SHA-256 |
|---|---|---|
| `src/record.rs` | `src/record.rs` | `f007ec7280b881a4d56785ec6bfc2bbd7c2069c47984fbc7eabe63c72b05475d` |
| `src/timing.rs` | `src/timing.rs` | `f20b839663c4a06e95c7e99d7e8b7e2147d243149a5d7b9b9a22c8eaebf796c6` |
| `src/capture.rs` | `src/capture.rs` | `08f16fba603306afa5d57589d2946d3bde9abbed63f1752bcc2baf9eeae796c7` |
| `src/capture_stream.rs` | `src/capture_stream.rs` | `00dedb2b70fb7e0af2c5304baa16b80a54416a0b81294d88fb77bccbd76e99ca` |
| `src/fault.rs` | `src/fault.rs` | `77ed4c7232418ae1e13ea90bec349491b50524cb8cd09d95bd477e22e6fc0447` |
| `src/help_core.rs` | `src/help_core.rs` | `cc94425b79421d306d9606b9cf763e42298a4f78206c543b300741274bd2e8f0` |

A mirrored file may use another mirrored file and nothing else of the toolkit that owns it. That
toolkit holds the same list and a test that fails when one of these files gains a build-feature
condition, a path outside the list, or a name specific to the desktop.
