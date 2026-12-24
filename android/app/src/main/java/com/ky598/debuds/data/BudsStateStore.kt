package com.ky598.debuds.data

import android.content.Context
import android.content.SharedPreferences
import android.content.res.Configuration
import android.os.UserManager
import androidx.core.content.edit
import com.ky598.debuds.protocol.CaseBattery
import com.ky598.debuds.protocol.ConnectStrategy
import com.ky598.debuds.protocol.ConnectionStatus
import com.ky598.debuds.protocol.DeviceSnapshot
import com.ky598.debuds.protocol.DisconnectedReason
import com.ky598.debuds.protocol.EarbudBattery
import com.ky598.debuds.protocol.EpochPolicy
import com.ky598.debuds.protocol.EpochState
import com.ky598.debuds.protocol.LowLatencyState
import com.ky598.debuds.protocol.ThemeMode

private const val STATE_PREFS_NAME = "debuds_state_prefs"
private const val THEME_PREFS_NAME = "debuds_theme_prefs"
private const val KEY_THEME_MODE = "theme_mode"
private const val KEY_APPLIED_OS_NIGHT_MODE = "applied_os_night_mode"

private const val KEY_STATUS = "status"
private const val KEY_REASON = "reason"
private const val KEY_LEFT_PCT = "left_pct"
private const val KEY_LEFT_CHARGING = "left_charging"
private const val KEY_RIGHT_PCT = "right_pct"
private const val KEY_RIGHT_CHARGING = "right_charging"
private const val KEY_CASE_PCT = "case_pct"
private const val KEY_CASE_CHARGING = "case_charging"
private const val KEY_CASE_LIVE = "case_live"
private const val KEY_CASE_UPDATED_AT = "case_updated_at"
private const val KEY_LL_ENABLED = "ll_enabled"
private const val KEY_AUTO_LL = "auto_low_latency"
private const val KEY_LIVE_COMPANION = "live_companion"
private const val KEY_PREFERRED_STRATEGY_KIND = "preferred_strategy_kind"
private const val KEY_PREFERRED_STRATEGY_UUID = "preferred_strategy_uuid"
private const val KEY_EPOCH_CONNECTED = "epoch_connected"
private const val KEY_EPOCH_AUTO_APPLIED = "epoch_auto_applied"
private const val KEY_EPOCH_MANUAL_OVERRIDE = "epoch_manual_override"
private const val KEY_TARGET_ADDRESS = "target_address"
private const val KEY_QS_TILE_ADDED = "qs_tile_added"

/**
 * Single persisted state store on Android for Debuds (SharedPreferences).
 * Guards against Direct Boot locked storage to avoid IllegalStateException on reboot.
 */
class BudsStateStore(private val appContext: Context) {
    fun isUserUnlocked(): Boolean {
        val userManager = appContext.getSystemService(Context.USER_SERVICE) as? UserManager
        return userManager?.isUserUnlocked != false
    }

    private fun statePrefs(): SharedPreferences? {
        if (!isUserUnlocked()) {
            return null
        }
        return runCatching {
            appContext.getSharedPreferences(STATE_PREFS_NAME, Context.MODE_PRIVATE)
        }.getOrNull()
    }

    private fun themePrefs(): SharedPreferences? {
        if (!isUserUnlocked()) {
            return null
        }
        return runCatching {
            appContext.getSharedPreferences(THEME_PREFS_NAME, Context.MODE_PRIVATE)
        }.getOrNull()
    }

