package com.dmng.deskmelt.android

import androidx.compose.foundation.isSystemInDarkTheme
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Shapes
import androidx.compose.material3.darkColorScheme
import androidx.compose.material3.lightColorScheme
import androidx.compose.runtime.Composable
import androidx.compose.runtime.Immutable
import androidx.compose.runtime.ReadOnlyComposable
import androidx.compose.runtime.staticCompositionLocalOf
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.unit.dp

/**
 * The nihondo brand as the iPad and Mac clients draw it (`Packages/DeskMeltKit/Sources/DMTheme/Theme.swift`): the gradient
 * #7799dd → #5674b9 on the buttons and icons, the brand blue on text, pills and the selection, quiet cards with a hairline
 * border. The values are copied from `DMTheme`; keep the two together.
 */
@Immutable
class BrandColors(
    val gradientStart: Color,
    val gradientEnd: Color,
    val brand: Color,
    val brandLight: Color,
    val cardBorder: Color,
    val success: Color,
    val warning: Color,
    val danger: Color,
) {
    /** The gradient of the primary buttons and the server icon, from the top left to the bottom right. */
    val gradient: Brush get() = Brush.linearGradient(listOf(gradientStart, gradientEnd))
}

private val GradientStart = Color(0xFF7799DD)
private val GradientEnd = Color(0xFF5674B9)

private val LightBrandColors = BrandColors(
    gradientStart = GradientStart,
    gradientEnd = GradientEnd,
    brand = Color(0xFF5674B9),
    brandLight = Color(0xFFEEF2FA),
    cardBorder = Color(0xFFEBECF0),
    success = Color(0xFF36B37E),
    warning = Color(0xFFE58E00),
    danger = Color(0xFFDE350B),
)

private val DarkBrandColors = BrandColors(
    gradientStart = GradientStart,
    gradientEnd = GradientEnd,
    brand = Color(0xFF6A8ECF),
    // The brand blue at 22% over the dark background.
    brandLight = Color(0xFF5674B9).copy(alpha = 0.22f),
    cardBorder = Color.White.copy(alpha = 0.10f),
    success = Color(0xFF36B37E),
    warning = Color(0xFFFFB020),
    danger = Color(0xFFDE350B),
)

val LocalBrandColors = staticCompositionLocalOf { LightBrandColors }

/** The brand colors of the current theme: `MaterialTheme.brand`. */
val MaterialTheme.brand: BrandColors
    @Composable
    @ReadOnlyComposable
    get() = LocalBrandColors.current

/** Corner radii of `DMTheme`: small 4, medium 8, large 12, card 16. */
object BrandShapes {
    val Small = RoundedCornerShape(4.dp)
    val Medium = RoundedCornerShape(8.dp)
    val Large = RoundedCornerShape(12.dp)
    val Card = RoundedCornerShape(16.dp)
}

@Composable
fun DeskMeltTheme(isDark: Boolean = isSystemInDarkTheme(), content: @Composable () -> Unit) {
    val brand = if (isDark) DarkBrandColors else LightBrandColors
    val colors = if (isDark) {
        darkColorScheme(
            primary = brand.brand,
            onPrimary = Color.White,
            primaryContainer = Color(0xFF5674B9).copy(alpha = 0.40f),
            onPrimaryContainer = Color.White,
            secondary = brand.brand,
            background = Color(0xFF000000),
            onBackground = Color(0xFFF2F2F7),
            surface = Color(0xFF1C1C1E),
            onSurface = Color(0xFFF2F2F7),
            surfaceVariant = Color(0xFF2C2C2E),
            onSurfaceVariant = Color(0xFFAEAEB2),
            outline = brand.cardBorder,
            outlineVariant = brand.cardBorder,
            error = brand.danger,
        )
    } else {
        lightColorScheme(
            primary = brand.brand,
            onPrimary = Color.White,
            primaryContainer = brand.brandLight,
            onPrimaryContainer = brand.brand,
            secondary = brand.brand,
            background = Color(0xFFF2F2F7),
            onBackground = Color(0xFF1C1C1E),
            surface = Color.White,
            onSurface = Color(0xFF1C1C1E),
            surfaceVariant = Color(0xFFE9EAEE),
            onSurfaceVariant = Color(0xFF6C6C70),
            outline = Color(0xFFC6C6CC),
            outlineVariant = brand.cardBorder,
            error = brand.danger,
        )
    }
    androidx.compose.runtime.CompositionLocalProvider(LocalBrandColors provides brand) {
        MaterialTheme(
            colorScheme = colors,
            shapes = Shapes(
                extraSmall = BrandShapes.Small,
                small = BrandShapes.Medium,
                medium = BrandShapes.Large,
                large = BrandShapes.Card,
                extraLarge = BrandShapes.Card,
            ),
            content = content,
        )
    }
}
