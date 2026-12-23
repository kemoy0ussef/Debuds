package com.ky598.debuds.protocol

import org.json.JSONObject
import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import java.io.File

class ProtocolVectorsTest {
    private val vectors: JSONObject by lazy {
        val candidates = listOf(
            File("../../protocol-vectors/vectors.json"),
            File("../protocol-vectors/vectors.json"),
            File("protocol-vectors/vectors.json"),
        )
        val file = candidates.firstOrNull { it.exists() }
            ?: error("Could not locate protocol-vectors/vectors.json from ${File(".").absolutePath}")
        JSONObject(file.readText(Charsets.UTF_8))
    }

    private fun hexToBytes(hex: String): ByteArray {
        val clean = hex.replace("\\s+".toRegex(), "")
        require(clean.length % 2 == 0) { "Odd hex length: $clean" }
        return ByteArray(clean.length / 2) { i ->
            clean.substring(i * 2, i * 2 + 2).toInt(16).toByte()
        }
    }

    private fun hexToByte(hex: String): Int = hex.trim().toInt(16) and 0xFF

    private fun assertSlotMatches(expected: JSONObject, actual: RedmiBudsProtocol.BatterySlot) {
        if (expected.getBoolean("connected")) {
            assertTrue("Expected Connected slot, got $actual", actual is RedmiBudsProtocol.BatterySlot.Connected)
            val battery = (actual as RedmiBudsProtocol.BatterySlot.Connected).battery
            assertEquals(expected.getInt("percentage"), battery.percentage)
            assertEquals(expected.getBoolean("is_charging"), battery.isCharging)
        } else {
            assertEquals(RedmiBudsProtocol.BatterySlot.Disconnected, actual)
        }
    }

    private fun assertBudMatches(expected: JSONObject, actual: EarbudBattery?) {
        if (expected.getBoolean("connected")) {
            assertNotNull("Expected earbud battery", actual)
            assertEquals(expected.getInt("percentage"), actual!!.percentage)
            assertEquals(expected.getBoolean("is_charging"), actual.isCharging)
        } else {
            assertNull(actual)
        }
    }

    @Test
    fun matchesHandshakeAndBatteryRequestVectors() {
        assertArrayEquals(
            hexToBytes(vectors.getString("handshake_request")),
            RedmiBudsProtocol.HANDSHAKE_REQUEST,
        )
        assertArrayEquals(
            hexToBytes(vectors.getString("battery_request")),
            RedmiBudsProtocol.BATTERY_REQUEST,
        )
    }

    @Test
    fun decodesSpecHandshakeAckVector() {
        val decoder = RedmiBudsProtocol.FrameDecoder()
        val frames = decoder.push(hexToBytes(vectors.getString("handshake_ack_spec")))
        assertEquals(1, frames.size)
        assertTrue(RedmiBudsProtocol.isHandshakeAck(frames[0]))
        assertEquals(
            RedmiBudsProtocol.HandshakeFrame.Ack,
            RedmiBudsProtocol.classifyHandshakeFrame(frames[0]),
        )
    }

    @Test
    fun validatesRelaxedAndNegativeHandshakeAckVectors() {
        val cases = vectors.getJSONArray("handshake_ack_relaxed")
        for (i in 0 until cases.length()) {
            val c = cases.getJSONObject(i)
            val name = c.getString("name")
            val frame = RedmiBudsProtocol.Frame(
                dir = hexToByte(c.getString("dir")),
                sub = hexToByte(c.getString("sub")),
                payload = hexToBytes(c.getString("payload")),
            )
            val expectedAck = c.getBoolean("expected_ack")
            assertEquals("Case '$name' isHandshakeAck", expectedAck, RedmiBudsProtocol.isHandshakeAck(frame))
            assertEquals(
                "Case '$name' classifyHandshakeFrame",
                if (expectedAck) RedmiBudsProtocol.HandshakeFrame.Ack else null,
                RedmiBudsProtocol.classifyHandshakeFrame(frame),
            )
        }
    }

