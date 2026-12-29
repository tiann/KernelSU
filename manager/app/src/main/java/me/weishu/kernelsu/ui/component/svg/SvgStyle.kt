package me.weishu.kernelsu.ui.component.svg

import android.graphics.BlendMode
import android.graphics.Color
import android.graphics.ComposeShader
import android.graphics.LinearGradient
import android.graphics.Matrix
import android.graphics.RadialGradient
import android.graphics.RectF
import android.graphics.Shader
import java.util.IdentityHashMap
import kotlin.math.abs
import kotlin.math.hypot
import kotlin.math.pow
import kotlin.math.roundToInt

private val initialStyles = mapOf(
    "alignment-baseline" to "auto", "baseline-shift" to "baseline", "clip" to "auto",
    "clip-path" to "none", "clip-rule" to "nonzero", "color" to "black",
    "color-interpolation" to "sRGB", "color-interpolation-filters" to "linearRGB", "color-profile" to "auto",
    "color-rendering" to "auto", "cursor" to "auto", "direction" to "ltr", "display" to "inline",
    "dominant-baseline" to "auto", "enable-background" to "accumulate", "fill" to "black",
    "fill-opacity" to "1", "fill-rule" to "nonzero", "filter" to "none", "flood-color" to "black",
    "flood-opacity" to "1", "font-family" to "sans-serif", "font-size" to "16", "font-size-adjust" to "none",
    "font-stretch" to "normal", "font-style" to "normal", "font-variant" to "normal", "font-weight" to "400",
    "glyph-orientation-horizontal" to "0deg", "glyph-orientation-vertical" to "auto", "image-rendering" to "auto",
    "isolation" to "auto", "kerning" to "auto", "letter-spacing" to "normal", "lighting-color" to "white",
    "marker-end" to "none", "marker-mid" to "none", "marker-start" to "none", "mask" to "none",
    "mask-type" to "luminance", "mix-blend-mode" to "normal", "opacity" to "1", "overflow" to "visible",
    "paint-order" to "normal", "pointer-events" to "visiblePainted", "shape-rendering" to "auto",
    "solid-color" to "black", "solid-opacity" to "1", "stop-color" to "black", "stop-opacity" to "1",
    "stroke" to "none", "stroke-dasharray" to "none", "stroke-dashoffset" to "0", "stroke-linecap" to "butt",
    "stroke-linejoin" to "miter", "stroke-miterlimit" to "4", "stroke-opacity" to "1", "stroke-width" to "1",
    "text-anchor" to "start", "text-decoration" to "none", "text-rendering" to "auto", "transform" to "none",
    "transform-box" to "view-box", "transform-origin" to "0 0", "unicode-bidi" to "normal",
    "vector-effect" to "none", "visibility" to "visible", "white-space" to "normal", "word-spacing" to "normal",
    "writing-mode" to "lr-tb", "xml:space" to "default",
    "x" to "0", "y" to "0", "width" to "auto", "height" to "auto", "cx" to "0", "cy" to "0",
    "r" to "0", "rx" to null, "ry" to null, "x1" to "0", "y1" to "0", "x2" to "0", "y2" to "0",
    "d" to null, "points" to null,
)

private val nonInheritedStyles = setOf(
    "alignment-baseline", "baseline-shift", "clip", "clip-path", "display", "enable-background", "filter",
    "flood-color", "flood-opacity", "isolation", "lighting-color", "mask", "mask-type", "mix-blend-mode", "opacity",
    "overflow", "solid-color", "solid-opacity", "stop-color", "stop-opacity", "text-decoration", "transform",
    "transform-box", "transform-origin", "unicode-bidi", "vector-effect",
    "x", "y", "width", "height", "cx", "cy", "r", "rx", "ry", "x1", "y1", "x2", "y2", "d", "points",
)

internal class SvgStyle internal constructor(
    private val values: Map<String, String?>,
    private val parent: SvgStyle?,
) {
    operator fun get(property: String): String? = values[property]
        ?: (if (property in nonInheritedStyles) null else parent?.get(property))
        ?: initialStyles[property]
}

internal class SvgStyles(root: SvgNode) {
    private val links = IdentityHashMap<SvgNode, NodeLinks>()
    private val documentStyles = IdentityHashMap<SvgNode, SvgStyle>()
    private val tagRules = HashMap<String, MutableList<StyleRule>>()
    private val classRules = HashMap<String, MutableList<StyleRule>>()
    private val idRules = HashMap<String, MutableList<StyleRule>>()
    private val otherRules = ArrayList<StyleRule>()
    private var nextRule = 0

    init {
        index(root)
    }

    fun resolve(node: SvgNode, parent: SvgStyle? = null): SvgStyle {
        if (parent != null) return compute(node, parent)
        return documentStyles.getOrPut(node) {
            compute(node, links[node]?.parent?.let { resolve(it) })
        }
    }

    private fun index(node: SvgNode) {
        if (node.name == "style" && (node["type"] ?: "text/css").equals("text/css", ignoreCase = true)) {
            val media = node["media"]
            if (media == null || cssScreenMedia(media)) {
                readRules(buildString {
                    append(node.text)
                    for (child in node.children) if (child.name == "#text") append(child.text)
                })
            }
        }
        var previous: SvgNode? = null
        var position = 0
        val last = node.children.lastOrNull { it.name != "#text" }
        for (child in node.children) {
            val element = child.name != "#text"
            links[child] = NodeLinks(node, previous, child === last, if (element) ++position else 0)
            if (element) {
                index(child)
                previous = child
            }
        }
    }

    private fun readRules(css: String) {
        val cursor = CssCursor(withoutCssComments(css))
        while (!cursor.ended) {
            val prelude = cursor.until("{;}").trim()
            if (cursor.take() != '{') continue
            if (prelude.startsWith("@media", ignoreCase = true) &&
                prelude.getOrNull(6)?.cssSpace() == true && cssScreenMedia(prelude.drop(6))
            ) continue
            val body = cursor.until("}")
            cursor.take()
            if (prelude.startsWith('@')) continue
            val selectorCursor = CssCursor(prelude)
            val selectors = parseSelectorList(selectorCursor) ?: continue
            if (!selectorCursor.ended) continue
            val declarations = parseDeclarations(body)
            if (declarations.isEmpty()) continue
            val order = nextRule++
            for (selector in selectors) addRule(StyleRule(selector, declarations, order))
        }
    }

