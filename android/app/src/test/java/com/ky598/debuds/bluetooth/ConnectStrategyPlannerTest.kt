package com.ky598.debuds.bluetooth

import com.ky598.debuds.protocol.ConnectStrategy
import org.junit.Assert.assertEquals
import org.junit.Test

class ConnectStrategyPlannerTest {
    @Test
    fun defaultOrderingWithoutUuids() {
        val result = ConnectStrategyPlanner.plan(deviceUuids = null, preferred = null)
        assertEquals(
            listOf(
                ConnectStrategy(ConnectStrategyPlanner.KIND_CHANNEL_6_SECURE),
                ConnectStrategy(ConnectStrategyPlanner.KIND_CHANNEL_6_INSECURE),
                ConnectStrategy(ConnectStrategyPlanner.KIND_SPP_SECURE),
                ConnectStrategy(ConnectStrategyPlanner.KIND_SPP_INSECURE),
            ),
            result,
        )
    }

    @Test
    fun filtersStandardBluetoothUuidsAndIncludesVendorUuids() {
        val vendorA = "0000fd2d-0000-1000-8000-00805f9b34fb"
        val vendorB = "a1b2c3d4-1234-5678-9abc-def012345678"
        val uuids = listOf(
            "0000110b-0000-1000-8000-00805f9b34fb", // A2DP AudioSink (excluded)
            "0000111e-0000-1000-8000-00805f9b34fb", // Handsfree (excluded)
            "00001101-0000-1000-8000-00805F9B34FB", // SPP (excluded; added explicitly)
            "00001800-0000-1000-8000-00805f9b34fb", // Generic Access (excluded)
            vendorA,
            vendorB,
        )

        val result = ConnectStrategyPlanner.plan(deviceUuids = uuids, preferred = null)
        assertEquals(
            listOf(
                ConnectStrategy(ConnectStrategyPlanner.KIND_CHANNEL_6_SECURE),
                ConnectStrategy(ConnectStrategyPlanner.KIND_CHANNEL_6_INSECURE),
                ConnectStrategy(ConnectStrategyPlanner.KIND_UUID_SECURE, vendorA),
                ConnectStrategy(ConnectStrategyPlanner.KIND_UUID_INSECURE, vendorA),
                ConnectStrategy(ConnectStrategyPlanner.KIND_UUID_SECURE, vendorB),
                ConnectStrategy(ConnectStrategyPlanner.KIND_UUID_INSECURE, vendorB),
                ConnectStrategy(ConnectStrategyPlanner.KIND_SPP_SECURE),
                ConnectStrategy(ConnectStrategyPlanner.KIND_SPP_INSECURE),
            ),
            result,
        )
    }

    @Test
    fun deduplicatesVendorUuidsCaseInsensitively() {
        val uuids = listOf(
            "A1B2C3D4-1234-5678-9ABC-DEF012345678",
            "a1b2c3d4-1234-5678-9abc-def012345678",
            "  ",
        )

        val result = ConnectStrategyPlanner.plan(deviceUuids = uuids, preferred = null)
        assertEquals(6, result.size)
        assertEquals(
            ConnectStrategy(ConnectStrategyPlanner.KIND_UUID_SECURE, "A1B2C3D4-1234-5678-9ABC-DEF012345678"),
            result[2],
        )
        assertEquals(
            ConnectStrategy(ConnectStrategyPlanner.KIND_UUID_INSECURE, "A1B2C3D4-1234-5678-9ABC-DEF012345678"),
            result[3],
        )
    }

    @Test
    fun promotesPreferredStrategyToFront() {
        val vendor = "a1b2c3d4-1234-5678-9abc-def012345678"
        val preferred = ConnectStrategy(ConnectStrategyPlanner.KIND_UUID_INSECURE, vendor)

        val result = ConnectStrategyPlanner.plan(deviceUuids = listOf(vendor), preferred = preferred)
        assertEquals(preferred, result.first())
        assertEquals(6, result.size)
        assertEquals(ConnectStrategy(ConnectStrategyPlanner.KIND_CHANNEL_6_SECURE), result[1])
        assertEquals(ConnectStrategy(ConnectStrategyPlanner.KIND_CHANNEL_6_INSECURE), result[2])
        assertEquals(ConnectStrategy(ConnectStrategyPlanner.KIND_UUID_SECURE, vendor), result[3])
        assertEquals(ConnectStrategy(ConnectStrategyPlanner.KIND_SPP_SECURE), result[4])
        assertEquals(ConnectStrategy(ConnectStrategyPlanner.KIND_SPP_INSECURE), result[5])
    }

    @Test
    fun ignoresUnknownPreferredStrategy() {
        val preferred = ConnectStrategy(ConnectStrategyPlanner.KIND_UUID_SECURE, "deadbeef-0000-0000-0000-000000000000")
        val result = ConnectStrategyPlanner.plan(deviceUuids = emptyList(), preferred = preferred)
        assertEquals(
            listOf(
                ConnectStrategy(ConnectStrategyPlanner.KIND_CHANNEL_6_SECURE),
                ConnectStrategy(ConnectStrategyPlanner.KIND_CHANNEL_6_INSECURE),
                ConnectStrategy(ConnectStrategyPlanner.KIND_SPP_SECURE),
                ConnectStrategy(ConnectStrategyPlanner.KIND_SPP_INSECURE),
            ),
            result,
        )
    }

    @Test
    fun excludesGoogleFastPairEventStreamUuidInAnyCase() {
        val uuids = listOf(
            "df21fe2c-2515-4fdb-8886-f12c4d67927c",
            "DF21FE2C-2515-4FDB-8886-F12C4D67927C",
            "a1b2c3d4-1234-5678-9abc-def012345678",
        )

        val result = ConnectStrategyPlanner.plan(deviceUuids = uuids, preferred = null)
        assertEquals(
            listOf(
                ConnectStrategy(ConnectStrategyPlanner.KIND_CHANNEL_6_SECURE),
                ConnectStrategy(ConnectStrategyPlanner.KIND_CHANNEL_6_INSECURE),
                ConnectStrategy(ConnectStrategyPlanner.KIND_UUID_SECURE, "a1b2c3d4-1234-5678-9abc-def012345678"),
                ConnectStrategy(ConnectStrategyPlanner.KIND_UUID_INSECURE, "a1b2c3d4-1234-5678-9abc-def012345678"),
                ConnectStrategy(ConnectStrategyPlanner.KIND_SPP_SECURE),
                ConnectStrategy(ConnectStrategyPlanner.KIND_SPP_INSECURE),
            ),
            result,
        )
    }
}
