//! This toolkit's help data: Its categories, each program's registry of
//! commands, and the prose around them.
//!
//! The entry type and the formatters are `help_core`, mirrored from
//! lamco-dsi-tools. Everything a person reads through `--help`, `help`
//! and `help <cmd>`, and every man page, comes from the registries here, so
//! none of them can say something the others don't.

use std::fmt::Write;

use crate::help_core::{
    CommandDoc, HelpCategory, HelpPages, Maturity, command_listing, command_table,
};
use crate::layer::Program;

/// What the toolkit groups its commands by. A category is added with the
/// first command that is in it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Category {
    /// Questions to a bus about itself and about who is on it.
    Bus,
    /// Listening to a bus's traffic.
    Listen,
    /// Readings of a stored capture.
    Report,
    /// What shapes a chain of commands and isn't itself an act on a bus.
    Scripting,
    /// Help and what a program says of itself.
    Info,
}

impl HelpCategory for Category {
    const ORDER: &'static [Self] = &[
        Self::Bus,
        Self::Listen,
        Self::Report,
        Self::Scripting,
        Self::Info,
    ];

    fn label(self) -> &'static str {
        match self {
            Self::Bus => "The Bus",
            Self::Listen => "Listening",
            Self::Report => "Reports",
            Self::Scripting => "Scripting",
            Self::Info => "Info",
        }
    }
}

/// What every command that looks at a bus needs, and takes.
const BUS_NEEDS: &str = "A bus: The session bus by default, the system bus with `--bus system`, the \
                         accessibility bus with `--bus a11y`, or any bus by its address with `--address`. \
                         No privilege: The questions are ones a bus answers anyone.";
const BUS_ARGS: &[(&str, &str)] = &[
    (
        "--bus <session|system|a11y>",
        "Which bus to look at. Default: session. `a11y` is the accessibility bus, whose address is read \
         from AT_SPI_BUS_ADDRESS or else asked of org.a11y.Bus on the session bus, with the no-start \
         flag: That one call goes to a service, and the capture says so.",
    ),
    (
        "--address <address>",
        "A bus by its address, such as `unix:path=/run/user/1000/bus`. It takes the place of `--bus`.",
    ),
    ("--out <file>", "Write the capture to this file."),
    (
        "--json",
        "Print the capture on standard output in place of the text.",
    ),
];

/// What every command that reads a capture takes.
/// A capture and the `JUnit` report of its findings.
const JUNIT_ARGS: &[(&str, &str)] = &[
    (
        "<capture>",
        "A capture file a dbussee command wrote, or `-` for standard input.",
    ),
    (
        "--junit <file>",
        "Also write the findings as a JUnit report: A case for each, a problem failing it and a notice not.",
    ),
];

const CAPTURE_ARGS: &[(&str, &str)] = &[
    (
        "<capture>",
        "A capture file a dbussee command wrote, or `-` for standard input.",
    ),
    ("--json", "Print the reading as JSON."),
];

/// One entry of a registry.
pub(crate) type Doc = CommandDoc<Category>;

/// The `help` entry of a program, which differs between programs only in its
/// examples.
const fn help_entry(examples: &'static [&'static str]) -> Doc {
    Doc {
        name: "help",
        aliases: &[],
        category: Category::Info,
        summary: "Every command in detail, or one command or group in full",
        syntax: "help [<command> | <group>]",
        args: &[(
            "[<command> | <group>]",
            "A command or a group of commands. Without one, every command is listed.",
        )],
        examples,
        needs: "Nothing. It reads no bus and no file.",
        permission_dialog: false,
        needs_privilege: false,
        side_effects: false,
        notes: "Three forms of help come from one registry: `--help` gives the flags and a table of \
                commands, `help` gives every command with its syntax, and `help <command>` gives one \
                command in full. On a name it doesn't know, it says so and lists the names it does.",
        layer: None,
        maturity: Some(Maturity::Stable),
    }
}

/// The flags every listening command takes, as `record` describes them.
const LISTEN_ARGS: &[(&str, &str)] = &[
    (
        "--service <name>",
        "A name whose traffic to take both ways. May be given more than once.",
    ),
    (
        "--match <rule>",
        "A match rule as the bus reads it. May be given more than once.",
    ),
    ("--all", "Every message on the bus. Never the default."),
    (
        "--bodies <length|hash|decoded|raw>",
        "How much of each body to keep. Default: length.",
    ),
    (
        "--budget <MiB>",
        "What may wait before the listener detaches itself, as for record.",
    ),
    ("--accept-known-flaw", "As for record."),
    (
        "--helper",
        "As for record: dbussee-monitor reads and guards in a process of its own.",
    ),
    (
        "--no-keep",
        "As for record: This command's own monitor, even when dbuskeep keeps the bus.",
    ),
    (
        "--rules-as-specified",
        "As for record: dbuskeep applies --service and --match as the specification reads them.",
    ),
    (
        "--bus, --address, --out, --json",
        "As for every command that looks at a bus. --out writes the capture.",
    ),
];

const WATCH: Doc = Doc {
    name: "watch",
    aliases: &[],
    category: Category::Listen,
    summary: "Show the bus's traffic as it happens, a line for each message",
    syntax: "watch (--service <name> | --match <rule> | --all) [--duration <seconds>] [--bodies <length|hash|decoded|raw>] [--budget <MiB>] [--helper] [--accept-known-flaw] [--no-keep | --rules-as-specified]",
    args: LISTEN_ARGS,
    examples: &[
        "dbussee watch --service org.freedesktop.Notifications",
        "dbussee watch --all --bodies decoded --duration 10",
        "dbussee --json watch --match \"type='error'\" | jq .record.payload",
    ],
    needs: BUS_NEEDS,
    permission_dialog: false,
    needs_privilege: false,
    side_effects: false,
    notes: "The same listener and guard as record, printing each message instead of keeping it: Its time since \
            the start, its type, sender and destination, and its path, member and signature, or what it replies \
            to. --duration 0, the default, watches until Ctrl-C. The lines go to standard output and how it ended \
            to standard error, so a pipe gets only the lines; a pipe closed early, as by head, ends it and it \
            exits 0. With --json each line is one record, as a stream holds it. A terminal that stops reading, \
            as Ctrl-S stops one, makes the listener detach itself past its budget, as for record, and Ctrl-Z ends \
            it.",
    layer: Some("listen"),
    maturity: Some(Maturity::Beta),
};

const PENDING: Doc = Doc {
    name: "pending",
    aliases: &[],
    category: Category::Listen,
    summary: "Listen a short time, then show the calls still waiting for a reply and who waits on whom",
    syntax: "pending (--service <name> | --match <rule> | --all) [--duration <seconds>] [--bodies <length|hash|decoded|raw>] [--budget <MiB>] [--helper] [--accept-known-flaw] [--no-keep | --rules-as-specified]",
    args: LISTEN_ARGS,
    examples: &[
        "dbussee pending --all",
        "dbussee pending --service org.freedesktop.portal.Desktop --duration 10",
    ],
    needs: BUS_NEEDS,
    permission_dialog: false,
    needs_privilege: false,
    side_effects: false,
    notes: "Records for --duration seconds (default 5), then reads the recording: Each call with no reply when it \
            ended, how long it had waited, and who it waits on, a well-known name resolved to whoever owned it \
            when the call was made. A reply is matched to its call exactly, by the caller's unique name and \
            serial. Calls that wait on a caller that is itself waiting are shown as chains, and callers that wait \
            on each other as rings, where none can answer. It can't see a call made before it began listening, \
            and a call whose reply the rules didn't take looks as if it waits: --service and --all take replies. \
            The bus's own owner changes are decoded whatever --bodies says, since they hold only names.",
    layer: Some("listen"),
    maturity: Some(Maturity::Beta),
};

const TIMING: Doc = Doc {
    name: "timing",
    aliases: &[],
    category: Category::Report,
    summary: "How long calls took: Each call paired with its answer, as distributions by destination and method",
    syntax: "timing <capture> [--by <both|method|destination>] [--top <n>] [--caller <acts> [--split] | --max-p99 <ms> [--junit <path>]]",
    args: &[
        (
            "<capture>",
            "A capture with messages, as dbussee record writes it, or `-` for standard input.",
        ),
        (
            "--by <both|method|destination>",
            "What to group by. Default: both, a row for each destination and method.",
        ),
        (
            "--top <n>",
            "The most rows to show, the slowest at the 99th percentile first. Default: 20.",
        ),
        (
            "--caller <acts>",
            "The capture dbusdo --out wrote of the same calls. Then each call is joined to its record at the bus by the caller's name and the call's serial, and the two figures are compared: At the caller, at the bus, and both trips across the socket together.",
        ),
        (
            "--split",
            "With --caller, and a recording made with --kernel: Each call followed through the eight stamps the kernel took at the four sockets it crossed, and its time split into the bus's, the service's, the sockets' and the caller's own. Exits 1 when the recording hasn't the kernel's stamps.",
        ),
        (
            "--max-p99 <ms>",
            "Check each group's 99th percentile against this many milliseconds: The groups over it are listed, and the exit status is 1 when any is.",
        ),
        (
            "--junit <path>",
            "With --max-p99: Also write a JUnit report, one case for each group with answered calls, failing where it's over the limit.",
        ),
    ],
    examples: &[
        "dbustell timing rec.json",
        "dbustell timing rec.json --by method --top 5",
        "dbustell --json timing rec.json",
        "dbustell timing rec.json --max-p99 5 --junit timing.xml",
    ],
    needs: "A capture. No bus, no session, no privilege.",
    permission_dialog: false,
    needs_privilege: false,
    side_effects: false,
    notes: "A call is paired with its answer exactly: The call's sender and serial against the answer's destination \
            and reply serial. Each figure runs from the bus passing on the call to the bus passing on its answer, as \
            the recorder read them, so it holds the bus's queueing, the service waking and the service working, and \
            is never pooled with a figure taken at the caller. Every row gives count, minimum, median, 95th and 99th \
            percentile and maximum, by nearest rank. The floor is the shortest call the bus answered itself: Messages \
            read together are stamped close together whatever their true gap, so a figure near the floor says only \
            that the answer came at once. Calls that asked for no reply, and answers whose call isn't in the capture, \
            are counted and left out. A capture imported from a standard file is timed on its writer's wall clock, \
            and the report says so.",
    layer: None,
    maturity: Some(Maturity::Beta),
};

const TELL_PENDING: Doc = Doc {
    name: "pending",
    aliases: &[],
    category: Category::Report,
    summary: "The calls still waiting for a reply when the capture ended, and who waits on whom",
    syntax: "pending <capture>",
    args: CAPTURE_ARGS,
    examples: &[
        "dbustell pending rec.json",
        "dbustell --json pending rec.json",
    ],
    needs: "A capture. No bus, no session, no privilege.",
    permission_dialog: false,
    needs_privilege: false,
    side_effects: false,
    notes: "The same reading as dbussee pending, of a stored capture: Each call with no answer by the end, how long it \
            had waited, and who it waits on, a well-known name resolved to whoever owned it when the call was made. \
            Callers that wait on a callee that is itself waiting are shown as chains, and callers that wait on each \
            other as rings, where none can answer. A call is waiting as of the end, and its caller may have given up, \
            which never shows on the bus; a chain is evidence of a wait, not proof of its cause.",
    layer: None,
    maturity: Some(Maturity::Beta),
};

