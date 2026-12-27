#!/usr/bin/env python3
"""Makes the Matter trust store each release carries, and checks it is
fresh enough to release (area 11, "The trust store"; docs/documentation.md,
"Versions and releases").

The production half, crates/jadpo-matter/src/trust/production.json, comes
from the CSA's ledger, the Distributed Compliance Ledger: every approved
root of device attestation, the certification keys the CSA's
certification authority issued, and every revocation point with the
revocation list its address serves. This reads them over the network,
then `cargo run -p jadpo-matter --example trust_store` checks every
certificate, signature and list offline and writes what passed. The test
half, src/trust/test.json, comes the same way from the CSA's published test
credentials, at the connectedhomeip commit below.

  python3 tools/release/matter_trust_store.py           # read the ledger, write production.json
  python3 tools/release/matter_trust_store.py --test    # write test.json from the pinned commit
  python3 tools/release/matter_trust_store.py --check   # offline: how old production.json is

`--check` reads nothing from the network. It fails when the production
half is older than MAX_AGE_DAYS and this is a release: `--release`, or
JADPO_RELEASE_PULL_REQUEST=true, which validation.yml sets on
release-please's pull request and on its run in the merge queue. Otherwise it says how old the half is and
passes, so a pull request that isn't a release never waits on the ledger.
"""
from __future__ import annotations

import argparse
import base64
import concurrent.futures
import datetime
import json
import os
import subprocess
import sys
import tempfile
import urllib.parse
import urllib.request
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
STORE = ROOT / 'crates/jadpo-matter/src/trust'
PRODUCTION = STORE / 'production.json'
TEST = STORE / 'test.json'

# Kept in step with jadpo_matter::trust_store::MAX_AGE_DAYS.
MAX_AGE_DAYS = 30

# The CSA's ledger, MainNet, read through its REST interface.
LEDGER = 'https://on.dcl.csa-iot.org'
# The CSA's own vendor id, which its certification authority carries.
CSA_VENDOR_ID = 0xC5A0
# The name the ledger gives each certification declaration signing key.
CERTIFICATION_KEY_NAME = 'Certification Declaration Signing Key'
# The most a revocation list may be, and how long its address may take.
MOST_CRL_BYTES = 1 << 20
TIMEOUT = 30

# The CSA's published test credentials (Apache-2.0), at one commit.
CHIP_COMMIT = '992d3ed28760a9e245690f365bb923ed083cfeec'
CHIP = f'https://raw.githubusercontent.com/project-chip/connectedhomeip/{CHIP_COMMIT}/credentials/'
TEST_AUTHORITIES = (
    'development/paa-root-certs/Chip-Test-PAA-FFF1-Cert.der',
    'development/paa-root-certs/Chip-Test-PAA-NoVID-Cert.der',
    'development/attestation/Chip-Development-PAA-Cert.der',
)
TEST_CERTIFICATION_KEYS = ('development/cd-certs/Chip-Test-CD-Cert.der',)
REVOKED = 'test/revoked-attestation-certificates/'
# Each test revocation list: its file, its signer's certificate (the
# folder's own copies of the test authority are links, which the address
# serves as text, so its certificate is read from paa-root-certs), whether
# the signer is the authority, the product id it names, and the subject
# key id of the issuer whose certificates it revokes, which the offline
# check holds to the signer's chain.
TEST_POINTS = (
    (REVOKED + 'Chip-Test-PAA-FFF1-CRL.der', TEST_AUTHORITIES[0], True,
     '6AFD22771F511FECBF1641976710DCDC31A1717E'),
    (REVOKED + 'Matter-Development-PAI-FFF1-noPID-CRL.der',
     'development/attestation/Matter-Development-PAI-FFF1-noPID-Cert.der', False,
     '63540E47F64B1C38D13884A462D16C195D8FFB3C'),
    (REVOKED + 'Chip-Test-PAI-FFF1-noPID-Revoked-CRL.der',
     REVOKED + 'Chip-Test-PAI-FFF1-noPID-Revoked-Cert.der', False,
     '91337C5CFE7BB29376FE887D3C94E7F59DD83D2F'),
)
TEST_VENDOR_ID = 0xFFF1


