package me.weishu.kernelsu.ui.component.markdown

import android.graphics.Bitmap
import android.graphics.Canvas
import android.graphics.ImageDecoder
import android.graphics.Paint
import android.graphics.Path
import android.graphics.RectF
import android.graphics.drawable.AnimatedImageDrawable
import android.graphics.drawable.BitmapDrawable
import android.util.LruCache
import android.util.Xml
import android.view.View
import android.widget.ImageView
import androidx.compose.foundation.Image
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.text.BasicText
import androidx.compose.material3.MaterialTheme
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.derivedStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.structuralEqualityPolicy
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clipToBounds
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.graphics.toArgb
import androidx.compose.ui.platform.LocalConfiguration
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.role
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.AnnotatedString
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.rememberTextMeasurer
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Constraints
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.DpSize
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.compose.ui.viewinterop.AndroidView
import com.caverock.androidsvg.SVG
import com.caverock.androidsvg.SVGParseException
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.sync.Semaphore
import kotlinx.coroutines.sync.withPermit
import kotlinx.coroutines.withContext
import kotlinx.coroutines.withTimeoutOrNull
import me.weishu.kernelsu.data.registry.RegistryUrls
import me.weishu.kernelsu.ksuApp
import me.weishu.kernelsu.ui.LocalUiMode
import me.weishu.kernelsu.ui.UiMode
import me.weishu.kernelsu.ui.theme.isInDarkTheme
import me.weishu.kernelsu.ui.util.readBody
import okhttp3.HttpUrl
import okhttp3.HttpUrl.Companion.toHttpUrlOrNull
import okhttp3.Request
import org.jsoup.nodes.Element
import org.xmlpull.v1.XmlPullParser
import org.xmlpull.v1.XmlPullParserException
import top.yukonga.miuix.kmp.theme.MiuixTheme
import java.io.IOException
import java.net.URI
import java.net.URISyntaxException
import java.util.Base64
import kotlin.math.roundToInt

internal class DocumentImage internal constructor(
    val width: Dp,
    val height: Dp,
    val alt: String,
    private val frameProvider: () -> DocumentImageFrame?,
) {
    @Composable
    fun Content(onClick: (() -> Unit)? = null, modifier: Modifier = Modifier) {
        Box(
            modifier = modifier
                .size(width, height)
                .clipToBounds()
                .then(if (onClick != null) Modifier.clickable(onClick = onClick) else Modifier)
                .then(if (alt.isNotBlank()) Modifier.semantics {
                    contentDescription = alt
                    role = Role.Image
                } else Modifier),
            contentAlignment = Alignment.Center,
        ) {
            when (val frame = frameProvider()) {
                is DocumentImageFrame.Raster -> Image(
                    bitmap = frame.bitmap,
                    contentDescription = null,
                    modifier = Modifier.fillMaxSize(),
                )
                is DocumentImageFrame.Animated -> AndroidView(
                    factory = { context ->
                        ImageView(context).apply {
                            scaleType = ImageView.ScaleType.FIT_CENTER
                            importantForAccessibility = View.IMPORTANT_FOR_ACCESSIBILITY_NO
                        }
                    },
                    modifier = Modifier.fillMaxSize(),
                    onRelease = { view ->
                        (view.drawable as? AnimatedImageDrawable)?.stop()
                        view.setImageDrawable(null)
                    },
                    update = { view ->
                        if (view.drawable !== frame.drawable) {
                            (view.drawable as? AnimatedImageDrawable)?.stop()
                            view.setImageDrawable(frame.drawable)
                            frame.drawable.start()
                        }
                    },
                )
                null -> if (alt.isNotBlank()) {
                    val color = when (LocalUiMode.current) {
                        UiMode.Material -> MaterialTheme.colorScheme.onSurface
                        UiMode.Miuix -> MiuixTheme.colorScheme.onBackground
                    }
                    BasicText(
                        text = alt,
                        modifier = Modifier.clearAndSetSemantics {},
                        style = altStyle.copy(color = color),
                        overflow = TextOverflow.Ellipsis,
                        maxLines = 1,
                    )
                }
            }
        }
    }
}