const ACTIVATION: Doc = Doc {
    name: "activation",
    aliases: &[],
    category: Category::Report,
    summary: "Each start of a service: When it was asked for, began and took its name, or why it failed",
    syntax: "activation <capture>",
    args: CAPTURE_ARGS,
    examples: &[
        "dbustell activation rec.json",
        "dbustell --json activation rec.json",
    ],
    needs: "A capture. No bus, no session, no privilege. A recording made with its journal, as record makes one \
            unless given --no-host, also says when each start began and why one failed.",
    permission_dialog: false,
    needs_privilege: false,
    side_effects: false,
    notes: "A start is asked for with StartServiceByName, or by a call to a name with no owner that the bus can start. \
            Each is followed to the service taking its name, on the recorder's clock, and the figure's uncertainty is \
            the longest the bus took to answer a call to itself, which it answers at once. With the journal, when the \
            bus or the service manager began the start is journald's receipt of its line, on the same machine's \
            monotonic clock, and holds however long journald took to receive it. A failure is given in the words of \
            whoever logged it: dbus-daemon logs its own reason; dbus-broker has the service manager start the \
            service, which logs the exit. What the service itself wrote is shown too.",
    layer: None,
    maturity: Some(Maturity::Beta),
};

const TELL_NAMES: Doc = Doc {
    name: "names",
    aliases: &[],
    category: Category::Report,
    summary: "Who held each name and when, and which changed hands or were lost",
    syntax: "names <capture>",
    args: CAPTURE_ARGS,
    examples: &["dbustell names rec.json", "dbustell --json names rec.json"],
    needs: "A capture. No bus, no session, no privilege.",
    permission_dialog: false,
    needs_privilege: false,
    side_effects: false,
    notes: "Starts from the snapshot a recording takes of who owns each name, then follows every change of owner the \
            bus announced, which a recording always decodes. Says which names changed hands, which were lost and not \
            retaken by the end, and how many connections joined and left. An imported capture holds no snapshot, so \
            its history starts from the first change.",
    layer: None,
    maturity: Some(Maturity::Beta),
};

const ERRORS: Doc = Doc {
    name: "errors",
    aliases: &[],
    category: Category::Report,
    summary: "Errors by name, sender and the call they answered, the bus's own apart",
    syntax: "errors <capture>",
    args: CAPTURE_ARGS,
    examples: &["dbustell errors rec.json"],
    needs: "A capture. No bus, no session, no privilege.",
    permission_dialog: false,
    needs_privilege: false,
    side_effects: false,
    notes: "Three groups: Errors the bus sent about calls to services, which mean it refused a call, couldn't deliver \
            it, or answered for a service that never did (org.freedesktop.DBus.Error.NoReply, when the service left without answering or a time limit passed); errors the bus sent about calls \
            to itself; and errors services sent. Each row names the call it answered when that call is in the capture.",
    layer: None,
    maturity: Some(Maturity::Beta),
};

const SIGNALS: Doc = Doc {
    name: "signals",
    aliases: &[],
    category: Category::Report,
    summary: "Signals by sender and kind: How many, how often, and storms",
    syntax: "signals <capture> [--top <n>]",
    args: &[
        ("<capture>", "A capture file, or `-` for standard input."),
        (
            "--top <n>",
            "The most kinds to show, the busiest second first. Default: 20.",
        ),
    ],
    examples: &[
        "dbustell signals rec.json",
        "dbustell signals rec.json --top 50",
    ],
    needs: "A capture. No bus, no session, no privilege.",
    permission_dialog: false,
    needs_privilege: false,
    side_effects: false,
    notes: "A kind is one sender's signal at one path. For each: How many, how many a second over the recording, the \
            most in any one second, and the bytes of their bodies. 100 or more of one kind in one second is marked a \
            storm. A recording sees only the signals its rules took.",
    layer: None,
    maturity: Some(Maturity::Beta),
};

const COMPARE: Doc = Doc {
    name: "compare",
    aliases: &[],
    category: Category::Report,
    summary: "Two captures compared: What differs in what lasts",
    syntax: "compare <before> <after> [--timing] [--junit <file>]",
    args: &[
        (
            "<before>, <after>",
            "Two capture files, as dbussee observe or record writes them.",
        ),
        (
            "--timing",
            "Also compare each method's median time: A difference when it moved by 2 times or more, with 20 calls or more on each side.",
        ),
        (
            "--junit <file>",
            "Also write the differences as a JUnit report, each a failing case.",
        ),
    ],
    examples: &[
        "dbustell compare monday.json tuesday.json",
        "dbustell compare before.json after.json --timing --junit diff.xml",
    ],
    needs: "Two captures. No bus, no session, no privilege.",
    permission_dialog: false,
    needs_privilege: false,
    side_effects: false,
    notes: "Compares what lasts from one reading to the next: The bus's program, version and features; each well-known \
            name, the program that owns it and how many wait for it; the names that can be started; and, when both \
            are recordings, the methods called and the errors seen. Unique names, process ids, connection counts and \
            timings differ between any two readings of a machine, so they aren't compared, but for timing with \
            --timing. Says whether the two are of one machine and one boot. Exits 0 either way; --junit gives a \
            report a CI system fails on.",
    layer: None,
    maturity: Some(Maturity::Beta),
};

const SCRUB: Doc = Doc {
    name: "scrub",
    aliases: &[],
    category: Category::Report,
    summary: "A capture with its bodies removed and the machine's and users' names replaced",
    syntax: "scrub <capture> [--out <file>]",
    args: &[
        ("<capture>", "A capture file, or `-` for standard input."),
        (
            "--out <file>",
            "Write the scrubbed capture to this file. --json prints it.",
        ),
    ],
    examples: &["dbustell scrub rec.json --out rec-clean.json"],
    needs: "A capture. No bus, no session, no privilege.",
    permission_dialog: false,
    needs_privilege: false,
    side_effects: false,
    notes: "Removes every message body, decoded, raw or hashed, and every stored byte string; the bus's own owner \
            changes are kept, since they hold only names. Removes also the reply values and error text that a \
            `dbusdo` call got back. Removes the host name and replaces it, every user name in \
            a home directory's path, and anything shaped like an email address, wherever they appear. The machine's \
            and boot's ids become a hash, so two scrubbed captures of one machine still compare as one. What it \
            can't find is a person's name written anywhere else, such as in a well-known name or an object path: \
            Read a scrubbed capture before sending it.",
    layer: None,
    maturity: Some(Maturity::Beta),
};

const BUNDLE: Doc = Doc {
    name: "bundle",
    aliases: &[],
    category: Category::Report,
    summary: "The scrubbed capture and every report of it, in one directory, for a bug report",
    syntax: "bundle <capture> --out <dir>",
    args: &[
        ("<capture>", "A capture file, or `-` for standard input."),
        (
            "--out <dir>",
            "The directory to write. It must not exist yet.",
        ),
    ],
    examples: &["dbustell bundle rec.json --out bug-1234 && tar czf bug-1234.tar.gz bug-1234"],
    needs: "A capture. No bus, no session, no privilege.",
    permission_dialog: false,
    needs_privilege: false,
    side_effects: false,
    notes: "Writes capture.json, scrubbed as scrub scrubs it, and the reports of it: health.txt, findings.json, and \
            for a recording timing.txt, pending.txt, names.txt, errors.txt and signals.txt, each written from the \
            scrubbed capture. README.txt says what was scrubbed and what scrubbing can't find.",
    layer: None,
    maturity: Some(Maturity::Beta),
};

const IMPORT: Doc = Doc {
    name: "import",
    aliases: &[],
    category: Category::Report,
    summary: "Read a pcap or pcapng file of D-Bus messages into a capture",
    syntax: "import <file> [--bodies <length|hash|decoded|raw>] [--out <file>]",
    args: &[
        (
            "<file>",
            "A pcapng file, as busctl capture and dbussee record --pcap write, or classic pcap, as dbus-monitor --pcap writes.",
        ),
        (
            "--bodies <length|hash|decoded|raw>",
            "How much of each body to keep. Default: length.",
        ),
        (
            "--out <file>",
            "Write the capture to this file. --json prints it.",
        ),
    ],
    examples: &[
        "dbustell import session.pcapng --out session.json",
        "dbustell --json import monitor.pcap --bodies decoded | dbustell health -",
    ],
    needs: "A file. No bus, no session, no privilege.",
    permission_dialog: false,
    needs_privilege: false,
    side_effects: false,
    notes: "Each packet becomes a record as a recording makes one, read by the same header reader, which keeps \
            header fields this build doesn't know. A packet's stamp is kept as the writing tool's wall clock, \
            which can jump. The file says nothing of which machine it came from, holds no snapshot of who owned \
            which name, and doesn't say what its writer was asked to record, and the capture says so. A file \
            that isn't a D-Bus capture is refused whole, and dbustell exits 2.",
    layer: None,
    maturity: Some(Maturity::Beta),
};

const EXPORT: Doc = Doc {
    name: "export",
    aliases: &[],
    category: Category::Report,
    summary: "Write a capture's messages to a pcapng file, for Wireshark and Bustle",
    syntax: "export <capture> --out <file>",
    args: &[
        ("<capture>", "A capture file, or `-` for standard input."),
        ("--out <file>", "The pcapng file to write."),
    ],
    examples: &["dbustell export rec.json --out rec.pcapng"],
    needs: "A capture. No bus, no session, no privilege.",
    permission_dialog: false,
    needs_privilege: false,
    side_effects: false,
    notes: "Each message is rebuilt from its record: The header from its fields, in the order the specification \
            numbers them, and the body from its bytes. A message whose body wasn't kept as bytes is left out and \
            counted, so record with --bodies raw to export everything; one with no body is always written. A \
            sender may have written the header's fields in another order, so the bytes can differ from the ones \
            sent while every value is the same. For the exact bytes, record with --pcap. Stamps are each \
            message's arrival turned into the wall clock with the one offset the capture's end gives. Exits 1 \
            when a capture holding messages gave none to write.",
    layer: None,
    maturity: Some(Maturity::Beta),
};

const STATS: Doc = Doc {
    name: "stats",
    aliases: &[],
    category: Category::Bus,
    summary: "The bus's counters, polled, and what each connection has waiting to be read",
    syntax: "stats [--count <n>] [--every <seconds>] [--top <n>]",
    args: &[
        ("--count <n>", "How many polls. Default: 1."),
        (
            "--every <seconds>",
            "Seconds between polls. A fraction is allowed. Default: 1.",
        ),
        (
            "--top <n>",
            "The most connections to show, the most held for first. Default: 20.",
        ),
        (
            "--bus, --address, --out, --json",
            "As for every command that looks at a bus. --out writes the capture.",
        ),
    ],
    examples: &[
        "dbussee stats",
        "dbussee stats --count 10 --every 0.5",
        "dbussee --json stats --count 3",
    ],
    needs: BUS_NEEDS,
    permission_dialog: false,
    needs_privilege: false,
    side_effects: false,
    notes: "Asks the bus's own statistics interface. dbus-daemon gives its totals and is asked about each \
            connection in turn, so a poll is one question for each connection; dbus-broker gives every peer in one \
            answer. Shows, for each connection, the bytes the bus held for it to read: The most at any poll, at the \
            last, and on dbus-daemon the most ever since it joined. A connection with 1 MiB or more waiting at a poll, \
            or a queue that grew at every poll over three or more, isn't reading: Finding NAME-005. A monitor gives \
            up its unique name, so the counters can't name one. record polls the same counters with --stats.",
    layer: Some("ask the bus"),
    maturity: Some(Maturity::Beta),
};

