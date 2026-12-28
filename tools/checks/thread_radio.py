#!/usr/bin/env python3
"""A Thread radio of Jadpo's own, with OpenThread built in (area 11,
"Through a radio of Jadpo's own").

The workspace's lint and tests leave OpenThread out, since it is C++ that
takes CMake, a C++ compiler and libclang to build. This lints the crates
that have it, then runs their tests with it, over OpenThread's simulated
radio, `ot-rcp`, which the tests build from the sources the `openthread-sys`
crate carries: processes that form and join a network, and a Matter device
paired onto Jadpo's, which registers there and is reached through the radio;
and `jadpo thread` asked of a running `jadpo dev` whose radio comes and goes,
which uses PostgreSQL as every live test does.

A machine without CMake or libclang says it was skipped.

  python3 tools/checks/thread_radio.py
"""

import json
import os
import re
import shutil
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]


def libclang() -> bool:
    """Whether bindgen will find libclang, where clang-sys looks for it."""
    if os.environ.get('LIBCLANG_PATH'):
        return True
    if sys.platform == 'darwin':
        found = subprocess.run(['xcode-select', '--print-path'], capture_output=True, text=True)
        tools = Path(found.stdout.strip() or '/nowhere')
        return any((tools / place / 'libclang.dylib').exists()
                   for place in ('usr/lib', 'Toolchains/XcodeDefault.xctoolchain/usr/lib'))
    return any(any(folder.glob('libclang*.so*')) for pattern in (
        'lib/llvm-*/lib', 'lib/*-linux-gnu', 'lib64', 'lib') for folder in Path('/usr').glob(pattern))


def run(*command: str) -> str:
    done = subprocess.run(command, cwd=ROOT, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True)
    if done.returncode:
        print(done.stdout)
        sys.exit(f'`{" ".join(command)}` failed')
    return done.stdout


def apart() -> list[str]:
    """What has cargo put the `jadpo` it builds in a folder of its own, not in
    place of the one without a radio that other steps run meanwhile, and
    still share what the two are built from."""
    found = subprocess.run(['cargo', 'metadata', '--format-version', '1', '--no-deps', '--locked'],
                           cwd=ROOT, stdout=subprocess.PIPE, text=True, check=True)
    folders = json.loads(found.stdout)
    return ['--config', f'build.build-dir={json.dumps(folders["build_directory"])}',
            '--target-dir', str(Path(folders['target_directory']) / 'thread-radio')]


def main() -> None:
    lacking = [name for name, there in (
        ('CMake', shutil.which('cmake')), ('libclang', libclang())) if not there]
    if sys.platform not in ('linux', 'darwin'):
        lacking = ['Linux or macOS']
    if lacking:
        print(f'skipped: a Thread radio of Jadpo\'s own needs {" and ".join(lacking)}')
        return
    run('cargo', 'clippy', '--locked', '-p', 'jadpo-thread', '-p', 'jadpo-host-native', '--all-targets',
        '--features', 'jadpo-host-native/radio-testing,jadpo-host-native/testing',
        '--', '-D', 'warnings')
    said = run('cargo', 'test', '--locked', '-p', 'jadpo-thread', '--features', 'testing')
    said += run('cargo', 'test', '--locked', '-p', 'jadpo-host-native', '--features', 'radio-testing',
                '--lib', '--test', 'integration', 'radio::')
    said += run('cargo', 'test', '--locked', *apart(), '-p', 'jadpo-cli', '--features', 'radio',
                '--test', 'integration', 'thread_radio::')
    passed = sum(int(count) for count in re.findall(r'(\d+) passed', said))
    print(f'passed: {passed} tests of a Thread radio of Jadpo\'s own, over OpenThread\'s simulated one')


if __name__ == '__main__':
    main()
