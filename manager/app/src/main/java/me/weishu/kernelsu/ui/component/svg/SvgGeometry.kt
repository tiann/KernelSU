package me.weishu.kernelsu.ui.component.svg

import android.graphics.Matrix
import android.graphics.Path
import kotlin.math.PI
import kotlin.math.abs
import kotlin.math.asin
import kotlin.math.atan2
import kotlin.math.ceil
import kotlin.math.cos
import kotlin.math.hypot
import kotlin.math.sin
import kotlin.math.sqrt
import kotlin.math.tan

internal class SvgGeometry(val path: Path, val markers: List<SvgMarkerVertex>)

internal data class SvgMarkerVertex(val x: Float, val y: Float, val angle: Float, val kind: SvgMarkerKind)

internal enum class SvgMarkerKind { Start, Mid, End }

internal fun svgShape(
    node: SvgNode,
    viewport: SvgViewport,
    includeMarkers: Boolean = false,
    value: (String) -> String? = { node[it] },
): SvgGeometry? {
    when (node.name) {
        "path" -> return parsePath(value("d").orEmpty(), includeMarkers)
        "polygon", "polyline" -> return parsePoints(value("points").orEmpty(), node.name == "polygon", includeMarkers)
    }

    val fontSize = svgLength(value("font-size"), 16f, 16f)
    fun length(raw: String?, relative: Float) = svgLength(raw, relative, fontSize = fontSize).finiteCoordinate()
    fun x(name: String) = length(value(name), viewport.width)
    fun y(name: String) = length(value(name), viewport.height)

    return when (node.name) {
        "line" -> SvgPathBuilder(includeMarkers).apply {
            moveTo(SvgPoint(x("x1"), y("y1")))
            lineTo(SvgPoint(x("x2"), y("y2")))
        }.finish()
        "rect" -> {
            val width = x("width")
            val height = y("height")
            val rx = value("rx")?.let { length(it, viewport.width) }
            val ry = value("ry")?.let { length(it, viewport.height) }
            require(width >= 0f && height >= 0f && (rx ?: 0f) >= 0f && (ry ?: 0f) >= 0f) {
                "Negative SVG rectangle dimensions"
            }
            if (width == 0f || height == 0f) return null
            val left = x("x")
            val top = y("y")
            val right = (left + width).finiteCoordinate()
            val bottom = (top + height).finiteCoordinate()
            val radiusX = (rx ?: ry ?: 0f).coerceAtMost(width / 2f)
            val radiusY = (ry ?: rx ?: 0f).coerceAtMost(height / 2f)
            val path = Path()
            if (radiusX == 0f || radiusY == 0f) {
                path.addRect(left, top, right, bottom, Path.Direction.CW)
            } else {
                // SVG starts the contour on the top edge, which affects stroke dashes.
                path.moveTo(left + radiusX, top)
                path.lineTo(right - radiusX, top)
                path.arcTo(right - 2f * radiusX, top, right, top + 2f * radiusY, -90f, 90f, false)
                path.lineTo(right, bottom - radiusY)
                path.arcTo(right - 2f * radiusX, bottom - 2f * radiusY, right, bottom, 0f, 90f, false)
                path.lineTo(left + radiusX, bottom)
                path.arcTo(left, bottom - 2f * radiusY, left + 2f * radiusX, bottom, 90f, 90f, false)
                path.lineTo(left, top + radiusY)
                path.arcTo(left, top, left + 2f * radiusX, top + 2f * radiusY, 180f, 90f, false)
                path.close()
            }
            SvgGeometry(path, emptyList())
        }
        "circle", "ellipse" -> {
            val cx = x("cx")
            val cy = y("cy")
            val rx: Float
            val ry: Float
            if (node.name == "circle") {
                val diagonal = (hypot(viewport.width.toDouble(), viewport.height.toDouble()) / sqrt(2.0)).toFloat()
                rx = length(value("r"), diagonal)
                ry = rx
            } else {
                rx = x("rx")
                ry = y("ry")
            }
            require(rx >= 0f && ry >= 0f) { "Negative SVG ellipse radius" }
            if (rx == 0f || ry == 0f) return null
            val path = Path().apply {
                addOval(
                    (cx - rx).finiteCoordinate(), (cy - ry).finiteCoordinate(),
                    (cx + rx).finiteCoordinate(), (cy + ry).finiteCoordinate(),
                    Path.Direction.CW,
                )
            }
            SvgGeometry(path, emptyList())
        }
        else -> null
    }
}

