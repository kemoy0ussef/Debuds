package com.ky598.debuds.surfaces

import android.annotation.SuppressLint
import android.app.PendingIntent
import android.content.ComponentName
import android.content.Context
import android.content.Intent
import android.graphics.drawable.Icon
import android.os.Build
import android.service.quicksettings.Tile
import android.service.quicksettings.TileService
import com.ky598.debuds.DebudsApplication
import com.ky598.debuds.MainActivity
import com.ky598.debuds.R
import com.ky598.debuds.background.BatteryRefreshWorker
import com.ky598.debuds.protocol.ConnectionStatus
import com.ky598.debuds.protocol.DeviceSnapshot
import com.ky598.debuds.protocol.DisconnectedReason
import com.ky598.debuds.protocol.EpochPolicy
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.NonCancellable
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.cancel
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext

private const val TILE_STALE_TELEMETRY_MS = 15_000L
private const val TILE_REFRESH_BUDGET_MS = 4500L

/**
 * Android Quick Settings tile letting the user glance at earbud battery/status
 * and toggle Low Latency Mode directly without leaving a game or app.
 */
class LowLatencyTileService : TileService() {
    private var tileScope: CoroutineScope? = null
    private val toggleScope = CoroutineScope(SupervisorJob() + Dispatchers.IO)

    @Volatile
    private var isListening = false

    override fun onTileAdded() {
        super.onTileAdded()
        val container = DebudsApplication.container(applicationContext)
        container.store.setQsTileAdded(true)
        BatteryRefreshWorker.syncSchedule(applicationContext, container.controller.currentSnapshot())
    }

    override fun onTileRemoved() {
        super.onTileRemoved()
        val container = DebudsApplication.container(applicationContext)
        container.store.setQsTileAdded(false)
        BatteryRefreshWorker.syncSchedule(applicationContext, container.controller.currentSnapshot())
    }

    override fun onStartListening() {
        super.onStartListening()
        isListening = true

        val container = DebudsApplication.container(applicationContext)
        val controller = container.controller
        container.store.setQsTileAdded(true)
        renderTile(controller.currentSnapshot())

        tileScope?.cancel()
        val scope = CoroutineScope(SupervisorJob() + Dispatchers.Main.immediate)
        tileScope = scope

        scope.launch {
            controller.snapshot.collect { snap ->
                renderTile(snap)
            }
        }

        scope.launch {
            withContext(Dispatchers.IO) {
                val reconciled = controller.reconcileWithLiveBluetooth()
                withContext(Dispatchers.Main.immediate) {
                    renderTile(reconciled)
                }

                val needsRefresh = controller.isTargetCurrentlyConnected() && (
                    reconciled.status != ConnectionStatus.CONNECTED ||
                        (reconciled.left == null && reconciled.right == null) ||
                        controller.isTelemetryStale(TILE_STALE_TELEMETRY_MS)
                    )
                if (needsRefresh) {
                    controller.refreshBatteryInBackground(TILE_REFRESH_BUDGET_MS)
                    val updated = controller.currentSnapshot()
                    container.surfaceCoordinator.updateAllWidgets(applicationContext)
                    withContext(Dispatchers.Main.immediate) {
                        renderTile(updated)
                    }
                }
                BatteryRefreshWorker.syncSchedule(applicationContext, controller.currentSnapshot())
            }
        }
    }

    override fun onStopListening() {
        isListening = false
        tileScope?.cancel()
        tileScope = null
        super.onStopListening()
    }

    override fun onDestroy() {
        isListening = false
        tileScope?.cancel()
        tileScope = null
        toggleScope.cancel()
        super.onDestroy()
    }

    override fun onClick() {
        super.onClick()
        val container = DebudsApplication.container(applicationContext)
        val controller = container.controller
        val snapshot = controller.currentSnapshot()

        if (snapshot.status != ConnectionStatus.CONNECTED) {
            if (snapshot.reason == DisconnectedReason.PERMISSION_REQUIRED) {
                openDebudsSafely()
            }
            return
        }

        if (snapshot.lowLatency.pending) {
            return
        }

        val targetEnabled = snapshot.lowLatency.enabled != true
        renderTile(
            snapshot.copy(
                lowLatency = snapshot.lowLatency.copy(pending = true),
            ),
        )

        val appContext = applicationContext
        toggleScope.launch {
            withContext(NonCancellable) {
                controller.setLowLatencySync(targetEnabled)
                container.surfaceCoordinator.updateAllWidgets(appContext)
            }
            if (isListening) {
                withContext(Dispatchers.Main.immediate) {
                    if (isListening) {
                        renderTile(controller.currentSnapshot())
                    }
                }
            }
        }
    }

    private fun renderTile(snapshot: DeviceSnapshot) {
        if (!isListening) {
            return
        }
        val tile = qsTile ?: return
        tile.icon = Icon.createWithResource(this, R.drawable.ic_qs_low_latency)
        tile.label = getString(R.string.qs_tile_low_latency_label)
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q) {
            tile.subtitle = EpochPolicy.formatTileSubtitle(snapshot)
        }
        tile.state = when {
            snapshot.status == ConnectionStatus.DISCONNECTED &&
                snapshot.reason == DisconnectedReason.PERMISSION_REQUIRED -> Tile.STATE_INACTIVE
            snapshot.status != ConnectionStatus.CONNECTED -> Tile.STATE_UNAVAILABLE
            snapshot.lowLatency.enabled == true -> Tile.STATE_ACTIVE
            else -> Tile.STATE_INACTIVE
        }
        tile.updateTile()
    }

    @SuppressLint("StartActivityAndCollapseDeprecated")
    private fun openDebudsSafely() {
        val intent = Intent(this, MainActivity::class.java).apply {
            action = Intent.ACTION_MAIN
            addCategory(Intent.CATEGORY_LAUNCHER)
            flags = Intent.FLAG_ACTIVITY_NEW_TASK or Intent.FLAG_ACTIVITY_SINGLE_TOP
        }
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.UPSIDE_DOWN_CAKE) {
            val pendingIntent = PendingIntent.getActivity(
                this,
                401,
                intent,
                PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE,
            )
            startActivityAndCollapse(pendingIntent)
        } else {
            @Suppress("DEPRECATION")
            startActivityAndCollapse(intent)
        }
    }

    companion object {
        fun requestRefresh(context: Context) {
            runCatching {
                requestListeningState(
                    context.applicationContext,
                    ComponentName(context.applicationContext, LowLatencyTileService::class.java),
                )
            }
        }
    }
}
