package com.ky598.debuds.protocol

enum class ConnectionStatus(val wireValue: String) {
    CONNECTED("connected"),
    CONNECTING("connecting"),
    DISCONNECTED("disconnected");

    companion object {
        fun fromWire(value: String?): ConnectionStatus = when (value) {
            "connected" -> CONNECTED
            "connecting" -> CONNECTING
            else -> DISCONNECTED
        }
    }
}

enum class DisconnectedReason(val wireValue: String) {
    WAITING("waiting"),
    NOT_PAIRED("notPaired"),
    PERMISSION_REQUIRED("permissionRequired"),
    BLUETOOTH_OFF("bluetoothOff");

    companion object {
        fun fromWire(value: String?): DisconnectedReason? = when (value) {
            "waiting" -> WAITING
            "notPaired" -> NOT_PAIRED
            "permissionRequired" -> PERMISSION_REQUIRED
            "bluetoothOff" -> BLUETOOTH_OFF
            else -> null
        }
    }
}

enum class ThemeMode(val wireValue: String) {
    SYSTEM("system"),
    LIGHT("light"),
    DARK("dark");

    companion object {
        fun fromWire(value: String?): ThemeMode = when (value) {
            "light" -> LIGHT
            "dark" -> DARK
            else -> SYSTEM
        }
    }
}

data class EarbudBattery(
    val percentage: Int,
    val isCharging: Boolean,
)

data class CaseBattery(
    val percentage: Int?,
    val isCharging: Boolean,
    val isLive: Boolean,
    val lastUpdatedAt: Long?,
)

data class LowLatencyState(
    val enabled: Boolean?,
    val pending: Boolean,
)

data class DeviceSnapshot(
    val status: ConnectionStatus,
    val reason: DisconnectedReason?,
    val left: EarbudBattery?,
    val right: EarbudBattery?,
    val caseBattery: CaseBattery,
    val lowLatency: LowLatencyState,
) {
    companion object {
        fun disconnected(
            reason: DisconnectedReason,
            lastCasePct: Int?,
            lastCaseUpdatedAt: Long?,
        ): DeviceSnapshot = DeviceSnapshot(
            status = ConnectionStatus.DISCONNECTED,
            reason = reason,
            left = null,
            right = null,
            caseBattery = CaseBattery(
                percentage = lastCasePct,
                isCharging = false,
                isLive = false,
                lastUpdatedAt = lastCaseUpdatedAt,
            ),
            lowLatency = LowLatencyState(
                enabled = null,
                pending = false,
            ),
        )
    }
}

data class ConnectStrategy(
    val kind: String,
    val uuid: String? = null,
) {
    fun key(): String = if (uuid != null) "$kind:$uuid" else kind
}

data class EpochState(
    val connected: Boolean = false,
    val lowLatencyEnabled: Boolean? = null,
    val autoLowLatencyApplied: Boolean = false,
    val manualOverrideInEpoch: Boolean = false,
    val targetAddress: String? = null,
)

/**
 * Projection of [DeviceSnapshot] used to deduplicate widget and Quick Settings tile refreshes.
 * Ignores live 5-second [CaseBattery.lastUpdatedAt] ticks while preserving all meaningful state
 * transitions and stale (non-live) case timestamp changes.
 */
data class SurfaceChangeKey(
    val status: ConnectionStatus,
    val reason: DisconnectedReason?,
    val left: EarbudBattery?,
    val right: EarbudBattery?,
    val casePercentage: Int?,
    val caseCharging: Boolean,
    val caseIsLive: Boolean,
    val staleCaseUpdatedAt: Long?,
    val lowLatency: LowLatencyState,
)

fun DeviceSnapshot.toSurfaceChangeKey(): SurfaceChangeKey = SurfaceChangeKey(
    status = status,
    reason = reason,
    left = left,
    right = right,
    casePercentage = caseBattery.percentage,
    caseCharging = caseBattery.isCharging,
    caseIsLive = caseBattery.isLive,
    staleCaseUpdatedAt = if (caseBattery.isLive) null else caseBattery.lastUpdatedAt,
    lowLatency = lowLatency,
)