def now_text(now: datetime.datetime) -> str:
    return now.astimezone(datetime.timezone.utc).strftime('%Y-%m-%dT%H:%M:%SZ')


def read_at(text: str) -> datetime.datetime:
    return datetime.datetime.strptime(text, '%Y-%m-%dT%H:%M:%SZ').replace(tzinfo=datetime.timezone.utc)


def age_problem(read: str, now: datetime.datetime) -> str | None:
    """Why a production half read at `read` can't be released at `now`:
    older than MAX_AGE_DAYS, or read after it. None when it can."""
    try:
        when = read_at(read)
    except ValueError:
        return f'its read_at, `{read}`, isn\'t a time'
    if when > now:
        return f'it was read at {read}, after now'
    age = now - when
    if age > datetime.timedelta(days=MAX_AGE_DAYS):
        return f'it was read at {read}, {age.days} days ago, and a release carries one at most {MAX_AGE_DAYS} days old'
    return None


def check(release: bool, now: datetime.datetime) -> int:
    store = json.loads(PRODUCTION.read_text())
    problem = age_problem(store.get('read_at', ''), now)
    if problem is None:
        days = (now - read_at(store['read_at'])).days
        print(f'the Matter trust store was read from the CSA\'s ledger {days} days ago')
        return 0
    if not release:
        print(f'note: the Matter trust store is stale, since {problem}; a release would fail until '
              '`python3 tools/release/matter_trust_store.py` reads it again')
        return 0
    print(f'the Matter trust store is stale: {problem}.\n'
          'Run `python3 tools/release/matter_trust_store.py`, which reads the CSA\'s ledger, '
          'and merge what it writes before releasing.', file=sys.stderr)
    return 1


def fetch(url: str, most: int = MOST_CRL_BYTES) -> bytes:
    if urllib.parse.urlparse(url).scheme not in ('http', 'https'):
        raise ValueError('not an http or https address')
    request = urllib.request.Request(url, headers={'User-Agent': 'jadpo-release'})
    with urllib.request.urlopen(request, timeout=TIMEOUT) as response:
        body = response.read(most + 1)
    if len(body) > most:
        raise ValueError(f'larger than {most} bytes')
    return body


def crl_der(body: bytes) -> bytes:
    """A revocation list as DER: some makers serve one PEM block, which is
    only DER in Base64, so its signature is checked the same."""
    text = body.strip()
    begin, end = b'-----BEGIN X509 CRL-----', b'-----END X509 CRL-----'
    if not text.startswith(begin):
        return body
    if not text.endswith(end) or text.count(begin) != 1:
        raise ValueError('a PEM list that is not one X509 CRL block')
    return base64.b64decode(b''.join(text[len(begin):-len(end)].split()), validate=True)


def ledger(path: str) -> dict:
    return json.loads(fetch(LEDGER + path, 16 << 20))


def paged(path: str, key: str) -> list:
    """Every entry of a paginated ledger list."""
    out, next_key = [], None
    while True:
        query = '?pagination.limit=500' + (f'&pagination.key={urllib.parse.quote(next_key)}' if next_key else '')
        page = ledger(path + query)
        out += page.get(key, [])
        next_key = (page.get('pagination') or {}).get('next_key')
        if not next_key:
            return out


def quoted(text: str) -> str:
    return urllib.parse.quote(text, safe='')


def pem_der(pem: str) -> str:
    """A PEM certificate's DER, in Base64 on one line."""
    body = ''.join(line for line in pem.strip().splitlines() if not line.startswith('-----'))
    return base64.b64encode(base64.b64decode(body)).decode()


def approved(subject: str, key_id: str) -> list[dict]:
    return ledger(f'/dcl/pki/certificates/{quoted(subject)}/{quoted(key_id)}')['approvedCertificates']['certs']


