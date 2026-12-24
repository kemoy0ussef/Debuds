package com.ky598.debuds.bluetooth

import android.Manifest
import android.annotation.SuppressLint
import android.bluetooth.BluetoothA2dp
import android.bluetooth.BluetoothAdapter
import android.bluetooth.BluetoothDevice
import android.bluetooth.BluetoothHeadset
import android.bluetooth.BluetoothManager
import android.bluetooth.BluetoothProfile
import android.bluetooth.BluetoothSocket
import android.content.Context
import android.content.pm.PackageManager
import android.media.AudioDeviceInfo
import android.media.AudioManager
import android.os.Build
import android.os.Looper
import android.os.PowerManager
import android.os.SystemClock
import android.util.Log
import androidx.core.content.ContextCompat
import com.ky598.debuds.data.BudsStateStore
import com.ky598.debuds.protocol.ConnectStrategy
import com.ky598.debuds.protocol.ConnectionStatus
import com.ky598.debuds.protocol.DeviceSnapshot
import com.ky598.debuds.protocol.DisconnectedReason
import com.ky598.debuds.protocol.EpochPolicy
import com.ky598.debuds.protocol.EpochState
import com.ky598.debuds.protocol.LowLatencyState
import com.ky598.debuds.protocol.RedmiBudsProtocol
import com.ky598.debuds.protocol.ThemeMode
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.withContext
import java.io.IOException
import java.util.Locale
import java.util.UUID
import java.util.concurrent.ExecutorService
import java.util.concurrent.Executors
import java.util.concurrent.ScheduledExecutorService
import java.util.concurrent.ScheduledFuture
import java.util.concurrent.TimeUnit
import java.util.concurrent.atomic.AtomicBoolean
import java.util.concurrent.atomic.AtomicInteger
import java.util.concurrent.atomic.AtomicReference

private const val CTRL_TAG = "DebudsCtrl"
private const val TARGET_NAME_LOWER = "redmi buds 6 play"
private const val RFCOMM_CHANNEL = 6
private val SPP_UUID: UUID = UUID.fromString("00001101-0000-1000-8000-00805F9B34FB")

private const val FOREGROUND_CONNECT_TIMEOUT_MS = 4000L
private const val BG_CONNECT_TIMEOUT_MS = 2600L
private const val HANDSHAKE_TIMEOUT_MS = 2600L
private const val HANDSHAKE_FALLBACK_DELAY_MS = 1000L
private const val INITIAL_TELEMETRY_TIMEOUT_MS = 1800L
private const val LOW_LATENCY_ACK_TIMEOUT_MS = 2200L
private const val TELEMETRY_POLL_INTERVAL_MS = 5000L
private const val TELEMETRY_POLL_SCREEN_OFF_INTERVAL_MS = 15_000L
private const val RFCOMM_CLOSE_COOLDOWN_MS = 180L
private const val FOREGROUND_IDLE_RECHECK_MS = 3500L
private const val WAKE_LOCK_TIMEOUT_MS = 15_000L
private const val LIVE_CASE_PERSIST_INTERVAL_MS = 60_000L

enum class BackgroundConnectResult {
    CONFIRMED,
    RETRY_NEEDED,
    NOT_CONNECTED,
}

/**
 * Sole RFCOMM owner on Android.
 * Coordinates foreground live telemetry, background Auto Low Latency on connect,
 * widget/Quick Settings tile one-tap toggles, and unified state persistence.
 */
