package me.weishu.kernelsu.ui.component.svg

import android.graphics.Bitmap
import android.graphics.Rect
import kotlin.math.PI
import kotlin.math.abs
import kotlin.math.ceil
import kotlin.math.cos
import kotlin.math.exp
import kotlin.math.floor
import kotlin.math.max
import kotlin.math.min
import kotlin.math.pow
import kotlin.math.roundToInt
import kotlin.math.sin
import kotlin.math.sqrt

// The optional image resolver returns an owned, already placed filter-surface bitmap.
internal fun svgFilter(
    node: SvgNode,
    source: Bitmap,
    unitX: Float,
    unitY: Float,
    styleOf: (SvgNode) -> SvgStyle,
    budget: SvgFilterBudget,
    primitiveOriginX: Float = 0f,
    primitiveOriginY: Float = 0f,
    relativeWidth: Float = if (unitX > 0f) source.width / unitX else 0f,
    relativeHeight: Float = if (unitY > 0f) source.height / unitY else 0f,
    imageFor: ((SvgNode, Rect) -> Bitmap?)? = null,
): Bitmap = FilterGraph(
    source, unitX.toDouble(), unitY.toDouble(),
    primitiveOriginX.toDouble(), primitiveOriginY.toDouble(), relativeWidth, relativeHeight,
    styleOf, imageFor, budget = budget,
).render(node)

private const val MAX_FILTER_STEPS = 128
private const val MAX_MERGE_INPUTS = 128
private const val MAX_FILTER_PIXELS = 4_194_304L
private const val MAX_FILTER_SAMPLES = 16_777_216L
private const val MAX_FILTER_WORK = 96_000_000L
private const val CHANNEL_MAX = 65535
private const val RED = 32
private const val GREEN = 16
private const val BLUE = 0
private const val ALPHA = 48
private const val GRAPHIC = 0
private const val SOURCE_ALPHA = 1
private const val TRANSPARENT = 2
private const val FIRST_PRIMITIVE = 3

internal class SvgFilterBudget(amount: Long = MAX_FILTER_WORK) {
    private var remaining = amount

    init {
        require(amount >= 0) { "Negative SVG filter work budget" }
    }

    fun charge(amount: Long) {
        require(amount >= 0 && amount <= remaining) { "SVG filter work limit exceeded" }
        remaining -= amount
    }
}

