package com.ky598.debuds.background

import android.content.Context
import androidx.work.CoroutineWorker
import androidx.work.ExistingPeriodicWorkPolicy
import androidx.work.ExistingWorkPolicy
import androidx.work.OneTimeWorkRequestBuilder
import androidx.work.PeriodicWorkRequestBuilder
import androidx.work.WorkManager
import androidx.work.WorkerParameters
import com.ky598.debuds.DebudsApplication
import com.ky598.debuds.protocol.ConnectionStatus
import com.ky598.debuds.protocol.DeviceSnapshot
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import java.util.concurrent.TimeUnit

private const val UNIQUE_PERIODIC_REFRESH_WORK_NAME = "debuds_widget_battery_refresh"
private const val UNIQUE_QUICK_REFRESH_WORK_NAME = "debuds_widget_battery_refresh_soon"
private const val UNIQUE_IMMEDIATE_REFRESH_WORK_NAME = "debuds_widget_battery_refresh_now"
private const val QUICK_REFRESH_INTERVAL_MINUTES = 5L
private const val PERIODIC_SAFETY_INTERVAL_MINUTES = 15L

/**
 * Background battery refresh scheduled ONLY while the earbuds are connected AND at least one
 * widget or the Quick Settings tile is active. Uses a 5-minute chained OneTimeWorkRequest
 * backed by a 15-minute periodic safety net, and cancels everything immediately on disconnect.
 */
class BatteryRefreshWorker(
    appContext: Context,
    params: WorkerParameters,
) : CoroutineWorker(appContext, params) {

    override suspend fun doWork(): Result = withContext(Dispatchers.IO) {
        val container = DebudsApplication.container(applicationContext)
        val controller = container.controller
        val surfaces = container.surfaceCoordinator

        if (!controller.store.isUserUnlocked()) {
            return@withContext Result.success()
        }
        if (LiveCompanionService.isRunning || controller.isLiveServiceActive()) {
            cancel(applicationContext)
            return@withContext Result.success()
        }
        if (!hasActiveSurface(applicationContext)) {
            cancel(applicationContext)
            return@withContext Result.success()
        }
        if (!controller.isTargetCurrentlyConnected()) {
            controller.reconcileWithLiveBluetooth()
            surfaces.updateAllWidgets(applicationContext)
            cancel(applicationContext)
            return@withContext Result.success()
        }

        controller.refreshBatteryInBackground(6000L)
        surfaces.updateAllWidgets(applicationContext)

        if (!LiveCompanionService.isRunning &&
            !controller.isLiveServiceActive() &&
            controller.isTargetCurrentlyConnected() &&
            hasActiveSurface(applicationContext)
        ) {
            enqueueQuickRefresh(applicationContext, ExistingWorkPolicy.REPLACE)
        } else {
            cancel(applicationContext)
        }
        Result.success()
    }

    companion object {
        private val scheduleLock = Any()
        private var lastScheduledState: Boolean? = null

        fun hasActiveSurface(context: Context): Boolean {
            val appContext = context.applicationContext
            val container = DebudsApplication.container(appContext)
            return container.surfaceCoordinator.hasAnyWidgets(appContext) ||
                container.store.isQsTileAdded()
        }

        fun syncSchedule(context: Context, snapshot: DeviceSnapshot) {
            val appContext = context.applicationContext
            val controller = DebudsApplication.container(appContext).controller
            val liveServiceActive = LiveCompanionService.isRunning || controller.isLiveServiceActive()
            val shouldRun = !liveServiceActive &&
                snapshot.status == ConnectionStatus.CONNECTED &&
                hasActiveSurface(appContext)
            synchronized(scheduleLock) {
                if (lastScheduledState == shouldRun) {
                    return
                }
            }
            if (shouldRun) {
                enqueue(appContext)
            } else {
                cancel(appContext)
            }
        }

        fun enqueue(context: Context) {
            val appContext = context.applicationContext
            val periodic = PeriodicWorkRequestBuilder<BatteryRefreshWorker>(
                PERIODIC_SAFETY_INTERVAL_MINUTES,
                TimeUnit.MINUTES,
            )
                .setInitialDelay(PERIODIC_SAFETY_INTERVAL_MINUTES, TimeUnit.MINUTES)
                .build()

            runCatching {
                WorkManager.getInstance(appContext).enqueueUniquePeriodicWork(
                    UNIQUE_PERIODIC_REFRESH_WORK_NAME,
                    ExistingPeriodicWorkPolicy.KEEP,
                    periodic,
                )
            }
            enqueueQuickRefresh(appContext, ExistingWorkPolicy.KEEP)
            synchronized(scheduleLock) {
                lastScheduledState = true
            }
        }

        fun enqueueImmediateIfStale(context: Context, maxAgeMs: Long = 60_000L) {
            val appContext = context.applicationContext
            val controller = DebudsApplication.container(appContext).controller
            if (LiveCompanionService.isRunning ||
                controller.isLiveServiceActive() ||
                !controller.store.isUserUnlocked() ||
                controller.currentSnapshot().status != ConnectionStatus.CONNECTED ||
                !hasActiveSurface(appContext) ||
                !controller.isTelemetryStale(maxAgeMs)
            ) {
                return
            }
            val request = OneTimeWorkRequestBuilder<BatteryRefreshWorker>().build()
            runCatching {
                WorkManager.getInstance(appContext).enqueueUniqueWork(
                    UNIQUE_IMMEDIATE_REFRESH_WORK_NAME,
                    ExistingWorkPolicy.KEEP,
                    request,
                )
            }
        }

        private fun enqueueQuickRefresh(context: Context, policy: ExistingWorkPolicy) {
            val request = OneTimeWorkRequestBuilder<BatteryRefreshWorker>()
                .setInitialDelay(QUICK_REFRESH_INTERVAL_MINUTES, TimeUnit.MINUTES)
                .build()

            runCatching {
                WorkManager.getInstance(context.applicationContext).enqueueUniqueWork(
                    UNIQUE_QUICK_REFRESH_WORK_NAME,
                    policy,
                    request,
                )
            }
        }

        fun cancel(context: Context) {
            synchronized(scheduleLock) {
                lastScheduledState = false
            }
            runCatching {
                val wm = WorkManager.getInstance(context.applicationContext)
                wm.cancelUniqueWork(UNIQUE_PERIODIC_REFRESH_WORK_NAME)
                wm.cancelUniqueWork(UNIQUE_QUICK_REFRESH_WORK_NAME)
                wm.cancelUniqueWork(UNIQUE_IMMEDIATE_REFRESH_WORK_NAME)
            }
        }
    }
}