@Composable
internal fun rememberDocumentImage(
    element: Element,
    baseUrl: String?,
    selections: DocumentImageSelections,
    availableWidth: Dp,
    documentWidth: Dp = availableWidth,
    currentColor: Color = Color.Black,
): DocumentImage {
    val configuration = LocalConfiguration.current
    val density = LocalDensity.current
    val dark = isInDarkTheme()
    val viewport = ImageViewport(
        width = documentWidth.value.takeIf { it.isFinite() && it > 0f } ?: configuration.screenWidthDp.toFloat(),
        height = configuration.screenHeightDp.toFloat(),
        density = density.density,
        dark = dark,
    )
    val slotWidth = availableWidth.value.takeIf { it.isFinite() } ?: viewport.width
    val maxWidth = slotWidth.coerceIn(1f, MAX_DISPLAY_DP)
    val svg = element.takeIf { it.normalName() == "svg" }
    val img = remember(element) {
        when (element.normalName()) {
            "img", "svg" -> element
            else -> element.getElementsByTag("img").firstOrNull()
        }
    }
    val alt = remember(element, img) {
        // The registry may rewrite a remote picture fallback to an image-link or plain text.
        val label = if (svg == null) img?.attr("alt") ?: element.text()
        else if (svg.attr("aria-hidden") == "true") ""
        else svg.attr("aria-label").ifBlank { svg.children().firstOrNull { it.normalName() == "title" }?.text().orEmpty() }
        label.replace(htmlWhitespace, " ").trim()
    }
    val svgColor = if (svg == null) 0 else currentColor.toArgb() and 0xffffff
    val candidates = remember(element, img, baseUrl, viewport, maxWidth, svgColor) {
        if (svg != null) {
            listOf(ImageCandidate(ImageReference.InlineSvg(svg, svgColor), 1f, imageDimensions(svg, null, maxWidth, viewport.height)))
        } else findImageCandidates(element, img, baseUrl, viewport, maxWidth)
    }
    val preferredIndex = remember(candidates, selections, element) {
        val preferred = candidates.firstOrNull()?.reference?.let { selections.get(element, it) }
        if (preferred == null) 0 else candidates.indexOfFirst { it.reference == preferred }.coerceAtLeast(0)
    }
    val cached = remember(candidates, preferredIndex) {
        candidates.getOrNull(preferredIndex)?.let { candidate ->
            cachedImage(candidate.reference)?.let { LoadedDocumentImage(candidate, it) }
        }
    }
    val loaded = remember(candidates, preferredIndex) { mutableStateOf(cached) }
    LaunchedEffect(candidates, preferredIndex, selections, element) {
        if (loaded.value == null) {
            loadDocumentImageCandidates(candidates, preferredIndex)?.let { result ->
                selections.record(element, candidates.first().reference, result.candidate.reference)
                loaded.value = result
            }
        }
    }
    val size = if (cached != null) {
        cached.displaySize(maxWidth)
    } else {
        val dimensions = candidates.firstOrNull()?.dimensions
            ?: img?.let { imageDimensions(it, null, maxWidth, viewport.height) }
            ?: ImageDimensions(null, null)
        // Reserve room for a line of alt text while the image is unavailable.
        val label = if (alt.isBlank()) null else rememberTextMeasurer(cacheSize = 1).measure(
            text = AnnotatedString(alt),
            style = altStyle,
            overflow = TextOverflow.Ellipsis,
            maxLines = 1,
            constraints = Constraints(maxWidth = with(density) { minOf(maxWidth, 180f).dp.roundToPx() }),
        ).size
        val naturalWidth = with(density) { label?.width?.toDp()?.value } ?: 24f
        val naturalHeight = with(density) { label?.height?.toDp()?.value } ?: 20f
        val fallback = DpSize(
            maxOf(dimensions.width ?: 0f, naturalWidth + 1f).coerceIn(1f, maxWidth).dp,
            maxOf(dimensions.height ?: 0f, naturalHeight + 1f).coerceIn(1f, MAX_DISPLAY_DP).dp,
        )
        // A frame with the same display size only invalidates the image content.
        remember(loaded, fallback, maxWidth) {
            derivedStateOf(structuralEqualityPolicy()) { loaded.value?.displaySize(maxWidth) ?: fallback }
        }.value
    }
    return remember(loaded, size, alt) {
        DocumentImage(size.width, size.height, alt) { loaded.value?.frame }
    }
}

private val altStyle = TextStyle(fontSize = 13.sp)
private val htmlWhitespace = Regex("[ \\t\\n\\r\\u000c]+")
private const val MAX_DISPLAY_DP = 1_200f

internal data class ImageViewport(val width: Float, val height: Float, val density: Float, val dark: Boolean)
private data class ImageDimensions(val width: Float?, val height: Float?)
private data class ImageCandidate(val reference: ImageReference, val scale: Float, val dimensions: ImageDimensions)
private data class LoadedDocumentImage(val candidate: ImageCandidate, val frame: DocumentImageFrame)

internal class DocumentImageSelections {
    private val fallbacks = mutableMapOf<Element, Pair<ImageReference, ImageReference>>()

    fun get(element: Element, first: ImageReference): ImageReference? =
        fallbacks[element]?.takeIf { it.first == first }?.second

    fun record(element: Element, first: ImageReference, selected: ImageReference) {
        if (first == selected) fallbacks.remove(element)
        else fallbacks[element] = first to selected
    }
}

private fun LoadedDocumentImage.displaySize(maxWidth: Float): DpSize {
    val dimensions = candidate.dimensions
    val ratio = frame.width.toFloat() / frame.height
    val requestedWidth = when {
        dimensions.width != null -> dimensions.width
        candidate.reference is ImageReference.InlineSvg && dimensions.height != null -> dimensions.height * ratio
        else -> frame.width / candidate.scale
    }
    val drawWidth = minOf(requestedWidth, maxWidth, MAX_DISPLAY_DP * ratio)
    return DpSize(drawWidth.coerceAtLeast(1f).dp, (drawWidth / ratio).coerceAtLeast(1f).dp)
}

internal sealed interface ImageReference {
    data class Network(val url: HttpUrl, val registryOrigin: String?) : ImageReference
    data class Inline(val data: String, val mimeType: String) : ImageReference
    data class InlineSvg(val element: Element, val color: Int) : ImageReference
}

private val dimensionPattern = Regex("([0-9]{1,5}(?:\\.[0-9]+)?)\\s*(px|%)?", RegexOption.IGNORE_CASE)

