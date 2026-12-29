package me.weishu.kernelsu.ui.component.svg

import android.graphics.Bitmap
import android.graphics.BitmapFactory
import android.graphics.BitmapShader
import android.graphics.BlendMode
import android.graphics.Canvas
import android.graphics.Color
import android.graphics.DashPathEffect
import android.graphics.Matrix
import android.graphics.Paint
import android.graphics.Path
import android.graphics.Rect
import android.graphics.RectF
import android.graphics.Shader
import android.net.Uri
import android.util.Base64
import java.io.IOException
import org.xmlpull.v1.XmlPullParserException
import kotlin.math.ceil
import kotlin.math.floor
import kotlin.math.hypot
import kotlin.math.roundToInt

internal class SvgRaster(val bitmap: Bitmap, val width: Int, val height: Int)

internal fun renderSvg(
    bytes: ByteArray,
    maxBytes: Int,
    maxSide: Int,
    rasterSide: Int,
    input: SvgInput = SvgInput.Static,
): SvgRaster? = try {
    require(bytes.size <= maxBytes)
    val document = parseSvg(bytes, input)
    val renderer = SvgRenderer(document, rasterSide, maxBytes, SvgBudget(rasterSide), 0)
    val (width, height) = renderer.intrinsicViewport()
    require(width in 1f..maxSide.toFloat() && height in 1f..maxSide.toFloat())
    val scale = minOf(2f, rasterSide / maxOf(width, height))
    val bitmap = Bitmap.createBitmap((width * scale).roundToInt().coerceAtLeast(1), (height * scale).roundToInt().coerceAtLeast(1), Bitmap.Config.ARGB_8888)
    var rendered = false
    try {
        val canvas = Canvas(bitmap)
        canvas.scale(bitmap.width / width, bitmap.height / height)
        renderer.drawRoot(canvas, SvgViewport(width, height))
        rendered = true
        SvgRaster(bitmap, width.roundToInt(), height.roundToInt())
    } finally {
        renderer.close()
        if (!rendered) bitmap.recycle()
    }
} catch (_: IllegalArgumentException) {
    null
} catch (_: XmlPullParserException) {
    null
} catch (_: IOException) {
    null
}

private class SvgDrawing(val canvas: Canvas, val viewport: SvgViewport)

private sealed interface SvgClip {
    val bounds: RectF

    class Outline(val path: Path) : SvgClip {
        override val bounds: RectF get() = path.svgBounds()
    }

    class Coverage(override val bounds: RectF, val draw: (Canvas) -> Unit) : SvgClip
}

private class SvgBudget(rasterSide: Int) {
    var remaining = SVG_MAX_WORK
    var effectDepth = 0
    var remainingPixels = rasterSide.toLong() * rasterSide * 12
    val filterWork = SvgFilterBudget()
}

