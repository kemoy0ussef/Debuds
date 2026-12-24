package com.ky598.debuds.ui

import android.content.Context
import androidx.compose.runtime.Immutable
import androidx.lifecycle.ViewModel
import androidx.lifecycle.ViewModelProvider
import androidx.lifecycle.viewModelScope
import com.ky598.debuds.R
import com.ky598.debuds.background.LiveCompanionService
import com.ky598.debuds.bluetooth.BudsController
import com.ky598.debuds.protocol.ConnectionStatus
import com.ky598.debuds.protocol.DeviceSnapshot
import com.ky598.debuds.protocol.ThemeMode
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.SharingStarted
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.combine
import kotlinx.coroutines.flow.stateIn
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext

private const val LOW_LATENCY_ERROR_TIMEOUT_MS = 3000L
private const val LOW_LATENCY_ERROR_MESSAGE = "Unable to update mode"

@Immutable
data class DebudsUiState(
    val snapshot: DeviceSnapshot,
    val autoLowLatency: Boolean,
    val autoLowLatencyPending: Boolean,
    val liveCompanion: Boolean,
    val liveCompanionPending: Boolean,
    val liveCompanionHint: String?,
    val themeMode: ThemeMode,
    val batteryOptimizationIgnored: Boolean,
    val lowLatencyErrorHint: String?,
) {
    val showBatteryOptimizationHint: Boolean
        get() = autoLowLatency && !batteryOptimizationIgnored
}

