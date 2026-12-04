# Permission prompts and a portal through the relay, with someone at the screen

Run 2026-11-30 on deb13-gnome (a test VM, Debian 13, GNOME), with the
static build of version 0.1.0. A person ran `run-at-the-screen.sh` from a terminal on the GNOME desktop and
answered each dialog. `polkit_check.py` asks polkit whether it may set the static hostname, letting it
prompt, with its own bus name as the subject; nothing is changed. `portal_open.py` asks the file chooser
portal to open a file and waits for its answer.

| Test | At the screen | What the program behind the relay got |
|---|---|---|
| polkit, on the system bus through the relay | The administrator's prompt appeared; cancelled | `authorized=False`, `polkit.dismissed: true` |
| polkit, again | The prompt appeared; a wrong password first, which the dialog let him retry, then the right one | `authorized=True`, `polkit.temporary_authorization_id: tmpauthz0` |
| The file chooser portal, on the session bus through the relay | The dialog appeared; a file chosen | Response 0, `file:///home/user/cell-rdpdo-default.toml` |
| The same | Closed with the X; the dialog has no Cancel button | Response 1, cancelled, no file |

Each run's relay said the bus saw the relay's process, not the program's, and that the two share the
user, the login session and the cgroup. That's what polkit and the portal decide by, and both prompted on
the session's screen and answered the program behind the relay.

The polkit subject is the program's bus name, which polkit resolves through the bus to the relay's
process: The path the relay changes. Started from a terminal outside the graphical session, over SSH, the
relay would share that session instead, which has no polkit agent to show a prompt.

## The evidence

`results-as-read.txt` is the four results as this session read them from the VM, each line cut at 400
characters by that read. The result files and the four relay captures were lost: Copying them back failed,
and the directory on the VM was removed after the copy without checking it. Running the four again needs
the VM and someone at its screen.

The pretty hostname was empty before and after.

## Also on 2026-11-30: `sandbox inside` in a real snap

`snap-inside-in-a-real-snap.txt`, on a test VM with the test snap of `docs/measurements/snap-firejail/`: The
bus answered, its id given, and the names refused by AppArmor, quoted. The AppArmor label and the sentence
about a Snap's profile didn't show: The label was read from `/proc/self/attr/current`. It's now read from
`/proc/self/attr/apparmor/current` first, and the snap is recognized by `SNAP_INSTANCE_NAME` too. Run in the
snap again on 2026-12-01 (`snap-inside-second-run.txt`): The sentence about a Snap's profile shows, from the
variable; the label still doesn't, so it isn't readable from inside a strict snap on Ubuntu 24.04 by either
file.