private class FilterGraph(
    private val source: Bitmap,
    private val unitX: Double,
    private val unitY: Double,
    private val originX: Double,
    private val originY: Double,
    private val relativeWidth: Float,
    private val relativeHeight: Float,
    private val styleOf: (SvgNode) -> SvgStyle,
    private val imageFor: ((SvgNode, Rect) -> Bitmap?)?,
    private val budget: SvgFilterBudget,
) {
    private val surface = FilterRect(0, 0, source.width, source.height)
    private var samples = MAX_FILTER_SAMPLES
    private var sourceGraphic: FilterPlane? = null

    fun render(filter: SvgNode): Bitmap {
        val steps = compile(filter)
        if (steps.isEmpty()) return source
        require(surface.width.toLong() * surface.height <= MAX_FILTER_PIXELS) { "SVG filter surface is too large" }
        require(unitX.isFinite() && unitY.isFinite() && unitX >= 0 && unitY >= 0)
        require(originX.isFinite() && originY.isFinite())

        // Resolve names once, then walk backward to avoid computing unused branches.
        val uses = IntArray(steps.size + FIRST_PRIMITIVE)
        uses[uses.lastIndex] = 1
        for (i in steps.indices.reversed()) {
            if (uses[i + FIRST_PRIMITIVE] != 0) {
                for (input in steps[i].inputs) uses[input]++
            }
        }
        val results = arrayOfNulls<FilterPlane>(uses.size)
        results[GRAPHIC] = FilterPlane(surface, sourceGraphic = true, srgb = true)
        for ((index, step) in steps.withIndex()) {
            val result = index + FIRST_PRIMITIVE
            if (uses[result] == 0) continue
            val inputs = step.inputs.map { input ->
                results[input] ?: when (input) {
                    SOURCE_ALPHA -> readBitmap(source, surface, alphaOnly = true).also { results[input] = it }
                    TRANSPARENT -> FilterPlane(surface).also { results[input] = it }
                    else -> error("Unresolved SVG filter input")
                }
            }
            results[result] = apply(step.node, inputs)
            for (input in step.inputs) {
                if (--uses[input] == 0) results[input] = null
            }
        }
        return bitmap(checkNotNull(results.last()))
    }

    private fun compile(filter: SvgNode): List<FilterStep> {
        val steps = ArrayList<FilterStep>()
        val names = HashMap<String, Int>()
        for (node in filter.children) {
            val arity = when (node.name) {
                "feFlood", "feImage", "feTurbulence" -> 0
                "feGaussianBlur", "feOffset", "feDropShadow", "feColorMatrix", "feComponentTransfer",
                "feMorphology", "feTile", "feConvolveMatrix", "feDiffuseLighting", "feSpecularLighting" -> 1
                "feBlend", "feComposite", "feDisplacementMap" -> 2
                "feMerge" -> -1
                else -> continue
            }
            require(steps.size < MAX_FILTER_STEPS) { "Too many SVG filter primitives" }
            val index = steps.size + FIRST_PRIMITIVE
            fun input(value: String?): Int = when (val name = value?.trim()) {
                null, "" -> if (index == FIRST_PRIMITIVE) GRAPHIC else index - 1
                "SourceGraphic" -> GRAPHIC
                "SourceAlpha" -> SOURCE_ALPHA
                "BackgroundImage", "BackgroundAlpha", "FillPaint", "StrokePaint" -> TRANSPARENT
                else -> requireNotNull(names[name]) { "Invalid SVG filter input: $name" }
            }
            val inputs = if (arity < 0) {
                val layers = node.children.filter { it.name == "feMergeNode" }
                require(layers.size <= MAX_MERGE_INPUTS) { "Too many SVG filter merge inputs" }
                IntArray(layers.size) { input(layers[it]["in"]) }
            } else {
                IntArray(arity) { input(node[if (it == 0) "in" else "in2"]) }
            }
            steps.add(FilterStep(node, inputs))
            node["result"]?.trim()?.takeIf(String::isNotEmpty)?.let { names[it] = index }
        }
        return steps
    }

    private fun apply(node: SvgNode, inputs: List<FilterPlane>): FilterPlane {
        val base = if (inputs.isEmpty() || node.name == "feTile") surface else {
            inputs.fold(FilterRect.EMPTY) { union, input -> union.union(input.extent) }
        }
        val style = styleOf(node)
        val region = region(node, base, style)
        if (region.isEmpty) return FilterPlane(region)
        val srgb = style["color-interpolation-filters"].equals("sRGB", ignoreCase = true)
        fun first() = inputs[0].inRegion(region)
        fun second() = inputs[1].inRegion(region)
        return when (node.name) {
            "feFlood" -> FilterPlane(region, solid = flood(style, srgb), srgb = srgb)
            "feImage" -> image(node, region)
            "feTurbulence" -> turbulence(node, region, srgb)
            "feGaussianBlur" -> blur(node, first(), srgb)
            "feOffset" -> offset(inputs[0], region, number(node, "dx") * unitX, number(node, "dy") * unitY)
            "feDropShadow" -> dropShadow(node, first(), style, srgb)
            "feMerge" -> merge(inputs, region, srgb)
            "feColorMatrix" -> colorMatrix(node, first(), srgb)
            "feComponentTransfer" -> componentTransfer(node, first(), srgb)
            "feBlend" -> blend(node, first(), second(), srgb)
            "feComposite" -> composite(node, first(), second(), srgb)
            "feMorphology" -> morphology(node, first(), srgb)
            "feDisplacementMap" -> displacement(node, first(), second(), srgb)
            "feTile" -> tile(inputs[0], region)
            "feConvolveMatrix" -> convolve(node, first(), srgb)
            "feDiffuseLighting", "feSpecularLighting" -> lighting(node, first(), style, srgb)
            else -> error("Unrecognized SVG filter primitive")
        }
    }

    private fun region(node: SvgNode, base: FilterRect, style: SvgStyle): FilterRect {
        val x = node["x"]
        val y = node["y"]
        val width = node["width"]
        val height = node["height"]
        if (x == null && y == null && width == null && height == null) return base
        val fontSize = svgLength(style["font-size"], 16f, 16f)
        val left = if (x == null) base.left.toDouble() else originX + svgLength(x, relativeWidth, fontSize = fontSize) * unitX
        val top = if (y == null) base.top.toDouble() else originY + svgLength(y, relativeHeight, fontSize = fontSize) * unitY
        val w = if (width == null) base.width.toDouble() else svgLength(width, relativeWidth, fontSize = fontSize) * unitX
        val h = if (height == null) base.height.toDouble() else svgLength(height, relativeHeight, fontSize = fontSize) * unitY
        require(w >= 0 && h >= 0) { "Negative SVG filter primitive subregion" }
        if (w == 0.0 || h == 0.0) return FilterRect.EMPTY
        return FilterRect(
            floor(left).toInt().coerceIn(0, surface.right),
            floor(top).toInt().coerceIn(0, surface.bottom),
            ceil(left + w).toInt().coerceIn(0, surface.right),
            ceil(top + h).toInt().coerceIn(0, surface.bottom),
        )
    }

    private fun allocate(count: Int): LongArray {
        samples -= count
        require(samples >= 0) { "SVG filter sample limit exceeded" }
        return LongArray(count)
    }

    private inline fun raster(
        region: FilterRect,
        srgb: Boolean,
        workPerPixel: Int = 1,
        pixel: (Int, Int) -> Long,
    ): FilterPlane {
        budget.charge(region.area.toLong() * workPerPixel)
        val data = allocate(region.area)
        var index = 0
        for (y in region.top until region.bottom) {
            for (x in region.left until region.right) data[index++] = pixel(x, y)
        }
        return FilterPlane(region, data = data, srgb = srgb)
    }

    private fun readBitmap(bitmap: Bitmap, region: FilterRect, alphaOnly: Boolean = false): FilterPlane {
        val row = IntArray(region.width)
        var currentY = -1
        return raster(region, srgb = !alphaOnly) { x, y ->
            if (y != currentY) {
                bitmap.getPixels(row, 0, row.size, region.left, y, region.width, 1)
                currentY = y
            }
            val pixel = row[x - region.left]
            if (alphaOnly) (pixel ushr 24).toLong() * 257 shl ALPHA else fromArgb(pixel)
        }
    }

    private fun materialize(input: FilterPlane): FilterPlane {
        if (!input.sourceGraphic) return input
        val graphic = sourceGraphic ?: readBitmap(source, surface).also { sourceGraphic = it }
        return graphic.inRegion(input.visible).inRegion(input.extent)
    }

    private fun bitmap(image: FilterPlane): Bitmap {
        if (image.sourceGraphic && image.visible == surface) return source
        val input = if (image.isTransparent) image else materialize(image)
        val region = input.visible
        if (!input.isTransparent) budget.charge(region.area.toLong())
        val result = Bitmap.createBitmap(source.width, source.height, Bitmap.Config.ARGB_8888)
        result.density = source.density
        if (input.isTransparent) return result
        var complete = false
        try {
            val row = IntArray(region.width)
            if (input.data == null) row.fill(toArgb(input.solid, input.srgb))
            for (y in region.top until region.bottom) {
                if (input.data != null) {
                    for (x in row.indices) row[x] = toArgb(input.pixel(region.left + x, y), input.srgb)
                }
                result.setPixels(row, 0, row.size, region.left, y, region.width, 1)
            }
            complete = true
        } finally {
            if (!complete) result.recycle()
        }
        return result
    }

    private fun image(node: SvgNode, region: FilterRect): FilterPlane {
        val bitmap = imageFor?.invoke(node, Rect(region.left, region.top, region.right, region.bottom))
            ?: return FilterPlane(region)
        try {
            require(bitmap.width == surface.width && bitmap.height == surface.height)
            if (bitmap === source) return FilterPlane(region, sourceGraphic = true, srgb = true)
            return readBitmap(bitmap, region)
        } finally {
            if (bitmap !== source) bitmap.recycle()
        }
    }

    private fun flood(style: SvgStyle, srgb: Boolean): Long {
        val currentColor = svgColor(style["color"]) ?: 0xff000000.toInt()
        val color = svgColor(style["flood-color"], currentColor) ?: 0xff000000.toInt()
        val opacity = svgLength(style["flood-opacity"], 1f, 1f).toDouble().coerceIn(0.0, 1.0)
        return scalePixel(convertColor(fromArgb(color), fromSrgb = true, toSrgb = srgb), opacity)
    }

    private fun offset(input: FilterPlane, region: FilterRect, dx: Double, dy: Double): FilterPlane {
        if (dx == 0.0 && dy == 0.0) return input.inRegion(region)
        val visible = input.visible
        if (input.isTransparent || visible.right + dx <= region.left || visible.left + dx >= region.right ||
            visible.bottom + dy <= region.top || visible.top + dy >= region.bottom
        ) {
            return FilterPlane(region, srgb = input.srgb)
        }
        val source = materialize(input)
        // Overlap bounds the offsets by the surface dimensions before narrowing to Int.
        val ix = dx.toInt()
        val iy = dy.toInt()
        if (dx == ix.toDouble() && dy == iy.toDouble()) {
            return raster(region, source.srgb) { x, y -> source.pixel(x - ix, y - iy) }
        }
        return raster(region, source.srgb, workPerPixel = 4) { x, y -> source.sample(x - dx, y - dy) }
    }

    private fun blur(node: SvgNode, input: FilterPlane, srgb: Boolean): FilterPlane {
        val (x, y) = pair(node, "stdDeviation", if (node.name == "feDropShadow") 2.0 else 0.0)
        require(x >= 0 && y >= 0) { "Negative SVG blur deviation" }
        return blur(input, x * unitX, y * unitY, srgb, edgeMode(node, Edge.NONE))
    }

    private fun blur(input: FilterPlane, sx: Double, sy: Double, srgb: Boolean, edge: Edge): FilterPlane {
        if (input.isTransparent || sx == 0.0 && sy == 0.0) return input
        var current = materialize(input)
        if (sx > 0) current = blurAxis(current, sx, srgb, horizontal = true, edge)
        if (sy > 0) current = blurAxis(current, sy, srgb, horizontal = false, edge)
        return current
    }

    private fun blurAxis(input: FilterPlane, sigma: Double, srgb: Boolean, horizontal: Boolean, edge: Edge): FilterPlane {
        val region = input.extent
        val length = if (horizontal) region.width else region.height
        val lines = if (horizontal) region.height else region.width
        val stride = if (horizontal) 1 else region.width
        fun sample(position: Int, line: Int): Long {
            val p = when (edge) {
                Edge.NONE -> if (position in 0 until length) position else return 0L
                Edge.DUPLICATE -> position.coerceIn(0, length - 1)
                Edge.WRAP -> Math.floorMod(position, length)
            }
            return if (horizontal) input.pixel(region.left + p, region.top + line, srgb)
            else input.pixel(region.left + line, region.top + p, srgb)
        }
        val data = allocate(region.area)
        if (sigma < 2.0) {
            val radius = ceil(3.0 * sigma).toInt()
            val kernel = DoubleArray(radius * 2 + 1) {
                val distance = (it - radius) / sigma
                exp(-0.5 * distance * distance)
            }
            val sum = kernel.sum()
            for (i in kernel.indices) kernel[i] /= sum
            budget.charge(region.area.toLong() * kernel.size)
            for (line in 0 until lines) {
                val start = if (horizontal) line * region.width else line
                for (p in 0 until length) {
                    var a = 0.0
                    var r = 0.0
                    var g = 0.0
                    var b = 0.0
                    for (i in kernel.indices) {
                        val color = sample(p + i - radius, line)
                        val weight = kernel[i]
                        a += channel(color, ALPHA) * weight
                        r += channel(color, RED) * weight
                        g += channel(color, GREEN) * weight
                        b += channel(color, BLUE) * weight
                    }
                    data[start + p * stride] = packed(a.roundToInt(), r.roundToInt(), g.roundToInt(), b.roundToInt())
                }
            }
        } else {
            // SVG 1.1's three-box approximation. Keep the off-surface tails until the last pass.
            val d = floor(sigma * 1.8799712059732503 + 0.5).toLong()
            require(d < MAX_FILTER_WORK / 4) { "SVG blur deviation is too large" }
            val size = d.toInt()
            val wide = size % 2 == 0
            val left = intArrayOf(size / 2, (size - 1) / 2, size / 2)
            val lengths = intArrayOf(size, size, if (wide) size + 1 else size)
            val origin = left.sum()
            val padded = length + lengths.sum() - lengths.size
            budget.charge(4L * lines * padded)
            val lineA = allocate(padded)
            val lineB = allocate(padded - size + 1)
            for (line in 0 until lines) {
                for (p in 0 until padded) lineA[p] = sample(p - origin, line)
                box(lineA, lineB, padded, lengths[0], 0, 1)
                box(lineB, lineA, padded - lengths[0] + 1, lengths[1], 0, 1)
                box(lineA, data, length + lengths[2] - 1, lengths[2], if (horizontal) line * region.width else line, stride)
            }
        }
        return FilterPlane(region, data = data, srgb = srgb)
    }

    private fun dropShadow(node: SvgNode, input: FilterPlane, style: SvgStyle, srgb: Boolean): FilterPlane {
        val color = flood(style, srgb)
        if (color == 0L || input.isTransparent) return input
        val dx = number(node, "dx", 2.0) * unitX
        val dy = number(node, "dy", 2.0) * unitY
        if (abs(dx) >= input.extent.width || abs(dy) >= input.extent.height) return input
        val first = materialize(input)
        val alpha = raster(input.extent, srgb) { x, y -> first.pixel(x, y) and (CHANNEL_MAX.toLong() shl ALPHA) }
        val shifted = offset(blur(node, alpha, srgb), input.extent, dx, dy)
        return raster(input.extent, srgb) { x, y ->
            val shadow = scalePixel(color, normalized(shifted.pixel(x, y), ALPHA))
            over(first.pixel(x, y, srgb), shadow)
        }
    }

    private fun merge(inputs: List<FilterPlane>, region: FilterRect, srgb: Boolean): FilterPlane {
        if (inputs.isEmpty()) return FilterPlane(region)
        if (inputs.size == 1) return inputs[0].inRegion(region)
        val layers = inputs.map { materialize(it.inRegion(region)) }
        budget.charge(region.area.toLong() * (layers.size - 1))
        return raster(region, srgb) { x, y ->
            var color = 0L
            for (layer in layers) color = over(layer.pixel(x, y, srgb), color)
            color
        }
    }

    private fun colorMatrix(node: SvgNode, input: FilterPlane, srgb: Boolean): FilterPlane {
        val matrix = colorCoefficients(node) ?: return input
        val real = materialize(input)
        return raster(input.extent, srgb) { x, y ->
            val pixel = real.pixel(x, y, srgb)
            val a = normalized(pixel, ALPHA)
            val r = straight(pixel, RED)
            val g = straight(pixel, GREEN)
            val b = straight(pixel, BLUE)
            premultiply(matrixRow(matrix, 15, r, g, b, a),
                matrixRow(matrix, 0, r, g, b, a), matrixRow(matrix, 5, r, g, b, a), matrixRow(matrix, 10, r, g, b, a))
        }
    }

    private fun componentTransfer(node: SvgNode, input: FilterPlane, srgb: Boolean): FilterPlane {
        fun function(name: String) = node.children.lastOrNull { it.name == name }?.let(::transferFunction)
        val red = function("feFuncR")
        val green = function("feFuncG")
        val blue = function("feFuncB")
        val alpha = function("feFuncA")
        if (red == null && green == null && blue == null && alpha == null) return input
        val real = materialize(input)
        return raster(input.extent, srgb) { x, y ->
            val pixel = real.pixel(x, y, srgb)
            val a = normalized(pixel, ALPHA)
            val r = straight(pixel, RED)
            val g = straight(pixel, GREEN)
            val b = straight(pixel, BLUE)
            premultiply(alpha?.invoke(a) ?: a, red?.invoke(r) ?: r, green?.invoke(g) ?: g, blue?.invoke(b) ?: b)
        }
    }

    private fun blend(node: SvgNode, first: FilterPlane, second: FilterPlane, srgb: Boolean): FilterPlane {
        val mode = node["mode"] ?: "normal"
        if (mode == "normal") return over(first, second, srgb)
        require(mode == "multiply" || mode == "screen" || mode == "darken" || mode == "lighten") { "Invalid SVG blend mode" }
        val a = materialize(first)
        val b = materialize(second)
        return raster(first.extent, srgb) { x, y ->
            val p = a.pixel(x, y, srgb)
            val q = b.pixel(x, y, srgb)
            val pa = normalized(p, ALPHA)
            val qa = normalized(q, ALPHA)
            val alpha = pa + qa - pa * qa
            packNormalized(alpha, blendChannel(mode, p, q, RED, pa, qa),
                blendChannel(mode, p, q, GREEN, pa, qa), blendChannel(mode, p, q, BLUE, pa, qa))
        }
    }

    private fun over(first: FilterPlane, second: FilterPlane, srgb: Boolean): FilterPlane {
        if (first.isTransparent) return second
        if (second.isTransparent) return first
        val a = materialize(first)
        val b = materialize(second)
        return raster(first.extent, srgb) { x, y -> over(a.pixel(x, y, srgb), b.pixel(x, y, srgb)) }
    }

    private fun composite(node: SvgNode, first: FilterPlane, second: FilterPlane, srgb: Boolean): FilterPlane {
        val op = node["operator"] ?: "over"
        if (op == "over") return over(first, second, srgb)
        if (op == "arithmetic") {
            val k1 = number(node, "k1")
            val k2 = number(node, "k2")
            val k3 = number(node, "k3")
            val k4 = number(node, "k4")
            if (k1 == 0.0 && k4 == 0.0) {
                if (k2 == 1.0 && k3 == 0.0) return first
                if (k2 == 0.0 && k3 == 1.0) return second
            }
            val a = materialize(first)
            val b = materialize(second)
            return raster(first.extent, srgb) { x, y ->
                val p = a.pixel(x, y, srgb)
                val q = b.pixel(x, y, srgb)
                packNormalized(arithmetic(p, q, ALPHA, k1, k2, k3, k4), arithmetic(p, q, RED, k1, k2, k3, k4),
                    arithmetic(p, q, GREEN, k1, k2, k3, k4), arithmetic(p, q, BLUE, k1, k2, k3, k4))
            }
        }
        require(op == "in" || op == "out" || op == "atop" || op == "xor" || op == "lighter") { "Invalid SVG composite operator" }
        val a = materialize(first)
        val b = materialize(second)
        return raster(first.extent, srgb) { x, y ->
            val p = a.pixel(x, y, srgb)
            val q = b.pixel(x, y, srgb)
            val pa = normalized(p, ALPHA)
            val qa = normalized(q, ALPHA)
            when (op) {
                "in" -> scalePixel(p, qa)
                "out" -> scalePixel(p, 1 - qa)
                "atop" -> weightedSum(p, qa, q, 1 - pa)
                "xor" -> weightedSum(p, 1 - qa, q, 1 - pa)
                else -> weightedSum(p, 1.0, q, 1.0)
            }
        }
    }

    private fun morphology(node: SvgNode, input: FilterPlane, srgb: Boolean): FilterPlane {
        val (rx, ry) = pair(node, "radius", 0.0)
        require(rx >= 0 && ry >= 0) { "Negative SVG morphology radius" }
        if (rx == 0.0 && ry == 0.0) return FilterPlane(input.extent)
        val horizontal = floor(rx * unitX).toInt().coerceAtMost(input.extent.width)
        val vertical = floor(ry * unitY).toInt().coerceAtMost(input.extent.height)
        if (horizontal == 0 && vertical == 0) return input
        val dilate = when (node["operator"]) {
            null, "erode" -> false
            "dilate" -> true
            else -> throw IllegalArgumentException("Invalid SVG morphology operator")
        }
        var real = materialize(input)
        if (horizontal > 0) real = morphologyAxis(real, horizontal, srgb, horizontal = true, dilate)
        if (vertical > 0) real = morphologyAxis(real, vertical, srgb, horizontal = false, dilate)
        return real
    }

    private fun morphologyAxis(input: FilterPlane, radius: Int, srgb: Boolean, horizontal: Boolean, dilate: Boolean): FilterPlane {
        val region = input.extent
        val length = if (horizontal) region.width else region.height
        val lines = if (horizontal) region.height else region.width
        if (!dilate && 2L * radius >= length) return FilterPlane(region, srgb = srgb)
        budget.charge(8L * region.area)
        val row = allocate(length)
        val data = allocate(region.area)
        val deque = IntArray(length)
        val stride = if (horizontal) 1 else region.width
        val from = if (dilate) 0 else radius
        val until = if (dilate) length else length - radius
        for (line in 0 until lines) {
            val start = if (horizontal) line * region.width else line
            for (p in 0 until length) {
                row[p] = if (horizontal) input.pixel(region.left + p, region.top + line, srgb)
                else input.pixel(region.left + line, region.top + p, srgb)
            }
            for (shift in BLUE..ALPHA step 16) {
                var head = 0
                var tail = 0
                var next = 0
                for (p in from until until) {
                    while (head < tail && deque[head] < p - radius) head++
                    val end = min(length - 1, p + radius)
                    while (next <= end) {
                        val value = channel(row[next], shift)
                        while (head < tail) {
                            val last = channel(row[deque[tail - 1]], shift)
                            if (if (dilate) last > value else last < value) break
                            tail--
                        }
                        deque[tail++] = next++
                    }
                    val index = start + p * stride
                    data[index] = data[index] or (channel(row[deque[head]], shift).toLong() shl shift)
                }
            }
        }
        return FilterPlane(region, data = data, srgb = srgb)
    }

    private fun displacement(node: SvgNode, input: FilterPlane, map: FilterPlane, srgb: Boolean): FilterPlane {
        val scale = number(node, "scale")
        if (scale == 0.0) return input
        val xChannel = channelSelector(node["xChannelSelector"])
        val yChannel = channelSelector(node["yChannelSelector"])
        val sx = scale * unitX
        val sy = scale * unitY
        val source = materialize(input)
        val field = materialize(map)
        budget.charge(4L * input.extent.area)
        return raster(input.extent, source.srgb) { x, y ->
            val p = field.pixel(x, y, srgb)
            source.sample(x + sx * (straight(p, xChannel) - 0.5), y + sy * (straight(p, yChannel) - 0.5))
        }
    }

    private fun tile(input: FilterPlane, region: FilterRect): FilterPlane {
        val pattern = input.extent
        if (pattern.isEmpty) return FilterPlane(region)
        if (pattern.intersect(region) == region) return input.inRegion(region)
        val source = materialize(input)
        return raster(region, input.srgb) { x, y ->
            source.pixel(pattern.left + Math.floorMod(x - pattern.left, pattern.width),
                pattern.top + Math.floorMod(y - pattern.top, pattern.height))
        }
    }

    private fun convolve(node: SvgNode, input: FilterPlane, srgb: Boolean): FilterPlane {
        val (ox, oy) = pair(node, "order", 3.0)
        require(ox >= 1 && oy >= 1 && ox == floor(ox) && oy == floor(oy) && ox * oy <= 1024) { "Invalid SVG convolution order" }
        val orderX = ox.toInt()
        val orderY = oy.toInt()
        val kernel = svgNumbers(node["kernelMatrix"])
        require(kernel.size == orderX * orderY) { "Invalid SVG convolution kernel" }
        val targetX = number(node, "targetX", (orderX / 2).toDouble())
        val targetY = number(node, "targetY", (orderY / 2).toDouble())
        require(targetX == floor(targetX) && targetX >= 0 && targetX < orderX)
        require(targetY == floor(targetY) && targetY >= 0 && targetY < orderY)
        val divisor = number(node, "divisor", kernel.sumOf(Float::toDouble).takeUnless { it == 0.0 } ?: 1.0)
        require(divisor != 0.0) { "Invalid SVG convolution divisor" }
        val bias = number(node, "bias")
        val edge = edgeMode(node, Edge.DUPLICATE)
        val preserveAlpha = node["preserveAlpha"] == "true"
        val (dx, dy) = if (node["kernelUnitLength"] == null) 1.0 to 1.0 else {
            val (x, y) = pair(node, "kernelUnitLength", 1.0)
            require(x > 0 && y > 0) { "Invalid SVG convolution kernel unit length" }
            x * unitX to y * unitY
        }
        val region = input.extent
        val real = materialize(input)
        val taps = ArrayList<KernelTap>()
        for (y in 0 until orderY) for (x in 0 until orderX) {
            val weight = kernel[kernel.lastIndex - y * orderX - x] / divisor
            if (weight != 0.0) taps.add(KernelTap((x - targetX) * dx, (y - targetY) * dy, weight))
        }
        val integral = taps.all { it.x == floor(it.x) && it.y == floor(it.y) }
        budget.charge(region.area.toLong() * taps.size * if (integral) 1 else 4)
        return raster(region, srgb) { x, y ->
            var a = 0.0
            var r = 0.0
            var g = 0.0
            var b = 0.0
            for (tap in taps) {
                val sample = real.sample(x + tap.x, y + tap.y, srgb, edge)
                if (preserveAlpha) {
                    r += straight(sample, RED) * tap.weight
                    g += straight(sample, GREEN) * tap.weight
                    b += straight(sample, BLUE) * tap.weight
                } else {
                    a += normalized(sample, ALPHA) * tap.weight
                    r += normalized(sample, RED) * tap.weight
                    g += normalized(sample, GREEN) * tap.weight
                    b += normalized(sample, BLUE) * tap.weight
                }
            }
            if (preserveAlpha) premultiply(normalized(real.pixel(x, y), ALPHA), r + bias, g + bias, b + bias)
            else {
                val alpha = (a + bias).coerceIn(0.0, 1.0)
                packNormalized(alpha, r + bias * alpha, g + bias * alpha, b + bias * alpha)
            }
        }
    }

    private fun turbulence(node: SvgNode, region: FilterRect, srgb: Boolean): FilterPlane {
        val (frequencyX, frequencyY) = pair(node, "baseFrequency", 0.0)
        require(frequencyX >= 0 && frequencyY >= 0) { "Negative SVG turbulence frequency" }
        val octaveNumber = number(node, "numOctaves", 1.0)
        require(octaveNumber in 0.0..16.0 && octaveNumber == floor(octaveNumber)) { "Invalid SVG turbulence octave count" }
        val octaves = octaveNumber.toInt()
        val fractal = when (node["type"]) {
            "fractalNoise" -> true
            null, "turbulence" -> false
            else -> throw IllegalArgumentException("Invalid SVG turbulence type")
        }
        if (octaves == 0 || (frequencyX == 0.0 && frequencyY == 0.0) || unitX == 0.0 || unitY == 0.0) {
            return FilterPlane(region, solid = if (fractal) premultiply(0.5, 0.5, 0.5, 0.5) else 0L, srgb = srgb)
        }
        val stitch = when (node["stitchTiles"]) {
            "stitch" -> true
            null, "noStitch" -> false
            else -> throw IllegalArgumentException("Invalid SVG turbulence stitching")
        }
        val xGrid = NoiseAxis(frequencyX / unitX, region.left, region.width, originX, stitch)
        val yGrid = NoiseAxis(frequencyY / unitY, region.top, region.height, originY, stitch)
        budget.charge(region.area.toLong() * octaves * 16)
        val noise = FilterNoise(number(node, "seed").toLong())
        val sums = DoubleArray(4)
        return raster(region, srgb) { x, y ->
            sums.fill(0.0)
            var px = xGrid.coordinate(x)
            var py = yGrid.coordinate(y)
            var periodX = xGrid.period
            var periodY = yGrid.period
            var wrapX = xGrid.wrap
            var wrapY = yGrid.wrap
            var weight = 1.0
            repeat(octaves) {
                noise.accumulate(sums, px, py, periodX, periodY, wrapX, wrapY, weight, fractal)
                px *= 2
                py *= 2
                periodX *= 2
                periodY *= 2
                wrapX *= 2
                wrapY *= 2
                weight *= 0.5
            }
            if (fractal) premultiply(0.5 + 0.5 * sums[3], 0.5 + 0.5 * sums[0], 0.5 + 0.5 * sums[1], 0.5 + 0.5 * sums[2])
            else premultiply(sums[3], sums[0], sums[1], sums[2])
        }
    }

    private fun lighting(node: SvgNode, input: FilterPlane, style: SvgStyle, srgb: Boolean): FilterPlane {
        val light = node.children.firstOrNull { it.name == "feDistantLight" || it.name == "fePointLight" || it.name == "feSpotLight" }
            ?: return FilterPlane(input.extent)
        if (unitX == 0.0 || unitY == 0.0) return FilterPlane(input.extent)
        val specular = node.name == "feSpecularLighting"
        val intensity = number(node, if (specular) "specularConstant" else "diffuseConstant", 1.0)
        val exponent = if (specular) number(node, "specularExponent", 1.0) else 1.0
        require(intensity >= 0 && exponent in 1.0..128.0) { "Invalid SVG lighting parameters" }
        val height = number(node, "surfaceScale", 1.0)
        val currentColor = svgColor(style["color"]) ?: 0xff000000.toInt()
        val color = convertColor(fromArgb(svgColor(style["lighting-color"], currentColor) ?: -1), fromSrgb = true, toSrgb = srgb)
        val red = straight(color, RED)
        val green = straight(color, GREEN)
        val blue = straight(color, BLUE)
        val (dx, dy) = if (node["kernelUnitLength"] == null) 1.0 to 1.0 else {
            val (ux, uy) = pair(node, "kernelUnitLength", 1.0)
            require(ux > 0 && uy > 0) { "Invalid SVG lighting kernel unit length" }
            ux * unitX to uy * unitY
        }
        val region = input.extent
        val real = materialize(input)
        val sourceX = number(light, "x")
        val sourceY = number(light, "y")
        val sourceZ = number(light, "z")
        val azimuth = radians(number(light, "azimuth"))
        val elevation = radians(number(light, "elevation"))
        val distant = light.name == "feDistantLight"
        val distantX = cos(azimuth) * cos(elevation)
        val distantY = sin(azimuth) * cos(elevation)
        val distantZ = sin(elevation)
        val spot = light.name == "feSpotLight"
        val axisX = number(light, "pointsAtX") - sourceX
        val axisY = number(light, "pointsAtY") - sourceY
        val axisZ = number(light, "pointsAtZ") - sourceZ
        val axisLength = norm(axisX, axisY, axisZ)
        val cutoff = if (light["limitingConeAngle"] == null) 0.0 else max(0.0, cos(radians(number(light, "limitingConeAngle"))))
        val focus = number(light, "specularExponent", 1.0)
        fun alpha(x: Double, y: Double) = normalized(real.sample(x, y), ALPHA)
        budget.charge(20L * region.area)
        return raster(region, srgb) { x, y ->
            val center = normalized(real.pixel(x, y), ALPHA)
            val left = x - dx >= region.left
            val right = x + dx <= region.right - 1
            val top = y - dy >= region.top
            val bottom = y + dy <= region.bottom - 1
            val l = if (left) alpha(x - dx, y.toDouble()) else center
            val r = if (right) alpha(x + dx, y.toDouble()) else center
            val t = if (top) alpha(x.toDouble(), y - dy) else center
            val b = if (bottom) alpha(x.toDouble(), y + dy) else center
            val tl = if (top && left) alpha(x - dx, y - dy) else if (top) t else l
            val tr = if (top && right) alpha(x + dx, y - dy) else if (top) t else r
            val bl = if (bottom && left) alpha(x - dx, y + dy) else if (bottom) b else l
            val br = if (bottom && right) alpha(x + dx, y + dy) else if (bottom) b else r
            val xCount = (if (left) 1 else 0) + (if (right) 1 else 0)
            val yCount = (if (top) 1 else 0) + (if (bottom) 1 else 0)
            val gradientX = 2 * (r - l) + (if (top) tr - tl else 0.0) + (if (bottom) br - bl else 0.0)
            val gradientY = 2 * (b - t) + (if (left) bl - tl else 0.0) + (if (right) br - tr else 0.0)
            val nx = if (xCount == 0) 0.0 else -2 * height * gradientX / ((dx / unitX) * xCount * (2 + yCount))
            val ny = if (yCount == 0) 0.0 else -2 * height * gradientY / ((dy / unitY) * yCount * (2 + xCount))
            val lx = if (distant) distantX else sourceX - (x + 0.5 - originX) / unitX
            val ly = if (distant) distantY else sourceY - (y + 0.5 - originY) / unitY
            val lz = if (distant) distantZ else sourceZ - height * center
            val lightLength = if (distant) 1.0 else norm(lx, ly, lz)
            if (lightLength == 0.0) return@raster if (specular) 0L else packed(CHANNEL_MAX, 0, 0, 0)
            val cosine = if (spot && axisLength > 0.0) -(lx * axisX + ly * axisY + lz * axisZ) / (axisLength * lightLength) else 0.0
            val attenuation = when {
                !spot -> 1.0
                cosine <= 0.0 || cosine < cutoff -> 0.0
                else -> cosine.coerceAtMost(1.0).pow(focus)
            }
            val hz = if (specular) lz + lightLength else lz
            val vectorLength = if (specular) norm(lx, ly, hz) else lightLength
            val dot = if (vectorLength == 0.0) 0.0 else ((nx * lx + ny * ly + hz) / (norm(nx, ny, 1.0) * vectorLength)).coerceIn(0.0, 1.0)
            val gain = if (intensity == 0.0 || dot == 0.0) 0.0 else intensity * attenuation * dot.pow(exponent)
            val rLight = if (red == 0.0) 0.0 else gain * red
            val gLight = if (green == 0.0) 0.0 else gain * green
            val bLight = if (blue == 0.0) 0.0 else gain * blue
            val a = if (specular) max(rLight, max(gLight, bLight)) else 1.0
            packNormalized(a, rLight, gLight, bLight)
        }
    }
}

