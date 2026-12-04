# The tutorials run again on the final build

*Run 2026-12-02 on Fedora 45 (a test VM) in its GNOME session, session bus dbus-broker 37, with version
0.1.0 at stage 13. `run.sh` ran each step of "Your first recording" and "Driving a service" as written, and
`run.txt` is its output.*

What held, and what changed in the pages:

- **Driving a service:** Every step held. On dbus-broker `replay` also said "5 left out", the daemon's calls
  passed on to the shell by unique name, which the recording took because dbus-broker doesn't apply a
  rule's destination. The page now says so.
- **Your first recording, step 3:** On dbus-broker `--service` took the whole bus, 68 messages, with the note
  and `BUS-004` saying so. The page said a recording takes that name and nothing else; it now says what
  happens on dbus-broker and how `--rules-as-specified` with `dbuskeep` gives the rule as written.
- **Step 4:** The page's `jq` command dropped every message without a member, every reply among them. The
  capture format writes an absent value as the string `"null"`, and `.member.str?` on a string gives
  nothing, so jq made no object at all. `run.txt` shows the old command's output: Calls and signals, no
  replies. The page's command is now `(.member.str? // null)`, which on a recording of the same 42 messages
  gave all 42, 18 of them replies.
- **Step 6:** The ring fired and wrote what led up to the error, as the page says. The page said its last
  record names what fired it; the record that does is the instrument's `ring` record, as `fired_by`, and the
  page now shows how to read it.

`run.sh` is kept as it ran, with the old `jq` command.
