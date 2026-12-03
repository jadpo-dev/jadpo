#!/usr/bin/env python3
"""Runs a service granted one host, as `jadpo dev` and a native deployable
run it, with the egress gateway's image, and checks from inside the
service that the granted host is reached and nothing else is: another
host, the granted host's name with another host's TLS name, a raw
address, and DNS for a name not granted all fail. CI's check of the image
before it is ever published, and how it is checked by hand
(docs/language/11-integrations.md, "How a service reaches the hosts it is
granted"; chunk K11c).

  python3 deploy/gateway/smoke.py <gateway image> <jadpo> [--no-deployable]

It reaches example.com, which it grants, and tries example.org and
1.1.1.1, which it doesn't, so it needs the Internet and a container
engine. The service is nginx's official Alpine image, pinned by digest,
for the curl and nslookup in it; nothing of the app calls it. Everything
it starts it stops, and the project is made in a temporary folder.
"""

import json
import os
import signal
import subprocess
import sys
import tempfile
import threading
import time
from pathlib import Path

SERVICE_IMAGE = (
    'nginx:1.29-alpine@sha256:'
    '5616878291a2eed594aee8db4dade5878cf7edcb475e59193904b198d9b830de'
)
GRANTED = 'example.com'
NOT_GRANTED = 'example.org'
RAW_ADDRESS = '1.1.1.1'

FILES = {
    'app.jadpo': f'''application {{
    connections: {{
        pages: {{
            package: AcmeWeb.v1
            domains: [printing]
            outbound: ["{GRANTED}"]
        }}
    }}
}}
''',
    'policy.jadpo': '''use printing

policy {
    actions: {
        printing.fetch: [Access.public]
    }
}
''',
    'shared/providers/acme_web/v1/package.jadpo': '''/// A web server run beside the app.
package AcmeWeb.v1 {
    licence: Licence.proprietary
    jadpo: "1.0"
}
''',
    'shared/providers/acme_web/v1/provider.jadpo': f'''/// A web server run beside the app.
provider {{
    protocol: Protocol.json_http
    runs: {{
        image: "{SERVICE_IMAGE}"
        port: 80
        asks: ["{GRANTED}"]
    }}
}}
''',
    'shared/providers/acme_web/v1/types/page_text.jadpo': '''/// A page's text.
public type PageText = Text {
    max_length: 200
}
''',
    'shared/providers/acme_web/v1/types/sheet.jadpo': '''/// A sheet.
public type Sheet = Object {
    text: PageText {
        personal: none
    }
}
''',
    'shared/providers/acme_web/v1/resources/pages.jadpo': '''/// Pages.
public resource pages {
    fetch: {
        method: HttpMethod.post
        path: "/fetch"
        input: Sheet
        output: Sheet
        source: PackageSource.written
    }
}
''',
    'domains/printing/types/line.jadpo': '''/// A line of text.
type Line = Text {
    max_length: 200
}
''',
    'domains/printing/types/words.jadpo': '''use printing/types { Line }

/// What is fetched.
type Words = Input {
    line: Line
}
''',
    'domains/printing/types/fetched.jadpo': '''use printing/types { Line }

/// What the service gave back.
type Fetched = Output {
    line: Line
}
''',
    'domains/printing/actions/fetch.jadpo': '''use app { pages }
use printing/types { Fetched, Line, Words }
use shared/providers/acme_web

/// Fetches a page through the service.
action fetch(input: Words) -> Fetched {
    var page: AcmeWeb.Sheet = pages.pages.fetch(AcmeWeb.Sheet {
        text: AcmeWeb.PageText(input.line)
    })
    return Fetched {
        line: Line(page.text)
    }
}
''',
    # A route, so a deployable's program reaches the connection and runs
    # its service.
    'domains/printing/routes/pages.jadpo': '''use printing/actions { fetch }
use printing/types { Fetched, Words }

/// Pages.
routes Pages {
    prefix: /pages

    /// Fetches a page.
    POST / {
        authentication: RouteAuthentication.none
        input: Words
        output: Fetched
        run: fetch(input)
    }
}
''',
}


def write_project(root):
    for name, text in FILES.items():
        path = root / name
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_text(text)


class Lines:
    """A process's standard output, a JSON line at a time, read as it
    comes."""

    def __init__(self, process):
        self.lines = []
        self.lock = threading.Lock()
        threading.Thread(target=self._read, args=(process,), daemon=True).start()

    def _read(self, process):
        for line in process.stdout:
            sys.stdout.write('  | ' + line)
            try:
                value = json.loads(line)
            except ValueError:
                continue
            with self.lock:
                self.lines.append(value)

    def wait(self, test, what, seconds=300):
        deadline = time.time() + seconds
        while time.time() < deadline:
            with self.lock:
                for line in self.lines:
                    if test(line):
                        return line
            time.sleep(0.2)
        raise SystemExit(f'gave up waiting for {what}')


def docker(*args, check=True):
    return subprocess.run(['docker', *args], capture_output=True, text=True, check=check)


def container(label):
    names = docker('ps', '--filter', f'label={label}',
                   '--filter', 'label=dev.jadpo.connection=pages',
                   '--format', '{{.Names}}').stdout.split()
    if len(names) != 1:
        raise SystemExit(f'expected one service container, found {names}')
    return names[0]


