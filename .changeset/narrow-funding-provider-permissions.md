---
"@parity/truapi-host": major
---

A funding provider the host lists is granted `ChainSubmit` and `Remote` access to exact hosts without a prompt, and nothing else. Wildcard domains, including `*`, and every other `RemotePermission` are prompted as for any product. A decision the user stored governs, so a stored refusal is not overridden. The grant holds only while dotNS publishes a Worker manifest serving Funding for the provider. Each grant made this way raises the local marker `truapi.permissions.granted_to_funding_provider`, with the provider, the permission and the number of hosts.

`hasTrustedRemotePermissions` answers `true` for a privileged product only.