internal fun svgNumbers(value: String?): List<Float> {
    val input = SvgNumberReader(value ?: return emptyList())
    return buildList {
        while (input.peek() != null) add(input.number())
    }
}

internal fun svgTransform(value: String?): Matrix {
    val result = Matrix()
    val input = SvgNumberReader(value ?: return result)
    if (input.peek() == null) return result
    var name = input.name()
    if (name == "none" && input.peek() == null) return result

    val arguments = FloatArray(6)
    val matrixValues = FloatArray(9)
    var operation: Matrix? = null
    while (true) {
        require(input.consume('(')) { "Expected '(' after SVG transform $name" }
        var size = 0
        while (!input.consume(')')) {
            require(size < arguments.size) { "Too many arguments for SVG transform $name" }
            arguments[size++] = input.number()
        }

        // SVG presents transforms in coordinate-system order. Android's pre-operations
        // right-multiply the current matrix, so the list is accumulated left to right.
        when (name) {
            "matrix" -> {
                require(size == 6) { "SVG matrix requires six arguments" }
                matrixValues[0] = arguments[0]
                matrixValues[1] = arguments[2]
                matrixValues[2] = arguments[4]
                matrixValues[3] = arguments[1]
                matrixValues[4] = arguments[3]
                matrixValues[5] = arguments[5]
                matrixValues[8] = 1f
                val next = operation ?: Matrix().also { operation = it }
                next.setValues(matrixValues)
                result.preConcat(next)
            }
            "translate" -> {
                require(size in 1..2) { "SVG translate requires one or two arguments" }
                result.preTranslate(arguments[0], if (size == 2) arguments[1] else 0f)
            }
            "scale" -> {
                require(size in 1..2) { "SVG scale requires one or two arguments" }
                result.preScale(arguments[0], if (size == 2) arguments[1] else arguments[0])
            }
            "rotate" -> when (size) {
                1 -> result.preRotate(arguments[0] % 360f)
                3 -> result.preRotate(arguments[0] % 360f, arguments[1], arguments[2])
                else -> throw IllegalArgumentException("SVG rotate requires one or three arguments")
            }
            "skewX", "skewY" -> {
                require(size == 1) { "SVG skew requires one argument" }
                val amount = tan((arguments[0] % 180f) * (PI / 180.0)).toFloat()
                if (name == "skewX") result.preSkew(amount, 0f) else result.preSkew(0f, amount)
            }
            else -> throw IllegalArgumentException("Unknown SVG transform $name")
        }
        if (input.peek() == null) break
        input.consume(',')
        name = input.name()
    }
    result.getValues(matrixValues)
    require(matrixValues.all(Float::isFinite)) { "SVG transform exceeds the coordinate range" }
    return result
}

private fun parsePoints(value: String, closed: Boolean, includeMarkers: Boolean): SvgGeometry {
    val input = SvgNumberReader(value)
    val builder = SvgPathBuilder(includeMarkers)
    if (input.peek() != null) {
        builder.moveTo(input.point())
        while (input.peek() != null) builder.lineTo(input.point())
        if (closed) builder.close()
    }
    return builder.finish()
}

