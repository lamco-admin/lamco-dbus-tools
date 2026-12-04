#!/bin/bash
# Run in a terminal on the VM's GNOME desktop, as the test user: Each test goes
# through the toolkit's relay, and needs an answer on the screen.
cd /var/tmp/relaytest || exit 1
export PATH=/var/tmp/relaytest/bin:$PATH
step() {
  printf '\n==== %s\n%s\n' "$1" "$2"
  read -r -p "Press Enter to start it... " _
}
. /etc/os-release; echo "$PRETTY_NAME; $(dbussee --bus system bus | head -1); $(dbussee bus | head -1)"
step "1 of 4: A password prompt, which you CANCEL" \
  "An administrator's password prompt appears. Press Cancel."
dbusdo --bus system --out polkit-cancel.json relay python3 polkit_check.py 2>&1 | tee polkit-cancel.txt
step "2 of 4: The same prompt, which you ALLOW" \
  "Enter your password and press Authenticate."
dbusdo --bus system --out polkit-allow.json relay python3 polkit_check.py 2>&1 | tee polkit-allow.txt
step "3 of 4: A file chooser, where you CHOOSE A FILE" \
  "A file chooser opens. Pick any file and press Open."
dbusdo --out portal-chosen.json relay python3 portal_open.py 2>&1 | tee portal-chosen.txt
step "4 of 4: The same file chooser, which you CLOSE" \
  "Close it without choosing: Cancel, or the X at its top right."
dbusdo --out portal-cancel.json relay python3 portal_open.py 2>&1 | tee portal-cancel.txt
printf '\n==== Done. Thank you: The results are in /var/tmp/relaytest.\n'
