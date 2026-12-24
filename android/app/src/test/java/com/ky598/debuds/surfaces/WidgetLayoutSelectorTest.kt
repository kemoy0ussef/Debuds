package com.ky598.debuds.surfaces

import org.junit.Assert.assertEquals
import org.junit.Test

class WidgetLayoutSelectorTest {
    @Test
    fun compactBatteryBreakpoints() {
        assertEquals(CompactBatteryLayout.NARROW, WidgetLayoutSelector.selectCompactBattery(120))
        assertEquals(CompactBatteryLayout.NARROW, WidgetLayoutSelector.selectCompactBattery(259))
        assertEquals(CompactBatteryLayout.WIDE, WidgetLayoutSelector.selectCompactBattery(260))
        assertEquals(CompactBatteryLayout.WIDE, WidgetLayoutSelector.selectCompactBattery(320))
    }

    @Test
    fun fullCompanionBreakpoints() {
        assertEquals(FullCompanionLayout.COMPACT, WidgetLayoutSelector.selectFullCompanion(60))
        assertEquals(FullCompanionLayout.COMPACT, WidgetLayoutSelector.selectFullCompanion(159))
        assertEquals(FullCompanionLayout.NORMAL, WidgetLayoutSelector.selectFullCompanion(160))
        assertEquals(FullCompanionLayout.NORMAL, WidgetLayoutSelector.selectFullCompanion(229))
        assertEquals(FullCompanionLayout.TALL, WidgetLayoutSelector.selectFullCompanion(230))
        assertEquals(FullCompanionLayout.TALL, WidgetLayoutSelector.selectFullCompanion(300))
    }

    @Test
    fun squareBatteryBreakpoints() {
        assertEquals(SquareBatteryLayout.COMPACT_NARROW, WidgetLayoutSelector.selectSquareBattery(80))
        assertEquals(SquareBatteryLayout.COMPACT_NARROW, WidgetLayoutSelector.selectSquareBattery(154))
        assertEquals(SquareBatteryLayout.NORMAL, WidgetLayoutSelector.selectSquareBattery(155))
        assertEquals(SquareBatteryLayout.NORMAL, WidgetLayoutSelector.selectSquareBattery(200))

        assertEquals(SquareBatteryLayout.COMPACT_NARROW, WidgetLayoutSelector.selectSquareBattery(150, 123))
        assertEquals(SquareBatteryLayout.COMPACT_NARROW, WidgetLayoutSelector.selectSquareBattery(199, 154))
        assertEquals(SquareBatteryLayout.COMPACT_WIDE, WidgetLayoutSelector.selectSquareBattery(200, 123))
        assertEquals(SquareBatteryLayout.COMPACT_WIDE, WidgetLayoutSelector.selectSquareBattery(373, 123))
        assertEquals(SquareBatteryLayout.NORMAL, WidgetLayoutSelector.selectSquareBattery(373, 155))
        assertEquals(SquareBatteryLayout.NORMAL, WidgetLayoutSelector.selectSquareBattery(150, 155))
    }

    @Test
    fun lowLatencyButtonBreakpoints() {
        assertEquals(LowLatencyButtonLayout.COMPACT, WidgetLayoutSelector.selectLowLatencyButton(50))
        assertEquals(LowLatencyButtonLayout.COMPACT, WidgetLayoutSelector.selectLowLatencyButton(109))
        assertEquals(LowLatencyButtonLayout.WIDE, WidgetLayoutSelector.selectLowLatencyButton(110))
        assertEquals(LowLatencyButtonLayout.WIDE, WidgetLayoutSelector.selectLowLatencyButton(220))
    }
}
