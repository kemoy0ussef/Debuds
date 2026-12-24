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
import android.util.SizeF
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
import com.ky598.debuds.protocol.EpochPolicy
import com.ky598.debuds.protocol.ThemeMode
import java.util.Objects
import kotlin.math.roundToInt

private const val LIGHT_FG = 0xFF171717.toInt()
private const val LIGHT_MUTED = 0xFF737373.toInt()
private const val LIGHT_CONNECTED = 0xFF16A34A.toInt()
private const val LIGHT_CHARGING = 0xFF2563EB.toInt()
private const val LIGHT_LOW = 0xFFDC2626.toInt()
private const val LIGHT_DISCONNECTED_DOT = 0xFFD4D4D4.toInt()

private const val DARK_FG = 0xFFFAFAFA.toInt()
private const val DARK_MUTED = 0xFFA3A3A3.toInt()
private const val DARK_CONNECTED = 0xFF34D399.toInt()
private const val DARK_CHARGING = 0xFF60A5FA.toInt()
private const val DARK_LOW = 0xFFF87171.toInt()
private const val DARK_DISCONNECTED_DOT = 0xFF404040.toInt()

private const val CONNECTING_DOT = 0xFFA3A3A3.toInt()

private data class WidgetPalette(
    val isDark: Boolean,
    val isThemeOverridden: Boolean,
    val dynamicColorSignature: Int,
    val fg: Int,
    val muted: Int,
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
        fun resolve(context: Context, isDark: Boolean, isThemeOverridden: Boolean): WidgetPalette {
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.S) {
                return runCatching { resolveDynamic(context, isDark, isThemeOverridden) }
                    .getOrElse { forMonochrome(isDark, isThemeOverridden) }
            }
            return forMonochrome(isDark, isThemeOverridden)
        }

        private fun resolveDynamic(
            context: Context,
            isDark: Boolean,
            isThemeOverridden: Boolean,
        ): WidgetPalette {
            if (Build.VERSION.SDK_INT < Build.VERSION_CODES.S) {
                return forMonochrome(isDark, isThemeOverridden)
            }
            fun sysColor(resId: Int): Int = ContextCompat.getColor(context, resId)

            return if (isDark) {
                val fg = sysColor(android.R.color.system_neutral1_10)
                val muted = sysColor(android.R.color.system_neutral2_300)
                val disconnectedDot = sysColor(android.R.color.system_neutral2_600)
                val activeFg = sysColor(android.R.color.system_accent1_900)
                val activeMuted = sysColor(android.R.color.system_accent1_800)
                val dynamicCardBg = sysColor(android.R.color.system_neutral1_900)
                val dynamicTileBg = sysColor(android.R.color.system_neutral2_800)
                val dynamicActiveBg = sysColor(android.R.color.system_accent1_200)
                val dynamicToggleOffBg = sysColor(android.R.color.system_neutral2_700)
                WidgetPalette(
                    isDark = true,
                    isThemeOverridden = isThemeOverridden,
                    dynamicColorSignature = Objects.hash(
                        fg,
                        muted,
                        disconnectedDot,
                        activeFg,
                        activeMuted,
                        dynamicCardBg,
                        dynamicTileBg,
                        dynamicActiveBg,
                        dynamicToggleOffBg,
                    ),
                    fg = fg,
                    muted = muted,
                    connected = DARK_CONNECTED,
                    charging = DARK_CHARGING,
                    low = DARK_LOW,
                    disconnectedDot = disconnectedDot,
                    activeFg = activeFg,
                    activeMuted = activeMuted,
                    dynamicCardBg = dynamicCardBg,
                    dynamicTileBg = dynamicTileBg,
                    dynamicActiveBg = dynamicActiveBg,
                    dynamicToggleOffBg = dynamicToggleOffBg,
                )
            } else {
                val fg = sysColor(android.R.color.system_neutral1_900)
                val muted = sysColor(android.R.color.system_neutral2_600)
                val disconnectedDot = sysColor(android.R.color.system_neutral2_300)
                val activeFg = sysColor(android.R.color.system_neutral1_0)
                val activeMuted = sysColor(android.R.color.system_accent1_100)
                val dynamicCardBg = sysColor(android.R.color.system_neutral1_10)
                val dynamicTileBg = sysColor(android.R.color.system_neutral2_50)
                val dynamicActiveBg = sysColor(android.R.color.system_accent1_600)
                val dynamicToggleOffBg = sysColor(android.R.color.system_neutral2_100)
                WidgetPalette(
                    isDark = false,
                    isThemeOverridden = isThemeOverridden,
                    dynamicColorSignature = Objects.hash(
                        fg,
                        muted,
                        disconnectedDot,
                        activeFg,
                        activeMuted,
                        dynamicCardBg,
                        dynamicTileBg,
                        dynamicActiveBg,
                        dynamicToggleOffBg,
                    ),
                    fg = fg,
                    muted = muted,
                    connected = LIGHT_CONNECTED,
                    charging = LIGHT_CHARGING,
                    low = LIGHT_LOW,
                    disconnectedDot = disconnectedDot,
                    activeFg = activeFg,
                    activeMuted = activeMuted,
                    dynamicCardBg = dynamicCardBg,
                    dynamicTileBg = dynamicTileBg,
                    dynamicActiveBg = dynamicActiveBg,
                    dynamicToggleOffBg = dynamicToggleOffBg,
                )
            }
        }

        private fun forMonochrome(isDark: Boolean, isThemeOverridden: Boolean): WidgetPalette = if (isDark) {
            WidgetPalette(
                isDark = true,
                isThemeOverridden = isThemeOverridden,
                dynamicColorSignature = 0,
                fg = DARK_FG,
                muted = DARK_MUTED,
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
                isThemeOverridden = isThemeOverridden,
                dynamicColorSignature = 0,
                fg = LIGHT_FG,
                muted = LIGHT_MUTED,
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
    private val updateLock = Any()
    private val renderCache = WidgetRenderCache()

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

    fun invalidateCache() {
        renderCache.clear()
    }

    fun onWidgetsDeleted(widgetIds: IntArray) {
        renderCache.evict(widgetIds)
    }

    fun updateAll(context: Context) {
        updateAllInternal(context, force = false, resetAdaptive = false)
    }

    fun forceUpdateAll(context: Context) {
        renderCache.clear()
        updateAllInternal(context, force = true, resetAdaptive = true)
    }

    private fun updateAllInternal(context: Context, force: Boolean, resetAdaptive: Boolean) {
        val appContext = context.applicationContext
        val container = DebudsApplication.container(appContext)
        val snapshot = container.controller.currentSnapshot()
        val palette = resolvePalette(appContext, container.store.loadThemeMode())
        val manager = AppWidgetManager.getInstance(appContext) ?: return

        synchronized(updateLock) {
            updateWidgetsForProvider(
                appContext,
                manager,
                CompactBatteryWidgetProvider::class.java,
            ) { id, options ->
                updateCompactBatteryLocked(
                    appContext,
                    manager,
                    id,
                    options,
                    snapshot,
                    palette,
                    force,
                    resetAdaptive,
                )
            }
            updateWidgetsForProvider(
                appContext,
                manager,
                FullCompanionWidgetProvider::class.java,
            ) { id, options ->
                updateFullCompanionLocked(
                    appContext,
                    manager,
                    id,
                    options,
                    snapshot,
                    palette,
                    force,
                    resetAdaptive,
                )
            }
            updateWidgetsForProvider(
                appContext,
                manager,
                SquareBatteryWidgetProvider::class.java,
            ) { id, options ->
                updateSquareBatteryLocked(
                    appContext,
                    manager,
                    id,
                    options,
                    snapshot,
                    palette,
                    force,
                    resetAdaptive,
                )
            }
            updateWidgetsForProvider(
                appContext,
                manager,
                LowLatencyButtonWidgetProvider::class.java,
            ) { id, options ->
                updateLowLatencyButtonLocked(
                    appContext,
                    manager,
                    id,
                    options,
                    snapshot,
                    palette,
                    force,
                )
            }
        }
    }

    fun updateCompactBatteryWidget(
        context: Context,
        manager: AppWidgetManager,
        widgetId: Int,
        options: Bundle? = null,
    ) {
        val container = DebudsApplication.container(context.applicationContext)
        val snapshot = container.controller.currentSnapshot()
        val palette = resolvePalette(context, container.store.loadThemeMode())
        val resolvedOptions = options ?: manager.getAppWidgetOptions(widgetId)
        synchronized(updateLock) {
            updateCompactBatteryLocked(
                context,
                manager,
                widgetId,
                resolvedOptions,
                snapshot,
                palette,
                force = true,
                resetAdaptive = false,
            )
        }
    }

    fun updateFullCompanionWidget(
        context: Context,
        manager: AppWidgetManager,
        widgetId: Int,
        options: Bundle? = null,
    ) {
        val container = DebudsApplication.container(context.applicationContext)
        val snapshot = container.controller.currentSnapshot()
        val palette = resolvePalette(context, container.store.loadThemeMode())
        val resolvedOptions = options ?: manager.getAppWidgetOptions(widgetId)
        synchronized(updateLock) {
            updateFullCompanionLocked(
                context,
                manager,
                widgetId,
                resolvedOptions,
                snapshot,
                palette,
                force = true,
                resetAdaptive = false,
            )
        }
    }

    fun updateSquareBatteryWidget(
        context: Context,
        manager: AppWidgetManager,
        widgetId: Int,
        options: Bundle? = null,
    ) {
        val container = DebudsApplication.container(context.applicationContext)
        val snapshot = container.controller.currentSnapshot()
        val palette = resolvePalette(context, container.store.loadThemeMode())
        val resolvedOptions = options ?: manager.getAppWidgetOptions(widgetId)
        synchronized(updateLock) {
            updateSquareBatteryLocked(
                context,
                manager,
                widgetId,
                resolvedOptions,
                snapshot,
                palette,
                force = true,
                resetAdaptive = false,
            )
        }
    }

    fun updateLowLatencyButtonWidget(
        context: Context,
        manager: AppWidgetManager,
        widgetId: Int,
        options: Bundle? = null,
    ) {
        val container = DebudsApplication.container(context.applicationContext)
        val snapshot = container.controller.currentSnapshot()
        val palette = resolvePalette(context, container.store.loadThemeMode())
        val resolvedOptions = options ?: manager.getAppWidgetOptions(widgetId)
        synchronized(updateLock) {
            updateLowLatencyButtonLocked(
                context,
                manager,
                widgetId,
                resolvedOptions,
                snapshot,
                palette,
                force = true,
            )
        }
    }

    private fun updateWidgetsForProvider(
        context: Context,
        manager: AppWidgetManager,
        providerClass: Class<*>,
        updateOne: (Int, Bundle?) -> Unit,
    ) {
        val ids = manager.getAppWidgetIds(ComponentName(context, providerClass))
        for (id in ids) {
            updateOne(id, manager.getAppWidgetOptions(id))
        }
    }

    private fun resolvePalette(context: Context, themeMode: ThemeMode): WidgetPalette {
        val systemNight =
            (context.resources.configuration.uiMode and Configuration.UI_MODE_NIGHT_MASK) ==
                Configuration.UI_MODE_NIGHT_YES
        val resolvedDark = EpochPolicy.resolveIsDarkTheme(themeMode, systemNight)
        val isThemeOverridden = isWidgetThemeOverridden(themeMode)
        return WidgetPalette.resolve(context, resolvedDark, isThemeOverridden)
    }

    private fun updateCompactBatteryLocked(
        context: Context,
        manager: AppWidgetManager,
        widgetId: Int,
        options: Bundle?,
        snapshot: DeviceSnapshot,
        palette: WidgetPalette,
        force: Boolean,
        resetAdaptive: Boolean,
    ) {
        updateResponsiveWidgetLocked(
            manager = manager,
            widgetId = widgetId,
            widgetKind = WidgetKind.COMPACT_BATTERY,
            options = options,
            snapshot = snapshot,
            palette = palette,
            force = force,
            selectForSize = { size -> WidgetLayoutSelector.selectCompactBattery(size.width.roundToInt()) },
            selectFallback = {
                val widthDp = resolveEffectiveWidthDp(context, options, defaultDp = 250)
                WidgetLayoutSelector.selectCompactBattery(widthDp)
            },
            buildForVariant = { variant ->
                buildCompactBatteryViews(context, snapshot, palette, variant, resetAdaptive)
            },
        )
    }

    private fun updateFullCompanionLocked(
        context: Context,
        manager: AppWidgetManager,
        widgetId: Int,
        options: Bundle?,
        snapshot: DeviceSnapshot,
        palette: WidgetPalette,
        force: Boolean,
        resetAdaptive: Boolean,
    ) {
        updateResponsiveWidgetLocked(
            manager = manager,
            widgetId = widgetId,
            widgetKind = WidgetKind.FULL_COMPANION,
            options = options,
            snapshot = snapshot,
            palette = palette,
            force = force,
            selectForSize = { size -> WidgetLayoutSelector.selectFullCompanion(size.height.roundToInt()) },
            selectFallback = {
                val heightDp = resolveEffectiveHeightDp(context, options, defaultDp = 160)
                WidgetLayoutSelector.selectFullCompanion(heightDp)
            },
            buildForVariant = { variant ->
                buildFullCompanionViews(context, snapshot, palette, variant, resetAdaptive)
            },
        )
    }

    private fun updateSquareBatteryLocked(
        context: Context,
        manager: AppWidgetManager,
        widgetId: Int,
        options: Bundle?,
        snapshot: DeviceSnapshot,
        palette: WidgetPalette,
        force: Boolean,
        resetAdaptive: Boolean,
    ) {
        updateResponsiveWidgetLocked(
            manager = manager,
            widgetId = widgetId,
            widgetKind = WidgetKind.SQUARE_BATTERY,
            options = options,
            snapshot = snapshot,
            palette = palette,
            force = force,
            selectForSize = { size ->
                WidgetLayoutSelector.selectSquareBattery(size.width.roundToInt(), size.height.roundToInt())
            },
            selectFallback = {
                val widthDp = resolveEffectiveWidthDp(context, options, defaultDp = 150)
                val heightDp = resolveEffectiveHeightDp(context, options, defaultDp = 155)
                WidgetLayoutSelector.selectSquareBattery(widthDp, heightDp)
            },
            buildForVariant = { variant ->
                buildSquareBatteryViews(context, snapshot, palette, variant, resetAdaptive)
            },
        )
    }

    private fun updateLowLatencyButtonLocked(
        context: Context,
        manager: AppWidgetManager,
        widgetId: Int,
        options: Bundle?,
        snapshot: DeviceSnapshot,
        palette: WidgetPalette,
        force: Boolean,
    ) {
        updateResponsiveWidgetLocked(
            manager = manager,
            widgetId = widgetId,
            widgetKind = WidgetKind.LOW_LATENCY_BUTTON,
            options = options,
            snapshot = snapshot,
            palette = palette,
            force = force,
            selectForSize = { size -> WidgetLayoutSelector.selectLowLatencyButton(size.width.roundToInt()) },
            selectFallback = {
                val widthDp = resolveEffectiveWidthDp(context, options, defaultDp = 110)
                WidgetLayoutSelector.selectLowLatencyButton(widthDp)
            },
            buildForVariant = { variant ->
                buildLowLatencyButtonViews(context, snapshot, palette, variant)
            },
        )
    }

    private fun <V : Enum<V>> updateResponsiveWidgetLocked(
        manager: AppWidgetManager,
        widgetId: Int,
        widgetKind: WidgetKind,
        options: Bundle?,
        snapshot: DeviceSnapshot,
        palette: WidgetPalette,
        force: Boolean,
        selectForSize: (SizeF) -> V,
        selectFallback: () -> V,
        buildForVariant: (V) -> RemoteViews,
    ) {
        val sizes = extractAppWidgetSizes(options)
        val layoutSignature = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.S && sizes.isNotEmpty()) {
            if (sizes.size > 1) {
                sizes.joinToString("|") { size ->
                    "${size.width.roundToInt()}x${size.height.roundToInt()}:${selectForSize(size).name}"
                }
            } else {
                selectForSize(sizes[0]).name
            }
        } else {
            selectFallback().name
        }

        val renderKey = WidgetRenderKey.fromSnapshot(
            widgetKind = widgetKind,
            layoutSignature = layoutSignature,
            isDark = palette.isDark,
            isThemeOverridden = palette.isThemeOverridden,
            dynamicColorSignature = palette.dynamicColorSignature,
            snapshot = snapshot,
        )

        if (!force && renderCache.matches(widgetId, renderKey)) {
            return
        }

        val views = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.S && sizes.isNotEmpty()) {
            if (sizes.size > 1) {
                RemoteViews(sizes.associateWith { size -> buildForVariant(selectForSize(size)) })
            } else {
                buildForVariant(selectForSize(sizes[0]))
            }
        } else {
            buildForVariant(selectFallback())
        }

        manager.updateAppWidget(widgetId, views)
        renderCache.record(widgetId, renderKey)
    }

    private fun extractAppWidgetSizes(options: Bundle?): List<SizeF> {
        if (options == null || Build.VERSION.SDK_INT < Build.VERSION_CODES.S) {
            return emptyList()
        }
        val sizes = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) {
            options.getParcelableArrayList(AppWidgetManager.OPTION_APPWIDGET_SIZES, SizeF::class.java)
        } else {
            @Suppress("DEPRECATION")
            options.getParcelableArrayList<SizeF>(AppWidgetManager.OPTION_APPWIDGET_SIZES)
        }
        return sizes.orEmpty().filter { it.width > 0f && it.height > 0f }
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

    private fun applyBackground(
        views: RemoteViews,
        viewId: Int,
        bgRes: Int,
        dynamicTint: Int?,
        palette: WidgetPalette,
        isDefaultAdaptive: Boolean,
        adaptiveRes: Int? = null,
        resetAdaptive: Boolean = false,
    ) {
        if (!palette.isThemeOverridden && isDefaultAdaptive) {
            if (!resetAdaptive) {
                // Native XML adaptive drawable already matches system night mode + Material You.
                return
            }
            if (adaptiveRes != null) {
                views.setInt(viewId, "setBackgroundResource", adaptiveRes)
                if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.S) {
                    views.setColorStateList(viewId, "setBackgroundTintList", null)
                }
            }
            return
        }
        if (!palette.isThemeOverridden && adaptiveRes != null) {
            // State-switched view returning to its adaptive inactive background; clear active tint.
            views.setInt(viewId, "setBackgroundResource", adaptiveRes)
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.S) {
                views.setColorStateList(viewId, "setBackgroundTintList", null)
            }
            return
        }
        views.setInt(viewId, "setBackgroundResource", bgRes)
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.S && dynamicTint != null) {
            views.setColorStateList(viewId, "setBackgroundTintList", ColorStateList.valueOf(dynamicTint))
        }
    }

    private fun buildCompactBatteryViews(
        context: Context,
        snapshot: DeviceSnapshot,
        palette: WidgetPalette,
        layoutVariant: CompactBatteryLayout,
        resetAdaptive: Boolean,
    ): RemoteViews {
        val layoutRes = when (layoutVariant) {
            CompactBatteryLayout.WIDE -> R.layout.widget_compact_battery_wide
            CompactBatteryLayout.NARROW -> R.layout.widget_compact_battery_narrow
        }
        val views = RemoteViews(context.packageName, layoutRes)
        applyBackground(
            views = views,
            viewId = R.id.widget_root,
            bgRes = palette.pillBgRes,
            dynamicTint = palette.dynamicCardBg,
            palette = palette,
            isDefaultAdaptive = true,
            adaptiveRes = R.drawable.widget_bg_pill,
            resetAdaptive = resetAdaptive,
        )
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
        layoutVariant: FullCompanionLayout,
        resetAdaptive: Boolean,
    ): RemoteViews {
        val isCompact = layoutVariant == FullCompanionLayout.COMPACT
        val layoutRes = when (layoutVariant) {
            FullCompanionLayout.COMPACT -> R.layout.widget_full_companion_compact
            FullCompanionLayout.TALL -> R.layout.widget_full_companion_tall
            FullCompanionLayout.NORMAL -> R.layout.widget_full_companion
        }
        val views = RemoteViews(context.packageName, layoutRes)
        applyBackground(
            views = views,
            viewId = R.id.widget_root,
            bgRes = palette.cardBgRes,
            dynamicTint = palette.dynamicCardBg,
            palette = palette,
            isDefaultAdaptive = true,
            adaptiveRes = R.drawable.widget_bg_card,
            resetAdaptive = resetAdaptive,
        )
        applyBackground(
            views = views,
            viewId = R.id.widget_left_tile,
            bgRes = palette.tileBgRes,
            dynamicTint = palette.dynamicTileBg,
            palette = palette,
            isDefaultAdaptive = true,
            adaptiveRes = R.drawable.widget_bg_tile,
            resetAdaptive = resetAdaptive,
        )
        applyBackground(
            views = views,
            viewId = R.id.widget_right_tile,
            bgRes = palette.tileBgRes,
            dynamicTint = palette.dynamicTileBg,
            palette = palette,
            isDefaultAdaptive = true,
            adaptiveRes = R.drawable.widget_bg_tile,
            resetAdaptive = resetAdaptive,
        )
        applyBackground(
            views = views,
            viewId = R.id.widget_case_tile,
            bgRes = palette.tileBgRes,
            dynamicTint = palette.dynamicTileBg,
            palette = palette,
            isDefaultAdaptive = true,
            adaptiveRes = R.drawable.widget_bg_tile,
            resetAdaptive = resetAdaptive,
        )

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
            applyBackground(
                views = views,
                viewId = R.id.widget_ll_toggle,
                bgRes = palette.toggleOnRes,
                dynamicTint = palette.dynamicActiveBg,
                palette = palette,
                isDefaultAdaptive = false,
            )
            views.setTextColor(R.id.widget_ll_toggle, palette.activeFg)
        } else {
            applyBackground(
                views = views,
                viewId = R.id.widget_ll_toggle,
                bgRes = palette.toggleOffRes,
                dynamicTint = palette.dynamicToggleOffBg,
                palette = palette,
                isDefaultAdaptive = false,
                adaptiveRes = R.drawable.widget_toggle_off,
            )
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
        layoutVariant: SquareBatteryLayout,
        resetAdaptive: Boolean,
    ): RemoteViews {
        val isCompact = layoutVariant != SquareBatteryLayout.NORMAL
        val layoutRes = if (isCompact) {
            R.layout.widget_square_battery_compact
        } else {
            R.layout.widget_square_battery
        }
        val views = RemoteViews(context.packageName, layoutRes)
        applyBackground(
            views = views,
            viewId = R.id.widget_root,
            bgRes = palette.cardBgRes,
            dynamicTint = palette.dynamicCardBg,
            palette = palette,
            isDefaultAdaptive = true,
            adaptiveRes = R.drawable.widget_bg_card,
            resetAdaptive = resetAdaptive,
        )
        applyBackground(
            views = views,
            viewId = R.id.widget_left_tile,
            bgRes = palette.tileBgRes,
            dynamicTint = palette.dynamicTileBg,
            palette = palette,
            isDefaultAdaptive = true,
            adaptiveRes = R.drawable.widget_bg_tile,
            resetAdaptive = resetAdaptive,
        )
        applyBackground(
            views = views,
            viewId = R.id.widget_right_tile,
            bgRes = palette.tileBgRes,
            dynamicTint = palette.dynamicTileBg,
            palette = palette,
            isDefaultAdaptive = true,
            adaptiveRes = R.drawable.widget_bg_tile,
            resetAdaptive = resetAdaptive,
        )
        applyBackground(
            views = views,
            viewId = R.id.widget_case_tile,
            bgRes = palette.tileBgRes,
            dynamicTint = palette.dynamicTileBg,
            palette = palette,
            isDefaultAdaptive = true,
            adaptiveRes = R.drawable.widget_bg_tile,
            resetAdaptive = resetAdaptive,
        )

        views.setInt(R.id.widget_status_dot, "setColorFilter", statusDotColor(snapshot, palette))
        if (!isCompact) {
            views.setTextViewText(R.id.widget_status_text, statusLabel(snapshot))
            views.setTextColor(R.id.widget_status_text, palette.muted)
        } else {
            val useShortLabels = layoutVariant == SquareBatteryLayout.COMPACT_NARROW
            views.setTextViewText(
                R.id.widget_left_label,
                context.getString(if (useShortLabels) R.string.widget_left_short else R.string.widget_left_label),
            )
            views.setTextViewText(
                R.id.widget_case_label,
                context.getString(if (useShortLabels) R.string.widget_case_short else R.string.widget_case_label),
            )
            views.setTextViewText(
                R.id.widget_right_label,
                context.getString(if (useShortLabels) R.string.widget_right_short else R.string.widget_right_label),
            )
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
        layoutVariant: LowLatencyButtonLayout,
    ): RemoteViews {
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
            applyBackground(
                views = views,
                viewId = R.id.widget_root,
                bgRes = palette.activeBgRes,
                dynamicTint = palette.dynamicActiveBg,
                palette = palette,
                isDefaultAdaptive = false,
            )
            views.setInt(R.id.widget_ll_icon, "setColorFilter", palette.activeFg)
            if (isWide) {
                views.setTextColor(R.id.widget_ll_title, palette.activeFg)
            }
            views.setTextColor(R.id.widget_ll_state, palette.activeMuted)
        } else {
            applyBackground(
                views = views,
                viewId = R.id.widget_root,
                bgRes = if (isWide) palette.pillBgRes else palette.cardBgRes,
                dynamicTint = palette.dynamicCardBg,
                palette = palette,
                isDefaultAdaptive = false,
                adaptiveRes = if (isWide) R.drawable.widget_bg_pill else R.drawable.widget_bg_card,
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
