---
"@parity/truapi-host": major
---

On iOS and Android the core keeps each stack's stored data apart. It puts an imported stack's name before every key it
gives the app's core, product and encrypted storage, so an app uses the same stores for every stack. A build's own stack
keeps the keys it has, and installed apps lose nothing. The debug menu's Remote Config overrides stay the same on every
stack. The app still gives each stack its own database directory, which `BundledStack.storageName()` names.

A browser host still separates its stacks itself.

Breaking: `HostBridge.clearProductStorage` takes a key prefix instead of a product id. The app removes every value in
product storage whose key starts with it, and `productStorageKeyOwner` gives the product it names. The core calls it
twice for each product it clears.