    private fun addRule(rule: StyleRule) {
        val subject = rule.selector.compounds.last()
        val id = subject.ids.firstOrNull()
        val className = subject.classes.firstOrNull()
        when {
            id != null -> idRules.getOrPut(id, ::ArrayList).add(rule)
            className != null -> classRules.getOrPut(className, ::ArrayList).add(rule)
            subject.tag != null -> tagRules.getOrPut(subject.tag, ::ArrayList).add(rule)
            else -> otherRules.add(rule)
        }
    }

    private fun compute(node: SvgNode, parent: SvgStyle?): SvgStyle {
        if (node.name == "#text") return SvgStyle(emptyMap(), parent)
        val winners = HashMap<String, CascadedValue>()
        fun apply(declaration: Declaration, specificity: Long, order: Int) {
            val old = winners[declaration.property]
            if (old == null || when {
                    old.important != declaration.important -> declaration.important
                    old.specificity != specificity -> specificity > old.specificity
                    else -> order >= old.order
                }
            ) {
                winners[declaration.property] = CascadedValue(declaration.value, declaration.important, specificity, order)
            }
        }
        val clipsViewport = node.name in clippedViewportElements && (node.name != "svg" || links[node] != null)
        if (clipsViewport) {
            apply(Declaration("overflow", "hidden"), -2L, 0)
        }
        node["marker"]?.let { value ->
            if (validStyleValue("marker-start", value)) {
                for (part in markerProperties) apply(Declaration(part, value), -1L, 0)
            }
        }
        for ((property, value) in node.attributes) {
            if (property in initialStyles && validStyleValue(property, value)) {
                apply(Declaration(property, value), -1L, 1)
            }
        }
        fun applyRules(rules: List<StyleRule>?) {
            if (rules == null) return
            for (rule in rules) {
                if (matches(rule.selector, node)) {
                    for (declaration in rule.declarations) apply(declaration, rule.selector.specificity, rule.order)
                }
            }
        }
        applyRules(otherRules)
        applyRules(tagRules[node.name])
        node["id"]?.let { applyRules(idRules[it]) }
        if (classRules.isNotEmpty()) {
            node["class"]?.let { classes ->
                for (name in classes.split(cssWhitespace)) applyRules(classRules[name])
            }
        }
        node["style"]?.let { inline ->
            for (declaration in parseDeclarations(withoutCssComments(inline))) apply(declaration, INLINE_SPECIFICITY, 0)
        }
        if (winners.isEmpty()) return SvgStyle(emptyMap(), parent)
        fun computed(property: String, rawValue: String, fontSize: String? = null): String? {
            val value = rawValue.trim()
            return when (cssWideKeyword(value)) {
                "inherit" -> parent?.get(property) ?: initialStyles[property]
                "initial" -> initialStyles[property]
                "unset", "revert" -> {
                    if (value.equals("revert", true) && property == "overflow" && clipsViewport) "hidden"
                    else (if (property in nonInheritedStyles) null else parent?.get(property)) ?: initialStyles[property]
                }
                else -> when (property) {
                    "color" -> if (value.equals("currentColor", true)) parent?.get(property) ?: "black" else value
                    "font-size" -> computeFontSize(value, parent)
                    "font-weight" -> computeFontWeight(value, parent)
                    "letter-spacing", "word-spacing", "kerning", "stroke-width", "stroke-dashoffset" ->
                        computeFontRelativeLength(value, fontSize ?: parent?.get("font-size"))
                    "stroke-dasharray" -> fontRelativeDashLength.replace(value) { token ->
                        computeFontRelativeLength(token.value, fontSize ?: parent?.get("font-size"))
                    }
                    "display", "visibility", "overflow", "fill-rule", "clip-rule", "stroke-linecap", "stroke-linejoin",
                    "font-style", "font-variant", "font-stretch", "text-anchor", "text-decoration", "dominant-baseline",
                    "alignment-baseline", "paint-order", "vector-effect", "mask-type", "direction", "white-space" -> value.lowercase()
                    else -> value
                }
            }
        }
        val fontSize = winners["font-size"]?.let { computed("font-size", it.value) }
        return SvgStyle(winners.mapValues { (property, winner) ->
            if (property == "font-size") fontSize else computed(property, winner.value, fontSize)
        }, parent)
    }

    private fun matches(selector: Selector, node: SvgNode): Boolean {
        var part = selector.compounds.lastIndex
        if (!matches(selector.compounds[part], node)) return false
        if (part == 0) return true
        var current: SvgNode? = node
        while (part > 0) {
            val combinator = selector.combinators[part - 1]
            if (combinator == Combinator.Descendant || combinator == Combinator.Sibling) break
            current = related(requireNotNull(current), combinator) ?: return false
            if (!matches(selector.compounds[--part], current)) return false
        }
        if (part == 0) return true
        var candidates: Collection<SvgNode> = listOf(requireNotNull(current))
        while (part > 0) {
            val combinator = selector.combinators[part - 1]
            val repeated = combinator == Combinator.Descendant || combinator == Combinator.Sibling
            val compound = selector.compounds[--part]
            val next = LinkedHashSet<SvgNode>()
            val visited = if (repeated && candidates.size > 1) HashSet<SvgNode>() else null
            for (candidate in candidates) {
                var relative = related(candidate, combinator)
                while (relative != null && (visited == null || visited.add(relative))) {
                    if (matches(compound, relative)) {
                        if (part == 0) return true
                        next.add(relative)
                    }
                    relative = if (repeated) related(relative, combinator) else null
                }
            }
            if (next.isEmpty()) return false
            candidates = next
        }
        return false
    }

    private fun related(node: SvgNode, combinator: Combinator): SvgNode? = when (combinator) {
        Combinator.Child, Combinator.Descendant -> links[node]?.parent
        Combinator.Adjacent, Combinator.Sibling -> links[node]?.previous
    }

