"""Linux PTY smoke test. Run `cargo build && python tests/pty.py` from project root."""

import base64
import fcntl
from functools import partial
import os
from pathlib import Path
import re
import select
import struct
import subprocess
import tempfile
import termios


SHOW = b'\033[?25h'
RESET = b'\033[0m'
PROMPT = b'\033[K:'
KEYS = b'\033]777;selection;begin;edit-keys\007\033]777;selection;copy-key\007'
PROFILE = KEYS + b'\033]777;selection;app-menu\007'
END = b'\033]777;selection;end\007'


def expect(fd, *markers):
    # One read can span several redraws. Wait for the cursor (or status reset)
    # *after* the result, not the one following an intermediate command prefix.
    output = bytearray()
    pos = 0
    for marker in markers:
        while (index := output.find(marker, pos)) < 0:
            if not select.select([fd], [], [], 3)[0]:
                raise AssertionError(f"Missing {marker!r} in {output[-300:]!r}")
            output.extend(os.read(fd, 65536))
        pos = index + len(marker)
    return output


def command(master, name, result, end=SHOW):
    os.write(master, b'\x10' + name + b'\r')
    return expect(master, result, end)


def check_commands(master, path):
    original = path.read_bytes()
    expect(master, SHOW)
    os.write(master, b'\x01')
    expect(master, b'selected', SHOW)
    # F2/3/4/6/7 must do nothing. Save fences the ignored keys; the toggles
    # below also check that the theme and gutter still have their defaults.
    os.write(master, b'\033OQ\033OR\033OS\033[17~\033[18~\x13')
    output = expect(master, b'Saved', SHOW)
    assert b'\033[?1006l' not in output and b'Screen Copy' not in output
    assert b'\033]52;' not in output
    command(master, b'th', b'Theme: light')
    command(master, b'num', b'Line numbers: off')

    # Check the actual input, not a matching name in the suggestions.
    os.write(master, b'\x10')
    prompt = expect(master, PROMPT, b'Tab', SHOW)
    assert re.search(rb'\033\[12;\d+H\033\[\?25h', prompt)
    os.write(master, b'th\t')
    expect(master, PROMPT + b'theme ', SHOW)
    os.write(master, b'\033[B\r')
    expect(master, b'Theme: dark', SHOW)
    os.write(master, b'\x10numbers o\r')
    expect(master, b'Select with arrows or Tab', SHOW)
    os.write(master, b'\t')
    expect(master, PROMPT + b'numbers on', SHOW)
    os.write(master, b'\r')
    expect(master, b'Line numbers: on', SHOW)

    # A keyword can filter the list but cannot execute a command by itself.
    os.write(master, b'\x10clipboard\r')
    output = expect(master, b'Select with arrows or Tab', SHOW)
    os.write(master, b'\t')
    output += expect(master, PROMPT + b'copy ', SHOW)
    os.write(master, b'\x10')
    output += expect(master, b'selected', SHOW)
    assert b'\033]52;' not in output

    help_view = command(master, b'help', b'Ctrl+P', RESET)
    assert b'Ctrl+S' in help_view
    os.write(master, b'\033')
    expect(master, b'selected', SHOW)
    # A held Enter must not replace the selection after executing a command.
    command(master, b'copy', b'OSC 52 sent')
    os.write(master, b'\033[13;1:2u\x13')
    expect(master, b'Saved', SHOW)
    assert path.read_bytes() == original
    os.write(master, b'\x03')
    expect(master, b'\033[?1049l')


def check_resume(master, snapshot=b''):
    # A real resize must restore the profile and only the opted-in snapshot.
    fcntl.ioctl(master, termios.TIOCSWINSZ, struct.pack('HHHH', 13, 65, 0, 0))
    resized = expect(master, PROFILE + snapshot, b'selected', SHOW)
    native = command(master, b'screen', b'Screen selection', RESET)
    assert END in native and b'\033[?1006l' in native
    fcntl.ioctl(master, termios.TIOCSWINSZ, struct.pack('HHHH', 12, 60, 0, 0))
    screen = expect(master, b'Screen selection', RESET)
    assert b'\033]777;' not in screen
    os.write(master, b'\033')
    resumed = expect(master, PROFILE + snapshot, b'selected', SHOW)
    assert b'\033[?1006h' in resumed
    output = resized + native + screen + resumed
    assert b'\033]52;' not in output
    if not snapshot:
        assert b'\033]777;' not in output.replace(PROFILE, b'').replace(END, b'')


