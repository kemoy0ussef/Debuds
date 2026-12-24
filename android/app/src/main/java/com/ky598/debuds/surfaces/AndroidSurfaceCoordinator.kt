package com.ky598.debuds.surfaces

import android.content.Context

/**
 * Production [SurfaceCoordinator] delegating to home-screen widgets and the Quick Settings tile.
 */
object AndroidSurfaceCoordinator : SurfaceCoordinator {
    override fun hasAnyWidgets(context: Context): Boolean = WidgetUpdater.hasAnyWidgets(context)
    override fun updateAllWidgets(context: Context) = WidgetUpdater.updateAll(context)
    override fun forceUpdateAllWidgets(context: Context) = WidgetUpdater.forceUpdateAll(context)
    override fun requestTileRefresh(context: Context) = LowLatencyTileService.requestRefresh(context)
}
