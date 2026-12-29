package me.weishu.kernelsu.ui.component.svg

import android.graphics.Canvas
import android.graphics.Matrix
import android.graphics.Paint
import android.graphics.Path
import android.graphics.PathMeasure
import android.graphics.Rect
import android.graphics.RectF
import android.graphics.Typeface
import android.graphics.fonts.Font
import android.graphics.text.PositionedGlyphs
import android.graphics.text.TextRunShaper
import android.icu.text.BreakIterator
import java.text.Bidi
import java.util.Locale

internal class SvgTextOpacityGroup(val alpha: Float)

internal class SvgTextRun(
    val path: Path,
    val style: SvgStyle,
    val opacityGroups: List<SvgTextOpacityGroup>,
) {
    private var glyphs: MutableList<PlacedGlyphs>? = null
    var colorGlyphBounds: RectF? = null
        private set
    var positionedGlyphBounds: RectF? = null
        private set

    fun addGlyphs(
        shaped: PositionedGlyphs,
        transform: Matrix,
        paint: Paint,
        colorFonts: MutableMap<Font, Boolean>,
        bounds: RectF,
    ) {
        val count = shaped.glyphCount()
        var start = 0
        while (start < count) {
            val font = shaped.getFont(start)
            var end = start + 1
            while (end < count && shaped.getFont(end) === font) end++
            val colored = colorFonts.getOrPut(font) { isColorFont(font) }
            val ids = IntArray(end - start)
            val positions = FloatArray(ids.size * 2)
            for (index in start until end) {
                val offset = index - start
                ids[offset] = shaped.getGlyphId(index)
                val x = shaped.getGlyphX(index)
                val y = shaped.getGlyphY(index)
                positions[offset * 2] = x
                positions[offset * 2 + 1] = y
                font.getGlyphBounds(ids[offset], paint, bounds)
                if (!bounds.isEmpty) {
                    bounds.offset(x, y)
                    transform.mapRect(bounds)
                    if (colored) {
                        colorGlyphBounds?.union(bounds) ?: run { colorGlyphBounds = RectF(bounds) }
                    } else {
                        positionedGlyphBounds?.union(bounds) ?: run { positionedGlyphBounds = RectF(bounds) }
                    }
                }
            }
            val draws = glyphs ?: ArrayList<PlacedGlyphs>().also { glyphs = it }
            draws.add(PlacedGlyphs(ids, positions, font, Matrix(transform), paint.textSize, paint.isLinearText, colored))
            start = end
        }
    }

    fun drawColorGlyphs(canvas: Canvas, alpha: Int) {
        if (colorGlyphBounds == null || alpha == 0) return
        drawGlyphs(canvas, Paint(Paint.ANTI_ALIAS_FLAG or Paint.FILTER_BITMAP_FLAG).apply { this.alpha = alpha }, colored = true)
    }

    fun drawPositionedGlyphs(canvas: Canvas, paint: Paint) {
        if (positionedGlyphBounds == null) return
        drawGlyphs(canvas, Paint(paint), colored = false)
    }

    private fun drawGlyphs(canvas: Canvas, paint: Paint, colored: Boolean) {
        val draws = glyphs ?: return
        val shader = paint.shader
        val shaderMatrix = shader?.let { Matrix().apply { it.getLocalMatrix(this) } }
        val inverse = shader?.let { Matrix() }
        paint.isSubpixelText = true
        try {
            for (draw in draws) {
                if (draw.colored != colored) continue
                paint.textSize = draw.size
                paint.isLinearText = draw.linear
                if (shader != null && inverse != null && draw.transform.invert(inverse)) {
                    // Keep SVG paint coordinates fixed while positioning the glyph on the canvas.
                    if (shaderMatrix != null) inverse.preConcat(shaderMatrix)
                    shader.setLocalMatrix(inverse)
                }
                val save = canvas.save()
                try {
                    canvas.concat(draw.transform)
                    canvas.drawGlyphs(draw.ids, 0, draw.positions, 0, draw.ids.size, draw.font, paint)
                } finally {
                    canvas.restoreToCount(save)
                }
            }
        } finally {
            shader?.setLocalMatrix(shaderMatrix)
        }
    }
}

private class PlacedGlyphs(
    val ids: IntArray,
    val positions: FloatArray,
    val font: Font,
    val transform: Matrix,
    val size: Float,
    val linear: Boolean,
    val colored: Boolean,
)