private fun parseDimension(raw: String, reference: Float): Float? {
    val match = dimensionPattern.matchEntire(raw.trim()) ?: return null
    val value = match.groupValues[1].toFloatOrNull()?.takeIf { it.isFinite() && it > 0f } ?: return null
    return if (match.groupValues[2] == "%") reference * (value / 100f) else value
}

private fun imageDimensions(source: Element, fallback: Element?, width: Float, height: Float) = ImageDimensions(
    parseDimension(source.attr("width"), width) ?: fallback?.let { parseDimension(it.attr("width"), width) },
    parseDimension(source.attr("height"), height) ?: fallback?.let { parseDimension(it.attr("height"), height) },
)

private fun findImageCandidates(
    element: Element,
    img: Element?,
    baseUrl: String?,
    viewport: ImageViewport,
    slotWidth: Float,
): List<ImageCandidate> {
    val base = baseUrl?.toHttpUrlOrNull()
    val result = ArrayList<ImageCandidate>()
    val seen = HashSet<ImageReference>()
    fun addCandidates(source: Element, defaultSrc: ImageReference?) {
        val dimensions = imageDimensions(source, img.takeUnless { it === source }, slotWidth, viewport.height)
        val displayWidth = dimensions.width?.coerceAtMost(slotWidth) ?: slotWidth
        val autoWidth = displayWidth.takeIf { img?.attr("loading").equals("lazy", ignoreCase = true) }
        val sourceSize = resolveImageSourceSize(source.attr("sizes"), viewport, autoWidth) ?: displayWidth
        val srcset = parseSrcset(source.attr("srcset"), sourceSize) { resolveImageReference(it, base, baseUrl) }
        // The img src is the implicit 1x candidate for an x-descriptor set.
        val options = if (defaultSrc != null && srcset.none { it.widthBased || it.scale == 1f }) {
            srcset + ResponsiveImage(defaultSrc, 1f, widthBased = false)
        } else srcset
        val preference = compareBy<ResponsiveImage> { it.scale < viewport.density }
            .thenBy { if (it.scale >= viewport.density) it.scale else -it.scale }
        for (option in options.sortedWith(preference)) {
            if (seen.add(option.reference)) result.add(ImageCandidate(option.reference, option.scale, dimensions))
        }
        if (defaultSrc != null && seen.add(defaultSrc)) {
            result.add(ImageCandidate(defaultSrc, 1f, dimensions))
        }
    }
    if (element.normalName() == "picture") {
        var sourceGroups = 0
        for (source in element.children()) {
            if (source === img) break
            if (source.normalName() != "source" || !supportedSourceType(source.attr("type"))) continue
            if (!matchesImageMedia(source.attr("media"), viewport)) continue
            val before = result.size
            addCandidates(source, null)
            if (result.size > before && ++sourceGroups == 8) break
        }
    }
    if (img != null) addCandidates(img, resolveImageReference(img.attr("src"), base, baseUrl))
    return result
}

private data class ResponsiveImage(val reference: ImageReference, val scale: Float, val widthBased: Boolean)
private val descriptor = Regex("([0-9]+(?:\\.[0-9]+)?)([wx])")

private fun Char.isSrcsetSpace(): Boolean = this == ' ' || this == '\t' || this == '\n' || this == '\r' || this == '\u000c'

private fun parseSrcset(raw: String, sourceSize: Float, resolve: (String) -> ImageReference?): List<ResponsiveImage> {
    if (raw.length > MAX_DATA_URL) return emptyList()
    val result = ArrayList<ResponsiveImage>()
    var pos = 0
    var count = 0
    while (pos < raw.length && count < 64) {
        while (pos < raw.length && (raw[pos].isSrcsetSpace() || raw[pos] == ',')) pos++
        if (pos == raw.length) break
        count++
        val start = pos
        while (pos < raw.length && !raw[pos].isSrcsetSpace()) pos++
        val url = raw.substring(start, pos)
        // Commas inside the URL are not separators (in particular, do not split up data images).
        val attributes = if (url.endsWith(',')) "" else {
            val attributeStart = pos
            var parentheses = 0
            while (pos < raw.length) {
                when (raw[pos]) {
                    ',' -> if (parentheses == 0) break
                    '(' -> parentheses++
                    ')' -> if (parentheses > 0) parentheses--
                }
                pos++
            }
            raw.substring(attributeStart, pos).trim()
        }
        val reference = resolve(url.trimEnd(',')) ?: continue
        if (attributes.isEmpty()) {
            result.add(ResponsiveImage(reference, 1f, widthBased = false))
            continue
        }
        val match = descriptor.matchEntire(attributes) ?: continue
        val amount = match.groupValues[1].toFloatOrNull()?.takeIf { it.isFinite() && it > 0f } ?: continue
        val widthBased = match.groupValues[2] == "w"
        val scale = if (widthBased) amount / sourceSize else amount
        if (scale.isFinite() && scale > 0f) result.add(ResponsiveImage(reference, scale, widthBased))
    }
    return result
}

private val sourceSizeLength = Regex("((?:[0-9]*\\.)?[0-9]+)(px|em|rem|vw|vh|vmin|vmax)?")
private val sourceSizeOperator = Regex("\\s+([+-])\\s+")