private fun parsePath(value: String, includeMarkers: Boolean): SvgGeometry {
    val input = SvgNumberReader(value)
    val builder = SvgPathBuilder(includeMarkers)
    val first = input.peek()
    if (first != 'M' && first != 'm') return builder.finish()
    var command = '\u0000'
    var previous = '\u0000'
    var control = SvgPoint.Origin
    try {
        while (true) {
            val next = input.peek() ?: break
            if (next in 'A'..'Z' || next in 'a'..'z') {
                command = next
                input.consume(next)
            }
            val relative = command in 'a'..'z'
            val origin = if (relative) builder.current else SvgPoint.Origin
            val operation = command.uppercaseChar()
            when (operation) {
                'M' -> {
                    builder.moveTo(input.point(origin))
                    command = if (relative) 'l' else 'L'
                }
                'L' -> builder.lineTo(input.point(origin))
                'H' -> builder.lineTo(SvgPoint(input.number() + origin.x, builder.current.y))
                'V' -> builder.lineTo(SvgPoint(builder.current.x, input.number() + origin.y))
                'C', 'S' -> {
                    val firstControl = when {
                        operation == 'C' -> input.point(origin)
                        previous == 'C' || previous == 'S' -> builder.current.reflect(control)
                        else -> builder.current
                    }
                    val secondControl = input.point(origin)
                    builder.cubicTo(firstControl, secondControl, input.point(origin))
                    control = secondControl
                }
                'Q', 'T' -> {
                    val nextControl = when {
                        operation == 'Q' -> input.point(origin)
                        previous == 'Q' || previous == 'T' -> builder.current.reflect(control)
                        else -> builder.current
                    }
                    builder.quadTo(nextControl, input.point(origin))
                    control = nextControl
                }
                'A' -> {
                    val rx = input.number()
                    val ry = input.number()
                    val rotation = input.number()
                    val largeArc = input.flag()
                    val sweep = input.flag()
                    builder.arcTo(rx, ry, rotation, largeArc, sweep, input.point(origin))
                }
                'Z' -> {
                    builder.close()
                    command = '\u0000'
                }
                else -> break
            }
            previous = operation
        }
    } catch (_: SvgNumberSyntaxException) {
        // Each segment is appended only after all its arguments have been read.
    }
    return builder.finish()
}

private class SvgNumberSyntaxException(message: String) : IllegalArgumentException(message)

private class SvgNumberReader(private val source: String) {
    var offset = 0
        private set
    private var afterValue = false

    fun peek(): Char? {
        while (offset < source.length && source[offset].isSvgSpace()) offset++
        return source.getOrNull(offset)
    }

    fun consume(char: Char): Boolean {
        if (peek() != char) return false
        offset++
        afterValue = false
        return true
    }

    fun name(): String {
        peek()
        val start = offset
        while (offset < source.length && (source[offset] in 'a'..'z' || source[offset] in 'A'..'Z')) {
            offset++
        }
        require(offset > start) { "Expected SVG transform name at offset $offset" }
        return source.substring(start, offset)
    }

    fun point(origin: SvgPoint = SvgPoint.Origin) = SvgPoint(number() + origin.x, number() + origin.y)

    fun number(): Float {
        prepareValue()
        val start = offset
        skipSign()
        val hasInteger = skipDigits()
        val hasFraction = if (source.getOrNull(offset) == '.') {
            offset++
            skipDigits()
        } else {
            false
        }
        if (!hasInteger && !hasFraction) throw SvgNumberSyntaxException("Expected SVG number at offset $start")
        val exponent = source.getOrNull(offset)
        if (exponent == 'e' || exponent == 'E') {
            offset++
            skipSign()
            if (!skipDigits()) throw SvgNumberSyntaxException("Expected SVG exponent at offset $offset")
        }
        return source.substring(start, offset).toFloat().finiteCoordinate()
    }

    fun flag(): Boolean {
        prepareValue()
        val digit = source.getOrNull(offset)
        if (digit != '0' && digit != '1') throw SvgNumberSyntaxException("Expected SVG arc flag at offset $offset")
        offset++
        return digit == '1'
    }

    private fun prepareValue() {
        if (afterValue) consume(',')
        peek()
        afterValue = true
    }

