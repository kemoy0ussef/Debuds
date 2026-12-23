package com.ky598.debuds.surfaces

import org.junit.Assert.assertEquals
import org.junit.Test

class WidgetLayoutSelectorTest {
    @Test
    fun compactBatteryBreakpoints() {
        assertEquals(CompactBatteryLayout.NARROW, WidgetLayoutSelector.selectCompactBattery(120))
        assertEquals(CompactBatteryLayout.NARROW, WidgetLayoutSelector.selectCompactBattery(229))
        assertEquals(CompactBatteryLayout.WIDE, WidgetLayoutSelector.selectCompactBattery(230))
        assertEquals(CompactBatteryLayout.WIDE, WidgetLayoutSelector.selectCompactBattery(320))
    }

    @Test
    fun fullCompanionBreakpoints() {
        assertEquals(FullCompanionLayout.COMPACT, WidgetLayoutSelector.selectFullCompanion(60))
        assertEquals(FullCompanionLayout.COMPACT, WidgetLayoutSelector.selectFullCompanion(114))
        assertEquals(FullCompanionLayout.NORMAL, WidgetLayoutSelector.selectFullCompanion(115))
        assertEquals(FullCompanionLayout.NORMAL, WidgetLayoutSelector.selectFullCompanion(214))
        assertEquals(FullCompanionLayout.TALL, WidgetLayoutSelector.selectFullCompanion(215))
        assertEquals(FullCompanionLayout.TALL, WidgetLayoutSelector.selectFullCompanion(300))
    }

    @Test
    fun squareBatteryBreakpoints() {
        assertEquals(SquareBatteryLayout.COMPACT, WidgetLayoutSelector.selectSquareBattery(80))
        assertEquals(SquareBatteryLayout.COMPACT, WidgetLayoutSelector.selectSquareBattery(114))
        assertEquals(SquareBatteryLayout.NORMAL, WidgetLayoutSelector.selectSquareBattery(115))
        assertEquals(SquareBatteryLayout.NORMAL, WidgetLayoutSelector.selectSquareBattery(200))
    }

    @Test
    fun lowLatencyButtonBreakpoints() {
        assertEquals(LowLatencyButtonLayout.COMPACT, WidgetLayoutSelector.selectLowLatencyButton(50))
        assertEquals(LowLatencyButtonLayout.COMPACT, WidgetLayoutSelector.selectLowLatencyButton(109))
        assertEquals(LowLatencyButtonLayout.WIDE, WidgetLayoutSelector.selectLowLatencyButton(110))
        assertEquals(LowLatencyButtonLayout.WIDE, WidgetLayoutSelector.selectLowLatencyButton(220))
    }
}
