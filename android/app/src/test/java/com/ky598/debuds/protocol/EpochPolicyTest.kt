package com.ky598.debuds.protocol

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotEquals
import org.junit.Assert.assertTrue
import org.junit.Test

class EpochPolicyTest {
    @Test
    fun shouldApplyAutoLowLatencyRespectsFlags() {
        assertFalse(EpochPolicy.shouldApplyAutoLowLatency(false, EpochState()))
        assertTrue(EpochPolicy.shouldApplyAutoLowLatency(true, EpochState()))
        assertFalse(EpochPolicy.shouldApplyAutoLowLatency(true, EpochState(autoLowLatencyApplied = true)))
        assertFalse(EpochPolicy.shouldApplyAutoLowLatency(true, EpochState(manualOverrideInEpoch = true)))
    }

    @Test
    fun sanitizePersistedStatusDropsTransientConnecting() {
        assertEquals(ConnectionStatus.CONNECTED, EpochPolicy.sanitizePersistedStatus("connected"))
        assertEquals(ConnectionStatus.DISCONNECTED, EpochPolicy.sanitizePersistedStatus("connecting"))
        assertEquals(ConnectionStatus.DISCONNECTED, EpochPolicy.sanitizePersistedStatus("disconnected"))
        assertEquals(ConnectionStatus.DISCONNECTED, EpochPolicy.sanitizePersistedStatus(null))
        assertEquals(ConnectionStatus.DISCONNECTED, EpochPolicy.sanitizePersistedStatus("unknown"))
    }

    @Test
    fun applyTelemetryToSnapshotHandlesLiveAndFallbackCase() {
        val base = DeviceSnapshot(
            status = ConnectionStatus.CONNECTED,
            reason = null,
            left = null,
            right = null,
            caseBattery = CaseBattery(percentage = null, isCharging = false, isLive = false, lastUpdatedAt = null),
            lowLatency = LowLatencyState(enabled = false, pending = false),
        )

        val liveReading = RedmiBudsProtocol.TelemetryReading(
            left = EarbudBattery(percentage = 88, isCharging = false),
            right = EarbudBattery(percentage = 92, isCharging = true),
            caseSlot = RedmiBudsProtocol.BatterySlot.Connected(EarbudBattery(percentage = 65, isCharging = true)),
        )
        val afterLive = EpochPolicy.applyTelemetryToSnapshot(
            base = base,
            reading = liveReading,
            fallbackCasePct = 50,
            fallbackCaseUpdatedAt = 1000L,
            nowSecs = 2000L,
        )
        assertEquals(88, afterLive.left?.percentage)
        assertEquals(92, afterLive.right?.percentage)
        assertTrue(afterLive.right!!.isCharging)
        assertEquals(65, afterLive.caseBattery.percentage)
        assertTrue(afterLive.caseBattery.isCharging)
        assertTrue(afterLive.caseBattery.isLive)
        assertEquals(2000L, afterLive.caseBattery.lastUpdatedAt)

        val undockedReading = RedmiBudsProtocol.TelemetryReading(
            left = EarbudBattery(percentage = 80, isCharging = false),
            right = EarbudBattery(percentage = 81, isCharging = false),
            caseSlot = RedmiBudsProtocol.BatterySlot.Disconnected,
        )
        val afterUndocked = EpochPolicy.applyTelemetryToSnapshot(
            base = afterLive,
            reading = undockedReading,
            fallbackCasePct = 50,
            fallbackCaseUpdatedAt = 1000L,
            nowSecs = 3000L,
        )
        assertEquals(65, afterUndocked.caseBattery.percentage)
        assertFalse(afterUndocked.caseBattery.isCharging)
        assertFalse(afterUndocked.caseBattery.isLive)
        assertEquals(2000L, afterUndocked.caseBattery.lastUpdatedAt)

        val afterUndockedFallback = EpochPolicy.applyTelemetryToSnapshot(
            base = base,
            reading = undockedReading,
            fallbackCasePct = 42,
            fallbackCaseUpdatedAt = 1234L,
            nowSecs = 3000L,
        )
        assertEquals(42, afterUndockedFallback.caseBattery.percentage)
        assertFalse(afterUndockedFallback.caseBattery.isLive)
        assertEquals(1234L, afterUndockedFallback.caseBattery.lastUpdatedAt)
    }

