package io.paritytech.polkadotapp.feature_chats_impl.share

import android.content.ContentResolver
import android.content.Context
import android.content.pm.PackageManager
import android.net.Uri
import dagger.hilt.android.qualifiers.ApplicationContext
import javax.inject.Inject
import javax.inject.Singleton

private const val AUTHORITY_SEPARATOR = ";"

@Singleton
class OwnContentAuthorities @Inject constructor(
    @param:ApplicationContext private val context: Context,
) {
    private val authorities: Set<String> by lazy {
        context.packageManager.getPackageInfo(context.packageName, PackageManager.GET_PROVIDERS)
            .providers.orEmpty()
            .flatMap { it.authority.orEmpty().split(AUTHORITY_SEPARATOR) }
            .toSet()
    }

    fun isThirdPartyContent(uri: Uri): Boolean = uri.isThirdPartyContent(authorities)
}

internal fun Uri.isThirdPartyContent(ownAuthorities: Set<String>): Boolean {
    return isThirdPartyContent(scheme = scheme, authority = authority, ownAuthorities = ownAuthorities)
}

// A `0@` or `0%40` user prefix still resolves to our own provider, so it is dropped the way ContentResolver drops it.
internal fun isThirdPartyContent(scheme: String?, authority: String?, ownAuthorities: Set<String>): Boolean {
    val providerAuthority = authority?.substringAfterLast('@') ?: return false
    return scheme == ContentResolver.SCHEME_CONTENT && providerAuthority !in ownAuthorities
}