    @Test
    fun decodesSpec62ByteTelemetryVectorAndFallback() {
        val obj = vectors.getJSONObject("telemetry_spec_62_byte")
        val raw = hexToBytes(obj.getString("hex"))
        assertEquals(62, raw.size)

        val decoder = RedmiBudsProtocol.FrameDecoder()
        val frames = decoder.push(raw)
        assertEquals(1, frames.size)

        val reading = RedmiBudsProtocol.parseBatteryTelemetry(frames[0])
        assertNotNull(reading)
        val expected = obj.getJSONObject("expected")
        assertBudMatches(expected.getJSONObject("left"), reading!!.left)
        assertBudMatches(expected.getJSONObject("right"), reading.right)
        assertSlotMatches(expected.getJSONObject("case"), reading.caseSlot)

        val classified = RedmiBudsProtocol.classifyHandshakeFrame(frames[0])
        assertEquals(RedmiBudsProtocol.HandshakeFrame.Telemetry(reading), classified)
    }

    @Test
    fun tlvParserIgnoresEmbeddedDecoy0407Vector() {
        val obj = vectors.getJSONObject("telemetry_embedded_04_07_decoy")
        val decoder = RedmiBudsProtocol.FrameDecoder()
        val frames = decoder.push(hexToBytes(obj.getString("hex")))
        assertEquals(1, frames.size)

        val reading = RedmiBudsProtocol.parseBatteryTelemetry(frames[0])
        assertNotNull(reading)
        val expected = obj.getJSONObject("expected")
        assertBudMatches(expected.getJSONObject("left"), reading!!.left)
        assertBudMatches(expected.getJSONObject("right"), reading.right)
        assertSlotMatches(expected.getJSONObject("case"), reading.caseSlot)
    }

    @Test
    fun decodesBatteryByteBoundaryCases() {
        val cases = vectors.getJSONArray("battery_byte_cases")
        for (i in 0 until cases.length()) {
            val c = cases.getJSONObject(i)
            val raw = hexToByte(c.getString("raw"))
            val result = RedmiBudsProtocol.decodeBatteryByte(raw)
            when (val status = c.getString("status")) {
                "disconnected" -> assertEquals(RedmiBudsProtocol.BatterySlot.Disconnected, result)
                "invalid" -> assertNull("Expected invalid for 0x${raw.toString(16)}", result)
                "connected" -> {
                    assertTrue(result is RedmiBudsProtocol.BatterySlot.Connected)
                    val battery = (result as RedmiBudsProtocol.BatterySlot.Connected).battery
                    assertEquals(c.getInt("percentage"), battery.percentage)
                    assertEquals(c.getBoolean("is_charging"), battery.isCharging)
                }
                else -> error("Unknown status: $status")
            }
        }
    }

    @Test
    fun encodesLowLatencyCommandsFromVectors() {
        val cases = vectors.getJSONArray("low_latency_commands")
        for (i in 0 until cases.length()) {
            val c = cases.getJSONObject(i)
            val counter = hexToByte(c.getString("counter"))
            val enabled = c.getBoolean("enabled")
            val expected = hexToBytes(c.getString("hex"))
            val actual = RedmiBudsProtocol.encodeLowLatencyCommand(counter, enabled)
            assertArrayEquals("Case '${c.getString("name")}'", expected, actual)
        }
    }

    @Test
    fun validatesLowLatencyAcksFromVectors() {
        val cases = vectors.getJSONArray("low_latency_acks")
        for (i in 0 until cases.length()) {
            val c = cases.getJSONObject(i)
            val frame = RedmiBudsProtocol.Frame(
                dir = hexToByte(c.getString("dir")),
                sub = hexToByte(c.getString("sub")),
                payload = hexToBytes(c.getString("payload")),
            )
            val expectedCounter = hexToByte(c.getString("expected_counter"))
            val expectedResult = if (c.isNull("expected_result")) {
                null
            } else {
                when (c.getString("expected_result")) {
                    "accepted" -> RedmiBudsProtocol.LowLatencyAck.ACCEPTED
                    "rejected" -> RedmiBudsProtocol.LowLatencyAck.REJECTED
                    else -> error("Unknown expected_result")
                }
            }
            assertEquals(
                "Case '${c.getString("name")}'",
                expectedResult,
                RedmiBudsProtocol.parseLowLatencyAck(frame, expectedCounter),
            )
        }
    }

