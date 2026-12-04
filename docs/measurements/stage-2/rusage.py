#!/usr/bin/env python3
"""Runs a command and writes its peak resident memory (KiB), user and system CPU seconds to a file,
as GNU time's "%M %U %S" would. usage: rusage.py OUT CMD ARGS..."""
import os, subprocess, sys
p = subprocess.Popen(sys.argv[2:])
_, status, usage = os.wait4(p.pid, 0)
with open(sys.argv[1], "w") as out:
    out.write(f"{usage.ru_maxrss} {usage.ru_utime:.3f} {usage.ru_stime:.3f}\n")
sys.exit(os.waitstatus_to_exitcode(status))
