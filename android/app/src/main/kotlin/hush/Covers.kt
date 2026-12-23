package hush

import android.graphics.BitmapFactory
import android.util.LruCache
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.material3.Icon
import androidx.compose.runtime.Composable
import androidx.compose.runtime.produceState
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.graphics.Shape
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.layout.ContentScale
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.delay
import kotlinx.coroutines.withContext
import uniffi.hush_android.Core
import uniffi.hush_android.Cover

/** The covers that were on screen last. The files are kept by the shared part, encrypted. */
class CoverStore(private val core: Core) {
    private val lane = Dispatchers.IO.limitedParallelism(6)
    private val known = object : LruCache<String, ImageBitmap>(48 * 1024 * 1024) {
        override fun sizeOf(key: String, value: ImageBitmap) = value.width * value.height * 4
    }

    fun ready(url: String): ImageBitmap? = known[url]

    suspend fun load(url: String): ImageBitmap? = ready(url) ?: withContext(lane) {
        val bytes = core.cover(url) ?: return@withContext null
        val size = BitmapFactory.Options().apply { inJustDecodeBounds = true }
        BitmapFactory.decodeByteArray(bytes, 0, bytes.size, size)
        if (size.outWidth !in 1..2048 || size.outHeight !in 1..2048) return@withContext null
        BitmapFactory.decodeByteArray(bytes, 0, bytes.size)?.asImageBitmap()?.also { known.put(url, it) }
    }

    fun clear() = known.evictAll()
}

enum class Size { Small, Large, Full }

@Composable
fun Art(covers: CoverStore, cover: Cover?, size: Size, shape: Shape, modifier: Modifier, empty: ImageVector = Icons.album) {
    val p = LocalPalette.current
    val url = when (size) {
        Size.Small -> cover?.small
        Size.Large -> cover?.large
        Size.Full -> cover?.full
    }
    val picture = produceState(url?.let(covers::ready), url) {
        value = url?.let(covers::ready)
        var pause = 5_000L
        while (url != null && value == null) {
            value = covers.load(url)
            if (value == null) delay(pause)
            pause = (pause * 3).coerceAtMost(120_000)
        }
    }.value
    Box(modifier.clip(shape).background(p.press), Alignment.Center) {
        when {
            picture != null -> Image(picture, null, Modifier.fillMaxSize(), contentScale = ContentScale.Crop)
            url == null -> Icon(empty, null, Modifier.fillMaxSize(0.36f), tint = p.dim)
        }
    }
}
