package com.ky598.debuds.ui.components

import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.animation.core.tween
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableLongStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.LifecycleEventObserver
import androidx.lifecycle.compose.LocalLifecycleOwner
import com.ky598.debuds.R
import com.ky598.debuds.protocol.CaseBattery
import com.ky598.debuds.protocol.EarbudBattery
import com.ky598.debuds.ui.BatteryTileTone
import com.ky598.debuds.ui.classifyBatteryTileTone
import com.ky598.debuds.ui.formatCaseCaption
import com.ky598.debuds.ui.theme.LocalDebudsStatusColors
import kotlinx.coroutines.delay

private const val RELATIVE_TIME_REFRESH_MS = 15_000L

@Composable
fun BatterySection(
    left: EarbudBattery?,
    right: EarbudBattery?,
    caseBattery: CaseBattery,
    modifier: Modifier = Modifier,
) {
    val shouldTrackRelativeTime =
        !caseBattery.isLive &&
            caseBattery.percentage != null &&
            caseBattery.lastUpdatedAt != null

    var nowMs by remember { mutableLongStateOf(System.currentTimeMillis()) }

    LaunchedEffect(shouldTrackRelativeTime) {
        if (!shouldTrackRelativeTime) {
            return@LaunchedEffect
        }
        nowMs = System.currentTimeMillis()
        while (true) {
            delay(RELATIVE_TIME_REFRESH_MS)
            nowMs = System.currentTimeMillis()
        }
    }

    val lifecycleOwner = LocalLifecycleOwner.current
    DisposableEffect(lifecycleOwner, shouldTrackRelativeTime) {
        if (!shouldTrackRelativeTime) {
            return@DisposableEffect onDispose {}
        }
        val observer = LifecycleEventObserver { _, event ->
            if (event == Lifecycle.Event.ON_RESUME) {
                nowMs = System.currentTimeMillis()
            }
        }
        lifecycleOwner.lifecycle.addObserver(observer)
        onDispose {
            lifecycleOwner.lifecycle.removeObserver(observer)
        }
    }

    val lastKnownLabel = stringResource(R.string.battery_last_known)
    val caseCaption = formatCaseCaption(caseBattery, nowMs, lastKnownLabel)
    val sectionCd = stringResource(R.string.battery_section_cd)

    Column(
        modifier = modifier
            .fillMaxWidth()
            .semantics { contentDescription = sectionCd },
        verticalArrangement = Arrangement.spacedBy(12.dp),
    ) {
        Row(
            modifier = Modifier.fillMaxWidth(),
            horizontalArrangement = Arrangement.spacedBy(12.dp),
        ) {
            BatteryTile(
                label = stringResource(R.string.battery_left),
                percentage = left?.percentage,
                isCharging = left?.isCharging ?: false,
                isLive = left != null,
                caption = null,
                modifier = Modifier.weight(1f),
            )
            BatteryTile(
                label = stringResource(R.string.battery_right),
                percentage = right?.percentage,
                isCharging = right?.isCharging ?: false,
                isLive = right != null,
                caption = null,
                modifier = Modifier.weight(1f),
            )
        }

        BatteryTile(
            label = stringResource(R.string.battery_case),
            percentage = caseBattery.percentage,
            isCharging = caseBattery.isCharging,
            isLive = caseBattery.isLive,
            caption = caseCaption,
            modifier = Modifier.fillMaxWidth(),
        )
    }
}

@Composable
private fun BatteryTile(
    label: String,
    percentage: Int?,
    isCharging: Boolean,
    isLive: Boolean,
    caption: String?,
    modifier: Modifier = Modifier,
) {
    val colorScheme = MaterialTheme.colorScheme
    val statusColors = LocalDebudsStatusColors.current
    val tone = classifyBatteryTileTone(
        percentage = percentage,
        isCharging = isCharging,
        isLive = isLive,
    )

    val labelColor = when (tone) {
        BatteryTileTone.CHARGING -> statusColors.charging
        BatteryTileTone.LOW -> statusColors.lowBattery
        BatteryTileTone.NORMAL, BatteryTileTone.MUTED -> colorScheme.onSurfaceVariant
    }

    val valueColor = when (tone) {
        BatteryTileTone.CHARGING -> statusColors.charging
        BatteryTileTone.LOW -> statusColors.lowBattery
        BatteryTileTone.NORMAL -> colorScheme.onSurface
        BatteryTileTone.MUTED -> colorScheme.onSurfaceVariant
    }

    val captionColor = when (tone) {
        BatteryTileTone.CHARGING -> statusColors.charging.copy(alpha = 0.85f)
        BatteryTileTone.LOW -> statusColors.lowBattery.copy(alpha = 0.85f)
        BatteryTileTone.NORMAL, BatteryTileTone.MUTED -> colorScheme.onSurfaceVariant
    }

    val barColor = when (tone) {
        BatteryTileTone.CHARGING -> statusColors.charging
        BatteryTileTone.LOW -> statusColors.lowBattery
        BatteryTileTone.NORMAL -> colorScheme.primary
        BatteryTileTone.MUTED -> colorScheme.onSurfaceVariant.copy(alpha = 0.35f)
    }

    val targetFraction = (percentage?.coerceIn(0, 100) ?: 0) / 100f
    val animatedFraction by animateFloatAsState(
        targetValue = targetFraction,
        animationSpec = tween(durationMillis = 300),
        label = "battery_progress_$label",
    )

    Surface(
        modifier = modifier,
        shape = RoundedCornerShape(20.dp),
        color = colorScheme.surfaceContainerLow,
    ) {
        Column(
            modifier = Modifier
                .fillMaxWidth()
                .padding(horizontal = 16.dp, vertical = 14.dp),
            verticalArrangement = Arrangement.spacedBy(10.dp),
        ) {
            Row(
                modifier = Modifier.fillMaxWidth(),
                horizontalArrangement = Arrangement.SpaceBetween,
                verticalAlignment = Alignment.CenterVertically,
            ) {
                Text(
                    text = label,
                    style = MaterialTheme.typography.labelMedium,
                    color = labelColor,
                    maxLines = 1,
                )
                if (caption != null) {
                    Text(
                        text = caption,
                        style = MaterialTheme.typography.bodySmall,
                        color = captionColor,
                        maxLines = 1,
                        overflow = TextOverflow.Ellipsis,
                        modifier = Modifier.padding(start = 8.dp),
                    )
                }
            }

            Row(
                horizontalArrangement = Arrangement.spacedBy(4.dp),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                Text(
                    text = if (percentage != null) "$percentage%" else stringResource(R.string.battery_unavailable),
                    style = MaterialTheme.typography.headlineMedium,
                    color = valueColor,
                    maxLines = 1,
                )
                if (isLive && isCharging) {
                    Icon(
                        painter = painterResource(R.drawable.ic_bolt),
                        contentDescription = stringResource(R.string.battery_charging_cd),
                        tint = statusColors.charging,
                        modifier = Modifier.size(18.dp),
                    )
                }
            }

            Box(
                modifier = Modifier
                    .fillMaxWidth()
                    .height(6.dp)
                    .clip(RoundedCornerShape(999.dp))
                    .background(colorScheme.surfaceContainerHighest),
            ) {
                if (animatedFraction > 0f) {
                    Box(
                        modifier = Modifier
                            .fillMaxHeight()
                            .fillMaxWidth(animatedFraction)
                            .clip(RoundedCornerShape(999.dp))
                            .background(barColor),
                    )
                }
            }
        }
    }
}
