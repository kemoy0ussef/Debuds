package com.ky598.debuds.ui.components

import androidx.compose.animation.core.RepeatMode
import androidx.compose.animation.core.animateFloat
import androidx.compose.animation.core.infiniteRepeatable
import androidx.compose.animation.core.rememberInfiniteTransition
import androidx.compose.animation.core.tween
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.draw.clip
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import com.ky598.debuds.R
import com.ky598.debuds.protocol.ConnectionStatus
import com.ky598.debuds.ui.theme.LocalDebudsStatusColors

@Composable
fun DeviceHeader(
    status: ConnectionStatus,
    modifier: Modifier = Modifier,
) {
    val statusColors = LocalDebudsStatusColors.current
    val colorScheme = MaterialTheme.colorScheme

    val statusText = when (status) {
        ConnectionStatus.CONNECTED -> stringResource(R.string.status_connected)
        ConnectionStatus.CONNECTING -> stringResource(R.string.status_connecting)
        ConnectionStatus.DISCONNECTED -> stringResource(R.string.status_disconnected)
    }

    val dotColor = when (status) {
        ConnectionStatus.CONNECTED -> statusColors.connected
        ConnectionStatus.CONNECTING -> colorScheme.onSurfaceVariant.copy(alpha = 0.7f)
        ConnectionStatus.DISCONNECTED -> colorScheme.onSurfaceVariant.copy(alpha = 0.4f)
    }

    val dotAlpha = if (status == ConnectionStatus.CONNECTING) {
        val transition = rememberInfiniteTransition(label = "connecting_pulse")
        val animated by transition.animateFloat(
            initialValue = 1f,
            targetValue = 0.25f,
            animationSpec = infiniteRepeatable(
                animation = tween(durationMillis = 850),
                repeatMode = RepeatMode.Reverse,
            ),
            label = "connecting_dot_alpha",
        )
        animated
    } else {
        1f
    }

    Row(
        modifier = modifier.fillMaxWidth(),
        horizontalArrangement = Arrangement.SpaceBetween,
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Text(
            text = stringResource(R.string.device_name),
            style = MaterialTheme.typography.headlineSmall,
            color = colorScheme.onBackground,
            maxLines = 1,
            overflow = TextOverflow.Ellipsis,
            modifier = Modifier
                .weight(1f)
                .padding(end = 12.dp),
        )

        Surface(
            shape = RoundedCornerShape(999.dp),
            color = colorScheme.surfaceContainer,
        ) {
            Row(
                modifier = Modifier.padding(horizontal = 10.dp, vertical = 6.dp),
                horizontalArrangement = Arrangement.spacedBy(6.dp),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                Box(
                    modifier = Modifier
                        .size(8.dp)
                        .alpha(dotAlpha)
                        .clip(CircleShape)
                        .background(dotColor),
                )
                Text(
                    text = statusText,
                    style = MaterialTheme.typography.labelMedium,
                    color = colorScheme.onSurfaceVariant,
                    maxLines = 1,
                )
            }
        }
    }
}