    @Test
    fun resolveIsDarkThemeSupportsEnumAndWire() {
        assertTrue(EpochPolicy.resolveIsDarkTheme(ThemeMode.DARK, false))
        assertFalse(EpochPolicy.resolveIsDarkTheme(ThemeMode.LIGHT, true))
        assertTrue(EpochPolicy.resolveIsDarkTheme(ThemeMode.SYSTEM, true))
        assertFalse(EpochPolicy.resolveIsDarkTheme(ThemeMode.SYSTEM, false))

        assertTrue(EpochPolicy.resolveIsDarkTheme("dark", false))
        assertFalse(EpochPolicy.resolveIsDarkTheme("light", true))
        assertTrue(EpochPolicy.resolveIsDarkTheme("system", true))
        assertFalse(EpochPolicy.resolveIsDarkTheme(null, false))
    }

    @Test
    fun formatTileSubtitleCoversAllStates() {
        assertEquals(
            "Bluetooth off",
            EpochPolicy.formatTileSubtitle(DeviceSnapshot.disconnected(DisconnectedReason.BLUETOOTH_OFF, null, null)),
        )
        assertEquals(
            "Permission needed",
            EpochPolicy.formatTileSubtitle(DeviceSnapshot.disconnected(DisconnectedReason.PERMISSION_REQUIRED, null, null)),
        )
        assertEquals(
            "Not paired",
            EpochPolicy.formatTileSubtitle(DeviceSnapshot.disconnected(DisconnectedReason.NOT_PAIRED, null, null)),
        )
        assertEquals(
            "Disconnected",
            EpochPolicy.formatTileSubtitle(DeviceSnapshot.disconnected(DisconnectedReason.WAITING, null, null)),
        )

        val connectedBase = DeviceSnapshot(
            status = ConnectionStatus.CONNECTED,
            reason = null,
            left = EarbudBattery(90, false),
            right = EarbudBattery(80, true),
            caseBattery = CaseBattery(null, false, false, null),
            lowLatency = LowLatencyState(enabled = true, pending = false),
        )
        assertEquals("L 90% · R 80% ⚡", EpochPolicy.formatTileSubtitle(connectedBase))
        assertEquals("Updating…", EpochPolicy.formatTileSubtitle(connectedBase.copy(lowLatency = LowLatencyState(true, true))))
        assertEquals("L 90%", EpochPolicy.formatTileSubtitle(connectedBase.copy(right = null)))
        assertEquals("R 80% ⚡", EpochPolicy.formatTileSubtitle(connectedBase.copy(left = null)))
        assertEquals("On", EpochPolicy.formatTileSubtitle(connectedBase.copy(left = null, right = null)))
        assertEquals(
            "Off",
            EpochPolicy.formatTileSubtitle(connectedBase.copy(left = null, right = null, lowLatency = LowLatencyState(false, false))),
        )
        assertEquals(
            "Connected",
            EpochPolicy.formatTileSubtitle(connectedBase.copy(left = null, right = null, lowLatency = LowLatencyState(null, false))),
        )
    }