    private fun skipSign() {
        val sign = source.getOrNull(offset)
        if (sign == '+' || sign == '-') offset++
    }

    private fun skipDigits(): Boolean {
        val start = offset
        while (offset < source.length && source[offset] in '0'..'9') offset++
        return offset > start
    }
}

private fun Char.isSvgSpace() = this == ' ' || this == '\t' || this == '\r' || this == '\n'

private fun Float.finiteCoordinate(): Float {
    require(isFinite()) { "SVG coordinate is outside the finite float range" }
    return this
}

private data class SvgPoint(val x: Float, val y: Float) {
    init {
        x.finiteCoordinate()
        y.finiteCoordinate()
    }

    fun reflect(point: SvgPoint) = SvgPoint(x + (x - point.x), y + (y - point.y))

    fun directionTo(end: SvgPoint): Float {
        if (x == end.x && y == end.y) return Float.NaN
        return degrees(atan2(end.y.toDouble() - y, end.x.toDouble() - x))
    }

    companion object {
        val Origin = SvgPoint(0f, 0f)
    }
}

private class SvgPathBuilder(includeMarkers: Boolean) {
    private val path = Path()
    private val markers = if (includeMarkers) SvgPathMarkers() else null
    private var start: SvgPoint? = null
    private var closed = false
    var current = SvgPoint.Origin
        private set

    fun moveTo(point: SvgPoint) {
        start?.let { markers?.finishSubpath(it, closed) }
        closed = false
        start = point
        current = point
        path.moveTo(point.x, point.y)
    }

    fun lineTo(end: SvgPoint) {
        beginAfterClose()
        path.lineTo(end.x, end.y)
        markers?.line(current, end)
        current = end
    }

    fun quadTo(control: SvgPoint, end: SvgPoint) {
        beginAfterClose()
        path.quadTo(control.x, control.y, end.x, end.y)
        markers?.add(
            end,
            current.directionTo(control).orDirection { current.directionTo(end) },
            control.directionTo(end).orDirection { current.directionTo(end) },
        )
        current = end
    }

    fun cubicTo(first: SvgPoint, second: SvgPoint, end: SvgPoint) {
        beginAfterClose()
        path.cubicTo(first.x, first.y, second.x, second.y, end.x, end.y)
        markers?.add(
            end,
            current.directionTo(first).orDirection { current.directionTo(second) }
                .orDirection { current.directionTo(end) },
            second.directionTo(end).orDirection { first.directionTo(end) }
                .orDirection { current.directionTo(end) },
        )
        current = end
    }

    fun arcTo(rx: Float, ry: Float, rotation: Float, largeArc: Boolean, sweep: Boolean, end: SvgPoint) {
        if (current.x == end.x && current.y == end.y) return
        if (rx == 0f || ry == 0f) {
            lineTo(end)
            return
        }
        beginAfterClose()
        val arc = SvgArc(current, end, abs(rx.toDouble()), abs(ry.toDouble()), rotation, largeArc, sweep)
        arc.appendTo(path, current, end)
        markers?.add(end, arc.startDirection, arc.endDirection)
        current = end
    }

    fun close() {
        beginAfterClose()
        val end = requireNotNull(start)
        path.close()
        markers?.line(current, end)
        current = end
        closed = true
    }

    fun finish(): SvgGeometry {
        start?.let { markers?.finishSubpath(it, closed) }
        return SvgGeometry(path, markers?.finish() ?: emptyList())
    }

    private fun beginAfterClose() {
        if (!closed) return
        markers?.continueAfterClose(current)
        closed = false
        path.moveTo(current.x, current.y)
    }

}

private class SvgPathMarkers {
    private class Segment(val end: SvgPoint, val outgoing: Float, val incoming: Float)

    private val markers = ArrayList<SvgMarkerVertex>()
    private val segments = ArrayList<Segment>()
    private var precedingClose = Float.NaN

    fun line(start: SvgPoint, end: SvgPoint) {
        val angle = start.directionTo(end)
        add(end, angle, angle)
    }

