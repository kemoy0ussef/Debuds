package com.ky598.debuds.surfaces

import android.app.PendingIntent
import android.appwidget.AppWidgetManager
import android.content.ComponentName
import android.content.Context
import android.content.Intent
import android.content.res.ColorStateList
import android.content.res.Configuration
import android.os.Build
import android.os.Bundle
import android.view.View
import android.widget.RemoteViews
import androidx.core.content.ContextCompat
import com.ky598.debuds.DebudsApplication
import com.ky598.debuds.MainActivity
import com.ky598.debuds.R
import com.ky598.debuds.protocol.CaseBattery
import com.ky598.debuds.protocol.ConnectionStatus
import com.ky598.debuds.protocol.DeviceSnapshot
import com.ky598.debuds.protocol.EarbudBattery

private const val LIGHT_FG = 0xFF171717.toInt()
private const val LIGHT_MUTED = 0xFF737373.toInt()
private const val LIGHT_BORDER = 0xFFE5E5E5.toInt()
private const val LIGHT_CONNECTED = 0xFF16A34A.toInt()
private const val LIGHT_CHARGING = 0xFF2563EB.toInt()
private const val LIGHT_LOW = 0xFFDC2626.toInt()
private const val LIGHT_DISCONNECTED_DOT = 0xFFD4D4D4.toInt()

private const val DARK_FG = 0xFFFAFAFA.toInt()
private const val DARK_MUTED = 0xFFA3A3A3.toInt()
private const val DARK_BORDER = 0xFF292929.toInt()
private const val DARK_CONNECTED = 0xFF34D399.toInt()
private const val DARK_CHARGING = 0xFF60A5FA.toInt()
private const val DARK_LOW = 0xFFF87171.toInt()
private const val DARK_DISCONNECTED_DOT = 0xFF404040.toInt()

private const val CONNECTING_DOT = 0xFFA3A3A3.toInt()