    private fun matches(compound: Compound, node: SvgNode): Boolean {
        if (compound.tag != null && compound.tag != node.name) return false
        for (id in compound.ids) if (id != node["id"]) return false
        for (className in compound.classes) {
            val classes = node["class"] ?: return false
            if (!cssContainsWord(classes, className)) return false
        }
        for (attribute in compound.attributes) {
            val value = node[attribute.name] ?: return false
            if (!attribute.matches(value)) return false
        }
        for (pseudo in compound.pseudos) {
            val link = links[node]
            val matches = when (pseudo) {
                Pseudo.Root -> link == null
                Pseudo.FirstChild -> link != null && link.previous == null
                Pseudo.LastChild -> link?.last == true
                Pseudo.OnlyChild -> link?.last == true && link.previous == null
                Pseudo.Empty -> node.children.isEmpty() && node.text.isEmpty()
                is Pseudo.NthChild -> pseudo.matches(link?.position ?: 1)
                is Pseudo.Not -> pseudo.selectors.none { matches(it, node) }
            }
            if (!matches) return false
        }
        return true
    }
}

private data class NodeLinks(val parent: SvgNode, val previous: SvgNode?, val last: Boolean, val position: Int)
private data class CascadedValue(val value: String, val important: Boolean, val specificity: Long, val order: Int)
private data class Declaration(val property: String, val value: String, val important: Boolean = false)
private data class StyleRule(val selector: Selector, val declarations: List<Declaration>, val order: Int)
private data class Selector(val compounds: List<Compound>, val combinators: List<Combinator>, val specificity: Long)
private enum class Combinator { Descendant, Child, Adjacent, Sibling }

private data class Compound(
    val tag: String?,
    val ids: List<String>,
    val classes: List<String>,
    val attributes: List<AttributeSelector>,
    val pseudos: List<Pseudo>,
)

private sealed interface Pseudo {
    data object Root : Pseudo
    data object FirstChild : Pseudo
    data object LastChild : Pseudo
    data object OnlyChild : Pseudo
    data object Empty : Pseudo

    data class NthChild(val step: Int, val offset: Int) : Pseudo {
        fun matches(position: Int): Boolean {
            if (step == 0) return position == offset
            val delta = position.toLong() - offset
            val nonNegativeIndex = if (step > 0) delta >= 0 else delta <= 0
            return nonNegativeIndex && delta % step == 0L
        }
    }

    data class Not(val selectors: List<Selector>) : Pseudo
}

private data class AttributeSelector(val name: String, val operator: String, val value: String, val ignoreCase: Boolean) {
    fun matches(actual: String): Boolean = when (operator) {
        "" -> true
        "=" -> actual.equals(value, ignoreCase)
        "~=" -> cssContainsWord(actual, value, ignoreCase)
        "|=" -> actual.equals(value, ignoreCase) ||
            (actual.startsWith(value, ignoreCase) && actual.getOrNull(value.length) == '-')
        "^=" -> value.isNotEmpty() && actual.startsWith(value, ignoreCase)
        "$=" -> value.isNotEmpty() && actual.endsWith(value, ignoreCase)
        "*=" -> value.isNotEmpty() && actual.contains(value, ignoreCase)
        else -> false
    }
}

private const val INLINE_SPECIFICITY = 1L shl 60
private const val MAX_SELECTOR_NESTING = 48
private val markerProperties = listOf("marker-start", "marker-mid", "marker-end")
private val clippedViewportElements = setOf("svg", "symbol", "image", "marker", "pattern", "foreignObject")
private val nthChildFormula = Regex("""([+-]?[0-9]*)n(?:[ \t\r\n\f]*([+-])[ \t\r\n\f]*([0-9]+))?""")
private val cssInteger = Regex("[+-]?[0-9]+")
private val fontRelativeDashLength = Regex("""(?<![^\s,])[^\s,]+(?:em|ex|ch)(?![^\s,])""", RegexOption.IGNORE_CASE)
private val importantSuffix = Regex("![ \\t\\r\\n\\u000c]*important\\s*$", RegexOption.IGNORE_CASE)
private val cssWhitespace = Regex("[ \\t\\r\\n\\u000c]+")
private val cssNumber = Regex("[+-]?(?:[0-9]*\\.[0-9]+|[0-9]+)(?:[eE][+-]?[0-9]+)?")

private fun Char.cssSpace() = this == ' ' || this == '\t' || this == '\r' || this == '\n' || this == '\u000c'
private fun Char.cssName() = this in 'a'..'z' || this in 'A'..'Z' || this in '0'..'9' || this == '-' || this == '_' || code >= 128

private fun cssContainsWord(text: String, word: String, ignoreCase: Boolean = false): Boolean {
    if (word.isEmpty() || word.any(Char::cssSpace)) return false
    var start = text.indexOf(word, ignoreCase = ignoreCase)
    while (start >= 0) {
        val end = start + word.length
        if ((start == 0 || text[start - 1].cssSpace()) && (end == text.length || text[end].cssSpace())) return true
        start = text.indexOf(word, start + 1, ignoreCase)
    }
    return false
}

private fun cssScreenMedia(media: String): Boolean = media.split(',').any {
    val type = it.trim().lowercase()
    type == "all" || type == "screen" || type == "only screen" || type == "not print"
}

private fun withoutCssComments(css: String): String {
    if (!css.contains("/*")) return css
    return buildString(css.length) {
        var quote: Char? = null
        var index = 0
        while (index < css.length) {
            val char = css[index++]
            if (char == '\\' && index < css.length) {
                append(char)
                append(css[index++])
                continue
            }
            if (quote == null && char == '/' && css.getOrNull(index) == '*') {
                val end = css.indexOf("*/", index + 1)
                if (end < 0) break
                index = end + 2
                continue
            }
            if (char == quote) quote = null
            else if (quote == null && (char == '\'' || char == '"')) quote = char
            append(char)
        }
    }
}

private class CssCursor(private val source: String) {
    private var index = 0
    val ended: Boolean get() = index == source.length
    fun peek(): Char? = source.getOrNull(index)
    fun take(): Char? = peek()?.also { index++ }
    fun skipSpace(): Boolean {
        val start = index
        while (peek()?.cssSpace() == true) index++
        return index > start
    }