class BudsController(
    private val appContext: Context,
    val store: BudsStateStore,
) {
    private val stateLock = Any()
    private val rfcommLock = Any()

    private val initialSnapshot = store.loadSnapshot()
    private val _snapshot = MutableStateFlow(initialSnapshot)
    val snapshot: StateFlow<DeviceSnapshot> = _snapshot.asStateFlow()

    private val _autoLowLatency = MutableStateFlow(store.getAutoLowLatency())
    val autoLowLatency: StateFlow<Boolean> = _autoLowLatency.asStateFlow()

    private val _liveCompanion = MutableStateFlow(store.getLiveCompanion())
    val liveCompanion: StateFlow<Boolean> = _liveCompanion.asStateFlow()

    private val _themeMode = MutableStateFlow(store.loadThemeMode())
    val themeMode: StateFlow<ThemeMode> = _themeMode.asStateFlow()

    private var lastPersistedSnapshot: DeviceSnapshot = normalizeForPersistence(initialSnapshot)
    private var lastPersistedAtMs: Long = 0L

    private val initialCaseBattery = store.loadLastCaseBattery()
    private var cachedLastCasePercentage: Int? =
        initialSnapshot.caseBattery.percentage ?: initialCaseBattery.first
    private var cachedLastCaseUpdatedAt: Long? =
        initialSnapshot.caseBattery.lastUpdatedAt ?: initialCaseBattery.second

    @Volatile
    private var epoch: EpochState = store.loadEpochState()

    private val counter = AtomicInteger(0x90)
    private val uiForegroundActive = AtomicBoolean(false)
    private val liveServiceActive = AtomicBoolean(false)
    private val foregroundLoopRunning = AtomicBoolean(false)
    private val foregroundWakeSignal = Object()

    private val activeForegroundSocket = AtomicReference<BluetoothSocket?>(null)
    private val activeForegroundConnectingSocket = AtomicReference<BluetoothSocket?>(null)
    private val fgWriteLock = Any()
    private val lowLatencyTxLock = Any()

    private val pendingAckLock = Object()
    @Volatile
    private var pendingAckCounter: Int = -1
    @Volatile
    private var pendingAckResult: RedmiBudsProtocol.LowLatencyAck? = null

    @Volatile
    private var lastTelemetryAtMs: Long = 0L

    @Volatile
    private var lastRfcommCloseElapsedMs: Long = 0L

    private val proxyBindLock = Object()
    private val a2dpProxy = AtomicReference<BluetoothA2dp?>(null)
    private val headsetProxy = AtomicReference<BluetoothHeadset?>(null)
    private val a2dpProxyRequested = AtomicBoolean(false)
    private val headsetProxyRequested = AtomicBoolean(false)

    private val actionExecutor: ExecutorService = Executors.newSingleThreadExecutor { r ->
        Thread(r, "debuds-ctrl-action").apply { isDaemon = true }
    }
    private val foregroundExecutor: ExecutorService = Executors.newSingleThreadExecutor { r ->
        Thread(r, "debuds-ctrl-fg").apply { isDaemon = true }
    }
    private val watchdogExecutor: ScheduledExecutorService =
        Executors.newSingleThreadScheduledExecutor { r ->
            Thread(r, "debuds-ctrl-watchdog").apply { isDaemon = true }
        }

    private val profileListener = object : BluetoothProfile.ServiceListener {
        override fun onServiceConnected(profile: Int, proxy: BluetoothProfile) {
            when (profile) {
                BluetoothProfile.A2DP -> if (proxy is BluetoothA2dp) a2dpProxy.set(proxy)
                BluetoothProfile.HEADSET -> if (proxy is BluetoothHeadset) headsetProxy.set(proxy)
            }
            synchronized(proxyBindLock) {
                proxyBindLock.notifyAll()
            }
            wakeForegroundLoop()
        }

        override fun onServiceDisconnected(profile: Int) {
            when (profile) {
                BluetoothProfile.A2DP -> {
                    a2dpProxy.set(null)
                    a2dpProxyRequested.set(false)
                }
                BluetoothProfile.HEADSET -> {
                    headsetProxy.set(null)
                    headsetProxyRequested.set(false)
                }
            }
        }
    }

    init {
        ensureProfileProxies()
    }

    fun currentSnapshot(): DeviceSnapshot = _snapshot.value

    fun isTelemetryStale(maxAgeMs: Long): Boolean {
        val last = lastTelemetryAtMs
        if (last == 0L) {
            return true
        }
        return (SystemClock.elapsedRealtime() - last) >= maxAgeMs
    }

    fun getAutoLowLatency(): Boolean = _autoLowLatency.value

    fun setAutoLowLatency(enabled: Boolean): Boolean {
        store.setAutoLowLatency(enabled)
        _autoLowLatency.value = enabled
        return enabled
    }

    fun getLiveCompanion(): Boolean = _liveCompanion.value

    fun setLiveCompanion(enabled: Boolean): Boolean {
        store.setLiveCompanion(enabled)
        _liveCompanion.value = enabled
        return enabled
    }

    fun isLiveServiceActive(): Boolean = liveServiceActive.get()

    private fun isLiveSessionWanted(): Boolean =
        uiForegroundActive.get() || liveServiceActive.get()

    fun setThemeMode(mode: ThemeMode) {
        store.saveThemeMode(mode)
        _themeMode.value = mode
    }

    fun isBatteryOptimizationIgnored(): Boolean {
        val pm = appContext.getSystemService(Context.POWER_SERVICE) as? PowerManager ?: return true
        return runCatching { pm.isIgnoringBatteryOptimizations(appContext.packageName) }.getOrDefault(true)
    }

    fun hasBluetoothPermission(): Boolean {
        return if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.S) {
            ContextCompat.checkSelfPermission(
                appContext,
                Manifest.permission.BLUETOOTH_CONNECT,
            ) == PackageManager.PERMISSION_GRANTED
        } else {
            ContextCompat.checkSelfPermission(
                appContext,
                Manifest.permission.BLUETOOTH,
            ) == PackageManager.PERMISSION_GRANTED
        }
    }

    fun setForegroundActive(active: Boolean) {
        val changed = uiForegroundActive.getAndSet(active) != active
        if (active) {
            ensureProfileProxies()
            reconcileWithLiveBluetoothAsync()
            startForegroundLoopIfNeeded()
            wakeForegroundLoop()
        } else if (changed) {
            if (!isLiveSessionWanted()) {
                // Close the live foreground socket quietly while preserving the persisted connection
                // epoch so widgets and Quick Settings stay accurate while the earbuds remain connected.
                closeForegroundSocketsOnly()
                clearTransientConnectingState()
            }
            wakeForegroundLoop()
        }
    }

    fun setLiveServiceActive(active: Boolean) {
        val changed = liveServiceActive.getAndSet(active) != active
        if (active) {
            ensureProfileProxies()
            reconcileWithLiveBluetoothAsync()
            startForegroundLoopIfNeeded()
            wakeForegroundLoop()
        } else if (changed) {
            if (!isLiveSessionWanted()) {
                closeForegroundSocketsOnly()
                clearTransientConnectingState()
            }
            wakeForegroundLoop()
        }
    }

    private fun clearTransientConnectingState() {
        synchronized(stateLock) {
            val current = _snapshot.value
            if (current.status == ConnectionStatus.CONNECTING) {
                if (epoch.connected) {
                    updateSnapshotLocked(
                        current.copy(
                            status = ConnectionStatus.DISCONNECTED,
                            reason = DisconnectedReason.WAITING,
                        ),
                    )
                } else {
                    markDisconnectedLocked(DisconnectedReason.WAITING)
                }
            }
        }
    }

    fun retryConnection() {
        ensureProfileProxies()
        if (isLiveSessionWanted()) {
            startForegroundLoopIfNeeded()
            wakeForegroundLoop()
        } else {
            actionExecutor.execute {
                handleBackgroundConnectFast(null, 5500L)
            }
        }
    }

    fun onPermissionUpdated() {
        ensureProfileProxies()
        reconcileWithLiveBluetooth()
        if (isLiveSessionWanted()) {
            startForegroundLoopIfNeeded()
            wakeForegroundLoop()
        }
    }

    @SuppressLint("MissingPermission")
    fun reconcileWithLiveBluetooth(): DeviceSnapshot {
        if (!store.isUserUnlocked()) {
            return _snapshot.value
        }
        if (!hasBluetoothPermission()) {
            return markDisconnected(DisconnectedReason.PERMISSION_REQUIRED)
        }
        val adapter = bluetoothAdapter()
        if (adapter == null || !adapter.isEnabled) {
            return markDisconnected(DisconnectedReason.BLUETOOTH_OFF)
        }
        ensureProfileProxies(adapter)

        val target = findTargetDevice(adapter)
            ?: return markDisconnected(DisconnectedReason.NOT_PAIRED)

        val connectedNow = isTargetConnected(target, adapter, awaitProxies = true)
        if (!connectedNow) {
            return markDisconnected(DisconnectedReason.WAITING)
        }

        synchronized(stateLock) {
            if (!epoch.connected || epoch.targetAddress != target.address) {
                epoch = epoch.copy(
                    connected = true,
                    targetAddress = target.address,
                )
                store.saveEpochState(epoch)
            }
            val current = _snapshot.value
            if (current.status == ConnectionStatus.CONNECTING && !isLiveSessionWanted()) {
                updateSnapshotLocked(
                    current.copy(
                        status = ConnectionStatus.DISCONNECTED,
                        reason = DisconnectedReason.WAITING,
                    ),
                )
            }
        }
        return _snapshot.value
    }

    private fun reconcileWithLiveBluetoothAsync() {
        actionExecutor.execute {
            reconcileWithLiveBluetooth()
        }
    }

    fun onAdapterDisabled() {
        closeForegroundSocketsOnly()
        markDisconnected(DisconnectedReason.BLUETOOTH_OFF)
    }

    fun onAdapterEnabled() {
        ensureProfileProxies()
        reconcileWithLiveBluetooth()
        wakeForegroundLoop()
    }

    fun onDeviceDisconnected(address: String?) {
        val currentAddr = epoch.targetAddress
        if (address != null && currentAddr != null && !currentAddr.equals(address, ignoreCase = true)) {
            return
        }
        closeForegroundSocketsOnly()
        markDisconnected(DisconnectedReason.WAITING)
    }

    @SuppressLint("MissingPermission")
    fun isTargetDevice(device: BluetoothDevice?): Boolean {
        if (device == null) {
            return false
        }
        val knownAddr = epoch.targetAddress
        if (knownAddr != null && knownAddr.equals(device.address, ignoreCase = true)) {
            return true
        }
        if (!hasBluetoothPermission()) {
            return false
        }
        val name = runCatching { device.name }.getOrNull()?.trim()?.lowercase(Locale.ROOT)
        if (name != null && (name == TARGET_NAME_LOWER || name.contains(TARGET_NAME_LOWER))) {
            return true
        }
        val adapter = bluetoothAdapter() ?: return false
        val paired = findTargetDevice(adapter) ?: return false
        return paired.address.equals(device.address, ignoreCase = true)
    }

    @SuppressLint("MissingPermission")
    fun isOtherAudioProfileStillConnected(address: String, disconnectedProfile: Int): Boolean {
        if (disconnectedProfile != BluetoothProfile.A2DP &&
            isProfileConnectedToAddress(a2dpProxy.get(), address)
        ) {
            return true
        }
        if (disconnectedProfile != BluetoothProfile.HEADSET &&
            isProfileConnectedToAddress(headsetProxy.get(), address)
        ) {
            return true
        }
        val otherAudioType = if (disconnectedProfile == BluetoothProfile.A2DP) {
            AudioDeviceInfo.TYPE_BLUETOOTH_SCO
        } else {
            AudioDeviceInfo.TYPE_BLUETOOTH_A2DP
        }
        return isAudioOutputTypeConnected(address, otherAudioType)
    }

    suspend fun setLowLatency(enabled: Boolean): Result<DeviceSnapshot> = withContext(Dispatchers.IO) {
        setLowLatencySync(enabled)
    }

    fun setLowLatencySync(enabled: Boolean): Result<DeviceSnapshot> {
        if (!store.isUserUnlocked()) {
            return Result.failure(IllegalStateException("Device storage locked"))
        }
        if (!hasBluetoothPermission()) {
            markDisconnected(DisconnectedReason.PERMISSION_REQUIRED)
            return Result.failure(IllegalStateException("Bluetooth permission required"))
        }
        val adapter = bluetoothAdapter()
        if (adapter == null || !adapter.isEnabled) {
            markDisconnected(DisconnectedReason.BLUETOOTH_OFF)
            return Result.failure(IllegalStateException("Bluetooth is off"))
        }
        val target = findTargetDevice(adapter)
        if (target == null) {
            markDisconnected(DisconnectedReason.NOT_PAIRED)
            return Result.failure(IllegalStateException("Earbuds not paired"))
        }

        // Record manual override for this epoch immediately so Auto Low Latency never fights the user.
        synchronized(stateLock) {
            epoch = epoch.copy(
                manualOverrideInEpoch = true,
                autoLowLatencyApplied = true,
                targetAddress = target.address,
            )
            store.saveEpochState(epoch)
            val current = _snapshot.value
            updateSnapshotLocked(
                current.copy(
                    lowLatency = current.lowLatency.copy(pending = true),
                ),
            )
        }

        val fgSocket = activeForegroundSocket.get()
        if (fgSocket != null && fgSocket.isConnected) {
            val result = sendLowLatencyOnForegroundSocket(fgSocket, enabled)
            if (result.isSuccess) {
                return result
            }
        }

        return runOnDemandSession(
            target = target,
            maxBudgetMs = 6000L,
            explicitLowLatency = enabled,
            applyAutoLowLatency = false,
            isManualToggle = true,
        )
    }

    @SuppressLint("MissingPermission")
    fun handleBackgroundConnectFast(
        eventDeviceAddress: String?,
        maxBudgetMs: Long = 5500L,
    ): BackgroundConnectResult {
        if (!store.isUserUnlocked()) {
            return BackgroundConnectResult.NOT_CONNECTED
        }
        if (!hasBluetoothPermission()) {
            markDisconnected(DisconnectedReason.PERMISSION_REQUIRED)
            return BackgroundConnectResult.NOT_CONNECTED
        }
        val adapter = bluetoothAdapter()
        if (adapter == null || !adapter.isEnabled) {
            markDisconnected(DisconnectedReason.BLUETOOTH_OFF)
            return BackgroundConnectResult.NOT_CONNECTED
        }
        val target = findTargetDevice(adapter)
            ?: return BackgroundConnectResult.NOT_CONNECTED

        if (eventDeviceAddress != null && !target.address.equals(eventDeviceAddress, ignoreCase = true)) {
            return BackgroundConnectResult.NOT_CONNECTED
        }

        if (isLiveSessionWanted()) {
            wakeForegroundLoop()
            return BackgroundConnectResult.CONFIRMED
        }

        val shouldAutoApply = synchronized(stateLock) {
            val wasConnected = epoch.connected && epoch.targetAddress.equals(target.address, ignoreCase = true)
            if (!wasConnected) {
                epoch = EpochState(
                    connected = true,
                    lowLatencyEnabled = null,
                    autoLowLatencyApplied = false,
                    manualOverrideInEpoch = false,
                    targetAddress = target.address,
                )
                store.saveEpochState(epoch)
            }
            EpochPolicy.shouldApplyAutoLowLatency(store.getAutoLowLatency(), epoch)
        }

        val result = runOnDemandSession(
            target = target,
            maxBudgetMs = maxBudgetMs,
            explicitLowLatency = null,
            applyAutoLowLatency = shouldAutoApply,
            isManualToggle = false,
        )

        return if (result.isSuccess) {
            BackgroundConnectResult.CONFIRMED
        } else {
            if (isTargetConnected(target) || eventDeviceAddress != null) {
                BackgroundConnectResult.RETRY_NEEDED
            } else {
                BackgroundConnectResult.NOT_CONNECTED
            }
        }
    }

    @SuppressLint("MissingPermission")
    fun refreshBatteryInBackground(
        maxBudgetMs: Long = 6000L,
        minStaleMs: Long = 0L,
    ): Boolean {
        if (!store.isUserUnlocked() || !hasBluetoothPermission()) {
            return false
        }
        val adapter = bluetoothAdapter() ?: return false
        if (!adapter.isEnabled) {
            markDisconnected(DisconnectedReason.BLUETOOTH_OFF)
            return false
        }
        val target = findTargetDevice(adapter) ?: return false
        ensureProfileProxies(adapter)
        if (!isTargetConnected(target, adapter, awaitProxies = true)) {
            markDisconnected(DisconnectedReason.WAITING)
            return false
        }
        val liveSocket = activeForegroundSocket.get()
        if (liveSocket != null && liveSocket.isConnected) {
            if (!writeToSocket(liveSocket, RedmiBudsProtocol.BATTERY_REQUEST, fgWriteLock)) {
                wakeForegroundLoop()
            }
            return true
        }
        if (isLiveSessionWanted()) {
            wakeForegroundLoop()
            return true
        }
        val shouldAuto = synchronized(stateLock) {
            EpochPolicy.shouldApplyAutoLowLatency(store.getAutoLowLatency(), epoch)
        }
        return runOnDemandSession(
            target = target,
            maxBudgetMs = maxBudgetMs,
            explicitLowLatency = null,
            applyAutoLowLatency = shouldAuto,
            isManualToggle = false,
            minStaleMs = minStaleMs,
        ).isSuccess
    }

    @SuppressLint("MissingPermission")
    fun isTargetCurrentlyConnected(): Boolean {
        if (!hasBluetoothPermission()) {
            return false
        }
        val adapter = bluetoothAdapter() ?: return false
        if (!adapter.isEnabled) {
            return false
        }
        ensureProfileProxies(adapter)
        val target = findTargetDevice(adapter) ?: return false
        return isTargetConnected(target, adapter, awaitProxies = true)
    }

    private fun startForegroundLoopIfNeeded() {
        if (foregroundLoopRunning.compareAndSet(false, true)) {
            foregroundExecutor.execute {
                try {
                    runForegroundLoop()
                } finally {
                    foregroundLoopRunning.set(false)
                    if (isLiveSessionWanted()) {
                        startForegroundLoopIfNeeded()
                    }
                }
            }
        }
    }

    private fun wakeForegroundLoop() {
        synchronized(foregroundWakeSignal) {
            foregroundWakeSignal.notifyAll()
        }
    }

    private fun waitForegroundLoop(timeoutMs: Long) {
        synchronized(foregroundWakeSignal) {
            runCatching { foregroundWakeSignal.wait(timeoutMs) }
        }
    }

    @SuppressLint("MissingPermission")
    private fun runForegroundLoop() {
        while (isLiveSessionWanted()) {
            if (!hasBluetoothPermission()) {
                markDisconnected(DisconnectedReason.PERMISSION_REQUIRED)
                waitForegroundLoop(FOREGROUND_IDLE_RECHECK_MS)
                continue
            }
            val adapter = bluetoothAdapter()
            if (adapter == null || !adapter.isEnabled) {
                markDisconnected(DisconnectedReason.BLUETOOTH_OFF)
                waitForegroundLoop(FOREGROUND_IDLE_RECHECK_MS)
                continue
            }
            ensureProfileProxies(adapter)

            val target = findTargetDevice(adapter)
            if (target == null) {
                markDisconnected(DisconnectedReason.NOT_PAIRED)
                waitForegroundLoop(FOREGROUND_IDLE_RECHECK_MS)
                continue
            }

            if (!isTargetConnected(target)) {
                markDisconnected(DisconnectedReason.WAITING)
                waitForegroundLoop(FOREGROUND_IDLE_RECHECK_MS)
                continue
            }

            synchronized(stateLock) {
                if (!epoch.connected || epoch.targetAddress != target.address) {
                    epoch = EpochState(
                        connected = true,
                        lowLatencyEnabled = null,
                        autoLowLatencyApplied = false,
                        manualOverrideInEpoch = false,
                        targetAddress = target.address,
                    )
                    store.saveEpochState(epoch)
                }
                val current = _snapshot.value
                if (current.status != ConnectionStatus.CONNECTED) {
                    updateSnapshotLocked(
                        current.copy(
                            status = ConnectionStatus.CONNECTING,
                            reason = null,
                        ),
                    )
                }
            }

            val strategies = orderedStrategies(target)
            var connectedInRound = false

            for (strategy in strategies) {
                if (!isLiveSessionWanted()) {
                    break
                }
                val sessionSetup = synchronized(rfcommLock) {
                    if (!isLiveSessionWanted()) {
                        return@synchronized null
                    }
                    awaitRfcommCloseCooldown()
                    val socket = openRfcommSocket(
                        device = target,
                        strategy = strategy,
                        timeoutMs = FOREGROUND_CONNECT_TIMEOUT_MS,
                        trackAsForeground = true,
                    ) ?: return@synchronized null
                    val decoder = RedmiBudsProtocol.FrameDecoder()
                    val handshake = performHandshakeBlocking(socket, decoder, HANDSHAKE_TIMEOUT_MS)
                    if (!handshake.ready) {
                        closeSocketQuietly(socket)
                        return@synchronized null
                    }
                    store.savePreferredStrategy(strategy)
                    Triple(socket, decoder, handshake.initialTelemetry)
                } ?: continue

                val (socket, decoder, initialReading) = sessionSetup
                connectedInRound = true

                activeForegroundSocket.set(socket)
                try {
                    runForegroundActiveSession(socket, decoder, initialReading)
                } finally {
                    activeForegroundSocket.compareAndSet(socket, null)
                    closeSocketQuietly(socket)
                }
                break
            }

            if (!isLiveSessionWanted()) {
                break
            }

            if (!connectedInRound) {
                if (!isTargetConnected(target)) {
                    markDisconnected(DisconnectedReason.WAITING)
                }
                waitForegroundLoop(2000L)
            } else {
                if (!isTargetConnected(target)) {
                    markDisconnected(DisconnectedReason.WAITING)
                }
                waitForegroundLoop(1200L)
            }
        }
    }

    private fun runForegroundActiveSession(
        socket: BluetoothSocket,
        decoder: RedmiBudsProtocol.FrameDecoder,
        initialReading: RedmiBudsProtocol.TelemetryReading?,
    ) {
        val sessionAlive = AtomicBoolean(true)
        val missedPolls = AtomicInteger(0)
        val initialTelemetryLock = Object()
        var initialTelemetryReceived = initialReading != null

        val reader = Thread({
            val buf = ByteArray(1024)
            try {
                val input = socket.inputStream
                while (sessionAlive.get() && isLiveSessionWanted()) {
                    val read = input.read(buf)
                    if (read < 0) {
                        break
                    }
                    if (read > 0) {
                        for (frame in decoder.push(buf, read)) {
                            val telemetry = RedmiBudsProtocol.parseBatteryTelemetry(frame)
                            if (telemetry != null) {
                                missedPolls.set(0)
                                applyTelemetry(telemetry)
                                synchronized(initialTelemetryLock) {
                                    if (!initialTelemetryReceived) {
                                        initialTelemetryReceived = true
                                        initialTelemetryLock.notifyAll()
                                    }
                                }
                                continue
                            }
                            val expected = pendingAckCounter
                            if (expected >= 0) {
                                val ack = RedmiBudsProtocol.parseLowLatencyAck(frame, expected)
                                if (ack != null) {
                                    synchronized(pendingAckLock) {
                                        if (pendingAckCounter == expected) {
                                            pendingAckResult = ack
                                            pendingAckLock.notifyAll()
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            } catch (_: IOException) {
                // Socket closed or lost link.
            } finally {
                sessionAlive.set(false)
                synchronized(initialTelemetryLock) {
                    initialTelemetryLock.notifyAll()
                }
                synchronized(pendingAckLock) {
                    pendingAckLock.notifyAll()
                }
                wakeForegroundLoop()
            }
        }, "debuds-fg-reader").apply { isDaemon = true }
        reader.start()

        if (initialReading != null) {
            synchronized(stateLock) {
                lastTelemetryAtMs = SystemClock.elapsedRealtime()
                val withTelemetry = EpochPolicy.applyTelemetryToSnapshot(
                    base = _snapshot.value,
                    reading = initialReading,
                    fallbackCasePct = cachedLastCasePercentage,
                    fallbackCaseUpdatedAt = cachedLastCaseUpdatedAt,
                    nowSecs = System.currentTimeMillis() / 1000L,
                )
                updateSnapshotLocked(
                    withTelemetry.copy(
                        status = ConnectionStatus.CONNECTED,
                        reason = null,
                    ),
                )
            }
        } else {
            if (writeToSocket(socket, RedmiBudsProtocol.BATTERY_REQUEST, fgWriteLock)) {
                val deadline = SystemClock.uptimeMillis() + INITIAL_TELEMETRY_TIMEOUT_MS
                synchronized(initialTelemetryLock) {
                    while (!initialTelemetryReceived && sessionAlive.get() && isLiveSessionWanted()) {
                        val remaining = deadline - SystemClock.uptimeMillis()
                        if (remaining <= 0L) {
                            break
                        }
                        runCatching { initialTelemetryLock.wait(remaining) }
                    }
                }
            }
            if (sessionAlive.get() && isLiveSessionWanted()) {
                synchronized(stateLock) {
                    val current = _snapshot.value
                    if (current.status != ConnectionStatus.CONNECTED) {
                        updateSnapshotLocked(
                            current.copy(
                                status = ConnectionStatus.CONNECTED,
                                reason = null,
                            ),
                        )
                    }
                }
            }
        }

        val shouldAuto = synchronized(stateLock) {
            EpochPolicy.shouldApplyAutoLowLatency(store.getAutoLowLatency(), epoch)
        }
        if (shouldAuto && sessionAlive.get()) {
            applyAutoLowLatencyOnForegroundSocket(socket, sessionAlive)
        }

        while (sessionAlive.get() && isLiveSessionWanted()) {
            waitForegroundLoop(currentPollIntervalMs())
            if (!sessionAlive.get() || !isLiveSessionWanted()) {
                break
            }
            if (pendingAckCounter >= 0) {
                continue
            }
            val wrote = writeToSocket(socket, RedmiBudsProtocol.BATTERY_REQUEST, fgWriteLock)
            if (!wrote) {
                break
            }
            if (missedPolls.incrementAndGet() > 2) {
                break
            }
        }

        sessionAlive.set(false)
        closeSocketQuietly(socket)
        runCatching { reader.join(300L) }
    }

    private fun currentPollIntervalMs(): Long {
        if (uiForegroundActive.get()) {
            return TELEMETRY_POLL_INTERVAL_MS
        }
        val pm = appContext.getSystemService(Context.POWER_SERVICE) as? PowerManager
        val interactive = pm?.isInteractive != false
        return if (interactive) {
            TELEMETRY_POLL_INTERVAL_MS
        } else {
            TELEMETRY_POLL_SCREEN_OFF_INTERVAL_MS
        }
    }

    private fun applyAutoLowLatencyOnForegroundSocket(
        socket: BluetoothSocket,
        sessionAlive: AtomicBoolean,
    ) {
        for (attempt in 0 until 2) {
            if (!sessionAlive.get()) {
                return
            }
            val stillEligible = synchronized(stateLock) {
                EpochPolicy.shouldApplyAutoLowLatency(store.getAutoLowLatency(), epoch)
            }
            if (!stillEligible) {
                return
            }

            synchronized(stateLock) {
                val current = _snapshot.value
                updateSnapshotLocked(
                    current.copy(
                        lowLatency = current.lowLatency.copy(pending = true),
                    ),
                )
            }

            val ack = exchangeLowLatencyAck(socket, enabled = true, timeoutMs = LOW_LATENCY_ACK_TIMEOUT_MS)
            if (ack == RedmiBudsProtocol.LowLatencyAck.ACCEPTED) {
                synchronized(stateLock) {
                    epoch = epoch.copy(
                        lowLatencyEnabled = true,
                        autoLowLatencyApplied = true,
                    )
                    store.saveEpochState(epoch)
                    updateSnapshotLocked(
                        _snapshot.value.copy(
                            lowLatency = LowLatencyState(enabled = true, pending = false),
                        ),
                    )
                }
                return
            }

            synchronized(stateLock) {
                val current = _snapshot.value
                updateSnapshotLocked(
                    current.copy(
                        lowLatency = current.lowLatency.copy(pending = false),
                    ),
                )
            }

            if (attempt == 0 && sessionAlive.get()) {
                SystemClock.sleep(400L)
            }
        }
    }

    private fun sendLowLatencyOnForegroundSocket(
        socket: BluetoothSocket,
        enabled: Boolean,
    ): Result<DeviceSnapshot> {
        val ack = exchangeLowLatencyAck(socket, enabled = enabled, timeoutMs = LOW_LATENCY_ACK_TIMEOUT_MS)
        return if (ack == RedmiBudsProtocol.LowLatencyAck.ACCEPTED) {
            val next = synchronized(stateLock) {
                epoch = epoch.copy(
                    lowLatencyEnabled = enabled,
                    autoLowLatencyApplied = true,
                    manualOverrideInEpoch = true,
                )
                store.saveEpochState(epoch)
                updateSnapshotLocked(
                    _snapshot.value.copy(
                        lowLatency = LowLatencyState(enabled = enabled, pending = false),
                    ),
                )
            }
            Result.success(next)
        } else {
            synchronized(stateLock) {
                val current = _snapshot.value
                updateSnapshotLocked(
                    current.copy(
                        lowLatency = current.lowLatency.copy(pending = false),
                    ),
                )
            }
            Result.failure(IOException("Unable to update mode"))
        }
    }

    private fun exchangeLowLatencyAck(
        socket: BluetoothSocket,
        enabled: Boolean,
        timeoutMs: Long,
    ): RedmiBudsProtocol.LowLatencyAck? = synchronized(lowLatencyTxLock) {
        val nextCounter = counter.incrementAndGet() and 0xFF
        val frame = RedmiBudsProtocol.encodeLowLatencyCommand(nextCounter, enabled)

        synchronized(pendingAckLock) {
            pendingAckCounter = nextCounter
            pendingAckResult = null
        }

        if (!writeToSocket(socket, frame, fgWriteLock)) {
            synchronized(pendingAckLock) {
                pendingAckCounter = -1
                pendingAckResult = null
            }
            return@synchronized null
        }

        val deadline = SystemClock.uptimeMillis() + timeoutMs
        synchronized(pendingAckLock) {
            while (pendingAckResult == null) {
                val remaining = deadline - SystemClock.uptimeMillis()
                if (remaining <= 0L) {
                    break
                }
                runCatching { pendingAckLock.wait(remaining) }
                if (activeForegroundSocket.get() !== socket) {
                    break
                }
            }
            val result = pendingAckResult
            pendingAckCounter = -1
            pendingAckResult = null
            result
        }
    }

    @SuppressLint("MissingPermission")
    private fun runOnDemandSession(
        target: BluetoothDevice,
        maxBudgetMs: Long,
        explicitLowLatency: Boolean?,
        applyAutoLowLatency: Boolean,
        isManualToggle: Boolean,
        minStaleMs: Long = 0L,
    ): Result<DeviceSnapshot> {
        val wakeLock = acquirePartialWakeLock()
        val deadline = SystemClock.uptimeMillis() + maxBudgetMs

        try {
            synchronized(rfcommLock) {
                if (minStaleMs > 0L && !isTelemetryStale(minStaleMs)) {
                    return Result.success(_snapshot.value)
                }
                if (!isManualToggle && explicitLowLatency == null) {
                    val liveSocket = activeForegroundSocket.get()
                    if (liveSocket != null && liveSocket.isConnected) {
                        writeToSocket(liveSocket, RedmiBudsProtocol.BATTERY_REQUEST, fgWriteLock)
                        return Result.success(_snapshot.value)
                    }
                }
                val strategies = orderedStrategies(target)
                var lastError: Throwable = IOException("Unable to reach earbuds")

                for (strategy in strategies) {
                    val remaining = deadline - SystemClock.uptimeMillis()
                    if (remaining < 700L) {
                        break
                    }

                    awaitRfcommCloseCooldown()
                    val remainingAfterCooldown = deadline - SystemClock.uptimeMillis()
                    if (remainingAfterCooldown < 700L) {
                        break
                    }

                    val connectTimeout = minOf(BG_CONNECT_TIMEOUT_MS, remainingAfterCooldown - 400L)
                    val socket = openRfcommSocket(
                        device = target,
                        strategy = strategy,
                        timeoutMs = connectTimeout,
                        trackAsForeground = false,
                    ) ?: continue
                    try {
                        val decoder = RedmiBudsProtocol.FrameDecoder()
                        val hsTimeout = minOf(HANDSHAKE_TIMEOUT_MS, maxOf(800L, deadline - SystemClock.uptimeMillis()))
                        val handshake = performHandshakeBlocking(socket, decoder, hsTimeout)
                        if (!handshake.ready) {
                            continue
                        }

                        store.savePreferredStrategy(strategy)

                        var latestTelemetry: RedmiBudsProtocol.TelemetryReading? = handshake.initialTelemetry
                        if (latestTelemetry == null) {
                            val telemetryBudget = minOf(
                                INITIAL_TELEMETRY_TIMEOUT_MS,
                                maxOf(600L, deadline - SystemClock.uptimeMillis()),
                            )
                            when (val fetch = fetchInitialTelemetryBlocking(socket, decoder, telemetryBudget)) {
                                is TelemetryFetchResult.Received -> latestTelemetry = fetch.reading
                                TelemetryFetchResult.Failed -> {
                                    lastError = IOException("Initial telemetry timed out")
                                    continue
                                }
                            }
                        }

                        val targetLowLatency: Boolean? = explicitLowLatency ?: if (applyAutoLowLatency) true else null
                        var lowLatencyConfirmed: Boolean? = null

                        if (targetLowLatency != null) {
                            val llBudget = minOf(
                                LOW_LATENCY_ACK_TIMEOUT_MS,
                                maxOf(800L, deadline - SystemClock.uptimeMillis()),
                            )
                            val ack = sendLowLatencyOnDedicatedSocket(
                                socket = socket,
                                decoder = decoder,
                                enabled = targetLowLatency,
                                timeoutMs = llBudget,
                                onTelemetry = { latestTelemetry = it },
                            )
                            if (ack == RedmiBudsProtocol.LowLatencyAck.ACCEPTED) {
                                lowLatencyConfirmed = targetLowLatency
                            } else if (isManualToggle || applyAutoLowLatency) {
                                lastError = IOException("Low Latency command not acknowledged")
                                synchronized(stateLock) {
                                    val current = _snapshot.value
                                    val withTelemetry = latestTelemetry?.let { reading ->
                                        lastTelemetryAtMs = SystemClock.elapsedRealtime()
                                        EpochPolicy.applyTelemetryToSnapshot(
                                            base = current,
                                            reading = reading,
                                            fallbackCasePct = cachedLastCasePercentage,
                                            fallbackCaseUpdatedAt = cachedLastCaseUpdatedAt,
                                            nowSecs = System.currentTimeMillis() / 1000L,
                                        )
                                    } ?: current
                                    updateSnapshotLocked(
                                        withTelemetry.copy(
                                            status = ConnectionStatus.CONNECTED,
                                            reason = null,
                                            lowLatency = withTelemetry.lowLatency.copy(pending = false),
                                        ),
                                    )
                                }
                                return Result.failure(lastError)
                            }
                        }

                        val next = synchronized(stateLock) {
                            val current = _snapshot.value
                            val withTelemetry = latestTelemetry?.let { reading ->
                                lastTelemetryAtMs = SystemClock.elapsedRealtime()
                                EpochPolicy.applyTelemetryToSnapshot(
                                    base = current,
                                    reading = reading,
                                    fallbackCasePct = cachedLastCasePercentage,
                                    fallbackCaseUpdatedAt = cachedLastCaseUpdatedAt,
                                    nowSecs = System.currentTimeMillis() / 1000L,
                                )
                            } ?: current
                            val updatedLl = if (lowLatencyConfirmed != null) {
                                LowLatencyState(enabled = lowLatencyConfirmed, pending = false)
                            } else {
                                withTelemetry.lowLatency.copy(pending = false)
                            }
                            epoch = epoch.copy(
                                connected = true,
                                targetAddress = target.address,
                                lowLatencyEnabled = updatedLl.enabled,
                                autoLowLatencyApplied = epoch.autoLowLatencyApplied ||
                                    (applyAutoLowLatency && lowLatencyConfirmed == true) ||
                                    isManualToggle,
                                manualOverrideInEpoch = epoch.manualOverrideInEpoch || isManualToggle,
                            )
                            store.saveEpochState(epoch)
                            updateSnapshotLocked(
                                withTelemetry.copy(
                                    status = ConnectionStatus.CONNECTED,
                                    reason = null,
                                    lowLatency = updatedLl,
                                ),
                            )
                        }
                        return Result.success(next)
                    } catch (ex: Exception) {
                        lastError = ex
                    } finally {
                        closeSocketQuietly(socket)
                    }
                }

                if (isManualToggle) {
                    synchronized(stateLock) {
                        val current = _snapshot.value
                        updateSnapshotLocked(
                            current.copy(
                                lowLatency = current.lowLatency.copy(pending = false),
                            ),
                        )
                    }
                }
                return Result.failure(lastError)
            }
        } finally {
            releaseWakeLock(wakeLock)
        }
    }

    private data class HandshakeResult(
        val ready: Boolean,
        val initialTelemetry: RedmiBudsProtocol.TelemetryReading?,
    )

    private sealed class TelemetryFetchResult {
        data class Received(val reading: RedmiBudsProtocol.TelemetryReading) : TelemetryFetchResult()
        data object Failed : TelemetryFetchResult()
    }

    private fun performHandshakeBlocking(
        socket: BluetoothSocket,
        decoder: RedmiBudsProtocol.FrameDecoder,
        timeoutMs: Long,
    ): HandshakeResult {
        val writeLock = Any()
        if (!writeToSocket(socket, RedmiBudsProtocol.HANDSHAKE_REQUEST, writeLock)) {
            return HandshakeResult(false, null)
        }

        val startMs = SystemClock.uptimeMillis()
        val deadlineMs = startMs + timeoutMs
        val fallbackSent = AtomicBoolean(false)

        val fallbackFuture: ScheduledFuture<*> = watchdogExecutor.schedule({
            if (fallbackSent.compareAndSet(false, true)) {
                writeToSocket(socket, RedmiBudsProtocol.BATTERY_REQUEST, writeLock)
            }
        }, HANDSHAKE_FALLBACK_DELAY_MS, TimeUnit.MILLISECONDS)

        val closeWatchdog: ScheduledFuture<*> = watchdogExecutor.schedule({
            closeSocketQuietly(socket)
        }, timeoutMs, TimeUnit.MILLISECONDS)

        try {
            val buf = ByteArray(512)
            val input = socket.inputStream
            while (SystemClock.uptimeMillis() < deadlineMs) {
                val read = input.read(buf)
                if (read < 0) {
                    break
                }
                if (read > 0) {
                    for (frame in decoder.push(buf, read)) {
                        when (val classified = RedmiBudsProtocol.classifyHandshakeFrame(frame)) {
                            RedmiBudsProtocol.HandshakeFrame.Ack -> {
                                fallbackSent.set(true)
                                return HandshakeResult(true, null)
                            }
                            is RedmiBudsProtocol.HandshakeFrame.Telemetry -> {
                                fallbackSent.set(true)
                                return HandshakeResult(true, classified.reading)
                            }
                            null -> {}
                        }
                    }
                }
            }
        } catch (_: IOException) {
            return HandshakeResult(false, null)
        } finally {
            fallbackFuture.cancel(false)
            closeWatchdog.cancel(false)
        }
        return HandshakeResult(false, null)
    }

    private fun fetchInitialTelemetryBlocking(
        socket: BluetoothSocket,
        decoder: RedmiBudsProtocol.FrameDecoder,
        timeoutMs: Long,
    ): TelemetryFetchResult {
        if (!writeToSocket(socket, RedmiBudsProtocol.BATTERY_REQUEST)) {
            return TelemetryFetchResult.Failed
        }

        val deadlineMs = SystemClock.uptimeMillis() + timeoutMs
        val closeWatchdog: ScheduledFuture<*> = watchdogExecutor.schedule({
            closeSocketQuietly(socket)
        }, timeoutMs, TimeUnit.MILLISECONDS)

        try {
            val buf = ByteArray(512)
            val input = socket.inputStream
            while (SystemClock.uptimeMillis() < deadlineMs) {
                val read = input.read(buf)
                if (read < 0) {
                    break
                }
                if (read > 0) {
                    for (frame in decoder.push(buf, read)) {
                        val reading = RedmiBudsProtocol.parseBatteryTelemetry(frame)
                        if (reading != null) {
                            return TelemetryFetchResult.Received(reading)
                        }
                    }
                }
            }
        } catch (_: IOException) {
            return TelemetryFetchResult.Failed
        } finally {
            closeWatchdog.cancel(false)
        }
        return TelemetryFetchResult.Failed
    }

    private fun sendLowLatencyOnDedicatedSocket(
        socket: BluetoothSocket,
        decoder: RedmiBudsProtocol.FrameDecoder,
        enabled: Boolean,
        timeoutMs: Long,
        onTelemetry: (RedmiBudsProtocol.TelemetryReading) -> Unit,
    ): RedmiBudsProtocol.LowLatencyAck? {
        val nextCounter = counter.incrementAndGet() and 0xFF
        val cmd = RedmiBudsProtocol.encodeLowLatencyCommand(nextCounter, enabled)
        if (!writeToSocket(socket, cmd)) {
            return null
        }

        val deadlineMs = SystemClock.uptimeMillis() + timeoutMs
        val closeWatchdog: ScheduledFuture<*> = watchdogExecutor.schedule({
            closeSocketQuietly(socket)
        }, timeoutMs, TimeUnit.MILLISECONDS)

        try {
            val buf = ByteArray(512)
            val input = socket.inputStream
            while (SystemClock.uptimeMillis() < deadlineMs) {
                val read = input.read(buf)
                if (read < 0) {
                    break
                }
                if (read > 0) {
                    for (frame in decoder.push(buf, read)) {
                        val telemetry = RedmiBudsProtocol.parseBatteryTelemetry(frame)
                        if (telemetry != null) {
                            onTelemetry(telemetry)
                            continue
                        }
                        val ack = RedmiBudsProtocol.parseLowLatencyAck(frame, nextCounter)
                        if (ack != null) {
                            return ack
                        }
                    }
                }
            }
        } catch (_: IOException) {
            return null
        } finally {
            closeWatchdog.cancel(false)
        }
        return null
    }

    @SuppressLint("MissingPermission")
    private fun openRfcommSocket(
        device: BluetoothDevice,
        strategy: ConnectStrategy,
        timeoutMs: Long,
        trackAsForeground: Boolean,
    ): BluetoothSocket? {
        val socket = createSocketForStrategy(device, strategy) ?: return null
        val connectDone = AtomicBoolean(false)
        if (trackAsForeground) {
            activeForegroundConnectingSocket.set(socket)
        }
        val watchdog = watchdogExecutor.schedule({
            if (connectDone.compareAndSet(false, true)) {
                if (trackAsForeground) {
                    activeForegroundConnectingSocket.compareAndSet(socket, null)
                }
                closeSocketQuietly(socket)
            }
        }, timeoutMs, TimeUnit.MILLISECONDS)

        return try {
            // Never call adapter.cancelDiscovery() because BLUETOOTH_SCAN is intentionally omitted.
            socket.connect()
            connectDone.set(true)
            watchdog.cancel(false)
            if (trackAsForeground) {
                activeForegroundConnectingSocket.compareAndSet(socket, null)
            }
            socket
        } catch (ex: Exception) {
            connectDone.set(true)
            watchdog.cancel(false)
            if (trackAsForeground) {
                activeForegroundConnectingSocket.compareAndSet(socket, null)
            }
            closeSocketQuietly(socket)
            Log.d(CTRL_TAG, "Strategy ${strategy.kind} failed: ${ex.message}")
            null
        }
    }

    private fun closeSocketQuietly(socket: BluetoothSocket?) {
        if (socket == null) return
        runCatching { socket.close() }
        lastRfcommCloseElapsedMs = SystemClock.elapsedRealtime()
    }

    private fun awaitRfcommCloseCooldown() {
        val lastClose = lastRfcommCloseElapsedMs
        if (lastClose <= 0L) return
        val elapsed = SystemClock.elapsedRealtime() - lastClose
        val remaining = RFCOMM_CLOSE_COOLDOWN_MS - elapsed
        if (remaining > 0L) {
            SystemClock.sleep(remaining)
        }
    }

    private fun writeToSocket(
        socket: BluetoothSocket,
        bytes: ByteArray,
        lock: Any? = null,
    ): Boolean {
        return try {
            if (lock != null) {
                synchronized(lock) {
                    socket.outputStream.write(bytes)
                    socket.outputStream.flush()
                }
            } else {
                socket.outputStream.write(bytes)
                socket.outputStream.flush()
            }
            true
        } catch (_: IOException) {
            false
        }
    }

    private fun closeForegroundSocketsOnly() {
        activeForegroundConnectingSocket.getAndSet(null)?.let { closeSocketQuietly(it) }
        activeForegroundSocket.getAndSet(null)?.let { closeSocketQuietly(it) }
    }

    private fun applyTelemetry(reading: RedmiBudsProtocol.TelemetryReading) {
        synchronized(stateLock) {
            lastTelemetryAtMs = SystemClock.elapsedRealtime()
            val next = EpochPolicy.applyTelemetryToSnapshot(
                base = _snapshot.value,
                reading = reading,
                fallbackCasePct = cachedLastCasePercentage,
                fallbackCaseUpdatedAt = cachedLastCaseUpdatedAt,
                nowSecs = System.currentTimeMillis() / 1000L,
            )
            updateSnapshotLocked(next)
        }
    }

    private fun markDisconnected(reason: DisconnectedReason): DeviceSnapshot {
        return synchronized(stateLock) {
            markDisconnectedLocked(reason)
        }
    }

    private fun markDisconnectedLocked(reason: DisconnectedReason): DeviceSnapshot {
        lastTelemetryAtMs = 0L
        val current = _snapshot.value
        val preservedPct = current.caseBattery.percentage ?: cachedLastCasePercentage
        val preservedTs = current.caseBattery.lastUpdatedAt ?: cachedLastCaseUpdatedAt
        epoch = EpochState(
            connected = false,
            lowLatencyEnabled = null,
            autoLowLatencyApplied = false,
            manualOverrideInEpoch = false,
            targetAddress = epoch.targetAddress,
        )
        store.saveEpochState(epoch)
        val next = DeviceSnapshot.disconnected(
            reason = reason,
            lastCasePct = preservedPct,
            lastCaseUpdatedAt = preservedTs,
        )
        return updateSnapshotLocked(next)
    }

    private fun updateSnapshotLocked(next: DeviceSnapshot): DeviceSnapshot {
        if (next.caseBattery.percentage != null) {
            cachedLastCasePercentage = next.caseBattery.percentage
            cachedLastCaseUpdatedAt = next.caseBattery.lastUpdatedAt
        }
        val current = _snapshot.value
        if (next != current) {
            _snapshot.value = next
        }

        val normalizedNext = normalizeForPersistence(next)
        val nowElapsed = SystemClock.elapsedRealtime()
        val durableChanged = hasDurableFieldChange(lastPersistedSnapshot, normalizedNext)
        val periodicLiveCaseFlush = normalizedNext.caseBattery.isLive &&
            normalizedNext.caseBattery.lastUpdatedAt != lastPersistedSnapshot.caseBattery.lastUpdatedAt &&
            (lastPersistedAtMs == 0L || (nowElapsed - lastPersistedAtMs) >= LIVE_CASE_PERSIST_INTERVAL_MS)

        if (durableChanged || periodicLiveCaseFlush) {
            store.saveSnapshot(normalizedNext)
            lastPersistedSnapshot = normalizedNext
            lastPersistedAtMs = nowElapsed
        }
        return next
    }

    private fun normalizeForPersistence(snapshot: DeviceSnapshot): DeviceSnapshot {
        val persistedStatus = if (snapshot.status == ConnectionStatus.CONNECTING) {
            ConnectionStatus.DISCONNECTED
        } else {
            snapshot.status
        }
        val persistedReason = if (persistedStatus == ConnectionStatus.DISCONNECTED) {
            snapshot.reason ?: DisconnectedReason.WAITING
        } else {
            snapshot.reason
        }
        return snapshot.copy(
            status = persistedStatus,
            reason = persistedReason,
            lowLatency = snapshot.lowLatency.copy(pending = false),
        )
    }

    private fun hasDurableFieldChange(prev: DeviceSnapshot, next: DeviceSnapshot): Boolean {
        if (prev.status != next.status) return true
        if (prev.reason != next.reason) return true
        if (prev.left != next.left) return true
        if (prev.right != next.right) return true
        if (prev.lowLatency.enabled != next.lowLatency.enabled) return true
        if (prev.caseBattery.percentage != next.caseBattery.percentage) return true
        if (prev.caseBattery.isCharging != next.caseBattery.isCharging) return true
        if (prev.caseBattery.isLive != next.caseBattery.isLive) return true
        if (!next.caseBattery.isLive && prev.caseBattery.lastUpdatedAt != next.caseBattery.lastUpdatedAt) {
            return true
        }
        return false
    }

    private fun bluetoothAdapter(): BluetoothAdapter? {
        val manager = appContext.getSystemService(Context.BLUETOOTH_SERVICE) as? BluetoothManager
        return manager?.adapter
    }

    private fun ensureProfileProxies(adapter: BluetoothAdapter? = bluetoothAdapter()) {
        if (adapter == null || !hasBluetoothPermission() || !adapter.isEnabled) {
            return
        }
        if (a2dpProxy.get() == null && a2dpProxyRequested.compareAndSet(false, true)) {
            val ok = runCatching {
                adapter.getProfileProxy(appContext, profileListener, BluetoothProfile.A2DP)
            }.getOrDefault(false)
            if (!ok) a2dpProxyRequested.set(false)
        }
        if (headsetProxy.get() == null && headsetProxyRequested.compareAndSet(false, true)) {
            val ok = runCatching {
                adapter.getProfileProxy(appContext, profileListener, BluetoothProfile.HEADSET)
            }.getOrDefault(false)
            if (!ok) headsetProxyRequested.set(false)
        }
    }

    @SuppressLint("MissingPermission")
    private fun findTargetDevice(adapter: BluetoothAdapter): BluetoothDevice? {
        val bonded = try {
            adapter.bondedDevices
        } catch (_: SecurityException) {
            return null
        } ?: return null

        var fallbackMatch: BluetoothDevice? = null
        for (device in bonded) {
            val name = runCatching { device.name }.getOrNull()?.trim()?.lowercase(Locale.ROOT) ?: continue
            if (name == TARGET_NAME_LOWER) {
                return device
            }
            if (fallbackMatch == null && name.contains(TARGET_NAME_LOWER)) {
                fallbackMatch = device
            }
        }
        return fallbackMatch
    }

    @SuppressLint("MissingPermission")
    private fun isTargetConnected(
        device: BluetoothDevice,
        adapter: BluetoothAdapter? = bluetoothAdapter(),
        awaitProxies: Boolean = false,
    ): Boolean {
        if (adapter != null && hasBluetoothPermission()) {
            val a2dpState = runCatching {
                adapter.getProfileConnectionState(BluetoothProfile.A2DP)
            }.getOrDefault(BluetoothAdapter.STATE_CONNECTED)
            val hfpState = runCatching {
                adapter.getProfileConnectionState(BluetoothProfile.HEADSET)
            }.getOrDefault(BluetoothAdapter.STATE_CONNECTED)
            if (a2dpState != BluetoothAdapter.STATE_CONNECTED &&
                hfpState != BluetoothAdapter.STATE_CONNECTED
            ) {
                return false
            }
        }

        val address = device.address
        if (isProfileConnectedToAddress(a2dpProxy.get(), address)) return true
        if (isProfileConnectedToAddress(headsetProxy.get(), address)) return true
        if (isAudioOutputTypeConnected(address, AudioDeviceInfo.TYPE_BLUETOOTH_A2DP) ||
            isAudioOutputTypeConnected(address, AudioDeviceInfo.TYPE_BLUETOOTH_SCO)
        ) {
            return true
        }

        if (awaitProxies && adapter != null && (a2dpProxy.get() == null || headsetProxy.get() == null)) {
            awaitProfileProxies(adapter, timeoutMs = 450L)
            if (isProfileConnectedToAddress(a2dpProxy.get(), address)) return true
            if (isProfileConnectedToAddress(headsetProxy.get(), address)) return true
        }
        return false
    }

    @SuppressLint("MissingPermission")
    private fun awaitProfileProxies(adapter: BluetoothAdapter, timeoutMs: Long) {
        if (Looper.myLooper() == Looper.getMainLooper()) {
            return
        }
        ensureProfileProxies(adapter)
        val a2dpConnected = runCatching {
            adapter.getProfileConnectionState(BluetoothProfile.A2DP) == BluetoothAdapter.STATE_CONNECTED
        }.getOrDefault(false)
        val hfpConnected = runCatching {
            adapter.getProfileConnectionState(BluetoothProfile.HEADSET) == BluetoothAdapter.STATE_CONNECTED
        }.getOrDefault(false)
        val deadline = SystemClock.uptimeMillis() + timeoutMs
        synchronized(proxyBindLock) {
            while ((a2dpConnected && a2dpProxy.get() == null) ||
                (hfpConnected && headsetProxy.get() == null)
            ) {
                val remaining = deadline - SystemClock.uptimeMillis()
                if (remaining <= 0L) {
                    break
                }
                runCatching { proxyBindLock.wait(remaining) }
            }
        }
    }

    @SuppressLint("MissingPermission")
    private fun isProfileConnectedToAddress(proxy: BluetoothProfile?, address: String): Boolean {
        if (proxy == null || !hasBluetoothPermission()) return false
        val devices = runCatching { proxy.connectedDevices }.getOrNull() ?: return false
        return devices.any { it.address.equals(address, ignoreCase = true) }
    }

    private fun isAudioOutputTypeConnected(address: String, audioType: Int): Boolean {
        val audioManager = appContext.getSystemService(Context.AUDIO_SERVICE) as? AudioManager
            ?: return false
        val outputs = runCatching {
            audioManager.getDevices(AudioManager.GET_DEVICES_OUTPUTS)
        }.getOrNull() ?: return false

        for (info in outputs) {
            if (info.type != audioType) continue
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.P) {
                val infoAddress = runCatching { info.address }.getOrNull()
                if (!infoAddress.isNullOrEmpty() && infoAddress != "00:00:00:00:00:00") {
                    if (infoAddress.equals(address, ignoreCase = true)) {
                        return true
                    }
                    continue
                }
            }
            val productName = info.productName?.toString()?.trim()?.lowercase(Locale.ROOT)
            if (productName != null &&
                (productName == TARGET_NAME_LOWER || productName.contains(TARGET_NAME_LOWER))
            ) {
                return true
            }
        }
        return false
    }

    @SuppressLint("MissingPermission")
    private fun orderedStrategies(device: BluetoothDevice): List<ConnectStrategy> {
        val uuidStrings = runCatching { device.uuids }
            .getOrNull()
            ?.map { it.uuid.toString() }
        return ConnectStrategyPlanner.plan(
            deviceUuids = uuidStrings,
            preferred = store.loadPreferredStrategy(),
        )
    }

    @SuppressLint("MissingPermission")
    private fun createSocketForStrategy(
        device: BluetoothDevice,
        strategy: ConnectStrategy,
    ): BluetoothSocket? {
        return when (strategy.kind) {
            ConnectStrategyPlanner.KIND_SPP_SECURE -> device.createRfcommSocketToServiceRecord(SPP_UUID)
            ConnectStrategyPlanner.KIND_SPP_INSECURE -> device.createInsecureRfcommSocketToServiceRecord(SPP_UUID)
            ConnectStrategyPlanner.KIND_UUID_SECURE -> {
                val parsed = runCatching { UUID.fromString(strategy.uuid ?: return null) }.getOrNull()
                    ?: return null
                device.createRfcommSocketToServiceRecord(parsed)
            }
            ConnectStrategyPlanner.KIND_UUID_INSECURE -> {
                val parsed = runCatching { UUID.fromString(strategy.uuid ?: return null) }.getOrNull()
                    ?: return null
                device.createInsecureRfcommSocketToServiceRecord(parsed)
            }
            ConnectStrategyPlanner.KIND_CHANNEL_6_SECURE -> invokeChannelReflection(device, "createRfcommSocket")
            ConnectStrategyPlanner.KIND_CHANNEL_6_INSECURE -> invokeChannelReflection(device, "createInsecureRfcommSocket")
            else -> null
        }
    }

    private fun invokeChannelReflection(device: BluetoothDevice, methodName: String): BluetoothSocket? {
        return try {
            val method = device.javaClass.getMethod(methodName, Int::class.javaPrimitiveType)
            method.invoke(device, RFCOMM_CHANNEL) as? BluetoothSocket
        } catch (_: Throwable) {
            null
        }
    }

    @SuppressLint("WakelockTimeout")
    private fun acquirePartialWakeLock(): PowerManager.WakeLock? {
        val pm = appContext.getSystemService(Context.POWER_SERVICE) as? PowerManager ?: return null
        return runCatching {
            pm.newWakeLock(PowerManager.PARTIAL_WAKE_LOCK, "debuds:bt-session").apply {
                setReferenceCounted(false)
                acquire(WAKE_LOCK_TIMEOUT_MS)
            }
        }.getOrNull()
    }

    private fun releaseWakeLock(wakeLock: PowerManager.WakeLock?) {
        if (wakeLock != null && wakeLock.isHeld) {
            runCatching { wakeLock.release() }
        }
    }
}