def check_default(master, path):
    output = expect(master, PROFILE, SHOW)
    os.write(master, b'\x01')
    output += expect(master, b'selected', SHOW)
    # Even a selection spanning off-screen lines is private until explicit copy.
    encoded = base64.b64encode(path.read_bytes())
    assert encoded not in output and b'\033]52;' not in output
    assert b'\033]777;' not in output.replace(PROFILE, b'')
    check_resume(master)
    os.write(master, b'\033[99;6u')
    copied = expect(master, b'\033]52;c;' + encoded + b'\007', SHOW)
    assert copied.count(b'\033]52;') == 1 and b'\033]777;' not in copied
    os.write(master, b'\x03')
    expect(master, END, b'\033[?1049l')


def check_extension(master, path):
    selection = '中文\tcode\nsecond'.encode()
    marker = b'\033]777;selection;set;' + base64.b64encode(selection) + b'\007'
    initial = expect(master, PROFILE, SHOW)
    assert b'\033]11;' not in initial
    # Compare the document repaint, not the colors of command suggestions.
    alternate = command(master, b'theme', b'Theme: light')

    def palette(output):
        frame = output.rsplit(b'\033[?25l', 1)[-1]
        return re.search(rb'48;2;[0-9;]+m', frame).group()

    assert palette(initial) != palette(alternate)
    assert b'\033]777;selection;set;' not in alternate

    # Hand selection back to the terminal, without a line-number prefix.
    native = command(master, b'screen', b'Screen selection', RESET)
    assert END in native and b'\033[?1006l' in native
    first = native.rsplit(b'\033[1;1H', 1)[1].split(b'\033[2;1H', 1)[0]
    assert re.sub(rb'\033\[[0-9;:]*[a-zA-Z]', b'', first).startswith('中文'.encode())
    resumed = command(master, b'screen', PROFILE)
    assert b'\033[?1006h' in resumed and b'file.txt' in resumed

    os.write(master, b'\x1b[<0;6;1M\x1b[<0;6;1m')
    expect(master, b'\033]777;selection;clear\007', SHOW)

    # Hide the gutter: text now starts in SGR column 1.
    command(master, b'numbers', b'Line numbers: off')
    os.write(master, b'\033[<0;1;1M\033[<32;7;2M\033[<0;7;2m')
    expect(master, marker, SHOW)
    # Restore numbers and click line 2. The snapshot must be source text only.
    command(master, b'numbers', b'Line numbers: on')
    os.write(master, b'\033[<0;3;2M\033[<0;3;2m')
    expect(master, b'\033]777;selection;set;' + base64.b64encode(b'second line\n') + b'\007', SHOW)
    # SGR press, drag and release. No OSC 52 write unless explicitly requested.
    os.write(master, b'\033[<0;6;1M\033[<32;12;2M\033[<0;12;2m')
    output = expect(master, marker, SHOW)
    # Application menu owns right clicks only when requested. Keep the source range.
    os.write(master, b'\033[<2;16;3M\033[<2;16;3m')
    output += expect(master, b'Screen Copy', RESET)
    os.write(master, b'\033')
    output += expect(master, marker, SHOW)
    # CSI-u Ctrl+P, bracketed paste and Esc must refresh the same snapshot.
    # Only the first pasted line enters the prompt; neither line executes.
    os.write(master, b'\033[112;5u')
    output += expect(master, marker, PROMPT, b'Tab', SHOW)
    os.write(master, b'\033[200~copy\rquit\033[201~')
    pasted = expect(master, marker, PROMPT + b'copy ', SHOW)
    assert b'quit' not in pasted
    output += pasted
    # Move and edit inside the prompt, not in the selected source text.
    os.write(master, b'\033[D')
    output += expect(master, marker, PROMPT + b'copy ', SHOW)
    os.write(master, b'\x7f')
    output += expect(master, marker, PROMPT + b'coy ', SHOW)
    os.write(master, b'p')
    output += expect(master, marker, PROMPT + b'copy ', SHOW)
    os.write(master, b'\033')
    output += expect(master, marker, b'selected', SHOW)
    assert b'\033]777;selection;clear' not in output and b'\033]52;' not in output

    check_resume(master, marker)
    copy = b'\033]52;c;' + base64.b64encode(selection) + b'\007'
    os.write(master, b'\033[99;6u')
    expect(master, copy, SHOW)
    copied = command(master, b'copy', copy)
    assert copied.count(b'\033]52;') == 1
    os.write(master, b'\033[200~a\rb\033[201~\x13')
    expect(master, b'Saved', SHOW)
    assert path.read_bytes() == b'a\nb line\n'
    os.write(master, b'\x1a\x13')
    expect(master, b'Saved', SHOW)
    assert path.read_bytes() == selection + b' line\n'
    os.write(master, b'\x03')
    expect(master, END, b'\033[?1049l')


