package com.ky598.debuds.surfaces

import android.content.Context

/**
 * Abstraction for synchronizing home-screen widgets and the Quick Settings tile.
 */
interface SurfaceCoordinator {
    fun hasAnyWidgets(context: Context): Boolean
    fun updateAllWidgets(context: Context)
    fun requestTileRefresh(context: Context)
}

/**
 * Default no-op implementation used until widgets and the Quick Settings tile are added in Phase 4.
 */
object NoOpSurfaceCoordinator : SurfaceCoordinator {
    override fun hasAnyWidgets(context: Context): Boolean = false
    override fun updateAllWidgets(context: Context) {}
    override fun requestTileRefresh(context: Context) {}
}
