package me.weishu.kernelsu.ui.component.svg

import android.graphics.RectF
import android.util.Xml
import org.xmlpull.v1.XmlPullParser

private const val SVG_NAMESPACE = "http://www.w3.org/2000/svg"
private const val XLINK_NAMESPACE = "http://www.w3.org/1999/xlink"
private const val XML_NAMESPACE = "http://www.w3.org/XML/1998/namespace"
internal const val SVG_MAX_REFERENCE_DEPTH = 48
internal const val SVG_MAX_WORK = 16_384

private val readmeElements = setOf(
    "svg", "g", "defs", "title", "desc", "path", "rect", "circle", "ellipse", "line", "polyline", "polygon",
    "text", "tspan", "linearGradient", "radialGradient", "stop", "clipPath", "mask", "metadata", "symbol", "use", "pattern",
    "filter", "feGaussianBlur", "feOffset", "feMerge", "feMergeNode", "feColorMatrix", "feBlend", "feFlood",
    "feComposite", "feDropShadow",
)
private val staticElements = readmeElements + setOf(
    "a", "switch", "style", "image", "marker", "textPath", "tref", "view", "solidColor", "feComponentTransfer",
    "feFuncR", "feFuncG", "feFuncB", "feFuncA", "feConvolveMatrix", "feDiffuseLighting", "feSpecularLighting",
    "feDistantLight", "fePointLight", "feSpotLight", "feDisplacementMap", "feImage", "feMorphology", "feTile", "feTurbulence",
)
private val gradientElements = setOf("linearGradient", "radialGradient")
private val readmeHrefElements = gradientElements + setOf("use", "pattern")
private val readmePaint = setOf("fill", "stroke", "clip-path", "mask", "filter", "pattern")
private const val SVG_ID = "[^\\p{C}\\p{Z}\"'<>\\\\()]+"
private val localHref = Regex("#($SVG_ID)")
private val localPaint = Regex(
    "url\\(\\s*(['\"]?)#($SVG_ID)\\1\\s*\\)(?:\\s*([a-z]+|#[0-9a-f]+|(?:rgba?|hsla?)\\([0-9.,%+\\s-]+\\)))?",
    RegexOption.IGNORE_CASE,
)

internal class SvgNode(
    val name: String,
    val attributes: Map<String, String>,
    val children: List<SvgNode>,
    val text: String = "",
) {
    operator fun get(name: String): String? = attributes[name]
}

internal data class SvgViewport(val width: Float, val height: Float) {
    val diagonal: Float get() = kotlin.math.hypot(width, height) * 0.70710677f
}

internal enum class SvgInput { Static, Readme, ReadmeIcon }

internal class SvgDocument(val root: SvgNode, val ids: Map<String, SvgNode>, val input: SvgInput)

internal fun parseSvg(bytes: ByteArray, input: SvgInput): SvgDocument {
    val readme = input != SvgInput.Static
    val allowed = if (readme) readmeElements else staticElements
    val parser = Xml.newPullParser()
    parser.setFeature(XmlPullParser.FEATURE_PROCESS_DOCDECL, false)
    parser.setFeature(XmlPullParser.FEATURE_PROCESS_NAMESPACES, true)
    parser.setInput(bytes.inputStream(), null)
    val ids = HashMap<String, SvgNode>()
    val references = ArrayList<Triple<SvgNode, String, String>>()
    var count = 0

    fun svgNamespace(): Boolean = parser.namespace.isEmpty() || parser.namespace == SVG_NAMESPACE

    fun skipElement() {
        val depth = parser.depth
        while (true) {
            when (parser.nextToken()) {
                XmlPullParser.START_TAG -> require(++count <= 2_048 && parser.depth <= 24)
                XmlPullParser.END_TAG -> if (parser.depth == depth) return
                XmlPullParser.END_DOCUMENT, XmlPullParser.DOCDECL -> throw IllegalArgumentException("Invalid SVG XML")
            }
        }
    }

    fun element(): SvgNode {
        require(++count <= 2_048 && parser.depth <= 24 && parser.attributeCount <= 64)
        val name = parser.name
        // Badge logos can embed one small SVG. A logo cannot embed another image.
        val badgeImage = input == SvgInput.Readme && name == "image"
        require((name in allowed || badgeImage) && svgNamespace())
        val attributes = LinkedHashMap<String, String>(parser.attributeCount)
        val refs = ArrayList<Pair<String, String>>()
        for (index in 0 until parser.attributeCount) {
            val attr = parser.getAttributeName(index)
            val namespace = parser.getAttributeNamespace(index)
            val value = parser.getAttributeValue(index).trim()
            val embedded = !readme && attr == "href" && (name == "image" || name == "feImage") && value.startsWith("data:image/")
            require((embedded || value.length <= 65_536) && !attr.startsWith("on", ignoreCase = true))
            if (namespace.isNotEmpty() && namespace != XLINK_NAMESPACE && namespace != XML_NAMESPACE) continue
            require(!readme || attr != "style")
            when {
                attr == "href" -> {
                    require(namespace.isEmpty() || namespace == XLINK_NAMESPACE)
                    if (badgeImage) {
                        require(value.startsWith("data:image/svg+xml;base64,"))
                    } else if (readme) {
                        require(name in readmeHrefElements)
                        refs.add(attr to requireNotNull(localHref.matchEntire(value)).groupValues[1])
                    }
                    if (namespace == XLINK_NAMESPACE && "href" in attributes) continue
                }
                readme && value.contains("url(", ignoreCase = true) -> {
                    require(attr in readmePaint)
                    val paint = requireNotNull(localPaint.matchEntire(value))
                    require(paint.groups[3] == null || attr == "fill" || attr == "stroke")
                    refs.add(attr to paint.groupValues[2])
                }
            }
            val key = if (namespace == XML_NAMESPACE) "xml:$attr" else attr
            attributes[key] = value
        }
        val children = ArrayList<SvgNode>()
        val node = SvgNode(name, attributes, children)
        // Match fragment lookup in document order, even when an export repeats an ID.
        val elementId = attributes["id"] ?: attributes["xml:id"]
        if (elementId != null) ids.putIfAbsent(elementId, node)
        val text = StringBuilder()
        fun flushText() {
            if (text.isEmpty()) return
            children.add(SvgNode("#text", emptyMap(), emptyList(), text.toString()))
            text.setLength(0)
        }
        while (true) {
            when (parser.nextToken()) {
                XmlPullParser.START_TAG -> {
                    if (!readme && (!svgNamespace() || parser.name !in allowed)) {
                        require(++count <= 2_048 && parser.depth <= 24)
                        skipElement()
                    } else {
                        flushText()
                        children.add(element())
                    }
                }
                XmlPullParser.END_TAG -> break
                XmlPullParser.TEXT, XmlPullParser.CDSECT, XmlPullParser.ENTITY_REF -> {
                    val content = requireNotNull(parser.text)
                    if (name in textContainers) {
                        require(text.length + content.length <= 65_536)
                        text.append(content)
                    }
                }
                XmlPullParser.DOCDECL, XmlPullParser.PROCESSING_INSTRUCTION, XmlPullParser.END_DOCUMENT ->
                    throw IllegalArgumentException("Invalid SVG XML")
            }
        }
        flushText()
        for ((attribute, id) in refs) references.add(Triple(node, attribute, id))
        return node
    }

    var root: SvgNode? = null
    while (true) {
        when (parser.nextToken()) {
            XmlPullParser.START_TAG -> {
                require(root == null && parser.name == "svg")
                root = element()
            }
            XmlPullParser.END_DOCUMENT -> break
            XmlPullParser.DOCDECL -> require(!readme && root == null && '[' !in parser.text.orEmpty())
            XmlPullParser.PROCESSING_INSTRUCTION -> require(!readme)
        }
    }
    return SvgDocument(requireNotNull(root), ids, input).also { if (readme) validateReadmeReferences(it, references) }
}