private data class WidgetPalette(
    val isDark: Boolean,
    val fg: Int,
    val muted: Int,
    val border: Int,
    val connected: Int,
    val charging: Int,
    val low: Int,
    val disconnectedDot: Int,
    val activeFg: Int,
    val activeMuted: Int,
    val dynamicCardBg: Int? = null,
    val dynamicTileBg: Int? = null,
    val dynamicActiveBg: Int? = null,
    val dynamicToggleOffBg: Int? = null,
) {
    val cardBgRes: Int get() = if (isDark) R.drawable.widget_bg_card_dark else R.drawable.widget_bg_card_light
    val pillBgRes: Int get() = if (isDark) R.drawable.widget_bg_pill_dark else R.drawable.widget_bg_pill_light
    val tileBgRes: Int get() = if (isDark) R.drawable.widget_bg_tile_dark else R.drawable.widget_bg_tile_light
    val activeBgRes: Int get() = if (isDark) R.drawable.widget_bg_active_dark else R.drawable.widget_bg_active_light
    val toggleOnRes: Int get() = if (isDark) R.drawable.widget_toggle_on_dark else R.drawable.widget_toggle_on_light
    val toggleOffRes: Int get() = if (isDark) R.drawable.widget_toggle_off_dark else R.drawable.widget_toggle_off_light

    companion object {
        fun resolve(context: Context, isDark: Boolean): WidgetPalette {
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.S) {
                return runCatching { resolveDynamic(context, isDark) }
                    .getOrElse { forMonochrome(isDark) }
            }
            return forMonochrome(isDark)
        }

        private fun resolveDynamic(context: Context, isDark: Boolean): WidgetPalette {
            if (Build.VERSION.SDK_INT < Build.VERSION_CODES.S) {
                return forMonochrome(isDark)
            }
            fun sysColor(resId: Int): Int = ContextCompat.getColor(context, resId)

            return if (isDark) {
                WidgetPalette(
                    isDark = true,
                    fg = sysColor(android.R.color.system_neutral1_10),
                    muted = sysColor(android.R.color.system_neutral2_300),
                    border = sysColor(android.R.color.system_neutral2_700),
                    connected = DARK_CONNECTED,
                    charging = DARK_CHARGING,
                    low = DARK_LOW,
                    disconnectedDot = sysColor(android.R.color.system_neutral2_600),
                    activeFg = sysColor(android.R.color.system_accent1_900),
                    activeMuted = sysColor(android.R.color.system_accent1_800),
                    dynamicCardBg = sysColor(android.R.color.system_neutral1_900),
                    dynamicTileBg = sysColor(android.R.color.system_neutral2_800),
                    dynamicActiveBg = sysColor(android.R.color.system_accent1_200),
                    dynamicToggleOffBg = sysColor(android.R.color.system_neutral2_700),
                )
            } else {
                WidgetPalette(
                    isDark = false,
                    fg = sysColor(android.R.color.system_neutral1_900),
                    muted = sysColor(android.R.color.system_neutral2_600),
                    border = sysColor(android.R.color.system_neutral2_200),
                    connected = LIGHT_CONNECTED,
                    charging = LIGHT_CHARGING,
                    low = LIGHT_LOW,
                    disconnectedDot = sysColor(android.R.color.system_neutral2_300),
                    activeFg = sysColor(android.R.color.system_neutral1_0),
                    activeMuted = sysColor(android.R.color.system_accent1_100),
                    dynamicCardBg = sysColor(android.R.color.system_neutral1_10),
                    dynamicTileBg = sysColor(android.R.color.system_neutral2_50),
                    dynamicActiveBg = sysColor(android.R.color.system_accent1_600),
                    dynamicToggleOffBg = sysColor(android.R.color.system_neutral2_100),
                )
            }
        }

        private fun forMonochrome(isDark: Boolean): WidgetPalette = if (isDark) {
            WidgetPalette(
                isDark = true,
                fg = DARK_FG,
                muted = DARK_MUTED,
                border = DARK_BORDER,
                connected = DARK_CONNECTED,
                charging = DARK_CHARGING,
                low = DARK_LOW,
                disconnectedDot = DARK_DISCONNECTED_DOT,
                activeFg = LIGHT_FG,
                activeMuted = 0xFF525252.toInt(),
            )
        } else {
            WidgetPalette(
                isDark = false,
                fg = LIGHT_FG,
                muted = LIGHT_MUTED,
                border = LIGHT_BORDER,
                connected = LIGHT_CONNECTED,
                charging = LIGHT_CHARGING,
                low = LIGHT_LOW,
                disconnectedDot = LIGHT_DISCONNECTED_DOT,
                activeFg = DARK_FG,
                activeMuted = 0xFFD4D4D4.toInt(),
            )
        }
    }
}

object WidgetUpdater {
    fun hasAnyWidgets(context: Context): Boolean {
        val manager = AppWidgetManager.getInstance(context) ?: return false
        val providers = arrayOf(
            CompactBatteryWidgetProvider::class.java,
            FullCompanionWidgetProvider::class.java,
            SquareBatteryWidgetProvider::class.java,
            LowLatencyButtonWidgetProvider::class.java,
        )
        for (provider in providers) {
            val ids = runCatching {
                manager.getAppWidgetIds(ComponentName(context, provider))
            }.getOrNull()
            if (ids != null && ids.isNotEmpty()) {
                return true
            }
        }
        return false
    }

    fun updateAll(context: Context) {
        val appContext = context.applicationContext
        val container = DebudsApplication.container(appContext)
        val snapshot = container.controller.currentSnapshot()
        val palette = WidgetPalette.resolve(appContext, container.store.isDarkTheme(appContext))
        val manager = AppWidgetManager.getInstance(appContext) ?: return

        updateCompactBatteryWidgets(appContext, manager, snapshot, palette)
        updateFullCompanionWidgets(appContext, manager, snapshot, palette)
        updateSquareBatteryWidgets(appContext, manager, snapshot, palette)
        updateLowLatencyButtonWidgets(appContext, manager, snapshot, palette)
    }

