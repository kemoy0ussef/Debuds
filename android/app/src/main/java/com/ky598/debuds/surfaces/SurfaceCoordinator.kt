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
