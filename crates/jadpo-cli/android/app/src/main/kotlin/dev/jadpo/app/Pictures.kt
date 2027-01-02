package dev.jadpo.app

import android.graphics.Bitmap
import android.graphics.BitmapFactory
import android.util.LruCache
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.runtime.staticCompositionLocalOf
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.sync.Semaphore
import kotlinx.coroutines.sync.withPermit
import kotlinx.coroutines.withContext
import org.json.JSONObject

/** Fetches pictures and holds those shown lately, no more than an eighth of what the app may use. */
class Pictures(private val site: Site) {
    private val held = object : LruCache<String, ImageBitmap>((Runtime.getRuntime().maxMemory() / 8).toInt()) {
        override fun sizeOf(key: String, value: ImageBitmap) = value.width * value.height * 4
    }
    private val few = Semaphore(4)

    fun now(file: String, across: Int): ImageBitmap? = held.get("$across $file")

    /** The picture at `url`, no larger than it need be to be `across` wide. `file` is which one it is. */
    suspend fun get(url: String, file: String, across: Int): ImageBitmap? = few.withPermit {
        now(file, across) ?: withContext(Dispatchers.IO) {
            val bytes = site.picture(url) ?: return@withContext null
            val size = BitmapFactory.Options().apply { inJustDecodeBounds = true }
            BitmapFactory.decodeByteArray(bytes, 0, bytes.size, size)
            val options = BitmapFactory.Options().apply {
                inSampleSize = 1
                while (size.outWidth / (inSampleSize * 2) >= across) inSampleSize *= 2
                inPreferredConfig = Bitmap.Config.ARGB_8888
            }
            BitmapFactory.decodeByteArray(bytes, 0, bytes.size, options)?.asImageBitmap()
        }?.also { held.put("$across $file", it) }
    }
}

val LocalPictures = staticCompositionLocalOf<Pictures> { error("no pictures") }

/** A photo as a page tells it, or the letters that stand in for someone's. */
@Composable
fun Photo(photo: JSONObject, modifier: Modifier, scale: ContentScale = ContentScale.Crop, says: Boolean = true) {
    val round = if (photo.yes("person")) CircleShape else Corner
    val letters = photo.text("letters")
    if (letters != null) {
        Box(modifier.clip(round).background(shades.second), Alignment.Center) {
            Text(letters, fontWeight = FontWeight.SemiBold)
        }
        return
    }
    val url = photo.text("url") ?: return
    Fetched(url, photo.text("file") ?: url, photo.text("shows").takeIf { says }, modifier.clip(round), scale)
}

@Composable
fun Fetched(url: String, file: String, shows: String?, modifier: Modifier, scale: ContentScale) {
    BoxWithConstraints(modifier.background(shades.panel), Alignment.Center) {
        val pictures = LocalPictures.current
        val across = with(LocalDensity.current) { maxWidth.roundToPx() }.coerceAtLeast(1)
        var image by remember(file, across) { mutableStateOf(pictures.now(file, across)) }
        LaunchedEffect(file, across) {
            if (image == null) image = pictures.get(url, file, across)
        }
        val drawn = image
        if (drawn != null) {
            Image(drawn, shows, Modifier.matchParentSize(), contentScale = scale)
        } else if (shows != null) {
            Box(Modifier.matchParentSize().semantics { contentDescription = shows })
        }
    }
}
