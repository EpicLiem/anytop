"""Unix PTY integration checks; no browser or terminal emulator dependency."""
import fcntl
import json
import os
import pty
import select
import signal
import struct
import subprocess
import sys
import termios
import time

BINARY = os.path.abspath(sys.argv[1] if len(sys.argv) > 1 else "target/debug/anytop")


def size(fd, width, height):
    fcntl.ioctl(fd, termios.TIOCSWINSZ, struct.pack("HHHH", height, width, 0, 0))


def run_terminal(args, actions=(), payload=None, expected=0, binary=BINARY):
    master, slave = pty.openpty()
    size(slave, 120, 40)
    original = termios.tcgetattr(slave)

    def setup():
        os.setsid()
        fcntl.ioctl(slave, termios.TIOCSCTTY, 0)

    process = subprocess.Popen(
        [binary, *args], stdin=slave if payload is None else subprocess.PIPE,
        stdout=slave, stderr=slave, preexec_fn=setup,
        env={**os.environ, "TERM": "xterm-256color"},
    )
    output = bytearray()

    def drain(seconds):
        until = time.monotonic() + seconds
        while time.monotonic() < until:
            if select.select([master], [], [], 0.02)[0]:
                output.extend(os.read(master, 65536))

    try:
        if payload is not None:
            process.stdin.write(payload)
            process.stdin.close()
        drain(0.4)
        for action in actions:
            if isinstance(action, tuple):
                size(slave, *action)
                os.kill(process.pid, signal.SIGWINCH)
            else:
                os.write(master, action)
            drain(0.12)
        deadline = time.monotonic() + 15
        while process.poll() is None and time.monotonic() < deadline:
            drain(0.05)
        assert process.poll() is not None, "terminal process hung"
        drain(0.1)
        assert process.returncode == expected, output.decode(errors="replace")[-3000:]
        assert b"panicked" not in output, output.decode(errors="replace")[-3000:]
        assert termios.tcgetattr(slave) == original, "terminal attributes were not restored"
        assert b"\x1b[?1049l" in output, "alternate screen not restored"
        return bytes(output)
    finally:
        if process.poll() is None:
            process.kill()
            process.wait()
        os.close(master)
        os.close(slave)


menu = run_terminal([], [b"m", b"\r", b"\t", b"\x1b[C", b"\x1b", b"\x1b[B", b"\r", b"\x1b[B", b"\x1b", b"\x1b", b"q"])
assert b"\x1b[?1000l" in menu, "mouse capture not restored"
run_terminal([], [b"m", b"\x1b[A", b"\r"])

out = run_terminal(
    ["--demo", "--interval", "200"],
    [b"?", b"?", b"t", b"T", b"/python", b"\r", b"\x1b", b"s", b"r",
     b"j", b"\x1b", b"]", b"[", b"\x1b[6~", b"\x1b[5~", b" ", b" ", b"+", b"-",
     b"d", b"d", b"n", b"b", b"a", b"a", b"y", b"y", b"z", b"p", b"p", b"p", b"p",
     b"1234", b"1234", (35, 10), (80, 24), (120, 40), b"q"],
)
assert b"batch processing" in out and b"Terminal too small" in out
payload = b'{"type":"progress","id":"Pipeline","current":10,"total":10}\n'
out = run_terminal(["--input", "-", "--exit-on-eof"], payload=payload)
assert b"Pipeline" in out, "EOF dropped final telemetry"
out = run_terminal(["--input", "-"], [b"q"], payload=payload)
assert b"Pipeline" in out, "piped stdin lost keyboard control"
out = run_terminal(["--input", "-", "--exit-on-eof"], payload=b"{bad}\n", expected=1)
assert b"line 1" in out
snapshot = json.loads(subprocess.check_output([BINARY, "--snapshot"]))
assert snapshot["memory_total_bytes"] > 0
assert 0 <= snapshot["cpu_percent"] <= 100
assert len(subprocess.check_output([BINARY, "--list-themes"]).splitlines()) >= 42
failure = subprocess.run([BINARY], capture_output=True)
assert failure.returncode == 1 and b"needs a terminal" in failure.stderr
run_terminal([], [b"\x03"])
if len(sys.argv) > 2:
    example = os.path.abspath(sys.argv[2])
    out = run_terminal([], binary=example)
    assert b"complete" in out, "embedded progress did not finish"
    run_terminal([], [b"q"], binary=example)
print("PASS: keyboard, resize, pipe keyboard/EOF, invalid input, terminal cleanup, snapshot, themes, non-TTY")
