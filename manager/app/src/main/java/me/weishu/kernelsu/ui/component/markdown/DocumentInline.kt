package me.weishu.kernelsu.ui.component.markdown

import androidx.compose.foundation.Canvas
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.text.BasicText
import androidx.compose.foundation.text.InlineTextContent
import androidx.compose.foundation.text.appendInlineContent
import androidx.compose.runtime.Composable
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.drawBehind
import androidx.compose.ui.draw.drawWithCache
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Rect
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.StrokeCap
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.layout.Layout
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.disabled
import androidx.compose.ui.semantics.role
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.toggleableState
import androidx.compose.ui.state.ToggleableState
import androidx.compose.ui.text.AnnotatedString
import androidx.compose.ui.text.LinkAnnotation
import androidx.compose.ui.text.Placeholder
import androidx.compose.ui.text.PlaceholderVerticalAlign
import androidx.compose.ui.text.SpanStyle
import androidx.compose.ui.text.TextLayoutResult
import androidx.compose.ui.text.TextLinkStyles
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontStyle
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.intl.LocaleList
import androidx.compose.ui.text.rememberTextMeasurer
import androidx.compose.ui.text.style.BaselineShift
import androidx.compose.ui.text.style.ResolvedTextDirection
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextDecoration
import androidx.compose.ui.text.style.TextDirection
import androidx.compose.ui.unit.Constraints
import androidx.compose.ui.unit.LayoutDirection
import androidx.compose.ui.unit.TextUnit
import androidx.compose.ui.unit.constrainHeight
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.em
import com.gallatinapps.syntaxmp.spans.SyntaxTokenSpan
import org.jsoup.nodes.Element
import org.jsoup.nodes.Node
import org.jsoup.nodes.TextNode

private sealed interface InlinePart {
    class Text(val value: String, val style: SpanStyle, val href: String?) : InlinePart
    class Image(val element: Element, val href: String?) : InlinePart
    class Ruby(val base: String, val reading: String, val style: SpanStyle, val href: String?) : InlinePart
    class Check(val checked: Boolean) : InlinePart
    class Anchor(val element: Element) : InlinePart
}

internal data class DocumentTextExclusion(val width: Int, val height: Int, val imageOnLeft: Boolean)

@Composable
internal fun DocumentText(
    nodes: List<Node>,
    renderer: DocumentRenderer,
    style: TextStyle,
    modifier: Modifier = Modifier,
    preserveWhitespace: Boolean = false,
    codeHighlights: Map<TextNode, List<SyntaxTokenSpan>> = emptyMap(),
    exclusion: DocumentTextExclusion? = null,
) {
    val parts = remember(nodes, renderer.palette, preserveWhitespace, codeHighlights) {
        InlineParser(renderer.palette, preserveWhitespace, codeHighlights).parse(nodes)
    }
    if (parts.any { it is InlinePart.Image }) {
        BoxWithConstraints(modifier.fillMaxWidth()) {
            val objects = mutableMapOf<Int, InlineTextContent>()
            val density = LocalDensity.current
            val documentWidth = LocalDocumentWidth.current
            for ((index, part) in parts.withIndex()) {
                if (part !is InlinePart.Image) continue
                val image = rememberDocumentImage(part.element, renderer.baseUrl, renderer.imageSelections, maxWidth, documentWidth, style.color)
                objects[index] = remember(part, renderer, image, density) {
                    val img = if (part.element.normalName() == "picture") part.element.selectFirst("img") else part.element
                    val vertical = when (img?.attr("align")) {
                        "top" -> PlaceholderVerticalAlign.TextTop
                        "middle" -> PlaceholderVerticalAlign.TextCenter
                        "bottom" -> PlaceholderVerticalAlign.TextBottom
                        else -> PlaceholderVerticalAlign.AboveBaseline
                    }
                    val placeholder = with(density) { Placeholder(image.width.toSp(), image.height.toSp(), vertical) }
                    val click = part.href?.let { href -> { renderer.follow(href) } }
                    InlineTextContent(placeholder) {
                        image.Content(onClick = click, modifier = Modifier.fillMaxSize())
                    }
                }
            }
            val imageStyle = remember(parts, style) {
                val onlyImage = parts.filterNot { it is InlinePart.Anchor }.singleOrNull() as? InlinePart.Image
                val align = onlyImage?.element?.let {
                    if (it.normalName() == "picture") it.selectFirst("img") else it
                }?.documentStyle(style)?.textAlign ?: style.textAlign
                // Let each line reserve the height of its image placeholders when badges wrap.
                style.copy(textAlign = align, lineHeight = TextUnit.Unspecified)
            }
            RenderInline(parts, renderer, imageStyle, objects, Modifier.fillMaxWidth(), preserveWhitespace, exclusion)
        }
    } else {
        RenderInline(parts, renderer, style, emptyMap(), modifier, preserveWhitespace, exclusion)
    }
}

