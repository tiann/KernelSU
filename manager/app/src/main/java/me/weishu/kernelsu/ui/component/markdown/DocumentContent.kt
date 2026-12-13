package me.weishu.kernelsu.ui.component.markdown

import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyItemScope
import androidx.compose.foundation.lazy.LazyListState
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.relocation.BringIntoViewRequester
import androidx.compose.foundation.relocation.bringIntoViewRequester
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.BasicText
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.material3.MaterialTheme
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.compositionLocalOf
import androidx.compose.runtime.derivedStateOf
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.runtime.structuralEqualityPolicy
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.Rect
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.compositeOver
import androidx.compose.ui.layout.Placeable
import androidx.compose.ui.layout.SubcomposeLayout
import androidx.compose.ui.layout.onGloballyPositioned
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalLayoutDirection
import androidx.compose.ui.platform.LocalUriHandler
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.collapse
import androidx.compose.ui.semantics.expand
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontStyle
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.intl.LocaleList
import androidx.compose.ui.text.rememberTextMeasurer
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextDirection
import androidx.compose.ui.unit.Constraints
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.LayoutDirection
import androidx.compose.ui.unit.constrainHeight
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import me.weishu.kernelsu.R
import me.weishu.kernelsu.data.registry.RegistryUrls
import me.weishu.kernelsu.ui.LocalUiMode
import me.weishu.kernelsu.ui.UiMode
import me.weishu.kernelsu.ui.theme.isInDarkTheme
import org.jsoup.nodes.Element
import org.jsoup.nodes.Node
import top.yukonga.miuix.kmp.theme.MiuixTheme
import java.net.URI
import java.util.IdentityHashMap

internal val LocalDocumentWidth = compositionLocalOf { Dp.Unspecified }