private class FilterStep(val node: SvgNode, val inputs: IntArray)

private class KernelTap(val x: Double, val y: Double, val weight: Double)

private const val NOISE_SIDE = 256
private const val NOISE_MASK = NOISE_SIDE - 1
private const val NOISE_RANDOM_MODULUS = 2_147_483_647L

private class NoiseAxis(frequency: Double, start: Int, size: Int, private val origin: Double, stitch: Boolean) {
    private val scale: Double
    val period: Long
    val wrap: Long

    init {
        val cycles = size * frequency
        if (stitch && frequency != 0.0) {
            val low = floor(cycles)
            val high = ceil(cycles)
            val adjusted = if (cycles / low < high / cycles) low else high
            scale = adjusted / size
            val edge = (start - origin) * scale
            require(adjusted < (1L shl 45).toDouble() && abs(edge) < (1L shl 45).toDouble()) { "SVG turbulence lattice is too large" }
            period = adjusted.toLong()
            wrap = floor(edge).toLong() + period
        } else {
            scale = frequency
            period = 0
            wrap = 0
        }
    }

    fun coordinate(pixel: Int): Double {
        val p = (pixel + 0.5 - origin) * scale
        return if (period == 0L) p % NOISE_SIDE else p
    }
}

// SVG 1.1 fixes both the seed generator and the ordering of the four gradient tables.
private class FilterNoise(seed: Long) {
    private val lattice = IntArray(NOISE_SIDE * 2) { it and NOISE_MASK }
    private val gx = Array(4) { DoubleArray(NOISE_SIDE) }
    private val gy = Array(4) { DoubleArray(NOISE_SIDE) }

