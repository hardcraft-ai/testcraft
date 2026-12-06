# Security and regulatory compliance

For anyone evaluating TestCraft for a production test system or a CI pipeline: what the project has done, what it is
still working on, and where the limits are. This is an engineering status page, not legal advice and not a
declaration of conformity. Last reviewed: 2026-12-06.

**Status words:** **Done** = in the repository now. **Planned** = committed work. **Product** = the responsibility
of whoever ships a finished system. **N/A** = does not apply.

| Area | Status |
|---|---|
| No network service, no telemetry, no accounts | Done |
| Coordinated vulnerability disclosure policy ([SECURITY.md](../SECURITY.md)) | Done |
| No third-party code in the engine (Rust standard library only) | Done |
| Original work only; tools used on the user's machine listed ([NOTICE](../NOTICE)) | Done |
| SBOM (CycloneDX) attached to every release | Planned |
| Signed release binaries | Planned |
| Stated security support period per release | Planned (first release) |

## Known limitations

- **A suite runs programs.** Its libraries and `run` steps start with the user's rights. A suite is code and is
  trusted like code.
- **The history is plain files** with the rights of the user's account. Integrity (signing, append-only storage)
  is the deployment's choice.

## European Union: Cyber Resilience Act

TestCraft is a command line tool without network functions. The Annex I properties that apply: no known exploitable
vulnerabilities at release (no dependencies to carry them; Done), secure by default (nothing listens; Done),
vulnerability handling and disclosure ([SECURITY.md](../SECURITY.md); Done), SBOM (Planned).

## United States

NIST SSDF practices: version control and review on GitHub, CI on pull requests and tags, no dependencies (Done);
signed releases and SBOM (Planned). Export controls: no cryptography (N/A).
