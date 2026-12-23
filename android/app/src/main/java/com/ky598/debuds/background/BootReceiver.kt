package com.ky598.debuds.background

import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import com.ky598.debuds.DebudsApplication
import com.ky598.debuds.bluetooth.BackgroundConnectResult
import java.util.concurrent.Executors
import java.util.concurrent.TimeUnit
import java.util.concurrent.atomic.AtomicBoolean

private const val BOOT_ASYNC_CAP_MS = 6500L
private const val BOOT_FAST_CONNECT_BUDGET_MS = 5000L

/**
 * Reconciles persisted state after device reboot (once user-unlocked) or app upgrade.
 * Intentionally does NOT subscribe to LOCKED_BOOT_COMPLETED to avoid credential-encrypted storage crashes.
 */
class BootReceiver : BroadcastReceiver() {
    override fun onReceive(context: Context, intent: Intent?) {
        val action = intent?.action ?: return
        if (action != Intent.ACTION_BOOT_COMPLETED && action != Intent.ACTION_MY_PACKAGE_REPLACED) {
            return
        }

        val appContext = context.applicationContext
        val container = DebudsApplication.container(appContext)
        val controller = container.controller
        if (!controller.store.isUserUnlocked()) {
            return
        }

        val pendingResult = goAsync()
        val finished = AtomicBoolean(false)

        fun finishOnce() {
            if (finished.compareAndSet(false, true)) {
                runCatching { pendingResult.finish() }
            }
        }

        val safetyFuture = bootScheduler.schedule({ finishOnce() }, BOOT_ASYNC_CAP_MS, TimeUnit.MILLISECONDS)

        bootExecutor.execute {
            try {
                controller.reconcileWithLiveBluetooth()
                if (controller.isTargetCurrentlyConnected()) {
                    val outcome = controller.handleBackgroundConnectFast(null, BOOT_FAST_CONNECT_BUDGET_MS)
                    if (outcome == BackgroundConnectResult.RETRY_NEEDED) {
                        ConnectRetryWorker.enqueue(appContext, null)
                    }
                }
                container.surfaceCoordinator.updateAllWidgets(appContext)
                container.surfaceCoordinator.requestTileRefresh(appContext)
            } finally {
                safetyFuture.cancel(false)
                finishOnce()
            }
        }
    }

    companion object {
        private val bootExecutor = Executors.newSingleThreadExecutor { r ->
            Thread(r, "debuds-boot-receiver").apply { isDaemon = true }
        }
        private val bootScheduler = Executors.newSingleThreadScheduledExecutor { r ->
            Thread(r, "debuds-boot-cap").apply { isDaemon = true }
        }
    }
}