private fun isColorFont(font: Font): Boolean {
    // Read the public font buffer's OpenType table directory, including collection faces.
    val data = font.buffer
    val header = if (data.getInt(0) == 0x74746366) data.getInt(12 + font.ttcIndex * 4) else 0 // ttcf
    val tables = data.getShort(header + 4).toInt() and 0xffff
    for (index in 0 until tables) {
        when (data.getInt(header + 12 + index * 16)) {
            0x43424454, 0x73626978, 0x434f4c52 -> return true // CBDT, sbix, COLR
        }
    }
    return false
}

internal fun svgText(
    node: SvgNode,
    style: SvgStyle,
    viewport: SvgViewport,
    resolve: (SvgNode, SvgStyle) -> SvgStyle,
    textForId: (String) -> String? = { null },
    forClip: Boolean = false,
    pathForId: (String) -> Path?,
): List<SvgTextRun> = SvgTextLayout(viewport, resolve, textForId, pathForId, forClip).layout(node, style)

private const val MAX_TEXT_CHARACTERS = 8_192
private const val MAX_TEXT_SOURCE_UNITS = 65_536
private const val MAX_TEXT_PATH_STEPS = 16_384
private const val MAX_TEXT_FONT_SIZE = 16_384f
private val lengthListSeparator = Regex("[ ,\\t\\r\\n]+")
private val familyNamePattern = Regex("(?:^|,)\\s*(?:\"([^\"]*)\"|'([^']*)'|([^,]+))")
private val emptyTextLengths = FloatArray(0)

