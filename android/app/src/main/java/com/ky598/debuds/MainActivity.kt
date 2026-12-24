package com.ky598.debuds

import android.Manifest
import android.annotation.SuppressLint
import android.content.Intent
import android.graphics.Color
import android.os.Build
import android.os.Bundle
import android.provider.Settings
import androidx.activity.ComponentActivity
import androidx.activity.SystemBarStyle
import androidx.activity.compose.setContent
import androidx.activity.enableEdgeToEdge
import androidx.activity.result.contract.ActivityResultContracts
import androidx.activity.viewModels
import androidx.compose.foundation.isSystemInDarkTheme
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.core.net.toUri
import androidx.core.splashscreen.SplashScreen.Companion.installSplashScreen
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import com.ky598.debuds.background.LiveCompanionService
import com.ky598.debuds.protocol.EpochPolicy
import com.ky598.debuds.ui.DebudsScreen
import com.ky598.debuds.ui.DebudsViewModel
import com.ky598.debuds.ui.theme.DebudsTheme

class MainActivity : ComponentActivity() {
    private val appContainer: DebudsAppContainer by lazy {
        DebudsApplication.container(this)
    }

    private val viewModel: DebudsViewModel by viewModels {
        DebudsViewModel.factory(appContainer.controller, applicationContext)
    }

    private val bluetoothPermissionLauncher = registerForActivityResult(
        ActivityResultContracts.RequestPermission(),
    ) {
        viewModel.onBluetoothPermissionResult()
    }

    private val notificationPermissionLauncher = registerForActivityResult(
        ActivityResultContracts.RequestPermission(),
    ) { granted ->
        if (granted) {
            viewModel.onToggleLiveCompanion(true)
        } else {
            viewModel.onNotificationPermissionDenied()
        }
    }

    private val batteryOptimizationLauncher = registerForActivityResult(
        ActivityResultContracts.StartActivityForResult(),
    ) {
        viewModel.refreshBatteryOptimizationState()
    }

    override fun onCreate(savedInstanceState: Bundle?) {
        installSplashScreen()
        super.onCreate(savedInstanceState)

        enableEdgeToEdge()

        setContent {
            val uiState by viewModel.uiState.collectAsStateWithLifecycle()
            val isDark = EpochPolicy.resolveIsDarkTheme(
                themeMode = uiState.themeMode,
                systemNightMode = isSystemInDarkTheme(),
            )

            LaunchedEffect(isDark) {
                val barStyle = if (isDark) {
                    SystemBarStyle.dark(Color.TRANSPARENT)
                } else {
                    SystemBarStyle.light(Color.TRANSPARENT, Color.TRANSPARENT)
                }
                enableEdgeToEdge(
                    statusBarStyle = barStyle,
                    navigationBarStyle = barStyle,
                )
            }

            DebudsTheme(themeMode = uiState.themeMode) {
                DebudsScreen(
                    uiState = uiState,
                    onToggleLowLatency = viewModel::onToggleLowLatency,
                    onToggleAutoLowLatency = viewModel::onToggleAutoLowLatency,
                    onToggleLiveCompanion = ::handleToggleLiveCompanion,
                    onRequestBackgroundAccess = ::requestBatteryOptimizationExemption,
                    onSelectTheme = viewModel::onSelectTheme,
                    onRetryConnection = viewModel::onRetryConnection,
                    onRequestBluetoothPermission = ::requestBluetoothPermission,
                )
            }
        }
    }

    override fun onStart() {
        super.onStart()
        appContainer.controller.setForegroundActive(true)
        viewModel.refreshBatteryOptimizationState()
    }

    override fun onStop() {
        super.onStop()
        appContainer.controller.setForegroundActive(false)
    }

    private fun handleToggleLiveCompanion(enabled: Boolean) {
        if (enabled &&
            Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU &&
            !LiveCompanionService.hasNotificationPermission(this)
        ) {
            notificationPermissionLauncher.launch(Manifest.permission.POST_NOTIFICATIONS)
            return
        }
        viewModel.onToggleLiveCompanion(enabled)
    }

    private fun requestBluetoothPermission() {
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.S) {
            bluetoothPermissionLauncher.launch(Manifest.permission.BLUETOOTH_CONNECT)
        } else {
            viewModel.onBluetoothPermissionResult()
        }
    }

    @SuppressLint("BatteryLife")
    private fun requestBatteryOptimizationExemption() {
        val directIntent = Intent(Settings.ACTION_REQUEST_IGNORE_BATTERY_OPTIMIZATIONS).apply {
            data = "package:$packageName".toUri()
        }
        val launched = runCatching {
            batteryOptimizationLauncher.launch(directIntent)
        }.isSuccess
        if (!launched) {
            runCatching {
                batteryOptimizationLauncher.launch(
                    Intent(Settings.ACTION_IGNORE_BATTERY_OPTIMIZATION_SETTINGS),
                )
            }
        }
    }
}