@Composable
private fun RenderInline(
    parts: List<InlinePart>,
    renderer: DocumentRenderer,
    style: TextStyle,
    images: Map<Int, InlineTextContent>,
    modifier: Modifier,
    preserveWhitespace: Boolean,
    exclusion: DocumentTextExclusion?,
) {
    val extra = if (parts.none { it is InlinePart.Ruby || it is InlinePart.Check }) emptyMap() else {
        val objects = mutableMapOf<Int, InlineTextContent>()
        val textMeasure = rememberTextMeasurer()
        val density = LocalDensity.current
        for ((index, part) in parts.withIndex()) {
            when (part) {
                is InlinePart.Ruby -> {
                    val displayStyle = style.merge(part.style).copy(textAlign = TextAlign.Center)
                    val size = displayStyle.fontSize.takeIf { it.isSp } ?: style.fontSize
                    val baseStyle = displayStyle.copy(fontSize = size, lineHeight = size * 1.2f)
                    val noteStyle = displayStyle.copy(fontSize = size * 0.56f, lineHeight = size * 0.7f)
                    val unit = remember(part, baseStyle, noteStyle, textMeasure, density) {
                        val base = textMeasure.measure(part.base, baseStyle, softWrap = false).size
                        val note = textMeasure.measure(part.reading, noteStyle, softWrap = false).size
                        with(density) {
                            Placeholder(maxOf(base.width, note.width).toSp(), (base.height + note.height).toSp(), PlaceholderVerticalAlign.AboveBaseline)
                        }
                    }
                    objects[index] = InlineTextContent(unit) {
                        Column(Modifier.fillMaxSize(), horizontalAlignment = Alignment.CenterHorizontally, verticalArrangement = Arrangement.Center) {
                            BasicText(part.reading, style = noteStyle, softWrap = false)
                            BasicText(part.base, style = baseStyle, softWrap = false)
                        }
                    }
                }
                is InlinePart.Check -> {
                    objects[index] = InlineTextContent(Placeholder(1.05.em, 1.05.em, PlaceholderVerticalAlign.TextCenter)) {
                        DocumentCheckbox(part.checked, renderer.palette)
                    }
                }
                else -> Unit
            }
        }
        objects
    }
    val annotated = remember(parts, renderer) { annotate(parts, renderer) }
    val inlineContent = remember(images, extra) {
        val objects = when {
            images.isEmpty() -> extra
            extra.isEmpty() -> images
            else -> images + extra
        }
        if (objects.isEmpty()) emptyMap() else objects.mapKeys { it.key.toString() }
    }
    if (exclusion != null && annotated.text.isNotEmpty()) {
        DocumentWrappedText(annotated, renderer, style, inlineContent, exclusion, modifier)
    } else {
        DocumentTextFragment(annotated, renderer, style, inlineContent, modifier, preserveWhitespace)
    }
}

