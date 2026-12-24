package com.ky598.debuds

import android.app.Application
import android.app.UiModeManager
import android.bluetooth.BluetoothAdapter
import android.bluetooth.BluetoothDevice
import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.content.IntentFilter
import android.content.res.Configuration
import android.os.Build
import android.util.Log
import androidx.core.content.ContextCompat
import androidx.core.content.IntentCompat
import com.ky598.debuds.background.BatteryRefreshWorker
import com.ky598.debuds.background.ConnectRetryWorker
import com.ky598.debuds.background.LiveCompanionService
import com.ky598.debuds.protocol.ConnectionStatus
import com.ky598.debuds.protocol.ThemeMode
import com.ky598.debuds.protocol.toSurfaceChangeKey
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.collectLatest
import kotlinx.coroutines.flow.conflate
import kotlinx.coroutines.flow.distinctUntilChangedBy
import kotlinx.coroutines.flow.drop
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import java.util.concurrent.Executors

private const val APP_LOG_TAG = "DebudsApp"
private const val ACTION_BT_BATTERY_LEVEL_CHANGED = "android.bluetooth.device.action.BATTERY_LEVEL_CHANGED"
private const val USER_PRESENT_STALE_MS = 60_000L
private const val BT_BATTERY_EVENT_STALE_MS = 1_000L
private const val TRANSIENT_CONNECTING_DEBOUNCE_MS = 1200L

class DebudsApplication : Application() {
    lateinit var container: DebudsAppContainer
        private set

    private var lastUiNightMask: Int = Configuration.UI_MODE_NIGHT_UNDEFINED

    private val appScope = CoroutineScope(SupervisorJob() + Dispatchers.Default)

    private val refreshExecutor = Executors.newSingleThreadExecutor { r ->
        Thread(r, "debuds-surface-refresh").apply { isDaemon = true }
    }

    private val liveRefreshReceiver = object : BroadcastReceiver() {
        override fun onReceive(context: Context, intent: Intent?) {
            val action = intent?.action ?: return
            val controller = container.controller
            val surfaces = container.surfaceCoordinator
            if (!controller.store.isUserUnlocked()) {
                return
            }

            when (action) {
                Intent.ACTION_USER_PRESENT -> {
                    if (!BatteryRefreshWorker.hasActiveSurface(this@DebudsApplication)) {
                        return
                    }
                    refreshExecutor.execute {
                        val reconciled = controller.reconcileWithLiveBluetooth()
                        val shouldRefresh = controller.isTargetCurrentlyConnected() && (
                            reconciled.status != ConnectionStatus.CONNECTED ||
                                controller.isTelemetryStale(USER_PRESENT_STALE_MS)
                            )
                        if (shouldRefresh) {
                            controller.refreshBatteryInBackground(4500L)
                        }
                        surfaces.updateAllWidgets(this@DebudsApplication)
                        BatteryRefreshWorker.syncSchedule(
                            this@DebudsApplication,
                            controller.currentSnapshot(),
                        )
                    }
                }

                ACTION_BT_BATTERY_LEVEL_CHANGED -> {
                    if (!BatteryRefreshWorker.hasActiveSurface(this@DebudsApplication)) {
                        return
                    }
                    val device = IntentCompat.getParcelableExtra(
                        intent,
                        BluetoothDevice.EXTRA_DEVICE,
                        BluetoothDevice::class.java,
                    ) ?: return
                    if (!controller.isTargetDevice(device) ||
                        !controller.isTelemetryStale(BT_BATTERY_EVENT_STALE_MS)
                    ) {
                        return
                    }
                    refreshExecutor.execute {
                        controller.refreshBatteryInBackground(
                            maxBudgetMs = 4500L,
                            minStaleMs = BT_BATTERY_EVENT_STALE_MS,
                        )
                        surfaces.updateAllWidgets(this@DebudsApplication)
                    }
                }

                BluetoothAdapter.ACTION_STATE_CHANGED -> {
                    val state = intent.getIntExtra(
                        BluetoothAdapter.EXTRA_STATE,
                        BluetoothAdapter.ERROR,
                    )
                    if (state == BluetoothAdapter.STATE_OFF ||
                        state == BluetoothAdapter.STATE_TURNING_OFF
                    ) {
                        ConnectRetryWorker.cancel(this@DebudsApplication)
                        BatteryRefreshWorker.cancel(this@DebudsApplication)
                        LiveCompanionService.stop(this@DebudsApplication)
                        controller.onAdapterDisabled()
                    } else if (state == BluetoothAdapter.STATE_ON) {
                        refreshExecutor.execute {
                            controller.onAdapterEnabled()
                        }
                    }
                }
            }
        }
    }

