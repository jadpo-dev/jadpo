package dev.jadpo.app

import android.content.Context
import android.content.res.Configuration
import androidx.annotation.StringRes
import androidx.compose.foundation.isSystemInDarkTheme
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Shapes
import androidx.compose.material3.Typography
import androidx.compose.material3.darkColorScheme
import androidx.compose.material3.lightColorScheme
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.remember
import androidx.compose.runtime.staticCompositionLocalOf
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalConfiguration
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalLayoutDirection
import androidx.compose.ui.res.colorResource
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.LayoutDirection
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import java.util.Locale

/** The colours a page has on the web, in `res/values/colors.xml`. */
class Shades(
    val brand: Color,
    val onBrand: Color,
    val mark: Color,
    val page: Color,
    val panel: Color,
    val line: Color,
    val edge: Color,
    val text: Color,
    val muted: Color,
    val second: Color,
    val error: Color,
    val errorSoft: Color,
    val goal: Color,
    val goalSoft: Color,
    val waits: Color,
    val waitsSoft: Color,
)

val LocalShades = staticCompositionLocalOf<Shades> { error("no colours") }

/** The app's own words, in the language of the page they are beside. */
val LocalWords = staticCompositionLocalOf<Context> { error("no words") }

val shades: Shades
    @Composable get() = LocalShades.current

@Composable
fun words(@StringRes id: Int): String = LocalWords.current.getString(id)

val Corner = RoundedCornerShape(8.dp)

/** Everything inside is drawn in the app's colours, in the page's `language` and the way that reads. */
@Composable
fun Look(language: String?, rightToLeft: Boolean?, content: @Composable () -> Unit) {
    val own = Shades(
        brand = colorResource(R.color.brand),
        onBrand = colorResource(R.color.on_brand),
        mark = colorResource(R.color.mark),
        page = colorResource(R.color.page),
        panel = colorResource(R.color.panel),
        line = colorResource(R.color.line),
        edge = colorResource(R.color.edge),
        text = colorResource(R.color.text),
        muted = colorResource(R.color.muted),
        second = colorResource(R.color.second),
        error = colorResource(R.color.error),
        errorSoft = colorResource(R.color.error_soft),
        goal = colorResource(R.color.goal),
        goalSoft = colorResource(R.color.goal_soft),
        waits = colorResource(R.color.waits),
        waitsSoft = colorResource(R.color.waits_soft),
    )
    val base = if (isSystemInDarkTheme()) darkColorScheme() else lightColorScheme()
    val scheme = base.copy(
        primary = own.mark,
        onPrimary = own.page,
        primaryContainer = own.second,
        onPrimaryContainer = own.text,
        secondaryContainer = own.second,
        onSecondaryContainer = own.text,
        tertiaryContainer = own.second,
        onTertiaryContainer = own.text,
        background = own.page,
        onBackground = own.text,
        surface = own.page,
        onSurface = own.text,
        surfaceVariant = own.panel,
        onSurfaceVariant = own.muted,
        surfaceContainerLowest = own.page,
        surfaceContainerLow = own.page,
        surfaceContainer = own.page,
        surfaceContainerHigh = own.page,
        surfaceContainerHighest = own.second,
        surfaceTint = own.page,
        outline = own.edge,
        outlineVariant = own.line,
        error = own.error,
        onError = own.page,
        errorContainer = own.errorSoft,
        onErrorContainer = own.error,
        inverseSurface = own.text,
        inverseOnSurface = own.page,
    )
    val plain = TextStyle(fontSize = 16.sp, lineHeight = 24.sp)
    val small = TextStyle(fontSize = 14.sp, lineHeight = 20.sp)
    val bold = FontWeight.SemiBold
    val type = Typography(
        headlineMedium = TextStyle(fontSize = 24.sp, lineHeight = 32.sp, fontWeight = bold),
        titleLarge = TextStyle(fontSize = 20.sp, lineHeight = 28.sp, fontWeight = bold),
        titleMedium = TextStyle(fontSize = 18.sp, lineHeight = 24.sp, fontWeight = bold),
        titleSmall = plain.copy(fontWeight = bold),
        bodyLarge = plain,
        bodyMedium = plain,
        bodySmall = small,
        labelLarge = plain.copy(fontWeight = bold),
        labelMedium = small,
    )
    val context = LocalContext.current
    val now = LocalConfiguration.current
    val there = remember(context, now, language) {
        if (language == null) context
        else context.createConfigurationContext(
            Configuration(now).apply {
                setLocale(Locale.forLanguageTag(language))
            },
        )
    }
    val way = when (rightToLeft) {
        true -> LayoutDirection.Rtl
        false -> LayoutDirection.Ltr
        null -> LocalLayoutDirection.current
    }
    CompositionLocalProvider(
        LocalShades provides own,
        LocalWords provides there,
        LocalLayoutDirection provides way,
    ) {
        MaterialTheme(scheme, shapes = Shapes(small = Corner, medium = Corner), typography = type, content = content)
    }
}
