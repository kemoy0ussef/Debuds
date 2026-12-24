package com.ky598.debuds.ui

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawing
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Scaffold
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.tooling.preview.Preview
import androidx.compose.ui.unit.dp
import com.ky598.debuds.protocol.CaseBattery
import com.ky598.debuds.protocol.ConnectionStatus
import com.ky598.debuds.protocol.DeviceSnapshot
import com.ky598.debuds.protocol.DisconnectedReason
import com.ky598.debuds.protocol.EarbudBattery
import com.ky598.debuds.protocol.LowLatencyState
import com.ky598.debuds.protocol.ThemeMode
import com.ky598.debuds.ui.components.BatterySection
import com.ky598.debuds.ui.components.ConnectionFooter
import com.ky598.debuds.ui.components.ControlsCard
import com.ky598.debuds.ui.components.DeviceHeader
import com.ky598.debuds.ui.theme.DebudsTheme

@Composable
fun DebudsScreen(
    uiState: DebudsUiState,
    onToggleLowLatency: (Boolean) -> Unit,
    onToggleAutoLowLatency: (Boolean) -> Unit,
    onToggleLiveCompanion: (Boolean) -> Unit,
    onRequestBackgroundAccess: () -> Unit,
    onSelectTheme: (ThemeMode) -> Unit,
    onRetryConnection: () -> Unit,
    onRequestBluetoothPermission: () -> Unit,
    modifier: Modifier = Modifier,
) {
    Scaffold(
        modifier = modifier.fillMaxSize(),
        containerColor = MaterialTheme.colorScheme.background,
        contentWindowInsets = WindowInsets.safeDrawing,
        bottomBar = {
            ConnectionFooter(
                status = uiState.snapshot.status,
                reason = uiState.snapshot.reason,
                onRetry = onRetryConnection,
                onRequestPermission = onRequestBluetoothPermission,
            )
        },
    ) { innerPadding ->
        Box(
            modifier = Modifier
                .fillMaxSize()
                .padding(innerPadding),
            contentAlignment = Alignment.TopCenter,
        ) {
            Column(
                modifier = Modifier
                    .fillMaxWidth()
                    .widthIn(max = 520.dp)
                    .verticalScroll(rememberScrollState())
                    .padding(horizontal = 20.dp, vertical = 20.dp),
                verticalArrangement = Arrangement.spacedBy(16.dp),
            ) {
                DeviceHeader(status = uiState.snapshot.status)

                BatterySection(
                    left = uiState.snapshot.left,
                    right = uiState.snapshot.right,
                    caseBattery = uiState.snapshot.caseBattery,
                )

                ControlsCard(
                    status = uiState.snapshot.status,
                    lowLatency = uiState.snapshot.lowLatency,
                    lowLatencyErrorHint = uiState.lowLatencyErrorHint,
                    autoLowLatency = uiState.autoLowLatency,
                    autoLowLatencyPending = uiState.autoLowLatencyPending,
                    showBatteryOptimizationHint = uiState.showBatteryOptimizationHint,
                    liveCompanion = uiState.liveCompanion,
                    liveCompanionPending = uiState.liveCompanionPending,
                    liveCompanionHint = uiState.liveCompanionHint,
                    themeMode = uiState.themeMode,
                    onToggleLowLatency = onToggleLowLatency,
                    onToggleAutoLowLatency = onToggleAutoLowLatency,
                    onToggleLiveCompanion = onToggleLiveCompanion,
                    onRequestBackgroundAccess = onRequestBackgroundAccess,
                    onSelectTheme = onSelectTheme,
                )
            }
        }
    }
}

private val PreviewConnectedState = DebudsUiState(
    snapshot = DeviceSnapshot(
        status = ConnectionStatus.CONNECTED,
        reason = null,
        left = EarbudBattery(percentage = 90, isCharging = false),
        right = EarbudBattery(percentage = 18, isCharging = false),
        caseBattery = CaseBattery(
            percentage = 75,
            isCharging = true,
            isLive = true,
            lastUpdatedAt = 1_700_000_000L,
        ),
        lowLatency = LowLatencyState(enabled = true, pending = false),
    ),
    autoLowLatency = true,
    autoLowLatencyPending = false,
    liveCompanion = true,
    liveCompanionPending = false,
    liveCompanionHint = null,
    themeMode = ThemeMode.LIGHT,
    batteryOptimizationIgnored = false,
    lowLatencyErrorHint = null,
)

private val PreviewDisconnectedState = DebudsUiState(
    snapshot = DeviceSnapshot.disconnected(
        reason = DisconnectedReason.WAITING,
        lastCasePct = 64,
        lastCaseUpdatedAt = 1_700_000_000L,
    ),
    autoLowLatency = false,
    autoLowLatencyPending = false,
    liveCompanion = false,
    liveCompanionPending = false,
    liveCompanionHint = null,
    themeMode = ThemeMode.DARK,
    batteryOptimizationIgnored = true,
    lowLatencyErrorHint = null,
)

@Preview(name = "Connected Light", showBackground = true)
@Composable
private fun DebudsScreenConnectedLightPreview() {
    DebudsTheme(themeMode = ThemeMode.LIGHT) {
        DebudsScreen(
            uiState = PreviewConnectedState,
            onToggleLowLatency = {},
            onToggleAutoLowLatency = {},
            onToggleLiveCompanion = {},
            onRequestBackgroundAccess = {},
            onSelectTheme = {},
            onRetryConnection = {},
            onRequestBluetoothPermission = {},
        )
    }
}

@Preview(name = "Disconnected Dark", showBackground = true)
@Composable
private fun DebudsScreenDisconnectedDarkPreview() {
    DebudsTheme(themeMode = ThemeMode.DARK) {
        DebudsScreen(
            uiState = PreviewDisconnectedState,
            onToggleLowLatency = {},
            onToggleAutoLowLatency = {},
            onToggleLiveCompanion = {},
            onRequestBackgroundAccess = {},
            onSelectTheme = {},
            onRetryConnection = {},
            onRequestBluetoothPermission = {},
        )
    }
}