private class SvgTextLayout(
    private val viewport: SvgViewport,
    private val resolve: (SvgNode, SvgStyle) -> SvgStyle,
    private val textForId: (String) -> String?,
    private val pathForId: (String) -> Path?,
    private val forClip: Boolean,
) {
    private val text = StringBuilder()
    private val characters = ArrayList<TextCharacter>()
    private val adjustments = ArrayList<TextLengthAdjustment>()
    private val fragments = ArrayList<TextFragment>()
    private val fonts = HashMap<TextFont, Paint>()
    private val curves = HashMap<String, TextCurve>()
    private val colorFonts = HashMap<Font, Boolean>()
    private var pendingSpace: TextScope? = null
    private var sourceUnits = 0
    private var pathSteps = 0

    fun layout(node: SvgNode, style: SvgStyle): List<SvgTextRun> {
        collect(node, style, null)
        if (characters.isEmpty()) return emptyList()
        val units = CharArray(text.length) { text[it] }
        val pieces = ArrayList<TextPiece>()
        val chunks = ArrayList<TextChunk>()
        val breaks = lazy { BreakIterator.getCharacterInstance(Locale.ROOT).apply { setText(String(units)) } }
        val advances = lazy { FloatArray(units.size) }
        var first = 0
        while (first < characters.size) {
            val origin = characters[first]
            var end = first + 1
            while (end < characters.size && !characters[end].startsChunkAfter(origin)) end++
            val from = pieces.size
            shapeChunk(units, first, end, breaks, advances, pieces)
            chunks.add(TextChunk(from, pieces.size, origin))
            first = end
        }
        for (adjustment in adjustments) adjustment.apply(pieces)
        return draw(units, pieces, chunks)
    }

    private fun collect(node: SvgNode, style: SvgStyle, parent: TextScope?) {
        if (style["display"] == "none") return
        val font = TextFont(style)
        require(font.size in 0f..MAX_TEXT_FONT_SIZE) { "SVG text font size exceeds its limit" }
        val paint = fonts.getOrPut(font, font::paint)
        val positions = TextPositions(node, viewport, font.size, parent?.positions)
        val textLength = svgLength(node["textLength"], viewport.width, Float.NaN, font.size)
        val adjustment = if (textLength.isNaN()) {
            null
        } else {
            require(textLength >= 0f) { "Invalid SVG textLength" }
            TextLengthAdjustment(textLength, node["lengthAdjust"] == "spacingAndGlyphs", parent?.adjustment)
        }
        val onPath = if (node.name == "textPath") {
            val id = svgHref(node["href"]) ?: return
            val curve = curves[id] ?: TextCurve(pathForId(id) ?: return) {
                require(++pathSteps <= MAX_TEXT_PATH_STEPS) { "SVG text path work exceeds its limit" }
            }.also { curves[id] = it }
            if (curve.length <= 0f) return
            TextOnPath(curve, svgLength(node["startOffset"], curve.length, fontSize = font.size))
        } else {
            parent?.onPath
        }
        val dominant = when (val value = style["dominant-baseline"]) {
            null, "auto", "use-script", "no-change", "reset-size" -> parent?.dominant ?: "alphabetic"
            else -> value
        }
        val alignment = when (val value = style["alignment-baseline"]) {
            null, "auto", "baseline" -> dominant
            else -> value
        }
        val lineHeight = parent?.lineHeight ?: font.size
        val shift = baselineShift(style["baseline-shift"], font.size, parent?.paint?.textSize, lineHeight)
        val baseline = when {
            parent == null -> baselineOffset(alignment, paint)
            dominant != parent.dominant -> {
                parent.baseline + baselineOffset(alignment, paint) - baselineOffset(parent.dominant, parent.paint)
            }
            paint === parent.paint -> parent.baseline
            else -> parent.baseline + baselineOffset(alignment, paint) - baselineOffset(alignment, parent.paint)
        }
        val opacityGroups = parent?.opacityGroups.orEmpty()
        val alpha = if (forClip || parent == null) 1f else svgLength(style["opacity"], 1f, 1f).coerceIn(0f, 1f)
        val shiftedBaseline = baseline - shift
        val scope = TextScope(
            style = style,
            paint = paint,
            positions = if (positions.isEmpty) positions.parent else positions,
            adjustment = adjustment ?: parent?.adjustment,
            onPath = onPath,
            preserveSpace = when (style["white-space"]) {
                "pre", "pre-wrap", "break-spaces" -> true
                "nowrap", "pre-line" -> false
                else -> style["xml:space"] == "preserve"
            },
            dominant = dominant,
            lineHeight = lineHeight,
            baseline = shiftedBaseline,
            opacityGroups = if (alpha < 1f) opacityGroups + SvgTextOpacityGroup(alpha) else opacityGroups,
            decorations = if (forClip) null else textDecorations(style, paint, shiftedBaseline, parent?.decorations),
            kerning = font.kerning ?: 0f,
            visible = style["visibility"] != "hidden" && style["visibility"] != "collapse",
        )
        if (node.name == "tref") {
            svgHref(node["href"])?.let(textForId)?.let { collectText(it, scope) }
        } else {
            for (child in node.children) {
                when (child.name) {
                    "#text" -> collectText(child.text, scope)
                    "tspan", "textPath", "tref", "a" -> collect(child, resolve(child, style), scope)
                }
            }
        }
        if (adjustment != null) adjustments.add(adjustment)
    }

    private fun collectText(content: String, scope: TextScope) {
        require(content.length <= MAX_TEXT_SOURCE_UNITS - sourceUnits) { "SVG text source exceeds its limit" }
        sourceUnits += content.length
        var index = 0
        while (index < content.length) {
            val codePoint = content.codePointAt(index)
            index += Character.charCount(codePoint)
            when (codePoint) {
                '\r'.code, '\n'.code -> if (scope.preserveSpace) appendSpace(scope)
                ' '.code, '\t'.code -> if (scope.preserveSpace) {
                    appendSpace(scope)
                } else if (text.isNotEmpty() && pendingSpace == null && text.last() != ' ') {
                    pendingSpace = scope
                }
                else -> {
                    flushSpace()
                    append(codePoint, scope)
                }
            }
        }
    }

    private fun appendSpace(scope: TextScope) {
        flushSpace()
        append(' '.code, scope)
    }

    private fun flushSpace() {
        val scope = pendingSpace ?: return
        pendingSpace = null
        append(' '.code, scope)
    }

    private fun append(codePoint: Int, scope: TextScope) {
        require(characters.size < MAX_TEXT_CHARACTERS) { "SVG text exceeds its character limit" }
        var x = Float.NaN
        var y = Float.NaN
        var dx = Float.NaN
        var dy = Float.NaN
        var rotate = Float.NaN
        var positions = scope.positions
        while (positions != null) {
            val index = positions.index++
            if (x.isNaN()) x = positions.x.getOrElse(index) { Float.NaN }
            if (y.isNaN()) y = positions.y.getOrElse(index) { Float.NaN }
            if (dx.isNaN()) dx = positions.dx.getOrElse(index) { Float.NaN }
            if (dy.isNaN()) dy = positions.dy.getOrElse(index) { Float.NaN }
            if (rotate.isNaN() && positions.rotate.isNotEmpty()) {
                rotate = positions.rotate[index.coerceAtMost(positions.rotate.lastIndex)]
            }
            positions = positions.parent
        }
        characters.add(TextCharacter(
            offset = text.length,
            scope = scope,
            x = x,
            y = if (scope.onPath == null) y else Float.NaN,
            dx = if (dx.isNaN()) 0f else dx,
            dy = if (dy.isNaN()) 0f else dy,
            rotate = if (rotate.isNaN()) 0f else rotate % 360f,
        ))
        text.appendCodePoint(codePoint)
    }

    private fun shapeChunk(
        content: CharArray,
        first: Int,
        end: Int,
        breaks: Lazy<BreakIterator>,
        advances: Lazy<FloatArray>,
        pieces: MutableList<TextPiece>,
    ) {
        val origin = characters[first]
        val endOffset = if (end == characters.size) content.size else characters[end].offset
        val rtl = origin.scope.style["direction"] == "rtl"
        val bidiOverride = origin.scope.style["unicode-bidi"] == "bidi-override"
        val bidi = if (!bidiOverride && (rtl || Bidi.requiresBidi(content, origin.offset, endOffset))) {
            val direction = if (rtl) Bidi.DIRECTION_RIGHT_TO_LEFT else Bidi.DIRECTION_LEFT_TO_RIGHT
            Bidi(content, origin.offset, null, 0, endOffset - origin.offset, direction)
        } else {
            null
        }
        fun levelAt(index: Int): Int = bidi?.getLevelAt(characters[index].offset - origin.offset) ?: if (rtl) 1 else 0

        var index = first
        while (index < end) {
            val start = index
            val scope = characters[start].scope
            val level = levelAt(start)
            val runRtl = level and 1 != 0
            val spacing = scope.onPath != null || scope.kerning != 0f || scope.adjustment?.needsGlyphSpacing == true
            var split = characters[start].rotate != 0f || spacing
            var after = start + 1
            while (after < end && characters[after].scope === scope && levelAt(after) == level) {
                val character = characters[after]
                split = split || character.dx != 0f || character.dy != 0f || character.rotate != 0f
                after++
            }
            val contextStart = characters[start].offset
            val contextEnd = if (after == end) endOffset else characters[after].offset
            val contextCount = contextEnd - contextStart
            val runAdvances = if (split && after - start > 1) advances.value else null
            val runWidth = scope.paint.getTextRunAdvances(
                content, contextStart, contextCount, contextStart, contextCount, runRtl, runAdvances, contextStart,
            )
            val fragment = fragments.lastOrNull()?.takeIf { it.scope === scope }
                ?: TextFragment(scope).also(fragments::add)
            while (index < after) {
                val character = characters[index]
                var next = after
                var width = runWidth
                if (runAdvances != null) {
                    val perGlyph = spacing || character.rotate != 0f
                    val clusterEnd = if (perGlyph) breaks.value.following(character.offset) else contextEnd
                    width = runAdvances[character.offset]
                    next = index + 1
                    while (next < after) {
                        val following = characters[next]
                        val advance = runAdvances[following.offset]
                        // A zero-advance continuation can belong to the previous shaped glyph, as in lam-alef.
                        if (advance != 0f && (following.offset >= clusterEnd || following.dx != 0f ||
                            following.dy != 0f || following.rotate != character.rotate)
                        ) break
                        width += advance
                        next++
                    }
                }
                require(width.isFinite()) { "Invalid SVG text advance" }
                val pieceEnd = if (next == after) contextEnd else characters[next].offset
                val piece = TextPiece(character, pieceEnd, level.toByte(), width, index != first, fragment, contextStart, contextEnd)
                if (next < end) piece.spacing = scope.kerning
                var adjustment = scope.adjustment
                while (adjustment != null) {
                    adjustment.first = minOf(adjustment.first, pieces.size)
                    adjustment.after = pieces.size + 1
                    adjustment = adjustment.parent
                }
                pieces.add(piece)
                index = next
            }
        }
    }

    private fun draw(content: CharArray, pieces: List<TextPiece>, chunks: List<TextChunk>): List<SvgTextRun> {
        val glyphPaint = lazy { Paint(Paint.ANTI_ALIAS_FLAG or Paint.SUBPIXEL_TEXT_FLAG) }
        val glyphBounds = RectF()
        val glyph = Path()
        val transform = Matrix()
        val tangent = Matrix()
        val endpoint = FloatArray(2)
        var x = 0f
        var y = 0f
        var previousPath: TextOnPath? = null
        for (chunk in chunks) {
            val origin = chunk.origin
            val onPath = origin.scope.onPath
            if (onPath !== previousPath) {
                if (onPath == null) {
                    previousPath?.curve?.let { curve ->
                        if (curve.endPoint(endpoint)) {
                            x = endpoint[0]
                            y = endpoint[1]
                        }
                    }
                } else {
                    x = onPath.offset
                    y = 0f
                }
                previousPath = onPath
            }
            if (origin.x.isFinite()) x = origin.x
            if (origin.y.isFinite()) y = origin.y
            x += origin.dx
            y += origin.dy
            var width = 0f
            for (index in chunk.first until chunk.after) width += pieces[index].advance
            val rtl = origin.scope.style["direction"] == "rtl"
            val anchor = when (origin.scope.style["text-anchor"]) {
                "middle" -> -width * 0.5f
                "end" -> if (rtl) 0f else -width
                else -> if (rtl) -width else 0f
            }
            val advanceEnd = x + if (rtl) -width else width
            x += anchor
            for (piece in chunk.visualPieces(pieces)) {
                val character = piece.character
                val scope = character.scope
                if (piece.rtl) x += piece.spacing
                if (piece.hasRelativePosition) {
                    x += piece.dx
                    y += character.dy
                }
                val baseline = y + scope.baseline
                val midpoint = piece.width * 0.5f
                require(x.isFinite() && baseline.isFinite() && piece.scale.isFinite()) { "Invalid SVG text position" }
                if (scope.visible && scope.paint.textSize > 0f && piece.scale > 0f &&
                    (onPath == null || onPath.curve.matrixAt(x + midpoint, tangent))
                ) {
                    transform.setScale(piece.scale, 1f)
                    transform.postRotate(character.rotate)
                    if (onPath == null) {
                        transform.postTranslate(x, baseline)
                    } else {
                        transform.postTranslate(-midpoint, baseline)
                        transform.postConcat(tangent)
                    }
                    val fragment = piece.fragment
                    val needsNativeShaping = piece.hasNonAscii(content)
                    val contextual = needsNativeShaping && piece.rtl && piece.hasShapingContext
                    val shaped = if (needsNativeShaping) piece.shape(content, contextual) else null
                    val useNativeGlyphs = contextual || (shaped != null && (0 until shaped.glyphCount()).any { index ->
                        val font = shaped.getFont(index)
                        colorFonts.getOrPut(font) { isColorFont(font) }
                    })
                    if (!useNativeGlyphs) {
                        glyph.rewind()
                        piece.outline(content, glyph)
                        if (!glyph.isEmpty) fragment.glyphs.path.addPath(glyph, transform)
                    }
                    if (useNativeGlyphs && shaped != null) {
                        val paint = glyphPaint.value
                        paint.textSize = scope.paint.textSize
                        paint.isLinearText = scope.paint.isLinearText
                        fragment.glyphs.addGlyphs(shaped, transform, paint, colorFonts, glyphBounds)
                    }
                    if (scope.decorations != null) {
                        val left = if (piece.rtl) -piece.spacing else 0f
                        val right = piece.width + if (piece.rtl) 0f else piece.spacing
                        if (right > left) {
                            fragment.decorate(left, right, x, y, piece.scale, transform, onPath != null || character.rotate != 0f)
                        }
                    }
                }
                x += piece.width
                if (!piece.rtl) x += piece.spacing
            }
            x = advanceEnd
        }
        return buildList {
            // Bidi controls positions. Paint in document order so each opacity group stays contiguous.
            for (fragment in fragments) fragment.appendRuns(this)
        }
    }
}