internal fun resolveImageSourceSize(raw: String, viewport: ImageViewport, autoWidth: Float? = null): Float? {
    if (raw.length > 1024) return null
    var start = 0
    var depth = 0
    for (end in 0..raw.length) {
        when (raw.getOrNull(end)) {
            '(' -> depth++
            ')' -> depth--
            ',', null -> if (depth == 0) {
                val entry = raw.substring(start, end).trim().lowercase()
                start = end + 1
                // The source size follows the optional media condition.
                var sizeStart = entry.length
                var parentheses = 0
                while (sizeStart > 0) {
                    val ch = entry[sizeStart - 1]
                    if (ch.isSrcsetSpace() && parentheses == 0) break
                    if (ch == ')') parentheses++
                    if (ch == '(') parentheses--
                    sizeStart--
                }
                val size = entry.substring(sizeStart)
                val width = if (size == "auto") autoWidth else parseSourceSize(size, viewport)
                if (width != null && width.isFinite() && width > 0f &&
                    matchesImageMedia(entry.substring(0, sizeStart), viewport)
                ) return width
            }
        }
    }
    return null
}

private fun parseSourceSize(raw: String, viewport: ImageViewport): Float? {
    if (!raw.startsWith("calc(") || !raw.endsWith(')')) return parseSourceSizeLength(raw, viewport)
    val expression = raw.substring(5, raw.lastIndex).trim()
    var operator = sourceSizeOperator.find(expression)
    var width = parseSourceSizeLength(expression.substring(0, operator?.range?.first ?: expression.length), viewport)
        ?: return null
    while (operator != null) {
        val nextStart = operator.range.last + 1
        val nextOperator = operator.next()
        val length = parseSourceSizeLength(expression.substring(nextStart, nextOperator?.range?.first ?: expression.length), viewport)
            ?: return null
        width += if (operator.groupValues[1] == "+") length else -length
        operator = nextOperator
    }
    return width
}

private fun parseSourceSizeLength(raw: String, viewport: ImageViewport): Float? {
    val match = sourceSizeLength.matchEntire(raw) ?: return null
    val (value, unit) = match.destructured
    val length = value.toFloatOrNull() ?: return null
    return when (unit) {
        "px" -> length
        "em", "rem" -> length * 16f
        "vw" -> viewport.width * (length / 100f)
        "vh" -> viewport.height * (length / 100f)
        "vmin" -> minOf(viewport.width, viewport.height) * (length / 100f)
        "vmax" -> maxOf(viewport.width, viewport.height) * (length / 100f)
        else -> if (length == 0f) 0f else null
    }
}

private val mediaAnd = Regex("\\s+and\\s+")
private val mediaRange = Regex("(width|height|resolution)\\s*(<=|>=|=|<|>)\\s*(.+)")
private val mediaLength = Regex("([0-9]+(?:\\.[0-9]+)?)\\s*(px|em|rem|dppx|dpi|dpcm)?")

internal fun matchesImageMedia(raw: String, viewport: ImageViewport): Boolean {
    if (raw.isBlank()) return true
    if (raw.length > 256) return false
    return raw.lowercase().split(',').any { query ->
        var clause = query.trim().removePrefix("only ")
        val negate = clause.startsWith("not ")
        if (negate) clause = clause.removePrefix("not ")
        clause.isNotEmpty() && clause.split(mediaAnd).all { matchesMediaClause(it, viewport) } != negate
    }
}

private fun matchesMediaClause(raw: String, viewport: ImageViewport): Boolean {
    val clause = raw.trim()
    if (clause == "screen" || clause == "all") return true
    if (!clause.startsWith('(') || !clause.endsWith(')')) return false
    val expression = clause.substring(1, clause.lastIndex).trim()
    mediaRange.matchEntire(expression)?.let {
        val (feature, operator, value) = it.destructured
        return compareMedia(feature, operator, value, viewport)
    }
    val colon = expression.indexOf(':')
    if (colon == -1) return false
    val feature = expression.substring(0, colon).trim()
    val value = expression.substring(colon + 1).trim()
    return when {
        feature == "prefers-color-scheme" -> value == if (viewport.dark) "dark" else "light"
        feature == "orientation" -> value == if (viewport.width > viewport.height) "landscape" else "portrait"
        feature.startsWith("min-") -> compareMedia(feature.removePrefix("min-"), ">=", value, viewport)
        feature.startsWith("max-") -> compareMedia(feature.removePrefix("max-"), "<=", value, viewport)
        else -> compareMedia(feature, "=", value, viewport)
    }
}

private fun compareMedia(feature: String, operator: String, value: String, viewport: ImageViewport): Boolean {
    val match = mediaLength.matchEntire(value) ?: return false
    val number = match.groupValues[1].toFloatOrNull()?.takeIf { it.isFinite() } ?: return false
    val unit = match.groupValues[2]
    val actual: Float
    val expected: Float
    when (feature) {
        "width", "height" -> {
            actual = if (feature == "width") viewport.width else viewport.height
            expected = when (unit) {
                "px" -> number
                "em", "rem" -> number * 16f
                "" -> if (number == 0f) 0f else return false
                else -> return false
            }
        }
        "resolution", "-webkit-device-pixel-ratio" -> {
            actual = viewport.density
            expected = when (unit) {
                "dppx" -> number
                "dpi" -> number / 96f
                "dpcm" -> number * 2.54f / 96f
                "" -> if (feature == "-webkit-device-pixel-ratio") number else return false
                else -> return false
            }
        }
        else -> return false
    }
    return when (operator) {
        ">=" -> actual >= expected
        "<=" -> actual <= expected
        ">" -> actual > expected
        "<" -> actual < expected
        else -> actual == expected
    }
}