const JOURNAL: Doc = Doc {
    name: "journal",
    aliases: &[],
    category: Category::Bus,
    summary: "The bus's and the service manager's journal lines for the last while",
    syntax: "journal [--since <span>]",
    args: &[
        (
            "--since <span>",
            "How far back, as 90s, 30m or 2h. Default: 10m.",
        ),
        (
            "--bus, --address, --out, --json",
            "As for every command that looks at a bus. --out writes the capture.",
        ),
    ],
    examples: &[
        "dbussee journal",
        "dbussee journal --since 1h",
        "dbussee journal --bus system --since 30m",
    ],
    needs: "journalctl, and a bus to ask which process it is. The system's journal may be closed to this user, \
            who then sees only their own lines.",
    permission_dialog: false,
    needs_privilege: false,
    side_effects: false,
    notes: "Asks the bus which process it is, then reads the journal through journalctl and keeps the lines that bear \
            on the bus: The bus's own processes (dbus-daemon, or dbus-broker and its launcher), the service manager's \
            lines that mention D-Bus or a name the bus can start, and what a service the bus started wrote. Each \
            line keeps journald's stamp of when it received it, on the monotonic clock of this boot, so a line \
            subtracts from a recording's times on the same machine and boot. record reads the same lines for its \
            own span unless given --no-host.",
    layer: Some("files"),
    maturity: Some(Maturity::Beta),
};

const RECORD: Doc = Doc {
    name: "record",
    aliases: &[],
    category: Category::Listen,
    summary: "Listen to the bus's traffic for a time and record each message",
    syntax: "record (--service <name> | --match <rule> | --all) [--duration <seconds>] \
             [--bodies <length|hash|decoded|raw>] [--budget <MiB>] [--max-messages <n>] \
             [--stream [--size-cap <MiB>] | --ring <seconds> [--after <seconds>] [--on-error[=<name>]] \
             [--on-pending <ms>] [--now]] [--until-file <path>] [--no-keep | --rules-as-specified] [--pcap <path>] [--stats <seconds>] [--no-host] [--kernel] [--helper] [--accept-known-flaw] [--out <file>]",
    args: &[
        (
            "--service <name>",
            "A name whose traffic to record both ways: What it sends, and what is sent to it. May be given more than once.",
        ),
        (
            "--match <rule>",
            "A match rule as the bus reads it, such as `type='signal',interface='org.freedesktop.Notifications'`. May be given more than once.",
        ),
        (
            "--all",
            "Every message on the bus. It costs the bus a copy of every message, so it is never the default.",
        ),
        (
            "--duration <seconds>",
            "How long to listen. Default: 10. 0 is no time limit. Ctrl-C or SIGTERM ends it sooner, and the capture is whole.",
        ),
        (
            "--bodies <length|hash|decoded|raw>",
            "How much of each body to keep. Default: length. hash adds its SHA-256, which tells two bodies apart and says nothing of them. decoded keeps the values, and raw the bytes as sent with their byte order. Both can hold passwords and secrets.",
        ),
        (
            "--budget <MiB>",
            "Bytes that may wait between reading and writing before the recorder detaches itself. Default: 16 MiB, or an eighth of the bus's own limit for one connection where it can be read: dbus-broker's --max-bytes, or dbus-daemon's max_outgoing_bytes in its configuration.",
        ),
        (
            "--max-messages <n>",
            "The most messages to record, or for a ring to hold. Default: 20000 for a document, which holds them in memory, 200000 for a ring, and none for a stream, which has --size-cap.",
        ),
        (
            "--stream",
            "Write the capture to --out as it is taken: A line for its header, one for each record, and one that closes it. What was recorded is on disk at once, and a file left by a kill is read as far as it goes.",
        ),
        (
            "--size-cap <MiB>",
            "With --stream: The size at which the stream ends itself. Default: 1024. 0 is no cap.",
        ),
        (
            "--ring <seconds>",
            "Keep only the last this many seconds in memory, and keep them only when a trigger fires: --on-error, --on-pending, or SIGUSR1 sent to the recorder. It then records --after seconds more and ends.",
        ),
        (
            "--after <seconds>",
            "With --ring: How long to go on recording once it fires. Default: 5.",
        ),
        (
            "--on-error[=<name>]",
            "With --ring: Fire on an error reply, any or the one named, such as --on-error=org.freedesktop.DBus.Error.AccessDenied.",
        ),
        (
            "--on-pending <ms>",
            "With --ring: Fire on a call that has had no reply for this long. It needs the replies in the rules, as --service and --all give them.",
        ),
        (
            "--now",
            "With --ring: Fire at once. With dbuskeep keeping the bus, the ring starts from the last --ring seconds the service kept, filtered by --service and --match as the bus would, so the recording returns at once with what happened before it began; without one, with what came since it began.",
        ),
        (
            "--until-file <path>",
            "End when this file appears. It must not exist when the recording starts.",
        ),
        (
            "--pcap <path>",
            "Also write each message's bytes, exactly as the bus sent them, to this pcapng file, which Wireshark and Bustle read. Each record names its packet. Not with --ring.",
        ),
        (
            "--stats <seconds>",
            "Poll the bus's counters every this many seconds while recording, as stats does, on the connection the snapshot used. Off by default.",
        ),
        (
            "--no-host",
            "Don't read the host's journal, and the units it names, for the recording's span. By default record reads them, as journal does, once it has stopped listening.",
        ),
        (
            "--kernel",
            "Also take the kernel's stamps at every socket of this bus, from dbuskeep kernel, for the recording's span: The kernel-sockets records, which dbustell timing --split reads. Not with --ring.",
        ),
        (
            "--accept-known-flaw",
            "Record a system bus whose dbus-daemon is older than 1.16.4. See the notes.",
        ),
        (
            "--helper",
            "Have dbussee-monitor become the monitor, read and guard in a process of its own, and pass each message on through a pipe. A recorder stopped by SIGSTOP or a debugger then can't make the bus stall or cut anyone off: The helper detaches. On by itself for the system bus without root, where only the installed helper may listen.",
        ),
        (
            "--no-keep",
            "Listen with this command's own monitor, even when dbuskeep keeps the bus. Without it, a recording reads through the service when one keeps this bus: No second monitor, and a ring can start from what the service kept. With --service or --match the service applies the rules itself, as this bus applies a monitor's rules, dbus-daemon's or dbus-broker's way where they differ; the capture says which filtered.",
        ),
        (
            "--rules-as-specified",
            "Have dbuskeep apply --service and --match as the specification reads them, not as this bus does. On dbus-broker, which never applies a rule's destination, --service otherwise takes every message, and the recording says so (BUS-004); with this, it takes the service's own traffic. Needs dbuskeep keeping the bus; not with --no-keep, --helper or --all.",
        ),
        (
            "--bus, --address, --out, --json",
            "As for every command that looks at a bus. With --stream, --json prints what was written, not the capture.",
        ),
    ],
    examples: &[
        "dbussee record --service org.freedesktop.Notifications --duration 30 --out notify.json",
        "dbussee record --match \"type='signal'\" --duration 5 --out signals.json",
        "dbussee record --all --stream --duration 0 --size-cap 200 --out session.jsonl",
        "dbussee record --all --ring 120 --on-error --on-pending 5000 --duration 0 --out caught.json",
    ],
    needs: BUS_NEEDS,
    permission_dialog: false,
    needs_privilege: false,
    side_effects: false,
    notes: "First a snapshot on one connection, of the bus and of who owns which name, as `observe` takes it. \
            Then a second connection asks the bus to copy to it the messages its rules match, and adds one \
            rule of its own, for the changes of who owns which name. The bus copies each matching message, \
            which costs it work: Measured, recording everything raised a bus's own CPU time by 16 to 45%, \
            about what dbus-monitor and busctl capture cost it. On dbus-daemon a narrow recording costs next to \
            nothing. On dbus-broker any rule on a destination costs as much as recording everything, even when \
            nothing matches it, and --service uses one; there, --match \"sender='NAME'\" takes what a service \
            sends at only what it matches. The reader only reads and stamps; the writing is done by another \
            thread. When more than the budget is waiting to be written, the recorder closes its own connection, \
            so a slow disk or a terminal that stops reading can't make the bus stall a sender or cut other \
            programs off, and exits 1 with a capture that says where it stopped and is whole up to there. Ctrl-Z \
            ends a recording, whole, instead of stopping it, since a stopped monitor reads nothing. SIGSTOP and \
            a debugger can't be taken: Then only the bus's own limits act, and measured, dbus-daemon stalls the \
            sender while dbus-broker cuts the sender and the recorder off. A document holds about 3.7 KiB a \
            message until it is written, so for long recordings use --stream, whose memory doesn't grow. A \
            message carries no time of its own: Each record's one stamp is when the recorder read it. A ring \
            that never fires exits 1, having kept nothing. On a system bus, listening needs root on most \
            machines; without it the bus refuses, and record exits 1. Before 1.16.4, dbus-daemon could be \
            crashed by an unprivileged user while a privileged monitor was attached to a system bus, so record \
            refuses to monitor a system bus on an older version unless given --accept-known-flaw; a \
            distribution may have patched it without changing the version. docs/measurements/stage-2 has the \
            measurements.",
    layer: Some("listen"),
    maturity: Some(Maturity::Beta),
};