@Composable
private fun DocumentWrappedText(
    annotated: AnnotatedDocument,
    renderer: DocumentRenderer,
    style: TextStyle,
    inlineContent: Map<String, InlineTextContent>,
    exclusion: DocumentTextExclusion,
    modifier: Modifier,
) {
    val layout = if (exclusion.width > 0) {
        val placeholders = remember(annotated.objects, inlineContent) {
            annotated.objects.map { (id, start, end) ->
                AnnotatedString.Range(inlineContent.getValue(id).placeholder, start, end)
            }
        }
        rememberTextMeasurer(cacheSize = 1).measure(
            text = annotated.text,
            style = style,
            placeholders = placeholders,
            constraints = Constraints.fixedWidth(exclusion.width),
        )
    } else null
    val split = if (layout == null) 0 else {
        var line = 0
        while (line < layout.lineCount && layout.getLineTop(line) < exclusion.height) line++
        // An inline image wider than the available space must also clear the float.
        val oversized = layout.placeholderRects.indexOfFirst { it != null && it.width > exclusion.width }
        if (oversized >= 0) line = minOf(line, layout.getLineForOffset(annotated.objects[oversized].start))
        if (line == layout.lineCount) annotated.text.length else layout.getLineStart(line)
    }
    val hasNarrowText = split > 0
    val hasFullText = split < annotated.text.length
    val wrappedStyle = if (hasNarrowText && hasFullText && layout != null) {
        val direction = if (layout.getParagraphDirection(0) == ResolvedTextDirection.Rtl) TextDirection.Rtl else TextDirection.Ltr
        style.copy(textDirection = direction)
    } else style

    Layout(
        modifier = modifier.fillMaxWidth(),
        content = {
            if (hasNarrowText) {
                DocumentTextFragment(annotated, renderer, wrappedStyle, inlineContent, end = split)
            }
            if (hasFullText) {
                DocumentTextFragment(annotated, renderer, wrappedStyle, inlineContent, start = split)
            }
        },
    ) { measurables, constraints ->
        val width = constraints.maxWidth
        val narrow = if (hasNarrowText) measurables.first().measure(Constraints.fixedWidth(exclusion.width)) else null
        val full = if (hasFullText) measurables.last().measure(Constraints.fixedWidth(width)) else null
        val fullTop = maxOf(narrow?.height ?: 0, exclusion.height)
        val height = if (full != null) fullTop + full.height else narrow?.height ?: 0
        layout(width, constraints.constrainHeight(height)) {
            narrow?.place(if (exclusion.imageOnLeft) width - exclusion.width else 0, 0)
            full?.place(0, fullTop)
        }
    }
}

@Composable
private fun DocumentTextFragment(
    annotated: AnnotatedDocument,
    renderer: DocumentRenderer,
    style: TextStyle,
    inlineContent: Map<String, InlineTextContent>,
    modifier: Modifier = Modifier,
    preserveWhitespace: Boolean = false,
    start: Int = 0,
    end: Int = annotated.text.length,
) {
    val text = remember(annotated, start, end) {
        if (start == 0 && end == annotated.text.length) annotated.text
        else {
            // A hard break used as the split is represented by the boundary between the two layouts.
            val textEnd = if (end < annotated.text.length && end > start + 1 && annotated.text[end - 1] == '\n') end - 1 else end
            annotated.text.subSequence(start, textEnd)
        }
    }
    val request = renderer.requestFor(annotated.anchors.keys)
    val offset = request?.let { annotated.anchors[it.destination.element] }?.takeIf {
        it >= start && (it < end || end == annotated.text.length)
    }
    val activeRequest = request.takeIf { offset != null }
    if (text.isEmpty()) {
        if (offset != null) Box(modifier.then(documentAnchor(activeRequest)).height(1.dp))
        return
    }
    val textLayout = remember { mutableStateOf<TextLayoutResult?>(null) }
    val bounds = offset?.let {
        textLayout.value?.takeIf { it.layoutInput.text.text == text.text }?.getCursorRect((it - start).coerceAtMost(text.length))?.inflate(1f)
    }
    BasicText(
        text = text,
        modifier = (if (preserveWhitespace) modifier else modifier.fillMaxWidth())
            .then(documentAnchor(activeRequest, bounds, waitForBounds = true))
            .then(if (annotated.code.isEmpty()) Modifier else Modifier.drawWithCache {
                val layout = textLayout.value?.takeIf { it.layoutInput.text.text == text.text }
                    ?: return@drawWithCache onDrawBehind {}
                val horizontal = 4.dp.toPx()
                val vertical = 1.dp.toPx()
                val radius = CornerRadius(4.dp.toPx())
                val textWidth = size.width
                val backgrounds = buildList {
                    for (range in annotated.code) {
                        val first = maxOf(0, range.first - start)
                        val last = minOf(text.lastIndex, range.last - start)
                        if (first > last) continue
                        val firstLine = layout.getLineForOffset(first)
                        val lastLine = layout.getLineForOffset(last)
                        for (line in firstLine..lastLine) {
                            val start = maxOf(first, layout.getLineStart(line))
                            val end = minOf(last + 1, layout.getLineEnd(line, visibleEnd = true))
                            if (start >= end) continue
                            // A selection path can extend to the line edge at a soft wrap.
                            var left = Float.POSITIVE_INFINITY
                            var right = Float.NEGATIVE_INFINITY
                            for (offset in start until end) {
                                val glyph = layout.getBoundingBox(offset)
                                if (glyph.width <= 0f) continue
                                left = minOf(left, glyph.left)
                                right = maxOf(right, glyph.right)
                            }
                            val top = layout.getLineTop(line) + vertical
                            val bottom = layout.getLineBottom(line) - vertical
                            if (right > left && bottom > top) {
                                add(Rect(left - horizontal, top, minOf(right + horizontal, textWidth), bottom))
                            }
                        }
                    }
                }
                onDrawBehind {
                    for (rect in backgrounds) {
                        drawRoundRect(renderer.palette.inset, rect.topLeft, rect.size, radius)
                    }
                }
            }),
        style = style,
        softWrap = !preserveWhitespace,
        inlineContent = inlineContent,
        onTextLayout = if (annotated.anchors.isEmpty() && annotated.code.isEmpty()) null else { result -> textLayout.value = result },
    )
}