    @Test
    fun handlesOneByteFragmentedStreamCoalescedFramesAndGarbagePrefix() {
        val handshake = hexToBytes(vectors.getString("handshake_ack_spec"))
        val telemetry = hexToBytes(vectors.getJSONObject("telemetry_spec_62_byte").getString("hex"))
        val ack = hexToBytes("FE DC BA 04 F2 00 02 00 91 EF")
        val garbagePrefix = hexToBytes("00 11 FE DC 99")

        val stream = garbagePrefix + handshake + telemetry + ack
        val decoder = RedmiBudsProtocol.FrameDecoder()
        val decoded = ArrayList<RedmiBudsProtocol.Frame>()
        for (b in stream) {
            decoded.addAll(decoder.push(byteArrayOf(b)))
        }

        assertEquals(3, decoded.size)
        assertTrue(RedmiBudsProtocol.isHandshakeAck(decoded[0]))
        assertNotNull(RedmiBudsProtocol.parseBatteryTelemetry(decoded[1]))
        assertEquals(
            RedmiBudsProtocol.LowLatencyAck.ACCEPTED,
            RedmiBudsProtocol.parseLowLatencyAck(decoded[2], 0x91),
        )
    }

    @Test
    fun recoversByOneByteOnBadTrailerAndOversizedLength() {
        val handshake = hexToBytes(vectors.getString("handshake_ack_spec"))

        // Bad trailer where a real preamble begins inside the abandoned frame (tests 1-byte advance vs 3-byte skip)
        val badTrailer = hexToBytes("FE DC BA 04 02 00 01 00 AA")
        // Oversized length followed immediately by a valid frame
        val oversized = hexToBytes("FE DC BA 04 02 FF FF")

        val decoder = RedmiBudsProtocol.FrameDecoder()
        val frames = decoder.push(badTrailer + oversized + handshake)
        assertEquals(1, frames.size)
        assertTrue(RedmiBudsProtocol.isHandshakeAck(frames[0]))

        // Specifically verify 1-byte resync when a valid frame starts at offset + 2
        val overlappingPrefix = byteArrayOf(0xFE.toByte(), 0xDC.toByte())
        val nested = overlappingPrefix + handshake
        val frames2 = decoder.push(nested)
        assertEquals(1, frames2.size)
        assertTrue(RedmiBudsProtocol.isHandshakeAck(frames2[0]))

        // Oversized length whose byte 1-2 start the next preamble: FE FE DC BA ...
        val shiftedOversized = byteArrayOf(
            0xFE.toByte(),
            0xDC.toByte(),
            0xBA.toByte(),
            0x04,
            0x02,
            0xFF.toByte(),
            0xFF.toByte(),
        )
        val decoder3 = RedmiBudsProtocol.FrameDecoder()
        val frames3 = decoder3.push(shiftedOversized + handshake)
        assertEquals(1, frames3.size)
        assertFalse(RedmiBudsProtocol.parseBatteryTelemetry(frames3[0]) != null)
        assertTrue(RedmiBudsProtocol.isHandshakeAck(frames3[0]))
    }

    @Test
    fun preservesTrailingPreamblePrefixAcrossBufferOverflow() {
        val decoder = RedmiBudsProtocol.FrameDecoder()
        val noise = ByteArray(RedmiBudsProtocol.MAX_BUFFER_LEN - 2) { 0x11 }
        val prefix = byteArrayOf(0xFE.toByte(), 0xDC.toByte())
        assertTrue(decoder.push(noise + prefix).isEmpty())

        val handshakeTail = hexToBytes("BA C7 F4 00 05 0B 03 00 07 00 EF")
        val frames = decoder.push(handshakeTail)
        assertEquals(1, frames.size)
        assertTrue(RedmiBudsProtocol.isHandshakeAck(frames[0]))
    }