const SEE: &[Doc] = &[
    Doc {
        name: "audit collect",
        aliases: &[],
        category: Category::Report,
        summary: "Read the bus's policy, service files, units, permission actions and profiles, for a policy and exposure audit",
        syntax: "audit collect [--session] [--root <dir>] [--no-bus] [--no-score] [--out <file>]",
        args: &[
            (
                "--session",
                "Audit the session bus. The system bus otherwise.",
            ),
            (
                "--root <dir>",
                "Read a copy of a machine under this directory, as for a baseline taken elsewhere or a change tried first.",
            ),
            ("--no-bus", "Don't ask the live bus who owns each name."),
            (
                "--no-score",
                "Don't score units with systemd-analyze, which takes a moment for each.",
            ),
            (
                "--out <file>",
                "Write the collection as a capture, for dbustell audit and dbustell policy.",
            ),
        ],
        examples: &[
            "dbussee audit collect",
            "dbussee audit collect --out audit.json",
            "dbussee audit collect --session --out session.json",
        ],
        needs: "The files, readable as this user; /etc/polkit-1/rules.d is often readable only by root, and the audit says so.",
        permission_dialog: false,
        needs_privilege: false,
        side_effects: false,
        notes: "Reads the bus's configuration as dbus-daemon and as dbus-broker read it, with each one's include order and the rules each drops or widens; the service files of the directories each reads; the units behind them, through their aliases, scored with systemd-analyze security --offline=yes; polkit's actions and rules files; the D-Bus rules of AppArmor profiles; whether SELinux is on. With a live bus, who owns each name and the unit its process is in, questions to the bus with the no-start flag. Then the per-name table: As whom each name runs, its unit's score, what every user may call and own on each implementation, its permission actions, and the POL and AUD findings.",
        layer: Some("ask the bus"),
        maturity: Some(Maturity::Beta),
    },
    Doc {
        name: "sandbox list",
        aliases: &[],
        category: Category::Report,
        summary: "Every sandbox's grant on the buses in brief, and each running Flatpak application's proxy and connections",
        syntax: "sandbox list [--out <file>]",
        args: &[(
            "--out <file>",
            "Write the inventory as a capture, for dbustell sandbox and dbustell findings.",
        )],
        examples: &[
            "dbussee sandbox list",
            "dbussee sandbox list --out inventory.json",
        ],
        needs: "The files, readable as this user. Running instances are this user's.",
        permission_dialog: false,
        needs_privilege: false,
        side_effects: false,
        notes: "Each Flatpak application with what it reaches on each bus: The whole bus, the proxy, or none. Each running instance with its proxy, found among this user's processes and tied to the instance by its /.flatpak-info, as the portals tie it, and each connection whose process the bus names as that proxy, which is a question to the bus for each connection. Snap profiles with D-Bus rules, and how many Firejail profiles filter, close or leave whole the session bus.",
        layer: Some("ask the bus"),
        maturity: Some(Maturity::Beta),
    },
    Doc {
        name: "sandbox show",
        aliases: &[],
        category: Category::Report,
        summary: "One sandbox's grant in full: Its layers, the proxy options built from them, Flatpak's own reading, and its running proxies",
        syntax: "sandbox show <name>",
        args: &[(
            "<name>",
            "A Flatpak application's id, a Snap profile's label (snap.NAME.APP), or a Firejail profile's name.",
        )],
        examples: &["dbussee sandbox show org.gnome.TextEditor"],
        needs: "The files, readable as this user. Flatpak's own reading needs the flatpak program.",
        permission_dialog: false,
        needs_privilege: false,
        side_effects: false,
        notes: "Flatpak's grant is merged in Flatpak's order: Runtime, application, the system's overrides for all and for it, the user's for all and for it. The proxy options are what Flatpak builds from it when it runs the application: The application's own names and the portals' rules added. When flatpak is installed, show asks it (flatpak info --show-permissions) and says whether it reads the buses the same. A running instance's proxy options are read back from the file the proxy was given them in, and set against the files. A Snap profile's D-Bus rules are shown as snapd wrote them; a Firejail profile's options are rebuilt from its dbus-user and dbus-system lines and its includes.",
        layer: Some("ask the bus"),
        maturity: Some(Maturity::Beta),
    },
    Doc {
        name: "sandbox inside",
        aliases: &[],
        category: Category::Report,
        summary: "What a program sees from where it runs: Its bus, its environment and the names it's shown. Run it inside a sandbox",
        syntax: "sandbox inside",
        args: &[],
        examples: &["dbussee sandbox inside", "dbussee --json sandbox inside"],
        needs: "A bus where it runs. The static build runs inside a sandbox from a directory the sandbox can read.",
        permission_dialog: false,
        needs_privilege: false,
        side_effects: false,
        notes: "The bus addresses and the environment it was given, /.flatpak-info, the bus's id, the names the bus shows it, and which of those amount to leaving a sandbox. In Flatpak, run the static build from a directory the run is given: flatpak run --command=/var/tmp/lamco/dbussee --filesystem=/var/tmp/lamco APPID sandbox inside. A program inside sees what the proxy lets it, so it can't see what's hidden; dbusdo sandbox probe asks about that from outside. Fails when no bus answers.",
        layer: Some("ask the bus"),
        maturity: Some(Maturity::Beta),
    },
    Doc {
        name: "bus",
        aliases: &[],
        category: Category::Bus,
        summary: "Which bus this is, which program is the bus, and what it says of itself",
        syntax: "bus [--bus <session|system|a11y>] [--address <address>] [--out <file>]",
        args: BUS_ARGS,
        examples: &[
            "dbussee bus",
            "dbussee bus --bus system",
            "dbussee bus --json --out bus.json",
        ],
        needs: BUS_NEEDS,
        permission_dialog: false,
        needs_privilege: false,
        side_effects: false,
        notes: "Asks the bus for its id, the features and interfaces it lists, its statistics, the names it \
                can start, and its own credentials. Then reads, in /proc, the process those credentials name, \
                and runs that program with --version, only when the process belongs to the user running this or to root, \
                or the bus is the machine's own system bus, whose daemon runs as an account of its own, \
                and the program is dbus-daemon, dbus-broker or dbus-broker-launch: A bus's word for itself doesn't \
                choose a program to run, and the version is otherwise recorded as not read. dbus-broker answers with \
                the process of its launcher, dbus-broker-launch. Which program is the bus is worked out from those records, and the text \
                says so. A bus that won't answer a question is recorded with its error name: dbus-broker \
                answers statistics in its own form, and a bus can refuse them. Every message sent carries the \
                flag that forbids starting a service, and every one goes to the bus itself. Exits 1 when there \
                is no bus.",
        layer: Some("ask the bus"),
        maturity: Some(Maturity::Beta),
    },
    Doc {
        name: "names",
        aliases: &[],
        category: Category::Bus,
        summary: "Who owns which name, who waits for one, and the process behind each connection",
        syntax: "names [--bus <session|system|a11y>] [--address <address>] [--out <file>]",
        args: BUS_ARGS,
        examples: &[
            "dbussee names",
            "dbussee names --bus system",
            "dbussee names --json --out names.json",
        ],
        needs: BUS_NEEDS,
        permission_dialog: false,
        needs_privilege: false,
        side_effects: false,
        notes: "Lists every name on the bus. For each well-known name it asks who owns it and who is queued for \
                it. For each connection it asks the bus for its credentials (user, process, groups, security \
                label), then reads the process's short name and control group in /proc. A process of another \
                user may refuse some of these, and is recorded as not read. The table leaves out this tool's \
                own connection and says which it was. One question is asked for each name and each \
                connection, so a busy bus takes a moment. Exits 1 when there is no bus.",
        layer: Some("ask the bus"),
        maturity: Some(Maturity::Beta),
    },
    Doc {
        name: "observe",
        aliases: &[],
        category: Category::Bus,
        summary: "Everything this version can read of a bus, as one capture",
        syntax: "observe [--bus <session|system|a11y>] [--address <address>] [--out <file>]",
        args: BUS_ARGS,
        examples: &[
            "dbussee observe --out bus.json",
            "dbussee observe --json | dbustell health -",
        ],
        needs: BUS_NEEDS,
        permission_dialog: false,
        needs_privilege: false,
        side_effects: false,
        notes: "What `bus` and `names` read, in one capture. Without --out or --json it prints only how many \
                records it took, since the capture is the point. With no bus it still writes a capture, which \
                says the bus was not examined and why, and exits 0.",
        layer: Some("ask the bus"),
        maturity: Some(Maturity::Beta),
    },
    Doc {
        name: "check",
        aliases: &[],
        category: Category::Bus,
        summary: "Observe, then the health summary of that capture",
        syntax: "check [--bus <session|system|a11y>] [--address <address>] [--out <file>]",
        args: BUS_ARGS,
        examples: &[
            "dbussee check",
            "dbussee check --bus system",
            "dbussee check --out bus.json",
        ],
        needs: BUS_NEEDS,
        permission_dialog: false,
        needs_privilege: false,
        side_effects: false,
        notes: "The same as `observe`, then `dbustell health` of what it took. A capture it writes holds the \
                summary as well, under `summary`, as this build read it; dbustell reads the records and not \
                that. With no bus it reports finding BUS-001 and exits 0, since saying so is its job.",
        layer: Some("ask the bus"),
        maturity: Some(Maturity::Beta),
    },
    RECORD,
    WATCH,
    PENDING,
    JOURNAL,
    STATS,
    Doc {
        name: "introspect",
        aliases: &[],
        category: Category::Bus,
        summary: "A running service's objects and interfaces, asked with the flag that forbids starting it",
        syntax: "introspect <service> [--path <path>] [--max-objects <n>]",
        args: &[
            (
                "<service>",
                "The service, by its well-known or unique name.",
            ),
            ("--path <path>", "Where in its tree to start. Default: /."),
            (
                "--max-objects <n>",
                "The most objects to ask. Default: 2000.",
            ),
            (
                "--bus, --address, --out, --json",
                "As for every command that looks at a bus. --out writes the capture, which dbustell drift reads.",
            ),
        ],
        examples: &[
            "dbussee introspect org.freedesktop.Notifications",
            "dbussee introspect org.freedesktop.login1 --bus system --out login1.json",
        ],
        needs: "A bus, and the service running: It isn't started.",
        permission_dialog: false,
        needs_privilege: false,
        side_effects: false,
        notes: "Calls Introspect at each object, from --path down through the children each names, with the no-start \
                flag, so a service that isn't running is left so and the command exits 1. A service started on demand, \
                as systemd's hostname1 is, has to be running first. Prints each object with its interfaces and how many \
                methods, signals and properties each has; the capture holds them whole.",
        layer: Some("ask a service"),
        maturity: Some(Maturity::Beta),
    },
    help_entry(&["dbussee help", "dbussee help check"]),
];
const TELL: &[Doc] = &[
    Doc {
        name: "drift",
        aliases: &[],
        category: Category::Report,
        summary: "What changed between two descriptions of a service's interfaces, and whether it breaks an old client",
        syntax: "drift <old> <new> [--service <name>] [--objects] [--junit <path>]",
        args: &[
            (
                "<old> <new>",
                "Each an introspection XML file, as a project keeps them, or what dbussee introspect --out wrote.",
            ),
            ("--service <name>", "The service, in a capture of several."),
            (
                "--objects",
                "Compare the objects too, which two readings of one service on one machine can: Objects such as sessions differ from machine to machine.",
            ),
            (
                "--junit <path>",
                "Also write each change as a JUnit report, a breaking one failing.",
            ),
        ],
        examples: &[
            "dbustell drift interfaces/com.example.Catalog.xml live.json",
            "dbustell drift before.json after.json --objects --junit drift.xml",
        ],
        needs: "Two descriptions. No bus, no session, no privilege.",
        permission_dialog: false,
        needs_privilege: false,
        side_effects: false,
        notes: "Each difference is one of DRIFT-001 to DRIFT-012 and breaking, for new clients only, or information, by \
                the rules of docs/reference/drift-rules.md, which follow dbus-deviation's with two property signal rules \
                turned round to what an old client sees. The standard interfaces every library adds are left out. Exits \
                1 when any change is breaking, so a service's CI can hold its stored description to what it runs.",
        layer: None,
        maturity: Some(Maturity::Beta),
    },
    Doc {
        name: "audit",
        aliases: &[],
        category: Category::Report,
        summary: "A policy and exposure audit of a collection: The per-name table, the findings, and against a baseline what's new",
        syntax: "audit <collection> [--baseline <collection>] [--sarif <file>]",
        args: &[
            ("<collection>", "What dbussee audit collect --out wrote."),
            (
                "--baseline <collection>",
                "An earlier collection: Each finding is then new, unchanged or absent, and what changed is listed, each name's reach, a unit's score, an action's defaults.",
            ),
            (
                "--sarif <file>",
                "Write the findings as SARIF 2.1.0: Each with its file and line where it has one, a fingerprint that doesn't move with lines, and its baseline state.",
            ),
        ],
        examples: &[
            "dbustell audit audit.json",
            "dbustell audit now.json --baseline last-month.json --sarif audit.sarif",
        ],
        needs: "Nothing but the files.",
        permission_dialog: false,
        needs_privilege: false,
        side_effects: false,
        notes: "A finding's fingerprint is built from what it's about, the rule as written and its file, the name or the action, never a line number, so a finding stays the same finding when lines move. What every user may do is the evaluator's answer for a user no rule names, on each implementation.",
        layer: None,
        maturity: Some(Maturity::Beta),
    },
    Doc {
        name: "policy",
        aliases: &[],
        category: Category::Report,
        summary: "May this user send that, or own that, by a collection's policy: The verdict on each implementation and the rule that decided",
        syntax: "policy <collection> --user <name> [--group <name>]... (--call <dest> <interface|-> <member> [<path>] | --own <name>)",
        args: &[
            ("<collection>", "What dbussee audit collect --out wrote."),
            ("--user <name>", "Who sends or owns."),
            ("--group <name>", "One of its groups. Repeat it for more."),
            (
                "--call <dest> <interface|-> <member> [<path>]",
                "A call to ask about; - for one with no interface.",
            ),
            ("--own <name>", "A name to ask about owning."),
        ],
        examples: &[
            "dbustell policy audit.json --user alice --call org.freedesktop.hostname1 org.freedesktop.hostname1 SetHostname",
            "dbustell policy audit.json --user alice --own com.example.Svc.Sub",
        ],
        needs: "Nothing but the files.",
        permission_dialog: false,
        needs_privilege: false,
        side_effects: false,
        notes: "Answers from the policy as each implementation reads it, as the evaluator decides it, which the oracle cases hold to both real daemons. Names the last rule that matched, or the default deny. An at_console block is said not to be evaluated, since whether a user has a seat isn't in the files.",
        layer: None,
        maturity: Some(Maturity::Beta),
    },
    Doc {
        name: "sandbox",
        aliases: &[],
        category: Category::Report,
        summary: "A sandbox inventory's findings, and with a recording of the same time, what each running application used",
        syntax: "sandbox <inventory> [--traffic <recording>]",
        args: &[
            ("<inventory>", "What dbussee sandbox list --out wrote."),
            (
                "--traffic <recording>",
                "A recording of the same time, of the same machine and boot: Then each running application's connections are read in it, for which names they called and which granted names they didn't.",
            ),
        ],
        examples: &[
            "dbustell sandbox inventory.json",
            "dbustell sandbox inventory.json --traffic rec.json",
        ],
        needs: "Nothing but the files.",
        permission_dialog: false,
        needs_privilege: false,
        side_effects: false,
        notes: "Gives the SBX findings: A grant that amounts to leaving the sandbox (SBX-001), a running proxy enforcing other options than the files give (SBX-002), a proxy that failed a flaw probe (SBX-003, from dbusdo's capture of a probe), a grant not seen used (SBX-004, with --traffic), options that couldn't be read back (SBX-005), and the proxy and the evaluator disagreeing (SBX-006). A host monitor sees a proxied application as its proxy's connections, which the inventory ties to it; calls the proxy hid or refused never reach the bus, so what's counted is what the bus passed on. A grant used only now and then looks unused in a short recording.",
        layer: None,
        maturity: Some(Maturity::Beta),
    },
    Doc {
        name: "health",
        aliases: &[],
        category: Category::Report,
        summary: "What a capture examined, what it showed, and its findings",
        syntax: "health <capture> [--junit <file>]",
        args: JUNIT_ARGS,
        examples: &[
            "dbustell health bus.json",
            "dbussee observe --json | dbustell health -",
        ],
        needs: "A capture. No bus, no session, no privilege.",
        permission_dialog: false,
        needs_privilege: false,
        side_effects: false,
        notes: "Reads the records and nothing else: A summary a capture already holds is passed over. Which \
                program is the bus is worked out from the process behind it. A capture this build can't read \
                is refused whole, and dbustell exits 2.",
        layer: None,
        maturity: Some(Maturity::Beta),
    },
    Doc {
        name: "findings",
        aliases: &[],
        category: Category::Report,
        summary: "The findings of a capture, each with its identifier",
        syntax: "findings <capture> [--junit <file>]",
        args: JUNIT_ARGS,
        examples: &[
            "dbustell findings bus.json",
            "dbustell --json findings bus.json",
        ],
        needs: "A capture. No bus, no session, no privilege.",
        permission_dialog: false,
        needs_privilege: false,
        side_effects: false,
        notes: "Each finding has an identifier that never changes meaning, a severity, what was seen, and the \
                indexes of the records it rests on. docs/reference/findings.md lists them all.",
        layer: None,
        maturity: Some(Maturity::Beta),
    },
    TIMING,
    TELL_PENDING,
    ACTIVATION,
    TELL_NAMES,
    ERRORS,
    SIGNALS,
    COMPARE,
    SCRUB,
    BUNDLE,
    IMPORT,
    EXPORT,
    help_entry(&["dbustell help", "dbustell help health"]),
];
const KEEP: &[Doc] = &[
    Doc {
        name: "run",
        aliases: &[],
        category: Category::Listen,
        summary: "Keep the last minutes of a bus with one monitor, and answer the other programs over a socket of its own",
        syntax: "run [--bus <session|system> | --address <address>] [--window <seconds>] [--held-cap <MiB>] [--accept-known-flaw] [--socket <path>]",
        args: &[
            ("--bus <session|system>", "Which bus. Default: session."),
            ("--address <address>", "A bus by its address."),
            ("--window <seconds>", "How much to keep. Default: 300."),
            (
                "--held-cap <MiB>",
                "The most of it to hold, the oldest let go first past it. Default: 64.",
            ),
            (
                "--accept-known-flaw",
                "Listen to a system bus whose dbus-daemon is older than 1.16.4, as for dbussee record.",
            ),
            (
                "--socket <path>",
                "Answer at this socket, in place of the one named by the bus's id. The directory must be yours: Its mode is left alone, and an existing file there is replaced only when it's a socket nobody answers on.",
            ),
        ],
        examples: &["dbuskeep run", "dbuskeep run --window 900"],
        needs: "A bus this user may monitor: The session bus as its user, the system bus as root.",
        permission_dialog: false,
        needs_privilege: false,
        side_effects: false,
        notes: "One monitor of the whole bus, whatever number of programs read from it. The messages of the last \
                --window seconds are kept, as the bus sent them, with who owned each name as of the oldest. The \
                socket is named by the bus's id: $XDG_RUNTIME_DIR/lamco-dbus-tools/keep/<id>.sock for a user's \
                service, /run/lamco-dbus-tools/keep/<id>.sock for the system's, and never on the bus it watches. A \
                user's service answers that user and root; the system's, root and the group lamco-dbus-monitor, \
                which the helper trusts already. dbussee record finds it by the bus's id and reads through it, \
                with its --service and --match rules applied by the service as the bus would apply them to a \
                monitor; a ring starts from what it kept. A reader that falls behind by more than its budget is cut off \
                and told so, as a recorder's own guard lets go, so no reader can make the others or the bus wait. \
                It stops on SIGINT or SIGTERM and removes its socket. Units for a user's and the system's service \
                are in packaging/systemd.",
        layer: Some("listen"),
        maturity: Some(Maturity::Beta),
    },
    Doc {
        name: "status",
        aliases: &[],
        category: Category::Bus,
        summary: "Whether a service keeps this bus, and what it holds",
        syntax: "status [--bus <session|system> | --address <address>]",
        args: &[
            ("--bus <session|system>", "Which bus. Default: session."),
            ("--address <address>", "A bus by its address."),
        ],
        examples: &["dbuskeep status", "dbuskeep --json status --bus system"],
        needs: "A bus, to read its id.",
        permission_dialog: false,
        needs_privilege: false,
        side_effects: false,
        notes: "Asks the bus for its id, then the service named by it: Its process and version, how many messages and \
                bytes it holds and from how long ago, how many it has read, and how many readers it has now. Exits 1 \
                when no service keeps the bus, or it refuses.",
        layer: Some("ask the bus"),
        maturity: Some(Maturity::Beta),
    },
    Doc {
        name: "kernel",
        aliases: &[],
        category: Category::Listen,
        summary: "Load the kernel-level hooks, which stamp every message at each bus socket it crosses, and keep their events for the other programs",
        syntax: "kernel [--window <seconds>] [--max-events <n>] [--refuse <cgroup>=<socket>]... [--socket <path>]",
        args: &[
            ("--window <seconds>", "How much to keep. Default: 600."),
            (
                "--max-events <n>",
                "The most events to hold, the oldest let go first past it. Default: 2000000.",
            ),
            (
                "--refuse <cgroup>=<socket>",
                "Refuse connections to the bus at <socket> from the cgroup <cgroup>, its path under /sys/fs/cgroup, and every cgroup under it. May be given more than once. Needs bpf among the kernel's active security modules.",
            ),
            (
                "--socket <path>",
                "Answer at this socket, in place of /run/lamco-dbus-tools/keep/kernel.sock. The directory must be the running user's: Its mode is left alone, and an existing file there is replaced only when it's a socket nobody answers on.",
            ),
        ],
        examples: &[
            "dbuskeep kernel",
            "dbuskeep kernel --refuse /user.slice/user-1000.slice/user@1000.service/app.slice/untrusted.slice=/run/user/1000/bus",
        ],
        needs: "A build with the kernel feature, a kernel that describes its own types (/sys/kernel/btf/vmlinux), and CAP_BPF with CAP_PERFMON: Root, or a service given exactly those two, as the system unit does. On x86_64 from kernel 5.5, on 64-bit ARM from 6.0.",
        permission_dialog: false,
        needs_privilege: true,
        side_effects: true,
        notes: "Hooks on the kernel's unix_stream_sendmsg and unix_stream_recvmsg, at the start and end of each, so every \
                write to and read from a local stream socket on the machine passes them while this runs: That is the \
                cost, measured in docs/measurements/stage-11. A socket is a bus's when its address, or its peer's, is \
                one this service was told of; for those it reports each D-Bus message that starts in the bytes moved, \
                with its serial, its reply serial and the kernel's clock when the write or read began and ended. It \
                keeps nothing of a message's content. dbussee record --kernel tells it of a bus and fetches that bus's \
                events for the recording's span. A bus's events go only to whoever may read that bus: The system bus's \
                to root and the group lamco-dbus-monitor, any other's to the user whose socket it is, and root. \
                --refuse adds the one decision this layer makes: A connection refused with EPERM, before the bus sees \
                it. It honors a refusal by any security module before it. It stops on SIGINT or SIGTERM, and the hooks \
                are gone with it: Nothing is pinned. The unit is packaging/systemd/system/dbuskeep-kernel.service.",
        layer: Some("kernel"),
        maturity: Some(Maturity::Experimental),
    },
    Doc {
        name: "kernel-status",
        aliases: &[],
        category: Category::Bus,
        summary: "Whether the kernel-level part runs, and what it holds",
        syntax: "kernel-status",
        args: &[],
        examples: &["dbuskeep kernel-status", "dbuskeep --json kernel-status"],
        needs: "Nothing: It asks dbuskeep kernel's socket, or the one LAMCO_DBUS_TOOLS_KERNEL_SOCKET names.",
        permission_dialog: false,
        needs_privilege: false,
        side_effects: false,
        notes: "Its process and version, how many buses it watches and whether it refuses any connections, the events \
                it holds and has read, and three counts from the hooks: Events the ring had no room for, places a \
                message was due and its header wasn't there, and headers split across two buffers of a write, which \
                are skipped. Exits 1 when it isn't running.",
        layer: Some("ask the bus"),
        maturity: Some(Maturity::Experimental),
    },
    help_entry(&["dbuskeep help", "dbuskeep help run"]),
];
const MONITOR: &[Doc] = &[
    Doc {
        name: "listen",
        aliases: &[],
        category: Category::Listen,
        summary: "Become a monitor and pass each message to standard output, until standard input closes",
        syntax: "listen (--bus <session|system> | --address <address>) (--match <rule>... | --all) [--budget-bytes <n>] [--accept-known-flaw]",
        args: &[
            ("--bus <session|system>", "Which bus. Default: session."),
            (
                "--address <address>",
                "A bus by its address. Never with privilege.",
            ),
            (
                "--match <rule>",
                "A match rule as the bus reads it. May be given more than once.",
            ),
            ("--all", "Every message."),
            (
                "--budget-bytes <n>",
                "Bytes that may wait to be passed on before the helper detaches itself. Default: 16 MiB.",
            ),
            (
                "--accept-known-flaw",
                "Listen to a system bus whose dbus-daemon is older than 1.16.4, which has the flaw BUS-003 names. \
                 dbussee record passes it on when given it.",
            ),
        ],
        examples: &["dbussee-monitor listen --bus session --all < /dev/null | head -c 0"],
        needs: "A bus. For the system bus, the helper installed with privilege, and the caller in its group.",
        permission_dialog: false,
        needs_privilege: false,
        side_effects: false,
        notes: "dbussee record --helper runs it; a person rarely does. It leaves the caller's session and process group, \
                becomes a monitor with the rules given, and writes a hello, one frame for each message with its \
                arrival on CLOCK_MONOTONIC, and an end, to standard output. It stops when standard input closes, or on \
                SIGTERM, and exits 0. When more than its budget waits to be written, because whoever reads its output \
                has stopped, it closes its connection and exits 3; when the bus closes it, 4. The frames are \
                described in docs/reference/helper.md.",
        layer: Some("listen"),
        maturity: Some(Maturity::Beta),
    },
    help_entry(&["dbussee-monitor help", "dbussee-monitor help listen"]),
];