    fun until(delimiters: String): String {
        val start = index
        var quote: Char? = null
        var brackets = 0
        var parentheses = 0
        var braces = 0
        while (!ended) {
            val char = source[index]
            if (quote == null && brackets == 0 && parentheses == 0 && braces == 0 && char in delimiters) break
            index++
            if (char == '\\') {
                if (!ended) index++
                continue
            }
            if (quote != null) {
                if (char == quote) quote = null
                continue
            }
            when (char) {
                '\'', '"' -> quote = char
                '[' -> brackets++
                ']' -> if (brackets > 0) brackets--
                '(' -> parentheses++
                ')' -> if (parentheses > 0) parentheses--
                '{' -> braces++
                '}' -> if (braces > 0) braces--
            }
        }
        return source.substring(start, index)
    }

    private fun appendEscape(output: StringBuilder): Boolean {
        val first = peek() ?: return false
        if (first == '\n' || first == '\r' || first == '\u000c') return false
        var codePoint = 0
        var digits = 0
        while (digits < 6) {
            val digit = peek()?.digitToIntOrNull(16) ?: break
            codePoint = codePoint * 16 + digit
            index++
            digits++
        }
        if (digits == 0) {
            output.append(first)
            index++
        } else {
            if (peek()?.cssSpace() == true) {
                if (take() == '\r' && peek() == '\n') index++
            }
            output.appendCodePoint(if (codePoint == 0 || codePoint in 0xd800..0xdfff || codePoint > 0x10ffff) 0xfffd else codePoint)
        }
        return true
    }

    fun name(): String? {
        val start = index
        while (peek()?.cssName() == true) index++
        if (peek() != '\\') return source.substring(start, index).ifEmpty { null }
        val output = StringBuilder(source.substring(start, index))
        while (!ended) {
            val char = source[index]
            when {
                char.cssName() -> {
                    output.append(char)
                    index++
                }
                char == '\\' -> {
                    index++
                    if (!appendEscape(output)) return null
                }
                else -> break
            }
        }
        return output.toString().ifEmpty { null }
    }

    fun string(quote: Char): String? {
        val output = StringBuilder()
        while (!ended) {
            when (val char = take()) {
                quote -> return output.toString()
                '\\' -> {
                    when (peek()) {
                        '\n', '\u000c' -> take()
                        '\r' -> {
                            take()
                            if (peek() == '\n') take()
                        }
                        else -> if (!appendEscape(output)) return null
                    }
                }
                '\n', '\r', '\u000c', null -> return null
                else -> output.append(char)
            }
        }
        return null
    }
}

private fun parseSelector(cursor: CssCursor, nesting: Int): Selector? {
    val compounds = ArrayList<Compound>()
    val combinators = ArrayList<Combinator>()
    var specificity = 0L
    do {
        val compound = parseCompound(cursor, nesting) ?: return null
        val qualifiers = compound.classes.size + compound.attributes.size
        specificity += (compound.ids.size.toLong() shl 40) + (qualifiers.toLong() shl 20)
        for (pseudo in compound.pseudos) {
            specificity += when (pseudo) {
                is Pseudo.Not -> pseudo.selectors.maxOf { it.specificity }
                else -> 1L shl 20
            }
        }
        if (compound.tag != null) specificity++
        compounds.add(compound)
        val hadSpace = cursor.skipSpace()
        val next = cursor.peek()
        if (next == null || next == ',' || next == ')') break
        val combinator = when (next) {
            '>' -> Combinator.Child
            '+' -> Combinator.Adjacent
            '~' -> Combinator.Sibling
            else -> if (hadSpace) Combinator.Descendant else return null
        }
        if (combinator != Combinator.Descendant) cursor.take()
        cursor.skipSpace()
        combinators.add(combinator)
    } while (!cursor.ended)
    if (combinators.size != compounds.lastIndex) return null
    return Selector(compounds, combinators, specificity)
}

private fun parseCompound(cursor: CssCursor, nesting: Int): Compound? {
    val universal = cursor.peek() == '*'
    val tag = if (universal) {
        cursor.take()
        null
    } else {
        cursor.name()
    }
    val ids = ArrayList<String>()
    val classes = ArrayList<String>()
    val attributes = ArrayList<AttributeSelector>()
    val pseudos = ArrayList<Pseudo>()
    while (!cursor.ended) {
        when (cursor.peek()) {
            '#' -> {
                cursor.take()
                ids.add(cursor.name() ?: return null)
            }
            '.' -> {
                cursor.take()
                classes.add(cursor.name() ?: return null)
            }
            '[' -> {
                cursor.take()
                attributes.add(parseAttributeSelector(cursor) ?: return null)
            }
            ':' -> {
                cursor.take()
                pseudos.add(parsePseudo(cursor, nesting) ?: return null)
            }
            else -> break
        }
    }
    if (tag == null && !universal && ids.isEmpty() && classes.isEmpty() && attributes.isEmpty() && pseudos.isEmpty()) return null
    return Compound(tag, ids, classes, attributes, pseudos)
}

private fun parsePseudo(cursor: CssCursor, nesting: Int): Pseudo? {
    return when (cursor.name()?.lowercase()) {
        "root" -> Pseudo.Root
        "first-child" -> Pseudo.FirstChild
        "last-child" -> Pseudo.LastChild
        "only-child" -> Pseudo.OnlyChild
        "empty" -> Pseudo.Empty
        "nth-child" -> {
            if (cursor.take() != '(') return null
            val formula = cursor.until(")")
            if (cursor.take() != ')') return null
            parseNthChild(formula.trim(Char::cssSpace).lowercase())
        }
        "not" -> {
            if (nesting >= MAX_SELECTOR_NESTING || cursor.take() != '(') return null
            val selectors = parseSelectorList(cursor, nesting + 1) ?: return null
            if (cursor.take() != ')') return null
            Pseudo.Not(selectors)
        }
        else -> null
    }
}