private class TextPositions(node: SvgNode, viewport: SvgViewport, fontSize: Float, val parent: TextPositions?) {
    val x = textLengths(node["x"], viewport.width, fontSize)
    val y = textLengths(node["y"], viewport.height, fontSize)
    val dx = textLengths(node["dx"], viewport.width, fontSize)
    val dy = textLengths(node["dy"], viewport.height, fontSize)
    val rotate = svgNumbers(node["rotate"]).also { require(it.size <= MAX_TEXT_CHARACTERS) }
    val isEmpty: Boolean get() = x.isEmpty() && y.isEmpty() && dx.isEmpty() && dy.isEmpty() && rotate.isEmpty()
    var index = 0
}

private fun textLengths(value: String?, relative: Float, fontSize: Float): FloatArray {
    if (value.isNullOrBlank()) return emptyTextLengths
    val tokens = value.trim().split(lengthListSeparator, limit = MAX_TEXT_CHARACTERS + 1)
    require(tokens.size <= MAX_TEXT_CHARACTERS) { "SVG text position list exceeds its limit" }
    return FloatArray(tokens.size) { svgLength(tokens[it], relative, Float.NaN, fontSize) }
}

private class TextScope(
    val style: SvgStyle,
    val paint: Paint,
    val positions: TextPositions?,
    val adjustment: TextLengthAdjustment?,
    val onPath: TextOnPath?,
    val preserveSpace: Boolean,
    val dominant: String,
    val lineHeight: Float,
    val baseline: Float,
    val opacityGroups: List<SvgTextOpacityGroup>,
    val decorations: TextDecorations?,
    val kerning: Float,
    val visible: Boolean,
)

