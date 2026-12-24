package com.ky598.debuds.ui.theme

import android.os.Build
import androidx.compose.animation.animateColorAsState
import androidx.compose.animation.core.FastOutSlowInEasing
import androidx.compose.animation.core.tween
import androidx.compose.foundation.isSystemInDarkTheme
import androidx.compose.material3.ColorScheme
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Typography
import androidx.compose.material3.darkColorScheme
import androidx.compose.material3.dynamicDarkColorScheme
import androidx.compose.material3.dynamicLightColorScheme
import androidx.compose.material3.lightColorScheme
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.Immutable
import androidx.compose.runtime.compositionLocalOf
import androidx.compose.runtime.getValue
import androidx.compose.runtime.remember
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalConfiguration
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.sp
import com.ky598.debuds.protocol.EpochPolicy
import com.ky598.debuds.protocol.ThemeMode

const val TABULAR_NUMERALS_FEATURE: String = "tnum"
private const val THEME_ANIMATION_DURATION_MS = 220

@Immutable
data class DebudsStatusColors(
    val connected: Color,
    val charging: Color,
    val lowBattery: Color,
)

private val LightStatusColors = DebudsStatusColors(
    connected = Color(0xFF16A34A),
    charging = Color(0xFF2563EB),
    lowBattery = Color(0xFFDC2626),
)

private val DarkStatusColors = DebudsStatusColors(
    connected = Color(0xFF34D399),
    charging = Color(0xFF60A5FA),
    lowBattery = Color(0xFFF87171),
)

val LocalDebudsStatusColors = compositionLocalOf { LightStatusColors }

private val MonochromeLightColorScheme = lightColorScheme(
    primary = Color(0xFF141414),
    onPrimary = Color(0xFFFFFFFF),
    primaryContainer = Color(0xFFE8E8E8),
    onPrimaryContainer = Color(0xFF141414),
    secondary = Color(0xFF3F3F46),
    onSecondary = Color(0xFFFFFFFF),
    secondaryContainer = Color(0xFFECECEE),
    onSecondaryContainer = Color(0xFF18181B),
    tertiary = Color(0xFF52525B),
    onTertiary = Color(0xFFFFFFFF),
    background = Color(0xFFFFFFFF),
    onBackground = Color(0xFF0A0A0A),
    surface = Color(0xFFFFFFFF),
    onSurface = Color(0xFF0A0A0A),
    surfaceVariant = Color(0xFFF4F4F5),
    onSurfaceVariant = Color(0xFF52525B),
    surfaceContainerLowest = Color(0xFFFFFFFF),
    surfaceContainerLow = Color(0xFFF6F6F7),
    surfaceContainer = Color(0xFFF0F0F2),
    surfaceContainerHigh = Color(0xFFEAEAEF),
    surfaceContainerHighest = Color(0xFFE2E2E7),
    outline = Color(0xFFA1A1AA),
    outlineVariant = Color(0xFFE4E4E7),
)

private val MonochromeDarkColorScheme = darkColorScheme(
    primary = Color(0xFFF4F4F5),
    onPrimary = Color(0xFF0A0A0A),
    primaryContainer = Color(0xFF27272A),
    onPrimaryContainer = Color(0xFFF4F4F5),
    secondary = Color(0xFFD4D4D8),
    onSecondary = Color(0xFF18181B),
    secondaryContainer = Color(0xFF27272A),
    onSecondaryContainer = Color(0xFFF4F4F5),
    tertiary = Color(0xFFA1A1AA),
    onTertiary = Color(0xFF18181B),
    background = Color(0xFF0A0A0A),
    onBackground = Color(0xFFFAFAFA),
    surface = Color(0xFF0A0A0A),
    onSurface = Color(0xFFFAFAFA),
    surfaceVariant = Color(0xFF18181B),
    onSurfaceVariant = Color(0xFFA1A1AA),
    surfaceContainerLowest = Color(0xFF0A0A0A),
    surfaceContainerLow = Color(0xFF141416),
    surfaceContainer = Color(0xFF1B1B1E),
    surfaceContainerHigh = Color(0xFF222226),
    surfaceContainerHighest = Color(0xFF2B2B30),
    outline = Color(0xFF52525B),
    outlineVariant = Color(0xFF27272A),
)

val DebudsTypography = Typography(
    headlineMedium = TextStyle(
        fontWeight = FontWeight.SemiBold,
        fontSize = 28.sp,
        lineHeight = 34.sp,
        letterSpacing = (-0.5).sp,
        fontFeatureSettings = TABULAR_NUMERALS_FEATURE,
    ),
    headlineSmall = TextStyle(
        fontWeight = FontWeight.SemiBold,
        fontSize = 22.sp,
        lineHeight = 28.sp,
        letterSpacing = (-0.3).sp,
    ),
    titleLarge = TextStyle(
        fontWeight = FontWeight.SemiBold,
        fontSize = 20.sp,
        lineHeight = 26.sp,
        letterSpacing = (-0.2).sp,
    ),
    titleMedium = TextStyle(
        fontWeight = FontWeight.Medium,
        fontSize = 16.sp,
        lineHeight = 22.sp,
        letterSpacing = 0.sp,
    ),
    bodyLarge = TextStyle(
        fontWeight = FontWeight.Normal,
        fontSize = 15.sp,
        lineHeight = 22.sp,
    ),
    bodyMedium = TextStyle(
        fontWeight = FontWeight.Normal,
        fontSize = 14.sp,
        lineHeight = 20.sp,
    ),
    bodySmall = TextStyle(
        fontWeight = FontWeight.Normal,
        fontSize = 12.sp,
        lineHeight = 16.sp,
    ),
    labelLarge = TextStyle(
        fontWeight = FontWeight.Medium,
        fontSize = 14.sp,
        lineHeight = 20.sp,
    ),
    labelMedium = TextStyle(
        fontWeight = FontWeight.Medium,
        fontSize = 12.sp,
        lineHeight = 16.sp,
    ),
)