const DO: &[Doc] = &[
    Doc {
        name: "policy",
        aliases: &[],
        category: Category::Bus,
        summary: "Give a bus policy file to each real daemon, probe it, and hold every answer to the evaluator",
        syntax: "policy probe [--base <open|system>] [--implementation <daemon|broker|both>] [--probe <probe>]... [--probes <file>] <policy file>",
        args: &[
            (
                "<policy file>",
                "A <busconfig> file with <policy> blocks, such as one from /usr/share/dbus-1/system.d.",
            ),
            (
                "--probe <probe>",
                "One probe: call DEST INTERFACE|- MEMBER [PATH], - for a call with no interface; or own NAME. Repeat it for more.",
            ),
            (
                "--probes <file>",
                "Probes, one on each line; # starts a comment.",
            ),
            (
                "--base <open|system>",
                "The rules the file is included after: open, every send and receive allowed, owning only as the file allows; or system, the stock system bus's rules. Default: open.",
            ),
            (
                "--implementation <daemon|broker|both>",
                "Which daemons to give it. Default: both, each where it's installed.",
            ),
        ],
        examples: &[
            "dbusdo policy probe --probe \"call com.example.Svc - Echo\" mine.conf",
            "dbusdo --out oracle.json policy probe --base system --probes probes.txt /usr/share/dbus-1/system.d/org.freedesktop.hostname1.conf",
        ],
        needs: "dbus-daemon, or dbus-broker's launcher with systemd-socket-activate. Each runs privately; nothing on the machine's buses is touched.",
        permission_dialog: false,
        needs_privilege: false,
        side_effects: false,
        notes: "Each daemon is started on a private bus with the base and the file included. A call probe goes to a \
                stand-in that owns its destination, which a mandatory rule lets it take; requests to own run on a second \
                bus without that rule. Each answer, allowed, denied or another error, is set beside the evaluator's \
                verdict for that implementation and the rule it named. A daemon that refuses to start on the file is a \
                result too, held to whether the evaluator said it would. Fails when any answer differs. The cases in \
                tests/oracle of the source tree are the toolkit's own, run on every daemon version tested.",
        layer: Some("drive"),
        maturity: Some(Maturity::Beta),
    },
    Doc {
        name: "sandbox",
        aliases: &[],
        category: Category::Bus,
        summary: "Ask the host's own xdg-dbus-proxy what a grant allows, and test it for its known flaws",
        syntax: "sandbox probe [--app <id> | --instance <id>] [--no-names] [--stand-in <name,name...>]... [--proxy <path>] [--] [<proxy options>...]",
        args: &[
            (
                "<proxy options>...",
                "The grant, as the proxy takes it: --filter, --see=, --talk=, --own=, --call=NAME=RULE, --broadcast=NAME=RULE, --sloppy-names. The rest of the chain.",
            ),
            (
                "--app <id>",
                "Take the grant from an installed Flatpak application's files, as Flatpak would run it.",
            ),
            (
                "--instance <id>",
                "Take the grant from a running Flatpak instance: The options its proxy enforces, read back.",
            ),
            (
                "--no-names",
                "Don't mirror the bus's names; stand in only for the names the grant itself names.",
            ),
            (
                "--stand-in <name,name...>",
                "A stand-in connection owning these names. Repeat it for more.",
            ),
            (
                "--proxy <path>",
                "The proxy to ask. Default: xdg-dbus-proxy on PATH.",
            ),
            (
                "--on-bus",
                "Run the stand-ins and the proxy on the chain's own bus, given by --address, whose names they take. For tests.",
            ),
        ],
        examples: &[
            "dbusdo sandbox probe --filter --talk=org.freedesktop.Notifications --own=org.example.App.*",
            "dbusdo --out probe.json sandbox probe --proxy ./xdg-dbus-proxy --no-names --filter --talk=org.example.Name",
        ],
        needs: "xdg-dbus-proxy and dbus-daemon on this machine. No service is called: The probes go to stand-ins.",
        permission_dialog: false,
        needs_privilege: false,
        side_effects: false,
        notes: "Reads each well-known name of the chain's bus and its owner, and starts a private dbus-daemon with a \
                stand-in for each connection, owning the same names, so names share an owner as they do on the real \
                bus: The proxy lets a client reach every name of a connection through any one it was granted. Every \
                name the grant names gets a stand-in too. Then the host's proxy is started in front of that bus with \
                the grant and --log, and probes are sent through it: A ping to every name and every owner, each rule's \
                own call and calls just outside it, the bus's questions about each name, requests and starts, match \
                rules, the bus's other methods, the names it shows, and the broadcasts each stand-in sends. The proxy's \
                log gives its decision on each, which is held to the toolkit's own evaluator of the filter. Then \
                three behavior probes on a second private bus, for the flaws fixed in 2026: CVE-2026-34080, an \
                eavesdrop match with a space; CVE-2026-93676, broadcasts leaking past a call rule; CVE-2026-94422, a \
                method call passed as a reply. A proxy's version doesn't say which it carries, since distributions \
                backport the fixes. Fails when any probe disagrees or a flaw is found.",
        layer: Some("interpose"),
        maturity: Some(Maturity::Beta),
    },
    Doc {
        name: "relay",
        aliases: &[],
        category: Category::Bus,
        summary: "Run one program behind a recording relay, for its own send and receive moments",
        syntax: "relay [--bodies <length|hash|decoded|raw>] [--] <program> [<arguments>...]",
        args: &[
            (
                "<program> [<arguments>...]",
                "The program to run, with the rest of the chain as its arguments. relay is the last link of a chain.",
            ),
            (
                "--bodies <length|hash|decoded|raw>",
                "How much of each message's body to keep, as for dbussee record. Default: length.",
            ),
        ],
        examples: &[
            "dbusdo --out relayed.json relay busctl --user call org.freedesktop.DBus /org/freedesktop/DBus org.freedesktop.DBus GetId",
            "dbusdo --bus system --out relayed.json relay --bodies decoded -- ./my-client --verbose",
        ],
        needs: "A bus this user can connect to. The program connects to its bus through the address variable the relay sets.",
        permission_dialog: false,
        needs_privilege: false,
        side_effects: true,
        notes: "The relay listens on a socket in a directory only this user can enter, runs the program with \
                DBUS_SESSION_BUS_ADDRESS, or DBUS_SYSTEM_BUS_ADDRESS with --bus system, set to it, and joins each \
                connection the program makes to the real bus. Bytes pass unchanged, and file descriptors with the bytes \
                they came with. Beside that it reads the stream back: The authentication lines, which a monitor never \
                sees, with the contents of DATA lines left out, and each message, stamped when the relay read it and when \
                it had passed it on. dbustell reads the capture with every lens; a call's figure there runs from the \
                relay reading the call to the relay reading its answer, a different figure from a monitor's and named \
                so. A relay adds about 20 to 30 microseconds to a call (measured, release build). The bus sees the \
                relay's process, not the program's. The relay starts the program, so the two share the user, the login \
                session and the cgroup: A service that asks the bus who called gets the relay's pid and executable, and \
                polkit and the portals, which go by the session, the user and the cgroup, see the program's own. Behind \
                the relay a program is on the bus as the relay's user, whatever user it runs as: One that changes user \
                with sudo gets in when its library lets the bus read the socket's credentials, as sd-bus and GLib do, \
                and is refused when it names its own uid, as libdbus does. The relay act states this, with both pids, \
                and says when the bus refused the program and which uid it had named. It suits a program started for the purpose. The program's exit status is the act's: \
                Fails when the program does.",
        layer: Some("interpose"),
        maturity: Some(Maturity::Beta),
    },
    Doc {
        name: "replay",
        aliases: &[],
        category: Category::Bus,
        summary: "Send a recording's calls again, and say which ended differently",
        syntax: "replay [--speed <factor>] [--service <name>] <capture>",
        args: &[
            (
                "<capture>",
                "A recording made with --bodies raw, so each call's arguments were kept.",
            ),
            (
                "--speed <factor>",
                "Keep the recording's gaps between calls, divided by this. Default: One after another.",
            ),
            ("--service <name>", "Only the calls to this name."),
        ],
        examples: &[
            "dbusdo --out again.json replay --service org.freedesktop.Notifications rec.json",
        ],
        needs: "A bus, and the services the calls went to.",
        permission_dialog: true,
        needs_privilege: false,
        side_effects: true,
        notes: "Each method call to a well-known name is built again from its recorded header and body and sent with a new \
                serial on this connection, and its answer is found by that serial. Calls to the bus itself are left out, \
                and so are calls to a unique name, which belonged to a connection that has gone. Each sending is an act: \
                The recorded call it repeats, how that call ended then, and how it ends now. Fails when any call ends \
                differently or gets no answer, and when no call was sent at all; what was left out is said on standard \
                error under --quiet. The calls are sent as this user, whoever sent them in the recording, so a \
                call that changes something changes it again.",
        layer: Some("drive"),
        maturity: Some(Maturity::Beta),
    },
    Doc {
        name: "load",
        aliases: &[],
        category: Category::Bus,
        summary: "Broadcast signals at a stated rate and size, to load a bus",
        syntax: "load [--size <bytes>] <per-second> <seconds>",
        args: &[
            ("<per-second>", "How many signals a second, up to 1000000."),
            ("<seconds>", "For how long."),
            (
                "--size <bytes>",
                "Bytes in each signal's body besides its count, up to 1048576. Default: 0.",
            ),
        ],
        examples: &["dbusdo load 1000 5", "dbusdo load --size 4096 200 10"],
        needs: "A bus. Every connection with a match on the signal gets each one, so on a shared bus this loads them too.",
        permission_dialog: false,
        needs_privilege: false,
        side_effects: true,
        notes: "Broadcasts io.lamco.DbusTools.Load.Tick from /io/lamco/DbusTools/Load, each with its count and a body of the \
                stated size, each due at its own moment. Recorded as one act: The rate asked, the rate achieved, how many \
                were sent and how many went out more than a gap late, which is the sender falling behind. dbussee record \
                beside it shows what the bus did with them.",
        layer: Some("drive"),
        maturity: Some(Maturity::Beta),
    },
    Doc {
        name: "call",
        aliases: &[],
        category: Category::Bus,
        summary: "Call a method, once or repeated, timed at the caller",
        syntax: "call [--repeat <n>] [--interval <seconds>] [--timeout <seconds>] [--no-auto-start] [--max-p99 <ms>] <destination> <path> <interface.member> [<signature> <values>...]",
        args: &[
            (
                "<destination> <path> <interface.member>",
                "Where the call goes, and what it calls.",
            ),
            (
                "<signature> <values>...",
                "The arguments, as busctl call takes them: s hello, u 7, as 2 a b, a{sv} 1 key s value, v i 3, (si) x 1. None when the method takes none.",
            ),
            (
                "--repeat <n>",
                "Send it this many times, one after another, and give the distribution. Default: 1.",
            ),
            (
                "--interval <seconds>",
                "Wait between repeats. Default: none.",
            ),
            (
                "--timeout <seconds>",
                "How long to wait for each answer. Default: 25.",
            ),
            (
                "--no-auto-start",
                "Send with the flag that forbids starting a service: Then a name nobody owns is an error, not a start.",
            ),
            (
                "--max-p99 <ms>",
                "Fail when the 99th percentile at the caller is over this many milliseconds, which is how a CI job catches a regression. With few repeats the 99th percentile is the slowest call.",
            ),
        ],
        examples: &[
            "dbusdo call org.freedesktop.DBus /org/freedesktop/DBus org.freedesktop.DBus.GetNameOwner s org.freedesktop.Notifications",
            "dbusdo --out acts.json call --repeat 500 org.freedesktop.Notifications /org/freedesktop/Notifications org.freedesktop.Notifications.GetServerInformation",
            "dbusdo call --repeat 500 --max-p99 5 com.example.Service /com/example/Service com.example.Service.Get",
        ],
        needs: "A bus, and the service. A call may start a service that wasn't running, unless given --no-auto-start.",
        permission_dialog: true,
        needs_privilege: false,
        side_effects: true,
        notes: "The call is built and sent on the connection the chain keeps, and its answer is found by its serial: \
                A method return or an error, from the bus or the unique name called when either is the destination. \
                A signal or a method call carrying the serial is never the answer (CVE-2026-143951); it is counted in \
                the act's not_answers. \
                Each sending is an act in --out's capture, with the caller's name and the serial, which join it to a \
                recording of the same call, and two stamps: Just before it was sent, and just after its answer was \
                read. That figure at the caller holds both trips across the socket as well as the bus's and the \
                service's work, and is never pooled with a monitor's; dbustell timing --caller joins the two. A reply is \
                printed; a repeated call prints its distribution at the caller. A call to a service that asks a person \
                for permission can raise a dialog. Fails when the answer is an error or doesn't come, which soft allows.",
        layer: Some("wake"),
        maturity: Some(Maturity::Beta),
    },
    Doc {
        name: "emit",
        aliases: &[],
        category: Category::Bus,
        summary: "Send a signal",
        syntax: "emit <destination|-> <path> <interface.member> [<signature> <values>...]",
        args: &[
            (
                "<destination|->",
                "One connection to send it to, or - to broadcast it.",
            ),
            ("<path> <interface.member>", "The signal's path and name."),
            ("<signature> <values>...", "Its arguments, as for call."),
        ],
        examples: &["dbusdo emit - /org/example com.example.Iface.Changed s hello"],
        needs: "A bus. Whoever listens for the signal acts on it.",
        permission_dialog: false,
        needs_privilege: false,
        side_effects: true,
        notes: "Recorded as an act with its serial and the moment it was sent. A signal has no answer.",
        layer: Some("drive"),
        maturity: Some(Maturity::Beta),
    },
    Doc {
        name: "set",
        aliases: &[],
        category: Category::Bus,
        summary: "Set a property",
        syntax: "set <destination> <path> <interface.property> <signature> <value>",
        args: &[
            ("<destination> <path> <interface.property>", "The property."),
            (
                "<signature> <value>",
                "Its new value, as for call: u 7, s text, as 2 a b.",
            ),
        ],
        examples: &["dbusdo set com.example.App /com/example/App com.example.App.Level u 7"],
        needs: "A bus, and a service whose property may be set.",
        permission_dialog: true,
        needs_privilege: false,
        side_effects: true,
        notes: "Calls org.freedesktop.DBus.Properties.Set, recorded as an act like call. Fails when the service answers with an error.",
        layer: Some("drive"),
        maturity: Some(Maturity::Beta),
    },
    Doc {
        name: "own",
        aliases: &[],
        category: Category::Bus,
        summary: "Hold a name for a time, then give it up",
        syntax: "own [--replace] <name> <seconds>",
        args: &[
            ("<name>", "The well-known name to take."),
            ("<seconds>", "How long to hold it."),
            ("--replace", "Ask to take it from an owner that allows it."),
        ],
        examples: &[
            "dbusdo own com.example.Test 5",
            "dbusdo own --replace org.freedesktop.Notifications 10",
        ],
        needs: "A bus whose policy lets this user own the name. The system bus mostly doesn't.",
        permission_dialog: false,
        needs_privilege: false,
        side_effects: true,
        notes: "Calls RequestName without queueing, holds the name, then ReleaseName. Callers of the name reach this \
                connection meanwhile and get no answer, which is a way to test how a program behaves when its \
                service doesn't answer. Recorded with the bus's reply: primary_owner, exists, and so on. Fails when \
                the name wasn't taken.",
        layer: Some("drive"),
        maturity: Some(Maturity::Beta),
    },
    Doc {
        name: "start",
        aliases: &[],
        category: Category::Bus,
        summary: "Start a service by its name, and time it until its name has an owner",
        syntax: "start <name>",
        args: &[("<name>", "The name of a service the bus can start.")],
        examples: &["dbusdo start org.freedesktop.Notifications"],
        needs: "A bus that can start the service.",
        permission_dialog: false,
        needs_privilege: false,
        side_effects: true,
        notes: "Calls StartServiceByName, then waits for the name's owner to change, within the run's time limit. Records \
                the time to the bus's answer and to the name having an owner. A service already running answers at once. \
                dbussee record beside it, with its journal, gives dbustell activation the rest.",
        layer: Some("wake"),
        maturity: Some(Maturity::Beta),
    },
    Doc {
        name: "pause",
        aliases: &[],
        category: Category::Scripting,
        summary: "Wait before the next command of the chain",
        syntax: "pause <seconds>",
        args: &[(
            "<seconds>",
            "How long to wait. A fraction is allowed: 0.25.",
        )],
        examples: &["dbusdo pause 2", "dbusdo pause 0.5 help pause"],
        needs: "Nothing.",
        permission_dialog: false,
        needs_privilege: false,
        side_effects: false,
        notes: "The wait counts against the run's time limit (`--timeout`).",
        layer: None,
        maturity: Some(Maturity::Stable),
    },
    Doc {
        name: "retry",
        aliases: &[],
        category: Category::Scripting,
        summary: "Run the next command up to N times until it succeeds",
        syntax: "retry <count> <command...>",
        args: &[(
            "<count>",
            "The most attempts, the first included. At least 1.",
        )],
        examples: &["dbusdo retry 3 pause 1", "dbusdo soft retry 3 pause 1"],
        needs: "Nothing of its own.",
        permission_dialog: false,
        needs_privilege: false,
        side_effects: false,
        notes: "It applies to the next command of the chain and to no other. Half a second passes \
                between attempts. With `soft`, the chain goes on even when every attempt failed.",
        layer: None,
        maturity: Some(Maturity::Stable),
    },
    Doc {
        name: "soft",
        aliases: &[],
        category: Category::Scripting,
        summary: "Let the next command fail without ending the chain",
        syntax: "soft <command...>",
        args: &[],
        examples: &[
            "dbusdo soft pause 1 pause 2",
            "dbusdo soft retry 2 help no-such-command",
        ],
        needs: "Nothing of its own.",
        permission_dialog: false,
        needs_privilege: false,
        side_effects: false,
        notes: "It applies to the next command of the chain and to no other. The failure is still \
                reported, and still written to the JUnit file, marked as allowed.",
        layer: None,
        maturity: Some(Maturity::Stable),
    },
    Doc {
        name: "session",
        aliases: &["repl", "interactive"],
        category: Category::Scripting,
        summary: "Read commands from standard input, a chain on each line",
        syntax: "session",
        args: &[],
        examples: &["dbusdo session", "dbusdo pause 1 session"],
        needs: "Standard input.",
        permission_dialog: false,
        needs_privilege: false,
        side_effects: false,
        notes: "Each line is a chain, run when the line is entered. A chain that fails ends that line \
                and not the session. `exit`, `quit` or the end of input ends the session. The run's \
                time limit doesn't apply while the session waits for a line.",
        layer: None,
        maturity: Some(Maturity::Beta),
    },
    Doc {
        name: "run",
        aliases: &[],
        category: Category::Scripting,
        summary: "Run a script: A file of chains, one on each line",
        syntax: "run <script>",
        args: &[(
            "<script>",
            "A text file. By convention its name ends in `.dbusdo-script`.",
        )],
        examples: &[
            "dbusdo run setup.dbusdo-script",
            "dbusdo retry 2 run setup.dbusdo-script",
        ],
        needs: "The file.",
        permission_dialog: false,
        needs_privilege: false,
        side_effects: false,
        notes: "Each line is a chain. Empty lines and lines that start with `#` are passed over. A part \
                in double quotes is one word. `{env:NAME}` in a word is replaced with that environment \
                variable, and a variable that isn't set is an error. The first line that fails ends the \
                script. A script can't open a session, another script or a recording.",
        layer: None,
        maturity: Some(Maturity::Beta),
    },
    Doc {
        name: "play",
        aliases: &[],
        category: Category::Scripting,
        summary: "Play a recording back with its timing",
        syntax: "play <recording> [speed]",
        args: &[
            (
                "<recording>",
                "A file `--record` wrote. By convention its name ends in `.dbusdo`.",
            ),
            (
                "[speed]",
                "How many times faster than recorded. 2 is twice as fast, 0.5 half. Default: 1.",
            ),
        ],
        examples: &["dbusdo play morning.dbusdo", "dbusdo play morning.dbusdo 2"],
        needs: "The file.",
        permission_dialog: false,
        needs_privilege: false,
        side_effects: false,
        notes: "Each command starts at the moment it started when recorded, divided by the speed, or \
                as soon as the command before it has ended if that is later. The rules of `run` apply.",
        layer: None,
        maturity: Some(Maturity::Beta),
    },
    Doc {
        name: "convert",
        aliases: &[],
        category: Category::Scripting,
        summary: "Write a recording as a script, or a script as a recording",
        syntax: "convert <input> <output>",
        args: &[
            (
                "<input>",
                "A recording (`.dbusdo`) or a script (`.dbusdo-script`).",
            ),
            (
                "<output>",
                "A file of the other kind. The direction is read from the two names.",
            ),
        ],
        examples: &[
            "dbusdo convert morning.dbusdo morning.dbusdo-script",
            "dbusdo convert setup.dbusdo-script setup.dbusdo",
        ],
        needs: "The input file. It reads no bus.",
        permission_dialog: false,
        needs_privilege: false,
        side_effects: false,
        notes: "A script made from a recording loses the timing. A recording made from a script has \
                every line at the start, so it plays back with no waits.",
        layer: None,
        maturity: Some(Maturity::Beta),
    },
    help_entry(&["dbusdo help", "dbusdo help retry", "dbusdo help scripting"]),
];