    fun updateCompactBatteryWidget(
        context: Context,
        manager: AppWidgetManager,
        widgetId: Int,
        options: Bundle? = null,
    ) {
        val container = DebudsApplication.container(context.applicationContext)
        val snapshot = container.controller.currentSnapshot()
        val palette = WidgetPalette.resolve(context, container.store.isDarkTheme(context))
        val resolvedOptions = options ?: manager.getAppWidgetOptions(widgetId)
        val widthDp = resolveEffectiveWidthDp(context, resolvedOptions, defaultDp = 250)
        val views = buildCompactBatteryViews(context, snapshot, palette, widthDp)
        manager.updateAppWidget(widgetId, views)
    }

    fun updateFullCompanionWidget(
        context: Context,
        manager: AppWidgetManager,
        widgetId: Int,
        options: Bundle? = null,
    ) {
        val container = DebudsApplication.container(context.applicationContext)
        val snapshot = container.controller.currentSnapshot()
        val palette = WidgetPalette.resolve(context, container.store.isDarkTheme(context))
        val resolvedOptions = options ?: manager.getAppWidgetOptions(widgetId)
        val heightDp = resolveEffectiveHeightDp(context, resolvedOptions, defaultDp = 150)
        val views = buildFullCompanionViews(context, snapshot, palette, heightDp)
        manager.updateAppWidget(widgetId, views)
    }

    fun updateSquareBatteryWidget(
        context: Context,
        manager: AppWidgetManager,
        widgetId: Int,
        options: Bundle? = null,
    ) {
        val container = DebudsApplication.container(context.applicationContext)
        val snapshot = container.controller.currentSnapshot()
        val palette = WidgetPalette.resolve(context, container.store.isDarkTheme(context))
        val resolvedOptions = options ?: manager.getAppWidgetOptions(widgetId)
        val heightDp = resolveEffectiveHeightDp(context, resolvedOptions, defaultDp = 150)
        val views = buildSquareBatteryViews(context, snapshot, palette, heightDp)
        manager.updateAppWidget(widgetId, views)
    }

    fun updateLowLatencyButtonWidget(
        context: Context,
        manager: AppWidgetManager,
        widgetId: Int,
        options: Bundle? = null,
    ) {
        val container = DebudsApplication.container(context.applicationContext)
        val snapshot = container.controller.currentSnapshot()
        val palette = WidgetPalette.resolve(context, container.store.isDarkTheme(context))
        val resolvedOptions = options ?: manager.getAppWidgetOptions(widgetId)
        val widthDp = resolveEffectiveWidthDp(context, resolvedOptions, defaultDp = 110)
        val views = buildLowLatencyButtonViews(context, snapshot, palette, widthDp)
        manager.updateAppWidget(widgetId, views)
    }

    private fun updateCompactBatteryWidgets(
        context: Context,
        manager: AppWidgetManager,
        snapshot: DeviceSnapshot,
        palette: WidgetPalette,
    ) {
        val ids = manager.getAppWidgetIds(ComponentName(context, CompactBatteryWidgetProvider::class.java))
        for (id in ids) {
            val widthDp = resolveEffectiveWidthDp(context, manager.getAppWidgetOptions(id), defaultDp = 250)
            manager.updateAppWidget(id, buildCompactBatteryViews(context, snapshot, palette, widthDp))
        }
    }

    private fun updateFullCompanionWidgets(
        context: Context,
        manager: AppWidgetManager,
        snapshot: DeviceSnapshot,
        palette: WidgetPalette,
    ) {
        val ids = manager.getAppWidgetIds(ComponentName(context, FullCompanionWidgetProvider::class.java))
        for (id in ids) {
            val heightDp = resolveEffectiveHeightDp(context, manager.getAppWidgetOptions(id), defaultDp = 150)
            manager.updateAppWidget(id, buildFullCompanionViews(context, snapshot, palette, heightDp))
        }
    }

    private fun updateSquareBatteryWidgets(
        context: Context,
        manager: AppWidgetManager,
        snapshot: DeviceSnapshot,
        palette: WidgetPalette,
    ) {
        val ids = manager.getAppWidgetIds(ComponentName(context, SquareBatteryWidgetProvider::class.java))
        for (id in ids) {
            val heightDp = resolveEffectiveHeightDp(context, manager.getAppWidgetOptions(id), defaultDp = 150)
            manager.updateAppWidget(id, buildSquareBatteryViews(context, snapshot, palette, heightDp))
        }
    }

