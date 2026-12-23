package com.ky598.debuds.protocol

/**
 * Pure Kotlin implementation of the Redmi Buds 6 Play RFCOMM protocol,
 * matching the shared desktop/Android protocol specification byte-for-byte.
 */
object RedmiBudsProtocol {
    const val PREAMBLE_0: Int = 0xFE
    const val PREAMBLE_1: Int = 0xDC
    const val PREAMBLE_2: Int = 0xBA
    const val TRAILER: Int = 0xEF

    const val DIR_SETUP: Int = 0x04
    const val DIR_HOST_CMD: Int = 0xC4
    const val DIR_HANDSHAKE_ACK: Int = 0xC7

    const val SUB_DEVICE_INFO: Int = 0x02
    const val SUB_HANDSHAKE_ACK: Int = 0xF4
    const val SUB_AUDIO_SETTINGS: Int = 0xF2

    private const val PREAMBLE_LEN: Int = 3
    private const val HEADER_LEN: Int = 7
    private const val TAG_BATTERY_STATUS: Int = 0x07
    const val MAX_PAYLOAD_LEN: Int = 1024
    const val MAX_BUFFER_LEN: Int = 8192

    val HANDSHAKE_REQUEST: ByteArray = byteArrayOf(
        0xFE.toByte(),
        0xDC.toByte(),
        0xBA.toByte(),
        0x04,
        0x51,
        0x00,
        0x03,
        0x00,
        0x03,
        0x01,
        0xEF.toByte(),
    )

    val BATTERY_REQUEST: ByteArray = byteArrayOf(
        0xFE.toByte(),
        0xDC.toByte(),
        0xBA.toByte(),
        0xC4.toByte(),
        0x02,
        0x00,
        0x05,
        0x0B,
        0xFF.toByte(),
        0xFF.toByte(),
        0xFF.toByte(),
        0xFF.toByte(),
        0xEF.toByte(),
    )

    data class Frame(
        val dir: Int,
        val sub: Int,
        val payload: ByteArray,
    ) {
        override fun equals(other: Any?): Boolean {
            if (this === other) return true
            if (other !is Frame) return false
            return dir == other.dir && sub == other.sub && payload.contentEquals(other.payload)
        }

        override fun hashCode(): Int {
            var result = dir
            result = 31 * result + sub
            result = 31 * result + payload.contentHashCode()
            return result
        }
    }

    sealed class BatterySlot {
        data class Connected(val battery: EarbudBattery) : BatterySlot()
        data object Disconnected : BatterySlot()
    }

    data class TelemetryReading(
        val left: EarbudBattery?,
        val right: EarbudBattery?,
        val caseSlot: BatterySlot,
    )

    sealed class HandshakeFrame {
        data object Ack : HandshakeFrame()
        data class Telemetry(val reading: TelemetryReading) : HandshakeFrame()
    }

    enum class LowLatencyAck {
        ACCEPTED,
        REJECTED,
    }

    class FrameDecoder(initialCapacity: Int = 512) {
        private var buf = ByteArray(initialCapacity.coerceAtLeast(PREAMBLE_LEN))
        private var len = 0

        fun push(chunk: ByteArray, length: Int = chunk.size): List<Frame> {
            val effectiveLen = length.coerceAtMost(chunk.size)
            if (effectiveLen <= 0) {
                return emptyList()
            }

            if (len + effectiveLen > MAX_BUFFER_LEN) {
                val tailKeep = minOf(len, PREAMBLE_LEN - 1)
                if (tailKeep > 0) {
                    System.arraycopy(buf, len - tailKeep, buf, 0, tailKeep)
                }
                len = tailKeep
            }

            if (len + effectiveLen > MAX_BUFFER_LEN) {
                if (effectiveLen >= MAX_BUFFER_LEN) {
                    val start = effectiveLen - MAX_BUFFER_LEN
                    ensureCapacity(MAX_BUFFER_LEN)
                    System.arraycopy(chunk, start, buf, 0, MAX_BUFFER_LEN)
                    len = MAX_BUFFER_LEN
                } else {
                    ensureCapacity(effectiveLen)
                    System.arraycopy(chunk, 0, buf, 0, effectiveLen)
                    len = effectiveLen
                }
            } else {
                ensureCapacity(len + effectiveLen)
                System.arraycopy(chunk, 0, buf, len, effectiveLen)
                len += effectiveLen
            }

            val frames = ArrayList<Frame>()
            var offset = 0

            while (offset < len) {
                val start = findPreamble(offset)
                if (start < 0) {
                    val tailKeep = trailingPreamblePrefixLen(offset)
                    if (tailKeep > 0) {
                        System.arraycopy(buf, len - tailKeep, buf, 0, tailKeep)
                    }
                    len = tailKeep
                    return frames
                }
                offset = start

                // Need at least 7 bytes: preamble(3) + dir(1) + sub(1) + len_be(2)
                if (len - offset < HEADER_LEN) {
                    break
                }

                val payloadLen = ((buf[offset + 5].toInt() and 0xFF) shl 8) or
                    (buf[offset + 6].toInt() and 0xFF)
                if (payloadLen > MAX_PAYLOAD_LEN) {
                    offset += 1
                    continue
                }

                val totalLen = HEADER_LEN + payloadLen + 1
                if (len - offset < totalLen) {
                    break
                }

                val trailerByte = buf[offset + totalLen - 1].toInt() and 0xFF
                if (trailerByte != TRAILER) {
                    offset += 1
                    continue
                }

                val dir = buf[offset + 3].toInt() and 0xFF
                val sub = buf[offset + 4].toInt() and 0xFF
                val payload = buf.copyOfRange(offset + HEADER_LEN, offset + HEADER_LEN + payloadLen)
                frames.add(Frame(dir = dir, sub = sub, payload = payload))
                offset += totalLen
            }

            val remaining = len - offset
            if (remaining > 0 && offset > 0) {
                System.arraycopy(buf, offset, buf, 0, remaining)
            }
            len = remaining.coerceAtLeast(0)
            return frames
        }