private fun parseNthChild(value: String): Pseudo.NthChild? {
    when (value) {
        "odd" -> return Pseudo.NthChild(2, 1)
        "even" -> return Pseudo.NthChild(2, 0)
    }
    if (cssInteger.matches(value)) return Pseudo.NthChild(0, value.toIntOrNull() ?: return null)
    val formula = nthChildFormula.matchEntire(value) ?: return null
    val step = when (val coefficient = formula.groupValues[1]) {
        "", "+" -> 1
        "-" -> -1
        else -> coefficient.toIntOrNull() ?: return null
    }
    val offset = if (formula.groups[2] == null) 0 else {
        (formula.groupValues[2] + formula.groupValues[3]).toIntOrNull() ?: return null
    }
    return Pseudo.NthChild(step, offset)
}

private fun parseAttributeSelector(cursor: CssCursor): AttributeSelector? {
    cursor.skipSpace()
    val name = cursor.name() ?: return null
    cursor.skipSpace()
    val operator = when (val char = cursor.take()) {
        ']' -> return AttributeSelector(name, "", "", false)
        '=' -> "="
        '~', '|', '^', '$', '*' -> if (cursor.take() == '=') "$char=" else return null
        else -> return null
    }
    cursor.skipSpace()
    val value = when (cursor.peek()) {
        '\'', '"' -> cursor.take()?.let(cursor::string)
        else -> cursor.name()
    } ?: return null
    val hadSpace = cursor.skipSpace()
    val ignoreCase = if (hadSpace && cursor.peek() != ']') {
        when (cursor.take()?.lowercaseChar()) {
            'i' -> true
            's' -> false
            else -> return null
        }
    } else {
        false
    }
    cursor.skipSpace()
    if (cursor.take() != ']') return null
    return AttributeSelector(name, operator, value, ignoreCase)
}

private fun parseSelectorList(cursor: CssCursor, nesting: Int = 0): List<Selector>? {
    val selectors = ArrayList<Selector>()
    while (true) {
        cursor.skipSpace()
        selectors.add(parseSelector(cursor, nesting) ?: return null)
        if (cursor.peek() != ',') return selectors
        cursor.take()
    }
}

private fun parseDeclarations(source: String): List<Declaration> {
    val cursor = CssCursor(source)
    val declarations = ArrayList<Declaration>()
    while (!cursor.ended) {
        val statement = cursor.until(";")
        cursor.take()
        val colon = statement.indexOf(':')
        if (colon < 0) continue
        val property = statement.substring(0, colon).trim().lowercase()
        val rawValue = statement.substring(colon + 1).trim()
        val important = importantSuffix.find(rawValue)
        val value = if (important != null) rawValue.substring(0, important.range.first).trimEnd() else rawValue
        if (property == "marker" && validStyleValue("marker-start", value)) {
            for (part in markerProperties) declarations.add(Declaration(part, value, important != null))
        } else if (property in initialStyles && property != "xml:space" && validStyleValue(property, value)) {
            val computed = if (property == "d") cssPath(value) ?: continue else value
            declarations.add(Declaration(property, computed, important != null))
        }
    }
    return declarations
}

private val cssWideKeywords = setOf("inherit", "initial", "unset", "revert")
private val fontSizeKeywords = setOf("xx-small", "x-small", "small", "medium", "large", "x-large", "xx-large", "xxx-large", "smaller", "larger")
private val opacityProperties = setOf("opacity", "fill-opacity", "stroke-opacity", "stop-opacity", "flood-opacity", "solid-opacity")
private val colorProperties = setOf("color", "stop-color", "flood-color", "solid-color", "lighting-color")

private fun cssWideKeyword(value: String): String? =
    if (value.length <= 7) value.lowercase().takeIf { it in cssWideKeywords } else null

private fun validStyleValue(property: String, value: String): Boolean {
    if (value.isBlank()) return false
    if (cssWideKeyword(value) != null) return true
    val keyword = if (value.length <= 14) value.lowercase() else value
    return when (property) {
        in opacityProperties -> cssFraction(value) != null
        in colorProperties -> svgColor(value) != null
        "fill", "stroke" -> keyword == "none" || keyword == "context-fill" || keyword == "context-stroke" ||
            value.startsWith("url(", ignoreCase = true) || svgColor(value) != null
        "visibility" -> keyword == "visible" || keyword == "hidden" || keyword == "collapse"
        "overflow" -> keyword == "visible" || keyword == "hidden" || keyword == "scroll" || keyword == "auto" || keyword == "clip"
        "fill-rule", "clip-rule" -> keyword == "nonzero" || keyword == "evenodd"
        "font-size" -> keyword in fontSizeKeywords || svgLength(value, 1f, Float.NaN) >= 0f
        "font-weight" -> keyword == "normal" || keyword == "bold" || keyword == "bolder" || keyword == "lighter" ||
            cssNumericValue(value)?.let { it in 1.0..1000.0 } == true
        else -> true
    }
}

private fun cssPath(value: String): String? {
    if (cssWideKeyword(value) != null) return value
    if (value.equals("none", ignoreCase = true)) return ""
    if (!value.startsWith("path(", ignoreCase = true) || !value.endsWith(')')) return null
    val cursor = CssCursor(value.substring(5, value.lastIndex).trim())
    val quote = cursor.take() ?: return null
    if (quote != '\'' && quote != '"') return null
    val path = cursor.string(quote) ?: return null
    return path.takeIf { cursor.ended }
}

private fun computeFontSize(value: String, parent: SvgStyle?): String {
    val inherited = parent?.get("font-size")?.toFloatOrNull() ?: 16f
    val size = when (value.lowercase()) {
        "xx-small" -> 9f
        "x-small" -> 10f
        "small" -> 13f
        "medium" -> 16f
        "large" -> 18f
        "x-large" -> 24f
        "xx-large" -> 32f
        "xxx-large" -> 48f
        "smaller" -> inherited / 1.2f
        "larger" -> inherited * 1.2f
        else -> svgLength(value, inherited, inherited, inherited)
    }
    return (size.takeIf { it.isFinite() && it >= 0f } ?: inherited).toString()
}

private fun computeFontRelativeLength(value: String, fontSize: String?): String {
    if (!value.endsWith("em", true) && !value.endsWith("ex", true) && !value.endsWith("ch", true)) return value
    val size = fontSize?.toFloatOrNull() ?: 16f
    val length = svgLength(value, size, Float.NaN, size)
    return if (length.isFinite()) length.toString() else value
}

