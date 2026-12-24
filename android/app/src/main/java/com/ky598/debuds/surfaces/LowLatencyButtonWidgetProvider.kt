package com.ky598.debuds.surfaces

import android.appwidget.AppWidgetManager
import android.appwidget.AppWidgetProvider
import android.content.Context
import android.os.Bundle
import com.ky598.debuds.DebudsApplication
import com.ky598.debuds.background.BatteryRefreshWorker

class LowLatencyButtonWidgetProvider : AppWidgetProvider() {
    override fun onUpdate(
        context: Context,
        appWidgetManager: AppWidgetManager,
        appWidgetIds: IntArray,
    ) {
        val controller = DebudsApplication.container(context.applicationContext).controller
        BatteryRefreshWorker.syncSchedule(context, controller.currentSnapshot())
        for (widgetId in appWidgetIds) {
            WidgetUpdater.updateLowLatencyButtonWidget(context, appWidgetManager, widgetId)
        }
        BatteryRefreshWorker.enqueueImmediateIfStale(context)
    }

    override fun onAppWidgetOptionsChanged(
        context: Context,
        appWidgetManager: AppWidgetManager,
        appWidgetId: Int,
        newOptions: Bundle,
    ) {
        WidgetUpdater.updateLowLatencyButtonWidget(
            context,
            appWidgetManager,
            widgetId = appWidgetId,
            options = newOptions,
        )
    }

    override fun onDeleted(context: Context, appWidgetIds: IntArray) {
        WidgetUpdater.onWidgetsDeleted(appWidgetIds)
    }

    override fun onDisabled(context: Context) {
        WidgetUpdater.invalidateCache()
        val controller = DebudsApplication.container(context.applicationContext).controller
        BatteryRefreshWorker.syncSchedule(context, controller.currentSnapshot())
    }
}
