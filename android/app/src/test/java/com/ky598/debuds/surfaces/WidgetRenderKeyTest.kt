package com.ky598.debuds.surfaces

import com.ky598.debuds.protocol.CaseBattery
import com.ky598.debuds.protocol.ConnectionStatus
import com.ky598.debuds.protocol.DeviceSnapshot
import com.ky598.debuds.protocol.DisconnectedReason
import com.ky598.debuds.protocol.EarbudBattery
import com.ky598.debuds.protocol.LowLatencyState
import com.ky598.debuds.protocol.ThemeMode
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotEquals
import org.junit.Assert.assertTrue
import org.junit.Test

class WidgetRenderKeyTest {
    private val baseSnapshot = DeviceSnapshot(
        status = ConnectionStatus.CONNECTED,
        reason = null,
        left = EarbudBattery(percentage = 85, isCharging = false),
        right = EarbudBattery(percentage = 90, isCharging = true),
        caseBattery = CaseBattery(
            percentage = 70,
            isCharging = false,
            isLive = true,
            lastUpdatedAt = 1_700_000_000L,
        ),
        lowLatency = LowLatencyState(enabled = true, pending = false),
    )

    private fun keyFor(
        snapshot: DeviceSnapshot = baseSnapshot,
        widgetKind: WidgetKind = WidgetKind.FULL_COMPANION,
        layoutSignature: String = FullCompanionLayout.NORMAL.name,
        isDark: Boolean = true,
        isThemeOverridden: Boolean = false,
        dynamicColorSignature: Int = 12345,
    ): WidgetRenderKey = WidgetRenderKey.fromSnapshot(
        widgetKind = widgetKind,
        layoutSignature = layoutSignature,
        isDark = isDark,
        isThemeOverridden = isThemeOverridden,
        dynamicColorSignature = dynamicColorSignature,
        snapshot = snapshot,
    )

    @Test
    fun ignoresLastUpdatedAtTicksForLiveAndStaleCase() {
        val baseKey = keyFor()

        val liveTick = baseSnapshot.copy(
            caseBattery = baseSnapshot.caseBattery.copy(lastUpdatedAt = 1_700_000_005L),
        )
        assertEquals(baseKey, keyFor(snapshot = liveTick))

        val staleA = baseSnapshot.copy(
            caseBattery = baseSnapshot.caseBattery.copy(isLive = false, lastUpdatedAt = 1000L),
        )
        val staleB = baseSnapshot.copy(
            caseBattery = baseSnapshot.caseBattery.copy(isLive = false, lastUpdatedAt = 9999L),
        )
        assertEquals(keyFor(snapshot = staleA), keyFor(snapshot = staleB))
    }

    @Test
    fun detectsBatteryStatusLowLatencyThemeAndLayoutChanges() {
        val baseKey = keyFor()

        // Battery changes
        assertNotEquals(
            baseKey,
            keyFor(snapshot = baseSnapshot.copy(left = EarbudBattery(84, false))),
        )
        assertNotEquals(
            baseKey,
            keyFor(snapshot = baseSnapshot.copy(right = EarbudBattery(90, false))),
        )
        assertNotEquals(
            baseKey,
            keyFor(snapshot = baseSnapshot.copy(caseBattery = baseSnapshot.caseBattery.copy(percentage = 69))),
        )
        assertNotEquals(
            baseKey,
            keyFor(snapshot = baseSnapshot.copy(caseBattery = baseSnapshot.caseBattery.copy(isCharging = true))),
        )
        assertNotEquals(
            baseKey,
            keyFor(snapshot = baseSnapshot.copy(caseBattery = baseSnapshot.caseBattery.copy(isLive = false))),
        )

        // Status changes
        assertNotEquals(
            baseKey,
            keyFor(
                snapshot = baseSnapshot.copy(
                    status = ConnectionStatus.DISCONNECTED,
                    reason = DisconnectedReason.WAITING,
                ),
            ),
        )
        assertNotEquals(
            baseKey,
            keyFor(snapshot = baseSnapshot.copy(status = ConnectionStatus.CONNECTING)),
        )

        // Low-latency changes
        assertNotEquals(
            baseKey,
            keyFor(snapshot = baseSnapshot.copy(lowLatency = LowLatencyState(enabled = false, pending = false))),
        )
        assertNotEquals(
            baseKey,
            keyFor(snapshot = baseSnapshot.copy(lowLatency = LowLatencyState(enabled = true, pending = true))),
        )

        // Theme & dynamic color changes
        assertNotEquals(baseKey, keyFor(isDark = false))
        assertNotEquals(baseKey, keyFor(isThemeOverridden = true))
        assertNotEquals(baseKey, keyFor(dynamicColorSignature = 99999))

        // Layout & widget kind changes
        assertNotEquals(baseKey, keyFor(layoutSignature = FullCompanionLayout.COMPACT.name))
        assertNotEquals(baseKey, keyFor(layoutSignature = "250x100:COMPACT|250x180:NORMAL"))
        assertNotEquals(baseKey, keyFor(widgetKind = WidgetKind.SQUARE_BATTERY))
    }

    @Test
    fun renderCacheTracksEvictsAndClearsPerWidgetId() {
        val cache = WidgetRenderCache()
        val keyA = keyFor()
        val keyB = keyFor(snapshot = baseSnapshot.copy(left = EarbudBattery(80, false)))

        assertFalse(cache.matches(1, keyA))
        cache.record(1, keyA)
        assertTrue(cache.matches(1, keyA))
        assertFalse(cache.matches(1, keyB))
        assertFalse(cache.matches(2, keyA))

        cache.record(2, keyB)
        assertTrue(cache.matches(2, keyB))

        cache.evict(intArrayOf(1))
        assertFalse(cache.matches(1, keyA))
        assertTrue(cache.matches(2, keyB))

        cache.clear()
        assertFalse(cache.matches(2, keyB))
    }

    @Test
    fun themeOverrideDetectionDependsOnlyOnThemeMode() {
        assertTrue(isWidgetThemeOverridden(ThemeMode.LIGHT))
        assertTrue(isWidgetThemeOverridden(ThemeMode.DARK))
        assertFalse(isWidgetThemeOverridden(ThemeMode.SYSTEM))
    }
}