    fun add(end: SvgPoint, outgoing: Float, incoming: Float) {
        segments.add(Segment(end, outgoing, incoming))
    }

    fun continueAfterClose(first: SvgPoint) {
        precedingClose = finishSubpath(first, closed = true)
    }

    fun finish(): List<SvgMarkerVertex> {
        if (markers.isNotEmpty()) {
            val last = markers.last().copy(kind = SvgMarkerKind.End)
            if (markers.size == 1) markers.add(last) else markers[markers.lastIndex] = last
        }
        return markers
    }

    fun finishSubpath(first: SvgPoint, closed: Boolean): Float {
        val firstMarkerIndex = markers.size
        var firstOutgoing = 0f
        var incoming = Float.NaN
        var previousDirection = Float.NaN
        var nextDirected = 0
        // Search forward once for each run of zero-length segments. A missing direction
        // borrows from the other end of that segment before falling back to zero degrees.
        for (index in segments.indices) {
            val segment = segments[index]
            val outgoing: Float
            val nextIncoming: Float
            if (segment.outgoing.isNaN()) {
                if (nextDirected <= index) {
                    nextDirected = index + 1
                    while (nextDirected < segments.size && segments[nextDirected].outgoing.isNaN()) {
                        nextDirected++
                    }
                }
                val fromNext = if (nextDirected < segments.size) segments[nextDirected].outgoing else Float.NaN
                // Only borrow from segments that have their own direction.
                outgoing = previousDirection.orDirection { fromNext }.orDirection { 0f }
                nextIncoming = fromNext.orDirection { previousDirection }.orDirection { 0f }
            } else {
                outgoing = segment.outgoing
                nextIncoming = segment.incoming
                previousDirection = nextIncoming
            }
            if (index == 0) {
                firstOutgoing = outgoing
                emitSubpathStart(first, outgoing)
            } else {
                emit(segments[index - 1].end, bisect(incoming, outgoing))
            }
            incoming = nextIncoming
        }
        if (segments.isEmpty()) {
            emitSubpathStart(first, firstOutgoing)
        } else {
            val lastAngle = if (closed) bisect(incoming, firstOutgoing) else incoming
            if (closed && precedingClose.isNaN()) {
                markers[firstMarkerIndex] = markers[firstMarkerIndex].copy(angle = lastAngle)
            }
            emit(segments.last().end, lastAngle)
        }
        segments.clear()
        precedingClose = Float.NaN
        return incoming
    }

    private fun emitSubpathStart(point: SvgPoint, outgoing: Float) {
        if (precedingClose.isNaN()) {
            emit(point, outgoing)
        } else {
            val index = markers.lastIndex
            markers[index] = markers[index].copy(angle = bisect(precedingClose, outgoing))
        }
    }

    private fun emit(point: SvgPoint, angle: Float) {
        val kind = if (markers.isEmpty()) SvgMarkerKind.Start else SvgMarkerKind.Mid
        markers.add(SvgMarkerVertex(point.x, point.y, angle, kind))
    }
}

private inline fun Float.orDirection(fallback: () -> Float) = if (isNaN()) fallback() else this

private fun bisect(incoming: Float, outgoing: Float): Float {
    var difference = outgoing - incoming
    if (difference > 180f) difference -= 360f
    if (difference < -180f) difference += 360f
    val angle = incoming + difference / 2f
    return when {
        angle > 180f -> angle - 360f
        angle < -180f -> angle + 360f
        else -> angle
    }
}

private fun degrees(radians: Double) = (radians * (180.0 / PI)).toFloat()