    init {
        val limit = NOISE_RANDOM_MODULUS - 1
        var state = if (seed <= 0) -(seed % limit) + 1 else min(seed, limit)
        fun next(): Int {
            state = state * 16807 % NOISE_RANDOM_MODULUS
            return state.toInt()
        }
        for (channel in gx.indices) for (index in 0 until NOISE_SIDE) {
            val x = (next() % (2 * NOISE_SIDE) - NOISE_SIDE).toDouble()
            val y = (next() % (2 * NOISE_SIDE) - NOISE_SIDE).toDouble()
            val length = sqrt(x * x + y * y)
            if (length > 0.0) {
                gx[channel][index] = x / length
                gy[channel][index] = y / length
            }
        }
        for (i in NOISE_MASK downTo 1) {
            val j = next() and NOISE_MASK
            val p = lattice[i]
            lattice[i] = lattice[j]
            lattice[j] = p
        }
        lattice.copyInto(lattice, NOISE_SIDE, 0, NOISE_SIDE)
    }

    fun accumulate(
        sums: DoubleArray,
        x: Double,
        y: Double,
        periodX: Long,
        periodY: Long,
        wrapX: Long,
        wrapY: Long,
        weight: Double,
        fractal: Boolean,
    ) {
        val floorX = floor(x)
        val floorY = floor(y)
        val cellX = floorX.toLong()
        val cellY = floorY.toLong()
        val rx = x - floorX
        val ry = y - floorY
        val ix0 = lattice[latticeIndex(cellX, periodX, wrapX)]
        val ix1 = lattice[latticeIndex(cellX + 1, periodX, wrapX)]
        val iy0 = latticeIndex(cellY, periodY, wrapY)
        val iy1 = latticeIndex(cellY + 1, periodY, wrapY)
        val tl = lattice[ix0 + iy0]
        val tr = lattice[ix1 + iy0]
        val bl = lattice[ix0 + iy1]
        val br = lattice[ix1 + iy1]
        val sx = rx * rx * (3 - 2 * rx)
        val sy = ry * ry * (3 - 2 * ry)
        for (channel in sums.indices) {
            val dx = gx[channel]
            val dy = gy[channel]
            val a = rx * dx[tl] + ry * dy[tl]
            val b = (rx - 1) * dx[tr] + ry * dy[tr]
            val c = rx * dx[bl] + (ry - 1) * dy[bl]
            val d = (rx - 1) * dx[br] + (ry - 1) * dy[br]
            val top = a + sx * (b - a)
            val bottom = c + sx * (d - c)
            val sample = top + sy * (bottom - top)
            sums[channel] += weight * if (fractal) sample else abs(sample)
        }
    }

