package io.paritytech.polkadotapp.tools_backup_impl.domain

import java.time.ZoneId
import java.time.format.DateTimeFormatter
import java.util.Locale
import kotlin.time.ExperimentalTime
import kotlin.time.Instant
import kotlin.time.toJavaInstant

// The rest of the passkey name is English, so the date stays English whatever the phone's language is.
private val passkeyDateFormatter = DateTimeFormatter.ofPattern("d MMM yyyy", Locale.ENGLISH)

@OptIn(ExperimentalTime::class)
internal fun formatPasskeyDate(createdAt: Instant): String {
    val javaInstant = createdAt.toJavaInstant()
    val date = javaInstant.atZone(ZoneId.systemDefault())
    return passkeyDateFormatter.format(date)
}