    private fun updateLowLatencyButtonWidgets(
        context: Context,
        manager: AppWidgetManager,
        snapshot: DeviceSnapshot,
        palette: WidgetPalette,
    ) {
        val ids = manager.getAppWidgetIds(ComponentName(context, LowLatencyButtonWidgetProvider::class.java))
        for (id in ids) {
            val widthDp = resolveEffectiveWidthDp(context, manager.getAppWidgetOptions(id), defaultDp = 110)
            manager.updateAppWidget(id, buildLowLatencyButtonViews(context, snapshot, palette, widthDp))
        }
    }

    private fun resolveEffectiveWidthDp(context: Context, options: Bundle?, defaultDp: Int): Int {
        if (options == null) {
            return defaultDp
        }
        val minW = options.getInt(AppWidgetManager.OPTION_APPWIDGET_MIN_WIDTH, 0)
        val maxW = options.getInt(AppWidgetManager.OPTION_APPWIDGET_MAX_WIDTH, 0)
        val isLandscape = context.resources.configuration.orientation == Configuration.ORIENTATION_LANDSCAPE
        val resolved = if (isLandscape) {
            if (maxW > 0) maxW else minW
        } else {
            if (minW > 0) minW else maxW
        }
        return if (resolved > 0) resolved else defaultDp
    }

    private fun resolveEffectiveHeightDp(context: Context, options: Bundle?, defaultDp: Int): Int {
        if (options == null) {
            return defaultDp
        }
        val minH = options.getInt(AppWidgetManager.OPTION_APPWIDGET_MIN_HEIGHT, 0)
        val maxH = options.getInt(AppWidgetManager.OPTION_APPWIDGET_MAX_HEIGHT, 0)
        val isLandscape = context.resources.configuration.orientation == Configuration.ORIENTATION_LANDSCAPE
        val resolved = if (isLandscape) {
            if (minH > 0) minH else maxH
        } else {
            if (maxH > 0) maxH else minH
        }
        return if (resolved > 0) resolved else defaultDp
    }