    private fun latticeIndex(cell: Long, period: Long, wrap: Long): Int =
        (if (period != 0L && cell >= wrap) cell - period else cell).toInt() and NOISE_MASK
}

private fun radians(angle: Double): Double = angle % 360.0 * PI / 180.0

private fun norm(x: Double, y: Double, z: Double): Double = sqrt(x * x + y * y + z * z)

private data class FilterRect(val left: Int, val top: Int, val right: Int, val bottom: Int) {
    val width: Int get() = right - left
    val height: Int get() = bottom - top
    val area: Int get() = width * height
    val isEmpty: Boolean get() = left >= right || top >= bottom

    fun intersect(other: FilterRect): FilterRect =
        FilterRect(max(left, other.left), max(top, other.top), min(right, other.right), min(bottom, other.bottom))

    fun union(other: FilterRect): FilterRect = when {
        isEmpty -> other
        other.isEmpty -> this
        else -> FilterRect(min(left, other.left), min(top, other.top), max(right, other.right), max(bottom, other.bottom))
    }

    companion object {
        val EMPTY = FilterRect(0, 0, 0, 0)
    }
}

private enum class Edge { NONE, DUPLICATE, WRAP }

// Packed 16-bit premultiplied RGBA samples preserve dark linear-light colors across primitives.
private class FilterPlane(
    val extent: FilterRect,
    val visible: FilterRect = extent,
    val data: LongArray? = null,
    val solid: Long = 0L,
    val srgb: Boolean = false,
    val sourceGraphic: Boolean = false,
    private val storage: FilterRect = extent,
) {
    val isTransparent: Boolean get() = !sourceGraphic && (visible.isEmpty || data == null && solid == 0L)

    fun inRegion(region: FilterRect): FilterPlane {
        if (region == extent) return this
        return FilterPlane(region, visible.intersect(region), data, solid, srgb, sourceGraphic, storage)
    }

    fun pixel(x: Int, y: Int, asSrgb: Boolean = srgb): Long {
        if (x < visible.left || x >= visible.right || y < visible.top || y >= visible.bottom) return 0L
        val value = data?.get((y - storage.top) * storage.width + x - storage.left) ?: solid
        return convertColor(value, srgb, asSrgb)
    }

    fun sample(x: Double, y: Double, asSrgb: Boolean = srgb, edge: Edge = Edge.NONE): Long {
        if (extent.isEmpty) return 0L
        val px = edgeCoordinate(x, extent.left, extent.right, edge)
        val py = edgeCoordinate(y, extent.top, extent.bottom, edge)
        if (px < extent.left - 1.0 || px >= extent.right || py < extent.top - 1.0 || py >= extent.bottom) return 0L
        val ix = floor(px).toInt()
        val iy = floor(py).toInt()
        val fx = px - ix
        val fy = py - iy
        val x1 = if (edge == Edge.WRAP && ix + 1 == extent.right) extent.left else ix + 1
        val y1 = if (edge == Edge.WRAP && iy + 1 == extent.bottom) extent.top else iy + 1
        val p = pixel(ix, iy, asSrgb)
        val top = if (fx == 0.0) p else weightedSum(p, 1 - fx, pixel(x1, iy, asSrgb), fx)
        if (fy == 0.0) return top
        val q = pixel(ix, y1, asSrgb)
        val bottom = if (fx == 0.0) q else weightedSum(q, 1 - fx, pixel(x1, y1, asSrgb), fx)
        return weightedSum(top, 1 - fy, bottom, fy)
    }
}

