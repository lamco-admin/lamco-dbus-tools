# Layers reference

Describes version 0.4.1, with layer 7, the kernel part. The source of truth is `src/layer.rs`.

A layer says how much an action intrudes on the bus it looks at. Every command declares exactly one. A
program holds only commands of the layers listed for it, and tests in `src/layer.rs` hold that.

| Number | Label in help and captures | What happens | Starts a service | Changes state |
|---|---|---|---|---|
| 0 | `files` | Files and `/proc` are read | No | No |
| 1 | `ask the bus` | The bus is asked about itself | No | No |
| 2 | `listen` | The tool becomes a monitor | No | No. It costs the bus a copy of each matching message |
| 3 | `ask a service` | A running service is called, with the no-start flag | No | The service does work to answer |
| 4 | `wake` | A call is made that may start a service | Yes | Yes |
| 5 | `drive` | State is changed, a recording is replayed, load is generated | Possibly | Yes |
| 6 | `interpose` | A relay or proxy stands between one program and the bus | Possibly | The bus sees the relay, not the program |
| 7 | `kernel` | Hooks below the bus | No | No, except a connection refused by a rule given. Needs `CAP_BPF` and `CAP_PERFMON`, and costs every local stream socket on the machine |

## Programs

| Program | Layers it may hold |
|---|---|
| `dbussee` | 0, 1, 2, 3 |
| `dbusdo` | 4, 5, 6 |
| `dbustell` | None |
| `dbuskeep` | 1, 2, 7 |
| `dbussee-monitor` | 2 |

Layer 7 is `dbuskeep kernel` alone. `dbussee record --kernel` reads what it kept, as `record --all` reads
what `dbuskeep run` kept, so `dbussee` stays below it.

## What a layer never means

A layer isn't a permission level and isn't a privilege. Layer 2 on the session bus needs no privilege,
and on the system bus needs root. Privilege is stated separately for each command.