    fun loadSnapshot(): DeviceSnapshot {
        val prefs = statePrefs() ?: return DeviceSnapshot.disconnected(
            reason = DisconnectedReason.WAITING,
            lastCasePct = null,
            lastCaseUpdatedAt = null,
        )

        val status = EpochPolicy.sanitizePersistedStatus(prefs.getString(KEY_STATUS, null))
        val reason = DisconnectedReason.fromWire(prefs.getString(KEY_REASON, null))

        val leftPct = prefs.getInt(KEY_LEFT_PCT, -1)
        val left = if (leftPct in 0..100) {
            EarbudBattery(leftPct, prefs.getBoolean(KEY_LEFT_CHARGING, false))
        } else {
            null
        }

        val rightPct = prefs.getInt(KEY_RIGHT_PCT, -1)
        val right = if (rightPct in 0..100) {
            EarbudBattery(rightPct, prefs.getBoolean(KEY_RIGHT_CHARGING, false))
        } else {
            null
        }

        val casePctRaw = prefs.getInt(KEY_CASE_PCT, -1)
        val casePct = if (casePctRaw in 0..100) casePctRaw else null
        val caseUpdatedRaw = prefs.getLong(KEY_CASE_UPDATED_AT, -1L)
        val caseUpdatedAt = if (caseUpdatedRaw >= 0L) caseUpdatedRaw else null
        val caseLive = prefs.getBoolean(KEY_CASE_LIVE, false)
        val caseCharging = caseLive && prefs.getBoolean(KEY_CASE_CHARGING, false)

        val llEnabled = when (prefs.getInt(KEY_LL_ENABLED, -1)) {
            1 -> true
            0 -> false
            else -> null
        }

        return DeviceSnapshot(
            status = status,
            reason = if (status == ConnectionStatus.DISCONNECTED) {
                reason ?: DisconnectedReason.WAITING
            } else {
                null
            },
            left = if (status == ConnectionStatus.DISCONNECTED) null else left,
            right = if (status == ConnectionStatus.DISCONNECTED) null else right,
            caseBattery = CaseBattery(
                percentage = casePct,
                isCharging = if (status == ConnectionStatus.DISCONNECTED) false else caseCharging,
                isLive = if (status == ConnectionStatus.DISCONNECTED) false else caseLive,
                lastUpdatedAt = caseUpdatedAt,
            ),
            lowLatency = LowLatencyState(
                enabled = if (status == ConnectionStatus.DISCONNECTED) null else llEnabled,
                pending = false,
            ),
        )
    }

    fun saveSnapshot(snapshot: DeviceSnapshot) {
        val prefs = statePrefs() ?: return
        val persistedStatus = if (snapshot.status == ConnectionStatus.CONNECTING) {
            ConnectionStatus.DISCONNECTED
        } else {
            snapshot.status
        }
        prefs.edit {
            putString(KEY_STATUS, persistedStatus.wireValue)
            if (persistedStatus == ConnectionStatus.DISCONNECTED) {
                putString(KEY_REASON, (snapshot.reason ?: DisconnectedReason.WAITING).wireValue)
            } else if (snapshot.reason != null) {
                putString(KEY_REASON, snapshot.reason.wireValue)
            } else {
                remove(KEY_REASON)
            }

            if (snapshot.left != null) {
                putInt(KEY_LEFT_PCT, snapshot.left.percentage)
                putBoolean(KEY_LEFT_CHARGING, snapshot.left.isCharging)
            } else {
                remove(KEY_LEFT_PCT)
                putBoolean(KEY_LEFT_CHARGING, false)
            }

            if (snapshot.right != null) {
                putInt(KEY_RIGHT_PCT, snapshot.right.percentage)
                putBoolean(KEY_RIGHT_CHARGING, snapshot.right.isCharging)
            } else {
                remove(KEY_RIGHT_PCT)
                putBoolean(KEY_RIGHT_CHARGING, false)
            }

            if (snapshot.caseBattery.percentage != null) {
                putInt(KEY_CASE_PCT, snapshot.caseBattery.percentage)
            } else {
                remove(KEY_CASE_PCT)
            }
            putBoolean(KEY_CASE_CHARGING, snapshot.caseBattery.isCharging)
            putBoolean(KEY_CASE_LIVE, snapshot.caseBattery.isLive)
            if (snapshot.caseBattery.lastUpdatedAt != null) {
                putLong(KEY_CASE_UPDATED_AT, snapshot.caseBattery.lastUpdatedAt)
            } else {
                remove(KEY_CASE_UPDATED_AT)
            }

            val llWire = when (snapshot.lowLatency.enabled) {
                true -> 1
                false -> 0
                null -> -1
            }
            putInt(KEY_LL_ENABLED, llWire)
        }
    }

    fun loadLastCaseBattery(): Pair<Int?, Long?> {
        val prefs = statePrefs() ?: return null to null
        val pct = prefs.getInt(KEY_CASE_PCT, -1).takeIf { it in 0..100 }
        val ts = prefs.getLong(KEY_CASE_UPDATED_AT, -1L).takeIf { it >= 0L }
        return pct to ts
    }

    fun getAutoLowLatency(): Boolean {
        val prefs = statePrefs() ?: return false
        return prefs.getBoolean(KEY_AUTO_LL, false)
    }

    fun setAutoLowLatency(enabled: Boolean) {
        val prefs = statePrefs() ?: return
        prefs.edit { putBoolean(KEY_AUTO_LL, enabled) }
    }