private class SvgArc(
    start: SvgPoint,
    end: SvgPoint,
    rx: Double,
    ry: Double,
    rotation: Float,
    largeArc: Boolean,
    sweep: Boolean,
) {
    private val axisXX: Double
    private val axisXY: Double
    private val axisYX: Double
    private val axisYY: Double
    private val startCos: Double
    private val startSin: Double
    private val endCos: Double
    private val endSin: Double
    private val sweepAngle: Double
    private val sign = if (sweep) 1.0 else -1.0

    init {
        // SVG 1.1 F.6.5–6.6: work in the ellipse's normalized coordinate system.
        val phi = (rotation % 360f) * (PI / 180.0)
        val cosPhi = cos(phi)
        val sinPhi = sin(phi)
        val dx = (start.x.toDouble() - end.x) / 2.0
        val dy = (start.y.toDouble() - end.y) / 2.0
        val normalizedX = (cosPhi * dx + sinPhi * dy) / rx
        val normalizedY = (-sinPhi * dx + cosPhi * dy) / ry
        val distance = hypot(normalizedX, normalizedY)
        val scale = distance.coerceAtLeast(1.0)
        val halfChord = distance.coerceAtMost(1.0)
        val centerSign = if (largeArc == sweep) -1.0 else 1.0
        val centerOffset = centerSign * sqrt(1.0 - halfChord * halfChord)
        val centerX = centerOffset * (normalizedY / distance)
        val centerY = -centerOffset * (normalizedX / distance)
        startCos = normalizedX / scale - centerX
        startSin = normalizedY / scale - centerY
        endCos = -normalizedX / scale - centerX
        endSin = -normalizedY / scale - centerY
        axisXX = rx * scale * cosPhi
        axisXY = rx * scale * sinPhi
        axisYX = -ry * scale * sinPhi
        axisYY = ry * scale * cosPhi
        val minorAngle = 2.0 * asin(halfChord)
        sweepAngle = sign * (if (largeArc) 2.0 * PI - minorAngle else minorAngle)
    }

    val startDirection: Float get() = tangentAngle(startCos, startSin)
    val endDirection: Float get() = tangentAngle(endCos, endSin)

    fun appendTo(path: Path, start: SvgPoint, end: SvgPoint) {
        // A cubic per quarter turn also handles rotated ellipses on all supported API levels.
        val count = ceil(abs(sweepAngle) / (PI / 2.0)).toInt().coerceAtLeast(1)
        val step = sweepAngle / count
        val controlScale = 4.0 / 3.0 * tan(step / 4.0)
        var x = start.x.toDouble()
        var y = start.y.toDouble()
        var cosine = startCos
        var sine = startSin
        val angle = atan2(startSin, startCos)
        for (index in 1..count) {
            val last = index == count
            val nextAngle = angle + step * index
            val nextCosine = if (last) endCos else cos(nextAngle)
            val nextSine = if (last) endSin else sin(nextAngle)
            val deltaCosine = nextCosine - startCos
            val deltaSine = nextSine - startSin
            val nextX = if (last) end.x.toDouble() else start.x + axisXX * deltaCosine + axisYX * deltaSine
            val nextY = if (last) end.y.toDouble() else start.y + axisXY * deltaCosine + axisYY * deltaSine
            path.cubicTo(
                (x + controlScale * tangentX(cosine, sine)).toFloat().finiteCoordinate(),
                (y + controlScale * tangentY(cosine, sine)).toFloat().finiteCoordinate(),
                (nextX - controlScale * tangentX(nextCosine, nextSine)).toFloat().finiteCoordinate(),
                (nextY - controlScale * tangentY(nextCosine, nextSine)).toFloat().finiteCoordinate(),
                nextX.toFloat().finiteCoordinate(),
                nextY.toFloat().finiteCoordinate(),
            )
            x = nextX
            y = nextY
            cosine = nextCosine
            sine = nextSine
        }
    }

    private fun tangentX(cosine: Double, sine: Double) = -axisXX * sine + axisYX * cosine
    private fun tangentY(cosine: Double, sine: Double) = -axisXY * sine + axisYY * cosine

    private fun tangentAngle(cosine: Double, sine: Double) =
        degrees(atan2(sign * tangentY(cosine, sine), sign * tangentX(cosine, sine)))
}