    private fun applyBackground(views: RemoteViews, viewId: Int, bgRes: Int, dynamicTint: Int?) {
        views.setInt(viewId, "setBackgroundResource", bgRes)
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.S && dynamicTint != null) {
            views.setColorStateList(viewId, "setBackgroundTintList", ColorStateList.valueOf(dynamicTint))
        }
    }

    private fun buildCompactBatteryViews(
        context: Context,
        snapshot: DeviceSnapshot,
        palette: WidgetPalette,
        widthDp: Int,
    ): RemoteViews {
        val layoutRes = when (WidgetLayoutSelector.selectCompactBattery(widthDp)) {
            CompactBatteryLayout.WIDE -> R.layout.widget_compact_battery_wide
            CompactBatteryLayout.NARROW -> R.layout.widget_compact_battery_narrow
        }
        val views = RemoteViews(context.packageName, layoutRes)
        applyBackground(views, R.id.widget_root, palette.pillBgRes, palette.dynamicCardBg)
        views.setInt(R.id.widget_status_dot, "setColorFilter", statusDotColor(snapshot, palette))

        views.setTextColor(R.id.widget_left_label, palette.muted)
        views.setTextColor(R.id.widget_right_label, palette.muted)
        views.setTextColor(R.id.widget_case_label, palette.muted)

        bindEarbud(views, R.id.widget_left_value, R.id.widget_left_bolt, snapshot.left, palette)
        bindEarbud(views, R.id.widget_right_value, R.id.widget_right_bolt, snapshot.right, palette)
        bindCase(views, R.id.widget_case_value, R.id.widget_case_bolt, null, snapshot.caseBattery, palette)

        views.setOnClickPendingIntent(R.id.widget_root, openAppPendingIntent(context, 101))
        return views
    }

    private fun buildFullCompanionViews(
        context: Context,
        snapshot: DeviceSnapshot,
        palette: WidgetPalette,
        heightDp: Int,
    ): RemoteViews {
        val layoutVariant = WidgetLayoutSelector.selectFullCompanion(heightDp)
        val isCompact = layoutVariant == FullCompanionLayout.COMPACT
        val layoutRes = when (layoutVariant) {
            FullCompanionLayout.COMPACT -> R.layout.widget_full_companion_compact
            FullCompanionLayout.TALL -> R.layout.widget_full_companion_tall
            FullCompanionLayout.NORMAL -> R.layout.widget_full_companion
        }
        val views = RemoteViews(context.packageName, layoutRes)
        applyBackground(views, R.id.widget_root, palette.cardBgRes, palette.dynamicCardBg)
        applyBackground(views, R.id.widget_left_tile, palette.tileBgRes, palette.dynamicTileBg)
        applyBackground(views, R.id.widget_right_tile, palette.tileBgRes, palette.dynamicTileBg)
        applyBackground(views, R.id.widget_case_tile, palette.tileBgRes, palette.dynamicTileBg)
        views.setInt(R.id.widget_divider, "setBackgroundColor", palette.border)

        views.setInt(R.id.widget_status_dot, "setColorFilter", statusDotColor(snapshot, palette))
        if (!isCompact) {
            views.setTextColor(R.id.widget_title, palette.fg)
            views.setTextViewText(R.id.widget_status_text, statusLabel(snapshot))
            views.setTextColor(R.id.widget_status_text, palette.muted)
        }

        views.setTextColor(R.id.widget_left_label, palette.muted)
        views.setTextColor(R.id.widget_right_label, palette.muted)
        views.setTextColor(R.id.widget_case_label, palette.muted)

        bindEarbud(views, R.id.widget_left_value, R.id.widget_left_bolt, snapshot.left, palette)
        bindEarbud(views, R.id.widget_right_value, R.id.widget_right_bolt, snapshot.right, palette)
        bindCase(
            views,
            R.id.widget_case_value,
            R.id.widget_case_bolt,
            if (isCompact) null else R.id.widget_case_caption,
            snapshot.caseBattery,
            palette,
        )

        val isConnected = snapshot.status == ConnectionStatus.CONNECTED
        val isPending = snapshot.lowLatency.pending
        val isEnabled = isConnected && snapshot.lowLatency.enabled == true

        views.setTextColor(R.id.widget_ll_label, if (isConnected) palette.fg else palette.muted)
        val toggleLabel = when {
            !isConnected -> "Off"
            isPending -> "…"
            isEnabled -> "On"
            else -> "Off"
        }
        views.setTextViewText(R.id.widget_ll_toggle, toggleLabel)

        if (isEnabled && !isPending) {
            applyBackground(views, R.id.widget_ll_toggle, palette.toggleOnRes, palette.dynamicActiveBg)
            views.setTextColor(R.id.widget_ll_toggle, palette.activeFg)
        } else {
            applyBackground(views, R.id.widget_ll_toggle, palette.toggleOffRes, palette.dynamicToggleOffBg)
            views.setTextColor(
                R.id.widget_ll_toggle,
                if (isConnected) palette.fg else palette.muted,
            )
        }

        views.setOnClickPendingIntent(R.id.widget_open_area, openAppPendingIntent(context, 102))

        if (isConnected && !isPending) {
            val toggleIntent = toggleLowLatencyPendingIntent(context, 201)
            views.setOnClickPendingIntent(R.id.widget_low_latency_row, toggleIntent)
            views.setOnClickPendingIntent(R.id.widget_ll_toggle, toggleIntent)
        } else {
            val noop = noOpPendingIntent(context, 301)
            views.setOnClickPendingIntent(R.id.widget_low_latency_row, noop)
            views.setOnClickPendingIntent(R.id.widget_ll_toggle, noop)
        }

        return views
    }

    private fun buildSquareBatteryViews(
        context: Context,
        snapshot: DeviceSnapshot,
        palette: WidgetPalette,
        heightDp: Int,
    ): RemoteViews {
        val layoutVariant = WidgetLayoutSelector.selectSquareBattery(heightDp)
        val isCompact = layoutVariant == SquareBatteryLayout.COMPACT
        val layoutRes = when (layoutVariant) {
            SquareBatteryLayout.COMPACT -> R.layout.widget_square_battery_compact
            SquareBatteryLayout.NORMAL -> R.layout.widget_square_battery
        }
        val views = RemoteViews(context.packageName, layoutRes)
        applyBackground(views, R.id.widget_root, palette.cardBgRes, palette.dynamicCardBg)
        applyBackground(views, R.id.widget_left_tile, palette.tileBgRes, palette.dynamicTileBg)
        applyBackground(views, R.id.widget_right_tile, palette.tileBgRes, palette.dynamicTileBg)
        applyBackground(views, R.id.widget_case_tile, palette.tileBgRes, palette.dynamicTileBg)

        views.setInt(R.id.widget_status_dot, "setColorFilter", statusDotColor(snapshot, palette))
        if (!isCompact) {
            views.setTextViewText(R.id.widget_status_text, statusLabel(snapshot))
            views.setTextColor(R.id.widget_status_text, palette.muted)
        }

        views.setTextColor(R.id.widget_left_label, palette.muted)
        views.setTextColor(R.id.widget_right_label, palette.muted)
        views.setTextColor(R.id.widget_case_label, palette.muted)

        bindEarbud(views, R.id.widget_left_value, R.id.widget_left_bolt, snapshot.left, palette)
        bindEarbud(views, R.id.widget_right_value, R.id.widget_right_bolt, snapshot.right, palette)
        bindCase(
            views,
            R.id.widget_case_value,
            R.id.widget_case_bolt,
            if (isCompact) null else R.id.widget_case_caption,
            snapshot.caseBattery,
            palette,
        )

        views.setOnClickPendingIntent(R.id.widget_root, openAppPendingIntent(context, 103))
        return views
    }

    private fun buildLowLatencyButtonViews(
        context: Context,
        snapshot: DeviceSnapshot,
        palette: WidgetPalette,
        widthDp: Int,
    ): RemoteViews {
        val layoutVariant = WidgetLayoutSelector.selectLowLatencyButton(widthDp)
        val isWide = layoutVariant == LowLatencyButtonLayout.WIDE
        val layoutRes = when (layoutVariant) {
            LowLatencyButtonLayout.WIDE -> R.layout.widget_low_latency_wide
            LowLatencyButtonLayout.COMPACT -> R.layout.widget_low_latency_compact
        }
        val views = RemoteViews(context.packageName, layoutRes)

        val isConnected = snapshot.status == ConnectionStatus.CONNECTED
        val isPending = snapshot.lowLatency.pending
        val isActive = isConnected && snapshot.lowLatency.enabled == true

        if (isActive) {
            applyBackground(views, R.id.widget_root, palette.activeBgRes, palette.dynamicActiveBg)
            views.setInt(R.id.widget_ll_icon, "setColorFilter", palette.activeFg)
            if (isWide) {
                views.setTextColor(R.id.widget_ll_title, palette.activeFg)
            }
            views.setTextColor(R.id.widget_ll_state, palette.activeMuted)
        } else {
            applyBackground(
                views,
                R.id.widget_root,
                if (isWide) palette.pillBgRes else palette.cardBgRes,
                palette.dynamicCardBg,
            )
            val iconTint = if (isConnected) palette.fg else palette.muted
            views.setInt(R.id.widget_ll_icon, "setColorFilter", iconTint)
            if (isWide) {
                views.setTextColor(R.id.widget_ll_title, if (isConnected) palette.fg else palette.muted)
            }
            views.setTextColor(R.id.widget_ll_state, palette.muted)
        }

        val stateText = when {
            !isConnected -> if (isWide) "Disconnected" else "—"
            isPending -> if (isWide) "Updating…" else "…"
            isActive -> "On"
            else -> "Off"
        }
        views.setTextViewText(R.id.widget_ll_state, stateText)

        if (isConnected && !isPending) {
            views.setOnClickPendingIntent(R.id.widget_root, toggleLowLatencyPendingIntent(context, 202))
        } else {
            views.setOnClickPendingIntent(R.id.widget_root, noOpPendingIntent(context, 302))
        }

        return views
    }

    private fun bindEarbud(
        views: RemoteViews,
        valueId: Int,
        boltId: Int,
        battery: EarbudBattery?,
        palette: WidgetPalette,
    ) {
        if (battery == null) {
            views.setTextViewText(valueId, "—")
            views.setTextColor(valueId, palette.muted)
            views.setViewVisibility(boltId, View.GONE)
            return
        }
        views.setTextViewText(valueId, "${battery.percentage}%")
        val valueColor = if (battery.percentage <= 20 && !battery.isCharging) {
            palette.low
        } else {
            palette.fg
        }
        views.setTextColor(valueId, valueColor)
        if (battery.isCharging) {
            views.setViewVisibility(boltId, View.VISIBLE)
            views.setInt(boltId, "setColorFilter", palette.charging)
        } else {
            views.setViewVisibility(boltId, View.GONE)
        }
    }

    private fun bindCase(
        views: RemoteViews,
        valueId: Int,
        boltId: Int,
        captionId: Int?,
        caseBattery: CaseBattery,
        palette: WidgetPalette,
    ) {
        val pct = caseBattery.percentage
        if (pct == null) {
            views.setTextViewText(valueId, "—")
            views.setTextColor(valueId, palette.muted)
            views.setViewVisibility(boltId, View.GONE)
            if (captionId != null) {
                views.setViewVisibility(captionId, View.GONE)
            }
            return
        }

        views.setTextViewText(valueId, "$pct%")
        if (caseBattery.isLive) {
            val valueColor = if (pct <= 20 && !caseBattery.isCharging) {
                palette.low
            } else {
                palette.fg
            }
            views.setTextColor(valueId, valueColor)
            if (caseBattery.isCharging) {
                views.setViewVisibility(boltId, View.VISIBLE)
                views.setInt(boltId, "setColorFilter", palette.charging)
            } else {
                views.setViewVisibility(boltId, View.GONE)
            }
            if (captionId != null) {
                views.setViewVisibility(captionId, View.GONE)
            }
        } else {
            views.setTextColor(valueId, palette.muted)
            views.setViewVisibility(boltId, View.GONE)
            if (captionId != null) {
                views.setViewVisibility(captionId, View.VISIBLE)
                views.setTextColor(captionId, palette.muted)
            }
        }
    }

    private fun statusDotColor(snapshot: DeviceSnapshot, palette: WidgetPalette): Int {
        return when (snapshot.status) {
            ConnectionStatus.CONNECTED -> palette.connected
            ConnectionStatus.CONNECTING -> CONNECTING_DOT
            ConnectionStatus.DISCONNECTED -> palette.disconnectedDot
        }
    }

    private fun statusLabel(snapshot: DeviceSnapshot): String {
        return when (snapshot.status) {
            ConnectionStatus.CONNECTED -> "Connected"
            ConnectionStatus.CONNECTING -> "Connecting"
            ConnectionStatus.DISCONNECTED -> "Disconnected"
        }
    }

    private fun openAppPendingIntent(context: Context, requestCode: Int): PendingIntent {
        val intent = Intent(context, MainActivity::class.java).apply {
            action = Intent.ACTION_MAIN
            addCategory(Intent.CATEGORY_LAUNCHER)
            flags = Intent.FLAG_ACTIVITY_NEW_TASK or Intent.FLAG_ACTIVITY_SINGLE_TOP
        }
        return PendingIntent.getActivity(
            context,
            requestCode,
            intent,
            PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE,
        )
    }

    private fun toggleLowLatencyPendingIntent(context: Context, requestCode: Int): PendingIntent {
        val intent = Intent(WidgetActionReceiver.ACTION_TOGGLE_LOW_LATENCY).apply {
            component = ComponentName(context, WidgetActionReceiver::class.java)
        }
        return PendingIntent.getBroadcast(
            context,
            requestCode,
            intent,
            PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE,
        )
    }

    private fun noOpPendingIntent(context: Context, requestCode: Int): PendingIntent {
        val intent = Intent(WidgetActionReceiver.ACTION_NO_OP).apply {
            component = ComponentName(context, WidgetActionReceiver::class.java)
        }
        return PendingIntent.getBroadcast(
            context,
            requestCode,
            intent,
            PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE,
        )
    }
}