    fun getLiveCompanion(): Boolean {
        val prefs = statePrefs() ?: return false
        return prefs.getBoolean(KEY_LIVE_COMPANION, false)
    }

    fun setLiveCompanion(enabled: Boolean) {
        val prefs = statePrefs() ?: return
        prefs.edit { putBoolean(KEY_LIVE_COMPANION, enabled) }
    }

    fun isQsTileAdded(): Boolean {
        val prefs = statePrefs() ?: return false
        return prefs.getBoolean(KEY_QS_TILE_ADDED, false)
    }

    fun setQsTileAdded(added: Boolean) {
        val prefs = statePrefs() ?: return
        if (prefs.getBoolean(KEY_QS_TILE_ADDED, false) != added) {
            prefs.edit { putBoolean(KEY_QS_TILE_ADDED, added) }
        }
    }

    fun loadPreferredStrategy(): ConnectStrategy? {
        val prefs = statePrefs() ?: return null
        val kind = prefs.getString(KEY_PREFERRED_STRATEGY_KIND, null)?.takeIf { it.isNotEmpty() }
            ?: return null
        val uuid = prefs.getString(KEY_PREFERRED_STRATEGY_UUID, null)?.takeIf { it.isNotEmpty() }
        return ConnectStrategy(kind = kind, uuid = uuid)
    }

    fun savePreferredStrategy(strategy: ConnectStrategy) {
        val prefs = statePrefs() ?: return
        prefs.edit {
            putString(KEY_PREFERRED_STRATEGY_KIND, strategy.kind)
            if (strategy.uuid != null) {
                putString(KEY_PREFERRED_STRATEGY_UUID, strategy.uuid)
            } else {
                remove(KEY_PREFERRED_STRATEGY_UUID)
            }
        }
    }

    fun loadEpochState(): EpochState {
        val prefs = statePrefs() ?: return EpochState()
        val llEnabled = when (prefs.getInt(KEY_LL_ENABLED, -1)) {
            1 -> true
            0 -> false
            else -> null
        }
        return EpochState(
            connected = prefs.getBoolean(KEY_EPOCH_CONNECTED, false),
            lowLatencyEnabled = llEnabled,
            autoLowLatencyApplied = prefs.getBoolean(KEY_EPOCH_AUTO_APPLIED, false),
            manualOverrideInEpoch = prefs.getBoolean(KEY_EPOCH_MANUAL_OVERRIDE, false),
            targetAddress = prefs.getString(KEY_TARGET_ADDRESS, null),
        )
    }

    fun saveEpochState(epoch: EpochState) {
        val prefs = statePrefs() ?: return
        prefs.edit {
            putBoolean(KEY_EPOCH_CONNECTED, epoch.connected)
            putBoolean(KEY_EPOCH_AUTO_APPLIED, epoch.autoLowLatencyApplied)
            putBoolean(KEY_EPOCH_MANUAL_OVERRIDE, epoch.manualOverrideInEpoch)
            if (epoch.targetAddress != null) {
                putString(KEY_TARGET_ADDRESS, epoch.targetAddress)
            } else {
                remove(KEY_TARGET_ADDRESS)
            }
        }
    }

    fun loadThemeMode(): ThemeMode {
        val prefs = themePrefs() ?: return ThemeMode.SYSTEM
        return ThemeMode.fromWire(prefs.getString(KEY_THEME_MODE, ThemeMode.SYSTEM.wireValue))
    }

    fun saveThemeMode(mode: ThemeMode) {
        val prefs = themePrefs() ?: return
        prefs.edit { putString(KEY_THEME_MODE, mode.wireValue) }
    }

    fun loadAppliedOsNightMode(): ThemeMode? {
        val prefs = themePrefs() ?: return null
        val raw = prefs.getString(KEY_APPLIED_OS_NIGHT_MODE, null) ?: return null
        return ThemeMode.fromWire(raw)
    }

    fun saveAppliedOsNightMode(mode: ThemeMode) {
        val prefs = themePrefs() ?: return
        prefs.edit { putString(KEY_APPLIED_OS_NIGHT_MODE, mode.wireValue) }
    }

    fun isDarkTheme(context: Context = appContext): Boolean {
        val systemNight =
            (context.resources.configuration.uiMode and Configuration.UI_MODE_NIGHT_MASK) ==
                Configuration.UI_MODE_NIGHT_YES
        return EpochPolicy.resolveIsDarkTheme(loadThemeMode(), systemNight)
    }
}