private class AnnotatedDocument(
    val text: AnnotatedString,
    val anchors: Map<Element, Int>,
    val code: List<IntRange>,
    val objects: List<AnnotatedString.Range<String>>,
)

private fun annotate(parts: List<InlinePart>, renderer: DocumentRenderer): AnnotatedDocument {
    val anchors = mutableMapOf<Element, Int>()
    val code = mutableListOf<IntRange>()
    var objects: MutableList<AnnotatedString.Range<String>>? = null
    val text = AnnotatedString.Builder()
    fun appendObject(index: Int, label: String) {
        val id = index.toString()
        val start = text.length
        text.appendInlineContent(id, label)
        val ranges = objects ?: mutableListOf<AnnotatedString.Range<String>>().also { objects = it }
        ranges.add(AnnotatedString.Range(id, start, text.length))
    }
    var link: String? = null
    var linkStart = 0
    fun linkTo(href: String?) {
        if (link == href) return
        link?.takeIf { linkStart < text.length }?.let { target ->
            text.addLink(
                LinkAnnotation.Clickable(
                    tag = target,
                    styles = TextLinkStyles(style = SpanStyle(color = renderer.palette.link, textDecoration = TextDecoration.Underline)),
                    linkInteractionListener = { renderer.follow(target) },
                ),
                linkStart, text.length,
            )
        }
        link = href
        linkStart = text.length
    }
    for ((index, part) in parts.withIndex()) {
        when (part) {
            is InlinePart.Text -> {
                linkTo(part.href)
                val start = text.length
                text.append(part.value)
                val style = if (part.style.background == renderer.palette.inset && start < text.length) {
                    val previous = code.lastOrNull()
                    if (previous != null && previous.last + 1 == start) code[code.lastIndex] = previous.first until text.length
                    else code.add(start until text.length)
                    part.style.copy(background = Color.Unspecified)
                } else part.style
                if (style != SpanStyle()) text.addStyle(style, start, text.length)
            }
            is InlinePart.Anchor -> anchors.putIfAbsent(part.element, text.length)
            is InlinePart.Image -> {
                linkTo(null)
                val element = if (part.element.normalName() == "picture") part.element.selectFirst("img") else part.element
                appendObject(index, element?.attr("alt")?.takeIf(String::isNotBlank) ?: "\uFFFC")
            }
            is InlinePart.Ruby -> {
                linkTo(part.href)
                appendObject(index, part.base)
            }
            is InlinePart.Check -> {
                linkTo(null)
                appendObject(index, if (part.checked) "\u2611" else "\u2610")
            }
        }
    }
    linkTo(null)
    return AnnotatedDocument(text.toAnnotatedString(), anchors, code, objects.orEmpty())
}

@Composable
private fun DocumentCheckbox(checked: Boolean, palette: DocumentPalette) {
    Canvas(Modifier.fillMaxSize().semantics {
        role = Role.Checkbox
        toggleableState = if (checked) ToggleableState.On else ToggleableState.Off
        disabled()
    }) {
        val width = size.minDimension * 0.82f
        val inset = (size.minDimension - width) / 2f
        val origin = Offset(inset, inset)
        val radius = CornerRadius(2.dp.toPx())
        val strokeWidth = 1.dp.toPx()
        if (checked) {
            drawRoundRect(palette.link, origin, Size(width, width), radius)
            val start = origin + Offset(width * 0.22f, width * 0.5f)
            val join = origin + Offset(width * 0.43f, width * 0.7f)
            val end = origin + Offset(width * 0.8f, width * 0.28f)
            val check = if (palette.dark) Color.Black else Color.White
            drawLine(check, start, join, strokeWidth, StrokeCap.Round)
            drawLine(check, join, end, strokeWidth, StrokeCap.Round)
        } else {
            drawRoundRect(palette.muted, origin, Size(width, width), radius, style = Stroke(strokeWidth))
        }
    }
}