def check_copy_menu(master, path, profile=b''):
    output = expect(master, profile, SHOW)
    assert b'\033[>3u' in output
    os.write(master, b'\033[<0;6;1M\033[<32;12;2M\033[<0;12;2m\033[<2;16;3M\033[<2;16;3m')
    output += expect(master, b'Screen Copy', RESET)
    assert b'\033]52;' not in output and b'\033]777;' not in output.replace(profile, b'')
    # Left click Copy; the selection contains the source tab, not the gutter.
    os.write(master, b'\033[<0;17;3M\033[<0;17;3m')
    copy = b'\033]52;c;' + base64.b64encode('中文\tcode\nsecond'.encode()) + b'\007'
    output += expect(master, copy, SHOW)
    output += command(master, b'copy', copy)
    os.write(master, b'\x0b')  # Ctrl+K also works on a legacy terminal
    output += expect(master, copy, SHOW)
    # CSI-u Ctrl+Shift+C and Super+C are copy, never interrupt.
    for key in (b'\033[99;6u', b'\033[99;9u'):
        os.write(master, key)
        output += expect(master, copy, SHOW)
    # Without a desktop clipboard the menu offers terminal paste instead.
    output += command(master, b'menu', b'Screen Copy', RESET)
    os.write(master, b'\033[B\r')
    output += expect(master, b'Paste with', SHOW)
    os.write(master, b'\033[200~one\rtwo\033[201~\x13')
    output += expect(master, b'Saved', SHOW)
    assert path.read_bytes() == b'one\ntwo line\n'
    os.write(master, b'\x03')
    output += expect(master, b'\033[?1049l')
    assert b'\033[<1u' in output and output.count(b'\033]52;') == 5
    check_profile(output, profile)


def check_paste(master, path):
    original = path.read_bytes()
    expect(master, SHOW)
    clip = path.parent / 'clipboard'
    marker = path.parent / 'read'
    text = 'if x {\n\t猫\n\t  dog\n\tfox\n}\n'.encode()
    clip.write_bytes(text.replace(b'\n', b'\r\n'))
    # Click the second row of the built-in menu with the whole file selected.
    os.write(master, b'\x01\033[<2;16;3M\033[<2;16;3m')
    expect(master, b'Screen Copy', RESET)
    assert not marker.exists()
    key(master, b'\033[<0;17;4M\033[<0;17;4m\x13', b'Saved')
    assert path.read_bytes() == text and marker.read_bytes() == b'x'
    key(master, b'\x1a\x13', b'Saved')
    assert path.read_bytes() == original
    # A forwarded Ctrl+Shift+V reads fresh text; terminal paste never does.
    clip.write_bytes(b'new')
    key(master, b'\033[118;6u\x13', b'Saved')
    assert path.read_bytes() == b'new' and marker.read_bytes() == b'xx'
    for data in (b'\033[200~' + text + b'\033[201~', text.replace(b'\n', b'\r'), text):
        key(master, b'\x01' + data + b'\x13', b'Saved')
        assert path.read_bytes() == text and marker.read_bytes() == b'xx'
        key(master, b'\x1a\x13', b'Saved')
        assert path.read_bytes() == b'new'
    key(master, b'\x01  x\ry\x13', b'Saved')
    assert path.read_bytes() == b'  x\ny'
    # A burst spanning multiple lines in a prompt must not execute the first.
    key(master, b'\x10quit\rmore', PROMPT + b'quit ')
    key(master, b'\033', b'Ln 2, Col 2')
    os.write(master, b'\x03')