private const val MAX_DATA_URL = 256 * 1024
private const val MAX_URL = 4096
private const val SVG_MIME = "image/svg+xml"
private val rasterMimeTypes = setOf("image/png", "image/jpeg", "image/gif", "image/webp", "image/avif")
private val urlWhitespace = Regex("[\\t\\n\\r]")
private val dataWhitespace = Regex("[ \\t\\n\\r\\u000c]")
private val dataCharacters = Regex("[A-Za-z0-9+/= \\t\\n\\r\\u000c]+")

private fun String.normalizedMimeType(): String = trim().lowercase().let { if (it == "image/jpg") "image/jpeg" else it }

private fun supportedSourceType(raw: String): Boolean {
    val type = raw.normalizedMimeType()
    return type.isEmpty() || type == SVG_MIME || (type in rasterMimeTypes && ImageDecoder.isMimeTypeSupported(type))
}

private fun resolveImageReference(raw: String, base: HttpUrl?, registryOrigin: String?): ImageReference? {
    if (raw.length > MAX_DATA_URL) return null
    val normalized = raw.trim { it <= ' ' }.replace(urlWhitespace, "")
    if (normalized.startsWith("data:", ignoreCase = true)) {
        val comma = normalized.indexOf(',')
        if (comma == -1) return null
        val metadata = normalized.substring(5, comma)
        if (!metadata.endsWith(";base64", ignoreCase = true)) return null
        val type = metadata.dropLast(7).lowercase().let { if (it == "image/jpg") "image/jpeg" else it }
        if (type !in rasterMimeTypes) return null
        val data = normalized.substring(comma + 1)
        return if (dataCharacters.matches(data)) ImageReference.Inline(data, type) else null
    }
    val url = resolveHttpImage(normalized, base, registryOrigin) ?: return null
    return ImageReference.Network(url, registryOrigin)
}

private fun resolveHttpImage(normalized: String, base: HttpUrl?, registryOrigin: String?): HttpUrl? {
    if (normalized.isEmpty() || normalized.startsWith('#') || normalized.length > MAX_URL ||
        normalized.any { it < ' ' || it == '\u007f' || it == '\\' }
    ) return null
    val uri = try {
        URI(normalized)
    } catch (_: URISyntaxException) {
        return null
    }
    if (uri.isOpaque || uri.rawUserInfo != null || ((uri.isAbsolute || uri.rawAuthority != null) && uri.host == null)) return null
    val resolved = (base?.resolve(normalized) ?: normalized.toHttpUrlOrNull()) ?: return null
    if (!allowedImageUrl(resolved, registryOrigin)) return null
    return if (resolved.fragment == null) resolved else resolved.newBuilder().fragment(null).build()
}

private fun allowedImageUrl(url: HttpUrl, registryOrigin: String?): Boolean =
    url.encodedUsername.isEmpty() && url.encodedPassword.isEmpty() &&
        (registryOrigin == null || RegistryUrls.isAllowedRestrictedResource(url.toString(), registryOrigin))

private val documentImageClient by lazy {
    ksuApp.okhttpClient.newBuilder()
        .followRedirects(false)
        .followSslRedirects(false)
        .addInterceptor { chain ->
            var request = chain.request()
            val origin = request.tag(ImageReference.Network::class.java)?.registryOrigin
            repeat(6) {
                // An application interceptor checks the hop before either the cache or a connection.
                if (!allowedImageUrl(request.url, origin)) throw IOException("Blocked document image URL")
                val response = chain.proceed(request)
                if (response.code !in redirectCodes) return@addInterceptor response
                val next = response.use {
                    it.header("Location")?.trim { ch -> ch <= ' ' }?.replace(urlWhitespace, "")?.let { location ->
                        resolveHttpImage(location, request.url, origin)
                    }
                } ?: throw IOException("Blocked document image redirect")
                request = request.newBuilder().url(next).build()
            }
            throw IOException("Too many document image redirects")
        }
        .build()
}

private val redirectCodes = setOf(300, 301, 302, 303, 307, 308)
private const val MAX_IMAGE_BYTES = 5L * 1024 * 1024
private const val MAX_IMAGE_SIDE = 8192
private const val MAX_IMAGE_PIXELS = 24L * 1024 * 1024
private const val MAX_ANIMATED_PIXELS = 4L * 1024 * 1024
private const val MAX_RASTER_SIDE = 1536
private const val MAX_ANIMATED_SIDE = 768
private val imageLoadPermits = Semaphore(3)

internal sealed interface DocumentImageFrame {
    val width: Int
    val height: Int

    class Raster(nativeBitmap: Bitmap, override val width: Int, override val height: Int) : DocumentImageFrame {
        val bitmap: ImageBitmap = nativeBitmap.asImageBitmap()
        val byteCount: Int = nativeBitmap.allocationByteCount
    }

    class Animated(
        val drawable: AnimatedImageDrawable,
        override val width: Int,
        override val height: Int,
    ) : DocumentImageFrame
}

// The app's bounded HTTP cache retains encoded downloads. Cache decoded registry bitmaps only;
// animated drawables have mutable callbacks and must belong to a single composition.
private val rasterCache = object : LruCache<ImageReference.Network, DocumentImageFrame.Raster>(16 * 1024 * 1024) {
    override fun sizeOf(key: ImageReference.Network, value: DocumentImageFrame.Raster) = value.byteCount
}

