#!/usr/bin/env python3
"""`jadpo thread dataset fetch` reads the dataset of a real border agent
(area 11, "Through a border router on your network").

Starts OpenThread's border router (tools/fixtures/openthread/Dockerfile),
its radio simulated, in a container, forms a Thread network on it and has
it show one-time codes. `jadpo` then runs in the container's network, at a
terminal as a person would run it: it finds the border router over mDNS,
is typed a wrong code, which must be refused with nothing written, and
then the right one, whose dataset must be the border router's own, byte
for byte. The container's network has IPv4 and IPv6's link-local
addresses, whatever the machine's own has: OpenThread uses no interface
without one.

Entering the container's network takes Linux and `sudo` without a
password, so anywhere else it says it was skipped.

  JADPO_BIN=target/debug/jadpo python3 tools/checks/border_router.py
"""

import os
import pty
import re
import select
import subprocess
import sys
import tempfile
import time
from contextlib import contextmanager
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
IMAGE = 'jadpo-openthread'
SETTING = 'home_thread_dataset'
VARIABLE = 'HOME_THREAD_DATASET'

PROJECT = {
    'app.jadpo': '''application {
    connections: {
        main: {
            driver: Driver.postgres
        }
        home: {
            driver: Driver.matter
            fabric: config.home_fabric
            domains: [lighting]
            thread: {
                dataset: config.home_thread_dataset
            }
        }
    }
    events: {
        store: main
    }
}
''',
    'config.jadpo': '''config {
    /// The keys of the devices Jadpo controls.
    home_fabric: Matter.Fabric
    /// The Thread network new devices join.
    home_thread_dataset: Matter.ThreadDataset
}
''',
    'domains/lighting/entities/lamp.jadpo': '''/// A lamp.
entity Lamp {
    id: Uuid
    on: Bool

    policy: {
        read: [Access.authenticated]
    }
}
''',
}


def docker(*args: str) -> str:
    done = subprocess.run(['docker', *args], capture_output=True, text=True)
    if done.returncode:
        sys.exit(f'`docker {args[0]}` failed:\n{done.stdout}{done.stderr}')
    return done.stdout.strip()


class Router:
    """The border router, asked through its own command line."""

    def __init__(self, name: str):
        self.name = name

    def network(self) -> list[str]:
        """What runs a command in its network."""
        pid = docker('inspect', '--format', '{{.State.Pid}}', self.name)
        return ['sudo', '--non-interactive', 'nsenter', '--target', pid, '--net']

    def ask(self, command: str) -> list[str] | None:
        """What it answers `command` with, or `None` when it can't."""
        done = subprocess.run(['docker', 'exec', self.name, 'ot-ctl', *command.split()],
                              capture_output=True, text=True, timeout=30)
        lines = [line.strip() for line in done.stdout.splitlines() if line.strip()]
        return lines[:-1] if done.returncode == 0 and lines and lines[-1] == 'Done' else None

    def told(self, command: str) -> list[str]:
        answer = self.ask(command)
        if answer is None:
            sys.exit(f'OpenThread refused `{command}`:\n{docker("logs", "--tail", "40", self.name)}')
        return answer

    def comes_to(self, command: str, wanted: str, seconds: float) -> bool:
        """Whether it answers `command` with `wanted` within `seconds`."""
        end = time.monotonic() + seconds
        while self.ask(command) != [wanted]:
            if time.monotonic() > end:
                return False
            time.sleep(0.2)
        return True

    def until(self, command: str, wanted: str, seconds: float) -> None:
        if not self.comes_to(command, wanted, seconds):
            sys.exit(f'OpenThread answers `{command}` with {self.ask(command)}, not {wanted}, after {seconds:.0f} s:\n'
                     f'{docker("logs", "--tail", "40", self.name)}')

    def show_code(self) -> str:
        """Has it show a new one-time code, for two minutes."""
        [code] = self.told('ba ephemeralkey generate-tap')
        self.told(f'ba ephemeralkey start {code} 120000')
        self.until('ba ephemeralkey', 'Started', 5)
        return code


@contextmanager
def border_router():
    name = f'jadpo-border-router-{os.getpid()}'
    docker('run', '--detach', '--rm', '--name', name, '--cap-add', 'NET_ADMIN', '--device', '/dev/net/tun', IMAGE)
    try:
        router = Router(name)
        # Docker turns IPv6 off in a network it gives none.
        for interface in ['all', 'default', 'eth0']:
            subprocess.run([*router.network(), 'sysctl', '--quiet', '--write',
                            f'net.ipv6.conf.{interface}.disable_ipv6=0'], check=True)
        yield router
    finally:
        subprocess.run(['docker', 'rm', '--force', name], capture_output=True)


