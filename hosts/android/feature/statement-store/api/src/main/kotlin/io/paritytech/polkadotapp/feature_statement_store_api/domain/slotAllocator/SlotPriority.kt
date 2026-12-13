package io.paritytech.polkadotapp.feature_statement_store_api.domain.slotAllocator

/**
 * Priority of a slot allocation. It orders renewal when a new period has fewer free slots than
 * rows to renew: higher [level] first. A taken slot is never replaced, whatever the priority.
 * All comparisons go through [level]; never branch on enum identity or name.
 *
 * Call-site mapping:
 * - [Critical] — per-chat anonymous signers.
 * - [High] — SSO / auth flows.
 * - [Normal] — products and host-API allocations.
 */
enum class SlotPriority(val level: Int) {
    Normal(0),
    High(1),
    Critical(2),
}
