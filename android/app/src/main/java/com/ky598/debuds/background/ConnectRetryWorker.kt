package com.ky598.debuds.background

import android.content.Context
import android.os.Build
import android.util.Log
import androidx.work.BackoffPolicy
import androidx.work.CoroutineWorker
import androidx.work.Data
import androidx.work.ExistingWorkPolicy
import androidx.work.OneTimeWorkRequestBuilder
import androidx.work.OutOfQuotaPolicy
import androidx.work.WorkManager
import androidx.work.WorkerParameters
import com.ky598.debuds.DebudsApplication
import com.ky598.debuds.bluetooth.BackgroundConnectResult
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import java.util.concurrent.TimeUnit

private const val RETRY_WORKER_TAG = "DebudsConnectRetry"
private const val UNIQUE_RETRY_WORK_NAME = "debuds_connect_retry"
private const val KEY_DEVICE_ADDRESS = "device_address"
private const val MAX_RETRY_ATTEMPTS = 4

/**
 * Expedited WorkManager fallback invoked when BluetoothEventReceiver's fast inline window
 * finishes before RFCOMM is ready on the earbuds. Verifies live A2DP/HFP connection before retrying.
 */
class ConnectRetryWorker(
    appContext: Context,
    params: WorkerParameters,
) : CoroutineWorker(appContext, params) {

    override suspend fun doWork(): Result = withContext(Dispatchers.IO) {
        val controller = DebudsApplication.container(applicationContext).controller
        if (!controller.store.isUserUnlocked()) {
            return@withContext Result.success()
        }
        if (!controller.isTargetCurrentlyConnected()) {
            controller.reconcileWithLiveBluetooth()
            return@withContext Result.success()
        }

        val address = inputData.getString(KEY_DEVICE_ADDRESS)
        val outcome = controller.handleBackgroundConnectFast(address, 6500L)
        Log.d(RETRY_WORKER_TAG, "Attempt=$runAttemptCount outcome=$outcome")

        when (outcome) {
            BackgroundConnectResult.CONFIRMED,
            BackgroundConnectResult.NOT_CONNECTED,
            -> Result.success()

            BackgroundConnectResult.RETRY_NEEDED -> {
                if (runAttemptCount < MAX_RETRY_ATTEMPTS && controller.isTargetCurrentlyConnected()) {
                    Result.retry()
                } else {
                    Result.success()
                }
            }
        }
    }

    companion object {
        fun enqueue(context: Context, deviceAddress: String?) {
            val input = Data.Builder().apply {
                if (deviceAddress != null) {
                    putString(KEY_DEVICE_ADDRESS, deviceAddress)
                }
            }.build()

            val requestBuilder = OneTimeWorkRequestBuilder<ConnectRetryWorker>()
                .setInputData(input)
                .setBackoffCriteria(BackoffPolicy.EXPONENTIAL, 10L, TimeUnit.SECONDS)

            // On API 31+, expedited work uses JobScheduler directly without a foreground notification.
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.S) {
                requestBuilder.setExpedited(OutOfQuotaPolicy.RUN_AS_NON_EXPEDITED_WORK_REQUEST)
            }

            val request = requestBuilder.build()

            runCatching {
                WorkManager.getInstance(context.applicationContext).enqueueUniqueWork(
                    UNIQUE_RETRY_WORK_NAME,
                    ExistingWorkPolicy.REPLACE,
                    request,
                )
            }
        }

        fun cancel(context: Context) {
            runCatching {
                WorkManager.getInstance(context.applicationContext)
                    .cancelUniqueWork(UNIQUE_RETRY_WORK_NAME)
            }
        }
    }
}
