package com.ky598.debuds.surfaces

import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import com.ky598.debuds.DebudsApplication
import com.ky598.debuds.protocol.ConnectionStatus
import java.util.concurrent.Executors
import java.util.concurrent.TimeUnit
import java.util.concurrent.atomic.AtomicBoolean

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
        val pendingResult = goAsync()
        val finished = AtomicBoolean(false)

        fun finishOnce() {
            if (finished.compareAndSet(false, true)) {
                runCatching { pendingResult.finish() }
            }
        }

        val safetyFuture = safetyScheduler.schedule({ finishOnce() }, WIDGET_ACTION_CAP_MS, TimeUnit.MILLISECONDS)

        actionExecutor.execute {
            try {
                controller.setLowLatencySync(targetEnabled)
                container.surfaceCoordinator.updateAllWidgets(appContext)
                container.surfaceCoordinator.requestTileRefresh(appContext)
            } finally {
                safetyFuture.cancel(false)
                finishOnce()
            }
        }
    }

    companion object {
        const val ACTION_TOGGLE_LOW_LATENCY = "com.ky598.debuds.action.TOGGLE_LOW_LATENCY"
        const val ACTION_NO_OP = "com.ky598.debuds.action.WIDGET_NO_OP"

        private val actionExecutor = Executors.newSingleThreadExecutor { r ->
            Thread(r, "debuds-widget-action").apply { isDaemon = true }
        }
        private val safetyScheduler = Executors.newSingleThreadScheduledExecutor { r ->
            Thread(r, "debuds-widget-action-cap").apply { isDaemon = true }
        }
    }
}
