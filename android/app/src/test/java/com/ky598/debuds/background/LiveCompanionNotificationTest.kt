package com.ky598.debuds.background

import com.ky598.debuds.protocol.CaseBattery
import com.ky598.debuds.protocol.ConnectionStatus
import com.ky598.debuds.protocol.DeviceSnapshot
import com.ky598.debuds.protocol.DisconnectedReason
import com.ky598.debuds.protocol.EarbudBattery
import com.ky598.debuds.protocol.LowLatencyState
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class LiveCompanionNotificationTest {
    @Test
    fun formatNotificationSummaryFormatsConnectedWithChargingAndCenteredCase() {
        val snapshot = DeviceSnapshot(
            status = ConnectionStatus.CONNECTED,
            reason = null,
            left = EarbudBattery(percentage = 90, isCharging = false),
            right = EarbudBattery(percentage = 85, isCharging = true),
            caseBattery = CaseBattery(
                percentage = 70,
                isCharging = true,
                isLive = true,
                lastUpdatedAt = 1_700_000_000L,
            ),
            lowLatency = LowLatencyState(enabled = true, pending = false),
        )

        assertEquals(
            "L 90% · C 70%⚡ · R 85%⚡",
            LiveCompanionNotification.formatNotificationSummary(snapshot),
        )
    }

    @Test
    fun formatNotificationSummaryUsesPlaceholdersForMissingReadingsAndStaleCaseNotCharging() {
        val snapshot = DeviceSnapshot(
            status = ConnectionStatus.CONNECTED,
            reason = null,
            left = null,
            right = EarbudBattery(percentage = 60, isCharging = false),
            caseBattery = CaseBattery(
                percentage = 50,
                isCharging = true,
                isLive = false,
                lastUpdatedAt = 1_700_000_000L,
            ),
            lowLatency = LowLatencyState(enabled = false, pending = false),
        )

        assertEquals(
            "L — · C 50% · R 60%",
            LiveCompanionNotification.formatNotificationSummary(snapshot),
        )
    }

    @Test
    fun formatNotificationSummaryHandlesConnectingAndDisconnected() {
        val connecting = DeviceSnapshot(
            status = ConnectionStatus.CONNECTING,
            reason = null,
            left = null,
            right = null,
            caseBattery = CaseBattery(null, isCharging = false, isLive = false, lastUpdatedAt = null),
            lowLatency = LowLatencyState(enabled = null, pending = false),
        )
        val disconnected = DeviceSnapshot.disconnected(
            reason = DisconnectedReason.WAITING,
            lastCasePct = 64,
            lastCaseUpdatedAt = 1_700_000_000L,
        )

        assertEquals("Connecting…", LiveCompanionNotification.formatNotificationSummary(connecting))
        assertEquals("Disconnected", LiveCompanionNotification.formatNotificationSummary(disconnected))
    }

    @Test
    fun formatLowLatencyActionLabelReflectsState() {
        val base = DeviceSnapshot(
            status = ConnectionStatus.CONNECTED,
            reason = null,
            left = EarbudBattery(80, false),
            right = EarbudBattery(80, false),
            caseBattery = CaseBattery(60, isCharging = false, isLive = true, lastUpdatedAt = 100L),
            lowLatency = LowLatencyState(enabled = false, pending = false),
        )

        assertEquals("Low Latency: Off", LiveCompanionNotification.formatLowLatencyActionLabel(base))
        assertEquals(
            "Low Latency: On",
            LiveCompanionNotification.formatLowLatencyActionLabel(
                base.copy(lowLatency = LowLatencyState(enabled = true, pending = false)),
            ),
        )
        assertEquals(
            "Low Latency: Updating…",
            LiveCompanionNotification.formatLowLatencyActionLabel(
                base.copy(lowLatency = LowLatencyState(enabled = true, pending = true)),
            ),
        )
    }

    @Test
    fun notificationRenderKeyIgnoresLastUpdatedAtAndDetectsRealChanges() {
        val base = DeviceSnapshot(
            status = ConnectionStatus.CONNECTED,
            reason = null,
            left = EarbudBattery(90, false),
            right = EarbudBattery(85, false),
            caseBattery = CaseBattery(70, isCharging = false, isLive = true, lastUpdatedAt = 1000L),
            lowLatency = LowLatencyState(enabled = false, pending = false),
        )
        val cache = NotificationRenderCache()

        assertTrue(cache.shouldNotify(NotificationRenderKey.from(base)))
        // Same state with newer lastUpdatedAt should be deduplicated.
        val newerTimestamp = base.copy(
            caseBattery = base.caseBattery.copy(lastUpdatedAt = 2000L),
        )
        assertFalse(cache.shouldNotify(NotificationRenderKey.from(newerTimestamp)))

        // Changing low latency pending or battery percentage triggers a notify.
        val pendingChange = newerTimestamp.copy(
            lowLatency = LowLatencyState(enabled = false, pending = true),
        )
        assertTrue(cache.shouldNotify(NotificationRenderKey.from(pendingChange)))
        assertFalse(cache.shouldNotify(NotificationRenderKey.from(pendingChange)))

        val batteryChange = pendingChange.copy(left = EarbudBattery(89, false))
        assertTrue(cache.shouldNotify(NotificationRenderKey.from(batteryChange)))

        cache.clear()
        assertTrue(cache.shouldNotify(NotificationRenderKey.from(batteryChange)))
    }
}
