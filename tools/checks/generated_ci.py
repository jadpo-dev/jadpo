#!/usr/bin/env python3
"""The GitHub workflows `jadpo ci init github` and `jadpo new` write pass
actionlint (area 14, "Generated CI").

The workflow is crates/jadpo-cli/ci/github.yml with `{release}` filled in
with the workspace's version, as `jadpo` writes it; the CLI's own tests
check it is what the command writes, and that it is pinned and holds no
secret. The scheduled contract run's, crates/jadpo-cli/ci/github-contract.yml,
is linted as written for a contract run reading two settings, each from
the repository secret of its name (chunk T8). actionlint is the one on PATH, else ACTIONLINT's release below,
fetched from its GitHub release into target/tools/ once and run only when
its SHA-256 is the one written here.

  python3 tools/checks/generated_ci.py
"""
from __future__ import annotations

import hashlib
import io
import platform
import re
import shutil
import subprocess
import sys
import tarfile
import tempfile
import urllib.request
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
TEMPLATE = ROOT / 'crates/jadpo-cli/ci/github.yml'
CONTRACT = ROOT / 'crates/jadpo-cli/ci/github-contract.yml'
# As `jadpo ci init github` fills `{env}` for two settings.
CONTRACT_ENV = ('        env:\n'
                '          COURIERS_API_KEY: ${{ secrets.COURIERS_API_KEY }}\n'
                '          COURIERS_ENVIRONMENT: ${{ secrets.COURIERS_ENVIRONMENT }}\n')
ACTIONLINT = '1.7.12'
# From the release's actionlint_<version>_checksums.txt.
SHA256 = {
    ('Darwin', 'arm64'): ('darwin_arm64', 'aba9ced2dee8d27fecca3dc7feb1a7f9a52caefa1eb46f3271ea66b6e0e6953f'),
    ('Darwin', 'x86_64'): ('darwin_amd64', '5b44c3bc2255115c9b69e30efc0fecdf498fdb63c5d58e17084fd5f16324c644'),
    ('Linux', 'x86_64'): ('linux_amd64', '8aca8db96f1b94770f1b0d72b6dddcb1ebb8123cb3712530b08cc387b349a3d8'),
    ('Linux', 'aarch64'): ('linux_arm64', '325e971b6ba9bfa504672e29be93c24981eeb1c07576d730e9f7c8805afff0c6'),
}


def version() -> str:
    text = (ROOT / 'Cargo.toml').read_text()
    found = re.search(r'^\[workspace\.package\][^\[]*?^version = "([^"]+)"', text, re.MULTILINE | re.DOTALL)
    if not found:
        sys.exit('generated_ci: no [workspace.package] version in Cargo.toml')
    return found.group(1)


def actionlint() -> str:
    on_path = shutil.which('actionlint')
    if on_path:
        return on_path
    key = (platform.system(), platform.machine())
    if key not in SHA256:
        sys.exit(f'generated_ci: no actionlint {ACTIONLINT} for {key[0]} {key[1]}; install it')
    target, digest = SHA256[key]
    kept = ROOT / 'target/tools' / f'actionlint-{ACTIONLINT}' / 'actionlint'
    if kept.is_file():
        return str(kept)
    url = (f'https://github.com/rhysd/actionlint/releases/download/v{ACTIONLINT}/'
           f'actionlint_{ACTIONLINT}_{target}.tar.gz')
    with urllib.request.urlopen(url, timeout=60) as response:
        archive = response.read()
    got = hashlib.sha256(archive).hexdigest()
    if got != digest:
        sys.exit(f'generated_ci: {url} has SHA-256 {got}, not {digest}; nothing was kept')
    with tarfile.open(fileobj=io.BytesIO(archive), mode='r:gz') as tar:
        member = tar.getmember('actionlint')
        binary = tar.extractfile(member)
        if binary is None:
            sys.exit('generated_ci: the archive holds no actionlint binary')
        kept.parent.mkdir(parents=True, exist_ok=True)
        kept.write_bytes(binary.read())
    kept.chmod(0o755)
    return str(kept)


def main() -> int:
    release = version()
    written = {
        'jadpo.yml': TEMPLATE.read_text().replace('{release}', release),
        'jadpo-contract.yml': CONTRACT.read_text().replace('{release}', release)
                                                  .replace('{env}', CONTRACT_ENV),
    }
    with tempfile.TemporaryDirectory() as folder:
        paths = []
        for name, text in written.items():
            workflow = Path(folder) / '.github/workflows' / name
            workflow.parent.mkdir(parents=True, exist_ok=True)
            workflow.write_text(text)
            paths.append(str(workflow))
        result = subprocess.run([actionlint(), '-no-color', *paths], cwd=folder,
                                capture_output=True, text=True)
    if result.returncode != 0:
        print(result.stdout + result.stderr, end='')
        print('generated_ci: a workflow `jadpo ci init github` writes fails actionlint')
        return 1
    print('generated_ci: the written workflows pass actionlint')
    return 0


if __name__ == '__main__':
    sys.exit(main())