/// The registry of `program`.
pub(crate) fn commands(program: Program) -> &'static [Doc] {
    match program {
        Program::See => SEE,
        Program::Do => DO,
        Program::Tell => TELL,
        Program::Keep => KEEP,
        Program::Monitor => MONITOR,
    }
}

/// What a program is, in one sentence, for its help and its man page.
pub(crate) fn about(program: Program) -> &'static str {
    match program {
        Program::See => {
            "Watches a D-Bus bus and reads what describes it. It can't start or change anything."
        }
        Program::Do => "Drives a D-Bus bus, and records everything it does.",
        Program::Tell => "Reads a stored capture and says what happened. It needs no bus.",
        Program::Keep => {
            "The optional service that keeps a rolling record. No other program requires it."
        }
        Program::Monitor => {
            "The helper that becomes a monitor, reads and guards in a process of its own, and passes each message on to the recorder. It does nothing else."
        }
    }
}

/// How a program is called.
pub(crate) fn usage(program: Program) -> &'static str {
    match program {
        Program::Do => "dbusdo [FLAGS] <command> [arguments] [<command> [arguments]]...",
        Program::See => "dbussee [FLAGS] <command> [arguments]",
        Program::Tell => "dbustell [FLAGS] <command> [arguments]",
        Program::Keep => "dbuskeep [FLAGS] <command> [arguments]",
        Program::Monitor => "dbussee-monitor [FLAGS] <command> [arguments]",
    }
}