@Composable
internal fun LazyDocumentColumn(
    content: String?,
    baseUrl: String?,
    state: LazyListState,
    contentPadding: PaddingValues,
    modifier: Modifier = Modifier,
    notice: (@Composable LazyItemScope.() -> Unit)? = null,
    pendingContent: @Composable LazyItemScope.() -> Unit,
) {
    val document = rememberNativeDocument(content, isMarkdown = false, lazy = true)
    val offsets = remember(document) {
        val items = document?.lazyItems.orEmpty()
        IntArray(items.size + 1).also { offsets ->
            items.forEachIndexed { index, item ->
                offsets[index + 1] = offsets[index] + ((item as? DocumentLazyItem.Block)?.tablePlan?.itemCount ?: 1)
            }
        }
    }
    val measure = rememberTextMeasurer()
    val density = LocalDensity.current
    val markerWidths = remember(document, measure, density) { IdentityHashMap<Element, Pair<TextStyle, Dp>>() }
    val firstDocumentItem = if (notice == null) 0 else 1
    val renderer = rememberDocumentRenderer(document, baseUrl) { destination ->
        val entry = document?.lazyItems?.get(destination.blockIndex) as? DocumentLazyItem.Block
        val tableIndex = entry?.tablePlan?.itemIndexFor(destination.element) ?: 0
        state.scrollToItem(firstDocumentItem + offsets[destination.blockIndex] + tableIndex)
    }
    // Keep the saved document position out of the placeholder list's measurements.
    val listState = if (document == null) rememberLazyListState() else state
    BoxWithConstraints(modifier, propagateMinConstraints = true) {
        val direction = LocalLayoutDirection.current
        val viewportWidth = maxWidth - contentPadding.calculateLeftPadding(direction) - contentPadding.calculateRightPadding(direction)
        CompositionLocalProvider(LocalDocumentWidth provides viewportWidth) {
            SelectionContainer {
                LazyColumn(state = listState, contentPadding = contentPadding, overscrollEffect = null) {
                    if (notice != null) item(key = "document-notice", content = notice)
                    if (document == null) {
                        item(key = "document-status", content = pendingContent)
                    } else {
                        items(offsets.last(), key = { it }) { index ->
                            val search = offsets.binarySearch(index)
                            val entryIndex = if (search >= 0) search else -search - 2
                            val item = document.lazyItems[entryIndex]
                            val localIndex = index - offsets[entryIndex]
                            val style = item.containers.fold(renderer.palette.body) { style, element -> element.documentStyle(style) }
                            val bottom = when {
                                index == offsets.last() - 1 -> 16.dp
                                item is DocumentLazyItem.ListRow && item.rowIndex < item.entries.lastIndex -> 4.dp
                                index + 1 == offsets[entryIndex + 1] -> 12.dp
                                else -> 0.dp
                            }
                            val padding = Modifier.padding(horizontal = 16.dp)
                                .padding(top = if (index == 0) 16.dp else 0.dp, bottom = bottom)
                            val itemModifier = if (localIndex == 0) {
                                padding.then(documentAnchor(renderer.itemStartRequest(entryIndex)))
                            } else padding
                            when (item) {
                                is DocumentLazyItem.Block -> LazyDocumentBlock(item, localIndex, viewportWidth, renderer, style, itemModifier)
                                is DocumentLazyItem.ListRow -> {
                                    val listStyle = item.list.documentStyle(style)
                                    val markerStyle = listStyle.copy(fontFeatureSettings = "'kern' 0")
                                    val width = markerWidths[item.list]?.takeIf { it.first == listStyle }?.second ?: with(density) {
                                        // Bound the marker column by measuring each glyph once, not each row.
                                        val glyphWidths = mutableMapOf<Char, Int>()
                                        item.markerColumns.sumOf { column ->
                                            column.maxOf { char ->
                                                glyphWidths.getOrPut(char) {
                                                    measure.measure(char.toString(), style = markerStyle).size.width
                                                }
                                            }
                                        }.toDp()
                                    }.also { markerWidths[item.list] = listStyle to it }
                                    DocumentListRow(item.entries[item.rowIndex], width, renderer, listStyle, itemModifier, markerStyle)
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}

@Composable
internal fun NativeDocumentContent(
    content: String,
    baseUrl: String?,
    modifier: Modifier = Modifier,
    isMarkdown: Boolean = false,
    pendingContent: @Composable () -> Unit,
) {
    val document = rememberNativeDocument(content, isMarkdown, lazy = false)
    if (document == null) {
        Box(modifier) { pendingContent() }
        return
    }
    NativeDocumentContent(document, baseUrl, modifier)
}

@Composable
internal fun NativeDocumentContent(document: NativeDocument, baseUrl: String?, modifier: Modifier = Modifier) {
    val renderer = rememberDocumentRenderer(document, baseUrl)
    BoxWithConstraints(modifier.fillMaxWidth()) {
        CompositionLocalProvider(LocalDocumentWidth provides maxWidth) {
            SelectionContainer {
                DocumentBlocks(document.blocks, renderer, renderer.palette.body, Modifier.fillMaxWidth())
            }
        }
    }
}

@Composable
internal fun rememberNativeDocument(content: String?, isMarkdown: Boolean = false, lazy: Boolean = false): NativeDocument? {
    var document by remember(content, isMarkdown, lazy) { mutableStateOf<NativeDocument?>(null) }
    LaunchedEffect(content, isMarkdown, lazy) {
        if (content != null) document = withContext(Dispatchers.Default) { NativeDocument.parse(content, isMarkdown, lazy) }
    }
    return document
}

internal class DocumentRequest(val destination: DocumentDestination, val complete: () -> Unit)

internal class DocumentRenderer(
    val baseUrl: String?,
    val palette: DocumentPalette,
    val codeSyntax: DocumentCodeSyntax,
    val imageSelections: DocumentImageSelections,
    val follow: (String) -> Unit,
    private val requested: () -> DocumentRequest?,
) {
    @Composable
    fun requestFor(element: Element): DocumentRequest? = matching(element) { it.element === element }

    @Composable
    fun requestFor(elements: Set<Element>): DocumentRequest? =
        if (elements.isEmpty()) null else matching(elements) { it.element in elements }

    @Composable
    fun disclosureRequest(element: Element): DocumentRequest? = matching(element) { element in it.disclosures }

    @Composable
    fun itemStartRequest(index: Int): DocumentRequest? = matching(index) { it.anchorAtItemStart && it.blockIndex == index }

    @Composable
    fun tableRequest(table: Element): DocumentRequest? = matching(table) { destination ->
        val target = destination.element
        when (target.normalName()) {
            "thead", "tbody", "tfoot", "colgroup" -> target.parent() === table
            "tr", "col" -> target.parent() === table || target.parent()?.parent() === table
            else -> false
        }
    }

    @Composable
    private fun matching(key: Any, matches: (DocumentDestination) -> Boolean): DocumentRequest? =
        remember(this, key) { derivedStateOf(structuralEqualityPolicy()) { requested()?.takeIf { matches(it.destination) } } }.value
}

internal data class DocumentPalette(
    val body: TextStyle,
    val muted: Color,
    val link: Color,
    val border: Color,
    val inset: Color,
    val alternate: Color,
    val dark: Boolean,
)

@Composable
private fun rememberDocumentRenderer(
    document: NativeDocument?,
    baseUrl: String?,
    reveal: suspend (DocumentDestination) -> Unit = {},
): DocumentRenderer {
    val uriHandler = LocalUriHandler.current
    val palette = documentPalette()
    val scope = rememberCoroutineScope()
    val latestReveal by rememberUpdatedState(reveal)
    val codeSyntax = remember(document) { DocumentCodeSyntax() }
    val imageSelections = remember(document) { DocumentImageSelections() }
    return remember(document, baseUrl, palette, uriHandler) {
        var request by mutableStateOf<DocumentRequest?>(null)
        var navigation: Job? = null
        DocumentRenderer(baseUrl, palette, codeSyntax, imageSelections, follow = follow@{ target ->
            val uri = target.toDocumentUri(baseUrl) ?: return@follow
            val fragment = uri.fragment
            if (fragment != null && (target.startsWith('#') || baseUrl?.let { RegistryUrls.isInPageAnchor(uri.toString(), it) } == true)) {
                val anchors = document?.anchors ?: return@follow
                val lower = fragment.lowercase()
                val destination = anchors[fragment] ?: anchors[lower]
                    ?: anchors["user-content-$fragment"] ?: anchors["user-content-$lower"] ?: return@follow
                navigation?.cancel()
                navigation = scope.launch {
                    latestReveal(destination)
                    request = DocumentRequest(destination) { request = null }
                }
            } else {
                val url = uri.toString()
                if (RegistryUrls.isWebUrl(url) || uri.scheme.equals("mailto", ignoreCase = true)) {
                    try {
                        uriHandler.openUri(url)
                    } catch (_: IllegalArgumentException) {
                        // No app handles this link.
                    }
                }
            }
        }, requested = { request })
    }
}

private fun String.toDocumentUri(baseUrl: String?): URI? = runCatching {
    val target = URI(trim().replace(" ", "%20"))
    if (baseUrl == null) target else URI(baseUrl).resolve(target)
}.getOrNull()

@Composable
private fun documentPalette(): DocumentPalette {
    val dark = isInDarkTheme()
    return when (LocalUiMode.current) {
        UiMode.Material -> MaterialTheme.colorScheme.run {
            DocumentPalette(
                TextStyle(color = onSurface, fontSize = 15.sp, lineHeight = 23.sp),
                onSurfaceVariant, primary, outlineVariant, surfaceContainerHigh, surfaceContainerLow, dark,
            )
        }
        UiMode.Miuix -> MiuixTheme.colorScheme.run {
            DocumentPalette(
                TextStyle(color = onSurface, fontSize = 15.sp, lineHeight = 23.sp),
                onSurfaceVariantSummary, primary, outline.copy(alpha = 0.5f),
                onSurface.copy(alpha = if (dark) 0.08f else 0.045f).compositeOver(surface), surfaceVariant, dark,
            )
        }
    }
}

@Composable
private fun DocumentBlocks(
    blocks: List<List<Node>>,
    renderer: DocumentRenderer,
    style: TextStyle,
    modifier: Modifier = Modifier,
    spacing: Arrangement.Vertical = Arrangement.spacedBy(12.dp),
) {
    Column(modifier, verticalArrangement = spacing) {
        for (block in blocks) DocumentBlock(block, renderer, style)
    }
}

@Composable
private fun DocumentChildren(
    element: Element,
    renderer: DocumentRenderer,
    style: TextStyle,
    modifier: Modifier = Modifier,
) {
    val blocks = remember(element) { documentBlocks(element.childNodes()) }
    DocumentBlocks(blocks, renderer, style, modifier)
}

@Composable
private fun DocumentBlock(
    nodes: List<Node>,
    renderer: DocumentRenderer,
    style: TextStyle,
    modifier: Modifier = Modifier,
) {
    val floated = remember(nodes) { floatImage(nodes) }
    if (floated != null) {
        DocumentFloatBlock(nodes, floated, renderer, style, modifier)
        return
    }
    val element = nodes.singleOrNull() as? Element
    if (element == null || !element.isDocumentBlock()) {
        DocumentText(nodes, renderer, style, modifier)
        return
    }
    val formatted = element.documentStyle(style)
    val blockModifier = modifier.then(documentAnchor(element, renderer))
    when (element.normalName()) {
        "p", "summary" -> DocumentText(element.childNodes(), renderer, formatted, blockModifier)
        "h1", "h2", "h3", "h4", "h5", "h6" -> {
            val level = element.normalName()[1].digitToInt()
            val size = headingSizes[level - 1]
            Column(blockModifier.semantics { heading() }, verticalArrangement = Arrangement.spacedBy(6.dp)) {
                DocumentText(
                    element.childNodes(), renderer,
                    formatted.copy(fontSize = size.sp, lineHeight = (size * 1.25f).sp, fontWeight = FontWeight.SemiBold),
                )
                if (level <= 2) DocumentRule(renderer)
            }
        }
        "hr" -> DocumentRule(renderer, blockModifier)
        "pre" -> {
            val scroll = rememberScrollState()
            val overflows by remember(scroll) { derivedStateOf { scroll.viewportSize > 0 && scroll.maxValue > 0 } }
            DocumentText(
                element.childNodes(), renderer,
                formatted.copy(fontFamily = FontFamily.Monospace, fontSize = 13.sp, lineHeight = 20.sp),
                blockModifier
                    .fillMaxWidth()
                    .background(renderer.palette.inset, RoundedCornerShape(10.dp))
                    .horizontalScroll(scroll, enabled = overflows)
                    .padding(16.dp),
                preserveWhitespace = true,
                codeHighlights = renderer.codeSyntax.rememberHighlights(element),
            )
        }
        "ol", "ul" -> DocumentList(element, renderer, formatted, blockModifier)
        "dt" -> DocumentChildren(element, renderer, formatted.copy(fontWeight = FontWeight.SemiBold), blockModifier)
        "dd" -> DocumentChildren(element, renderer, formatted, blockModifier.padding(start = 18.dp))
        "dl" -> DocumentBlocks(
            remember(element) { documentBlocks(element.childNodes()) }, renderer, formatted, blockModifier,
            spacing = Arrangement.spacedBy(6.dp),
        )
        "blockquote" -> DocumentQuote(element, renderer, formatted.copy(color = renderer.palette.muted), null, blockModifier)
        "details" -> DocumentDetails(element, renderer, formatted, blockModifier)
        "table" -> TableDirection(formatted) {
            DocumentTable(
                element, renderer.palette.border, renderer.palette.alternate, renderer.palette.inset, blockModifier,
                request = renderer.tableRequest(element),
            ) { cell, alignment, header ->
                DocumentCell(cell, alignment, header, renderer, formatted)
            }
        }
        "figcaption" -> DocumentChildren(element, renderer, formatted.copy(color = renderer.palette.muted, fontStyle = FontStyle.Italic), blockModifier)
        "div" -> {
            val accent = if (element.hasClass("markdown-alert")) alertColor(element, renderer.palette) else null
            if (accent == null) DocumentChildren(element, renderer, formatted, blockModifier)
            else DocumentQuote(element, renderer, formatted, accent, blockModifier)
        }
        else -> DocumentChildren(element, renderer, formatted, blockModifier)
    }
}

@Composable
private fun DocumentFloatBlock(
    nodes: List<Node>,
    floated: DocumentFloatImage,
    renderer: DocumentRenderer,
    style: TextStyle,
    modifier: Modifier,
) {
    val documentWidth = LocalDocumentWidth.current
    val first = nodes.first() as Element
    val hasOpeningText = remember(floated) { floated.openingText.any(Node::isDocumentContent) }
    val imageAnchors = remember(first, floated, hasOpeningText) {
        buildSet {
            add(floated.source)
            add(floated.image)
            add(floated.fallback)
            if (!hasOpeningText) add(first)
        }.filterTo(mutableSetOf()) { it.hasAttr("id") || it.hasAttr("name") }
    }
    SubcomposeLayout(modifier.fillMaxWidth()) { constraints ->
        val width = constraints.maxWidth
        val image = subcompose(-1) {
            val image = rememberDocumentImage(floated.image, renderer.baseUrl, renderer.imageSelections, width.toDp(), documentWidth, style.color)
            val click = floated.href?.let { href -> { renderer.follow(href) } }
            image.Content(onClick = click, modifier = documentAnchor(renderer.requestFor(imageAnchors)))
        }.single().measure(Constraints(maxWidth = width))
        val spacing = 12.dp.roundToPx()
        val textWidth = (width - image.width - spacing).coerceAtLeast(0)
        val paragraphConstraints = Constraints.fixedWidth(width)
        val paragraphs = ArrayList<Pair<Placeable, Int>>(nodes.size)
        var bottom = 0
        fun measureParagraph(index: Int, content: List<Node>, paragraph: Element?) {
            val y = if (paragraphs.isEmpty()) 0 else bottom + spacing
            val exclusion = if (y < image.height) DocumentTextExclusion(textWidth, image.height - y, floated.onLeft) else null
            val text = subcompose(index) {
                val anchor = if (paragraph == null) Modifier else documentAnchor(paragraph, renderer)
                Box(anchor) {
                    DocumentText(content, renderer, paragraph?.documentStyle(style) ?: style, exclusion = exclusion)
                }
            }.single().measure(paragraphConstraints)
            paragraphs.add(text to y)
            bottom = y + text.height
        }
        if (hasOpeningText) measureParagraph(0, floated.openingText, first.takeIf { it.normalName() == "p" })
        for (index in floated.nextParagraph until nodes.size) {
            val paragraph = nodes[index] as Element
            measureParagraph(index, paragraph.childNodes(), paragraph)
        }
        layout(width, constraints.constrainHeight(maxOf(image.height, bottom))) {
            image.place(if (floated.onLeft) 0 else width - image.width, 0)
            for ((paragraph, y) in paragraphs) paragraph.place(0, y)
        }
    }
}

private val headingSizes = intArrayOf(29, 24, 20, 18, 16, 15)

private fun alertColor(element: Element, colors: DocumentPalette): Color {
    val dark = colors.dark
    return when {
        element.hasClass("markdown-alert-note") -> if (dark) Color(0xff79c0ff) else Color(0xff0969da)
        element.hasClass("markdown-alert-tip") -> if (dark) Color(0xff56d364) else Color(0xff1a7f37)
        element.hasClass("markdown-alert-important") -> if (dark) Color(0xffd2a8ff) else Color(0xff8250df)
        element.hasClass("markdown-alert-warning") -> if (dark) Color(0xffe3b341) else Color(0xff9a6700)
        element.hasClass("markdown-alert-caution") -> if (dark) Color(0xffff7b72) else Color(0xffcf222e)
        else -> colors.link
    }
}

@Composable
private fun DocumentQuote(element: Element, renderer: DocumentRenderer, style: TextStyle, accent: Color?, modifier: Modifier) {
    val blocks = remember(element) { documentBlocks(element.childNodes()) }
    Column(
        modifier.fillMaxWidth().drawLeadingBorder(accent ?: renderer.palette.border).padding(start = 14.dp),
        verticalArrangement = Arrangement.spacedBy(8.dp),
    ) {
        for (block in blocks) {
            val child = block.singleOrNull() as? Element
            val titleStyle = if (accent != null && child?.hasClass("markdown-alert-title") == true) {
                style.copy(color = accent, fontWeight = FontWeight.SemiBold)
            } else style
            DocumentBlock(block, renderer, titleStyle)
        }
    }
}

@Composable
private fun DocumentRule(renderer: DocumentRenderer, modifier: Modifier = Modifier) {
    Box(modifier.fillMaxWidth().height(1.dp).background(renderer.palette.border))
}

@Composable
private fun DocumentDetails(element: Element, renderer: DocumentRenderer, style: TextStyle, modifier: Modifier) {
    val summary = remember(element) { element.children().firstOrNull { it.normalName() == "summary" } }
    val blocks = remember(element, summary) { documentBlocks(element.childNodes().filterNot { it === summary }) }
    var expanded by rememberSaveable(element.id(), summary?.text(), element.hasAttr("open")) { mutableStateOf(element.hasAttr("open")) }
    val request = renderer.disclosureRequest(element)
    LaunchedEffect(request) { if (request != null) expanded = true }
    Column(modifier, verticalArrangement = Arrangement.spacedBy(8.dp)) {
        Row(
            Modifier.fillMaxWidth()
                .clickable(role = Role.Button) { expanded = !expanded }
                .semantics {
                    if (expanded) collapse { expanded = false; true }
                    else expand { expanded = true; true }
                }
                .padding(vertical = 4.dp),
            horizontalArrangement = Arrangement.spacedBy(8.dp),
        ) {
            BasicText(if (expanded) "\u25BE" else "\u25B8", style = style.copy(color = renderer.palette.muted))
            if (summary == null) {
                BasicText(stringResource(R.string.tab_info), style = style)
            } else {
                DocumentText(summary.childNodes(), renderer, summary.documentStyle(style), Modifier.weight(1f).then(documentAnchor(summary, renderer)))
            }
        }
        if (expanded) DocumentBlocks(blocks, renderer, style, Modifier.padding(start = 16.dp))
    }
}

@Composable
private fun LazyDocumentBlock(item: DocumentLazyItem.Block, index: Int, viewportWidth: Dp, renderer: DocumentRenderer, style: TextStyle, modifier: Modifier) {
    val table = item.tablePlan
    if (table == null) {
        DocumentBlock(item.nodes, renderer, style, modifier)
    } else {
        val element = item.nodes.single() as Element
        val formatted = element.documentStyle(style)
        val tableModifier = if (index == 0) modifier.then(documentAnchor(element, renderer)) else modifier
        val density = LocalDensity.current
        val tableWidth = with(density) { (viewportWidth.roundToPx() - 2 * 16.dp.roundToPx()).coerceAtLeast(0).toDp() }
        TableDirection(formatted) {
            table.Item(
                index, tableWidth,
                renderer.palette.border, renderer.palette.alternate, renderer.palette.inset,
                tableModifier, renderer.tableRequest(element),
            ) { cell, alignment, header ->
                DocumentCell(cell, alignment, header, renderer, formatted)
            }
        }
    }
}

@Composable
private fun TableDirection(style: TextStyle, content: @Composable () -> Unit) {
    val direction = when (style.textDirection) {
        TextDirection.Rtl -> LayoutDirection.Rtl
        TextDirection.Ltr -> LayoutDirection.Ltr
        else -> LocalLayoutDirection.current
    }
    CompositionLocalProvider(LocalLayoutDirection provides direction, content = content)
}

@Composable
private fun DocumentCell(cell: Element, alignment: TextAlign, header: Boolean, renderer: DocumentRenderer, style: TextStyle) {
    val direction = if (LocalLayoutDirection.current == LayoutDirection.Rtl) TextDirection.Rtl else TextDirection.Ltr
    val cellStyle = style.copy(textAlign = alignment, textDirection = direction, fontWeight = if (header) FontWeight.SemiBold else style.fontWeight)
    DocumentChildren(cell, renderer, cell.documentStyle(cellStyle), documentAnchor(cell, renderer))
}

@Composable
private fun DocumentList(element: Element, renderer: DocumentRenderer, style: TextStyle, modifier: Modifier) {
    val entries = remember(element) { documentListEntries(element) }
    val measure = rememberTextMeasurer()
    val density = LocalDensity.current
    val width = remember(entries, measure, density, style) {
        with(density) { (entries.maxOfOrNull { measure.measure(it.marker, style = style).size.width } ?: 0).toDp() }
    }
    Column(modifier, verticalArrangement = Arrangement.spacedBy(4.dp)) {
        for (entry in entries) DocumentListRow(entry, width, renderer, style)
    }
}

@Composable
private fun DocumentListRow(
    entry: DocumentListEntry,
    width: Dp,
    renderer: DocumentRenderer,
    style: TextStyle,
    modifier: Modifier = Modifier,
    markerStyle: TextStyle = style,
) {
    val (item, marker) = entry
    Row(
        modifier.fillMaxWidth().then(documentAnchor(item, renderer)),
        horizontalArrangement = Arrangement.spacedBy(6.dp),
    ) {
        if (marker.isNotEmpty()) {
            BasicText(marker, Modifier.width(width), markerStyle.copy(textAlign = TextAlign.End, color = renderer.palette.muted), softWrap = false)
        }
        DocumentChildren(item, renderer, item.documentStyle(style), Modifier.weight(1f))
    }
}

internal fun Element.documentStyle(style: TextStyle): TextStyle {
    val align = when (attr("align")) {
        "left" -> TextAlign.Left
        "center" -> TextAlign.Center
        "right" -> TextAlign.Right
        "justify" -> TextAlign.Justify
        else -> if (normalName() == "center") TextAlign.Center else style.textAlign
    }
    val direction = when (attr("dir")) {
        "ltr" -> TextDirection.Ltr
        "rtl" -> TextDirection.Rtl
        "auto" -> TextDirection.Content
        else -> style.textDirection
    }
    val locales = attr("lang").takeIf(String::isNotEmpty)?.let(::LocaleList) ?: style.localeList
    return style.copy(textAlign = align, textDirection = direction, localeList = locales)
}

@Composable
internal fun documentAnchor(element: Element, renderer: DocumentRenderer): Modifier {
    if (!element.hasAttr("id")) return Modifier
    return documentAnchor(renderer.requestFor(element))
}

@Composable
internal fun documentAnchor(request: DocumentRequest?, bounds: Rect? = null, waitForBounds: Boolean = false): Modifier {
    if (request == null) return Modifier
    val requester = remember { BringIntoViewRequester() }
    var placed by remember(request) { mutableStateOf(false) }
    LaunchedEffect(request, placed, bounds) {
        if (placed && (!waitForBounds || bounds != null)) {
            requester.bringIntoView(bounds)
            request.complete()
        }
    }
    return Modifier.bringIntoViewRequester(requester).onGloballyPositioned { placed = true }
}