private class SvgRenderer(
    private val document: SvgDocument,
    private val rasterSide: Int,
    private val maxBytes: Int,
    private val budget: SvgBudget,
    private val imageDepth: Int,
) {
    private val styles = SvgStyles(document.root)
    private val active = HashSet<SvgNode>()
    private val linked = HashSet<SvgNode>()
    private val loadedImages = HashMap<String, Bitmap?>()
    private val patternTiles = HashMap<PatternTileKey, Bitmap>()
    // A zero-width or zero-height rectangle can still describe geometry such as a line.
    private val noBounds = RectF()
    private val bitmapPaint = Paint(Paint.ANTI_ALIAS_FLAG or Paint.FILTER_BITMAP_FLAG)
    private val clipPaint = Paint(Paint.ANTI_ALIAS_FLAG)
    private val intersectPaint = Paint().apply { blendMode = BlendMode.DST_IN }

    fun close() {
        loadedImages.values.forEach { it?.recycle() }
        patternTiles.values.forEach(Bitmap::recycle)
        patternTiles.clear()
    }

    fun drawRoot(canvas: Canvas, viewport: SvgViewport) {
        draw(document.root, SvgDrawing(canvas, viewport), null, RectF(0f, 0f, viewport.width, viewport.height))
    }

    fun intrinsicViewport(): SvgViewport {
        val node = document.root
        val style = definition(node)
        val box = node["viewBox"]?.let { requireNotNull(svgViewBox(it)) { "Invalid SVG root viewBox" } }
        fun dimension(name: String): Float? = svgLength(
            style[name]?.takeUnless { it.endsWith('%') }, 0f, Float.NaN, fontSize(style),
        ).takeUnless(Float::isNaN)
        val width = dimension("width")
        val height = dimension("height")
        val ratio = box?.let { it.width() / it.height() } ?: 1f
        return SvgViewport(
            width ?: height?.times(ratio) ?: box?.width() ?: 300f,
            height ?: width?.div(ratio) ?: box?.height() ?: 150f,
        )
    }

    private fun definition(node: SvgNode): SvgStyle = styles.resolve(node)

    private fun uri(value: String?): SvgNode? = svgHref(value)?.let(document.ids::get)
    private fun paintServer(value: String?): SvgNode? = svgReference(value)?.let(document.ids::get)

    private inline fun <T> visit(node: SvgNode, nodes: MutableSet<SvgNode>, cycle: T, block: () -> T): T {
        require(--budget.remaining >= 0 && nodes.size < SVG_MAX_REFERENCE_DEPTH) { "SVG expansion exceeds limits" }
        if (!nodes.add(node)) return cycle
        return try {
            block()
        } finally {
            nodes.remove(node)
        }
    }

    private fun draw(node: SvgNode, drawing: SvgDrawing, inherited: SvgStyle?, viewportOverride: RectF? = null) {
        if (node.name in nonDrawing && viewportOverride == null) return
        visit(node, active, Unit) {
            val style = styles.resolve(node, inherited)
            val alpha = opacity(style["opacity"])
            if (style["display"] == "none" || alpha == 0f) return@visit
            val canvas = drawing.canvas
            canvas.saved {
                val transform = style.transformValue(node)
                if (transform != null) canvas.concat(svgTransform(transform))
                val markers = markerProperties.any { property ->
                    val value = style[property]
                    value != null && value != "none"
                }
                val shape = svgShape(node, drawing.viewport, includeMarkers = markers, value = style::get)
                val text = if (node.name == "text") text(node, style, drawing.viewport) else null
                val clip = paintServer(style["clip-path"])?.takeIf { it.name == "clipPath" }
                val maskDefinition = paintServer(style["mask"])?.takeIf { it.name == "mask" }
                val filterNode = paintServer(style["filter"])?.takeIf { it.name == "filter" }?.let(::filterDefinition)
                val bounds = if (clip?.get("clipPathUnits") == "objectBoundingBox" || maskDefinition != null || filterNode != null) {
                    localBounds(node, style, drawing.viewport, shape, text, viewportOverride)
                } else null
                val mask = maskDefinition?.takeIf { bounds != null && effectApplies(it, bounds, "maskUnits", "maskContentUnits") }
                val filter = filterNode?.takeIf { bounds != null && effectApplies(it, bounds, "filterUnits", "primitiveUnits") }
                withClip(canvas, clip?.let { clipReference(it, drawing.viewport, bounds) }) {
                    // A shape with a single paint and no effects can apply opacity directly to that paint.
                    val singlePaint = alpha < 1f && shape != null && !markers && mask == null && filter == null &&
                        (style["fill"] == "none" || style["stroke"] == "none")
                    val layer = if (alpha < 1f && !singlePaint) {
                        val region = when {
                            filter != null && bounds != null -> effectRegion(filter, bounds, drawing.viewport, "filterUnits")
                            mask != null && bounds != null -> effectRegion(mask, bounds, drawing.viewport, "maskUnits")
                            else -> localBounds(node, style, drawing.viewport, shape, text, viewportOverride, painted = true)
                        }
                        saveOpacityLayer(canvas, alpha, region)
                    } else null
                    try {
                        if ((mask != null || filter != null) && bounds != null) {
                            drawEffects(drawing, bounds, mask, filter) { target ->
                                drawContent(node, style, target, shape, text, viewportOverride)
                            }
                        } else {
                            drawContent(node, style, drawing, shape, text, viewportOverride, if (singlePaint) alpha else 1f)
                        }
                    } finally {
                        if (layer != null) canvas.restoreToCount(layer)
                    }
                }
            }
        }
    }

    private fun drawContent(
        node: SvgNode,
        style: SvgStyle,
        drawing: SvgDrawing,
        shape: SvgGeometry?,
        text: List<SvgTextRun>?,
        viewportOverride: RectF?,
        shapeOpacity: Float = 1f,
    ) {
        val visible = style["visibility"] != "hidden" && style["visibility"] != "collapse"
        when {
            shape != null -> if (visible) {
                paintPath(drawing, shape.path, style, shape.path.svgBounds(), shapeOpacity)
                drawMarkers(drawing, shape, style)
            }
            text != null -> drawText(drawing, text)
            else -> when (node.name) {
                "svg", "symbol" -> {
                    val viewport = viewportOverride ?: viewport(node, style, drawing.viewport)
                    if (viewport.isEmpty) return
                    val box = svgViewBox(node["viewBox"])
                    drawing.canvas.saved {
                        if (style["overflow"] != "visible") drawing.canvas.clipRect(viewportClip(viewport, style))
                        drawing.canvas.concat(viewportMatrix(viewport, box, node["preserveAspectRatio"]))
                        val inner = SvgDrawing(drawing.canvas, innerViewport(viewport, box))
                        drawChildren(node, style, inner)
                    }
                }
                "use" -> {
                    val target = uri(node["href"]) ?: return
                    drawing.canvas.saved {
                        drawing.canvas.translate(x(node, style, "x", drawing.viewport), y(node, style, "y", drawing.viewport))
                        draw(target, drawing, style, useViewport(node, style, target, drawing.viewport))
                    }
                }
                "image" -> if (visible) drawImage(node, style, drawing)
                "switch" -> switchChild(node)?.let { draw(it, drawing, style) }
                "g", "a", "marker", "pattern", "mask" -> drawChildren(node, style, drawing)
            }
        }
    }

    private fun drawChildren(node: SvgNode, style: SvgStyle, drawing: SvgDrawing) {
        for (child in node.children) draw(child, drawing, style)
    }

    private fun switchChild(node: SvgNode): SvgNode? {
        val language = java.util.Locale.getDefault().toLanguageTag()
        return node.children.firstOrNull { child ->
            child.name !in nonDrawing && child["requiredExtensions"].isNullOrBlank() &&
                child["systemLanguage"]?.split(',')?.any { entry ->
                    val tag = entry.trim()
                    language.equals(tag, true) || language.startsWith("$tag-", true)
                } != false
        }
    }

    private fun text(node: SvgNode, style: SvgStyle, viewport: SvgViewport, forClip: Boolean = false): List<SvgTextRun> =
        svgText(node, style, viewport, styles::resolve, textForId = ::referencedText, forClip = forClip) { id ->
            document.ids[id]?.let { target ->
                val targetStyle = definition(target)
                svgShape(target, viewport, value = targetStyle::get)?.path?.apply {
                    targetStyle.transformValue(target)?.let { transform(svgTransform(it)) }
                }
            }
        }

    private fun referencedText(id: String): String? {
        val node = document.ids[id]?.takeIf { it.name in referencedTextElements } ?: return null
        return buildString {
            fun appendText(child: SvgNode) {
                if (child.name == "#text") {
                    require(length + child.text.length <= 65_536) { "SVG referenced text exceeds limits" }
                    append(child.text)
                } else if (child.name in referencedTextElements) {
                    child.children.forEach(::appendText)
                }
            }
            appendText(node)
        }
    }

    private fun localBounds(
        node: SvgNode,
        style: SvgStyle,
        viewport: SvgViewport,
        shape: SvgGeometry? = svgShape(node, viewport, value = style::get),
        text: List<SvgTextRun>? = if (node.name == "text") text(node, style, viewport) else null,
        viewportOverride: RectF? = null,
        painted: Boolean = false,
    ): RectF? {
        if (painted) {
            val filter = paintServer(style["filter"])?.takeIf { it.name == "filter" }?.let(::filterDefinition)
            val mask = paintServer(style["mask"])?.takeIf { it.name == "mask" }
            if (filter != null || mask != null) {
                val bounds = localBounds(node, style, viewport, shape, text, viewportOverride) ?: return null
                if (filter != null && effectApplies(filter, bounds, "filterUnits", "primitiveUnits")) {
                    return effectRegion(filter, bounds, viewport, "filterUnits")
                }
                if (mask != null && effectApplies(mask, bounds, "maskUnits", "maskContentUnits")) {
                    return effectRegion(mask, bounds, viewport, "maskUnits")
                }
            }
        }
        if (shape != null) {
            if (shape.path.isEmpty) return noBounds
            if (painted && markerProperties.any { paintServer(style[it])?.name == "marker" }) return null
            val bounds = shape.path.svgBounds()
            return if (painted) expandStrokeBounds(bounds, style, viewport) else bounds
        }
        if (text != null) {
            if (text.isEmpty()) return noBounds
            return if (painted) paintedTextBounds(text, viewport) else textBounds(text)
        }
        if (node.name == "image") return viewport(node, style, viewport).takeUnless(RectF::isEmpty) ?: noBounds
        if (node.name == "use") {
            val target = uri(node["href"]) ?: return noBounds
            val bounds = childBounds(target, style, viewport, useViewport(node, style, target, viewport), painted)
            if (bounds != null && bounds !== noBounds) bounds.offset(x(node, style, "x", viewport), y(node, style, "y", viewport))
            return bounds
        }
        var bounds: RectF? = null
        val elementViewport = if (node.name == "svg" || node.name == "symbol") viewportOverride ?: viewport(node, style, viewport) else null
        val box = if (elementViewport != null) svgViewBox(node["viewBox"]) else null
        val inner = if (elementViewport != null) innerViewport(elementViewport, box) else viewport
        val children = if (node.name == "switch") listOfNotNull(switchChild(node)) else node.children
        for (child in children) {
            val childBounds = childBounds(child, style, inner, painted = painted) ?: return null
            if (childBounds === noBounds) continue
            val accumulated = bounds
            if (accumulated == null) bounds = childBounds
            else accumulated.set(
                minOf(accumulated.left, childBounds.left), minOf(accumulated.top, childBounds.top),
                maxOf(accumulated.right, childBounds.right), maxOf(accumulated.bottom, childBounds.bottom),
            )
        }
        val result = bounds ?: return noBounds
        if (elementViewport != null) viewportMatrix(elementViewport, box, node["preserveAspectRatio"]).mapRect(result)
        return result
    }

    private fun childBounds(
        node: SvgNode, inherited: SvgStyle, viewport: SvgViewport, override: RectF? = null, painted: Boolean = false,
    ): RectF? {
        if (node.name in nonDrawing && override == null) return noBounds
        return visit<RectF?>(node, linked, noBounds) {
            val style = styles.resolve(node, inherited)
            if (style["display"] == "none") return@visit noBounds
            val bounds = localBounds(node, style, viewport, viewportOverride = override, painted = painted)
            if (bounds != null && bounds !== noBounds) style.transformValue(node)?.let { svgTransform(it).mapRect(bounds) }
            bounds
        }
    }

    private fun textBounds(runs: List<SvgTextRun>): RectF {
        val bounds = RectF()
        val runBounds = RectF()
        for (run in runs) {
            run.path.svgBounds(runBounds)
            bounds.union(runBounds)
            run.positionedGlyphBounds?.let(bounds::union)
            run.colorGlyphBounds?.let(bounds::union)
        }
        return bounds
    }

    private fun drawText(drawing: SvgDrawing, runs: List<SvgTextRun>) {
        val bounds = textBounds(runs)
        val canvas = drawing.canvas
        if (runs.none { it.opacityGroups.isNotEmpty() }) {
            for (run in runs) paintPath(drawing, run.path, run.style, bounds, textRun = run)
            return
        }

        val groupBounds = HashMap<SvgTextOpacityGroup, RectF?>()
        for (run in runs) {
            if (run.opacityGroups.isEmpty() || run.opacityGroups.any { it.alpha == 0f }) continue
            val ink = paintedTextRunBounds(run, drawing.viewport)
            for (group in run.opacityGroups) {
                if (ink == null) groupBounds[group] = null
                else if (!groupBounds.containsKey(group)) groupBounds[group] = RectF(ink)
                else groupBounds[group]?.union(ink)
            }
        }

        val initial = canvas.saveCount
        var openGroups = emptyList<SvgTextOpacityGroup>()
        val layers = ArrayList<Int>()
        try {
            for (run in runs) {
                val groups = run.opacityGroups
                if (groups.any { it.alpha == 0f }) continue
                var shared = 0
                while (shared < openGroups.size && shared < groups.size && openGroups[shared] === groups[shared]) shared++
                while (layers.size > shared) canvas.restoreToCount(layers.removeAt(layers.lastIndex))
                for (index in shared until groups.size) {
                    val group = groups[index]
                    layers.add(saveOpacityLayer(canvas, group.alpha, groupBounds[group]))
                }
                openGroups = groups
                paintPath(drawing, run.path, run.style, bounds, textRun = run)
            }
        } finally {
            canvas.restoreToCount(initial)
        }
    }

    private fun paintedTextBounds(runs: List<SvgTextRun>, viewport: SvgViewport): RectF? {
        val bounds = RectF()
        for (run in runs) bounds.union(paintedTextRunBounds(run, viewport) ?: return null)
        return bounds
    }

    private fun paintedTextRunBounds(run: SvgTextRun, viewport: SvgViewport): RectF? {
        val bounds = run.path.svgBounds()
        run.positionedGlyphBounds?.let(bounds::union)
        val ink = expandStrokeBounds(bounds, run.style, viewport) ?: return null
        run.colorGlyphBounds?.let(ink::union)
        return ink
    }

    private fun expandStrokeBounds(bounds: RectF, style: SvgStyle, viewport: SvgViewport): RectF? {
        if (style["stroke"] == "none" || opacity(style["stroke-opacity"]) == 0f) return bounds
        val width = strokeWidth(style, viewport)
        if (width <= 0f) return bounds
        if (style["vector-effect"] == "non-scaling-stroke") return null
        val miter = if (style["stroke-linejoin"] == "miter") strokeMiter(style) else 1f
        val cap = if (style["stroke-linecap"] == "square") 1.414214f else 1f
        val outset = width * 0.5f * maxOf(miter, cap)
        bounds.inset(-outset, -outset)
        return bounds
    }

    private fun paintPath(
        drawing: SvgDrawing, path: Path, style: SvgStyle, bounds: RectF,
        elementOpacity: Float = 1f, textRun: SvgTextRun? = null,
    ) {
        path.fillType = fillType(style["fill-rule"])
        val canvas = drawing.canvas
        val paint = Paint(Paint.ANTI_ALIAS_FLAG or Paint.FILTER_BITMAP_FLAG)
        fun fill() {
            if (configurePaint(paint, style["fill"] ?: "black", style, "fill-opacity", bounds, drawing, elementOpacity)) {
                paint.style = Paint.Style.FILL
                if (!path.isEmpty) canvas.drawPath(path, paint)
                textRun?.drawPositionedGlyphs(canvas, paint)
                textRun?.drawColorGlyphs(canvas, paint.alpha)
            }
        }
        fun stroke() {
            val width = strokeWidth(style, drawing.viewport)
            if (width <= 0 || !configurePaint(paint, style["stroke"], style, "stroke-opacity", bounds, drawing, elementOpacity)) return
            paint.style = Paint.Style.STROKE
            paint.strokeWidth = width
            paint.strokeCap = when (style["stroke-linecap"]) {
                "round" -> Paint.Cap.ROUND
                "square" -> Paint.Cap.SQUARE
                else -> Paint.Cap.BUTT
            }
            paint.strokeJoin = when (style["stroke-linejoin"]) {
                "round" -> Paint.Join.ROUND
                "bevel" -> Paint.Join.BEVEL
                else -> Paint.Join.MITER
            }
            paint.strokeMiter = strokeMiter(style)
            val dash = style["stroke-dasharray"]?.takeUnless { it == "none" }
            if (dash != null) {
                val intervals = dash.split(coordinateSeparator).filter(String::isNotEmpty)
                    .map { svgLength(it, drawing.viewport.diagonal, -1f, fontSize(style)) }
                if (intervals.isNotEmpty() && intervals.all { it >= 0f } && intervals.any { it > 0f }) {
                    paint.pathEffect = DashPathEffect(
                        (if (intervals.size % 2 == 0) intervals else intervals + intervals).toFloatArray(),
                        svgLength(style["stroke-dashoffset"], drawing.viewport.diagonal, fontSize = fontSize(style)),
                    )
                }
            }
            if (!path.isEmpty) {
                if (style["vector-effect"] == "non-scaling-stroke") drawUnscaledStroke(canvas, path, paint)
                else canvas.drawPath(path, paint)
            }
            textRun?.drawPositionedGlyphs(canvas, paint)
            paint.pathEffect = null
        }
        if (style["paint-order"]?.trimStart()?.startsWith("stroke") == true) {
            stroke()
            fill()
        } else {
            fill()
            stroke()
        }
    }

    private fun configurePaint(
        paint: Paint,
        value: String?,
        style: SvgStyle,
        alphaProperty: String,
        bounds: RectF,
        drawing: SvgDrawing,
        elementOpacity: Float,
    ): Boolean {
        val alpha = opacity(style[alphaProperty]) * elementOpacity
        if (alpha == 0f || value == null) return false
        val server = paintServer(value)
        val shader = when (server?.name) {
            "linearGradient", "radialGradient" -> svgGradient(server, bounds, drawing.viewport, document.ids::get, ::definition)
            "pattern" -> pattern(server, bounds, drawing)
            else -> null
        }
        paint.shader = shader
        val currentColor = svgColor(style["color"]) ?: Color.BLACK
        val color = when {
            shader != null -> Color.BLACK
            server?.name == "solidColor" -> {
                val solid = definition(server)
                val ink = svgColor(solid["solid-color"] ?: "black", currentColor) ?: return false
                withAlpha(ink, opacity(solid["solid-opacity"]))
            }
            svgReference(value) != null -> svgColor(value.substringAfter(')').trim(), currentColor) ?: return false
            else -> svgColor(value, currentColor) ?: return false
        }
        paint.color = withAlpha(color, alpha)
        return paint.alpha > 0
    }

    private fun pattern(node: SvgNode, bounds: RectF, drawing: SvgDrawing): Shader? = visit(node, linked, null as Shader?) {
        val chain = ArrayList<SvgNode>()
        var next: SvgNode? = node
        while (next != null && next.name == "pattern" && next !in chain) {
            require(chain.size < SVG_MAX_REFERENCE_DEPTH)
            chain.add(next)
            next = uri(next["href"])
        }
        if (next != null && next in chain) return@visit null
        fun attr(key: String): String? = chain.firstNotNullOfOrNull { it[key] }
        val units = attr("patternUnits") == "userSpaceOnUse"
        val reference = drawing.viewport
        val left = coordinate(attr("x"), bounds.left, bounds.width(), reference.width, units)
        val top = coordinate(attr("y"), bounds.top, bounds.height(), reference.height, units)
        val width = size(attr("width"), bounds.width(), reference.width, units)
        val height = size(attr("height"), bounds.height(), reference.height, units)
        if (width <= 0f || height <= 0f) return@visit null
        val contents = chain.firstOrNull { it.children.any { child -> child.name !in nonDrawing } } ?: return@visit null
        val transform = svgTransform(attr("patternTransform"))
        val region = RectF(left, top, left + width, top + height)
        if (region.isEmpty) return@visit null
        val box = svgViewBox(attr("viewBox"))
        val objectContent = box == null && attr("patternContentUnits") == "objectBoundingBox"
        if (objectContent && bounds.isEmpty) return@visit null
        val viewport = when {
            box != null -> SvgViewport(box.width(), box.height())
            objectContent -> SvgViewport(1f, 1f)
            else -> reference
        }
        val (pixelWidth, pixelHeight) = surfaceSize(drawing.canvas, region, transform)
        val key = PatternTileKey(
            node, region, viewport, pixelWidth, pixelHeight,
            if (objectContent) bounds.width() else 0f, if (objectContent) bounds.height() else 0f,
        )
        val bitmap = patternTiles.getOrPut(key) {
            val tile = surface(region, pixelWidth, pixelHeight)
            var rendered = false
            try {
                val canvas = tile.canvas
                if (box != null) {
                    canvas.concat(viewportMatrix(region, box, attr("preserveAspectRatio")))
                } else {
                    canvas.translate(left, top)
                    if (objectContent) canvas.scale(bounds.width(), bounds.height())
                }
                drawChildren(contents, definition(node), SvgDrawing(canvas, viewport))
                rendered = true
                tile.bitmap
            } finally {
                if (!rendered) tile.bitmap.recycle()
            }
        }
        BitmapShader(bitmap, Shader.TileMode.REPEAT, Shader.TileMode.REPEAT).apply {
            val matrix = Matrix(transform)
            matrix.preTranslate(left, top)
            matrix.preScale(width / bitmap.width, height / bitmap.height)
            setLocalMatrix(matrix)
        }
    }

    private fun drawMarkers(drawing: SvgDrawing, shape: SvgGeometry, style: SvgStyle) {
        val common = style["marker"]
        val start = paintServer(style["marker-start"] ?: common)
        val mid = paintServer(style["marker-mid"] ?: common)
        val end = paintServer(style["marker-end"] ?: common)
        if (start == null && mid == null && end == null) return
        val canvas = drawing.canvas
        for (vertex in shape.markers) {
            val target = when (vertex.kind) {
                SvgMarkerKind.Start -> start
                SvgMarkerKind.Mid -> mid
                SvgMarkerKind.End -> end
            }?.takeIf { it.name == "marker" } ?: continue
            visit(target, active, Unit) {
                val markerStyle = definition(target)
                val stroke = if (target["markerUnits"] == "userSpaceOnUse") 1f
                else svgLength(style["stroke-width"], drawing.viewport.diagonal, 1f, fontSize(style))
                val width = svgLength(target["markerWidth"], drawing.viewport.width, 3f)
                val height = svgLength(target["markerHeight"], drawing.viewport.height, 3f)
                if (stroke <= 0f || width <= 0f || height <= 0f) return@visit
                val viewport = RectF(0f, 0f, width, height)
                val box = svgViewBox(target["viewBox"])
                val matrix = viewportMatrix(viewport, box, target["preserveAspectRatio"])
                val inner = innerViewport(viewport, box)
                val reference = floatArrayOf(svgLength(target["refX"], inner.width), svgLength(target["refY"], inner.height))
                matrix.mapPoints(reference)
                val angle = when (val orient = target["orient"]) {
                    "auto" -> vertex.angle
                    "auto-start-reverse" -> vertex.angle + if (vertex.kind == SvgMarkerKind.Start) 180f else 0f
                    else -> orient?.removeSuffix("deg")?.toFloatOrNull()?.takeIf(Float::isFinite) ?: 0f
                }
                canvas.saved {
                    canvas.translate(vertex.x, vertex.y)
                    canvas.rotate(angle)
                    canvas.scale(stroke, stroke)
                    canvas.translate(-reference[0], -reference[1])
                    if (markerStyle["overflow"] != "visible") canvas.clipRect(viewportClip(viewport, markerStyle))
                    canvas.concat(matrix)
                    drawChildren(target, markerStyle, SvgDrawing(canvas, inner))
                }
            }
        }
    }

    private inline fun withClip(canvas: Canvas, clip: SvgClip?, draw: () -> Unit) {
        when (clip) {
            null -> draw()
            is SvgClip.Outline -> canvas.saved { if (canvas.clipPath(clip.path)) draw() }
            is SvgClip.Coverage -> {
                val matrix = Matrix()
                val region = deviceLayerBounds(canvas, matrix, clip.bounds)
                if (region.isEmpty) return
                chargePixels(region.width().toInt(), region.height().toInt(), layers = 2)
                canvas.saved {
                    clipToDeviceBounds(canvas, matrix, region.left, region.top, region.right, region.bottom)
                    val source = canvas.saveLayer(null, null)
                    try {
                        draw()
                        // Composite the glyph alpha once, over the entire clipped group.
                        val mask = canvas.saveLayer(null, intersectPaint)
                        try {
                            clip.draw(canvas)
                        } finally {
                            canvas.restoreToCount(mask)
                        }
                    } finally {
                        canvas.restoreToCount(source)
                    }
                }
            }
        }
    }

    private fun clipReference(node: SvgNode, viewport: SvgViewport, bounds: RectF?): SvgClip {
        if (node["clipPathUnits"] != "objectBoundingBox") return clipGeometry(node, definition(node), viewport)
        if (bounds == null || bounds.isEmpty) return SvgClip.Outline(Path())
        return transformClip(clipGeometry(node, definition(node), SvgViewport(1f, 1f)), boundsMatrix(bounds))
    }

    private fun clipGeometry(node: SvgNode, style: SvgStyle, viewport: SvgViewport): SvgClip = visit<SvgClip>(node, linked, SvgClip.Outline(Path())) {
        if (style["display"] == "none") return@visit SvgClip.Outline(Path())
        val shape = svgShape(node, viewport, value = style::get)
        val geometry = when {
            shape != null -> SvgClip.Outline(when (style["visibility"]) {
                "hidden", "collapse" -> Path()
                else -> shape.path.apply { fillType = fillType(style["clip-rule"]) }
            })
            node.name == "text" -> clipText(text(node, style, viewport, forClip = true))
            node.name == "use" -> {
                val target = uri(node["href"]) ?: return@visit SvgClip.Outline(Path())
                val transform = Matrix().apply {
                    setTranslate(x(node, style, "x", viewport), y(node, style, "y", viewport))
                }
                transformClip(clipGeometry(target, styles.resolve(target, style), viewport), transform)
            }
            else -> clipChildren(node, style, viewport)
        }
        val nested = paintServer(style["clip-path"])?.takeIf { it.name == "clipPath" }
        val clipped = if (nested == null) geometry else intersectClips(geometry, clipReference(nested, viewport, geometry.bounds))
        val transform = style.transformValue(node)
        if (transform == null) clipped else transformClip(clipped, svgTransform(transform))
    }

    private fun clipChildren(node: SvgNode, style: SvgStyle, viewport: SvgViewport): SvgClip {
        val outline = Path()
        var coverage: MutableList<SvgClip.Coverage>? = null
        for (child in node.children) {
            if (child.name in nonDrawing) continue
            when (val geometry = clipGeometry(child, styles.resolve(child, style), viewport)) {
                is SvgClip.Outline -> outline.op(geometry.path, Path.Op.UNION)
                is SvgClip.Coverage -> {
                    val parts = coverage ?: ArrayList<SvgClip.Coverage>().also { coverage = it }
                    parts.add(geometry)
                }
            }
        }
        val parts = coverage ?: return SvgClip.Outline(outline)
        val bounds = outline.svgBounds()
        for (part in parts) bounds.union(part.bounds)
        return SvgClip.Coverage(bounds) { canvas ->
            if (!outline.isEmpty) canvas.drawPath(outline, clipPaint)
            for (part in parts) part.draw(canvas)
        }
    }

    private fun clipText(runs: List<SvgTextRun>): SvgClip {
        val outline = Path()
        for (run in runs) {
            run.path.fillType = fillType(run.style["clip-rule"])
            outline.op(run.path, Path.Op.UNION)
        }
        if (runs.none { it.positionedGlyphBounds != null || it.colorGlyphBounds != null }) return SvgClip.Outline(outline)
        return SvgClip.Coverage(textBounds(runs)) { canvas ->
            if (!outline.isEmpty) canvas.drawPath(outline, clipPaint)
            for (run in runs) {
                run.drawPositionedGlyphs(canvas, clipPaint)
                run.drawColorGlyphs(canvas, 255)
            }
        }
    }

    private fun transformClip(clip: SvgClip, transform: Matrix): SvgClip = when (clip) {
        is SvgClip.Outline -> clip.apply { path.transform(transform) }
        is SvgClip.Coverage -> SvgClip.Coverage(RectF(clip.bounds).apply { transform.mapRect(this) }) { canvas ->
            canvas.saved {
                canvas.concat(transform)
                clip.draw(canvas)
            }
        }
    }

    private fun intersectClips(geometry: SvgClip, clip: SvgClip): SvgClip {
        if (geometry is SvgClip.Outline && clip is SvgClip.Outline) {
            geometry.path.op(clip.path, Path.Op.INTERSECT)
            return geometry
        }
        val bounds = RectF(geometry.bounds)
        if (!bounds.intersect(clip.bounds)) return SvgClip.Outline(Path())
        return SvgClip.Coverage(bounds) { canvas ->
            withClip(canvas, clip) {
                when (geometry) {
                    is SvgClip.Outline -> canvas.drawPath(geometry.path, clipPaint)
                    is SvgClip.Coverage -> geometry.draw(canvas)
                }
            }
        }
    }

    private fun effectApplies(node: SvgNode, bounds: RectF, units: String, contentUnits: String): Boolean =
        !bounds.isEmpty || node[units] == "userSpaceOnUse" && node[contentUnits] != "objectBoundingBox"

    private fun drawEffects(
        drawing: SvgDrawing,
        bounds: RectF,
        mask: SvgNode?,
        filter: SvgNode?,
        drawSource: (SvgDrawing) -> Unit,
    ) {
        require(++budget.effectDepth <= 8) { "SVG effect nesting exceeds limits" }
        try {
            val region = filter?.let { effectRegion(it, bounds, drawing.viewport, "filterUnits") }
                ?: mask?.let { effectRegion(it, bounds, drawing.viewport, "maskUnits") } ?: return
            if (region.isEmpty) return
            if (filter == null) {
                val clip = RectF(drawing.canvas.clipBounds)
                if (!region.intersect(clip)) return
            }
            val source = surface(drawing.canvas, region)
            var result = source.bitmap
            try {
                drawSource(SvgDrawing(source.canvas, drawing.viewport))
                if (filter != null) {
                    val objectUnits = filter["primitiveUnits"] == "objectBoundingBox"
                    val primitiveX = if (objectUnits) bounds.width() else 1f
                    val primitiveY = if (objectUnits) bounds.height() else 1f
                    result = svgFilter(
                        filter, source.bitmap, source.scaleX * primitiveX, source.scaleY * primitiveY,
                        styleOf = ::definition,
                        budget = budget.filterWork,
                        primitiveOriginX = ((if (objectUnits) bounds.left else 0f) - region.left) * source.scaleX,
                        primitiveOriginY = ((if (objectUnits) bounds.top else 0f) - region.top) * source.scaleY,
                        relativeWidth = if (objectUnits) 1f else drawing.viewport.width,
                        relativeHeight = if (objectUnits) 1f else drawing.viewport.height,
                        imageFor = { node, pixels -> filterImage(node, pixels, source, drawing.viewport) },
                    )
                }
                if (mask != null) applyMask(result, region, mask, bounds, drawing.viewport)
                drawing.canvas.drawBitmap(result, null, region, bitmapPaint)
            } finally {
                if (result !== source.bitmap) result.recycle()
                source.bitmap.recycle()
            }
        } finally {
            budget.effectDepth--
        }
    }

    private fun filterDefinition(node: SvgNode): SvgNode {
        var target = uri(node["href"])?.takeIf { it.name == "filter" } ?: return node
        val attributes = LinkedHashMap(node.attributes)
        var children = node.children
        val visited = HashSet<SvgNode>().apply { add(node) }
        while (visited.add(target)) {
            require(visited.size <= SVG_MAX_REFERENCE_DEPTH) { "SVG filter inheritance exceeds limits" }
            for ((name, value) in target.attributes) attributes.putIfAbsent(name, value)
            if (children.isEmpty()) children = target.children
            target = uri(target["href"])?.takeIf { it.name == "filter" } ?: break
        }
        return SvgNode(node.name, attributes, children)
    }

    private fun effectRegion(node: SvgNode, bounds: RectF, viewport: SvgViewport, units: String): RectF {
        val user = node[units] == "userSpaceOnUse"
        val x = coordinate(node["x"] ?: "-10%", bounds.left, bounds.width(), viewport.width, user)
        val y = coordinate(node["y"] ?: "-10%", bounds.top, bounds.height(), viewport.height, user)
        return RectF(
            x, y,
            x + size(node["width"] ?: "120%", bounds.width(), viewport.width, user),
            y + size(node["height"] ?: "120%", bounds.height(), viewport.height, user),
        )
    }

    private fun applyMask(bitmap: Bitmap, region: RectF, node: SvgNode, bounds: RectF, viewport: SvgViewport) {
        visit(node, active, Unit) {
            val maskBitmap = allocate(bitmap.width, bitmap.height)
            val canvas = Canvas(maskBitmap)
            try {
                canvas.scale(bitmap.width / region.width(), bitmap.height / region.height())
                canvas.translate(-region.left, -region.top)
                canvas.clipRect(effectRegion(node, bounds, viewport, "maskUnits"))
                val objectUnits = node["maskContentUnits"] == "objectBoundingBox"
                if (objectUnits) canvas.concat(boundsMatrix(bounds))
                val style = definition(node)
                val maskOpacity = opacity(style["opacity"])
                drawChildren(node, style, SvgDrawing(canvas, if (objectUnits) SvgViewport(1f, 1f) else viewport))
                if (style["mask-type"] != "alpha" || maskOpacity < 1f) {
                    val row = IntArray(maskBitmap.width)
                    for (y in 0 until maskBitmap.height) {
                        maskBitmap.getPixels(row, 0, maskBitmap.width, 0, y, maskBitmap.width, 1)
                        for (x in row.indices) {
                            val color = row[x]
                            val luminance = if (style["mask-type"] == "alpha") 1f
                            else (0.2125f * Color.red(color) + 0.7154f * Color.green(color) + 0.0721f * Color.blue(color)) / 255f
                            row[x] = (Color.alpha(color) * luminance * maskOpacity).roundToInt() shl 24
                        }
                        maskBitmap.setPixels(row, 0, maskBitmap.width, 0, y, maskBitmap.width, 1)
                    }
                }
                Canvas(bitmap).drawBitmap(maskBitmap, 0f, 0f, Paint().apply { blendMode = BlendMode.DST_IN })
            } finally {
                maskBitmap.recycle()
            }
        }
    }

    private fun drawImage(node: SvgNode, style: SvgStyle, drawing: SvgDrawing) {
        val rect = viewport(node, style, drawing.viewport)
        if (rect.isEmpty) return
        val href = node["href"] ?: return
        drawEmbedded(href, rect, node["preserveAspectRatio"], drawing.canvas)
    }

    private fun filterImage(node: SvgNode, rect: Rect, source: Surface, viewport: SvgViewport): Bitmap? {
        val href = node["href"] ?: return null
        val target = uri(href)
        if (target == null && !href.startsWith("data:image/")) return null
        val bitmap = allocate(source.bitmap.width, source.bitmap.height)
        var drawn = false
        try {
            val canvas = Canvas(bitmap)
            canvas.clipRect(rect)
            if (target != null) {
                val matrix = Matrix()
                readMatrix(source.canvas, matrix)
                canvas.concat(matrix)
                draw(target, SvgDrawing(canvas, viewport), null)
            } else {
                drawEmbedded(href, RectF(rect), node["preserveAspectRatio"], canvas)
            }
            drawn = true
            return bitmap
        } finally {
            if (!drawn) bitmap.recycle()
        }
    }

    private fun drawEmbedded(href: String, rect: RectF, preserve: String?, canvas: Canvas) {
        if (rect.isEmpty) return
        val prefix = href.substringBefore(',', "")
        val mime = prefix.substringAfter("data:", "").substringBefore(';')
        if (mime == "image/svg+xml") {
            if (imageDepth >= 8) return
            val payload = imageBytes(href, prefix) ?: return
            val nestedInput = if (document.input == SvgInput.Static) SvgInput.Static else SvgInput.ReadmeIcon
            val document = parseSvg(payload, nestedInput)
            val nativeBox = svgViewBox(document.root["viewBox"])
            val width = svgLength(document.root["width"], rect.width(), nativeBox?.width() ?: rect.width())
            val height = svgLength(document.root["height"], rect.height(), nativeBox?.height() ?: rect.height())
            if (width <= 0f || height <= 0f) return
            val renderer = SvgRenderer(document, rasterSide, maxBytes, budget, imageDepth + 1)
            try {
                canvas.saved {
                    canvas.clipRect(rect)
                    canvas.concat(viewportMatrix(rect, RectF(0f, 0f, width, height), preserve))
                    renderer.drawRoot(canvas, SvgViewport(width, height))
                }
            } finally {
                renderer.close()
            }
        } else if (mime in rasterTypes) {
            val bitmap = embeddedImage(href, prefix, mime) ?: return
            val box = RectF(0f, 0f, bitmap.width.toFloat(), bitmap.height.toFloat())
            canvas.saved {
                canvas.clipRect(rect)
                canvas.concat(viewportMatrix(rect, box, preserve))
                canvas.drawBitmap(bitmap, null, box, bitmapPaint)
            }
        }
    }

    private fun imageBytes(href: String, prefix: String): ByteArray? {
        if (href.length > maxBytes.toLong() * 4 || !href.startsWith("data:image/")) return null
        val body = href.substringAfter(',')
        val bytes = if (prefix.endsWith(";base64", ignoreCase = true)) Base64.decode(body, Base64.DEFAULT)
        else Uri.decode(body).encodeToByteArray()
        return bytes.takeIf { it.size <= maxBytes }
    }

    private fun embeddedImage(href: String, prefix: String, type: String): Bitmap? {
        if (href in loadedImages) return loadedImages[href]
        val payload = imageBytes(href, prefix) ?: return null
        val bounds = BitmapFactory.Options().apply { inJustDecodeBounds = true }
        BitmapFactory.decodeByteArray(payload, 0, payload.size, bounds)
        if (bounds.outMimeType != type || bounds.outWidth <= 0 || bounds.outHeight <= 0) return null
        var sample = 1
        while (maxOf(bounds.outWidth, bounds.outHeight) / sample > rasterSide) sample *= 2
        chargePixels(ceil(bounds.outWidth.toDouble() / sample).toInt(), ceil(bounds.outHeight.toDouble() / sample).toInt())
        return BitmapFactory.decodeByteArray(payload, 0, payload.size, BitmapFactory.Options().apply {
            inSampleSize = sample
            inPreferredConfig = Bitmap.Config.ARGB_8888
        }).also { loadedImages[href] = it }
    }

    private fun viewport(node: SvgNode, style: SvgStyle, relative: SvgViewport): RectF {
        val left = x(node, style, "x", relative)
        val top = y(node, style, "y", relative)
        val defaultWidth = if (node.name == "image") 0f else relative.width
        val defaultHeight = if (node.name == "image") 0f else relative.height
        val width = x(node, style, "width", relative, defaultWidth)
        val height = y(node, style, "height", relative, defaultHeight)
        return RectF(left, top, left + width, top + height)
    }

    private fun useViewport(node: SvgNode, style: SvgStyle, target: SvgNode, relative: SvgViewport): RectF? {
        if (target.name != "svg" && target.name != "symbol") return null
        val width = x(node, style, "width", relative, svgLength(target["width"], relative.width, relative.width))
        val height = y(node, style, "height", relative, svgLength(target["height"], relative.height, relative.height))
        return RectF(0f, 0f, width, height)
    }

    private fun x(node: SvgNode, style: SvgStyle, key: String, viewport: SvgViewport, default: Float = 0f): Float =
        svgLength(style[key] ?: node[key], viewport.width, default, fontSize(style))

    private fun y(node: SvgNode, style: SvgStyle, key: String, viewport: SvgViewport, default: Float = 0f): Float =
        svgLength(style[key] ?: node[key], viewport.height, default, fontSize(style))

    private class Surface(val bitmap: Bitmap, val canvas: Canvas, val scaleX: Float, val scaleY: Float)

    private data class PatternTileKey(
        val node: SvgNode,
        val region: RectF,
        val viewport: SvgViewport,
        val pixelWidth: Int,
        val pixelHeight: Int,
        val contentWidth: Float,
        val contentHeight: Float,
    )

    private fun surface(target: Canvas, region: RectF): Surface {
        val (width, height) = surfaceSize(target, region)
        return surface(region, width, height)
    }

    private fun surfaceSize(target: Canvas, region: RectF, extraTransform: Matrix? = null): Pair<Int, Int> {
        require(!region.isEmpty && region.width().isFinite() && region.height().isFinite())
        val transform = Matrix()
        readMatrix(target, transform)
        if (extraTransform != null) transform.preConcat(extraTransform)
        val axes = floatArrayOf(region.width(), 0f, 0f, region.height())
        transform.mapVectors(axes)
        val desiredWidth = hypot(axes[0].toDouble(), axes[1].toDouble())
        val desiredHeight = hypot(axes[2].toDouble(), axes[3].toDouble())
        require(desiredWidth.isFinite() && desiredHeight.isFinite())
        val reduction = minOf(1.0, rasterSide / maxOf(desiredWidth, desiredHeight))
        val width = ceil(desiredWidth * reduction).toInt().coerceIn(1, rasterSide)
        val height = ceil(desiredHeight * reduction).toInt().coerceIn(1, rasterSide)
        return width to height
    }

    private fun surface(region: RectF, width: Int, height: Int): Surface {
        val bitmap = allocate(width, height)
        val scaleX = width / region.width()
        val scaleY = height / region.height()
        val canvas = Canvas(bitmap)
        canvas.scale(scaleX, scaleY)
        canvas.translate(-region.left, -region.top)
        return Surface(bitmap, canvas, scaleX, scaleY)
    }

    private fun allocate(width: Int, height: Int): Bitmap {
        chargePixels(width, height)
        return Bitmap.createBitmap(width, height, Bitmap.Config.ARGB_8888)
    }

    private fun saveOpacityLayer(canvas: Canvas, alpha: Float, paintedBounds: RectF?): Int {
        val matrix = Matrix()
        val clip = deviceLayerBounds(canvas, matrix, paintedBounds)
        chargePixels(clip.width().toInt(), clip.height().toInt())
        val count = canvas.save()
        clipToDeviceBounds(canvas, matrix, clip.left, clip.top, clip.right, clip.bottom)
        if (!clip.isEmpty) canvas.saveLayerAlpha(null, (alpha * 255).roundToInt())
        return count
    }

    private fun deviceLayerBounds(canvas: Canvas, matrix: Matrix, paintedBounds: RectF?): RectF {
        readMatrix(canvas, matrix)
        val clip = RectF(canvas.clipBounds)
        matrix.mapRect(clip)
        if (paintedBounds != null) {
            val deviceBounds = RectF(paintedBounds)
            matrix.mapRect(deviceBounds)
            // Include the antialiased pixels next to the outline.
            deviceBounds.inset(-1f, -1f)
            if (!clip.intersect(deviceBounds)) clip.setEmpty()
        }
        if (!clip.intersect(0f, 0f, canvas.width.toFloat(), canvas.height.toFloat())) clip.setEmpty()
        clip.set(floor(clip.left), floor(clip.top), ceil(clip.right), ceil(clip.bottom))
        return clip
    }

    private fun chargePixels(width: Int, height: Int, layers: Int = 1) {
        budget.remainingPixels -= width.toLong() * height * layers
        require(budget.remainingPixels >= 0) { "SVG intermediate bitmap budget exceeded" }
    }
}