    @Test
    fun formatRelativeTimeMatchesReferenceSemantics() {
        val baseSecs = 1_700_000_000L
        val baseMs = baseSecs * 1000L

        assertEquals("just now", EpochPolicy.formatRelativeTime(baseSecs, baseMs))
        assertEquals("just now", EpochPolicy.formatRelativeTime(baseSecs + 100L, baseMs)) // future clamped to 0
        assertEquals("just now", EpochPolicy.formatRelativeTime(baseSecs, baseMs + 59_000L))
        assertEquals("1 minute ago", EpochPolicy.formatRelativeTime(baseSecs, baseMs + 60_000L))
        assertEquals("2 minutes ago", EpochPolicy.formatRelativeTime(baseSecs, baseMs + 120_000L))
        assertEquals("1 hour ago", EpochPolicy.formatRelativeTime(baseSecs, baseMs + 3_600_000L))
        assertEquals("3 hours ago", EpochPolicy.formatRelativeTime(baseSecs, baseMs + 3 * 3_600_000L))
        assertEquals("1 day ago", EpochPolicy.formatRelativeTime(baseSecs, baseMs + 86_400_000L))
        assertEquals("5 days ago", EpochPolicy.formatRelativeTime(baseSecs, baseMs + 5 * 86_400_000L))
        assertEquals("1 month ago", EpochPolicy.formatRelativeTime(baseSecs, baseMs + 2_592_000_000L))
        assertEquals("4 months ago", EpochPolicy.formatRelativeTime(baseSecs, baseMs + 4 * 2_592_000_000L))
        assertEquals("1 year ago", EpochPolicy.formatRelativeTime(baseSecs, baseMs + 31_536_000_000L))
        assertEquals("2 years ago", EpochPolicy.formatRelativeTime(baseSecs, baseMs + 2 * 31_536_000_000L))
    }

    @Test
    fun surfaceChangeKeyIgnoresLiveCaseTimestampTicksButDetectsRealChanges() {
        val base = DeviceSnapshot(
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

        // 5-second live case timestamp tick produces an identical surface key
        val afterLiveTick = base.copy(
            caseBattery = base.caseBattery.copy(lastUpdatedAt = 1_700_000_005L),
        )
        assertEquals(base.toSurfaceChangeKey(), afterLiveTick.toSurfaceChangeKey())

        // Any meaningful change produces a distinct surface key
        assertNotEquals(
            base.toSurfaceChangeKey(),
            base.copy(left = EarbudBattery(percentage = 84, isCharging = false)).toSurfaceChangeKey(),
        )
        assertNotEquals(
            base.toSurfaceChangeKey(),
            base.copy(right = EarbudBattery(percentage = 90, isCharging = false)).toSurfaceChangeKey(),
        )
        assertNotEquals(
            base.toSurfaceChangeKey(),
            base.copy(caseBattery = base.caseBattery.copy(percentage = 69)).toSurfaceChangeKey(),
        )
        assertNotEquals(
            base.toSurfaceChangeKey(),
            base.copy(caseBattery = base.caseBattery.copy(isCharging = true)).toSurfaceChangeKey(),
        )
        assertNotEquals(
            base.toSurfaceChangeKey(),
            base.copy(caseBattery = base.caseBattery.copy(isLive = false)).toSurfaceChangeKey(),
        )
        assertNotEquals(
            base.toSurfaceChangeKey(),
            base.copy(status = ConnectionStatus.DISCONNECTED, reason = DisconnectedReason.WAITING)
                .toSurfaceChangeKey(),
        )
        assertNotEquals(
            base.toSurfaceChangeKey(),
            base.copy(lowLatency = LowLatencyState(enabled = false, pending = false))
                .toSurfaceChangeKey(),
        )
        assertNotEquals(
            base.toSurfaceChangeKey(),
            base.copy(lowLatency = LowLatencyState(enabled = true, pending = true))
                .toSurfaceChangeKey(),
        )

        // Non-live (stale) case timestamp changes ARE preserved in the key
        val staleA = base.copy(caseBattery = base.caseBattery.copy(isLive = false, lastUpdatedAt = 1000L))
        val staleB = base.copy(caseBattery = base.caseBattery.copy(isLive = false, lastUpdatedAt = 2000L))
        assertNotEquals(staleA.toSurfaceChangeKey(), staleB.toSurfaceChangeKey())
    }
}