/// The layers a program may hold commands of, as a sentence.
pub(crate) fn layers_sentence(program: Program) -> String {
    let labels: Vec<_> = program.layers().iter().map(|layer| layer.label()).collect();
    if labels.is_empty() {
        "It holds commands of no layer: It touches no bus.".to_owned()
    } else {
        format!(
            "It may hold commands of these layers: {}.",
            labels.join(", ")
        )
    }
}

/// What applies to a program beyond its commands.
fn prose(program: Program) -> String {
    let mut out = String::new();
    if program == Program::Do {
        out.push_str(
            "THE CHAIN:\n  Commands run in order, left to right, in one run. Flags come before the first\n  \
             command. `retry <N>` and `soft` each change the next command and no other.\n  \
             A command that fails ends the chain unless it was marked `soft`.\n  \
             `--record <file>` writes the run as a recording that `play` plays back.\n  \
             Commands that need no bus: pause, run, play, convert, session, help.\n\n",
        );
    } else {
        out.push_str(
            "ONE COMMAND:\n  One command in each run. Flags may stand anywhere on the line.\n\n",
        );
    }
    out.push_str(
        "EXIT CODES:\n  0  The command did its job.\n  1  The command failed.\n  \
         2  A usage error, or the time limit ran out.\n\n",
    );
    let built = match program {
        Program::See => {
            "Every stage of the build plan: It asks a bus about itself, reads /proc and the host's\n  \
             journal, records a bus's traffic, reads policy and sandboxes from files, and asks a running\n  \
             service for its interfaces with the flag that forbids starting it. It starts and changes\n  \
             nothing."
        }
        Program::Tell => {
            "Every stage of the build plan: It reads what `dbussee` and `dbusdo` write: Health, findings,\n  \
             timing and its split at each socket, pending calls, names, errors, signals, activation,\n  \
             comparison, drift, audits and sandboxes, scrubbing and the standard capture files. It\n  \
             touches no bus."
        }
        Program::Monitor => {
            "Every stage of the build plan: It listens and guards in a process of its own, for the\n  \
             recorder, and with privilege for the members of lamco-dbus-monitor on the system bus."
        }
        Program::Do => {
            "Every stage of the build plan: It calls, emits, sets, owns names, starts services, replays,\n  \
             loads a bus and relays a program, each act recorded at the caller."
        }
        Program::Keep => {
            "Every stage of the build plan: It keeps the last minutes of a bus for the other programs,\n  \
             and with the kernel feature, the kernel's stamps at every bus socket."
        }
    };
    let _ = writeln!(
        out,
        "THIS VERSION:\n  {built} {}\n",
        layers_sentence(program)
    );
    out
}

