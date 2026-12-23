package com.ky598.debuds.ui

import com.ky598.debuds.protocol.CaseBattery
import com.ky598.debuds.protocol.EpochPolicy

const val LOW_BATTERY_THRESHOLD: Int = 20

enum class BatteryTileTone {
    CHARGING,
    LOW,
    NORMAL,
    MUTED,
}

fun classifyBatteryTileTone(
    percentage: Int?,
    isCharging: Boolean,
    isLive: Boolean,
): BatteryTileTone {
    if (isLive && isCharging) {
        return BatteryTileTone.CHARGING
    }
    if (percentage != null && percentage <= LOW_BATTERY_THRESHOLD) {
        return BatteryTileTone.LOW
    }
    return if (isLive) BatteryTileTone.NORMAL else BatteryTileTone.MUTED
}

fun formatCaseCaption(
    caseBattery: CaseBattery,
    nowMs: Long,
    lastKnownLabel: String = "Last known",
): String? {
    if (caseBattery.isLive || caseBattery.percentage == null) {
        return null
    }
    val updatedAt = caseBattery.lastUpdatedAt ?: return lastKnownLabel
    return "$lastKnownLabel · ${EpochPolicy.formatRelativeTime(updatedAt, nowMs)}"
}