def check_new(master, path):
    expect(master, SHOW)
    assert not path.exists()
    key(master, b'\x13', b'Saved')
    assert path.read_bytes() == b''
    key(master, b'hello\x13', b'Saved')
    assert path.read_bytes() == b'hello'
    # A normal Enter followed by a character is not a multiline paste.
    key(master, b'{\rx\x13', b'Saved')
    assert path.read_bytes() == b'hello{\n    x'
    key(master, b'\x01\r\t\x13', b'Saved')
    assert path.read_bytes() == b'\n    '
    os.write(master, b'\x03')


def check_profile(output, profile):
    if profile:
        assert profile in output and END in output
        output = output.replace(profile, b'', 1).replace(END, b'', 1)
    assert b'\033]777;' not in output


def check_host_menu(master, path, profile=b''):
    output = expect(master, profile, SHOW)
    # The host may both show its own menu and send SGR right down/up.
    # A subsequent Ctrl+A must not be preceded by the built-in menu.
    os.write(master, b'\033[<2;16;3M\033[<2;16;3m\x01')
    output += expect(master, b'selected', SHOW)
    assert b'Screen Copy' not in output
    output += command(master, b'menu', b'Screen Copy', RESET)
    os.write(master, b'\x03')
    output += expect(master, b'\033[?1049l')
    check_profile(output, profile)


def key(master, data, *markers):
    os.write(master, data)
    expect(master, *markers, SHOW)


def check_readonly(master, path):
    original = path.read_bytes()
    expect(master, b'READ ONLY', SHOW)
    key(master, b'i', b'Read only (-R)')
    key(master, b'x', b'Read only')
    key(master, b'\x13', b'Read only')
    command(master, b'config save', b'Read only')
    assert not (path.parent / '.ji.yaml').exists()
    os.write(master, b'q')
    expect(master, b'\033[?1049l')
    assert path.read_bytes() == original


def check_line(master, path):
    expect(master, b'Ln 2, Col 1', SHOW)
    os.write(master, b'\x03')


def check_location(master, path):
    expect(master, b'Ln 2, Col 4', SHOW)
    command(master, b'2:1', b'Ln 2, Col 1')
    key(master, b'!', b'Ln 2, Col 2')
    key(master, b'\x13', b'Saved')
    assert path.read_bytes() == '中文\tcode\n!second line\n'.encode()
    os.write(master, b'\x03')


def check_shortcuts(master, path):
    expect(master, SHOW)
    command(master, b'language python', b'language:')
    key(master, b'\033[47;5u', b'Ln 1, Col 3')  # Ctrl+/
    key(master, b'\x1f', b'Ln 1, Col 1')  # legacy Ctrl+/
    key(master, b'\033[1;5C', b'Ln 1, Col 4')  # Ctrl+Right
    key(master, b'\033[92;6u', b'Ln 1, Col 6')  # Ctrl+Shift+backslash
    key(master, b'\033[1;3D', b'Ln 1, Col 4')  # Alt+Left
    key(master, b'\033[1;3C', b'Ln 1, Col 6')  # Alt+Right
    key(master, b'\033[1;4B', b'Ln 2, Col 6')  # Alt+Shift+Down
    key(master, b'\033[107;6u', b'Ln 2, Col 1')  # Ctrl+Shift+K
    key(master, b'\033[3;5~', b'Ln 2, Col 1')  # Ctrl+Delete
    key(master, b'\033[1;3A', b'Ln 1, Col 1')  # Alt+Up
    key(master, b'\033[1;5C', b'Ln 1, Col 5')
    key(master, b'\x08', b'Ln 1, Col 4')  # ambiguous legacy Backspace: one character
    key(master, b'\033[127;5u', b'Ln 1, Col 2')  # Ctrl+Backspace leaves the leading space
    key(master, b'\x13', b'Saved')
    assert path.read_bytes() == b' \nfoo(x)\n'
    os.write(master, b'\x03')


def check_multicursor(master, path):
    expect(master, SHOW)
    key(master, b'\x04', b'3 selected')
    key(master, b'\033[100;5u', b'2 cursors')
    key(master, b'\x0b', b'\033]52;c;' + base64.b64encode(b'foo\nfoo') + b'\007')
    key(master, b'X', b'2 cursors', b'Ln 2, Col 2')
    key(master, b'\x1a', b'2 cursors', b'Ln 2, Col 4')
    key(master, b'\033[200~bar\033[201~', b'2 cursors')
    key(master, b'\033', b'Ln 2, Col 4')
    key(master, b'!', b'Ln 2, Col 5')
    key(master, b'\x13', b'Saved')
    assert path.read_bytes() == b'bar food\nbar!\n'
    os.write(master, b'\x03')