private val nonDrawing = setOf(
    "#text", "defs", "title", "desc", "metadata", "style", "linearGradient", "radialGradient", "stop", "symbol",
    "clipPath", "mask", "filter", "pattern", "marker", "view", "solidColor",
)
private val referencedTextElements = setOf("text", "tspan", "textPath", "a")
private val rasterTypes = setOf("image/png", "image/jpeg", "image/gif", "image/webp")
private val markerProperties = listOf("marker-start", "marker-mid", "marker-end")
private val coordinateSeparator = Regex("[\\s,]+")
private val svgRectClip = Regex("rect\\(([^()]*)\\)", RegexOption.IGNORE_CASE)

private fun viewportClip(viewport: RectF, style: SvgStyle): RectF {
    val clip = style["clip"]?.let(svgRectClip::matchEntire) ?: return viewport
    val edges = clip.groupValues[1].trim().split(coordinateSeparator)
    if (edges.size != 4) return viewport
    val size = fontSize(style)
    return RectF(
        viewport.left + svgLength(edges[3], viewport.width(), fontSize = size),
        viewport.top + svgLength(edges[0], viewport.height(), fontSize = size),
        viewport.right - svgLength(edges[1], viewport.width(), fontSize = size),
        viewport.bottom - svgLength(edges[2], viewport.height(), fontSize = size),
    )
}