        private fun ensureCapacity(needed: Int) {
            if (needed <= buf.size) return
            val target = minOf(MAX_BUFFER_LEN, maxOf(needed, buf.size * 2))
            buf = buf.copyOf(target)
        }

        private fun findPreamble(fromIndex: Int): Int {
            val limit = len - PREAMBLE_LEN
            var i = fromIndex
            while (i <= limit) {
                if ((buf[i].toInt() and 0xFF) == PREAMBLE_0 &&
                    (buf[i + 1].toInt() and 0xFF) == PREAMBLE_1 &&
                    (buf[i + 2].toInt() and 0xFF) == PREAMBLE_2
                ) {
                    return i
                }
                i++
            }
            return -1
        }

        private fun trailingPreamblePrefixLen(fromIndex: Int): Int {
            val available = len - fromIndex
            if (available >= 2 &&
                (buf[len - 2].toInt() and 0xFF) == PREAMBLE_0 &&
                (buf[len - 1].toInt() and 0xFF) == PREAMBLE_1
            ) {
                return 2
            }
            if (available >= 1 && (buf[len - 1].toInt() and 0xFF) == PREAMBLE_0) {
                return 1
            }
            return 0
        }
    }

    fun isHandshakeAck(frame: Frame): Boolean {
        return frame.dir == DIR_HANDSHAKE_ACK &&
            frame.sub == SUB_HANDSHAKE_ACK &&
            frame.payload.size >= 4 &&
            (frame.payload[1].toInt() and 0xFF) == 0x03 &&
            (frame.payload[2].toInt() and 0xFF) == 0x00 &&
            (frame.payload[3].toInt() and 0xFF) == 0x07
    }

    fun classifyHandshakeFrame(frame: Frame): HandshakeFrame? {
        if (isHandshakeAck(frame)) {
            return HandshakeFrame.Ack
        }
        val telemetry = parseBatteryTelemetry(frame)
        if (telemetry != null) {
            return HandshakeFrame.Telemetry(telemetry)
        }
        return null
    }

    fun decodeBatteryByte(raw: Int): BatterySlot? {
        val byteVal = raw and 0xFF
        if (byteVal == 0xFF) {
            return BatterySlot.Disconnected
        }
        val isCharging = (byteVal and 0x80) != 0
        val percentage = byteVal and 0x7F
        if (percentage > 100) {
            return null
        }
        return BatterySlot.Connected(
            EarbudBattery(percentage = percentage, isCharging = isCharging),
        )
    }

    fun parseBatteryTelemetry(frame: Frame): TelemetryReading? {
        if (frame.dir != DIR_SETUP || frame.sub != SUB_DEVICE_INFO) {
            return null
        }
        val payload = frame.payload
        if (payload.size < 2 || (payload[0].toInt() and 0xFF) != 0x00) {
            return null
        }

        // Walk LTV entries starting after [status, counter] (index 2).
        var idx = 2
        while (idx < payload.size) {
            val ltvLen = payload[idx].toInt() and 0xFF
            if (ltvLen < 1) {
                return null
            }
            val nextIdx = idx + 1 + ltvLen
            if (nextIdx > payload.size) {
                return null
            }
            val tag = payload[idx + 1].toInt() and 0xFF
            if (tag == TAG_BATTERY_STATUS && ltvLen == 4) {
                val leftSlot = decodeBatteryByte(payload[idx + 2].toInt()) ?: return null
                val rightSlot = decodeBatteryByte(payload[idx + 3].toInt()) ?: return null
                val caseSlot = decodeBatteryByte(payload[idx + 4].toInt()) ?: return null
                val left = when (leftSlot) {
                    is BatterySlot.Connected -> leftSlot.battery
                    BatterySlot.Disconnected -> null
                }
                val right = when (rightSlot) {
                    is BatterySlot.Connected -> rightSlot.battery
                    BatterySlot.Disconnected -> null
                }
                return TelemetryReading(
                    left = left,
                    right = right,
                    caseSlot = caseSlot,
                )
            }
            idx = nextIdx
        }
        return null
    }

    fun encodeLowLatencyCommand(counter: Int, enabled: Boolean): ByteArray {
        val valueByte: Byte = if (enabled) 0x01 else 0x00
        return byteArrayOf(
            0xFE.toByte(),
            0xDC.toByte(),
            0xBA.toByte(),
            0xC4.toByte(),
            0xF2.toByte(),
            0x00,
            0x05,
            (counter and 0xFF).toByte(),
            0x03,
            0x00,
            0x2F,
            valueByte,
            0xEF.toByte(),
        )
    }

    fun parseLowLatencyAck(frame: Frame, expectedCounter: Int): LowLatencyAck? {
        if (frame.dir != DIR_SETUP || frame.sub != SUB_AUDIO_SETTINGS || frame.payload.size != 2) {
            return null
        }
        val status = frame.payload[0].toInt() and 0xFF
        val ackCounter = frame.payload[1].toInt() and 0xFF
        if (ackCounter != (expectedCounter and 0xFF)) {
            return null
        }
        return if (status == 0x00) {
            LowLatencyAck.ACCEPTED
        } else {
            LowLatencyAck.REJECTED
        }
    }
}
