"""Linux PTY smoke test. Run `cargo build && python tests/pty.py` from project root."""

import base64
import fcntl
import os
from pathlib import Path
import re
import select
import struct
import subprocess
import tempfile
import termios


def expect(fd, marker):
    output = bytearray()
    while marker not in output:
        if not select.select([fd], [], [], 3)[0]:
            raise AssertionError(f"Missing {marker!r} in {output[-300:]!r}")
        output.extend(os.read(fd, 65536))
    return output


def check(master, path):
    selection = '中文\tcode\nsecond'.encode()
    marker = b'\033]777;ji;sel;' + base64.b64encode(selection) + b'\007'
    start = b'\033]777;ji;start\007'
    initial = expect(master, b'\033[?25h')
    assert start in initial and b'\033]11;' not in initial
    # F4 repaints with a different palette, not a different file or selection.
    os.write(master, b'\033OS')
    alternate = expect(master, b'\033[?25h')
    def palette(frame):
        return re.search(rb'48;2;[0-9;]+m', frame).group()
    assert palette(initial) != palette(alternate)
    assert b'file.txt' in alternate and b'\033]777;ji;sel;' not in alternate

    # F2 hands selection back to the terminal, without a line-number prefix.
    os.write(master, b'\033OQ')
    native = expect(master, b'\033[2;1H')
    assert b'\033]777;ji;end\007' in native and b'\033[?1006l' in native
    first = native.split(b'\033[1;1H', 1)[1].split(b'\033[2;1H', 1)[0]
    assert re.sub(rb'\033\[[0-9;:]*[a-zA-Z]', b'', first).startswith('中文'.encode())
    os.write(master, b'\033OQ')
    expect(master, start)

    # F3 hides the gutter: text now starts in SGR column 1.
    os.write(master, b'\033OR\033[<0;1;1M\033[<32;7;2M\033[<0;7;2m')
    expect(master, marker)
    # Restore numbers and click line 2. The snapshot must be source text only.
    os.write(master, b'\033OR\033[<0;3;2M\033[<0;3;2m')
    expect(master, b'\033]777;ji;sel;' + base64.b64encode(b'second line\n') + b'\007')
    # SGR press, drag and release. No OSC 52 write unless explicitly requested.
    os.write(master, b'\033[<0;6;1M\033[<32;12;2M\033[<0;12;2m')
    output = expect(master, marker)
    assert b'\033]52;' not in output
    os.write(master, b'\033[200~a\rb\033[201~\x13')
    expect(master, b'Saved')
    assert path.read_bytes() == b'a\nb line\n'
    os.write(master, b'\x1a\x13')
    expect(master, b'Saved')
    assert path.read_bytes() == selection + b' line\n'
    os.write(master, b'\x03')
    expect(master, b'\033]777;ji;end\007')


with tempfile.TemporaryDirectory() as root:
    path = Path(root) / 'file.txt'
    path.write_text('中文\tcode\nsecond line\n', encoding='utf-8')
    master, slave = os.openpty()
    fcntl.ioctl(slave, termios.TIOCSWINSZ, struct.pack('HHHH', 12, 60, 0, 0))
    before = termios.tcgetattr(slave)
    with subprocess.Popen(['target/debug/ji', path], stdin=slave, stdout=slave) as child:
        try:
            check(master, path)
            assert child.wait(timeout=3) == 0
            assert termios.tcgetattr(slave) == before
        finally:
            if child.poll() is None:
                child.terminate()
    os.close(master)
    os.close(slave)
