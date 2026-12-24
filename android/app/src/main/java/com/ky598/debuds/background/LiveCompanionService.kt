package com.ky598.debuds.background

import android.Manifest
import android.app.Service
import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import android.content.pm.ServiceInfo
import android.os.Build
import android.os.IBinder
import android.util.Log
import androidx.core.app.ServiceCompat
import androidx.core.content.ContextCompat
import com.ky598.debuds.DebudsApplication
import com.ky598.debuds.protocol.ConnectionStatus
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.cancel
import kotlinx.coroutines.flow.collectLatest
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext

private const val LIVE_SERVICE_TAG = "DebudsLiveSvc"

/**
 * Opt-in connectedDevice Foreground Service that holds a live RFCOMM lease while
 * the earbuds are connected, providing instant updates via a silent ongoing notification.
 */
class LiveCompanionService : Service() {

    private val serviceScope = CoroutineScope(SupervisorJob() + Dispatchers.Default)
    private var observerJob: Job? = null

    override fun onBind(intent: Intent?): IBinder? = null

    override fun onCreate() {
        super.onCreate()
        LiveCompanionNotification.ensureChannel(applicationContext)
    }

    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        val appContext = applicationContext
        val container = DebudsApplication.container(appContext)
        val controller = container.controller

        val initialSnapshot = controller.currentSnapshot()
        val notification = LiveCompanionNotification.buildNotification(appContext, initialSnapshot)
        val startedForeground = runCatching {
            val fgsType = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q) {
                ServiceInfo.FOREGROUND_SERVICE_TYPE_CONNECTED_DEVICE
            } else {
                0
            }
            ServiceCompat.startForeground(
                this,
                LiveCompanionNotification.NOTIFICATION_ID,
                notification,
                fgsType,
            )
            LiveCompanionNotification.recordRendered(initialSnapshot)
        }.onFailure { ex ->
            Log.w(LIVE_SERVICE_TAG, "Unable to enter foreground: ${ex.message}")
        }.isSuccess

        if (!startedForeground) {
            stopSelf()
            return START_NOT_STICKY
        }

        if (!controller.store.isUserUnlocked() ||
            !controller.getLiveCompanion() ||
            !controller.hasBluetoothPermission() ||
            !hasNotificationPermission(appContext)
        ) {
            stopSelf()
            return START_NOT_STICKY
        }

        isRunning = true
        BatteryRefreshWorker.cancel(appContext)
        controller.setLiveServiceActive(true)

        if (observerJob == null) {
            observerJob = serviceScope.launch {
                val connected = withContext(Dispatchers.IO) {
                    controller.isTargetCurrentlyConnected()
                }
                if (!connected) {
                    withContext(Dispatchers.Main) {
                        stopSelf()
                    }
                    return@launch
                }

                controller.snapshot.collectLatest { snapshot ->
                    if (snapshot.status == ConnectionStatus.DISCONNECTED) {
                        val stillConnected = withContext(Dispatchers.IO) {
                            controller.isTargetCurrentlyConnected()
                        }
                        if (!stillConnected) {
                            withContext(Dispatchers.Main) {
                                ServiceCompat.stopForeground(
                                    this@LiveCompanionService,
                                    ServiceCompat.STOP_FOREGROUND_REMOVE,
                                )
                                stopSelf()
                            }
                            return@collectLatest
                        }
                    }
                    LiveCompanionNotification.notifyIfChanged(appContext, snapshot)
                }
            }
        }

        return START_NOT_STICKY
    }

    override fun onDestroy() {
        isRunning = false
        observerJob?.cancel()
        observerJob = null
        serviceScope.cancel()
        LiveCompanionNotification.clearRenderCache()

        val appContext = applicationContext
        val controller = DebudsApplication.container(appContext).controller
        controller.setLiveServiceActive(false)
        BatteryRefreshWorker.syncSchedule(appContext, controller.currentSnapshot())
        super.onDestroy()
    }

    companion object {
        @Volatile
        var isRunning: Boolean = false
            private set

        fun hasNotificationPermission(context: Context): Boolean {
            return if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) {
                ContextCompat.checkSelfPermission(
                    context,
                    Manifest.permission.POST_NOTIFICATIONS,
                ) == PackageManager.PERMISSION_GRANTED
            } else {
                true
            }
        }

        fun start(context: Context) {
            val appContext = context.applicationContext
            val controller = DebudsApplication.container(appContext).controller
            if (!controller.store.isUserUnlocked() ||
                !controller.getLiveCompanion() ||
                !controller.hasBluetoothPermission() ||
                !hasNotificationPermission(appContext)
            ) {
                return
            }
            val intent = Intent(appContext, LiveCompanionService::class.java)
            runCatching {
                ContextCompat.startForegroundService(appContext, intent)
            }.onFailure { ex ->
                Log.w(LIVE_SERVICE_TAG, "Unable to start LiveCompanionService: ${ex.message}")
            }
        }

        fun stop(context: Context) {
            val appContext = context.applicationContext
            runCatching {
                appContext.stopService(Intent(appContext, LiveCompanionService::class.java))
            }
        }

        fun refreshNotificationIfRunning(context: Context, force: Boolean = false) {
            if (!isRunning) {
                return
            }
            val appContext = context.applicationContext
            val controller = DebudsApplication.container(appContext).controller
            LiveCompanionNotification.notifyIfChanged(
                context = appContext,
                snapshot = controller.currentSnapshot(),
                force = force,
            )
        }
    }
}