private class TextCharacter(
    val offset: Int,
    val scope: TextScope,
    val x: Float,
    val y: Float,
    val dx: Float,
    val dy: Float,
    val rotate: Float,
) {
    fun startsChunkAfter(first: TextCharacter): Boolean = !x.isNaN() || !y.isNaN() || scope.onPath !== first.scope.onPath
}

private class TextPiece(
    val character: TextCharacter,
    val end: Int,
    val level: Byte,
    var width: Float,
    val hasRelativePosition: Boolean,
    val fragment: TextFragment,
    private val contextStart: Int,
    private val contextEnd: Int,
) {
    var scale = 1f
    var dx = if (hasRelativePosition) character.dx else 0f
    var spacing = 0f
    var adjustedBy: TextLengthAdjustment? = null
    val rtl: Boolean get() = level.toInt() and 1 != 0
    val advance: Float get() = width + spacing + dx
    val hasShapingContext: Boolean get() = character.offset != contextStart || end != contextEnd

    fun hasNonAscii(content: CharArray): Boolean {
        for (index in character.offset until end) if (content[index] > '\u007f') return true
        return false
    }

    fun shape(content: CharArray, contextual: Boolean): PositionedGlyphs {
        val start = character.offset
        val before = if (contextual) contextStart else start
        val after = if (contextual) contextEnd else end
        return TextRunShaper.shapeTextRun(content, start, end - start, before, after - before, 0f, 0f, rtl, character.scope.paint)
    }

    fun outline(content: CharArray, path: Path) {
        val scope = character.scope
        val start = character.offset
        // Paint infers paragraph direction. Supply a zero-width directional mark for RTL runs.
        when {
            scope.style["unicode-bidi"] == "bidi-override" -> {
                val control = if (scope.style["direction"] == "rtl") '\u202E' else '\u202D'
                val overridden = control + String(content, start, end - start) + '\u202C'
                scope.paint.getTextPath(overridden, 0, overridden.length, 0f, 0f, path)
            }
            rtl && !Bidi.requiresBidi(content, start, end) -> {
                val directed = '\u200F' + String(content, start, end - start)
                scope.paint.getTextPath(directed, 0, directed.length, 0f, 0f, path)
            }
            else -> scope.paint.getTextPath(content, start, end - start, 0f, 0f, path)
        }
    }
}

