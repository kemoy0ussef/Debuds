package com.ky598.debuds.protocol

object EpochPolicy {
    private const val SECONDS_PER_MINUTE = 60L
    private const val SECONDS_PER_HOUR = 3600L
    private const val SECONDS_PER_DAY = 86_400L
    private const val SECONDS_PER_MONTH = 2_592_000L
    private const val SECONDS_PER_YEAR = 31_536_000L

    private data class TimeUnitBucket(
        val limit: Long,
        val divisor: Long,
        val singular: String,
        val plural: String,
    )

    private val TIME_UNITS = listOf(
        TimeUnitBucket(limit = SECONDS_PER_HOUR, divisor = SECONDS_PER_MINUTE, singular = "minute", plural = "minutes"),
        TimeUnitBucket(limit = SECONDS_PER_DAY, divisor = SECONDS_PER_HOUR, singular = "hour", plural = "hours"),
        TimeUnitBucket(limit = SECONDS_PER_MONTH, divisor = SECONDS_PER_DAY, singular = "day", plural = "days"),
        TimeUnitBucket(limit = SECONDS_PER_YEAR, divisor = SECONDS_PER_MONTH, singular = "month", plural = "months"),
    )

    /**
     * Returns true when Auto Low Latency should be sent for the current connection epoch.
     */
    fun shouldApplyAutoLowLatency(autoEnabled: Boolean, epoch: EpochState): Boolean {
        if (!autoEnabled) {
            return false
        }
        if (epoch.autoLowLatencyApplied || epoch.manualOverrideInEpoch) {
            return false
        }
        return true
    }

    /**
     * Sanitizes a persisted wire status loaded across process restarts.
     * "connecting" is strictly transient in-memory; never restore it as a resting state.
     */
    fun sanitizePersistedStatus(wireValue: String?): ConnectionStatus {
        return when (ConnectionStatus.fromWire(wireValue)) {
            ConnectionStatus.CONNECTED -> ConnectionStatus.CONNECTED
            ConnectionStatus.CONNECTING, ConnectionStatus.DISCONNECTED -> ConnectionStatus.DISCONNECTED
        }
    }

    /**
     * Pure helper returning a new snapshot with fresh battery telemetry applied.
     */
    fun applyTelemetryToSnapshot(
        base: DeviceSnapshot,
        reading: RedmiBudsProtocol.TelemetryReading,
        fallbackCasePct: Int?,
        fallbackCaseUpdatedAt: Long?,
        nowSecs: Long,
    ): DeviceSnapshot {
        val nextCase = when (val slot = reading.caseSlot) {
            is RedmiBudsProtocol.BatterySlot.Connected -> CaseBattery(
                percentage = slot.battery.percentage,
                isCharging = slot.battery.isCharging,
                isLive = true,
                lastUpdatedAt = nowSecs,
            )
            RedmiBudsProtocol.BatterySlot.Disconnected -> CaseBattery(
                percentage = base.caseBattery.percentage ?: fallbackCasePct,
                isCharging = false,
                isLive = false,
                lastUpdatedAt = base.caseBattery.lastUpdatedAt ?: fallbackCaseUpdatedAt,
            )
        }
        return base.copy(
            left = reading.left,
            right = reading.right,
            caseBattery = nextCase,
        )
    }

    /**
     * Resolves dark mode from persisted app preference ([ThemeMode]) and current OS night-mode flag.
     */
    fun resolveIsDarkTheme(themeMode: ThemeMode, systemNightMode: Boolean): Boolean {
        return when (themeMode) {
            ThemeMode.DARK -> true
            ThemeMode.LIGHT -> false
            ThemeMode.SYSTEM -> systemNightMode
        }
    }

    /**
     * Resolves dark mode from raw wire preference ("system" | "light" | "dark").
     */
    fun resolveIsDarkTheme(themeMode: String?, systemNightMode: Boolean): Boolean {
        return resolveIsDarkTheme(ThemeMode.fromWire(themeMode), systemNightMode)
    }

    /**
     * Formats the concise Quick Settings tile subtitle.
     */
    fun formatTileSubtitle(snapshot: DeviceSnapshot): String {
        if (snapshot.status != ConnectionStatus.CONNECTED) {
            return when (snapshot.reason) {
                DisconnectedReason.BLUETOOTH_OFF -> "Bluetooth off"
                DisconnectedReason.PERMISSION_REQUIRED -> "Permission needed"
                DisconnectedReason.NOT_PAIRED -> "Not paired"
                DisconnectedReason.WAITING, null -> "Disconnected"
            }
        }
        if (snapshot.lowLatency.pending) {
            return "Updating…"
        }
        val left = snapshot.left?.let { formatBudShort("L", it) }
        val right = snapshot.right?.let { formatBudShort("R", it) }
        return when {
            left != null && right != null -> "$left · $right"
            left != null -> left
            right != null -> right
            snapshot.lowLatency.enabled == true -> "On"
            snapshot.lowLatency.enabled == false -> "Off"
            else -> "Connected"
        }
    }

    /**
     * Formats elapsed time since [unixSeconds] relative to [nowMs], matching src/lib/format-relative-time.ts.
     */
    fun formatRelativeTime(unixSeconds: Long, nowMs: Long): String {
        val diffSeconds = (nowMs / 1000L - unixSeconds).coerceAtLeast(0L)
        if (diffSeconds < SECONDS_PER_MINUTE) {
            return "just now"
        }

        for (unit in TIME_UNITS) {
            if (diffSeconds < unit.limit) {
                val value = diffSeconds / unit.divisor
                val label = if (value == 1L) unit.singular else unit.plural
                return "$value $label ago"
            }
        }

        val years = diffSeconds / SECONDS_PER_YEAR
        val yearLabel = if (years == 1L) "year" else "years"
        return "$years $yearLabel ago"
    }

    private fun formatBudShort(prefix: String, bud: EarbudBattery): String {
        val bolt = if (bud.isCharging) " ⚡" else ""
        return "$prefix ${bud.percentage}%$bolt"
    }
}
