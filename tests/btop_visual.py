"""Capture btop 1.3 reference chrome and compare AnyTop character/color/bold cells.

Requires: python -m pip install pyte
Run: python tests/btop_visual.py target/debug/anytop
Refresh fixtures intentionally: add --write-fixtures (requires btop 1.3.0).
Only static UI cells are saved; no process names, commands, hostnames or metrics.
"""
import fcntl
import json
import math
import os
from pathlib import Path
import pty
import select
import shutil
import struct
import subprocess
import sys
import tempfile
import termios
import time
import pyte

ROOT = Path(__file__).resolve().parent.parent
BINARY = str(Path(sys.argv[1]).resolve())
WRITE = "--write-fixtures" in sys.argv
CASES = [
    ("default-120x40", 120, 40, "default", False, False, False, True),
    ("dracula-80x24", 80, 24, "dracula", False, False, False, True),
    ("nord-160x50-reversed", 160, 50, "nord", True, True, True, False),
]


def capture(command, width, height, config_root, actions=()):
    master, slave = pty.openpty()
    fcntl.ioctl(slave, termios.TIOCSWINSZ, struct.pack("HHHH", height, width, 0, 0))
    def setup():
        os.setsid()
        fcntl.ioctl(slave, termios.TIOCSCTTY, 0)
    process = subprocess.Popen(command, stdin=slave, stdout=slave, stderr=slave,
        preexec_fn=setup, env={**os.environ, "TERM":"xterm-256color", "LANG":"C.UTF-8", "NO_COLOR":"1", "XDG_CONFIG_HOME":str(config_root)})
    screen = pyte.Screen(width, height)
    stream = pyte.ByteStream(screen)
    try:
        end = time.monotonic() + 1.5
        while time.monotonic() < end:
            if select.select([master], [], [], .03)[0]:
                stream.feed(os.read(master, 65536))
        for action in actions:
            os.write(master, action)
            end = time.monotonic() + .25
            while time.monotonic() < end:
                if select.select([master], [], [], .03)[0]:
                    stream.feed(os.read(master, 65536))
        frame = [[{"text":screen.buffer[y][x].data, "fg":screen.buffer[y][x].fg,
                   "bg":screen.buffer[y][x].bg, "bold":screen.buffer[y][x].bold}
                  for x in range(width)] for y in range(height)]
        os.write(master, b"\x03" if actions else b"q")
        end = time.monotonic() + 5
        while process.poll() is None and time.monotonic() < end:
            if select.select([master], [], [], .03)[0]:
                os.read(master, 65536)
        assert process.poll() == 0, f"{command[0]} failed or hung"
        return frame
    finally:
        if process.poll() is None:
            process.kill()
            process.wait()
        os.close(master)
        os.close(slave)


def cells(width, height, bottom, left, mem_below):
    ch = max(8, math.ceil(height * .32))
    mw = math.floor(width * .45 + .5)
    mh = math.ceil(height * .68) - ch
    nh = height - ch - mh
    cy = height-ch if bottom else 0
    ly = 0 if bottom else ch
    mx = width-mw if left else 0
    my = ly+nh if mem_below else ly
    ny = ly if mem_below else ly+mh
    px = 0 if left else mw
    pw = width-mw
    result = set()
    for yy,start,end in [
        (cy,0,width),(cy+ch-1,0,width),
        (my,mx,mx+mw),(my+mh-1,mx,mx+mw),
        (ny,mx,mx+8),(ny+nh-1,mx,mx+mw),
        (ly,px,px+pw),(ly+1,px+1,px+pw-3),
        (ly+height-ch-1,px,px+min(pw-14,49)),
    ]:
        result.update((xx,yy) for xx in range(start,end))
    return sorted(result, key=lambda p:(p[1],p[0]))


if __name__ == "__main__":
    if WRITE:
        assert "1.3.0" in subprocess.check_output(["btop","--version"]).decode(), "Reference version must be btop 1.3.0"
    failures=[]
    for name,w,h,theme,bottom,left,below,rounded in CASES:
        path=ROOT/"tests"/"fixtures"/f"btop-{name}.json"
        with tempfile.TemporaryDirectory(prefix="anytop-visual-") as directory:
            config_root=Path(directory)
            (config_root/"btop").mkdir()
            (config_root/"btop"/"themes").mkdir()
            shutil.copyfile(ROOT/"themes"/f"{theme}.theme",config_root/"btop"/"themes"/f"{theme}.theme")
            config=config_root/"btop"/"btop.conf"
            source=f'''color_theme = "{theme if theme!='default' else 'Default'}"
    shown_boxes = "cpu mem net proc"
    update_ms = 1000
    clock_format = ""
    check_temp = False
    show_battery = False
    show_cpu_freq = False
    cpu_bottom = {bottom}
    proc_left = {left}
    mem_below_net = {below}
    rounded_corners = {rounded}
    '''
            config.write_text(source)
            if WRITE:
                reference=capture(["btop","--utf-force"],w,h,config_root)
                entries=[{"x":x,"y":y,**reference[y][x]} for x,y in cells(w,h,bottom,left,below)]
                path.write_text(json.dumps({"reference":"btop 1.3.0", "width":w,"height":h,"theme":theme,
                    "cpu_bottom":bottom,"proc_left":left,"mem_below_net":below,"rounded_corners":rounded,
                    "cells":entries},ensure_ascii=False,indent=2)+"\n")
            config.write_text(source)
            actual=capture([BINARY,"--anytop-config",str(config)],w,h,config_root)
            fixture=json.loads(path.read_text())
            diff=[]
            for entry in fixture["cells"]:
                x,y=entry["x"],entry["y"]
                for field in ("text","fg","bg","bold"):
                    if entry[field]!=actual[y][x][field]:
                        diff.append((x,y,field,entry[field],actual[y][x][field]))
            if diff:
                failures.append(name)
                print(name, len(diff), "differences:",diff[:24])
            else:
                print(f"PASS {name}: {len(fixture['cells'])} chrome cells match text, foreground, background and bold")
    assert not failures, f"Visual regressions: {failures}"
