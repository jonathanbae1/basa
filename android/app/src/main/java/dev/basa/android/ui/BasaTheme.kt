package dev.basa.android.ui

import android.animation.ValueAnimator
import androidx.compose.foundation.isSystemInDarkTheme
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.ColorScheme
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Shapes
import androidx.compose.material3.Typography
import androidx.compose.material3.darkColorScheme
import androidx.compose.material3.lightColorScheme
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.ProvidableCompositionLocal
import androidx.compose.runtime.remember
import androidx.compose.runtime.staticCompositionLocalOf
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.luminance
import androidx.compose.ui.platform.LocalConfiguration
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.font.Font
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import dev.basa.android.settings.Look
import dev.basa.android.settings.Palette

data class BasaColors(
    val canvas: Color, val sidebar: Color, val card: Color, val elevated: Color,
    val ink: Color, val secondary: Color, val muted: Color, val accent: Color,
    val sage: Color, val warning: Color, val danger: Color, val graphOlive: Color,
    val graphPine: Color, val graphSlate: Color, val line: Color, val lineStrong: Color,
    val selection: Color, val toolbar: Color, val primaryAction: Color, val secondaryAction: Color,
    val dark: Boolean
)

val LocalBasaColors: ProvidableCompositionLocal<BasaColors> = staticCompositionLocalOf { error("Missing theme") }
val LocalReduceMotion: ProvidableCompositionLocal<Boolean> = staticCompositionLocalOf { true }

@Composable
fun BasaTheme(look: Look, content: @Composable () -> Unit) {
    val systemDark = isSystemInDarkTheme()
    val palette = look.active
    val dark = when {
        palette != null && palette.appearance == "dark" -> true
        palette != null && palette.appearance == "light" -> false
        look.mode == "dark" -> true
        look.mode == "light" -> false
        else -> systemDark
    }
    val colors = remember(dark, palette) {
        val base = if (dark) darkColors() else lightColors()
        if (palette != null) applyPalette(base, palette) else base
    }
    val reduceMotion = remember { !ValueAnimator.areAnimatorsEnabled() }
    val scheme = remember(colors) { colorScheme(colors) }
    val typography = basaTypography()
    val shapes = remember {
        Shapes(
            extraSmall = RoundedCornerShape(8.dp),
            small = RoundedCornerShape(10.dp),
            medium = RoundedCornerShape(14.dp),
            large = RoundedCornerShape(20.dp),
            extraLarge = RoundedCornerShape(28.dp),
        )
    }
    CompositionLocalProvider(LocalBasaColors provides colors, LocalReduceMotion provides reduceMotion) {
        MaterialTheme(colorScheme = scheme, typography = typography, shapes = shapes, content = content)
    }
}

@Composable
fun workspaceAccent(name: String?): Color {
    val colors = LocalBasaColors.current
    if (name.isNullOrEmpty() || name == "automatic") return colors.accent
    val dark = colors.dark
    return when (name) {
        "sage" -> if (dark) Color(0xFF4F9A75) else Color(0xFF3A7E5D)
        "ember" -> if (dark) Color(0xFFE27D50) else Color(0xFFC0582F)
        "ocean" -> if (dark) Color(0xFF4AA8F0) else Color(0xFF1E88D8)
        "aqua" -> if (dark) Color(0xFF2EC4E8) else Color(0xFF0A9BC4)
        "violet" -> if (dark) Color(0xFF9D90FF) else Color(0xFF6B5CF0)
        "forest" -> if (dark) Color(0xFF4FBF82) else Color(0xFF2F8F5B)
        "rose" -> if (dark) Color(0xFFF06A94) else Color(0xFFD63F6E)
        "amber" -> if (dark) Color(0xFFF0A830) else Color(0xFFC97A0A)
        "graphite" -> if (dark) Color(0xFFB4BCC8) else Color(0xFF4B5563)
        else -> colors.accent
    }
}

@Composable
fun graphColors(): List<Color> {
    val colors = LocalBasaColors.current
    val dark = colors.dark
    return listOf(
        if (dark) Color(0xFF0A84FF) else Color(0xFF007AFF),
        if (dark) Color(0xFF30D158) else Color(0xFF34C759),
        if (dark) Color(0xFFFF9F0A) else Color(0xFFFF9500),
        colors.graphOlive,
        if (dark) Color(0xFFFF375F) else Color(0xFFFF2D55),
        if (dark) Color(0xFF64D2FF) else Color(0xFF5AC8FA),
        colors.graphSlate,
        if (dark) Color(0xFFAC8E68) else Color(0xFFA2845E),
        colors.graphPine,
        if (dark) Color(0xFFFF453A) else Color(0xFFFF3B30),
    )
}

