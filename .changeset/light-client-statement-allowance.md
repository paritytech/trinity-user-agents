---
"@parity/truapi-provider": minor
"@parity/truapi-host": patch
---

On the light client, `statement_submit` reads the signer's Statement Store allowance at the verified best People-chain block before it broadcasts. A missing or depleted allowance answers `rejected` / `noAllowance` and data larger than the allowance answers `rejected` / `dataTooLarge`, as a node does. An allowance that cannot be read within 15 seconds answers `unknown` / `allowanceUnavailable`, which the core treats as unsent and the SSO paths send again. Nothing is broadcast in those cases. A statement that is broadcast answers `new` with `"retention":"unverified"`, since no store confirmed holding it.