def check_completion(master, path):
    expect(master, SHOW)
    key(master, b'pri', b'Ln 1, Col 4')
    key(master, b'\t', b'Word 1/2')
    key(master, b'\t', b'Word 2/2')
    key(master, b'\x1a', b'Ln 1, Col 4')
    key(master, b'\x19', b'Ln 1, Col 8')
    key(master, b'\x13', b'Saved')
    assert path.read_bytes() == b'println()\nprint println\n'
    os.write(master, b'\x03')


def check_search(master, path):
    original = path.read_bytes()
    expect(master, SHOW)
    # Fence each keystroke: even a query prefix can already show 1/2.
    key(master, b'\x06', b'Find: ')
    key(master, b'c', b'Find: c', b'1/2')
    key(master, b'.', b'Find: c.')
    key(master, b't', b'Find: c.t', b'0/0')
    key(master, b'\x12', b'1/2')  # regex
    key(master, b'\r', b'2/2')
    key(master, b'\x17', b'1/1')  # whole word excludes catfish
    key(master, b'\x14', b'0/0')  # case-sensitive excludes Cat
    key(master, b'\x14', b'1/1')
    key(master, b'\033', b'3 selected')

    # The selected match seeds :replace, with fresh search options.
    command(master, b'replace', b'Find: Cat')
    key(master, b'\t', b'\033[KReplace: ', b'1/2')
    key(master, b'dog', b'Replace: dog')
    key(master, b'\x01', b'Replaced 2')
    key(master, b'\x13', b'Saved')
    assert path.read_bytes() == b'dog dogfish\n'
    key(master, b'\x1a', b'selected')
    key(master, b'\x13', b'Saved')
    assert path.read_bytes() == original
    os.write(master, b'\x03')


def check_config(master, path):
    expect(master, SHOW)
    command(master, b'numbers off', b'Line numbers: off')
    config = path.parent / '.ji.yaml'
    assert not config.exists()
    command(master, b'config save', b'Saved ~/.ji.yaml')
    assert b'numbers:' in config.read_bytes()
    os.write(master, b'\x03')


def check_restart(master, path):
    # Without the gutter the document caret starts in the first column.
    expect(master, b'Ln 1, Col 1', b'\033[1;1H' + SHOW)
    command(master, b'numbers', b'Line numbers: on')
    os.write(master, b'\x03')


def check_remember(master, path):
    expect(master, SHOW)
    command(master, b'remember on', b'remember: on')
    command(master, b'config save', b'Saved ~/.ji.yaml')
    command(master, b'2:3', b'Ln 2, Col 3')
    os.write(master, b'\x03')


def check_restore(master, path):
    expect(master, b'Ln 2, Col 3', SHOW)
    assert (path.parent / '.ji-positions.yaml').is_file()
    os.write(master, b'\x03')


def check_settings(master, path):
    expect(master, SHOW)
    command(master, b'config', b'Settings', RESET)
    os.write(master, b'\033[C')
    expect(master, b'light', b'Settings', RESET)
    key(master, b'\x13', b'Saved ~/.ji.yaml')
    assert 'theme: light' in (path.parent / '.ji.yaml').read_text()
    command(master, b'config reset', b'Defaults restored')
    assert 'theme: light' in (path.parent / '.ji.yaml').read_text()
    os.write(master, b'\x03')


def check_config_conflict(master, path):
    expect(master, SHOW)
    config = path.parent / '.ji.yaml'
    config.write_text('theme: nord\n')
    command(master, b'config save', b'config changed on disk')
    assert config.read_text() == 'theme: nord\n'
    os.write(master, b'\x03')


def check_hidden_menu(master, path):
    expect(master, SHOW)
    command(master, b'zen', b'\033[12;1H')
    os.write(master, b'\033[<2;58;12M')
    expect(master, b'Screen Copy', RESET)
    key(master, b'\033')
    os.write(master, b'\x03')