private val folderPalette = intArrayOf(0x86b5ef, 0xe9b578, 0xa49af2, 0x80c8ad, 0xe497a4, 0x88c6d9)

@Composable
fun folderColor(index: Int): Color = Color(folderPalette[((index % folderPalette.size) + folderPalette.size) % folderPalette.size] or 0xFF000000.toInt())

@Composable
fun folderTones(index: Int): List<Color> {
    val colors = LocalBasaColors.current
    val dark = colors.dark
    val rgb = folderPalette[((index % folderPalette.size) + folderPalette.size) % folderPalette.size]
    val own = Hsl.fromRgb(rgb)
    val light = if (own.hue in 0.05..<0.16) {
        Hsl(0.97, 0.62, 0.76)
    } else {
        Hsl(0.115, 0.76, 0.74)
    }
    if (!dark) {
        own.lightness *= 0.68
        light.lightness *= 0.66
    }
    val ownColor = own.toColor()
    val lightColor = light.toColor()
    return listOf(
        colors.secondary,
        ownColor.copy(alpha = if (dark) 0.3f else 0.4f),
        ownColor.copy(alpha = if (dark) 0.56f else 0.68f),
        ownColor,
        lightColor,
    )
}

@Composable
fun coverGradient(index: Int): Brush {
    val stops = coverStops[((index - 1).mod(coverStops.size))]
    return Brush.linearGradient(listOf(stops.first, stops.second))
}

private val coverStops: List<Pair<Color, Color>> = listOf(
    Color(0xFFFFD3A5) to Color(0xFFFD6585),
    Color(0xFFA1C4FD) to Color(0xFFC2E9FB),
    Color(0xFF84FAB0) to Color(0xFF8FD3F4),
    Color(0xFFCFD9DF) to Color(0xFFE2EBF0),
    Color(0xFFA18CD1) to Color(0xFFFBC2EB),
    Color(0xFFF6D365) to Color(0xFFFDA085),
    Color(0xFF43E97B) to Color(0xFF38F9D7),
    Color(0xFF4FACFE) to Color(0xFF00F2FE),
    Color(0xFFFA709A) to Color(0xFFFEE140),
    Color(0xFF30CFD0) to Color(0xFF330867),
    Color(0xFF0F2027) to Color(0xFF2C5364),
    Color(0xFFE0C3FC) to Color(0xFF8EC5FC),
)

private fun lightColors(): BasaColors {
    val ink = Color(0xFF15181A)
    val sage = Color(0xFF3A7E5D)
    return BasaColors(
        canvas = Color(0xFFF4F2EC), sidebar = Color(0xFFEBE8E0), card = Color(0xFFFFFFFF), elevated = Color(0xFFFFFFFF),
        ink = ink, secondary = Color(0xFF555C63), muted = Color(0xFF838B92), accent = Color(0xFF316B4E),
        sage = sage, warning = Color(0xFFB87D20), danger = Color(0xFFC44D25), graphOlive = Color(0xFF77863A),
        graphPine = Color(0xFF155E4A), graphSlate = Color(0xFF5B7385), line = ink.copy(alpha = 0.09f),
        lineStrong = ink.copy(alpha = 0.18f), selection = sage.copy(alpha = 0.12f), toolbar = Color(0xFFF4F2EC),
        primaryAction = Color(0xFF316B4E), secondaryAction = Color(0xFFEBE8E0), dark = false,
    )
}

private fun darkColors(): BasaColors {
    val ink = Color(0xFFF3F1EB)
    val sage = Color(0xFF4F9A75)
    return BasaColors(
        canvas = Color(0xFF121517), sidebar = Color(0xFF191D20), card = Color(0xFF191D20), elevated = Color(0xFF202529),
        ink = ink, secondary = Color(0xFF9CA4AC), muted = Color(0xFF697178), accent = Color(0xFF5EAF86),
        sage = sage, warning = Color(0xFFD89D3C), danger = Color(0xFFE0643C), graphOlive = Color(0xFFA7B766),
        graphPine = Color(0xFFC9E8D2), graphSlate = Color(0xFF92ABBC), line = ink.copy(alpha = 0.10f),
        lineStrong = ink.copy(alpha = 0.20f), selection = sage.copy(alpha = 0.16f), toolbar = Color(0xFF121517),
        primaryAction = Color(0xFF5EAF86), secondaryAction = Color(0xFF191D20), dark = true,
    )
}

