---
"@parity/truapi": patch
---

NFT cheque deposits and revokes reach the chain again on Asset Hub runtimes that store where each instance is held as a `Location`, which Paseo Asset Hub Next does from spec 3006000. The host read each `Scarcity::Instances` value as an account, failed to decode it, and so held back every waiting NFT transfer, including `transferItem`. The host now reads an instance from the purse key or the contract that holds it. A deposit or revoke whose NFT a contract took ends as `Incomplete`, like one whose NFT another key took.
