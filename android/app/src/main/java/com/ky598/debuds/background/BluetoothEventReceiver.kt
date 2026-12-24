package com.ky598.debuds.background

import android.bluetooth.BluetoothA2dp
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

private const val BT_EVENT_TAG = "DebudsBtEvent"
private const val GO_ASYNC_HARD_CAP_MS = 6500L
private const val FAST_CONNECT_BUDGET_MS = 5200L
private const val VENDOR_EVENT_STALE_MS = 1_000L
private const val VENDOR_EVENT_HARD_CAP_MS = 5500L
private const val VENDOR_EVENT_REFRESH_BUDGET_MS = 4500L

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
                LiveCompanionService.stop(appContext)
                controller.onDeviceDisconnected(device.address)
            }

            BluetoothA2dp.ACTION_CONNECTION_STATE_CHANGED -> {
                handleProfileChange(appContext, controller, intent, BluetoothProfile.A2DP)
            }

            BluetoothHeadset.ACTION_CONNECTION_STATE_CHANGED -> {
                handleProfileChange(appContext, controller, intent, BluetoothProfile.HEADSET)
            }

            BluetoothHeadset.ACTION_VENDOR_SPECIFIC_HEADSET_EVENT -> {
                handleVendorSpecificEvent(appContext, controller, intent)
            }
        }
    }

    private fun handleVendorSpecificEvent(
        appContext: Context,
        controller: BudsController,
        intent: Intent,
    ) {
        if (!BatteryRefreshWorker.hasActiveSurface(appContext)) {
            return
        }
        val device = extractDevice(intent) ?: return
        if (!controller.isTargetDevice(device)) {
            return
        }
        val cmd = intent.getStringExtra(BluetoothHeadset.EXTRA_VENDOR_SPECIFIC_HEADSET_EVENT_CMD)
        val isBatteryEvent = cmd.isNullOrBlank() ||
            cmd.equals("+IPHONEACCEV", ignoreCase = true) ||
            cmd.equals("IPHONEACCEV", ignoreCase = true)
        if (!isBatteryEvent) {
            return
        }
        if (!controller.isTelemetryStale(VENDOR_EVENT_STALE_MS)) {
            return
        }
        BoundedReceiverRunner.run(
            receiver = this,
            tag = BT_EVENT_TAG,
            hardCapMs = VENDOR_EVENT_HARD_CAP_MS,
        ) {
            controller.refreshBatteryInBackground(
                maxBudgetMs = VENDOR_EVENT_REFRESH_BUDGET_MS,
                minStaleMs = VENDOR_EVENT_STALE_MS,
            )
            val surfaces = DebudsApplication.container(appContext).surfaceCoordinator
            surfaces.updateAllWidgets(appContext)
            surfaces.requestTileRefresh(appContext)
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
                LiveCompanionService.stop(appContext)
                controller.onDeviceDisconnected(device.address)
            }
        }
    }

    private fun handleTargetConnected(
        appContext: Context,
        controller: BudsController,
        address: String,
    ) {
        if (controller.getLiveCompanion()) {
            LiveCompanionService.start(appContext)
        }
        BoundedReceiverRunner.run(
            receiver = this,
            tag = BT_EVENT_TAG,
            hardCapMs = GO_ASYNC_HARD_CAP_MS,
            onFinally = {
                DebudsApplication.container(appContext).surfaceCoordinator.updateAllWidgets(appContext)
            },
        ) {
            val outcome = controller.handleBackgroundConnectFast(address, FAST_CONNECT_BUDGET_MS)
            Log.d(BT_EVENT_TAG, "Fast connect outcome=$outcome for $address")
            if (outcome == BackgroundConnectResult.RETRY_NEEDED) {
                ConnectRetryWorker.enqueue(appContext, address)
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
}