/// The text after clap's own under `--help`: The command table and the prose.
pub(crate) fn after_help(program: Program) -> String {
    let mut out = String::from("COMMANDS:\n");
    out.push_str(&command_table(commands(program)));
    out.push_str(&prose(program));
    let _ = writeln!(
        out,
        "Run `{bin} help` for every command in detail, or `{bin} help <command>` for one.",
        bin = program.bin()
    );
    out
}

/// The text of `<bin> help`.
fn full_help(program: Program) -> String {
    let mut out = format!(
        "{}: {}\n\nUSAGE:\n  {}\n\n",
        program.bin(),
        about(program),
        usage(program)
    );
    out.push_str(&command_listing(commands(program)));
    out.push_str(&prose(program));
    out
}

fn see_help() -> String {
    full_help(Program::See)
}
fn do_help() -> String {
    full_help(Program::Do)
}
fn tell_help() -> String {
    full_help(Program::Tell)
}
fn keep_help() -> String {
    full_help(Program::Keep)
}
fn monitor_help() -> String {
    full_help(Program::Monitor)
}

/// A program's help data, as the shared formatters take it.
pub(crate) fn pages(program: Program) -> HelpPages<Category> {
    HelpPages {
        bin: program.bin(),
        commands: commands(program),
        full_help: match program {
            Program::See => see_help,
            Program::Do => do_help,
            Program::Tell => tell_help,
            Program::Keep => keep_help,
            Program::Monitor => monitor_help,
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::help_core::{all_command_names, command_help};
    use crate::layer::Layer;

    const PROGRAMS: [Program; 5] = [
        Program::See,
        Program::Do,
        Program::Tell,
        Program::Keep,
        Program::Monitor,
    ];

    /// Everything a person can read from a program's help, in one text.
    fn all_help(program: Program) -> String {
        let mut out = format!(
            "==== {} --help (after clap's own)\n{}",
            program.bin(),
            after_help(program)
        );
        let _ = write!(out, "==== {} help\n{}", program.bin(), full_help(program));
        for doc in commands(program) {
            let text = command_help(program.bin(), commands(program), doc.name)
                .expect("an entry has help");
            let _ = write!(out, "==== {} help {}\n{text}", program.bin(), doc.name);
        }
        out
    }

    /// The help output is held still: A change to it is a change someone made
    /// on purpose and stored with `LAMCO_DBUS_TOOLS_UPDATE_SNAPSHOTS=1`.
    #[test]
    fn help_output_matches_its_snapshot() {
        for program in PROGRAMS {
            let path = format!(
                "{}/tests/snapshots/{}.help.txt",
                env!("CARGO_MANIFEST_DIR"),
                program.bin()
            );
            let now = all_help(program);
            if std::env::var_os("LAMCO_DBUS_TOOLS_UPDATE_SNAPSHOTS").is_some() {
                std::fs::write(&path, &now).expect("writing a snapshot");
            }
            let stored = std::fs::read_to_string(&path).unwrap_or_default();
            assert!(
                stored == now,
                "the help of {} differs from {path}",
                program.bin()
            );
        }
    }

    #[test]
    fn every_command_states_a_layer_its_program_may_hold_or_none() {
        for program in PROGRAMS {
            for doc in commands(program) {
                if let Some(label) = doc.layer {
                    let layer = Layer::ALL.iter().find(|layer| layer.label() == label);
                    let layer =
                        layer.unwrap_or_else(|| panic!("`{}` names no layer: {label}", doc.name));
                    assert!(
                        program.may_hold(*layer),
                        "{} may not hold `{}`",
                        program.bin(),
                        doc.name
                    );
                }
            }
        }
    }

    #[test]
    fn every_entry_is_complete_and_no_name_is_used_twice() {
        for program in PROGRAMS {
            let names = all_command_names(commands(program));
            let mut unique = names.clone();
            unique.dedup();
            assert_eq!(names, unique, "{}", program.bin());
            for doc in commands(program) {
                assert!(
                    !doc.summary.is_empty() && !doc.syntax.is_empty() && !doc.needs.is_empty(),
                    "{}",
                    doc.name
                );
                assert!(!doc.examples.is_empty(), "`{}` has no example", doc.name);
                assert!(doc.maturity.is_some(), "`{}` states no maturity", doc.name);
                assert!(
                    doc.syntax.starts_with(doc.name),
                    "`{}`: syntax starts with the name",
                    doc.name
                );
                // An example may be a pipeline, and the program may take flags
                // before the command: It has to run this command of this program.
                for example in doc.examples {
                    let runs_it = example.split('|').any(|part| {
                        let mut words = part.split_whitespace();
                        // In a chain the command may stand anywhere after the flags.
                        words.next() == Some(program.bin())
                            && if program == Program::Do {
                                words.any(|w| w == doc.name || doc.aliases.contains(&w))
                            } else {
                                // A command of two words, `sandbox list`, is
                                // its first two words that aren't flags.
                                let n = doc.name.split(' ').count();
                                words
                                    .filter(|w| !w.starts_with('-'))
                                    .take(n)
                                    .collect::<Vec<_>>()
                                    .join(" ")
                                    == doc.name
                            }
                    });
                    let modifier =
                        matches!(doc.name, "soft" | "retry") && example.starts_with(program.bin());
                    assert!(
                        runs_it || modifier,
                        "`{example}` doesn't run {} {}",
                        program.bin(),
                        doc.name
                    );
                }
            }
        }
    }
}
