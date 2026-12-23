package com.ky598.debuds

import android.content.Context
import com.ky598.debuds.bluetooth.BudsController
import com.ky598.debuds.data.BudsStateStore
import com.ky598.debuds.surfaces.AndroidSurfaceCoordinator
import com.ky598.debuds.surfaces.SurfaceCoordinator

/**
 * Manual dependency container owned by [DebudsApplication].
 */
class DebudsAppContainer(
    appContext: Context,
    val surfaceCoordinator: SurfaceCoordinator = AndroidSurfaceCoordinator,
) {
    val store: BudsStateStore = BudsStateStore(appContext)
    val controller: BudsController = BudsController(appContext, store)
}
