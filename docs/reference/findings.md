# Findings

Describes version 0.4.2. The source of truth is `CATALOG` in `src/lens/findings.rs`.

A finding is a named, repeatable observation about a capture, worked out from its records. Its identifier
never changes meaning. A finding that's dropped keeps its identifier retired, and a new one gets a new
identifier.

Each finding has:

| Member | Meaning |
|---|---|
| `id` | The identifier: A family and three digits |
| `severity` | `notice` (worth knowing; nothing is wrong by itself) or `problem` (something doesn't work as it should) |
| `title` | What the finding is, in a few words |
| `detail` | What was seen, in this capture's own terms |
| `records` | The indexes, in the capture's `records`, of the records it rests on. Empty when it rests on the capture's header or on how a mechanism ended |

## Families

| Family | About |
|---|---|
| `BUS-` | The bus itself |
| `NAME-` | Names and connections |
| `CALL-` | Calls and their answers, in a recording |
| `SIG-` | Signals, in a recording |
| `ACT-` | Services the bus was asked to start, in a recording |
| `DRIFT-` | Two descriptions of a service's interfaces, compared by `dbustell drift` |
| `SBX-` | Sandboxes: What each is granted on the buses, and what its proxy does |
| `POL-` | Bus policy files, as each implementation reads them |
| `AUD-` | What's behind each name: Its unit, its permission actions, its owner |
| `INS-` | The instrument and the capture |


## The catalog

| Id | Severity | Title | When |
|---|---|---|---|
| `BUS-001` | notice | No bus answered | No connection could be made to the bus. The detail says why. It's a notice because no bus is a fact about a machine, and the capture says so |
| `BUS-002` | notice | Which program is the bus could not be told | The bus gave no process for itself, or a process this build doesn't know as a bus |
| `BUS-003` | notice | This dbus-daemon has the monitoring flaw fixed in 1.16.4 | The bus is dbus-daemon of a version before 1.16.4 that no package owns, so an upstream build. Before that version, an unprivileged user could crash a system bus while a privileged monitor was attached to it (CVE-2026-120749). It matters when the bus is a system bus and someone monitors it with privilege, which the toolkit's helper refuses to do on such a version. A distribution's package of such a version gives `BUS-006` instead, since 2026-12-09 |
| `BUS-004` | notice | dbus-broker took messages to anyone for a rule naming a destination | The bus is dbus-broker and the recording's rules name a `destination`, applied by the bus or by the service reading rules as the bus does. dbus-broker 37 never applies a rule's `destination` (`docs/reference/match-rules.md`), so each such rule took every message the rest of it takes. `--service NAME` is `sender='NAME'` or `destination='NAME'`, so it took everything. Not raised when the service applied the rules as the specification reads them (`--rules-as-specified`). Since 2026-12-01 |
| `BUS-005` | problem | This dbus-daemon is an upstream build without the reply fixes of 1.16.6 | The bus is dbus-daemon of a version before 1.16.6 that no package owns. The bus takes a signal or a method call carrying a pending call's serial as the call's reply and then refuses the true answer (CVE-2026-143952), and libdbus of the same release takes such a message as the answer (CVE-2026-143951): On a system bus, a service can forge answers to the callers it serves. `CALL-006` finds such messages in a recording. Since 2026-12-09 |
| `BUS-006` | notice | This dbus-daemon's upstream version predates fixes its package may carry | The bus is dbus-daemon of a version before 1.16.4 or 1.16.6 from a distribution's package, or one whose package couldn't be read. Distributions carry fixes under the upstream version they patched (Debian 12's 1.14.10-1~deb12u2 and Ubuntu 24.04's 1.14.10-4ubuntu4.2 have both), so the detail names the package and its release, whose own changelog or security notices say whether it has them. The package is asked of dpkg, rpm and pacman. Since 2026-12-09 |
| `NAME-001` | notice | The bus would not say who is behind a connection | The bus refused the credentials of one or more connections. The records are those connections |
| `NAME-002` | notice | A name has connections waiting to take it | A well-known name has connections queued behind its owner. Two programs that each want one name, such as two notification daemons, show here |
| `NAME-003` | notice | A name changed hands | In a recording, a well-known name passed from one owner straight to another. The records are the changes |
| `NAME-005` | problem | A connection isn't reading what's sent to it | The bus's counters, polled by `stats` or `record --stats`, held 1 MiB or more for one connection at a poll, or 64 KiB or more and growing at every poll over three or more. A program that stops reading makes the bus hold what's sent to it, and past the bus's limit stall its senders or cut them off. The lifetime peak dbus-daemon counts isn't used |
| `NAME-004` | notice | A name was lost and not retaken | In a recording, a well-known name had an owner and had none when the recording ended. A service that crashed and wasn't started again shows here |
| `CALL-001` | problem | Calls were left without an answer | A call that asked for a reply had none when the recording ended, after waiting 1 s or more. The records are the calls. Its caller may have given up, which never shows on the bus |
| `CALL-002` | problem | Callers wait on each other in a ring | Unanswered calls form a ring: Each caller waits on the next, and the last on the first, so none can answer. One finding for each ring. The records are the calls in it |
| `CALL-003` | problem | The bus answered for a service that never did | The bus answered a call to a service with `org.freedesktop.DBus.Error.NoReply`: The service left the bus without answering, or the call passed a time limit of the bus's, such as dbus-daemon's `reply_timeout` |
| `CALL-004` | notice | The bus refused or couldn't deliver calls | The bus answered a call to a service itself with any other error: `AccessDenied` when its policy refused, `ServiceUnknown` when nothing owns the name and nothing can start it, and the like. With the journal, the detail quotes the bus's own line about a refusal |
| `CALL-005` | notice | A call took a second or more | An answered call took 1 s or more, from the bus passing it on to the bus passing on its answer. The detail names the slowest |
| `CALL-006` | problem | A message was sent to a caller as though it answered its call | In a recording, a signal or a method call carried a pending call's serial as its reply serial and went to the caller, or a return or an error to a call came from a connection other than the one the call reached. libdbus before 1.16.6 takes the first kind as the answer (CVE-2026-143951), and dbus-daemon before 1.16.6 takes it as the reply and then refuses the true answer (CVE-2026-143952). A recording holds such a message whether the bus delivers it or not, since a monitor sees it first, so the detail says what this bus does with it, as measured: dbus-daemon 1.16.6 drops it, and dbus-broker 37 delivers a signal or a method call carrying a reply serial. Every bus measured drops a return from another connection. Neither kind is counted as the call's answer. The records are each call and the message. Since 2026-12-09 |
| `DRIFT-001` | problem | An interface was removed | Breaking: A client of it finds nothing |
| `DRIFT-002` | problem | A method was removed | Breaking |
| `DRIFT-003` | problem | A signal was removed | Breaking: A client subscribed hears nothing |
| `DRIFT-004` | problem | A property was removed | Breaking |
| `DRIFT-005` | problem | A method's or signal's arguments changed | Breaking: Added, removed, retyped or moved between in and out. The detail gives both signatures |
| `DRIFT-006` | problem | A property's type changed | Breaking |
| `DRIFT-007` | problem | A property's access was narrowed or changed | Breaking: Any change but `read` or `write` to `readwrite` |
| `DRIFT-008` | problem | Whether a method replies changed | Breaking: `org.freedesktop.DBus.Method.NoReply` added or removed |
| `DRIFT-009` | problem | A property's change signal changed in a way old clients rely on | Breaking: `EmitsChangedSignal` to `false` or `const` from one that notifies, `true` to `invalidates` and back, `const` to anything else |
| `DRIFT-010` | problem | An object was removed | Breaking, with `--objects` between two live trees |
| `DRIFT-011` | notice | Added or widened: Old clients are unaffected, new ones need the new version | An interface, member or object added, access widened to `readwrite`, `EmitsChangedSignal` from `false` |
| `DRIFT-012` | notice | Renamed, deprecated or annotated: Nothing on the wire changed | An argument renamed where both sides name it, deprecation set or cleared, a C symbol changed |
| `ACT-001` | problem | A service failed to start | A start the bus was asked for ended without the name being taken. The detail gives the reason in the words of whoever logged it, dbus-daemon or the service manager, or else the error the request was answered with. A request for a name nothing provides is `ACT-003` instead |
| `ACT-002` | notice | A service took a second or more to start | From the request to the name being taken, 1 s or more on the recorder's clock, with when the start began by the journal and how far each figure can be wrong |
| `ACT-003` | problem | A call asked for a name nothing provides | The bus answered `ServiceUnknown`: No connection owned the name and no service file provided it. A `StartServiceByName` counts only when the name had no owner then, since dbus-broker answers it `ServiceUnknown` for any name without a service file, owned or not. One finding, naming each such name. A sandbox's proxy gives the same error for a name it hides, which a recording of the bus doesn't see |
| `ACT-004` | notice | A service was started for a caller that didn't wait for it | The caller's connection closed after it asked and before the name was taken |
| `ACT-005` | problem | A service started before the activation environment was complete | An `UpdateActivationEnvironment` the bus took after the service took its name: The service runs without what it set. The detail names the variables; a recording keeps their names, never their values. A service already running when the recording began can't be judged |
| `ACT-006` | notice | A service was started outside the unit meant for it | dbus-daemon ran the program itself, or dbus-broker's launcher in a unit of its own, though the service manager has a unit for the name: `dbus-NAME.service`, or `NAME.service` with `BusName=` the name. The service file lacks `SystemdService=`, so the unit's settings didn't apply |
| `SIG-001` | notice | A signal came in a storm | One sender sent 100 or more of one signal at one path within one second. One finding for each such kind |
| `POL-001` | problem | An allow with no destination opens an interface to every service | A file added to the system bus allows a `send_interface`, `send_member` or `send_path` to every user with no `send_destination`, so to every service. Lintian's `dbus-policy-without-send-destination` |
| `POL-002` | problem | Every user may send to every name on the system bus | A file added to the system bus allows `send_destination="*"` to every user |
| `POL-003` | problem | Every user may own a name on the system bus | A file added to the system bus allows `own` or `own_prefix` to every user, who can then stand in for the service |
| `POL-004` | notice | A policy file reads differently on the two bus implementations | One for each file: Its rules dbus-broker drops or widens, its denies by interface that dbus-daemon also applies to a call with no interface, its exact `own` rules that dbus-broker also applies below the name |
| `POL-005` | notice | A policy block for a user or group this machine lacks is dropped whole | Its rules, a deny among them or not, don't apply |
| `POL-006` | notice | An at_console block, decided only at run time | Whether a user has a seat isn't in the files; dbus-broker marks the context deprecated |
| `POL-007` | problem | A bus refuses its configuration, or a file isn't well-formed | The implementation named wouldn't start, or a file was read only up to an error |
| `AUD-001` | problem | A root service every user may call, with little hardening | A name every user may call whole that runs as root and whose unit scores 9 or worse, or wasn't scored |
| `AUD-002` | notice | Permission actions any client is granted without a prompt | One for each service, its actions with `allow_any` `yes` listed. Whether each only reads isn't in the files |
| `AUD-003` | notice | A root service's actions granted to active local users without a prompt | Its actions with `allow_active` `yes` |
| `AUD-004` | problem | A system service file whose name isn't its bus name | dbus-daemon's activation helper finds a service by its file's name. Lintian's `dbus-system-service-wrong-name` |
| `AUD-005` | notice | Permission files the audit couldn't read | Directories and rules files the auditing user can't read, such as `/etc/polkit-1/rules.d` |
| `AUD-006` | notice | Session bus names that amount to running code or reading files as the user | On a session bus audit: The service manager, the host-command service, the keyring, the settings store, the accessibility bus, the file services and shell extensions, with who holds each |
| `AUD-007` | notice | A name owned by another unit than the files give | The live owner's process is in another unit than the service file or unit names |
| `SBX-001` | problem | A sandbox is granted a way out of it | A Flatpak application's grant reaches a service whose purpose undoes the sandbox, at `talk` or `own`, directly or through a name with `.*`: The host-command service `org.freedesktop.Flatpak`, the service manager `org.freedesktop.systemd1`, the permission store, the desktop shell `org.gnome.Shell`, the settings store `ca.desrt.dconf`, the file-access services `org.gtk.vfs.*`; or the session or system bus socket itself. One finding for each application. Firejail profiles that leave the session bus whole are counted in one finding, since most shipped profiles do |
| `SBX-002` | problem | A running application's proxy enforces other options than its files give | A running instance's proxy options, read back, aren't the ones built from its files. A command line given to `flatpak run`, or a change to the files since it started, does it. The detail names what it has and lacks |
| `SBX-003` | problem | The host's proxy failed a probe for a known flaw | A capture of `dbusdo sandbox probe` holds a flaw probe that found the flaw: CVE-2026-34080, CVE-2026-93676 or CVE-2026-94422 |
| `SBX-004` | notice | A grant the application wasn't seen to use | From `dbustell sandbox` with a recording of the same time: A name granted at `talk` or `own` that the application's connections neither called nor took. A grant used only now and then looks the same, so it's a notice |
| `SBX-005` | notice | A proxy's options couldn't be read back | The file a running proxy was given its options in couldn't be read, with why |
| `SBX-006` | problem | The host's proxy and the evaluator of its filter disagreed | A capture of a probe in which the proxy decided some probes otherwise than the toolkit's evaluator: A flaw the behavior probes don't cover, or a change to the filter this version doesn't model |
| `INS-001` | notice | The capture does not fully name its clock | The machine, the boot or the clock's id is missing, so this capture's times can't be set against another's |
| `INS-002` | notice | The recording ended before it was asked to | The recorder detached itself, because more than its budget waited to be written, or the bus cut it off. The capture is whole up to there |
| `INS-003` | problem | Messages are missing from the recording | Some positions in what the monitor read have no record. No test has seen this; it would mean the instrument lost messages |
| `INS-004` | notice | The times are another tool's wall clock | The capture was imported from a standard capture file, whose stamps are its writer's wall clock, which can jump |

The thresholds (1 s, 100 a second) are constants in `src/lens/findings.rs` and `src/lens/signals.rs`.

## What a finding is not

- **Not a verdict on the machine.** A finding says what the capture shows. `dbustell` says nothing of what
  a capture didn't look at.
- **Not built from the summary.** `check` writes a summary into its capture, and `dbustell` passes over it
  and reads the records.