private fun cachedImage(reference: ImageReference): DocumentImageFrame.Raster? =
    (reference as? ImageReference.Network)?.takeIf { it.registryOrigin != null }?.let(rasterCache::get)

private data class ImagePayload(val bytes: ByteArray, val mimeType: String? = null)

private const val IMAGE_LOAD_TIMEOUT_MS = 12_000L
private const val IMAGE_CANDIDATE_TIMEOUT_MS = 4_000L

private suspend fun loadDocumentImageCandidates(candidates: List<ImageCandidate>, preferred: Int): LoadedDocumentImage? {
    if (candidates.isEmpty()) return null
    val ordered = if (preferred == 0) candidates else candidates.toMutableList().apply {
        val selected = removeAt(preferred)
        add(0, selected)
    }
    return imageLoadPermits.withPermit {
        withTimeoutOrNull(IMAGE_LOAD_TIMEOUT_MS) {
            for ((index, candidate) in ordered.withIndex()) {
                val frame = if (index == ordered.lastIndex) {
                    loadDocumentImage(candidate.reference)
                } else {
                    withTimeoutOrNull(IMAGE_CANDIDATE_TIMEOUT_MS) { loadDocumentImage(candidate.reference) }
                } ?: continue
                return@withTimeoutOrNull LoadedDocumentImage(candidate, frame)
            }
            null
        }
    }
}

private suspend fun loadDocumentImage(reference: ImageReference): DocumentImageFrame? {
    cachedImage(reference)?.let { return it }
    return try {
        withContext(Dispatchers.IO) {
            val payload = when (reference) {
                is ImageReference.Inline -> {
                    val bytes = Base64.getDecoder().decode(reference.data.replace(dataWhitespace, ""))
                    ImagePayload(bytes, reference.mimeType)
                }
                is ImageReference.InlineSvg -> {
                    val svg = reference.element.clone()
                    for (node in svg.select("[style]")) {
                        // Promote supported declarations so the decoder checks their references as attributes.
                        val importantProperties = mutableSetOf<String>()
                        for (declaration in node.attr("style").splitToSequence(';')) {
                            val property = declaration.substringBefore(':').trim().lowercase()
                            if (property !in svgPresentationAttributes) continue
                            val value = declaration.substringAfter(':', "").trim()
                            val important = cssImportant.find(value)
                            val presentation = important?.let { value.substring(0, it.range.first).trimEnd() } ?: value
                            if (presentation.isEmpty() || (important == null && property in importantProperties)) continue
                            node.attr(property, presentation)
                            if (important != null) importantProperties.add(property)
                        }
                        node.removeAttr("style")
                    }
                    if (!svg.hasAttr("color")) svg.attr("color", "#" + reference.color.toString(16).padStart(6, '0'))
                    if (svg.hasClass("octicon") && !svg.hasAttr("fill")) svg.attr("fill", "currentColor")
                    ImagePayload(svg.outerHtml().encodeToByteArray(), SVG_MIME)
                }
                is ImageReference.Network -> {
                    val request = Request.Builder().url(reference.url).tag(ImageReference.Network::class.java, reference).build()
                    documentImageClient.newCall(request).readBody { body ->
                        val contentType = body.contentType()
                        val svg = if (contentType?.type == "image") contentType.subtype == "svg+xml"
                        else reference.url.encodedPath.endsWith(".svg", ignoreCase = true)
                        if (body.contentLength() > MAX_IMAGE_BYTES) return@readBody null
                        val source = body.source()
                        if (source.request(MAX_IMAGE_BYTES + 1)) null else ImagePayload(source.readByteArray(), if (svg) SVG_MIME else null)
                    } ?: return@withContext null
                }
            }
            val frame = if (payload.mimeType == SVG_MIME) decodeDocumentSvg(payload.bytes)
            else decodeDocumentRaster(payload.bytes, payload.mimeType)
            if (frame is DocumentImageFrame.Raster && reference is ImageReference.Network && reference.registryOrigin != null) {
                rasterCache.put(reference, frame)
            }
            frame
        }
    } catch (_: IOException) {
        null
    } catch (_: IllegalArgumentException) {
        null
    }
}

private fun decodeDocumentRaster(bytes: ByteArray, expectedMime: String?): DocumentImageFrame? {
    var width = 0
    var height = 0
    val drawable = ImageDecoder.decodeDrawable(ImageDecoder.createSource(bytes)) { decoder, info, _ ->
        val type = info.mimeType.normalizedMimeType()
        if (type !in rasterMimeTypes || (expectedMime != null && type != expectedMime)) throw IOException("Unsupported image type")
        width = info.size.width
        height = info.size.height
        val limit = if (info.isAnimated) MAX_ANIMATED_PIXELS else MAX_IMAGE_PIXELS
        if (width !in 1..MAX_IMAGE_SIDE || height !in 1..MAX_IMAGE_SIDE || width.toLong() * height > limit) {
            throw IOException("Document image dimensions exceed limits")
        }
        val side = if (info.isAnimated) MAX_ANIMATED_SIDE else MAX_RASTER_SIDE
        if (maxOf(width, height) > side) {
            val scale = side.toFloat() / maxOf(width, height)
            decoder.setTargetSize((width * scale).roundToInt().coerceAtLeast(1), (height * scale).roundToInt().coerceAtLeast(1))
        }
    }
    return when (drawable) {
        is BitmapDrawable -> DocumentImageFrame.Raster(drawable.bitmap, width, height)
        is AnimatedImageDrawable -> DocumentImageFrame.Animated(drawable, width, height)
        else -> null
    }
}

