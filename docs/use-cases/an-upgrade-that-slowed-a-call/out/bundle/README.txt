A bundle of one D-Bus capture, for someone else to read.

capture.json is the capture, scrubbed. Scrubbed: 86 bodies and 0 byte strings removed; the host name wasn't named; 0 user names and 0 email addresses replaced in 0 strings; the machine's and boot's ids hashed. The other files are the reports dbustell gives of it: health.txt, findings.json, timing.txt, pending.txt, names.txt, errors.txt, signals.txt. Each was written from the scrubbed capture, so none holds what was scrubbed.

What scrubbing can't find: A person's name written anywhere but a home directory's path, such as in a well-known name or an object path. Read the files before sending them.

Written by dbustell 0.1.0. Read capture.json with dbustell, or with dsitell of lamco-dsi-tools.
