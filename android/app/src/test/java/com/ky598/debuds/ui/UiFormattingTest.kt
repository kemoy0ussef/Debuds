package com.ky598.debuds.ui

import com.ky598.debuds.protocol.CaseBattery
import com.ky598.debuds.protocol.DeviceSnapshot
import com.ky598.debuds.protocol.DisconnectedReason
import com.ky598.debuds.protocol.ThemeMode
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class UiFormattingTest {
    @Test
    fun showBatteryOptimizationHintOnlyWhenAutoEnabledAndNotIgnored() {
        val baseSnapshot = DeviceSnapshot.disconnected(DisconnectedReason.WAITING, null, null)

        val shown = DebudsUiState(
            snapshot = baseSnapshot,
            autoLowLatency = true,
            autoLowLatencyPending = false,
            liveCompanion = false,
            liveCompanionPending = false,
            liveCompanionHint = null,
            themeMode = ThemeMode.SYSTEM,
            batteryOptimizationIgnored = false,
            lowLatencyErrorHint = null,
        )
        assertTrue(shown.showBatteryOptimizationHint)

        assertFalse(shown.copy(autoLowLatency = false).showBatteryOptimizationHint)
        assertFalse(shown.copy(batteryOptimizationIgnored = true).showBatteryOptimizationHint)
        assertFalse(shown.copy(autoLowLatency = false, batteryOptimizationIgnored = true).showBatteryOptimizationHint)
    }

    @Test
    fun classifyBatteryTileToneCoversChargingLowNormalAndMuted() {
        // Live charging takes precedence even at low percentages
        assertEquals(
            BatteryTileTone.CHARGING,
            classifyBatteryTileTone(percentage = 10, isCharging = true, isLive = true),
        )
        assertEquals(
            BatteryTileTone.CHARGING,
            classifyBatteryTileTone(percentage = 90, isCharging = true, isLive = true),
        )

        // Low battery threshold is <= 20% when not live charging
        assertEquals(
            BatteryTileTone.LOW,
            classifyBatteryTileTone(percentage = 20, isCharging = false, isLive = true),
        )
        assertEquals(
            BatteryTileTone.LOW,
            classifyBatteryTileTone(percentage = 15, isCharging = false, isLive = false),
        )
        assertEquals(
            BatteryTileTone.LOW,
            classifyBatteryTileTone(percentage = 5, isCharging = true, isLive = false),
        )

        // Above 20%: live -> NORMAL, non-live -> MUTED
        assertEquals(
            BatteryTileTone.NORMAL,
            classifyBatteryTileTone(percentage = 21, isCharging = false, isLive = true),
        )
        assertEquals(
            BatteryTileTone.MUTED,
            classifyBatteryTileTone(percentage = 65, isCharging = false, isLive = false),
        )
        assertEquals(
            BatteryTileTone.MUTED,
            classifyBatteryTileTone(percentage = null, isCharging = false, isLive = false),
        )
    }

    @Test
    fun formatCaseCaptionHandlesLiveUndockedAndMissingTimestamp() {
        val nowSecs = 1_700_000_300L
        val nowMs = nowSecs * 1000L

        // Live case battery has no caption
        assertNull(
            formatCaseCaption(
                CaseBattery(percentage = 80, isCharging = false, isLive = true, lastUpdatedAt = nowSecs),
                nowMs,
            ),
        )

        // Missing percentage has no caption
        assertNull(
            formatCaseCaption(
                CaseBattery(percentage = null, isCharging = false, isLive = false, lastUpdatedAt = nowSecs),
                nowMs,
            ),
        )

        // Undocked without timestamp shows plain "Last known"
        assertEquals(
            "Last known",
            formatCaseCaption(
                CaseBattery(percentage = 70, isCharging = false, isLive = false, lastUpdatedAt = null),
                nowMs,
            ),
        )

        // Undocked with timestamp shows relative time
        assertEquals(
            "Last known · 5 minutes ago",
            formatCaseCaption(
                CaseBattery(percentage = 70, isCharging = false, isLive = false, lastUpdatedAt = nowSecs - 300L),
                nowMs,
            ),
        )
    }
}