@Suppress("DEPRECATION") // SVG rendering always targets a software bitmap.
private fun drawUnscaledStroke(canvas: Canvas, path: Path, paint: Paint) {
    val matrix = Matrix()
    readMatrix(canvas, matrix)
    val transformed = Path()
    path.transform(matrix, transformed)
    val shader = paint.shader
    val shaderMatrix = shader?.let { Matrix().also(it::getLocalMatrix) }
    if (shaderMatrix != null) {
        val transformedShader = Matrix(shaderMatrix)
        transformedShader.postConcat(matrix)
        shader.setLocalMatrix(transformedShader)
    }
    try {
        canvas.saved {
            canvas.setMatrix(null)
            canvas.drawPath(transformed, paint)
        }
    } finally {
        if (shaderMatrix != null) shader.setLocalMatrix(shaderMatrix)
    }
}

@Suppress("DEPRECATION") // SVG rendering always targets a software bitmap.
private fun clipToDeviceBounds(canvas: Canvas, matrix: Matrix, left: Float, top: Float, right: Float, bottom: Float) {
    canvas.setMatrix(null)
    canvas.clipRect(left, top, right, bottom)
    canvas.setMatrix(matrix)
}

private fun strokeWidth(style: SvgStyle, viewport: SvgViewport): Float =
    svgLength(style["stroke-width"], viewport.diagonal, 1f, fontSize(style))