private fun computeFontWeight(value: String, parent: SvgStyle?): String {
    val inherited = parent?.get("font-weight")?.toIntOrNull() ?: 400
    val weight = when (value.lowercase()) {
        "normal" -> 400
        "bold" -> 700
        "bolder" -> when {
            inherited < 350 -> 400
            inherited < 550 -> 700
            inherited < 900 -> 900
            else -> inherited
        }
        "lighter" -> when {
            inherited < 100 -> inherited
            inherited < 550 -> 100
            inherited < 750 -> 400
            else -> 700
        }
        else -> cssNumericValue(value)?.takeIf { it in 1.0..1000.0 }?.roundToInt() ?: inherited
    }
    return weight.toString()
}

private val namedColors = """
    aliceblue=f0f8ff antiquewhite=faebd7 aqua=00ffff aquamarine=7fffd4 azure=f0ffff beige=f5f5dc bisque=ffe4c4
    black=000000 blanchedalmond=ffebcd blue=0000ff blueviolet=8a2be2 brown=a52a2a burlywood=deb887 cadetblue=5f9ea0
    chartreuse=7fff00 chocolate=d2691e coral=ff7f50 cornflowerblue=6495ed cornsilk=fff8dc crimson=dc143c cyan=00ffff
    darkblue=00008b darkcyan=008b8b darkgoldenrod=b8860b darkgray=a9a9a9 darkgreen=006400 darkgrey=a9a9a9 darkkhaki=bdb76b
    darkmagenta=8b008b darkolivegreen=556b2f darkorange=ff8c00 darkorchid=9932cc darkred=8b0000 darksalmon=e9967a
    darkseagreen=8fbc8f darkslateblue=483d8b darkslategray=2f4f4f darkslategrey=2f4f4f darkturquoise=00ced1 darkviolet=9400d3
    deeppink=ff1493 deepskyblue=00bfff dimgray=696969 dimgrey=696969 dodgerblue=1e90ff firebrick=b22222 floralwhite=fffaf0
    forestgreen=228b22 fuchsia=ff00ff gainsboro=dcdcdc ghostwhite=f8f8ff gold=ffd700 goldenrod=daa520 gray=808080 green=008000
    greenyellow=adff2f grey=808080 honeydew=f0fff0 hotpink=ff69b4 indianred=cd5c5c indigo=4b0082 ivory=fffff0 khaki=f0e68c
    lavender=e6e6fa lavenderblush=fff0f5 lawngreen=7cfc00 lemonchiffon=fffacd lightblue=add8e6 lightcoral=f08080
    lightcyan=e0ffff lightgoldenrodyellow=fafad2 lightgray=d3d3d3 lightgreen=90ee90 lightgrey=d3d3d3 lightpink=ffb6c1
    lightsalmon=ffa07a lightseagreen=20b2aa lightskyblue=87cefa lightslategray=778899 lightslategrey=778899 lightsteelblue=b0c4de
    lightyellow=ffffe0 lime=00ff00 limegreen=32cd32 linen=faf0e6 magenta=ff00ff maroon=800000 mediumaquamarine=66cdaa
    mediumblue=0000cd mediumorchid=ba55d3 mediumpurple=9370db mediumseagreen=3cb371 mediumslateblue=7b68ee
    mediumspringgreen=00fa9a mediumturquoise=48d1cc mediumvioletred=c71585 midnightblue=191970 mintcream=f5fffa
    mistyrose=ffe4e1 moccasin=ffe4b5 navajowhite=ffdead navy=000080 oldlace=fdf5e6 olive=808000 olivedrab=6b8e23
    orange=ffa500 orangered=ff4500 orchid=da70d6 palegoldenrod=eee8aa palegreen=98fb98 paleturquoise=afeeee
    palevioletred=db7093 papayawhip=ffefd5 peachpuff=ffdab9 peru=cd853f pink=ffc0cb plum=dda0dd powderblue=b0e0e6
    purple=800080 rebeccapurple=663399 red=ff0000 rosybrown=bc8f8f royalblue=4169e1 saddlebrown=8b4513 salmon=fa8072
    sandybrown=f4a460 seagreen=2e8b57 seashell=fff5ee sienna=a0522d silver=c0c0c0 skyblue=87ceeb slateblue=6a5acd
    slategray=708090 slategrey=708090 snow=fffafa springgreen=00ff7f steelblue=4682b4 tan=d2b48c teal=008080 thistle=d8bfd8
    tomato=ff6347 turquoise=40e0d0 violet=ee82ee wheat=f5deb3 white=ffffff whitesmoke=f5f5f5 yellow=ffff00 yellowgreen=9acd32
""".trim().split(cssWhitespace).associate { entry ->
    val equals = entry.indexOf('=')
    entry.substring(0, equals) to (entry.substring(equals + 1).toInt(16) or (0xff shl 24))
}

internal fun svgColor(value: String?, currentColor: Int = Color.BLACK): Int? {
    val color = value?.trim()?.lowercase() ?: return null
    return when {
        color == "none" -> null
        color == "currentcolor" -> currentColor
        color == "transparent" -> Color.TRANSPARENT
        color.startsWith('#') -> cssHexColor(color.drop(1))
        color.endsWith(')') -> cssFunctionalColor(color)
        else -> namedColors[color]
    }
}

private fun cssHexColor(hex: String): Int? {
    val value = hex.toLongOrNull(16)?.takeIf { hex.all { it in '0'..'9' || it in 'a'..'f' } } ?: return null
    fun nibble(shift: Int): Int = ((value.toInt() shr shift) and 0xf) * 17
    return when (hex.length) {
        3 -> Color.rgb(nibble(8), nibble(4), nibble(0))
        4 -> Color.argb(nibble(0), nibble(12), nibble(8), nibble(4))
        6 -> value.toInt() or (0xff shl 24)
        8 -> (value ushr 8).toInt() or (value.toInt() shl 24)
        else -> null
    }
}