private fun edgeCoordinate(value: Double, low: Int, high: Int, edge: Edge): Double = when (edge) {
    Edge.NONE -> value
    Edge.DUPLICATE -> value.coerceIn(low.toDouble(), high - 1.0)
    Edge.WRAP -> {
        val size = high - low
        val fractional = (value - low) % size
        low + if (fractional < 0) fractional + size else fractional
    }
}

private fun edgeMode(node: SvgNode, default: Edge): Edge = when (node["edgeMode"]) {
    null -> default
    "none" -> Edge.NONE
    "duplicate" -> Edge.DUPLICATE
    "wrap" -> Edge.WRAP
    else -> throw IllegalArgumentException("Invalid SVG filter edge mode")
}

private fun number(node: SvgNode, name: String, default: Double = 0.0): Double {
    val value = node[name] ?: return default
    return requireNotNull(value.trim().toDoubleOrNull()?.takeIf { it.isFinite() && it in -Float.MAX_VALUE.toDouble()..Float.MAX_VALUE.toDouble() }) {
        "Invalid SVG filter number: $name"
    }
}

private fun pair(node: SvgNode, name: String, default: Double): Pair<Double, Double> {
    val raw = node[name] ?: return default to default
    val values = svgNumbers(raw)
    require(values.size in 1..2) { "Invalid SVG filter number pair: $name" }
    return values[0].toDouble() to values.getOrElse(1) { values[0] }.toDouble()
}