private fun applyPalette(base: BasaColors, palette: Palette): BasaColors {
    val t = palette.tokens
    val s = palette.shell
    fun token(key: String, fallback: Color): Color = parseCss(t[key]) ?: fallback
    fun shell(key: String, fallback: Color): Color = parseCss(s[key]) ?: fallback
    val canvas = token("surface-page", base.canvas)
    val sidebar = shell("sidebar", base.sidebar)
    val raised = token("surface-raised", base.card)
    val card = shell("panel", raised)
    val elevated = token("surface-control", raised)
    val ink = token("text", base.ink)
    val accent = token("accent", base.accent)
    val line = token("line", base.line)
    val lineStrong = token("line-strong", base.lineStrong)
    val selection = shell("sidebar-selection", base.selection)
    val primaryAction = shell("primary-action", accent)
    val secondaryAction = shell("secondary-action", sidebar)
    val toolbar = shell("toolbar", canvas)
    return BasaColors(
        canvas = canvas, sidebar = sidebar, card = card, elevated = elevated,
        ink = ink, secondary = token("text-2", base.secondary), muted = token("text-3", base.muted),
        accent = accent, sage = accent, warning = token("tone-warning", base.warning), danger = token("danger", base.danger),
        graphOlive = token("chart-upcoming", base.graphOlive), graphPine = token("chart-current", base.graphPine),
        graphSlate = token("chart-recent", base.graphSlate), line = line, lineStrong = lineStrong,
        selection = selection, toolbar = toolbar, primaryAction = primaryAction, secondaryAction = secondaryAction,
        dark = base.dark,
    )
}

private fun parseCss(value: String?): Color? {
    if (value == null) return null
    val text = value.trim()
    if (!text.startsWith("#")) return null
    val hex = text.substring(1)
    return try {
        when (hex.length) {
            6 -> Color(0xFF000000.toInt() or hex.toLong(16).toInt())
            8 -> {
                val r = hex.substring(0, 2).toInt(16)
                val g = hex.substring(2, 4).toInt(16)
                val b = hex.substring(4, 6).toInt(16)
                val a = hex.substring(6, 8).toInt(16)
                Color(r / 255f, g / 255f, b / 255f, a / 255f)
            }
            else -> null
        }
    } catch (_: NumberFormatException) {
        null
    }
}

private fun compositeOver(foreground: Color, background: Color): Color {
    val a = foreground.alpha
    if (a >= 1f) return foreground
    return Color(
        red = foreground.red * a + background.red * (1f - a),
        green = foreground.green * a + background.green * (1f - a),
        blue = foreground.blue * a + background.blue * (1f - a),
        alpha = 1f,
    )
}

private fun contrastOn(background: Color): Color =
    if (background.luminance() > 0.5f) Color(0xFF15181A) else Color.White

private fun colorScheme(c: BasaColors): ColorScheme {
    val base = if (c.dark) darkColorScheme() else lightColorScheme()
    val onPrimary = contrastOn(c.primaryAction)
    val onSecondary = contrastOn(c.sage)
    val onTertiary = contrastOn(c.graphPine)
    val onError = contrastOn(c.danger)
    val inverse = if (c.dark) Color(0xFFF4F2EC) else Color(0xFF15181A)
    return base.copy(
        primary = c.primaryAction,
        onPrimary = onPrimary,
        primaryContainer = compositeOver(c.selection, c.canvas),
        onPrimaryContainer = c.ink,
        inversePrimary = c.accent,
        secondary = c.sage,
        onSecondary = onSecondary,
        secondaryContainer = c.sidebar,
        onSecondaryContainer = c.ink,
        tertiary = c.graphPine,
        onTertiary = onTertiary,
        tertiaryContainer = c.sidebar,
        onTertiaryContainer = c.ink,
        background = c.canvas,
        onBackground = c.ink,
        surface = c.canvas,
        onSurface = c.ink,
        surfaceVariant = c.sidebar,
        onSurfaceVariant = c.secondary,
        surfaceTint = c.accent,
        inverseSurface = inverse,
        inverseOnSurface = c.canvas,
        error = c.danger,
        onError = onError,
        errorContainer = c.danger,
        onErrorContainer = onError,
        outline = c.lineStrong,
        outlineVariant = c.line,
        scrim = Color.Black,
        surfaceBright = c.card,
        surfaceDim = c.canvas,
        surfaceContainerLowest = c.canvas,
        surfaceContainerLow = c.sidebar,
        surfaceContainer = c.card,
        surfaceContainerHigh = c.elevated,
        surfaceContainerHighest = c.elevated,
    )
}