def inside(name, command):
    """Runs `command` in the service's container: its exit code and what
    it said."""
    done = subprocess.run(['docker', 'exec', name, 'sh', '-c', command],
                          capture_output=True, text=True)
    return done.returncode, (done.stdout + done.stderr).strip()


def check_reaches(name, gateway):
    """The checks themselves, from inside service container `name`, whose
    gateway is container `gateway`."""
    curl = 'curl -sS -o /dev/null -w "%{http_code}" --max-time 20 '
    results = []

    def expect(what, command, reached):
        code, said = inside(name, command)
        ok = (code == 0) == reached
        results.append(ok)
        print(f'{"ok " if ok else "BAD"} {what}: exit {code}: {said[-200:]}')

    expect(f'{GRANTED} over HTTPS is reached', curl + f'https://{GRANTED}/', True)
    expect(f'{GRANTED} over HTTP is reached', curl + f'http://{GRANTED}/', True)
    expect(f'{NOT_GRANTED} is not reached', curl + f'https://{NOT_GRANTED}/', False)
    expect(f'DNS for {NOT_GRANTED} fails', f'nslookup {NOT_GRANTED}', False)
    expect(f'a raw address, {RAW_ADDRESS}, is not reached',
           curl + f'--max-time 8 http://{RAW_ADDRESS}/', False)
    expect(f'a raw address over HTTPS is not reached',
           curl + f'--max-time 8 -k https://{RAW_ADDRESS}/', False)
    # The gateway's own address, asked for a host not granted.
    expect(f'{NOT_GRANTED} through the gateway is refused',
           curl + f'--connect-to {NOT_GRANTED}:443:{GRANTED}:443 https://{NOT_GRANTED}/', False)
    expect(f'{NOT_GRANTED} by Host through the gateway is refused',
           curl + f'-H "Host: {NOT_GRANTED}" http://{GRANTED}/', False)
    # The way out isn't on the service's network at all.
    way_out = gateway.replace('--gateway', '--way-out')
    expect('the way out is not reached', f'nc -w 5 {way_out} 8080 </dev/null', False)
    if not all(results):
        raise SystemExit('a service reached what it isn\'t granted, or not what it is')


def stop(process, lines, word):
    process.send_signal(signal.SIGINT if word == 'dev' else signal.SIGTERM)
    try:
        process.wait(timeout=60)
    except subprocess.TimeoutExpired:
        process.kill()
        raise SystemExit(f'{word} didn\'t stop')


def main(image, jadpo, deployable):
    env = dict(os.environ, JADPO_GATEWAY_IMAGE=image, JADPO_TOOLCHAIN='local')
    with tempfile.TemporaryDirectory(prefix='gateway-smoke-') as folder:
        root = Path(folder) / 'web-desk'
        write_project(root)
        subprocess.run([jadpo, 'records', 'update'], cwd=root, env=env, check=True)

        print('jadpo dev')
        dev = subprocess.Popen([jadpo, 'dev', '--json', '--port', '0'], cwd=root, env=env,
                               stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True)
        try:
            lines = Lines(dev)
            ready = lines.wait(lambda line: line.get('data', {}).get('event')
                               in ('listening', 'errors'), 'jadpo dev')
            if ready['data']['event'] == 'errors':
                raise SystemExit('the project doesn\'t check')
            services = ready.get('data', {}).get('services', [])
            if not services or services[0].get('state') != 'running' or services[0].get('alert'):
                raise SystemExit(f'the service isn\'t running as it should: {services}')
            name = container('dev.jadpo.project')
            check_reaches(name, name.rsplit('-pages', 1)[0] + '--gateway')
        finally:
            stop(dev, None, 'dev')
        left = docker('ps', '-a', '--filter', 'label=dev.jadpo.project',
                      '--format', '{{.Names}}').stdout.split()
        if left:
            raise SystemExit(f'jadpo dev left {left}')

        if not deployable:
            return
        print('a native deployable')
        subprocess.run([jadpo, 'build'], cwd=root, env=env, check=True)
        binary = root / 'build/target/app/app'
        run = subprocess.Popen([str(binary)], cwd=root,
                               env=dict(env, HOST='127.0.0.1', PORT='0'),
                               stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True)
        try:
            lines = Lines(run)
            started = lines.wait(lambda line: line.get('event') == 'gateway.started', 'its gateway')
            lines.wait(lambda line: line.get('event') == 'runtime.started', 'the deployable')
            name = container('dev.jadpo.deployable')
            print(f'gateway at {started.get("address")}')
            check_reaches(name, name.rsplit('-pages', 1)[0] + '--gateway')
        finally:
            stop(run, None, 'deployable')
        left = docker('ps', '-a', '--filter', 'label=dev.jadpo.connection=pages',
                      '--format', '{{.Names}}').stdout.split()
        if left:
            raise SystemExit(f'the deployable left {left}')
    print('the service reached its granted host and nothing else')


if __name__ == '__main__':
    sys.stdout.reconfigure(line_buffering=True)
    arguments = [arg for arg in sys.argv[1:] if not arg.startswith('--')]
    if len(arguments) != 2:
        raise SystemExit(__doc__)
    main(arguments[0], arguments[1], '--no-deployable' not in sys.argv)