private fun channelSelector(value: String?): Int = when (value) {
    "R" -> RED
    "G" -> GREEN
    "B" -> BLUE
    null, "A" -> ALPHA
    else -> throw IllegalArgumentException("Invalid SVG displacement channel")
}

private fun channel(pixel: Long, shift: Int): Int = (pixel ushr shift).toInt() and CHANNEL_MAX
private fun normalized(pixel: Long, shift: Int): Double = channel(pixel, shift).toDouble() / CHANNEL_MAX

private fun straight(pixel: Long, shift: Int): Double {
    val alpha = channel(pixel, ALPHA)
    if (shift == ALPHA) return alpha.toDouble() / CHANNEL_MAX
    return if (alpha == 0) 0.0 else channel(pixel, shift).toDouble() / alpha
}

private fun packed(a: Int, r: Int, g: Int, b: Int): Long =
    (a.toLong() shl ALPHA) or (r.toLong() shl RED) or (g.toLong() shl GREEN) or b.toLong()

private fun packNormalized(a: Double, r: Double, g: Double, b: Double): Long {
    val alpha = quantize(a)
    return packed(alpha, min(alpha, quantize(r)), min(alpha, quantize(g)), min(alpha, quantize(b)))
}

private fun premultiply(a: Double, r: Double, g: Double, b: Double): Long {
    val alpha = a.coerceIn(0.0, 1.0)
    return packed(quantize(alpha), quantize(alpha * r.coerceIn(0.0, 1.0)),
        quantize(alpha * g.coerceIn(0.0, 1.0)), quantize(alpha * b.coerceIn(0.0, 1.0)))
}

private fun quantize(value: Double): Int = (value.coerceIn(0.0, 1.0) * CHANNEL_MAX).roundToInt()

private fun fromArgb(color: Int): Long {
    val alpha = (color ushr 24) * 257
    fun component(shift: Int) = ((color ushr shift and 255) * alpha + 127) / 255
    return packed(alpha, component(16), component(8), component(0))
}

private fun toArgb(color: Long, srgb: Boolean): Int {
    val alpha = (channel(color, ALPHA) + 128) / 257
    if (alpha == 0) return 0
    fun component(shift: Int): Int {
        val value = straight(color, shift)
        val encoded = if (srgb) value else colorLookup(value, toSrgb = true)
        return (encoded * 255).roundToInt()
    }
    return (alpha shl 24) or (component(RED) shl 16) or (component(GREEN) shl 8) or component(BLUE)
}

private const val COLOR_LOOKUP_SIZE = 4096
private val linearColors = DoubleArray(COLOR_LOOKUP_SIZE + 1) {
    val s = it.toDouble() / COLOR_LOOKUP_SIZE
    if (s <= 0.04045) s / 12.92 else ((s + 0.055) / 1.055).pow(2.4)
}
private val srgbColors = DoubleArray(COLOR_LOOKUP_SIZE + 1) {
    val l = it.toDouble() / COLOR_LOOKUP_SIZE
    if (l <= 0.0031308) l * 12.92 else 1.055 * l.pow(1.0 / 2.4) - 0.055
}

private fun colorLookup(value: Double, toSrgb: Boolean): Double {
    val table = if (toSrgb) srgbColors else linearColors
    val p = (value * COLOR_LOOKUP_SIZE).coerceIn(0.0, COLOR_LOOKUP_SIZE.toDouble())
    val index = p.toInt().coerceAtMost(COLOR_LOOKUP_SIZE - 1)
    return table[index] + (table[index + 1] - table[index]) * (p - index)
}

private fun convertColor(value: Long, fromSrgb: Boolean, toSrgb: Boolean): Long {
    if (fromSrgb == toSrgb || value and 0xffffffffffffL == 0L) return value
    val a = channel(value, ALPHA)
    fun convert(shift: Int) = (colorLookup(straight(value, shift), toSrgb) * a).roundToInt()
    return packed(a, convert(RED), convert(GREEN), convert(BLUE))
}