def check_files(master, path):
    expect(master, SHOW)
    key(master, b'x', b'Ln 1, Col 2')
    path.write_bytes(b'from disk\n')
    expect(master, b'File changed on disk', SHOW)
    key(master, b'\x13', b'Save failed:', b'changed on disk')
    assert path.read_bytes() == b'from disk\n'
    command(master, b'reload', b'Discard edits and reload?', RESET)
    key(master, b'\033', b'File changed on disk')
    command(master, b'reload', b'Discard edits and reload?', RESET)
    key(master, b'y', b'Reloaded')

    # Resolve a second conflict by keeping the local edits under a new name.
    key(master, b'\033[H', b'Ln 1, Col 1')
    key(master, b'+', b'Ln 1, Col 2')
    path.write_bytes(b'newer\n')
    expect(master, b'File changed on disk', SHOW)
    copy = path.parent / 'copy.txt'
    command(master, b'saveas ./copy.txt', b'Saved')
    assert copy.read_bytes() == b'+from disk\n' and path.read_bytes() == b'newer\n'
    key(master, b'\x01', b'selected')
    key(master, b'c', b'copy.txt')
    key(master, b'\x13', b'Saved')
    assert copy.read_bytes() == b'c'
    # Match the document status, not the path echoed in the command prompt.
    command(master, b'open ./file.txt', b'\033[K  file.txt')
    key(master, b'!', b'Ln 1, Col 2')
    key(master, b'\x13', b'Saved')
    assert path.read_bytes() == b'!newer\n' and copy.read_bytes() == b'c'
    os.write(master, b'\x03')


def controlling_tty():
    # Let TIOCSWINSZ deliver SIGWINCH to the editor's foreground process group.
    os.setsid()
    fcntl.ioctl(0, termios.TIOCSCTTY, 0)


def run(*checks, selection=None, right_click=None, args=(), suffix='', text='中文\tcode\nsecond line\n'):
    with tempfile.TemporaryDirectory() as root:
        path = Path(root).resolve() / 'file.txt'
        if text is not None:
            path.write_text(text, encoding='utf-8')
        name = path.name if text is None else str(path)
        argv = [Path('target/debug/ji').absolute(), *args, name + suffix]
        env = os.environ.copy()
        env['HOME'] = str(path.parent)
        # Never read the machine's clipboard in a test.
        env.pop('DISPLAY', None)
        env.pop('WAYLAND_DISPLAY', None)
        if check_paste in checks:
            env.pop('SSH_CONNECTION', None)
            env.pop('SSH_TTY', None)
            env.update(WAYLAND_DISPLAY='test', PATH=root)
            helper = path.parent / 'wl-paste'
            helper.write_text('#!/bin/sh\nprintf x >> read\n/bin/cat clipboard\n')
            helper.chmod(0o700)
        env.pop('JI_THEME', None)
        env.pop('TERM_SELECTION', None)
        env.pop('JI_RIGHT_CLICK_MENU', None)
        if right_click is not None:
            env['JI_RIGHT_CLICK_MENU'] = right_click
        if selection is not None:
            env['TERM_SELECTION'] = selection
        # Each restart gets a fresh terminal but keeps this test's private HOME.
        for check in checks:
            master, slave = os.openpty()
            try:
                fcntl.ioctl(slave, termios.TIOCSWINSZ, struct.pack('HHHH', 12, 60, 0, 0))
                before = termios.tcgetattr(slave)
                with subprocess.Popen(argv, cwd=root, stdin=slave, stdout=slave, env=env,
                                      preexec_fn=controlling_tty) as child:
                    try:
                        check(master, path)
                        assert child.wait(timeout=3) == 0
                        assert termios.tcgetattr(slave) == before
                    finally:
                        if child.poll() is None:
                            child.terminate()
            finally:
                os.close(master)
                os.close(slave)


run(check_new, text=None)
run(check_paste)
run(check_default, text='中文\tcode\n' * 24)
run(partial(check_copy_menu, profile=PROFILE))
run(partial(check_host_menu, profile=KEYS), right_click='0')
run(check_host_menu, selection='0')
run(check_host_menu, selection='invalid')
run(check_copy_menu, selection='0', right_click='1')
run(check_extension, selection='1')
run(check_commands)
run(check_readonly, args=('-R',))
run(check_line, args=('+2',))
run(check_location, suffix=':2:4')
run(check_completion, text='()\nprint println\n')
run(check_shortcuts, text='foo(x)\ntwo end\n')
run(check_multicursor, text='foo food\nfoo\n')
run(check_search, text='Cat catfish\n')
run(check_config, check_restart)
run(check_files)
run(check_remember, check_restore)
run(check_settings)
run(check_config_conflict)
run(check_hidden_menu, right_click='1')