    @Test
    fun handlesTailKeepTwoPlusMaxMinusOneChunkWithoutOverflow() {
        val decoder = RedmiBudsProtocol.FrameDecoder()
        // Seed decoder with 2 trailing preamble prefix bytes (tailKeep == 2)
        assertTrue(decoder.push(byteArrayOf(0xFE.toByte(), 0xDC.toByte())).isEmpty())

        // Push chunk of size MAX_BUFFER_LEN - 1 ending with a valid handshake ACK
        val handshake = hexToBytes(vectors.getString("handshake_ack_spec"))
        val chunkLen = RedmiBudsProtocol.MAX_BUFFER_LEN - 1
        val chunk = ByteArray(chunkLen) { 0x11 }
        System.arraycopy(handshake, 0, chunk, chunkLen - handshake.size, handshake.size)

        val frames = decoder.push(chunk)
        assertEquals(1, frames.size)
        assertTrue(RedmiBudsProtocol.isHandshakeAck(frames[0]))
    }

    @Test
    fun pushWithExplicitLengthMatchesCopyOfAcrossSplitAndOverflow() {
        val handshake = hexToBytes(vectors.getString("handshake_ack_spec"))
        val telemetry = hexToBytes(vectors.getJSONObject("telemetry_spec_62_byte").getString("hex"))
        val ack = hexToBytes("FE DC BA 04 F2 00 02 00 91 EF")
        val stream = hexToBytes("00 11 FE DC 99") + handshake + telemetry + ack

        // Split-frame verification with a shared reusable buffer containing trailing garbage
        val decoderLen = RedmiBudsProtocol.FrameDecoder()
        val decoderCopy = RedmiBudsProtocol.FrameDecoder()
        val reusable = ByteArray(16)
        val decodedLen = ArrayList<RedmiBudsProtocol.Frame>()
        val decodedCopy = ArrayList<RedmiBudsProtocol.Frame>()

        // Edge cases: zero and negative lengths do nothing
        assertTrue(decoderLen.push(reusable, 0).isEmpty())
        assertTrue(decoderLen.push(reusable, -5).isEmpty())

        var pos = 0
        val stepSizes = intArrayOf(3, 7, 1, 11, 5)
        var stepIdx = 0
        while (pos < stream.size) {
            val take = minOf(stepSizes[stepIdx % stepSizes.size], stream.size - pos)
            reusable.fill(0xFE.toByte()) // trailing garbage must be ignored beyond `take`
            System.arraycopy(stream, pos, reusable, 0, take)
            decodedLen.addAll(decoderLen.push(reusable, take))
            decodedCopy.addAll(decoderCopy.push(reusable.copyOf(take)))
            pos += take
            stepIdx++
        }
        assertEquals(decodedCopy, decodedLen)
        assertEquals(3, decodedLen.size)

        // Overflow verification with length < backing array size and length > backing array size (clamped)
        val bigBuf = ByteArray(RedmiBudsProtocol.MAX_BUFFER_LEN + 64) { 0x22 }
        val activeLen = RedmiBudsProtocol.MAX_BUFFER_LEN + 16
        System.arraycopy(handshake, 0, bigBuf, activeLen - handshake.size, handshake.size)

        val overflowLen = RedmiBudsProtocol.FrameDecoder().push(bigBuf, activeLen)
        val overflowCopy = RedmiBudsProtocol.FrameDecoder().push(bigBuf.copyOf(activeLen))
        assertEquals(overflowCopy, overflowLen)
        assertEquals(1, overflowLen.size)
        assertTrue(RedmiBudsProtocol.isHandshakeAck(overflowLen[0]))

        val clampedFrames = RedmiBudsProtocol.FrameDecoder().push(handshake, handshake.size + 100)
        assertEquals(1, clampedFrames.size)
        assertTrue(RedmiBudsProtocol.isHandshakeAck(clampedFrames[0]))
    }
}
