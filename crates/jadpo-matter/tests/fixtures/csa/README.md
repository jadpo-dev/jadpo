# The CSA's published development and test credentials

These files are copied byte for byte from the Connectivity Standards
Alliance's own Matter repository, `project-chip/connectedhomeip`, at
commit `992d3ed28760a9e245690f365bb923ed083cfeec` (2026-12-25), under its
licence, the Apache License 2.0. They are the certificates, keys and
lists the CSA publishes for developing and testing Matter devices:
anyone may sign with them, which is why Jadpo trusts them only with
`test_devices: true`. The keys are the published test devices' own, used
here to sign the attestation challenge as the device would. The chains
with a bad signature, an expired intermediate or a challenge signed by
another key are made by the tests themselves, from these or from
authorities of their own.

| File | From |
|---|---|
| `Matter-Development-DAC-FFF2-8001-Cert.der`, `-Key.der` | `credentials/development/attestation/` |
| `Matter-Development-PAI-FFF2-noPID-Cert.der` | `credentials/development/attestation/` |
| `Matter-Development-DAC-FFF1-8001-Cert.der`, `-Key.der` | `credentials/development/attestation/` |
| `Matter-Development-PAI-FFF1-noPID-Cert.der` | `credentials/development/attestation/` |
| `Chip-Test-CD-FFF2-8001.der`, `Chip-Test-CD-FFF3-8001.der` | `credentials/test/certification-declaration/` |
| `Matter-Development-DAC-FFF1-8001-Revoked-01-Cert.der`, `-Key.der` | `credentials/test/revoked-attestation-certificates/` |
| `Matter-Development-PAI-FFF1-noPID-CRL.der` | `credentials/test/revoked-attestation-certificates/` |
| `Chip-Test-PAI-FFF1-noPID-Revoked-Cert.der` | `credentials/test/revoked-attestation-certificates/` |
| `Chip-Test-DAC-FFF1-8001-Signed-By-Revoked-PAI-Cert.der`, `-Key.der` | `credentials/test/revoked-attestation-certificates/` |

The FFF2 device chains to `Chip-Test-PAA-NoVID-Cert.der` and the FFF1
devices to `Chip-Test-PAA-FFF1-Cert.der`, both under
`credentials/development/paa-root-certs/`, and the certification
declarations are signed by the key of `Chip-Test-CD-Cert.der`, under
`credentials/development/cd-certs/`. Those, with
`credentials/development/attestation/Chip-Development-PAA-Cert.der`, are
Jadpo's test authorities, in `crates/jadpo-matter/src/trust/test.json`, which
`tools/release/matter_trust_store.py --test` writes from the same commit,
with the serial numbers its three test revocation lists revoke.
