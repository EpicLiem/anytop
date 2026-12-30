#!/usr/bin/env python3
"""Run any command so AnyTop can watch it, without changing the command.

  anytop_run.py RUN_DIR -- python train.py --epochs 10
  anytop_watch.py -t command RUN_DIR

Writes RUN_DIR/run.log (stdout and stderr) and RUN_DIR/status.json (state, PID,
exit code). Exits with the command's exit code. Use tmux or nohup to outlive a shell.
"""
import argparse
import json
import os
from pathlib import Path
import signal
import socket
import subprocess
import sys
import time


def write_status(path, status):
    temporary = path.with_name(f".{path.name}.{os.getpid()}")
    temporary.write_text(json.dumps(status), encoding="utf-8")
    temporary.replace(path)


def main():
    prog = os.environ.pop("ANYTOP_COMMAND", None)  # Set by `anytop watch` and `anytop run`.
    usage = __doc__.replace("anytop_watch.py", "anytop watch").replace("anytop_run.py", "anytop run") if prog else __doc__
    parser = argparse.ArgumentParser(prog=prog, description=usage, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("run_directory", type=Path)
    parser.add_argument("command", nargs=argparse.REMAINDER)
    args = parser.parse_args()
    command = args.command[1:] if args.command[:1] == ["--"] else args.command
    if not command:
        parser.error("put the command after --")
    args.run_directory.mkdir(parents=True, exist_ok=True)
    log, status_path = args.run_directory / "run.log", args.run_directory / "status.json"
    if log.exists() or status_path.exists():
        parser.error(f"{args.run_directory} already holds a run; use a new directory")
    # The wrapper's PID is reported: it outlives the command long enough to record the result.
    now = time.time()
    status = dict(state="running", pid=os.getpid(), host=socket.gethostname(), started=now, updated=now)
    child = None
    received = []

    def forward(number, _frame):
        received.append(number)
        if child is not None and child.poll() is None:
            os.killpg(child.pid, number)

    for number in (signal.SIGTERM, signal.SIGINT, signal.SIGHUP):
        # Respect nohup, which starts us with SIGHUP ignored.
        if signal.getsignal(number) != signal.SIG_IGN:
            signal.signal(number, forward)
    write_status(status_path, status)
    code = 127
    try:
        with log.open("xb") as output:
            child = subprocess.Popen(command, stdin=subprocess.DEVNULL, stdout=output, stderr=subprocess.STDOUT, start_new_session=True,
                                     env={"PYTHONUNBUFFERED": "1", **os.environ})
            if received:
                os.killpg(child.pid, received[-1])
            code = child.wait()
    except OSError as error:
        with log.open("ab") as output:
            output.write(f"anytop-run: {error}\n".encode())
    finally:
        code = 128 - code if code < 0 else code
        status.update(state="complete" if code == 0 else "failed", exit_code=code, updated=time.time())
        write_status(status_path, status)
    return code


if __name__ == "__main__":
    sys.exit(main())