private const val SVG_NAMESPACE = "http://www.w3.org/2000/svg"
private const val XLINK_NAMESPACE = "http://www.w3.org/1999/xlink"
private const val MAX_SVG_ELEMENTS = 2_048
private const val MAX_SVG_DEPTH = 24
private const val MAX_SVG_REFERENCE_DEPTH = 48
private const val MAX_SVG_EXPANSION = 16_384
private val svgElements = setOf(
    "svg", "g", "defs", "title", "desc", "path", "rect", "circle", "ellipse", "line", "polyline", "polygon",
    "text", "tspan", "linearGradient", "radialGradient", "stop", "clipPath", "mask", "metadata", "symbol", "use", "pattern",
    "filter", "feGaussianBlur", "feOffset", "feMerge", "feMergeNode", "feColorMatrix", "feBlend", "feFlood",
    "feComposite", "feDropShadow",
)
private val svgGradients = setOf("linearGradient", "radialGradient")
private val svgHrefElements = svgGradients + setOf("use", "pattern")
private val svgPaintAttributes = setOf("fill", "stroke", "clip-path", "mask", "filter", "pattern")
private val svgPresentationAttributes = svgPaintAttributes + setOf(
    "color", "opacity", "fill-opacity", "fill-rule", "stroke-width", "stroke-opacity",
    "stroke-linecap", "stroke-linejoin", "stroke-miterlimit", "stroke-dasharray", "stroke-dashoffset",
    "clip-rule", "stop-color", "stop-opacity", "visibility", "display",
)
private val cssImportant = Regex("\\s*!\\s*important$", RegexOption.IGNORE_CASE)
private const val SVG_ID = "[^\\p{C}\\p{Z}\"'<>\\\\()]+"
private val localSvgHref = Regex("#($SVG_ID)")
// AndroidSVG parses the solid fallback separately from the local paint server.
private val localSvgPaint = Regex(
    "url\\(\\s*(['\"]?)#($SVG_ID)\\1\\s*\\)(?:\\s*([a-z]+|#[0-9a-f]+|(?:rgba?|hsla?)\\([0-9.,%+\\s-]+\\)))?",
    RegexOption.IGNORE_CASE,
)

private class SvgElement(val name: String) {
    val dependencies = ArrayList<SvgElement>()
    var depth = 0
    var expandedCount = 0
}

private data class SvgReference(val source: SvgElement, val attribute: String, val id: String)

private enum class SvgFeatures { Shapes, Patterns }

private fun inspectDocumentSvg(bytes: ByteArray): SvgFeatures? {
    if (bytes.size > MAX_IMAGE_BYTES) return null
    val parser = Xml.newPullParser()
    parser.setFeature(XmlPullParser.FEATURE_PROCESS_DOCDECL, false)
    parser.setFeature(XmlPullParser.FEATURE_PROCESS_NAMESPACES, true)
    parser.setInput(bytes.inputStream(), null)
    val ids = HashMap<String, SvgElement>()
    val references = ArrayList<SvgReference>()
    val parents = ArrayList<SvgElement>(MAX_SVG_DEPTH)
    var root: SvgElement? = null
    var count = 0
    var features = SvgFeatures.Shapes
    while (true) {
        when (parser.nextToken()) {
            XmlPullParser.DOCDECL, XmlPullParser.PROCESSING_INSTRUCTION -> return null
            XmlPullParser.ENTITY_REF -> if (parser.text == null) return null
            XmlPullParser.END_DOCUMENT -> break
            XmlPullParser.END_TAG -> parents.removeAt(parents.lastIndex)
            XmlPullParser.START_TAG -> {
                val name = parser.name
                if (++count > MAX_SVG_ELEMENTS || parser.depth > MAX_SVG_DEPTH || parser.attributeCount > 64 ||
                    name !in svgElements || (parser.namespace.isNotEmpty() && parser.namespace != SVG_NAMESPACE)
                ) return null
                if (name == "pattern") features = SvgFeatures.Patterns
                val node = SvgElement(name)
                val parent = parents.lastOrNull()
                if (parent == null) {
                    if (root != null || name != "svg") return null
                    root = node
                } else {
                    parent.dependencies.add(node)
                }
                parents.add(node)
                for (i in 0 until parser.attributeCount) {
                    val attr = parser.getAttributeName(i).lowercase()
                    val value = parser.getAttributeValue(i).trim()
                    if (attr == "style" || attr.startsWith("on") || value.length > 65_536) return null
                    when {
                        attr == "id" -> if (ids.put(value, node) != null) return null
                        attr == "href" -> {
                            val namespace = parser.getAttributeNamespace(i)
                            if (name !in svgHrefElements || (namespace.isNotEmpty() && namespace != XLINK_NAMESPACE)) return null
                            val id = localSvgHref.matchEntire(value)?.groupValues?.get(1) ?: return null
                            references.add(SvgReference(node, attr, id))
                        }
                        value.contains("url(", ignoreCase = true) -> {
                            if (attr !in svgPaintAttributes) return null
                            val paint = localSvgPaint.matchEntire(value) ?: return null
                            if (paint.groups[3] != null && attr != "fill" && attr != "stroke") return null
                            references.add(SvgReference(node, attr, paint.groupValues[2]))
                        }
                    }
                }
            }
        }
    }
    for ((source, attribute, id) in references) {
        val target = ids[id] ?: continue
        val validTarget = when (attribute) {
            "clip-path" -> target.name == "clipPath"
            "mask" -> target.name == "mask"
            "href" -> when (source.name) {
                "use" -> true
                "pattern" -> target.name == "pattern"
                else -> target.name in svgGradients
            }
            else -> true
        }
        if (!validTarget) return null
        source.dependencies.add(target)
    }
    return features.takeIf { root?.let { measureSvgExpansion(it, MAX_SVG_REFERENCE_DEPTH) } == true }
}