def read_ledger() -> dict:
    roots = ledger('/dcl/pki/root-certificates')['approvedRootCertificates']['certs']
    authorities, keys = [], []
    for root in roots:
        for cert in approved(root['subject'], root['subjectKeyId']):
            if not cert.get('isRoot') or cert.get('certificateType', 'DeviceAttestationPKI') != 'DeviceAttestationPKI':
                continue
            authorities.append(pem_der(cert['pemCert']))
            # The CSA's certification authority, its vendor id in its name
            # (the ledger's `vid` for it is 0); jadpo-matter checks the id
            # its certificate carries, and that it issued each key.
            if f'vid=0x{CSA_VENDOR_ID:04X}' in cert.get('subjectAsText', '').split(','):
                children = ledger(f'/dcl/pki/child-certificates/{quoted(root["subject"])}/'
                                  f'{quoted(root["subjectKeyId"])}')['childCertificates']['certIds']
                for child in children:
                    for found in approved(child['subject'], child['subjectKeyId']):
                        if CERTIFICATION_KEY_NAME in found.get('subjectAsText', ''):
                            keys.append(pem_der(found['pemCert']))
    points = paged('/dcl/pki/revocation-points', 'PkiRevocationDistributionPoint')

    def read_point(point: dict) -> dict:
        out = {
            'vendor_id': point['vid'], 'product_id': point.get('pid', 0), 'label': point['label'],
            'is_paa': point['isPAA'], 'issuer_key_id': point['issuerSubjectKeyID'],
            'signer': pem_der(point['crlSignerCertificate']),
            'delegator': pem_der(point['crlSignerDelegator']) if point.get('crlSignerDelegator') else None,
            'url': point['dataURL'], 'revocation_type': point['revocationType'],
        }
        try:
            out['crl'] = base64.b64encode(crl_der(fetch(point['dataURL']))).decode()
        except Exception as error:  # noqa: BLE001 - every failure is named in the store
            out['unread'] = f'{type(error).__name__}: {error}'[:200]
        return out

    with concurrent.futures.ThreadPoolExecutor(max_workers=16) as pool:
        read_points = list(pool.map(read_point, points))
    return {'source': LEDGER, 'authorities': authorities, 'certification_keys': keys,
            'revocation_points': read_points}


def read_test() -> dict:
    der = lambda path: base64.b64encode(fetch(CHIP + path)).decode()  # noqa: E731
    points = [{'vendor_id': TEST_VENDOR_ID, 'product_id': 0, 'label': Path(crl).stem, 'is_paa': is_paa,
               'issuer_key_id': key_id, 'signer': der(signer), 'url': CHIP + crl, 'revocation_type': 1,
               'crl': der(crl)} for crl, signer, is_paa, key_id in TEST_POINTS]
    return {'source': f'github.com/project-chip/connectedhomeip@{CHIP_COMMIT}',
            'authorities': [der(path) for path in TEST_AUTHORITIES],
            'certification_keys': [der(path) for path in TEST_CERTIFICATION_KEYS],
            'revocation_points': points}


def make(half: str, read: dict, out: Path, other: Path) -> int:
    read['read_at'] = now_text(datetime.datetime.now(datetime.timezone.utc))
    with tempfile.TemporaryDirectory() as folder:
        path = Path(folder) / 'read.json'
        path.write_text(json.dumps(read))
        command = ['cargo', 'run', '--quiet', '--locked', '-p', 'jadpo-matter', '--example', 'trust_store', '--',
                   half, str(path), str(out), '--other', str(other)]
        if out.exists():
            command += ['--previous', str(out)]
        return subprocess.run(command, cwd=ROOT).returncode


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument('--check', action='store_true', help='say how old production.json is, offline')
    parser.add_argument('--release', action='store_true', help='with --check: fail when it is stale')
    parser.add_argument('--test', action='store_true', help='write test.json from the pinned commit')
    args = parser.parse_args()
    if args.check:
        release = args.release or os.environ.get('JADPO_RELEASE_PULL_REQUEST') == 'true'
        return check(release, datetime.datetime.now(datetime.timezone.utc))
    if args.test:
        return make('test', read_test(), TEST, PRODUCTION)
    return make('production', read_ledger(), PRODUCTION, TEST)


if __name__ == '__main__':
    sys.exit(main())