internal fun Modifier.drawLeadingBorder(color: Color): Modifier = drawBehind {
    val width = 3.dp.toPx()
    val x = if (layoutDirection == LayoutDirection.Ltr) 0f else size.width - width
    drawRect(color, Offset(x, 0f), Size(width, size.height))
}

private class InlineParser(
    private val palette: DocumentPalette,
    private val preserveWhitespace: Boolean,
    private val codeHighlights: Map<TextNode, List<SyntaxTokenSpan>>,
) {
    private val parts = mutableListOf<InlinePart>()
    private var pendingSpace: InlinePart.Text? = null
    private var lineStarted = false

    fun parse(nodes: List<Node>): List<InlinePart> {
        for (node in nodes) visit(node, SpanStyle(), null, 0)
        if (preserveWhitespace) {
            // A fenced block's final line terminator must not create a phantom Compose line.
            val last = parts.indexOfLast { it !is InlinePart.Anchor }
            val tail = parts.getOrNull(last) as? InlinePart.Text
            if (tail != null && tail.value.endsWith('\n')) {
                parts[last] = InlinePart.Text(tail.value.dropLast(1), tail.style, tail.href)
            }
        }
        return parts
    }

    private fun visit(node: Node, inherited: SpanStyle, href: String?, quoteDepth: Int) {
        if (node is TextNode) {
            val tokens = codeHighlights[node]
            if (tokens == null) append(node.wholeText, inherited, href)
            else appendHighlightedCode(node.wholeText, tokens, inherited, href)
            return
        }
        if (node !is Element) return
        anchor(node)
        val tag = node.normalName()
        val syntaxClass = if (preserveWhitespace && node.hasAttr("class")) {
            node.classNames().firstOrNull { it.startsWith("pl-") }
        } else null
        val formatted = inlineStyle(node, inherited)
        val style = if (syntaxClass == null) formatted else formatted.withDocumentSyntax(syntaxClass, palette.dark, node)
        val link = if (tag == "a") node.attr("href").takeIf(String::isNotBlank) else href
        if (syntaxClass == "pl-c2") append("^M", style, link)
        when (tag) {
            "br" -> {
                pendingSpace = null
                parts.add(InlinePart.Text("\n", style, link))
                lineStarted = false
            }
            "wbr" -> parts.add(InlinePart.Text("\u200B", style, link))
            "img", "picture", "svg" -> {
                val pictureLink = if (tag == "picture") {
                    node.children().forEach(::anchor)
                    node.selectFirst("a.image-link[href]")?.attr("href")
                } else null
                appendObject(InlinePart.Image(node, link ?: pictureLink))
            }
            "input" -> if (node.attr("type").equals("checkbox", ignoreCase = true)) {
                appendObject(InlinePart.Check(node.hasAttr("checked")))
            }
            "ruby" -> ruby(node, style, link, quoteDepth)
            "rp", "source" -> Unit
            "q" -> {
                append(if (quoteDepth % 2 == 0) "\u201C" else "\u2018", style, link)
                node.childNodes().forEach { visit(it, style, link, quoteDepth + 1) }
                append(if (quoteDepth % 2 == 0) "\u201D" else "\u2019", style, link)
            }
            else -> {
                val control = directionControl(node, tag)
                if (control != null) parts.add(InlinePart.Text(control, style, link))
                node.childNodes().forEach { visit(it, style, link, quoteDepth) }
                if (control != null) parts.add(InlinePart.Text(if (tag == "bdo") "\u202C" else "\u2069", style, link))
            }
        }
    }

    private fun anchor(element: Element) {
        if (element.hasAttr("id") || (element.normalName() == "a" && element.hasAttr("name"))) {
            parts.add(InlinePart.Anchor(element))
        }
    }

    private fun ruby(element: Element, style: SpanStyle, href: String?, quoteDepth: Int) {
        val base = mutableListOf<Node>()
        for (child in element.childNodes()) {
            when ((child as? Element)?.normalName()) {
                "rp" -> Unit
                "rt" -> {
                    val reading = child.text()
                    val text = buildString {
                        for (node in base) when (node) {
                            is TextNode -> append(node.wholeText)
                            is Element -> append(node.text())
                        }
                    }.trim()
                    if (text.isNotEmpty() && reading.isNotEmpty()) {
                        base.filterIsInstance<Element>().forEach(::anchor)
                        anchor(child)
                        appendObject(InlinePart.Ruby(text, reading, style, href))
                    } else {
                        base.forEach { visit(it, style, href, quoteDepth) }
                    }
                    base.clear()
                }
                else -> base.add(child)
            }
        }
        base.forEach { visit(it, style, href, quoteDepth) }
    }

    private fun appendObject(part: InlinePart) {
        flushSpace()
        parts.add(part)
        lineStarted = true
    }

    private fun flushSpace() {
        pendingSpace?.let(parts::add)
        pendingSpace = null
    }

    private fun appendHighlightedCode(code: String, tokens: List<SyntaxTokenSpan>, style: SpanStyle, href: String?) {
        var offset = 0
        for (token in tokens) {
            val cssClass = token.role.value.githubSyntaxClass() ?: continue
            if (offset < token.start) append(code.substring(offset, token.start), style, href)
            append(code.substring(token.start, token.endExclusive), style.withDocumentSyntax(cssClass, palette.dark), href)
            offset = token.endExclusive
        }
        if (offset < code.length) append(code.substring(offset), style, href)
    }

    private fun append(raw: String, style: SpanStyle, href: String?) {
        if (raw.isEmpty()) return
        if (preserveWhitespace) {
            parts.add(InlinePart.Text(raw, style, href))
            return
        }
        val text = StringBuilder(raw.length)
        var space = false
        for (char in raw) {
            if (char.isDocumentSpace()) {
                space = lineStarted
            } else {
                if (pendingSpace != null) {
                    flushSpace()
                } else if (space) {
                    text.append(' ')
                }
                text.append(char)
                lineStarted = true
                space = false
            }
        }
        if (space && pendingSpace == null) pendingSpace = InlinePart.Text(" ", style, href)
        if (text.isNotEmpty()) parts.add(InlinePart.Text(text.toString(), style, href))
    }

    private fun inlineStyle(node: Element, style: SpanStyle): SpanStyle {
        val tag = node.normalName()
        val formatted = when (tag) {
            "b", "strong" -> style.copy(fontWeight = FontWeight.Bold)
            "i", "em", "cite", "dfn", "var" -> style.copy(fontStyle = FontStyle.Italic)
            "s", "strike", "del" -> style.decorate(TextDecoration.LineThrough)
            "u", "ins" -> style.decorate(TextDecoration.Underline)
            "abbr" -> if (node.hasAttr("title")) style.decorate(TextDecoration.Underline) else style
            "tt", "samp" -> style.copy(fontFamily = FontFamily.Monospace)
            "code", "kbd" -> style.copy(fontFamily = FontFamily.Monospace, background = if (preserveWhitespace) Color.Unspecified else palette.inset)
            "mark" -> style.copy(background = if (palette.dark) Color(0xff614b16) else Color(0xffffe49a))
            "small" -> style.copy(fontSize = 0.83.em)
            "big" -> style.copy(fontSize = 1.2.em)
            "sub" -> style.copy(fontSize = 0.75.em, baselineShift = BaselineShift.Subscript)
            "sup" -> style.copy(fontSize = 0.75.em, baselineShift = BaselineShift.Superscript)
            else -> style
        }
        val locale = node.attr("lang")
        return if (locale.isEmpty()) formatted else formatted.copy(localeList = LocaleList(locale))
    }
}

private fun SpanStyle.decorate(decoration: TextDecoration): SpanStyle = copy(
    textDecoration = textDecoration?.plus(decoration) ?: decoration,
)

private fun directionControl(element: Element, tag: String): String? = if (tag == "bdo") {
    if (element.attr("dir") == "rtl") "\u202E" else "\u202D"
} else {
    when (element.attr("dir")) {
        "ltr" -> "\u2066"
        "rtl" -> "\u2067"
        "auto" -> "\u2068"
        else -> if (tag == "bdi") "\u2068" else null
    }
}
