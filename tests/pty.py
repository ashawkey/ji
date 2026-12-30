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


def check_extension(master, path):
    selection = '中文\tcode\nsecond'.encode()
    marker = b'\033]777;selection;set;' + base64.b64encode(selection) + b'\007'
    start = b'\033]777;selection;begin;edit-keys\007'
    initial = expect(master, b'\033[?25h')
    assert start in initial and b'\033]11;' not in initial
    # F4 repaints with a different palette, not a different file or selection.
    os.write(master, b'\033OS')
    alternate = expect(master, b'\033[?25h')
    def palette(frame):
        return re.search(rb'48;2;[0-9;]+m', frame).group()
    assert palette(initial) != palette(alternate)
    assert b'file.txt' in alternate and b'\033]777;selection;set;' not in alternate

    # F2 hands selection back to the terminal, without a line-number prefix.
    os.write(master, b'\033OQ')
    native = expect(master, b'\033[2;1H')
    assert b'\033]777;selection;end\007' in native and b'\033[?1006l' in native
    first = native.split(b'\033[1;1H', 1)[1].split(b'\033[2;1H', 1)[0]
    assert re.sub(rb'\033\[[0-9;:]*[a-zA-Z]', b'', first).startswith('中文'.encode())
    os.write(master, b'\033OQ')
    expect(master, start)

    os.write(master, b'\x1b[<0;6;1M\x1b[<0;6;1m')
    expect(master, b'\033]777;selection;clear\007')

    # F3 hides the gutter: text now starts in SGR column 1.
    os.write(master, b'\033OR\033[<0;1;1M\033[<32;7;2M\033[<0;7;2m')
    expect(master, marker)
    # Restore numbers and click line 2. The snapshot must be source text only.
    os.write(master, b'\033OR\033[<0;3;2M\033[<0;3;2m')
    expect(master, b'\033]777;selection;set;' + base64.b64encode(b'second line\n') + b'\007')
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
    expect(master, b'\033]777;selection;end\007')


def check_standalone(master, path):
    output = expect(master, b'\033[?25h')
    assert b'\033[>3u' in output
    os.write(master, b'\033[<0;6;1M\033[<32;12;2M\033[<0;12;2m\033[<2;16;3M\033[<2;16;3m')
    output += expect(master, b'Screen Copy')
    assert b'\033]52;' not in output and b'\033]777;' not in output
    # Left click Copy; the selection contains the source tab, not the gutter.
    os.write(master, b'\033[<0;17;3M\033[<0;17;3m')
    copy = b'\033]52;c;' + base64.b64encode('中文\tcode\nsecond'.encode()) + b'\007'
    output += expect(master, copy)
    # CSI-u Ctrl+Shift+C and Super+C are copy, never interrupt.
    for key in (b'\033[99;6u', b'\033[99;9u'):
        os.write(master, key)
        output += expect(master, copy)
    # F7, Down, Enter: prompt for a user paste, never query the clipboard.
    os.write(master, b'\033[18~\033[B\r')
    output += expect(master, b'Paste with')
    os.write(master, b'\033[200~one\rtwo\033[201~\x13')
    output += expect(master, b'Saved')
    assert path.read_bytes() == b'one\ntwo line\n'
    os.write(master, b'\x03')
    output += expect(master, b'\033[?1049l')
    assert b'\033[<1u' in output and b'\033]777;' not in output
    assert output.count(b'\033]52;') == 3


def run(check, enhanced):
    with tempfile.TemporaryDirectory() as root:
        path = Path(root) / 'file.txt'
        path.write_text('中文\tcode\nsecond line\n', encoding='utf-8')
        master, slave = os.openpty()
        fcntl.ioctl(slave, termios.TIOCSWINSZ, struct.pack('HHHH', 12, 60, 0, 0))
        before = termios.tcgetattr(slave)
        env = os.environ.copy()
        env.pop('TERM_SELECTION', None)
        if enhanced:
            env['TERM_SELECTION'] = '1'
        with subprocess.Popen(['target/debug/ji', path], stdin=slave, stdout=slave, env=env) as child:
            try:
                check(master, path)
                assert child.wait(timeout=3) == 0
                assert termios.tcgetattr(slave) == before
            finally:
                if child.poll() is None:
                    child.terminate()
        os.close(master)
        os.close(slave)


run(check_standalone, False)
run(check_extension, True)
