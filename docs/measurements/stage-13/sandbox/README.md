# The sandbox how-tos run again on the final build

*Run 2026-12-02 on Fedora 45 (a test VM) in its GNOME session, Flatpak 1.18.4 and xdg-dbus-proxy 0.1.9,
with version 0.1.0 at stage 13. GNOME Calculator was installed from Flathub for the run and removed after.
`run.txt` is the output of `run.sh` as it then was; `out/inventory.json` is the inventory the traffic was read
against.*

The three how-tos, listing what applications may reach, looking from inside a sandbox, and testing a grant,
now quote this run. The evaluator and the real proxy agreed on all 384 probes of the calculator's grant from
its files, all 389 from its running instance, and all 389 of a grant given by hand.

The end of `run.txt` shows a fault in the script as it ran, since fixed: It stopped every user service that
was running at the end and not at the start, and its start was taken before GNOME had finished starting, so
it stopped the session's own services with the rest. The VM was restarted to bring the session back. The
script, and the calculator use case's, which did the same, now stop only the application's own unit and
Flatpak's two helper services by name, when the run started them, and remove only the Flatpak refs that
weren't installed before.
