"""The golden todo's web client and the generated TypeScript clients' types.

Installs the web client's pinned dependencies without scripts, checks its
types (its `@ts-expect-error` lines included), builds it with Vite into a
temporary folder, and checks the market client's types and its own
`@ts-expect-error` lines (crates/jadpo-cli/tests/goldens/client-ts/) with
the same TypeScript. The clients' behaviour on Node and Bun is
`cargo test -p jadpo-cli --test integration client_ts::`.
"""
import subprocess
import tempfile
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
WEB = ROOT / 'benchmarks/golden-todo/web'
BIN = WEB / 'node_modules/.bin'

subprocess.run(['npm', 'ci', '--ignore-scripts', '--no-audit', '--no-fund'], cwd=WEB, check=True)
subprocess.run([BIN / 'tsc', '-p', WEB], check=True)
with tempfile.TemporaryDirectory() as out:
    subprocess.run([BIN / 'vite', 'build', '--outDir', out, '--emptyOutDir', '--logLevel', 'warn'], cwd=WEB, check=True)
subprocess.run([BIN / 'tsc', '-p', ROOT / 'crates/jadpo-cli/tests/goldens/client-ts'], check=True)
print('web client: types, build and the market client\'s types pass')
