package com.ky598.debuds.surfaces

import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import com.ky598.debuds.DebudsApplication
import com.ky598.debuds.background.BoundedReceiverRunner
import com.ky598.debuds.protocol.ConnectionStatus

private const val WIDGET_ACTION_TAG = "DebudsWidgetAction"
private const val WIDGET_ACTION_CAP_MS = 6500L

/**
 * Handles direct one-tap widget actions (Low Latency toggle) without launching the main app.
 * Invoked exclusively via explicit ComponentName + FLAG_IMMUTABLE PendingIntents.
 */
class WidgetActionReceiver : BroadcastReceiver() {
    override fun onReceive(context: Context, intent: Intent?) {
        val action = intent?.action ?: return
        if (action != ACTION_TOGGLE_LOW_LATENCY) {
            return
        }

        val appContext = context.applicationContext
        val container = DebudsApplication.container(appContext)
        val controller = container.controller
        if (!controller.store.isUserUnlocked()) {
            return
        }

        val current = controller.currentSnapshot()
        if (current.status != ConnectionStatus.CONNECTED || current.lowLatency.pending) {
            return
        }

        val targetEnabled = current.lowLatency.enabled != true
        BoundedReceiverRunner.run(
            receiver = this,
            tag = WIDGET_ACTION_TAG,
            hardCapMs = WIDGET_ACTION_CAP_MS,
        ) {
            controller.setLowLatencySync(targetEnabled)
            container.surfaceCoordinator.updateAllWidgets(appContext)
            container.surfaceCoordinator.requestTileRefresh(appContext)
        }
    }

    companion object {
        const val ACTION_TOGGLE_LOW_LATENCY = "com.ky598.debuds.action.TOGGLE_LOW_LATENCY"
        const val ACTION_NO_OP = "com.ky598.debuds.action.WIDGET_NO_OP"
    }
}
