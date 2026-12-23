package com.ky598.debuds.background

import android.content.BroadcastReceiver
import android.util.Log
import java.util.concurrent.Executors
import java.util.concurrent.TimeUnit
import java.util.concurrent.atomic.AtomicBoolean

/**
 * Shared bounded `goAsync()` runner for BroadcastReceivers.
 * Uses a single daemon worker and a single daemon cap scheduler across all receivers
 * to keep thread count minimal while guaranteeing `PendingResult.finish()` well below ANR limits.
 */
object BoundedReceiverRunner {
    private val workerExecutor = Executors.newSingleThreadExecutor { runnable ->
        Thread(runnable, "debuds-receiver-worker").apply { isDaemon = true }
    }

    private val capScheduler = Executors.newSingleThreadScheduledExecutor { runnable ->
        Thread(runnable, "debuds-receiver-cap").apply { isDaemon = true }
    }

    fun run(
        receiver: BroadcastReceiver,
        tag: String,
        hardCapMs: Long = 6500L,
        onFinally: (() -> Unit)? = null,
        block: () -> Unit,
    ) {
        val pendingResult = receiver.goAsync()
        val finished = AtomicBoolean(false)

        fun finishOnce() {
            if (finished.compareAndSet(false, true)) {
                runCatching { pendingResult.finish() }
            }
        }

        val safetyFuture = capScheduler.schedule(
            {
                Log.d(tag, "goAsync safety cap reached; finishing receiver cleanly")
                finishOnce()
            },
            hardCapMs,
            TimeUnit.MILLISECONDS,
        )

        workerExecutor.execute {
            try {
                block()
            } catch (ex: Exception) {
                Log.d(tag, "Receiver async work error: ${ex.message}")
            } finally {
                safetyFuture.cancel(false)
                finishOnce()
                if (onFinally != null) {
                    runCatching { onFinally() }
                }
            }
        }
    }
}
