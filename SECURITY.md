# Security policy

## Supported versions

Spirolo is in its advisory alpha. Only the latest `0.1.0-alpha` release receives fixes; a fix
ships as the next alpha, not as a patch to an older one.

| Version | Supported |
| --- | --- |
| `0.1.0-alpha.*` (latest) | yes |
| `0.1.0-rc.1` and older | no (never published) |

This covers the `spirolo` binary, its npm launcher and platform packages, and the
VS Code extension built from this repository.

## Verifying a release

Every file attached to a GitHub release (the archives, binaries, npm tarballs,
`artifacts.json` and `SHA256SUMS`) carries a build provenance attestation signed by the
release workflow. To check that a file you downloaded was built by this repository's
workflow, run:

```sh
gh attestation verify spirolo-x86_64-unknown-linux-gnu.tar.xz --repo spirolo/spirolo
```

It exits with an error when the file has no attestation from this repository or was changed
after it was built. Releases published before attestation was added carry none, so the
command fails for their files.

## Reporting a vulnerability

Report it privately through GitHub: open the repository's **Security** tab and choose
**Report a vulnerability** (GitHub private vulnerability reporting). Please do not open a
public issue, pull request or discussion for it.

Include the version (`spirolo --version`), the platform, the command you ran, and a minimal
project or input that reproduces it. The discussion stays in the private advisory until a
fixed release is out.

A maintainer answers a report within 7 days. A fix has no fixed deadline; the advisory
says when a fixed release is expected once the cause is known.

Analysis reads the files of the project you point it at. It does not run tests, shell out or
access the network during analysis, so a project's files making `spirolo` do any of those is in
scope.
