package me.weishu.kernelsu.ui.component.markdown

import org.commonmark.ext.autolink.AutolinkExtension
import org.commonmark.ext.gfm.strikethrough.StrikethroughExtension
import org.commonmark.ext.gfm.tables.TablesExtension
import org.commonmark.ext.task.list.items.TaskListItemsExtension
import org.commonmark.parser.Parser
import org.commonmark.renderer.html.HtmlRenderer
import org.jsoup.Jsoup
import org.jsoup.nodes.Element
import org.jsoup.nodes.Node
import org.jsoup.nodes.TextNode

internal class NativeDocument private constructor(
    val blocks: List<List<Node>>,
    val lazyItems: List<DocumentLazyItem>,
    val anchors: Map<String, DocumentDestination>,
) {
    companion object {
        fun parse(content: String, isMarkdown: Boolean, lazy: Boolean = true): NativeDocument {
            val html = if (isMarkdown) markdownRenderer.render(markdownParser.parse(content)) else content
            val body = Jsoup.parseBodyFragment(html).body()
            body.select("script,style,iframe,object,embed,form,textarea,select,button,math,audio,video,canvas,template,applet,noscript,dialog").remove()
            val blocks = documentBlocks(body.childNodes())
            val layout = DocumentLayout()
            blocks.forEachIndexed { index, block ->
                if (lazy) layout.append(block) else layout.indexBlock(block, index)
            }
            return NativeDocument(blocks, layout.items, layout.anchors)
        }
    }
}

internal sealed interface DocumentLazyItem {
    val containers: List<Element>

    class Block(
        val nodes: List<Node>,
        override val containers: List<Element>,
        val tablePlan: DocumentTablePlan?,
    ) : DocumentLazyItem

    class ListRow(
        val list: Element,
        val entries: List<DocumentListEntry>,
        val markerColumns: List<Set<Char>>,
        val rowIndex: Int,
        override val containers: List<Element>,
    ) : DocumentLazyItem
}

internal class DocumentDestination(
    val element: Element,
    val blockIndex: Int,
    val disclosures: List<Element>,
    val anchorAtItemStart: Boolean,
)

private const val MIN_LAZY_LIST_ROWS = 16

private class DocumentLayout {
    val items = mutableListOf<DocumentLazyItem>()
    val anchors = mutableMapOf<String, DocumentDestination>()

    fun append(block: List<Node>, containers: List<Element> = emptyList()) {
        val element = block.singleOrNull() as? Element
        val tag = element?.normalName()
        if (element != null) {
            when (tag) {
                "div", "section" -> {
                    if ((tag != "div" || !element.hasClass("markdown-alert")) && appendContainer(element, containers)) return
                }
                "ol", "ul" -> if (appendList(element, containers)) return
            }
        }

        indexBlock(block, items.size)
        val tablePlan = if (element != null && tag == "table") DocumentTablePlan(element) else null
        items.add(DocumentLazyItem.Block(block, containers, tablePlan))
    }

    private fun appendContainer(container: Element, ancestors: List<Element>): Boolean {
        val children = documentBlocks(container.childNodes())
        if (children.isEmpty()) return false

        indexAnchor(container, items.size, emptyList(), anchorAtItemStart = true)
        val containers = if (container.hasAttr("align") || container.hasAttr("dir") || container.hasAttr("lang")) {
            ancestors + container
        } else {
            ancestors
        }
        for (child in children) append(child, containers)
        return true
    }

    private fun appendList(list: Element, containers: List<Element>): Boolean {
        val children = list.children()
        if (children.size < MIN_LAZY_LIST_ROWS || children.any { it.normalName() != "li" }) return false

        val entries = documentListEntries(list, children)
        val markerColumns = buildList<MutableSet<Char>> {
            for (entry in entries) {
                entry.marker.forEachIndexed { index, char ->
                    if (index == size) add(mutableSetOf())
                    this[index].add(char)
                }
            }
        }
        indexAnchor(list, items.size, emptyList(), anchorAtItemStart = true)
        entries.forEachIndexed { rowIndex, entry ->
            indexNode(entry.element, items.size, emptyList())
            items.add(DocumentLazyItem.ListRow(list, entries, markerColumns, rowIndex, containers))
        }
        return true
    }

    fun indexBlock(block: List<Node>, blockIndex: Int) {
        for (node in block) indexNode(node, blockIndex, emptyList())
    }

    private fun indexNode(node: Node, blockIndex: Int, disclosures: List<Element>) {
        if (node !is Element) return
        indexAnchor(node, blockIndex, disclosures)
        val isDisclosure = node.normalName() == "details"
        val summary = if (isDisclosure) node.children().firstOrNull { it.normalName() == "summary" } else null
        val nested = if (isDisclosure) disclosures + node else disclosures
        for (child in node.childNodes()) indexNode(child, blockIndex, if (child === summary) disclosures else nested)
    }

    private fun indexAnchor(element: Element, blockIndex: Int, disclosures: List<Element>, anchorAtItemStart: Boolean = false) {
        val id = element.id()
        val name = if (element.normalName() == "a") element.attr("name") else ""
        if (id.isEmpty() && name.isEmpty()) return
        val destination = DocumentDestination(element, blockIndex, disclosures, anchorAtItemStart)
        if (id.isNotEmpty()) anchors.putIfAbsent(id, destination)
        if (name.isNotEmpty()) anchors.putIfAbsent(name, destination)
    }
}

private val markdownExtensions = listOf(
    TablesExtension.create(),
    StrikethroughExtension.builder().requireTwoTildes(true).build(),
    AutolinkExtension.create(),
    TaskListItemsExtension.create(),
)
private val markdownParser = Parser.builder().extensions(markdownExtensions).build()
private val markdownRenderer = HtmlRenderer.builder().extensions(markdownExtensions).sanitizeUrls(true).build()