def fetch(jadpo: str, project: Path, router: Router, code: str, *flags: str) -> tuple[int, str]:
    """Runs the fetch in the border router's network at a terminal of its
    own, typing `code` at the prompt: its exit code and what it showed."""
    ours, its = pty.openpty()
    process = subprocess.Popen(
        [*router.network(), 'setpriv', f'--reuid={os.getuid()}', f'--regid={os.getgid()}', '--clear-groups',
         'env', 'NO_COLOR=1', 'TERM=xterm', jadpo, 'thread', 'dataset', 'fetch', SETTING, *flags],
        cwd=project, stdin=its, stdout=its, stderr=its, start_new_session=True)
    os.close(its)
    shown, typed, end = '', False, time.monotonic() + 90
    while time.monotonic() < end:
        if select.select([ours], [], [], 0.2)[0]:
            try:
                more = os.read(ours, 4096)
            except OSError:  # Its side is closed.
                break
            if not more:
                break
            shown += re.sub(r'\x1b\[[0-9;?]*[A-Za-z]', '', more.decode(errors='replace'))
        elif process.poll() is not None:
            break
        if not typed and re.search(r'\? One-time code hidden\s*$', shown):
            # At once, as a paste would be: by the time it is asked for,
            # what is typed must not show.
            typed = True
            os.write(ours, f'{code}\n'.encode())
    else:
        process.kill()
        sys.exit(f'`jadpo thread dataset fetch` never ended:\n{screen(shown)}')
    os.close(ours)
    return process.wait(timeout=10), shown.replace('\r\n', '\n')


def screen(shown: str) -> str:
    """`shown` as it was left on screen: a spinner writes over its line."""
    return '\n'.join(line.rsplit('\r', 1)[-1] for line in shown.split('\n'))


def written(project: Path) -> str | None:
    """The setting's value in `.env.local`."""
    file = project / '.env.local'
    if not file.exists():
        return None
    found = re.search(rf'^{VARIABLE}="?([^"\n]*)"?$', file.read_text(), re.MULTILINE)
    return found[1] if found else None


def main() -> int:
    if not sys.platform.startswith('linux'):
        print('skipped: a border agent\'s dataset, since entering its network takes Linux')
        return 0
    if subprocess.run(['sudo', '--non-interactive', 'true'], capture_output=True).returncode:
        print('skipped: a border agent\'s dataset, since entering its network takes sudo without a password')
        return 0
    jadpo = str(Path(os.environ.get('JADPO_BIN', ROOT / 'target/debug/jadpo')).resolve())
    started = time.monotonic()
    docker('build', '--quiet', '--tag', IMAGE, str(ROOT / 'tools/fixtures/openthread'))
    built = time.monotonic() - started

    problems = []

    def expect(held: bool, what: str, shown: str = '') -> None:
        if not held:
            problems.append(f'{what}\n{screen(shown)}'.rstrip())

    with tempfile.TemporaryDirectory(prefix='border-router-') as temporary, border_router() as router:
        project = Path(temporary)
        for name, text in PROJECT.items():
            (project / name).parent.mkdir(parents=True, exist_ok=True)
            (project / name).write_text(text)
        made = subprocess.run([jadpo, 'migrate', 'new', 'initial'], cwd=project, capture_output=True, text=True)
        if made.returncode:
            sys.exit(f'the project doesn\'t migrate:\n{made.stdout}{made.stderr}')

        router.until('state', 'disabled', 20)
        for command in ['dataset init new', 'dataset commit active', 'ifconfig up', 'thread start']:
            router.told(command)
        router.until('state', 'leader', 60)
        router.told('ba ephemeralkey enable')
        [dataset] = router.told('dataset active -x')
        formed = time.monotonic() - started - built

        code = router.show_code()
        [other] = router.told('ba ephemeralkey generate-tap')
        status, shown = fetch(jadpo, project, router, other)
        expect(status == 1 and 'thread.code_refused' in shown and 'refused the one-time code' in shown,
               f'a wrong code ended {status}, not refused by name:', shown)
        expect(other not in shown and code not in shown, 'a code was shown:', shown)
        expect(not (project / '.env.local').exists(), 'a wrong code wrote `.env.local`')
        expect(router.ask('ba ephemeralkey') == ['Started'], 'the code can\'t be tried again after one wrong try')

        began = time.monotonic()
        status, shown = fetch(jadpo, project, router, code)
        took = time.monotonic() - began
        expect(status == 0 and 'fetched' in shown, f'the right code ended {status}:', shown)
        expect(written(project) == dataset, 'the setting isn\'t the border router\'s dataset', shown)
        expect(code not in shown and dataset not in shown, 'the code or the dataset was shown:', shown)
        # The code is used up, so it isn't there to be found any more.
        expect(router.comes_to('ba ephemeralkey', 'Stopped', 10), 'the code can still be used once it was')
        # And a setting with a value is left alone before anything is asked.
        status, shown = fetch(jadpo, project, router, code)
        expect(status == 2 and 'cli.config_generate_refused' in shown, f'a second fetch ended {status}:', shown)
        if problems:
            print('\n\n'.join(problems))
            print(docker('logs', '--tail', '80', router.name))
            return 1
    print(f'passed: OpenThread\'s border agent gave its dataset in {took:.1f} s and refused a wrong code '
          f'(image {built:.0f} s, network {formed:.0f} s)')
    return 0


if __name__ == '__main__':
    sys.exit(main())