private fun cssFunctionalColor(color: String): Int? {
    val opening = color.indexOf('(')
    if (opening < 0) return null
    val function = color.substring(0, opening)
    if (function != "rgb" && function != "rgba" && function != "hsl" && function != "hsla") return null
    val body = color.substring(opening + 1, color.lastIndex).trim()
    val legacy = ',' in body
    val channels: List<String>
    val alpha: Double
    if (legacy) {
        val values = body.split(',', limit = 5).map(String::trim)
        if (values.size !in 3..4) return null
        channels = values
        alpha = if (values.size == 4) cssFraction(values[3]) ?: return null else 1.0
    } else {
        val slash = body.indexOf('/')
        val components = if (slash < 0) body else body.substring(0, slash).trimEnd()
        channels = components.split(cssWhitespace, limit = 4)
        if (channels.size != 3) return null
        alpha = if (slash < 0) 1.0 else cssFraction(body.substring(slash + 1).trim(), allowNone = true) ?: return null
    }
    if (function.startsWith("rgb")) {
        if (legacy && (channels[0].endsWith('%') != channels[1].endsWith('%') ||
                channels[0].endsWith('%') != channels[2].endsWith('%'))
        ) return null
        val r = cssFraction(channels[0], 255.0, !legacy) ?: return null
        val g = cssFraction(channels[1], 255.0, !legacy) ?: return null
        val b = cssFraction(channels[2], 255.0, !legacy) ?: return null
        return Color.argb(cssByte(alpha), cssByte(r), cssByte(g), cssByte(b))
    }
    val hue = cssHue(channels[0], !legacy) ?: return null
    val saturation = cssPercentage(channels[1], !legacy) ?: return null
    val lightness = cssPercentage(channels[2], !legacy) ?: return null
    val chroma = (1.0 - abs(2.0 * lightness - 1.0)) * saturation
    val base = lightness - chroma / 2.0
    val sector = hue / 60.0
    val x = chroma * (1.0 - abs(sector % 2.0 - 1.0))
    val r = when (sector.toInt()) {
        0, 5 -> chroma
        1, 4 -> x
        else -> 0.0
    }
    val g = when (sector.toInt()) {
        1, 2 -> chroma
        0, 3 -> x
        else -> 0.0
    }
    val b = when (sector.toInt()) {
        3, 4 -> chroma
        2, 5 -> x
        else -> 0.0
    }
    return Color.argb(cssByte(alpha), cssByte(base + r), cssByte(base + g), cssByte(base + b))
}

private fun cssNumericValue(value: String): Double? =
    if (cssNumber.matches(value)) value.toDoubleOrNull()?.takeIf(Double::isFinite) else null

private fun cssFraction(value: String, scale: Double = 1.0, allowNone: Boolean = false): Double? {
    if (allowNone && value == "none") return 0.0
    val percent = value.endsWith('%')
    val number = cssNumericValue(if (percent) value.dropLast(1) else value) ?: return null
    return (number / if (percent) 100.0 else scale).coerceIn(0.0, 1.0)
}

private fun cssPercentage(value: String, modern: Boolean): Double? =
    if (modern || value.endsWith('%')) cssFraction(value, scale = 100.0, allowNone = modern) else null

private fun cssHue(value: String, allowNone: Boolean): Double? {
    if (allowNone && value == "none") return 0.0
    val (number, period) = when {
        value.endsWith("turn") -> value.dropLast(4) to 1.0
        value.endsWith("grad") -> value.dropLast(4) to 400.0
        value.endsWith("rad") -> value.dropLast(3) to 2.0 * Math.PI
        value.endsWith("deg") -> value.dropLast(3) to 360.0
        else -> value to 360.0
    }
    val degrees = (cssNumericValue(number) ?: return null) % period / period * 360.0
    return if (degrees < 0.0) degrees + 360.0 else degrees
}

private fun cssByte(fraction: Double): Int = (fraction.coerceIn(0.0, 1.0) * 255.0).roundToInt()

internal fun svgGradient(
    node: SvgNode,
    bounds: RectF,
    viewport: SvgViewport,
    find: (String) -> SvgNode?,
    styleOf: (SvgNode) -> SvgStyle,
): Shader? {
    if (node.name != "linearGradient" && node.name != "radialGradient") return null
    val gradient = gradientAttributes(node, find)
    val objectBounds = gradient.values["gradientUnits"] != "userSpaceOnUse"
    if (objectBounds && bounds.isEmpty) return null
    val stops = gradient.stops
    if (stops.isEmpty()) return solidGradient(Color.TRANSPARENT)
    val colors = IntArray(stops.size)
    val offsets = FloatArray(stops.size)
    var previous = 0f
    for ((index, stop) in stops.withIndex()) {
        val style = styleOf(stop)
        val current = svgColor(style["color"]) ?: Color.BLACK
        val stopColor = svgColor(style["stop-color"], current) ?: Color.BLACK
        val opacity = style["stop-opacity"]?.let { cssFraction(it) } ?: 1.0
        val alpha = (Color.alpha(stopColor) * opacity).roundToInt()
        colors[index] = (stopColor and 0xffffff) or (alpha shl 24)
        val offset = stop["offset"]?.let { cssFraction(it) }?.toFloat() ?: 0f
        previous = maxOf(previous, offset)
        offsets[index] = previous
    }
    if (colors.size == 1) return solidGradient(colors[0])
    val width = if (objectBounds) 1f else viewport.width
    val height = if (objectBounds) 1f else viewport.height
    val diagonal = if (objectBounds) 1f else viewport.diagonal
    val style = styleOf(node)
    val fontSize = style["font-size"]?.toFloatOrNull() ?: 16f
    fun length(name: String, relative: Float, default: Float = 0f): Float =
        svgLength(gradient.values[name], relative, default, fontSize)

    val spread = when (gradient.values["spreadMethod"]) {
        "repeat" -> Shader.TileMode.REPEAT
        "reflect" -> Shader.TileMode.MIRROR
        else -> Shader.TileMode.CLAMP
    }
    val create: (IntArray, FloatArray) -> Shader
    if (node.name == "linearGradient") {
        val x1 = length("x1", width)
        val y1 = length("y1", height)
        val x2 = length("x2", width, width)
        val y2 = length("y2", height)
        if (x1 == x2 && y1 == y2) return solidGradient(colors.last())
        create = { ink, positions -> LinearGradient(x1, y1, x2, y2, ink, positions, spread) }
    } else {
        val cx = length("cx", width, width / 2f)
        val cy = length("cy", height, height / 2f)
        val radius = length("r", diagonal, diagonal / 2f)
        if (radius < 0f) return null
        if (radius == 0f) return solidGradient(colors.last())
        val fx = length("fx", width, cx)
        val fy = length("fy", height, cy)
        if (fx == cx && fy == cy) {
            create = { ink, positions -> RadialGradient(cx, cy, radius, ink, positions, spread) }
        } else {
            val dx = fx.toDouble() - cx
            val dy = fy.toDouble() - cy
            val distance = hypot(dx, dy)
            // Keep an exterior point inside the cone despite Android's float rounding.
            val focalScale = if (distance >= radius) radius * 0.999999 / distance else 1.0
            val focusX = (cx + dx * focalScale).toFloat()
            val focusY = (cy + dy * focalScale).toFloat()
            create = { ink, positions ->
                val packed = LongArray(ink.size) { Color.pack(ink[it]) }
                RadialGradient(focusX, focusY, 0f, cx, cy, radius, packed, positions, spread)
            }
        }
    }
    val linearRgb = style["color-interpolation"].equals("linearRGB", ignoreCase = true)
    val shader = gradientShader(colors, offsets, linearRgb, create)
    val transform = svgTransform(gradient.values["gradientTransform"])
    if (objectBounds) {
        val box = Matrix()
        box.setScale(bounds.width(), bounds.height())
        box.postTranslate(bounds.left, bounds.top)
        transform.postConcat(box)
    }
    shader.setLocalMatrix(transform)
    return shader
}

