package com.ky598.debuds.bluetooth

import com.ky598.debuds.protocol.ConnectStrategy
import java.util.Locale

/**
 * Pure JVM-testable planner for ordering RFCOMM connection strategies.
 */
object ConnectStrategyPlanner {
    const val KIND_CHANNEL_6_SECURE = "channel_6_secure"
    const val KIND_CHANNEL_6_INSECURE = "channel_6_insecure"
    const val KIND_UUID_SECURE = "uuid_secure"
    const val KIND_UUID_INSECURE = "uuid_insecure"
    const val KIND_SPP_SECURE = "spp_secure"
    const val KIND_SPP_INSECURE = "spp_insecure"

    private const val BLUETOOTH_BASE_UUID_SUFFIX = "-0000-1000-8000-00805f9b34fb"

    private val EXCLUDED_FULL_UUIDS: Set<String> = setOf(
        "df21fe2c-2515-4fdb-8886-f12c4d67927c", // Google Fast Pair Event Stream (RFCOMM channel 5)
    )

    private val EXCLUDED_STANDARD_SHORT_UUIDS: Set<String> = setOf(
        "00001101", // SPP (added explicitly)
        "00001108", // Headset
        "0000110a", // AudioSource
        "0000110b", // AudioSink (A2DP)
        "0000110c", // A/V RemoteControlTarget
        "0000110d", // AdvancedAudioDistribution
        "0000110e", // A/V RemoteControl
        "0000110f", // A/V RemoteControlController
        "00001112", // HeadsetAudioGateway
        "00001115", // PANU
        "00001116", // NAP
        "00001117", // GN
        "0000111e", // Handsfree
        "0000111f", // HandsfreeAudioGateway
        "00001124", // HID
        "0000112e", // PBAP PCE
        "0000112f", // PBAP PSE
        "00001130", // PBAP
        "00001131", // HeadsetHS
        "00001132", // MAP MAS
        "00001133", // MAP MNS
        "00001134", // MAP
        "00001200", // PnPInformation
        "00001800", // Generic Access
        "00001801", // Generic Attribute
    )

    fun plan(
        deviceUuids: Collection<String>?,
        preferred: ConnectStrategy? = null,
    ): List<ConnectStrategy> {
        val base = ArrayList<ConnectStrategy>()
        base.add(ConnectStrategy(KIND_CHANNEL_6_SECURE))
        base.add(ConnectStrategy(KIND_CHANNEL_6_INSECURE))

        if (deviceUuids != null) {
            val seenUuids = HashSet<String>()
            for (uuidString in deviceUuids) {
                val trimmed = uuidString.trim()
                if (trimmed.isEmpty()) continue
                val lower = trimmed.lowercase(Locale.ROOT)
                if (EXCLUDED_FULL_UUIDS.contains(lower)) {
                    continue
                }
                if (lower.endsWith(BLUETOOTH_BASE_UUID_SUFFIX) && lower.length >= 8) {
                    val shortPrefix = lower.substring(0, 8)
                    if (EXCLUDED_STANDARD_SHORT_UUIDS.contains(shortPrefix)) {
                        continue
                    }
                }
                if (seenUuids.add(lower)) {
                    base.add(ConnectStrategy(KIND_UUID_SECURE, trimmed))
                    base.add(ConnectStrategy(KIND_UUID_INSECURE, trimmed))
                }
            }
        }

        base.add(ConnectStrategy(KIND_SPP_SECURE))
        base.add(ConnectStrategy(KIND_SPP_INSECURE))

        if (preferred == null) {
            return base
        }
        val preferredKey = preferred.key()
        val matchIdx = base.indexOfFirst { it.key().equals(preferredKey, ignoreCase = true) }
        if (matchIdx <= 0) {
            return base
        }
        val ordered = ArrayList<ConnectStrategy>(base.size)
        ordered.add(base[matchIdx])
        for (i in base.indices) {
            if (i != matchIdx) {
                ordered.add(base[i])
            }
        }
        return ordered
    }
}