private class TextFragment(val scope: TextScope) {
    val glyphs = SvgTextRun(Path(), scope.style, scope.opacityGroups)
    private val underline = scope.decorations?.underline?.let { DecorationPath(it, scope.opacityGroups) }
    private val overline = scope.decorations?.overline?.let { DecorationPath(it, scope.opacityGroups) }
    private val strike = scope.decorations?.strike?.let { DecorationPath(it, scope.opacityGroups) }

    fun decorate(left: Float, right: Float, x: Float, y: Float, scale: Float, transform: Matrix, rotated: Boolean) {
        underline?.add(left, right, x, y, scale, scope.baseline, transform, rotated)
        overline?.add(left, right, x, y, scale, scope.baseline, transform, rotated)
        strike?.add(left, right, x, y, scale, scope.baseline, transform, rotated)
    }

    fun appendRuns(runs: MutableList<SvgTextRun>) {
        underline?.appendRun(runs)
        overline?.appendRun(runs)
        if (!glyphs.path.isEmpty || glyphs.colorGlyphBounds != null || glyphs.positionedGlyphBounds != null) runs.add(glyphs)
        strike?.appendRun(runs)
    }
}

private class TextDecoration(val style: SvgStyle, val top: Float, val thickness: Float, val baseline: Float)

private class TextDecorations(
    val underline: TextDecoration?,
    val overline: TextDecoration?,
    val strike: TextDecoration?,
)

