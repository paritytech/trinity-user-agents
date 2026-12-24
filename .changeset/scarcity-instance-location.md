---
"@parity/truapi": patch
---

NFT cheque deposits and revokes reach the chain again on Paseo Asset Hub Next. From spec 3006000, that runtime stores where each instance is held as a `Location`. The host read each `Scarcity::Instances` value as an account and failed to decode it, so it held back every waiting NFT transfer, including `transferItem`. The host now reads an instance from the purse key or the contract that holds it. A deposit or revoke whose NFT a contract took ends as `Incomplete`, like one whose NFT another key took.