private val textContainers = setOf("text", "tspan", "textPath", "tref", "a", "style", "title", "desc")

private fun validateReadmeReferences(document: SvgDocument, references: List<Triple<SvgNode, String, String>>) {
    val targets = HashMap<SvgNode, MutableList<SvgNode>>()
    for ((source, attribute, id) in references) {
        val target = document.ids[id] ?: continue
        val valid = when (attribute) {
            "clip-path" -> target.name == "clipPath"
            "mask" -> target.name == "mask"
            "href" -> when (source.name) {
                "use" -> true
                "pattern" -> target.name == "pattern"
                else -> target.name in gradientElements
            }
            else -> true
        }
        require(valid)
        targets.getOrPut(source, ::ArrayList).add(target)
    }
    val measured = HashMap<SvgNode, Pair<Int, Int>>()
    fun measure(node: SvgNode, remainingDepth: Int): Pair<Int, Int> {
        require(remainingDepth > 0)
        measured[node]?.let {
            require(it.first in 1..remainingDepth)
            return it
        }
        measured[node] = 0 to 0
        var depth = 1
        var count = 1
        fun add(child: SvgNode) {
            if (child.name == "#text") return
            val (childDepth, childCount) = measure(child, remainingDepth - 1)
            count += childCount
            require(count <= SVG_MAX_WORK)
            depth = maxOf(depth, childDepth + 1)
        }
        node.children.forEach(::add)
        targets[node]?.forEach(::add)
        return (depth to count).also { measured[node] = it }
    }
    measure(document.root, SVG_MAX_REFERENCE_DEPTH)
}

private val lengthPattern = Regex("([+-]?(?:[0-9]*\\.[0-9]+|[0-9]+\\.?)(?:[eE][+-]?[0-9]+)?)([%a-z]*)", RegexOption.IGNORE_CASE)

internal fun svgLength(value: String?, relative: Float, default: Float = 0f, fontSize: Float = 16f): Float {
    val match = value?.trim()?.let(lengthPattern::matchEntire) ?: return default
    val number = match.groupValues[1].toFloatOrNull() ?: return default
    val result = when (match.groupValues[2].lowercase()) {
        "", "px" -> number
        "%" -> number / 100f * relative
        "em", "rem" -> number * fontSize
        "ex", "ch" -> number * fontSize * 0.5f
        "in" -> number * 96f
        "cm" -> number * (96f / 2.54f)
        "mm" -> number * (96f / 25.4f)
        "q" -> number * (96f / 101.6f)
        "pt" -> number * (96f / 72f)
        "pc" -> number * 16f
        else -> return default
    }
    return result.takeIf(Float::isFinite) ?: default
}

internal fun svgReference(value: String?): String? = value?.trim()?.let { localPaint.matchEntire(it)?.groupValues?.get(2) }

internal fun svgHref(value: String?): String? = value?.trim()?.let { localHref.matchEntire(it)?.groupValues?.get(1) }

internal fun svgViewBox(value: String?): RectF? {
    val sizes = svgNumbers(value)
    if (sizes.size != 4 || sizes[2] <= 0f || sizes[3] <= 0f) return null
    val right = sizes[0] + sizes[2]
    val bottom = sizes[1] + sizes[3]
    if (!right.isFinite() || !bottom.isFinite() || right <= sizes[0] || bottom <= sizes[1]) return null
    return RectF(sizes[0], sizes[1], right, bottom)
}