private fun textDecorations(style: SvgStyle, paint: Paint, baseline: Float, parent: TextDecorations?): TextDecorations? {
    val value = style["text-decoration"]
    if (value == null || value == "none") return parent
    val lines = value.split(lengthListSeparator)
    val underline = if ("underline" in lines) {
        TextDecoration(style, paint.underlinePosition, paint.underlineThickness, baseline)
    } else parent?.underline
    val overline = if ("overline" in lines) {
        TextDecoration(style, paint.ascent(), paint.underlineThickness, baseline)
    } else parent?.overline
    val strike = if ("line-through" in lines) {
        TextDecoration(style, paint.strikeThruPosition, paint.strikeThruThickness, baseline)
    } else parent?.strike
    return TextDecorations(underline, overline, strike)
}

private class DecorationPath(private val decoration: TextDecoration, groups: List<SvgTextOpacityGroup>) {
    private val run = SvgTextRun(Path(), decoration.style, groups)
    private val segment = RectF()
    private var rotatedPath: Path? = null

    fun add(left: Float, right: Float, x: Float, y: Float, scale: Float, baseline: Float, transform: Matrix, rotated: Boolean) {
        if (decoration.thickness <= 0f) return
        if (rotated) {
            val shape = rotatedPath ?: Path().also { rotatedPath = it }
            shape.rewind()
            val top = decoration.top + decoration.baseline - baseline
            shape.addRect(left / scale, top, right / scale, top + decoration.thickness, Path.Direction.CW)
            run.path.addPath(shape, transform)
        } else {
            val top = y + decoration.baseline + decoration.top
            val start = x + left
            val end = x + right
            if (!segment.isEmpty && top == segment.top && start <= segment.right && end >= segment.left) {
                segment.left = minOf(segment.left, start)
                segment.right = maxOf(segment.right, end)
            } else {
                flush()
                segment.set(start, top, end, top + decoration.thickness)
            }
        }
    }

    fun appendRun(runs: MutableList<SvgTextRun>) {
        flush()
        if (!run.path.isEmpty) runs.add(run)
    }

    private fun flush() {
        if (segment.isEmpty) return
        run.path.addRect(segment, Path.Direction.CW)
        segment.setEmpty()
    }
}

private class TextChunk(val first: Int, val after: Int, val origin: TextCharacter) {
    fun visualPieces(pieces: List<TextPiece>): List<TextPiece> {
        val logical = pieces.subList(first, after)
        if (logical.size <= 1 || logical.none { it.rtl }) return logical
        val levels = ByteArray(logical.size) { logical[it].level }
        val visual = logical.toTypedArray()
        Bidi.reorderVisually(levels, 0, visual, 0, visual.size)
        return visual.asList()
    }
}

private class TextLengthAdjustment(val length: Float, val stretch: Boolean, val parent: TextLengthAdjustment?) {
    val needsGlyphSpacing: Boolean = !stretch || parent?.needsGlyphSpacing == true
    var first = Int.MAX_VALUE
    var after = 0

    fun apply(pieces: List<TextPiece>) {
        if (first >= after) return
        var natural = pieces[first].width
        var gaps = 0
        for (index in first + 1 until after) {
            val previous = pieces[index - 1]
            val piece = pieces[index]
            natural += previous.spacing + piece.width + piece.dx
            if (canAddGap(previous, piece)) gaps++
        }
        if (stretch && natural > 0f) {
            val factor = length / natural
            require(factor.isFinite() && factor >= 0f) { "Invalid SVG text stretch" }
            for (index in first until after) {
                val piece = pieces[index]
                piece.scale *= factor
                piece.width *= factor
                if (index > first) piece.dx *= factor
                if (index + 1 < after) piece.spacing *= factor
            }
        } else if (!stretch && gaps > 0) {
            val spacing = (length - natural) / gaps
            for (index in first + 1 until after) {
                val previous = pieces[index - 1]
                if (canAddGap(previous, pieces[index])) previous.spacing += spacing
            }
        }
        for (index in first until after) pieces[index].adjustedBy = this
    }

    private fun canAddGap(previous: TextPiece, next: TextPiece): Boolean = next.hasRelativePosition &&
        (previous.adjustedBy == null || previous.adjustedBy !== next.adjustedBy)
}

private class TextOnPath(val curve: TextCurve, val offset: Float)

private class TextCurve(private val path: Path, private val step: () -> Unit) {
    private val measure = PathMeasure(path, false)
    private var contourStart = 0f
    val length: Float

