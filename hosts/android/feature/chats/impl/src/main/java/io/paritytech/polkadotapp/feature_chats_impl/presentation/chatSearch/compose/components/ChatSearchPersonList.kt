package io.paritytech.polkadotapp.feature_chats_impl.presentation.chatSearch.compose.components

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.asPaddingValues
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.material3.HorizontalDivider
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import io.paritytech.polkadotapp.design.components.navigationbar.LocalAppNavigationBarInsets
import io.paritytech.polkadotapp.design.components.text.NovaText
import io.paritytech.polkadotapp.design.theme.PolkadotTheme
import kotlinx.collections.immutable.ImmutableList

@Composable
internal fun <T> ChatSearchPersonList(
    title: String,
    items: ImmutableList<T>,
    key: (T) -> Any,
    headerAction: (@Composable () -> Unit)? = null,
    row: @Composable (T) -> Unit,
) {
    Column(modifier = Modifier.fillMaxSize()) {
        Row(
            modifier = Modifier
                .fillMaxWidth()
                .padding(
                    horizontal = PolkadotTheme.spacings.extraMedium,
                    vertical = PolkadotTheme.spacings.small
                ),
            horizontalArrangement = Arrangement.SpaceBetween,
            verticalAlignment = Alignment.CenterVertically,
        ) {
            NovaText(
                text = title,
                style = PolkadotTheme.typography.caption.medium,
                color = PolkadotTheme.colors.fg.secondary,
            )

            headerAction?.invoke()
        }

        LazyColumn(
            modifier = Modifier.fillMaxSize(),
            contentPadding = LocalAppNavigationBarInsets.current.asPaddingValues()
        ) {
            itemsIndexed(
                items = items,
                key = { _, item -> key(item) }
            ) { index, item ->
                Column {
                    row(item)

                    if (index < items.lastIndex) {
                        HorizontalDivider(
                            modifier = Modifier.padding(
                                start = ChatSearchPersonAvatarSize + PolkadotTheme.spacings.extraMedium * 2,
                                end = PolkadotTheme.spacings.extraMedium
                            )
                        )
                    }
                }
            }
        }
    }
}
