#!/usr/bin/env python3
"""A deployable holds no testing machinery (docs/compiler-runtime.md §2.6,
"The `testing` feature"; roadmap chunk 8.1e).

Builds jadpo-host-native's `deployable` example, a deployable's shape on the
native host, on its own, so nothing turns on the runtime's `testing` feature,
then reads the binary's symbols: none may name the fakes, the recordings,
the crash points, the outcome-and-effect record, the delivery between a
test's steps, the test authenticator, the local issuer, `jadpo dev`'s
account-chooser page, what `jadpo pages check` looks at pages with or the
Redis double, nor OpenSSL or `webauthn-rs` (area 8,
"Passkeys"), nor Matter's controller, which only a deployable reaching
Matter is built with (area 11, "Where it runs"), while the runtime's HTTP component, its passkey ceremonies and
the driver factory must be there, so the check reads a real deployable.

  python3 tools/checks/deployable.py
"""

import json
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]

# How a path in the crate shows in a symbol, legacy and v0 mangling alike:
# each name its length, then its text.
def path(*names: str) -> bytes:
    return ''.join(f'{len(name)}{name}' for name in names).encode()


ABSENT = {
    'the fakes': path('jadpo_runtime', 'testing', 'fakes'),
    'the `ai` fake': path('ai', 'fake'),
    'the host with fakes in front': path('capability', 'Faked'),
    'what signs someone in with no session for `jadpo pages check`': path('jadpo_runtime', 'testing', 'looking'),
    'the recordings': path('jadpo_runtime', 'testing', 'recorded'),
    'the prompt recordings': path('jadpo_runtime', 'testing', 'prompt_recordings'),
    'the crash points': path('jadpo_runtime', 'testing', 'crashes'),
    'the outcome-and-effect record': path('jadpo_runtime', 'testing', 'record'),
    'the delivery between a test\'s steps': path('jadpo_runtime', 'testing', 'test_steps'),
    'the test authenticator': path('jadpo_runtime', 'testing', 'test_authenticator'),
    # Tests' and `jadpo dev`'s issuer of external tokens (area 8): a
    # deployable never accepts its tokens.
    'the local issuer': path('http', 'local_issuer'),
    # `jadpo dev`'s account-chooser page, the local issuer's stand-in for
    # a sign-in provider (area 8, "Providers"): a deployable never serves
    # it.
    'the account-chooser page': path('http', 'account_chooser'),
    # No native deployable links OpenSSL (area 8, "Passkeys"): the passkey
    # ceremonies are the runtime's own, in pure Rust.
    'OpenSSL\'s bindings': path('openssl'),
    'the WebAuthn library the passkey tests are held to': path('webauthn_rs'),
    # The Redis double and the finder of a run's real server (chunk Q8),
    # which only tests turn on.
    'the Redis double': path('redis', 'testing'),
    # Matter's controller (area 11, "Where it runs"), built only into a
    # deployable whose plan keeps the Matter connection: the example keeps
    # none, so it is built without the host's `matter` feature.
    'Matter\'s controller': path('jadpo_matter'),
    'rs-matter': path('rs_matter'),
}

PRESENT = {
    'the HTTP component': path('jadpo_runtime', 'http'),
    'the driver factory': path('jadpo_drivers', 'factory'),
    'the passkey ceremonies': path('jadpo_runtime', 'access', 'webauthn'),
}


def main() -> int:
    build = subprocess.run(
        ['cargo', 'build', '--locked', '-p', 'jadpo-host-native', '--example', 'deployable',
         '--message-format', 'json-render-diagnostics'],
        cwd=ROOT, stdout=subprocess.PIPE, text=True)
    if build.returncode != 0:
        print('the deployable example doesn\'t build without the `testing` feature')
        return 1
    binary = None
    for line in build.stdout.splitlines():
        message = json.loads(line)
        if message.get('reason') == 'compiler-artifact' and message['target']['name'] == 'deployable':
            binary = message.get('executable')
    if not binary:
        print('the build named no deployable binary')
        return 1
    held = Path(binary).read_bytes()
    problems = [f'it holds {what} ({name.decode()})' for what, name in ABSENT.items() if name in held]
    problems += [f'it lacks {what} ({name.decode()}), so it isn\'t a deployable'
                 for what, name in PRESENT.items() if name not in held]
    for problem in problems:
        print(problem)
    if not problems:
        print(f'a deployable built without `testing` holds none of it: {len(held):,} bytes')
    return 1 if problems else 0


if __name__ == '__main__':
    sys.exit(main())
