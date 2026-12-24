package com.ky598.debuds.surfaces

enum class CompactBatteryLayout {
    NARROW,
    WIDE,
}

enum class FullCompanionLayout {
    COMPACT,
    NORMAL,
    TALL,
}

enum class SquareBatteryLayout {
    COMPACT_NARROW,
    COMPACT_WIDE,
    NORMAL,
}

enum class LowLatencyButtonLayout {
    COMPACT,
    WIDE,
}

/**
 * Pure JVM-testable layout breakpoint selector for Debuds home-screen widgets.
 */
object WidgetLayoutSelector {
    const val COMPACT_WIDE_THRESHOLD_DP: Int = 260
    const val LOW_LATENCY_WIDE_THRESHOLD_DP: Int = 110
    const val SQUARE_TWO_ROW_THRESHOLD_DP: Int = 155
    const val SQUARE_COMPACT_WIDE_THRESHOLD_DP: Int = 200
    const val COMPANION_TWO_ROW_THRESHOLD_DP: Int = 160
    const val COMPANION_TALL_THRESHOLD_DP: Int = 230

    fun selectCompactBattery(widthDp: Int): CompactBatteryLayout {
        return if (widthDp >= COMPACT_WIDE_THRESHOLD_DP) {
            CompactBatteryLayout.WIDE
        } else {
            CompactBatteryLayout.NARROW
        }
    }

    fun selectFullCompanion(heightDp: Int): FullCompanionLayout {
        return when {
            heightDp < COMPANION_TWO_ROW_THRESHOLD_DP -> FullCompanionLayout.COMPACT
            heightDp >= COMPANION_TALL_THRESHOLD_DP -> FullCompanionLayout.TALL
            else -> FullCompanionLayout.NORMAL
        }
    }

    fun selectSquareBattery(heightDp: Int): SquareBatteryLayout {
        return selectSquareBattery(widthDp = 0, heightDp = heightDp)
    }

    fun selectSquareBattery(widthDp: Int, heightDp: Int): SquareBatteryLayout {
        return when {
            heightDp >= SQUARE_TWO_ROW_THRESHOLD_DP -> SquareBatteryLayout.NORMAL
            widthDp >= SQUARE_COMPACT_WIDE_THRESHOLD_DP -> SquareBatteryLayout.COMPACT_WIDE
            else -> SquareBatteryLayout.COMPACT_NARROW
        }
    }

    fun selectLowLatencyButton(widthDp: Int): LowLatencyButtonLayout {
        return if (widthDp >= LOW_LATENCY_WIDE_THRESHOLD_DP) {
            LowLatencyButtonLayout.WIDE
        } else {
            LowLatencyButtonLayout.COMPACT
        }
    }
}
