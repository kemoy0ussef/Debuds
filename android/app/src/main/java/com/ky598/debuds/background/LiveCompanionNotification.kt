package com.ky598.debuds.background

import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.content.ComponentName
import android.content.Context
import android.content.Intent
import android.os.Build
import android.view.View
import android.widget.RemoteViews
import androidx.core.app.NotificationCompat
import com.ky598.debuds.MainActivity
import com.ky598.debuds.R
import com.ky598.debuds.protocol.ConnectionStatus
import com.ky598.debuds.protocol.DeviceSnapshot
import com.ky598.debuds.surfaces.WidgetActionReceiver

/**
 * Pure JVM-testable deduplication key for Live Companion notifications.
 * Deliberately excludes `caseBattery.lastUpdatedAt` so ticking timestamps never trigger
 * redundant NotificationManager.notify() IPC calls.
 */
data class NotificationRenderKey(
    val status: ConnectionStatus,
    val leftPercentage: Int?,
    val leftCharging: Boolean,
    val rightPercentage: Int?,
    val rightCharging: Boolean,
    val casePercentage: Int?,
    val caseCharging: Boolean,
    val caseIsLive: Boolean,
    val lowLatencyEnabled: Boolean?,
    val lowLatencyPending: Boolean,
) {
    companion object {
        fun from(snapshot: DeviceSnapshot): NotificationRenderKey {
            return NotificationRenderKey(
                status = snapshot.status,
                leftPercentage = snapshot.left?.percentage,
                leftCharging = snapshot.left?.isCharging == true,
                rightPercentage = snapshot.right?.percentage,
                rightCharging = snapshot.right?.isCharging == true,
                casePercentage = snapshot.caseBattery.percentage,
                caseCharging = snapshot.caseBattery.isCharging,
                caseIsLive = snapshot.caseBattery.isLive,
                lowLatencyEnabled = snapshot.lowLatency.enabled,
                lowLatencyPending = snapshot.lowLatency.pending,
            )
        }
    }
}

/**
 * Pure JVM-testable cache preventing redundant NotificationManager.notify() calls.
 */
class NotificationRenderCache {
    private val lock = Any()
    private var lastKey: NotificationRenderKey? = null

    fun shouldNotify(key: NotificationRenderKey): Boolean {
        synchronized(lock) {
            if (lastKey == key) {
                return false
            }
            lastKey = key
            return true
        }
    }

    fun record(key: NotificationRenderKey) {
        synchronized(lock) {
            lastKey = key
        }
    }

    fun clear() {
        synchronized(lock) {
            lastKey = null
        }
    }
}

/**
 * Builds and updates the silent ongoing Live Companion notification.
 * Custom views deliberately omit in-app Light/Dark overrides so SystemUI resolves
 * adaptive day/night colors using the OS system theme.
 */
object LiveCompanionNotification {
    const val CHANNEL_ID = "debuds_live_companion_v2"
    private const val LEGACY_CHANNEL_ID = "debuds_live_companion"
    const val NOTIFICATION_ID = 1001
    private const val REQUEST_CODE_OPEN_APP = 500
    private const val REQUEST_CODE_TOGGLE_LOW_LATENCY = 501
    private const val REQUEST_CODE_NO_OP = 502

    private val renderCache = NotificationRenderCache()

    fun ensureChannel(context: Context) {
        if (Build.VERSION.SDK_INT < Build.VERSION_CODES.O) {
            return
        }
        val manager = context.getSystemService(Context.NOTIFICATION_SERVICE) as? NotificationManager
            ?: return
        if (manager.getNotificationChannel(LEGACY_CHANNEL_ID) != null) {
            manager.deleteNotificationChannel(LEGACY_CHANNEL_ID)
        }
        val existing = manager.getNotificationChannel(CHANNEL_ID)
        if (existing != null) {
            return
        }
        val channel = NotificationChannel(
            CHANNEL_ID,
            context.getString(R.string.control_live_companion),
            NotificationManager.IMPORTANCE_MIN,
        ).apply {
            setSound(null, null)
            enableLights(false)
            enableVibration(false)
            setShowBadge(false)
            lockscreenVisibility = NotificationCompat.VISIBILITY_PUBLIC
        }
        manager.createNotificationChannel(channel)
    }