private fun strokeMiter(style: SvgStyle): Float = svgLength(style["stroke-miterlimit"], 1f, 4f).coerceAtLeast(1f)


private inline fun Canvas.saved(block: () -> Unit) {
    val count = save()
    try {
        block()
    } finally {
        restoreToCount(count)
    }
}

private fun Path.svgBounds(): RectF = RectF().also { svgBounds(it) }

@Suppress("DEPRECATION") // This overload is available on all supported Android releases.
private fun Path.svgBounds(result: RectF) = computeBounds(result, true)

private fun SvgStyle.transformValue(node: SvgNode): String? = (get("transform") ?: node["transform"]).takeUnless { it == "none" }

@Suppress("DEPRECATION") // All renderer canvases have a software bitmap target.
private fun readMatrix(canvas: Canvas, matrix: Matrix) = canvas.getMatrix(matrix)
private fun fontSize(style: SvgStyle): Float = svgLength(style["font-size"], 16f, 16f)
private fun opacity(value: String?): Float = svgLength(value, 1f, 1f).coerceIn(0f, 1f)
private fun withAlpha(color: Int, alpha: Float): Int = (color and 0x00ffffff) or ((Color.alpha(color) * alpha).roundToInt() shl 24)
private fun fillType(value: String?): Path.FillType = if (value == "evenodd") Path.FillType.EVEN_ODD else Path.FillType.WINDING