private fun gradientShader(
    colors: IntArray,
    offsets: FloatArray,
    linearRgb: Boolean,
    create: (IntArray, FloatArray) -> Shader,
): Shader {
    val first = colors[0]
    val differentColor = colors.any { (it xor first) and 0xffffff != 0 }
    if (!differentColor) return create(colors, offsets)
    val differentAlpha = colors.any { (it xor first) ushr 24 != 0 }
    // Canvas interpolates premultiplied colors. SVG interpolates RGB and opacity independently.
    val opacity = if (differentAlpha) create(IntArray(colors.size) { colors[it] and (0xff shl 24) }, offsets) else null
    if (opacity != null) {
        for (index in colors.indices) colors[index] = colors[index] or (0xff shl 24)
    }
    val ink = if (linearRgb) linearRgbShader(colors, offsets, create) else create(colors, offsets)
    return if (opacity == null) ink else ComposeShader(ink, opacity, BlendMode.DST_IN)
}

private val linearRampSamples = floatArrayOf(1f / 64f, 1f / 32f, 1f / 16f, 1f / 8f, 1f / 4f, 0.5f, 0.75f, 0.875f, 0.9375f, 0.96875f, 0.984375f)

private fun linearRgbShader(colors: IntArray, offsets: FloatArray, create: (IntArray, FloatArray) -> Shader): Shader {
    // Canvas interpolates in the destination color space. Sample the linear-light ramp in sRGB.
    var size = colors.size
    for (index in 1 until colors.size) {
        if (offsets[index] > offsets[index - 1] && colors[index] != colors[index - 1]) size += linearRampSamples.size
    }
    if (size == colors.size) return create(colors, offsets)
    val sampledColors = IntArray(size)
    val sampledOffsets = FloatArray(size)
    var position = 0
    for (index in colors.indices) {
        val color = colors[index]
        val offset = offsets[index]
        if (index > 0 && offsets[index - 1] < offset && colors[index - 1] != color) {
            val previous = colors[index - 1]
            val start = offsets[index - 1]
            val r = srgbToLinear(Color.red(previous))
            val g = srgbToLinear(Color.green(previous))
            val b = srgbToLinear(Color.blue(previous))
            val dr = srgbToLinear(Color.red(color)) - r
            val dg = srgbToLinear(Color.green(color)) - g
            val db = srgbToLinear(Color.blue(color)) - b
            for (sample in linearRampSamples) {
                sampledColors[position] = Color.argb(
                    Color.alpha(color), linearToSrgb(r + dr * sample),
                    linearToSrgb(g + dg * sample), linearToSrgb(b + db * sample),
                )
                sampledOffsets[position++] = start + (offset - start) * sample
            }
        }
        sampledColors[position] = color
        sampledOffsets[position++] = offset
    }
    return create(sampledColors, sampledOffsets)
}

private fun srgbToLinear(channel: Int): Double {
    val value = channel / 255.0
    return if (value <= 0.04045) value / 12.92 else ((value + 0.055) / 1.055).pow(2.4)
}

private fun linearToSrgb(value: Double): Int =
    cssByte(if (value <= 0.0031308) value * 12.92 else 1.055 * value.pow(1.0 / 2.4) - 0.055)

private data class GradientAttributes(val values: Map<String, String>, val stops: List<SvgNode>)
private val sharedGradientAttributes = listOf("gradientUnits", "gradientTransform", "spreadMethod")
private val linearGradientAttributes = listOf("x1", "y1", "x2", "y2")
private val radialGradientAttributes = listOf("cx", "cy", "r", "fx", "fy")

private fun gradientAttributes(node: SvgNode, find: (String) -> SvgNode?): GradientAttributes {
    val values = HashMap<String, String>()
    var stops: List<SvgNode> = emptyList()
    val coordinates = if (node.name == "linearGradient") linearGradientAttributes else radialGradientAttributes
    val visited = HashSet<SvgNode>()
    var current: SvgNode? = node
    while (current != null && visited.size < SVG_MAX_REFERENCE_DEPTH && visited.add(current)) {
        for (name in sharedGradientAttributes) current[name]?.let { values.putIfAbsent(name, it) }
        if (current.name == node.name) {
            for (name in coordinates) current[name]?.let { values.putIfAbsent(name, it) }
        }
        if (stops.isEmpty()) stops = current.children.filter { it.name == "stop" }
        val target = current["href"]?.let(::svgHref)?.let(find)
        current = target?.takeIf { it.name == "linearGradient" || it.name == "radialGradient" }
    }
    return GradientAttributes(values, stops)
}

private fun solidGradient(color: Int): Shader = LinearGradient(0f, 0f, 1f, 0f, color, color, Shader.TileMode.CLAMP)
