package com.ky598.debuds.background

import android.bluetooth.BluetoothA2dp
import android.bluetooth.BluetoothAdapter
import android.bluetooth.BluetoothDevice
import android.bluetooth.BluetoothHeadset
import android.bluetooth.BluetoothProfile
import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.os.Build
import android.util.Log
import androidx.core.content.IntentCompat
import com.ky598.debuds.DebudsApplication
import com.ky598.debuds.bluetooth.BackgroundConnectResult
import com.ky598.debuds.bluetooth.BudsController
import java.util.concurrent.Executors
import java.util.concurrent.TimeUnit
import java.util.concurrent.atomic.AtomicBoolean

private const val BT_EVENT_TAG = "DebudsBtEvent"
private const val ACTION_BATTERY_LEVEL_CHANGED = "android.bluetooth.device.action.BATTERY_LEVEL_CHANGED"
private const val GO_ASYNC_HARD_CAP_MS = 6500L
private const val FAST_CONNECT_BUDGET_MS = 5200L
private const val BATTERY_BROADCAST_MIN_INTERVAL_MS = 15_000L

/**
 * Manifest-registered BroadcastReceiver for Android's exempted Bluetooth connection broadcasts.
 * Executes a fast bounded connect window (capped well under the 10s ANR limit) and falls back to
 * an expedited WorkManager retry worker if RFCOMM isn't ready yet.
 */
class BluetoothEventReceiver : BroadcastReceiver() {
    override fun onReceive(context: Context, intent: Intent?) {
        val action = intent?.action ?: return
        val appContext = context.applicationContext
        val container = DebudsApplication.container(appContext)
        val controller = container.controller

        if (!controller.store.isUserUnlocked()) {
            return
        }

        when (action) {
            BluetoothAdapter.ACTION_STATE_CHANGED -> {
                val state = intent.getIntExtra(BluetoothAdapter.EXTRA_STATE, BluetoothAdapter.ERROR)
                if (state == BluetoothAdapter.STATE_OFF || state == BluetoothAdapter.STATE_TURNING_OFF) {
                    ConnectRetryWorker.cancel(appContext)
                    BatteryRefreshWorker.cancel(appContext)
                    controller.onAdapterDisabled()
                } else if (state == BluetoothAdapter.STATE_ON) {
                    runBoundedAsync(appContext) {
                        controller.onAdapterEnabled()
                    }
                }
            }

            BluetoothDevice.ACTION_ACL_CONNECTED -> {
                if (isBleTransport(intent)) {
                    return
                }
                val device = extractDevice(intent) ?: return
                if (!controller.isTargetDevice(device)) {
                    return
                }
                handleTargetConnected(appContext, controller, device.address)
            }

            BluetoothDevice.ACTION_ACL_DISCONNECTED -> {
                if (isBleTransport(intent)) {
                    return
                }
                val device = extractDevice(intent) ?: return
                if (!controller.isTargetDevice(device)) {
                    return
                }
                ConnectRetryWorker.cancel(appContext)
                BatteryRefreshWorker.cancel(appContext)
                controller.onDeviceDisconnected(device.address)
            }

            BluetoothA2dp.ACTION_CONNECTION_STATE_CHANGED -> {
                handleProfileChange(appContext, controller, intent, BluetoothProfile.A2DP)
            }

            BluetoothHeadset.ACTION_CONNECTION_STATE_CHANGED -> {
                handleProfileChange(appContext, controller, intent, BluetoothProfile.HEADSET)
            }

            ACTION_BATTERY_LEVEL_CHANGED -> {
                val device = extractDevice(intent) ?: return
                if (!controller.isTargetDevice(device)) {
                    return
                }
                if (!controller.isTelemetryStale(BATTERY_BROADCAST_MIN_INTERVAL_MS)) {
                    return
                }
                runBoundedAsync(appContext) {
                    controller.refreshBatteryInBackground(4500L)
                }
            }
        }
    }

    private fun handleProfileChange(
        appContext: Context,
        controller: BudsController,
        intent: Intent,
        profile: Int,
    ) {
        val device = extractDevice(intent) ?: return
        if (!controller.isTargetDevice(device)) {
            return
        }
        val state = intent.getIntExtra(BluetoothProfile.EXTRA_STATE, -1)
        when (state) {
            BluetoothProfile.STATE_CONNECTED -> {
                handleTargetConnected(appContext, controller, device.address)
            }
            BluetoothProfile.STATE_DISCONNECTED -> {
                if (controller.isOtherAudioProfileStillConnected(device.address, profile)) {
                    return
                }
                ConnectRetryWorker.cancel(appContext)
                BatteryRefreshWorker.cancel(appContext)
                controller.onDeviceDisconnected(device.address)
            }
        }
    }

    private fun handleTargetConnected(
        appContext: Context,
        controller: BudsController,
        address: String,
    ) {
        runBoundedAsync(appContext) {
            val outcome = controller.handleBackgroundConnectFast(address, FAST_CONNECT_BUDGET_MS)
            Log.d(BT_EVENT_TAG, "Fast connect outcome=$outcome for $address")
            if (outcome == BackgroundConnectResult.RETRY_NEEDED) {
                ConnectRetryWorker.enqueue(appContext, address)
            }
        }
    }

    private fun runBoundedAsync(appContext: Context, block: () -> Unit) {
        val pendingResult = goAsync()
        val finished = AtomicBoolean(false)

        fun finishOnce() {
            if (finished.compareAndSet(false, true)) {
                runCatching { pendingResult.finish() }
            }
        }

        val safetyFuture = safetyScheduler.schedule({
            Log.d(BT_EVENT_TAG, "goAsync safety cap reached; finishing receiver cleanly")
            finishOnce()
        }, GO_ASYNC_HARD_CAP_MS, TimeUnit.MILLISECONDS)

        receiverExecutor.execute {
            try {
                block()
            } catch (ex: Exception) {
                Log.d(BT_EVENT_TAG, "Receiver async work error: ${ex.message}")
            } finally {
                safetyFuture.cancel(false)
                finishOnce()
                runCatching {
                    DebudsApplication.container(appContext).surfaceCoordinator.updateAllWidgets(appContext)
                }
            }
        }
    }

    private fun extractDevice(intent: Intent): BluetoothDevice? {
        return IntentCompat.getParcelableExtra(
            intent,
            BluetoothDevice.EXTRA_DEVICE,
            BluetoothDevice::class.java,
        )
    }

    private fun isBleTransport(intent: Intent): Boolean {
        if (Build.VERSION.SDK_INT < Build.VERSION_CODES.TIRAMISU) {
            return false
        }
        val transport = intent.getIntExtra(
            BluetoothDevice.EXTRA_TRANSPORT,
            BluetoothDevice.TRANSPORT_AUTO,
        )
        return transport == BluetoothDevice.TRANSPORT_LE
    }

    companion object {
        private val receiverExecutor = Executors.newSingleThreadExecutor { r ->
            Thread(r, "debuds-bt-receiver").apply { isDaemon = true }
        }
        private val safetyScheduler = Executors.newSingleThreadScheduledExecutor { r ->
            Thread(r, "debuds-bt-receiver-cap").apply { isDaemon = true }
        }
    }
}