private fun size(value: String?, extent: Float, viewport: Float, userSpace: Boolean): Float =
    if (userSpace) svgLength(value, viewport) else svgLength(value, 1f) * extent

private fun coordinate(value: String?, origin: Float, extent: Float, viewport: Float, userSpace: Boolean): Float =
    if (userSpace) svgLength(value, viewport) else origin + svgLength(value, 1f) * extent

private fun boundsMatrix(bounds: RectF): Matrix = Matrix().apply {
    setScale(bounds.width(), bounds.height())
    postTranslate(bounds.left, bounds.top)
}

private fun innerViewport(rect: RectF, box: RectF?): SvgViewport =
    SvgViewport(box?.width() ?: rect.width(), box?.height() ?: rect.height())

private fun viewportMatrix(rect: RectF, box: RectF?, preserve: String?): Matrix = Matrix().apply {
    if (box == null) {
        setTranslate(rect.left, rect.top)
        return@apply
    }
    val tokens = preserve?.trim()?.split(coordinateSeparator)?.filterNot { it == "defer" }.orEmpty()
    val align = tokens.firstOrNull() ?: "xMidYMid"
    val sx = rect.width() / box.width()
    val sy = rect.height() / box.height()
    if (align == "none") {
        setScale(sx, sy)
        postTranslate(rect.left - box.left * sx, rect.top - box.top * sy)
        return@apply
    }
    val scale = if (tokens.getOrNull(1) == "slice") maxOf(sx, sy) else minOf(sx, sy)
    val x = when {
        align.startsWith("xMin") -> 0f
        align.startsWith("xMax") -> 1f
        else -> 0.5f
    }
    val y = when {
        align.endsWith("YMin") -> 0f
        align.endsWith("YMax") -> 1f
        else -> 0.5f
    }
    setScale(scale, scale)
    postTranslate(rect.left + (rect.width() - box.width() * scale) * x - box.left * scale,
        rect.top + (rect.height() - box.height() * scale) * y - box.top * scale)
}