    fun formatNotificationSummary(snapshot: DeviceSnapshot): String {
        return when (snapshot.status) {
            ConnectionStatus.CONNECTING -> "Connecting…"
            ConnectionStatus.DISCONNECTED -> "Disconnected"
            ConnectionStatus.CONNECTED -> {
                val left = formatCompactReading(snapshot.left?.percentage, snapshot.left?.isCharging == true)
                val case = formatCompactReading(
                    snapshot.caseBattery.percentage,
                    snapshot.caseBattery.isLive && snapshot.caseBattery.isCharging,
                )
                val right = formatCompactReading(snapshot.right?.percentage, snapshot.right?.isCharging == true)
                "L $left · C $case · R $right"
            }
        }
    }

    fun formatLowLatencyActionLabel(snapshot: DeviceSnapshot): String {
        return when {
            snapshot.lowLatency.pending -> "Low Latency: Updating…"
            snapshot.lowLatency.enabled == true -> "Low Latency: On"
            else -> "Low Latency: Off"
        }
    }

    fun buildNotification(context: Context, snapshot: DeviceSnapshot): Notification {
        ensureChannel(context)
        val collapsed = buildCollapsedViews(context, snapshot)
        val expanded = buildExpandedViews(context, snapshot)

        val builder = NotificationCompat.Builder(context, CHANNEL_ID)
            .setSmallIcon(R.drawable.ic_notif_earbuds)
            .setContentTitle(context.getString(R.string.device_name))
            .setContentText(formatNotificationSummary(snapshot))
            .setStyle(NotificationCompat.DecoratedCustomViewStyle())
            .setCustomContentView(collapsed)
            .setCustomBigContentView(expanded)
            .setOngoing(true)
            .setOnlyAlertOnce(true)
            .setSilent(true)
            .setShowWhen(false)
            .setPriority(NotificationCompat.PRIORITY_MIN)
            .setCategory(NotificationCompat.CATEGORY_STATUS)
            .setVisibility(NotificationCompat.VISIBILITY_PUBLIC)
            .setForegroundServiceBehavior(NotificationCompat.FOREGROUND_SERVICE_IMMEDIATE)
            .setContentIntent(createOpenAppPendingIntent(context))

        if (snapshot.status == ConnectionStatus.CONNECTED) {
            val actionLabel = formatLowLatencyActionLabel(snapshot)
            val actionIntent = if (snapshot.lowLatency.pending) {
                createNoOpPendingIntent(context)
            } else {
                createToggleLowLatencyPendingIntent(context)
            }
            builder.addAction(0, actionLabel, actionIntent)
        }

        return builder.build()
    }

    fun recordRendered(snapshot: DeviceSnapshot) {
        renderCache.record(NotificationRenderKey.from(snapshot))
    }

    fun notifyIfChanged(context: Context, snapshot: DeviceSnapshot, force: Boolean = false) {
        val key = NotificationRenderKey.from(snapshot)
        if (!force && !renderCache.shouldNotify(key)) {
            return
        }
        if (force) {
            renderCache.record(key)
        }
        val manager = context.getSystemService(Context.NOTIFICATION_SERVICE) as? NotificationManager
            ?: return
        runCatching {
            manager.notify(NOTIFICATION_ID, buildNotification(context, snapshot))
        }
    }

    fun clearRenderCache() {
        renderCache.clear()
    }

    private fun buildCollapsedViews(context: Context, snapshot: DeviceSnapshot): RemoteViews {
        val views = RemoteViews(context.packageName, R.layout.notification_live_companion_collapsed)
        val isConnected = snapshot.status == ConnectionStatus.CONNECTED

        if (isConnected) {
            views.setViewVisibility(R.id.notif_collapsed_metrics, View.VISIBLE)
            views.setViewVisibility(R.id.notif_collapsed_status, View.GONE)
            views.setTextViewText(
                R.id.notif_left_value,
                formatCompactReading(snapshot.left?.percentage, snapshot.left?.isCharging == true),
            )
            views.setTextViewText(
                R.id.notif_case_value,
                formatCompactReading(
                    snapshot.caseBattery.percentage,
                    snapshot.caseBattery.isLive && snapshot.caseBattery.isCharging,
                ),
            )
            views.setTextViewText(
                R.id.notif_right_value,
                formatCompactReading(snapshot.right?.percentage, snapshot.right?.isCharging == true),
            )
        } else {
            views.setViewVisibility(R.id.notif_collapsed_metrics, View.GONE)
            views.setViewVisibility(R.id.notif_collapsed_status, View.VISIBLE)
            views.setTextViewText(
                R.id.notif_collapsed_status,
                when (snapshot.status) {
                    ConnectionStatus.CONNECTING -> context.getString(R.string.status_connecting)
                    ConnectionStatus.DISCONNECTED -> context.getString(R.string.status_disconnected)
                    ConnectionStatus.CONNECTED -> context.getString(R.string.status_connected)
                },
            )
        }
        return views
    }