class DebudsViewModel(
    private val controller: BudsController,
    private val appContext: Context,
) : ViewModel() {

    private val autoLowLatencyPending = MutableStateFlow(false)
    private val liveCompanionPending = MutableStateFlow(false)
    private val liveCompanionHint = MutableStateFlow<String?>(null)
    private val batteryOptimizationIgnored = MutableStateFlow(controller.isBatteryOptimizationIgnored())
    private val lowLatencyErrorHint = MutableStateFlow<String?>(null)
    private var errorClearJob: Job? = null
    private var liveCompanionHintClearJob: Job? = null

    private data class AuxiliaryState(
        val autoLowLatencyPending: Boolean,
        val liveCompanionPending: Boolean,
        val liveCompanionHint: String?,
        val batteryOptimizationIgnored: Boolean,
        val lowLatencyErrorHint: String?,
    )

    private val auxiliaryState = combine(
        autoLowLatencyPending,
        liveCompanionPending,
        liveCompanionHint,
        batteryOptimizationIgnored,
        lowLatencyErrorHint,
    ) { autoPending, livePending, liveHint, batteryIgnored, errorHint ->
        AuxiliaryState(
            autoLowLatencyPending = autoPending,
            liveCompanionPending = livePending,
            liveCompanionHint = liveHint,
            batteryOptimizationIgnored = batteryIgnored,
            lowLatencyErrorHint = errorHint,
        )
    }

    val uiState: StateFlow<DebudsUiState> = combine(
        controller.snapshot,
        controller.autoLowLatency,
        controller.liveCompanion,
        controller.themeMode,
        auxiliaryState,
    ) { snapshot, autoLl, liveComp, themeMode, aux ->
        DebudsUiState(
            snapshot = snapshot,
            autoLowLatency = autoLl,
            autoLowLatencyPending = aux.autoLowLatencyPending,
            liveCompanion = liveComp,
            liveCompanionPending = aux.liveCompanionPending,
            liveCompanionHint = aux.liveCompanionHint,
            themeMode = themeMode,
            batteryOptimizationIgnored = aux.batteryOptimizationIgnored,
            lowLatencyErrorHint = if (snapshot.status == ConnectionStatus.CONNECTED) {
                aux.lowLatencyErrorHint
            } else {
                null
            },
        )
    }.stateIn(
        scope = viewModelScope,
        started = SharingStarted.WhileSubscribed(5000L),
        initialValue = DebudsUiState(
            snapshot = controller.currentSnapshot(),
            autoLowLatency = controller.getAutoLowLatency(),
            autoLowLatencyPending = false,
            liveCompanion = controller.getLiveCompanion(),
            liveCompanionPending = false,
            liveCompanionHint = null,
            themeMode = controller.themeMode.value,
            batteryOptimizationIgnored = batteryOptimizationIgnored.value,
            lowLatencyErrorHint = null,
        ),
    )

    init {
        viewModelScope.launch {
            controller.snapshot.collect { snap ->
                if (snap.status != ConnectionStatus.CONNECTED) {
                    clearLowLatencyErrorHint()
                }
            }
        }
    }

    fun onToggleLowLatency(enabled: Boolean) {
        clearLowLatencyErrorHint()
        viewModelScope.launch {
            val result = controller.setLowLatency(enabled)
            if (result.isFailure && controller.currentSnapshot().status == ConnectionStatus.CONNECTED) {
                showTemporaryErrorHint(LOW_LATENCY_ERROR_MESSAGE)
            }
        }
    }

    fun onToggleAutoLowLatency(enabled: Boolean) {
        if (autoLowLatencyPending.value) {
            return
        }
        autoLowLatencyPending.value = true
        viewModelScope.launch {
            try {
                withContext(Dispatchers.IO) {
                    controller.setAutoLowLatency(enabled)
                }
                if (enabled) {
                    refreshBatteryOptimizationState()
                }
            } finally {
                autoLowLatencyPending.value = false
            }
        }
    }

    fun onToggleLiveCompanion(enabled: Boolean) {
        if (liveCompanionPending.value) {
            return
        }
        clearLiveCompanionHint()
        liveCompanionPending.value = true
        viewModelScope.launch {
            try {
                withContext(Dispatchers.IO) {
                    controller.setLiveCompanion(enabled)
                    if (enabled) {
                        if (controller.currentSnapshot().status == ConnectionStatus.CONNECTED ||
                            controller.isTargetCurrentlyConnected()
                        ) {
                            LiveCompanionService.start(appContext)
                        }
                    } else {
                        LiveCompanionService.stop(appContext)
                    }
                }
            } finally {
                liveCompanionPending.value = false
            }
        }
    }

    fun onNotificationPermissionDenied() {
        liveCompanionHintClearJob?.cancel()
        liveCompanionHint.value = appContext.getString(R.string.hint_notification_permission)
        liveCompanionHintClearJob = viewModelScope.launch {
            delay(LOW_LATENCY_ERROR_TIMEOUT_MS)
            liveCompanionHint.value = null
            liveCompanionHintClearJob = null
        }
    }

    private fun clearLiveCompanionHint() {
        liveCompanionHintClearJob?.cancel()
        liveCompanionHintClearJob = null
        liveCompanionHint.value = null
    }

    fun onSelectTheme(mode: ThemeMode) {
        controller.setThemeMode(mode)
    }

    fun onRetryConnection() {
        clearLowLatencyErrorHint()
        controller.retryConnection()
    }

    fun onBluetoothPermissionResult() {
        clearLowLatencyErrorHint()
        viewModelScope.launch(Dispatchers.IO) {
            controller.onPermissionUpdated()
        }
    }

    fun refreshBatteryOptimizationState() {
        batteryOptimizationIgnored.value = controller.isBatteryOptimizationIgnored()
    }

    private fun clearLowLatencyErrorHint() {
        errorClearJob?.cancel()
        errorClearJob = null
        lowLatencyErrorHint.value = null
    }

    private fun showTemporaryErrorHint(message: String) {
        errorClearJob?.cancel()
        lowLatencyErrorHint.value = message
        errorClearJob = viewModelScope.launch {
            delay(LOW_LATENCY_ERROR_TIMEOUT_MS)
            lowLatencyErrorHint.value = null
            errorClearJob = null
        }
    }

    companion object {
        fun factory(
            controller: BudsController,
            appContext: Context,
        ): ViewModelProvider.Factory =
            object : ViewModelProvider.Factory {
                @Suppress("UNCHECKED_CAST")
                override fun <T : ViewModel> create(modelClass: Class<T>): T {
                    require(modelClass.isAssignableFrom(DebudsViewModel::class.java)) {
                        "Unknown ViewModel class: ${modelClass.name}"
                    }
                    return DebudsViewModel(controller, appContext.applicationContext) as T
                }
            }
    }
}