@Composable
private fun basaTypography(): Typography {
    val context = LocalContext.current
    val assets = context.assets
    val korean = LocalConfiguration.current.locales[0].language == "ko"
    val bodyFamily = remember(korean) {
        if (korean) {
            FontFamily(
                Font("Pretendard.ttf", assets, FontWeight.Normal),
                Font("Pretendard.ttf", assets, FontWeight.Medium),
                Font("Pretendard.ttf", assets, FontWeight.SemiBold),
                Font("Pretendard.ttf", assets, FontWeight.Bold),
            )
        } else {
            FontFamily(
                Font("Inter.ttf", assets, FontWeight.Normal),
                Font("Inter-Medium.ttf", assets, FontWeight.Medium),
                Font("Inter-SemiBold.ttf", assets, FontWeight.SemiBold),
                Font("Inter-Bold.ttf", assets, FontWeight.Bold),
            )
        }
    }
    val monoFamily = remember {
        FontFamily(
            Font("JetBrainsMono.ttf", assets, FontWeight.Normal),
            Font("D2Coding.ttf", assets, FontWeight.Normal),
        )
    }
    val default = Typography()
    fun style(source: TextStyle, family: FontFamily = bodyFamily) = source.copy(fontFamily = family)
    fun heading(source: TextStyle, em: Float = -0.02f) = style(source).copy(
        letterSpacing = (source.fontSize.value * em).sp,
    )
    fun body(source: TextStyle) = style(source).copy(letterSpacing = 0.sp)
    return Typography(
        displayLarge = heading(default.displayLarge),
        displayMedium = heading(default.displayMedium),
        displaySmall = heading(default.displaySmall),
        headlineLarge = heading(default.headlineLarge),
        headlineMedium = heading(default.headlineMedium),
        headlineSmall = heading(default.headlineSmall),
        titleLarge = style(default.titleLarge).copy(
            fontSize = 22.sp, lineHeight = 28.sp, fontWeight = FontWeight.Bold, letterSpacing = (-0.44).sp,
        ),
        titleMedium = style(default.titleMedium).copy(
            fontSize = 16.sp, lineHeight = 24.sp, fontWeight = FontWeight.SemiBold, letterSpacing = (-0.32).sp,
        ),
        titleSmall = heading(default.titleSmall),
        bodyLarge = body(default.bodyLarge).copy(fontSize = 16.sp, lineHeight = 24.sp),
        bodyMedium = body(default.bodyMedium).copy(fontSize = 14.sp, lineHeight = 20.sp),
        bodySmall = body(default.bodySmall).copy(fontSize = 12.sp, lineHeight = 16.sp),
        labelLarge = body(default.labelLarge).copy(fontSize = 14.sp, lineHeight = 20.sp, fontWeight = FontWeight.Medium),
        labelMedium = body(default.labelMedium),
        labelSmall = body(default.labelSmall),
    )
}

private class Hsl(var hue: Double, var saturation: Double, var lightness: Double) {
    fun toColor(): Color {
        val brightness = lightness + saturation * minOf(lightness, 1 - lightness)
        val s = if (brightness == 0.0) 0.0 else 2 * (1 - lightness / brightness)
        return hsvColor(hue, s, brightness)
    }

    companion object {
        fun fromRgb(rgb: Int): Hsl {
            val r = ((rgb shr 16) and 0xFF) / 255.0
            val g = ((rgb shr 8) and 0xFF) / 255.0
            val b = (rgb and 0xFF) / 255.0
            val high = maxOf(r, g, b)
            val low = minOf(r, g, b)
            val range = high - low
            val lightness = (high + low) / 2
            if (range == 0.0) return Hsl(0.0, 0.0, lightness)
            val saturation = range / (1 - kotlin.math.abs(2 * lightness - 1))
            val sixth = when (high) {
                r -> (g - b) / range + if (g < b) 6 else 0
                g -> (b - r) / range + 2
                else -> (r - g) / range + 4
            }
            return Hsl(sixth / 6, saturation, lightness)
        }
    }
}

private fun hsvColor(hue: Double, saturation: Double, value: Double): Color {
    val h = ((hue % 1.0) + 1.0) % 1.0 * 6.0
    val i = h.toInt()
    val f = h - i
    val p = value * (1 - saturation)
    val q = value * (1 - saturation * f)
    val t = value * (1 - saturation * (1 - f))
    val (r, g, b) = when (i) {
        0 -> Triple(value, t, p)
        1 -> Triple(q, value, p)
        2 -> Triple(p, value, t)
        3 -> Triple(p, q, value)
        4 -> Triple(t, p, value)
        else -> Triple(value, p, q)
    }
    return Color(r.toFloat(), g.toFloat(), b.toFloat(), 1f)
}