    override fun onCreate() {
        super.onCreate()
        lastUiNightMask = resources.configuration.uiMode and Configuration.UI_MODE_NIGHT_MASK
        container = DebudsAppContainer(applicationContext)
        reconcilePersistedNightMode()
        observeControllerFlows()
        registerLiveRefreshReceiver()
    }

    private fun observeControllerFlows() {
        val controller = container.controller
        val surfaces = container.surfaceCoordinator

        appScope.launch {
            controller.snapshot
                .distinctUntilChangedBy { it.toSurfaceChangeKey() }
                .drop(1)
                .conflate()
                .collectLatest { snapshot ->
                    if (snapshot.status == ConnectionStatus.CONNECTING) {
                        delay(TRANSIENT_CONNECTING_DEBOUNCE_MS)
                    }
                    surfaces.updateAllWidgets(this@DebudsApplication)
                    surfaces.requestTileRefresh(this@DebudsApplication)
                    LiveCompanionService.refreshNotificationIfRunning(this@DebudsApplication)
                }
        }

        appScope.launch {
            controller.snapshot
                .distinctUntilChangedBy { it.status == ConnectionStatus.CONNECTED }
                .drop(1)
                .collect { snapshot ->
                    if (snapshot.status == ConnectionStatus.CONNECTED && controller.getLiveCompanion()) {
                        LiveCompanionService.start(this@DebudsApplication)
                    } else if (snapshot.status == ConnectionStatus.DISCONNECTED) {
                        LiveCompanionService.stop(this@DebudsApplication)
                    }
                    BatteryRefreshWorker.syncSchedule(this@DebudsApplication, snapshot)
                }
        }

        appScope.launch {
            controller.themeMode.drop(1).collect {
                withContext(Dispatchers.Main.immediate) {
                    reconcilePersistedNightMode()
                }
                surfaces.forceUpdateAllWidgets(this@DebudsApplication)
            }
        }
    }

    private fun registerLiveRefreshReceiver() {
        val filter = IntentFilter().apply {
            addAction(Intent.ACTION_USER_PRESENT)
            addAction(ACTION_BT_BATTERY_LEVEL_CHANGED)
            addAction(BluetoothAdapter.ACTION_STATE_CHANGED)
        }
        runCatching {
            ContextCompat.registerReceiver(
                this,
                liveRefreshReceiver,
                filter,
                ContextCompat.RECEIVER_EXPORTED,
            )
        }
    }

    override fun onConfigurationChanged(newConfig: Configuration) {
        super.onConfigurationChanged(newConfig)
        val nextNightMask = newConfig.uiMode and Configuration.UI_MODE_NIGHT_MASK
        if (nextNightMask != lastUiNightMask) {
            lastUiNightMask = nextNightMask
            container.surfaceCoordinator.forceUpdateAllWidgets(this)
            LiveCompanionService.refreshNotificationIfRunning(this, force = true)
        }
    }

    private fun reconcilePersistedNightMode() {
        if (Build.VERSION.SDK_INT < Build.VERSION_CODES.S) {
            return
        }
        val store = container.store
        if (!store.isUserUnlocked()) {
            return
        }
        val persistedMode = store.loadThemeMode()
        val appliedOsMode = store.loadAppliedOsNightMode()

        val currentUiNight =
            (resources.configuration.uiMode and Configuration.UI_MODE_NIGHT_MASK) ==
                Configuration.UI_MODE_NIGHT_YES
        val configMismatch =
            (persistedMode == ThemeMode.LIGHT && currentUiNight) ||
                (persistedMode == ThemeMode.DARK && !currentUiNight)
        val shouldApply = when {
            appliedOsMode == null -> persistedMode != ThemeMode.SYSTEM || configMismatch
            else -> appliedOsMode != persistedMode || configMismatch
        }
        if (!shouldApply) {
            if (appliedOsMode == null && persistedMode == ThemeMode.SYSTEM) {
                store.saveAppliedOsNightMode(persistedMode)
            }
            Log.d(
                APP_LOG_TAG,
                "OS night mode in sync (mode=$persistedMode, currentUiNight=$currentUiNight)",
            )
            return
        }

        val targetNightMode = when (persistedMode) {
            ThemeMode.LIGHT -> UiModeManager.MODE_NIGHT_NO
            ThemeMode.DARK -> UiModeManager.MODE_NIGHT_YES
            ThemeMode.SYSTEM -> UiModeManager.MODE_NIGHT_AUTO
        }
        val uiModeManager = getSystemService(Context.UI_MODE_SERVICE) as? UiModeManager
        if (uiModeManager != null) {
            uiModeManager.setApplicationNightMode(targetNightMode)
            store.saveAppliedOsNightMode(persistedMode)
        }
    }

    companion object {
        fun container(context: Context): DebudsAppContainer {
            return (context.applicationContext as DebudsApplication).container
        }
    }
}
