# A root the CSA's ledger approves

`NXP-Matter-PAA-Cert.der` is NXP Semiconductors' product attestation
authority, `CN=NXP Matter PAA`, key id
`97:97:A4:2F:8D:07:6F:23:C3:88:80:4D:4D:82:42:D9:3D:D7:71:FD`, as the
CSA's Distributed Compliance Ledger publishes it among its approved roots
(`https://on.dcl.csa-iot.org/dcl/pki/certificates/...`, read
2026-12-25). It is a public certificate. Its signature algorithm writes
an explicit NULL for its parameters, which RFC 5758 leaves out, and the
attestation tests check that such a root still reads, and that other
parameters don't.
