---
"@parity/truapi-host": major
---

A funding provider the host lists is granted `ChainSubmit` and `Remote` access to exact hosts without a prompt, and nothing else. Wildcard domains, including `*`, and every other `RemotePermission` are prompted as for any product. A decision the user stored governs, so a stored refusal is not overridden. An outbound request is authorized by its one host, so a provider reaches any host the user has not refused, without a prompt. The grant holds only while dotNS publishes a Worker manifest serving Funding for the provider. Each permission request granted this way raises the local marker `truapi.permissions.granted_to_funding_provider`, with the provider, the permission and the number of hosts. A fetch or a submission that uses the grant does not raise it.

`hasTrustedRemotePermissions` answers `true` for a privileged product only.