private val blockTags = setOf(
    "address", "article", "aside", "blockquote", "center", "dd", "details", "div", "dl", "dt",
    "figcaption", "figure", "footer", "h1", "h2", "h3", "h4", "h5", "h6", "header", "hr", "li",
    "main", "nav", "ol", "p", "pre", "section", "summary", "table", "ul",
)

internal fun documentBlocks(nodes: List<Node>): List<List<Node>> = buildList {
    var floated: MutableList<Node>? = null
    fun addBlock(block: List<Node>) {
        val element = block.singleOrNull() as? Element
        val paragraphs = floated
        val image = floatImage(block)
        if (image != null) {
            floated = block.toMutableList().also { add(it) }
        } else if (paragraphs != null && element?.normalName() == "p") {
            paragraphs.add(element)
        } else {
            floated = null
            add(block)
        }
    }
    var inlines = mutableListOf<Node>()
    fun flushInlines() {
        val first = inlines.indexOfFirst { it !is TextNode || it.wholeText.any { c -> !c.isDocumentSpace() } }
        if (first >= 0) {
            val last = inlines.indexOfLast { it !is TextNode || it.wholeText.any { c -> !c.isDocumentSpace() } }
            addBlock(inlines.subList(first, last + 1))
        }
        inlines = mutableListOf()
    }
    for (node in nodes) {
        when (node) {
            is Element if node.isDocumentBlock() -> {
                flushInlines()
                addBlock(listOf(node))
            }
            is Element, is TextNode -> inlines.add(node)
        }
    }
    flushInlines()
}

internal class DocumentFloatImage(
    val source: Element,
    val image: Element,
    val fallback: Element,
    val onLeft: Boolean,
    val href: String?,
    val openingText: List<Node>,
    val nextParagraph: Int,
)

internal fun floatImage(nodes: List<Node>): DocumentFloatImage? {
    val first = nodes.firstOrNull() as? Element ?: return null
    val openingParagraph = first.normalName() == "p"
    val children = if (openingParagraph) first.childNodes() else nodes
    val start = if (openingParagraph) children.indexOfFirst(Node::isDocumentContent) else 0
    val source = children.getOrNull(start) as? Element ?: return null
    val image = if (source.normalName() == "a") {
        source.childNodes().filter(Node::isDocumentContent).singleOrNull() as? Element ?: return null
    } else source
    val fallback = when (image.normalName()) {
        "img" -> image
        "picture" -> image.selectFirst("img") ?: return null
        else -> return null
    }
    val align = fallback.attr("align").trim()
    val onLeft = align.equals("left", ignoreCase = true)
    if (!onLeft && !align.equals("right", ignoreCase = true)) return null
    val href = source.attr("href").takeIf(String::isNotBlank)
    var nextParagraph = 1
    if (!openingParagraph) {
        while (nextParagraph < nodes.size && (nodes[nextParagraph] as? Element)?.normalName() != "p") nextParagraph++
    }
    val openingText = children.subList(start + 1, if (openingParagraph) children.size else nextParagraph)
    return DocumentFloatImage(source, image, fallback, onLeft, href, openingText, nextParagraph)
}

internal fun Node.isDocumentContent(): Boolean = this is Element || this is TextNode && wholeText.any { !it.isDocumentSpace() }

internal fun Element.isDocumentBlock(): Boolean = normalName() in blockTags

internal fun Char.isDocumentSpace(): Boolean = this == ' ' || this == '\t' || this == '\n' || this == '\r' || this == '\u000C'

internal data class DocumentListEntry(val element: Element, val marker: String)

internal fun documentListEntries(list: Element): List<DocumentListEntry> =
    documentListEntries(list, list.children().filter { it.normalName() == "li" })

private fun documentListEntries(list: Element, items: List<Element>): List<DocumentListEntry> {
    val ordered = list.normalName() == "ol"
    val reversed = list.hasAttr("reversed")
    val increment = if (reversed) -1 else 1
    var number = list.attr("start").toIntOrNull()?.toLong() ?: if (reversed) items.size.toLong() else 1L
    val type = list.attr("type")
    return items.map { item ->
        number = item.attr("value").toIntOrNull()?.toLong() ?: number
        val task = item.hasClass("task-list-item") || item.selectFirst("input[type=checkbox]")?.let {
            it.parent() === item || it.parent()?.let { parent -> parent.normalName() == "p" && parent.parent() === item } == true
        } == true
        val marker = when {
            task -> ""
            ordered -> orderedListMarker(number, type)
            else -> "\u2022"
        }
        number += increment
        DocumentListEntry(item, marker)
    }
}

private fun orderedListMarker(value: Long, type: String): String {
    val marker = when (type) {
        "a", "A" -> if (value > 0) alphabeticMarker(value) else value.toString()
        "i", "I" -> if (value in 1..3999) romanMarker(value.toInt()) else value.toString()
        else -> value.toString()
    }
    return (if (type == "a" || type == "i") marker.lowercase() else marker) + "."
}

private fun alphabeticMarker(value: Long): String = buildString {
    var remaining = value
    while (remaining > 0) {
        remaining--
        append('A' + (remaining % 26).toInt())
        remaining /= 26
    }
    reverse()
}

private val romanDigits = listOf(
    1000 to "M", 900 to "CM", 500 to "D", 400 to "CD", 100 to "C", 90 to "XC", 50 to "L",
    40 to "XL", 10 to "X", 9 to "IX", 5 to "V", 4 to "IV", 1 to "I",
)

private fun romanMarker(value: Int): String = buildString {
    var remaining = value
    for ((amount, digit) in romanDigits) {
        repeat(remaining / amount) { append(digit) }
        remaining %= amount
    }
}