    private fun buildExpandedViews(context: Context, snapshot: DeviceSnapshot): RemoteViews {
        val views = RemoteViews(context.packageName, R.layout.notification_live_companion_expanded)
        val statusText = when (snapshot.status) {
            ConnectionStatus.CONNECTED -> context.getString(R.string.status_connected)
            ConnectionStatus.CONNECTING -> context.getString(R.string.status_connecting)
            ConnectionStatus.DISCONNECTED -> context.getString(R.string.status_disconnected)
        }
        views.setTextViewText(R.id.notif_expanded_status, statusText)

        // Left
        val leftPct = if (snapshot.status == ConnectionStatus.CONNECTED) snapshot.left?.percentage else null
        val leftCharging = snapshot.status == ConnectionStatus.CONNECTED && snapshot.left?.isCharging == true
        views.setTextViewText(R.id.notif_exp_left_value, formatPercentage(leftPct))
        views.setViewVisibility(R.id.notif_exp_left_sub, if (leftCharging) View.VISIBLE else View.GONE)

        // Case (centered)
        val casePct = snapshot.caseBattery.percentage
        val caseLive = snapshot.status == ConnectionStatus.CONNECTED && snapshot.caseBattery.isLive
        val caseCharging = caseLive && snapshot.caseBattery.isCharging
        views.setTextViewText(R.id.notif_exp_case_value, formatPercentage(casePct))
        when {
            caseCharging -> {
                views.setTextViewText(R.id.notif_exp_case_sub, context.getString(R.string.battery_charging_cd))
                views.setViewVisibility(R.id.notif_exp_case_sub, View.VISIBLE)
            }
            casePct != null && !caseLive -> {
                views.setTextViewText(R.id.notif_exp_case_sub, context.getString(R.string.widget_case_last_known))
                views.setViewVisibility(R.id.notif_exp_case_sub, View.VISIBLE)
            }
            else -> {
                views.setViewVisibility(R.id.notif_exp_case_sub, View.GONE)
            }
        }

        // Right
        val rightPct = if (snapshot.status == ConnectionStatus.CONNECTED) snapshot.right?.percentage else null
        val rightCharging = snapshot.status == ConnectionStatus.CONNECTED && snapshot.right?.isCharging == true
        views.setTextViewText(R.id.notif_exp_right_value, formatPercentage(rightPct))
        views.setViewVisibility(R.id.notif_exp_right_sub, if (rightCharging) View.VISIBLE else View.GONE)

        return views
    }

    private fun formatPercentage(pct: Int?): String {
        return if (pct != null) "$pct%" else "—"
    }

    private fun formatCompactReading(pct: Int?, charging: Boolean): String {
        if (pct == null) return "—"
        return if (charging) "$pct%⚡" else "$pct%"
    }

    private fun createOpenAppPendingIntent(context: Context): PendingIntent {
        val intent = Intent(context, MainActivity::class.java).apply {
            flags = Intent.FLAG_ACTIVITY_NEW_TASK or Intent.FLAG_ACTIVITY_SINGLE_TOP
        }
        return PendingIntent.getActivity(
            context,
            REQUEST_CODE_OPEN_APP,
            intent,
            PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE,
        )
    }

    private fun createToggleLowLatencyPendingIntent(context: Context): PendingIntent {
        val intent = Intent(WidgetActionReceiver.ACTION_TOGGLE_LOW_LATENCY).apply {
            component = ComponentName(context, WidgetActionReceiver::class.java)
        }
        return PendingIntent.getBroadcast(
            context,
            REQUEST_CODE_TOGGLE_LOW_LATENCY,
            intent,
            PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE,
        )
    }

    private fun createNoOpPendingIntent(context: Context): PendingIntent {
        val intent = Intent(WidgetActionReceiver.ACTION_NO_OP).apply {
            component = ComponentName(context, WidgetActionReceiver::class.java)
        }
        return PendingIntent.getBroadcast(
            context,
            REQUEST_CODE_NO_OP,
            intent,
            PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE,
        )
    }
}
