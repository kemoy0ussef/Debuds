package com.ky598.debuds.ui.components

import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.expandVertically
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.shrinkVertically
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.navigationBars
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.layout.windowInsetsPadding
import androidx.compose.material3.FilledTonalButton
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.unit.dp
import com.ky598.debuds.R
import com.ky598.debuds.protocol.ConnectionStatus
import com.ky598.debuds.protocol.DisconnectedReason

@Composable
fun ConnectionFooter(
    status: ConnectionStatus,
    reason: DisconnectedReason?,
    onRetry: () -> Unit,
    onRequestPermission: () -> Unit,
    modifier: Modifier = Modifier,
) {
    val visible = status != ConnectionStatus.CONNECTED

    AnimatedVisibility(
        visible = visible,
        enter = fadeIn() + expandVertically(expandFrom = Alignment.Bottom),
        exit = fadeOut() + shrinkVertically(shrinkTowards = Alignment.Bottom),
        modifier = modifier.fillMaxWidth(),
    ) {
        val colorScheme = MaterialTheme.colorScheme
        val prompt = when {
            status == ConnectionStatus.CONNECTING -> stringResource(R.string.footer_connecting)
            reason == DisconnectedReason.PERMISSION_REQUIRED -> stringResource(R.string.footer_permission_needed)
            reason == DisconnectedReason.BLUETOOTH_OFF -> stringResource(R.string.footer_bluetooth_off)
            reason == DisconnectedReason.NOT_PAIRED -> stringResource(R.string.footer_not_paired)
            else -> stringResource(R.string.footer_waiting)
        }
        val isPermissionPrompt =
            status == ConnectionStatus.DISCONNECTED && reason == DisconnectedReason.PERMISSION_REQUIRED

        Surface(
            color = colorScheme.background,
            modifier = Modifier.fillMaxWidth(),
        ) {
            Box(
                modifier = Modifier
                    .fillMaxWidth()
                    .windowInsetsPadding(WindowInsets.navigationBars),
                contentAlignment = Alignment.Center,
            ) {
                Column(
                    modifier = Modifier
                        .fillMaxWidth()
                        .widthIn(max = 520.dp),
                ) {
                    HorizontalDivider(color = colorScheme.outlineVariant)
                    Row(
                        modifier = Modifier
                            .fillMaxWidth()
                            .padding(horizontal = 20.dp, vertical = 12.dp),
                        horizontalArrangement = Arrangement.SpaceBetween,
                        verticalAlignment = Alignment.CenterVertically,
                    ) {
                        Text(
                            text = prompt,
                            style = MaterialTheme.typography.bodyMedium,
                            color = colorScheme.onSurfaceVariant,
                            modifier = Modifier
                                .weight(1f)
                                .padding(end = 12.dp),
                        )

                        if (isPermissionPrompt) {
                            FilledTonalButton(
                                onClick = onRequestPermission,
                                contentPadding = PaddingValues(horizontal = 16.dp, vertical = 8.dp),
                            ) {
                                Text(
                                    text = stringResource(R.string.action_allow),
                                    style = MaterialTheme.typography.labelLarge,
                                )
                            }
                        } else {
                            FilledTonalButton(
                                onClick = onRetry,
                                enabled = status != ConnectionStatus.CONNECTING,
                                contentPadding = PaddingValues(horizontal = 16.dp, vertical = 8.dp),
                            ) {
                                Text(
                                    text = stringResource(R.string.action_retry),
                                    style = MaterialTheme.typography.labelLarge,
                                )
                            }
                        }
                    }
                }
            }
        }
    }
}
