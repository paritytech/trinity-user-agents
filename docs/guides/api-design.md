# TrUAPI API design guidelines

These guidelines apply to every new or changed TrUAPI endpoint.

## Trust and ownership

### Treat the product as untrusted

A product may be malicious. Every endpoint's specification has a permission
model section. That section defines the error types the endpoint returns when
the permission model rejects a call.

### Keep the host's part minimal

When deciding whether the host or the product owns a responsibility, give the
host as little as possible. The hosts share the core, but each host implements
some parts natively. A responsibility in those parts needs one implementation
per host.

Put a responsibility on the host only when one of these holds:

- The product cannot perform the action at all without a host endpoint.
- Leaving the endpoint out significantly degrades the developer or user
  experience.

Shape a host endpoint and assign its ownership so that a good developer and
user experience stays possible on top of it. Adapters and other developer
experience improvements belong in product-side SDKs, such as product-sdk, not
in the host.

## Failure and recovery

### Handle chain failures

A block that included a transaction can be retracted afterwards. A transaction
can stay in the pool without being included. The pool can also reject a
transaction when it is overloaded.

An endpoint that submits transactions or reads chain state defines its behaviour
in each of these cases. It does not treat inclusion as final.

### Expect a crash at any point

The host can crash between any two statements. Make every critical mutation
atomic. After a restart, a product can find out whether each call it made took
effect.

### Define what happens after account recovery

A user can recover their account on a new device that holds none of the old
device's local data. If an endpoint stores data locally, define how the host
restores that data. Use the first source that applies:

1. Read data that is reflected on chain back from the chain.
2. Transfer data that exists only locally from the old device.

The user can skip the transfer from the old device. Define what the endpoint
does when no recovery data is available.

## API shape

### Prefer subscriptions to polling

For data that a product would want to watch in real time, offer a subscription
endpoint. Do not make products poll.

### Bound collections and paginate them

When an endpoint lets a product manage a collection of items:

- Put an upper bound on the size of the collection.
- Return bulk results in pages.

### Make long operations asynchronous

If an operation can take longer than 500 ms, split it into two calls. One call
submits the operation, and the other observes its status.

The product must be able to find an operation again after a crash or an account
recovery. The operation id therefore comes from one of these sources:

- The product provides it.
- The endpoint derives it deterministically from the arguments the product
  passed.
- A separate endpoint lists the product's operations with their ids.

### Make errors exhaustive

The `Other` and `Unknown` error variants are only for unexpected host failures.
Every validation failure, rejection or other failure that the endpoint expects
has its own error variant, so a product can match on it.