    init {
        var total = 0f
        do {
            step()
            total += measure.length
        } while (measure.nextContour())
        require(total.isFinite()) { "Invalid SVG text path length" }
        length = total
        measure.setPath(path, false)
    }

    fun matrixAt(distance: Float, matrix: Matrix): Boolean = seek(distance) && measure.getMatrix(
        distance - contourStart,
        matrix,
        PathMeasure.POSITION_MATRIX_FLAG or PathMeasure.TANGENT_MATRIX_FLAG,
    )

    fun endPoint(position: FloatArray): Boolean = seek(length) && measure.getPosTan(length - contourStart, position, null)

    private fun seek(distance: Float): Boolean {
        if (distance < 0f || distance > length) return false
        if (distance < contourStart) {
            step()
            measure.setPath(path, false)
            contourStart = 0f
        }
        while (measure.length <= 0f || distance > contourStart + measure.length) {
            val previous = measure.length
            step()
            if (!measure.nextContour()) return false
            contourStart += previous
        }
        return true
    }
}

private data class TextFont(
    val family: String?,
    val size: Float,
    val weight: Int,
    val italic: Boolean,
    val geometricPrecision: Boolean,
    val letterSpacing: Float,
    val wordSpacing: Float,
    val kerning: Float?,
) {
    constructor(style: SvgStyle, size: Float = svgLength(style["font-size"], 16f, 16f)) : this(
        family = style["font-family"],
        size = size,
        weight = when (val value = style["font-weight"]) {
            "bold", "bolder" -> 700
            "lighter" -> 300
            else -> value?.toIntOrNull()?.coerceIn(1, 1000) ?: 400
        },
        italic = style["font-style"] == "italic" || style["font-style"] == "oblique",
        geometricPrecision = style["text-rendering"].equals("geometricPrecision", ignoreCase = true),
        letterSpacing = svgLength(style["letter-spacing"], size, fontSize = size),
        wordSpacing = svgLength(style["word-spacing"], size, fontSize = size),
        kerning = if (style["font-kerning"] == "none") 0f else {
            svgLength(style["kerning"], size, Float.NaN, size).takeUnless(Float::isNaN)
        },
    )

    fun paint(): Paint = Paint(Paint.ANTI_ALIAS_FLAG or Paint.SUBPIXEL_TEXT_FLAG).apply {
        typeface = Typeface.create(textTypeface(family), weight, italic)
        textSize = size
        if (geometricPrecision) isLinearText = true
        if (size > 0f) {
            val spacing = this@TextFont.letterSpacing / size
            require(spacing.isFinite()) { "Invalid SVG letter spacing" }
            this.letterSpacing = spacing
        }
        wordSpacing = this@TextFont.wordSpacing
        if (kerning != null) fontFeatureSettings = "'kern' 0"
    }
}

private fun textTypeface(family: String?): Typeface {
    if (family == null) return Typeface.DEFAULT
    for (match in familyNamePattern.findAll(family)) {
        val name = (match.groups[1]?.value ?: match.groups[2]?.value ?: match.groups[3]?.value.orEmpty())
            .trim().lowercase(Locale.ROOT)
        when (name) {
            "sans-serif", "system-ui", "arial", "helvetica" -> return Typeface.SANS_SERIF
            "serif" -> return Typeface.SERIF
            "monospace" -> return Typeface.MONOSPACE
        }
        val candidate = Typeface.create(name, Typeface.NORMAL)
        if (candidate != Typeface.DEFAULT) return candidate
    }
    return Typeface.DEFAULT
}

private fun baselineOffset(baseline: String, paint: Paint): Float = when (baseline) {
    "middle" -> {
        val bounds = Rect()
        paint.getTextBounds("x", 0, 1, bounds)
        bounds.height() * 0.5f
    }
    "central" -> -(paint.ascent() + paint.descent()) * 0.5f
    "hanging" -> -paint.ascent() * 0.8f
    "mathematical" -> -paint.ascent() * 0.5f
    "text-top", "text-before-edge", "before-edge" -> -paint.ascent()
    "ideographic", "text-bottom", "text-after-edge", "after-edge" -> -paint.descent()
    else -> 0f
}

private fun baselineShift(value: String?, size: Float, parentSize: Float?, lineHeight: Float): Float = when (value) {
    null, "baseline" -> 0f
    "sub" -> -(parentSize ?: size) * 0.2f
    "super" -> (parentSize ?: size) * 0.35f
    else -> svgLength(value, lineHeight, fontSize = size)
}