private fun measureSvgExpansion(node: SvgElement, remainingDepth: Int): Boolean {
    if (remainingDepth <= 0 || node.expandedCount < 0 || node.depth > remainingDepth) return false
    if (node.expandedCount > 0) return true
    node.expandedCount = -1
    var count = 1
    var depth = 1
    for (dependency in node.dependencies) {
        if (!measureSvgExpansion(dependency, remainingDepth - 1)) return false
        count += dependency.expandedCount
        if (count > MAX_SVG_EXPANSION) return false
        depth = maxOf(depth, dependency.depth + 1)
    }
    node.expandedCount = count
    node.depth = depth
    return true
}

private class DocumentSvgCanvas(bitmap: Bitmap, features: SvgFeatures) : Canvas(bitmap) {
    private val patternBounds = if (features == SvgFeatures.Patterns) RectF() else null
    private val layers = IntArray(8)
    private var layerCount = 0
    private var remainingSaves = MAX_SVG_EXPANSION

    // AndroidSVG saves state for every element and every pattern tile it draws.
    override fun save(): Int {
        checkBudget()
        return super.save()
    }

    @Suppress("DEPRECATION")
    @Deprecated("Required by AndroidSVG's legacy Canvas calls")
    override fun saveLayer(bounds: RectF?, paint: Paint?, saveFlags: Int): Int {
        checkBudget(layer = true)
        return super.saveLayer(bounds, paint, saveFlags)
    }

    @Suppress("DEPRECATION")
    override fun clipPath(path: Path): Boolean {
        patternBounds?.let { bounds ->
            path.computeBounds(bounds, true)
            // AndroidSVG may keep iterating pattern rows when a collapsed path has no columns.
            if (bounds.isEmpty || !bounds.width().isFinite() || !bounds.height().isFinite()) {
                throw IOException("Invalid SVG pattern clip bounds")
            }
        }
        return super.clipPath(path)
    }

    @Suppress("DEPRECATION")
    @Deprecated("Required by AndroidSVG's legacy Canvas calls")
    override fun saveLayerAlpha(bounds: RectF?, alpha: Int, saveFlags: Int): Int {
        checkBudget(layer = true)
        return super.saveLayerAlpha(bounds, alpha, saveFlags)
    }

    override fun restore() {
        super.restore()
        if (layerCount > 0 && saveCount == layers[layerCount - 1]) layerCount--
    }

    private fun checkBudget(layer: Boolean = false) {
        if (--remainingSaves < 0 || saveCount >= 2 * MAX_SVG_REFERENCE_DEPTH || (layer && layerCount == layers.size)) {
            throw IOException("SVG render expansion exceeds limits")
        }
        if (layer) layers[layerCount++] = saveCount
    }
}

private val svgParser by lazy {
    SVG.setInternalEntitiesEnabled(false)
    SVG::getFromInputStream
}

internal fun decodeDocumentSvg(bytes: ByteArray): DocumentImageFrame.Raster? = try {
    val features = inspectDocumentSvg(bytes) ?: throw IOException("Unsupported or oversized SVG structure")
    val svg = svgParser(bytes.inputStream())
    val viewBox = svg.documentViewBox
    val width = svg.documentWidth.takeIf { it.isFinite() && it > 0f } ?: viewBox?.width() ?: 300f
    val height = svg.documentHeight.takeIf { it.isFinite() && it > 0f } ?: viewBox?.height() ?: 150f
    if (width !in 1f..MAX_IMAGE_SIDE.toFloat() || height !in 1f..MAX_IMAGE_SIDE.toFloat()) {
        throw IOException("Invalid SVG dimensions")
    }
    val scale = minOf(2f, MAX_RASTER_SIDE / maxOf(width, height))
    val bitmap = Bitmap.createBitmap(
        (width * scale).roundToInt().coerceAtLeast(1),
        (height * scale).roundToInt().coerceAtLeast(1),
        Bitmap.Config.ARGB_8888,
    )
    if (viewBox == null) svg.setDocumentViewBox(0f, 0f, width, height)
    svg.setDocumentWidth("100%")
    svg.setDocumentHeight("100%")
    try {
        svg.renderToCanvas(DocumentSvgCanvas(bitmap, features))
    } catch (failure: IOException) {
        bitmap.recycle()
        throw failure
    }
    DocumentImageFrame.Raster(bitmap, width.roundToInt(), height.roundToInt())
} catch (_: SVGParseException) {
    null
} catch (_: XmlPullParserException) {
    null
} catch (_: IOException) {
    null
}