private fun scalePixel(pixel: Long, weight: Double): Long {
    if (weight == 0.0 || pixel == 0L) return 0L
    if (weight == 1.0) return pixel
    return packed((channel(pixel, ALPHA) * weight).roundToInt(), (channel(pixel, RED) * weight).roundToInt(),
        (channel(pixel, GREEN) * weight).roundToInt(), (channel(pixel, BLUE) * weight).roundToInt())
}

private fun weightedComponent(p: Long, a: Double, q: Long, b: Double, shift: Int): Int =
    (channel(p, shift) * a + channel(q, shift) * b).roundToInt().coerceAtMost(CHANNEL_MAX)

private fun weightedSum(p: Long, a: Double, q: Long, b: Double): Long = packed(
    weightedComponent(p, a, q, b, ALPHA), weightedComponent(p, a, q, b, RED),
    weightedComponent(p, a, q, b, GREEN), weightedComponent(p, a, q, b, BLUE),
)

private fun over(source: Long, destination: Long): Long = when {
    source == 0L -> destination
    destination == 0L || channel(source, ALPHA) == CHANNEL_MAX -> source
    else -> weightedSum(source, 1.0, destination, 1 - normalized(source, ALPHA))
}

private fun blendChannel(mode: String, p: Long, q: Long, shift: Int, pa: Double, qa: Double): Double {
    val a = normalized(p, shift)
    val b = normalized(q, shift)
    return when (mode) {
        "multiply" -> (1 - pa) * b + (1 - qa) * a + a * b
        "screen" -> a + b - a * b
        "darken" -> min((1 - pa) * b + a, (1 - qa) * a + b)
        else -> max((1 - pa) * b + a, (1 - qa) * a + b)
    }
}

private fun arithmetic(a: Long, b: Long, shift: Int, k1: Double, k2: Double, k3: Double, k4: Double): Double {
    val p = normalized(a, shift)
    val q = normalized(b, shift)
    return k1 * p * q + k2 * p + k3 * q + k4
}

private fun box(source: LongArray, destination: LongArray, length: Int, size: Int, start: Int, stride: Int) {
    var a = 0L
    var r = 0L
    var g = 0L
    var b = 0L
    for (i in 0 until size) {
        val p = source[i]
        a += channel(p, ALPHA)
        r += channel(p, RED)
        g += channel(p, GREEN)
        b += channel(p, BLUE)
    }
    val round = size / 2
    val count = length - size + 1
    for (i in 0 until count) {
        destination[start + i * stride] = packed(((a + round) / size).toInt(), ((r + round) / size).toInt(),
            ((g + round) / size).toInt(), ((b + round) / size).toInt())
        if (i + 1 == count) break
        val incoming = source[i + size]
        val outgoing = source[i]
        a += channel(incoming, ALPHA) - channel(outgoing, ALPHA)
        r += channel(incoming, RED) - channel(outgoing, RED)
        g += channel(incoming, GREEN) - channel(outgoing, GREEN)
        b += channel(incoming, BLUE) - channel(outgoing, BLUE)
    }
}

private val identityCoefficients = doubleArrayOf(
    1.0, 0.0, 0.0, 0.0, 0.0,
    0.0, 1.0, 0.0, 0.0, 0.0,
    0.0, 0.0, 1.0, 0.0, 0.0,
    0.0, 0.0, 0.0, 1.0, 0.0,
)

private fun colorCoefficients(node: SvgNode): DoubleArray? = when (node["type"]) {
    null, "matrix" -> node["values"]?.let {
        val values = svgNumbers(it)
        require(values.size == 20) { "Invalid SVG color matrix" }
        DoubleArray(20) { i -> values[i].toDouble() }.takeUnless { matrix -> matrix.contentEquals(identityCoefficients) }
    }
    "saturate" -> {
        val s = number(node, "values", 1.0)
        if (s == 1.0) null else doubleArrayOf(
            0.213 + 0.787 * s, 0.715 - 0.715 * s, 0.072 - 0.072 * s, 0.0, 0.0,
            0.213 - 0.213 * s, 0.715 + 0.285 * s, 0.072 - 0.072 * s, 0.0, 0.0,
            0.213 - 0.213 * s, 0.715 - 0.715 * s, 0.072 + 0.928 * s, 0.0, 0.0,
            0.0, 0.0, 0.0, 1.0, 0.0,
        )
    }
    "hueRotate" -> {
        val angle = number(node, "values") % 360.0 * PI / 180.0
        if (angle == 0.0) null else {
            val c = cos(angle)
            val s = sin(angle)
            doubleArrayOf(
                0.213 + 0.787 * c - 0.213 * s, 0.715 - 0.715 * c - 0.715 * s, 0.072 - 0.072 * c + 0.928 * s, 0.0, 0.0,
                0.213 - 0.213 * c + 0.143 * s, 0.715 + 0.285 * c + 0.140 * s, 0.072 - 0.072 * c - 0.283 * s, 0.0, 0.0,
                0.213 - 0.213 * c - 0.787 * s, 0.715 - 0.715 * c + 0.715 * s, 0.072 + 0.928 * c + 0.072 * s, 0.0, 0.0,
                0.0, 0.0, 0.0, 1.0, 0.0,
            )
        }
    }
    "luminanceToAlpha" -> doubleArrayOf(
        0.0, 0.0, 0.0, 0.0, 0.0,
        0.0, 0.0, 0.0, 0.0, 0.0,
        0.0, 0.0, 0.0, 0.0, 0.0,
        0.2125, 0.7154, 0.0721, 0.0, 0.0,
    )
    else -> throw IllegalArgumentException("Invalid SVG color matrix type")
}

private fun matrixRow(matrix: DoubleArray, i: Int, r: Double, g: Double, b: Double, a: Double): Double =
    matrix[i] * r + matrix[i + 1] * g + matrix[i + 2] * b + matrix[i + 3] * a + matrix[i + 4]

private fun transferFunction(node: SvgNode): ((Double) -> Double)? = when (node["type"]) {
    null, "identity" -> null
    "linear" -> {
        val slope = number(node, "slope", 1.0)
        val intercept = number(node, "intercept")
        if (slope == 1.0 && intercept == 0.0) null else ({ c: Double -> slope * c + intercept })
    }
    "gamma" -> {
        val amplitude = number(node, "amplitude", 1.0)
        val exponent = number(node, "exponent", 1.0)
        val offset = number(node, "offset")
        if (amplitude == 1.0 && exponent == 1.0 && offset == 0.0) null
        else ({ c: Double -> if (amplitude == 0.0) offset else amplitude * c.pow(exponent) + offset })
    }
    "table", "discrete" -> {
        val values = svgNumbers(node["tableValues"])
        when {
            values.isEmpty() -> null
            values.size == 1 -> ({ _: Double -> values[0].toDouble() })
            node["type"] == "discrete" -> ({ c: Double -> values[(c * values.size).toInt().coerceAtMost(values.lastIndex)].toDouble() })
            else -> ({ c: Double ->
                val position = c * values.lastIndex
                val i = position.toInt().coerceAtMost(values.lastIndex - 1)
                values[i] + (values[i + 1].toDouble() - values[i]) * (position - i)
            })
        }
    }
    else -> throw IllegalArgumentException("Invalid SVG component transfer type")
}