@Composable
private fun animateThemeColor(target: Color, label: String): Color {
    val animated by animateColorAsState(
        targetValue = target,
        animationSpec = tween(
            durationMillis = THEME_ANIMATION_DURATION_MS,
            easing = FastOutSlowInEasing,
        ),
        label = label,
    )
    return animated
}

@Composable
private fun animateColorScheme(target: ColorScheme): ColorScheme = target.copy(
    primary = animateThemeColor(target.primary, "primary"),
    onPrimary = animateThemeColor(target.onPrimary, "onPrimary"),
    primaryContainer = animateThemeColor(target.primaryContainer, "primaryContainer"),
    onPrimaryContainer = animateThemeColor(target.onPrimaryContainer, "onPrimaryContainer"),
    inversePrimary = animateThemeColor(target.inversePrimary, "inversePrimary"),
    secondary = animateThemeColor(target.secondary, "secondary"),
    onSecondary = animateThemeColor(target.onSecondary, "onSecondary"),
    secondaryContainer = animateThemeColor(target.secondaryContainer, "secondaryContainer"),
    onSecondaryContainer = animateThemeColor(target.onSecondaryContainer, "onSecondaryContainer"),
    tertiary = animateThemeColor(target.tertiary, "tertiary"),
    onTertiary = animateThemeColor(target.onTertiary, "onTertiary"),
    tertiaryContainer = animateThemeColor(target.tertiaryContainer, "tertiaryContainer"),
    onTertiaryContainer = animateThemeColor(target.onTertiaryContainer, "onTertiaryContainer"),
    background = animateThemeColor(target.background, "background"),
    onBackground = animateThemeColor(target.onBackground, "onBackground"),
    surface = animateThemeColor(target.surface, "surface"),
    onSurface = animateThemeColor(target.onSurface, "onSurface"),
    surfaceVariant = animateThemeColor(target.surfaceVariant, "surfaceVariant"),
    onSurfaceVariant = animateThemeColor(target.onSurfaceVariant, "onSurfaceVariant"),
    surfaceTint = animateThemeColor(target.surfaceTint, "surfaceTint"),
    inverseSurface = animateThemeColor(target.inverseSurface, "inverseSurface"),
    inverseOnSurface = animateThemeColor(target.inverseOnSurface, "inverseOnSurface"),
    error = animateThemeColor(target.error, "error"),
    onError = animateThemeColor(target.onError, "onError"),
    errorContainer = animateThemeColor(target.errorContainer, "errorContainer"),
    onErrorContainer = animateThemeColor(target.onErrorContainer, "onErrorContainer"),
    outline = animateThemeColor(target.outline, "outline"),
    outlineVariant = animateThemeColor(target.outlineVariant, "outlineVariant"),
    scrim = animateThemeColor(target.scrim, "scrim"),
    surfaceBright = animateThemeColor(target.surfaceBright, "surfaceBright"),
    surfaceDim = animateThemeColor(target.surfaceDim, "surfaceDim"),
    surfaceContainer = animateThemeColor(target.surfaceContainer, "surfaceContainer"),
    surfaceContainerHigh = animateThemeColor(target.surfaceContainerHigh, "surfaceContainerHigh"),
    surfaceContainerHighest = animateThemeColor(target.surfaceContainerHighest, "surfaceContainerHighest"),
    surfaceContainerLow = animateThemeColor(target.surfaceContainerLow, "surfaceContainerLow"),
    surfaceContainerLowest = animateThemeColor(target.surfaceContainerLowest, "surfaceContainerLowest"),
)

@Composable
private fun animateStatusColors(target: DebudsStatusColors): DebudsStatusColors = DebudsStatusColors(
    connected = animateThemeColor(target.connected, "statusConnected"),
    charging = animateThemeColor(target.charging, "statusCharging"),
    lowBattery = animateThemeColor(target.lowBattery, "statusLowBattery"),
)

@Composable
fun DebudsTheme(
    themeMode: ThemeMode,
    content: @Composable () -> Unit,
) {
    val isDark = EpochPolicy.resolveIsDarkTheme(themeMode, isSystemInDarkTheme())
    val context = LocalContext.current
    val configuration = LocalConfiguration.current
    val targetColorScheme = remember(isDark, configuration) {
        when {
            Build.VERSION.SDK_INT >= Build.VERSION_CODES.S -> {
                if (isDark) dynamicDarkColorScheme(context) else dynamicLightColorScheme(context)
            }
            isDark -> MonochromeDarkColorScheme
            else -> MonochromeLightColorScheme
        }
    }
    val targetStatusColors = if (isDark) DarkStatusColors else LightStatusColors
    val colorScheme = animateColorScheme(targetColorScheme)
    val statusColors = animateStatusColors(targetStatusColors)

    CompositionLocalProvider(LocalDebudsStatusColors provides statusColors) {
        MaterialTheme(
            colorScheme = colorScheme,
            typography = DebudsTypography,
            content = content,
        )
    }
}
