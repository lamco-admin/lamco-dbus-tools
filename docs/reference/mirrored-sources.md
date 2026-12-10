# Mirrored sources

The capture format's code is owned by lamco-dsi-tools and mirrored here by
`scripts/mirror-capture-format`. These files are never edited in this repository: A change to the
format is made in lamco-dsi-tools and mirrored. `scripts/mirror-capture-format --check` fails
when a file here differs from this table.

**Canonical source:** lamco-dsi-tools, https://github.com/lamco-admin/lamco-dsi-tools.

**Commit:** `8a6d481c54a3ae0c6cda347046e82f1e06a8cd39`, the release tag `v0.5.0`

**Mirrored:** 2026-12-10.

| File here | File there | SHA-256 |
|---|---|---|
| `src/record.rs` | `src/record.rs` | `f007ec7280b881a4d56785ec6bfc2bbd7c2069c47984fbc7eabe63c72b05475d` |
| `src/timing.rs` | `src/timing.rs` | `cfcc7b7dde369a201bdac387bc2ff67406a7ad2a6e47a0ab8cb931aa3fb9838f` |
| `src/capture.rs` | `src/capture.rs` | `1e5f15e407f97b9269f27e1dce6d05acc61c2e67bcad7cad2d4792c908d0c027` |
| `src/capture_stream.rs` | `src/capture_stream.rs` | `7b0944cdee3172b9ef310f34048f7d8e6f005cd999750a94a6c396b66503416c` |
| `src/fault.rs` | `src/fault.rs` | `77ed4c7232418ae1e13ea90bec349491b50524cb8cd09d95bd477e22e6fc0447` |
| `src/help_core.rs` | `src/help_core.rs` | `cc94425b79421d306d9606b9cf763e42298a4f78206c543b300741274bd2e8f0` |

A mirrored file may use another mirrored file and nothing else of the toolkit that owns it. That
toolkit holds the same list and a test that fails when one of these files gains a build-feature
condition, a path outside the list, or a name specific to the desktop.
