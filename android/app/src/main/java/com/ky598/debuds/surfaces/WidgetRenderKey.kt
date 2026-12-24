package com.ky598.debuds.surfaces

import com.ky598.debuds.protocol.ConnectionStatus
import com.ky598.debuds.protocol.DeviceSnapshot
import com.ky598.debuds.protocol.EarbudBattery
import com.ky598.debuds.protocol.ThemeMode

/**
 * Returns true when the user has selected an explicit Light or Dark override in-app.
 * On API 31+, [android.app.UiModeManager.setApplicationNightMode] mutates the app's own
 * configuration `uiMode`, so override detection must inspect [ThemeMode] directly rather
 * than comparing against the app's `uiMode`.
 */
fun isWidgetThemeOverridden(themeMode: ThemeMode): Boolean = themeMode != ThemeMode.SYSTEM

enum class WidgetKind {
    COMPACT_BATTERY,
    FULL_COMPANION,
    SQUARE_BATTERY,
    LOW_LATENCY_BUTTON,
}

/**
 * Pure JVM-testable representation of the exact visual state rendered for a home-screen widget.
 * Intentionally excludes [com.ky598.debuds.protocol.CaseBattery.lastUpdatedAt] because no widget
 * renders timestamps.
 */
data class WidgetRenderKey(
    val widgetKind: WidgetKind,
    val layoutSignature: String,
    val isDark: Boolean,
    val isThemeOverridden: Boolean,
    val dynamicColorSignature: Int,
    val status: ConnectionStatus,
    val left: EarbudBattery?,
    val right: EarbudBattery?,
    val casePercentage: Int?,
    val caseCharging: Boolean,
    val caseIsLive: Boolean,
    val lowLatencyEnabled: Boolean?,
    val lowLatencyPending: Boolean,
) {
    companion object {
        fun fromSnapshot(
            widgetKind: WidgetKind,
            layoutSignature: String,
            isDark: Boolean,
            isThemeOverridden: Boolean,
            dynamicColorSignature: Int,
            snapshot: DeviceSnapshot,
        ): WidgetRenderKey = WidgetRenderKey(
            widgetKind = widgetKind,
            layoutSignature = layoutSignature,
            isDark = isDark,
            isThemeOverridden = isThemeOverridden,
            dynamicColorSignature = dynamicColorSignature,
            status = snapshot.status,
            left = snapshot.left,
            right = snapshot.right,
            casePercentage = snapshot.caseBattery.percentage,
            caseCharging = snapshot.caseBattery.isCharging,
            caseIsLive = snapshot.caseBattery.isLive,
            lowLatencyEnabled = snapshot.lowLatency.enabled,
            lowLatencyPending = snapshot.lowLatency.pending,
        )
    }
}

/**
 * Thread-safe per-widgetId cache of the last pushed [WidgetRenderKey].
 */
class WidgetRenderCache {
    private val lock = Any()
    private val lastRenderedByWidgetId = HashMap<Int, WidgetRenderKey>()

    fun matches(widgetId: Int, key: WidgetRenderKey): Boolean = synchronized(lock) {
        lastRenderedByWidgetId[widgetId] == key
    }

    fun record(widgetId: Int, key: WidgetRenderKey) = synchronized(lock) {
        lastRenderedByWidgetId[widgetId] = key
    }

    fun evict(widgetIds: IntArray) = synchronized(lock) {
        for (id in widgetIds) {
            lastRenderedByWidgetId.remove(id)
        }
    }

    fun clear() = synchronized(lock) {
        lastRenderedByWidgetId.clear()
    }
}
