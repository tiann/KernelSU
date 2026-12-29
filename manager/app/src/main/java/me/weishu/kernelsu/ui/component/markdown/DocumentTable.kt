package me.weishu.kernelsu.ui.component.markdown

import androidx.compose.foundation.ScrollState
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.rememberScrollState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.ui.AbsoluteAlignment
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.drawBehind
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Rect
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.drawscope.DrawScope
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.layout.AlignmentLine
import androidx.compose.ui.layout.FirstBaseline
import androidx.compose.ui.layout.Layout
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalLayoutDirection
import androidx.compose.ui.semantics.CollectionInfo
import androidx.compose.ui.semantics.CollectionItemInfo
import androidx.compose.ui.semantics.SemanticsPropertyKey
import androidx.compose.ui.semantics.collectionInfo
import androidx.compose.ui.semantics.collectionItemInfo
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.isTraversalGroup
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.traversalIndex
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.Constraints
import androidx.compose.ui.unit.Density
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.LayoutDirection
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import org.jsoup.nodes.Element
import org.jsoup.nodes.TextNode
import java.util.PriorityQueue
import java.util.TreeMap
import kotlin.math.roundToInt

private const val MAX_HTML_SPAN = 1_000
private const val MAX_GRID_WIDTH_PX = 1 shl 20
// Leave room in Compose's 24-bit layout bounds for the caption and surrounding content.
private const val MAX_LAYOUT_HEIGHT_PX = 1 shl 23
private val tableWidthPattern = Regex("([0-9]{1,5}(?:\\.[0-9]+)?)\\s*(px|%)?", RegexOption.IGNORE_CASE)
private val cellHorizontalPadding = 8.dp
private val TableHeaderScope = SemanticsPropertyKey<String>("TableHeaderScope", "me.weishu.kernelsu.tableHeaderScope")

/** A table's independently measurable rows, captions, and shared horizontal viewport. */
internal class DocumentTablePlan(val table: Element) {
    private val model = table.parseTable()
    private val bands = model.rowBands()
    private val firstBandItem = if (model.caption?.bottom == false) 1 else 0
    private var cachedColumns: TableColumnOffsets? = null
    // All bands measure to the same horizontal bounds and retain the offset between items.
    val horizontalScrollState by lazy(LazyThreadSafetyMode.NONE) { ScrollState(0) }
    val itemCount = (bands.size + if (model.caption == null) 0 else 1).coerceAtLeast(1)

    fun itemIndexFor(target: Element): Int {
        var element: Element? = target
        while (element != null && element !== table) {
            val caption = model.caption
            if (caption != null && caption.element === element) return if (caption.bottom) itemCount - 1 else 0
            val anchor = model.anchors[element]
            if (anchor != null) return itemIndexForRow(anchor.row(model.rows.size))
            if (element.normalName() == "tr") {
                val row = model.rows.indexOfFirst { it.element === element }
                if (row >= 0) return itemIndexForRow(row)
            }
            element = element.parent()
        }
        return 0
    }

    private fun itemIndexForRow(row: Int): Int {
        val index = bands.binarySearchBy(row) { it.startRow }
        return firstBandItem + if (index >= 0) index else -index - 2
    }

    private fun columnOffsets(viewport: Int, density: Density): IntArray {
        val cached = cachedColumns
        if (cached != null && cached.viewport == viewport && cached.density == density) return cached.offsets
        val offsets = model.columnOffsets(viewport, density)
        cachedColumns = TableColumnOffsets(viewport, density, offsets)
        return offsets
    }

    @Composable
    fun Item(
        index: Int,
        viewportWidth: Dp,
        borderColor: Color,
        alternateColor: Color,
        headerColor: Color,
        modifier: Modifier = Modifier,
        request: DocumentRequest? = null,
        content: @Composable (element: Element, alignment: TextAlign, header: Boolean) -> Unit,
    ) {
        val density = LocalDensity.current
        val viewport = with(density) { viewportWidth.roundToPx() }
        val columns = columnOffsets(viewport, density)
        val gridWidth = columns.last()
        val direction = model.direction ?: LocalLayoutDirection.current
        val position = model.position
        CompositionLocalProvider(LocalLayoutDirection provides direction) {
            Box(
                modifier = if (position == Alignment.TopStart) modifier else modifier.fillMaxWidth(),
                contentAlignment = position,
            ) {
                val band = bands.getOrNull(index - firstBandItem)
                val caption = model.caption
                if (band != null) {
                    DocumentTableGrid(
                        model, band, columns, viewport, borderColor, alternateColor, headerColor,
                        scrollState = if (gridWidth > viewport) horizontalScrollState else null,
                        request = request,
                        content = content,
                    )
                } else if (caption != null) {
                    val width = with(density) { minOf(viewport, gridWidth.takeIf { it > 0 } ?: viewport).toDp() }
                    DocumentTableCaption(caption, Modifier.width(width), content)
                }
            }
        }
    }
}

/**
 * A table takes its viewport from its own parent, including when nested in a cell.
 * The caller owns vertical scrolling and supplies the caption and cell bodies.
 * The content slot receives the layout direction inherited by each cell or caption.
 */
@Composable
internal fun DocumentTable(
    table: Element,
    borderColor: Color,
    alternateColor: Color,
    headerColor: Color,
    modifier: Modifier = Modifier,
    request: DocumentRequest? = null,
    content: @Composable (element: Element, alignment: TextAlign, header: Boolean) -> Unit,
) {
    val model = remember(table) { table.parseTable() }
    val direction = model.direction ?: LocalLayoutDirection.current
    val position = model.position
    CompositionLocalProvider(LocalLayoutDirection provides direction) {
        BoxWithConstraints(
            modifier = if (position == Alignment.TopStart) modifier else modifier.fillMaxWidth(),
            contentAlignment = position,
        ) {
            val density = LocalDensity.current
            val viewport = if (constraints.hasBoundedWidth) constraints.maxWidth else with(density) { 480.dp.roundToPx() }
            val columns = remember(model, viewport, density) { model.columnOffsets(viewport, density) }
            val gridWidth = columns.last()
            val captionWidth = with(density) { minOf(viewport, gridWidth.takeIf { it > 0 } ?: viewport).toDp() }
            Column {
                val caption = model.caption
                if (caption != null && !caption.bottom) DocumentTableCaption(caption, Modifier.width(captionWidth), content)
                if (model.rows.isNotEmpty() || model.anchors.isNotEmpty()) {
                    DocumentTableGrid(
                        model = model,
                        band = model.fullBand,
                        columns = columns,
                        viewport = viewport,
                        borderColor = borderColor,
                        alternateColor = alternateColor,
                        headerColor = headerColor,
                        scrollState = if (gridWidth > viewport) rememberScrollState() else null,
                        request = request,
                        content = content,
                    )
                }
                if (caption != null && caption.bottom) DocumentTableCaption(caption, Modifier.width(captionWidth), content)
            }
        }
    }
}

@Composable
private fun DocumentTableCaption(
    caption: TableCaption,
    modifier: Modifier,
    content: @Composable (Element, TextAlign, Boolean) -> Unit,
) {
    val direction = caption.direction ?: LocalLayoutDirection.current
    CompositionLocalProvider(LocalLayoutDirection provides direction) {
        Column(
            modifier = modifier.padding(horizontal = cellHorizontalPadding, vertical = 6.dp),
            horizontalAlignment = caption.alignment.horizontalAlignment(),
        ) {
            content(caption.element, caption.alignment, false)
        }
    }
}

@Composable
private fun DocumentTableGrid(
    model: TableModel,
    band: TableBand,
    columns: IntArray,
    viewport: Int,
    borderColor: Color,
    alternateColor: Color,
    headerColor: Color,
    scrollState: ScrollState?,
    request: DocumentRequest?,
    content: @Composable (Element, TextAlign, Boolean) -> Unit,
) {
    val cells = remember(model, band) { model.cells.subList(band.startCell, band.endCell) }
    val rowOffsets = remember(model, band) { mutableStateOf<IntArray?>(null) }
    val direction = LocalLayoutDirection.current
    val anchor = request?.destination?.element?.let(model.anchors::get)?.takeIf {
        val row = it.row(model.rows.size)
        row >= band.startRow && (row < band.endRow || model.rows.isEmpty())
    }
    val anchorBounds = if (anchor != null) {
        remember(model, request, columns, viewport, direction) { mutableStateOf<Rect?>(null) }
    } else {
        null
    }
    val modifier = if (scrollState != null) {
        val width = with(LocalDensity.current) { viewport.toDp() }
        Modifier.widthIn(max = width).horizontalScroll(scrollState)
    } else {
        Modifier
    }
    Layout(
        modifier = modifier
            .then(documentAnchor(request.takeIf { anchor != null }, anchorBounds?.value, waitForBounds = true))
            .semantics(mergeDescendants = true) {
                isTraversalGroup = true
                collectionInfo = CollectionInfo(model.rows.size, model.edges.last())
            }
            .drawBehind {
                rowOffsets.value?.let { rows -> drawTableGrid(model, band, cells, columns, rows, borderColor, alternateColor, headerColor) }
            },
        content = {
            cells.forEachIndexed { index, cell ->
                CompositionLocalProvider(LocalLayoutDirection provides (cell.direction ?: direction)) {
                    Column(
                        modifier = Modifier
                            .semantics(mergeDescendants = true) {
                                isTraversalGroup = true
                                traversalIndex = (band.startCell + index).toFloat()
                                collectionItemInfo = CollectionItemInfo(cell.row, cell.rowSpan, cell.column, cell.columnSpan)
                                if (cell.header) heading()
                                cell.headerScope?.let { this[TableHeaderScope] = it }
                            }
                            .padding(horizontal = cellHorizontalPadding, vertical = 6.dp),
                        horizontalAlignment = cell.alignment.horizontalAlignment(),
                    ) {
                        content(cell.element, cell.alignment, cell.header)
                    }
                }
            }
        },
    ) { measurables, constraints ->
        val placeables = measurables.mapIndexed { index, measurable ->
            val cell = cells[index]
            val width = columns[cell.endTrack] - columns[cell.startTrack]
            measurable.measure(Constraints.fitPrioritizingWidth(width, width, 0, Constraints.Infinity))
        }
        val baselines = if (band.hasBaselines) IntArray(band.endRow - band.startRow) else null
        if (baselines != null) {
            cells.forEachIndexed { index, cell ->
                if (cell.vertical == CellVertical.Baseline) {
                    val baseline = placeables[index][FirstBaseline]
                    val row = cell.row - band.startRow
                    if (baseline != AlignmentLine.Unspecified) baselines[row] = maxOf(baselines[row], baseline)
                }
            }
        }
        fun baselineShift(index: Int, cell: TableCell): Int {
            if (baselines == null || cell.vertical != CellVertical.Baseline) return 0
            val baseline = placeables[index][FirstBaseline]
            return if (baseline == AlignmentLine.Unspecified) 0 else baselines[cell.row - band.startRow] - baseline
        }
        val minimumRowHeight = 24.dp.roundToPx()
        val rowHeights = IntArray(band.endRow - band.startRow) { minimumRowHeight }
        cells.forEachIndexed { index, cell ->
            if (cell.rowSpan == 1) {
                val row = cell.row - band.startRow
                rowHeights[row] = maxOf(rowHeights[row], placeables[index].height + baselineShift(index, cell))
            }
        }
        cells.forEachIndexed { index, cell ->
            if (cell.rowSpan > 1) {
                val row = cell.row - band.startRow
                rowHeights.growRange(row, row + cell.rowSpan, placeables[index].height + baselineShift(index, cell))
            }
        }
        val rows = rowHeights.toOffsets(MAX_LAYOUT_HEIGHT_PX)
        rowOffsets.value = rows
        if (anchor != null && anchorBounds != null) {
            anchorBounds.value = anchor.bounds(model.edges, band.startRow, columns, rows, viewport, direction)
        }
        layout(maxOf(columns.last(), constraints.minWidth), rows.last().coerceIn(constraints.minHeight, constraints.maxHeight)) {
            cells.forEachIndexed { index, cell ->
                val placeable = placeables[index]
                val row = cell.row - band.startRow
                val top = rows[row]
                val freeHeight = (rows[row + cell.rowSpan] - top - placeable.height).coerceAtLeast(0)
                val y = top + when (cell.vertical) {
                    CellVertical.Top -> 0
                    CellVertical.Middle -> freeHeight / 2
                    CellVertical.Bottom -> freeHeight
                    CellVertical.Baseline -> baselineShift(index, cell).coerceAtMost(freeHeight)
                }
                val left = columns[cell.startTrack]
                val width = columns[cell.endTrack] - left
                val x = left + cell.alignment.horizontalAlignment().align(placeable.width, width, layoutDirection).let {
                    if (layoutDirection == LayoutDirection.Ltr) it else width - placeable.width - it
                }.coerceAtLeast(0)
                placeable.placeRelative(x, y)
            }
        }
    }
}

private fun DrawScope.drawTableGrid(
    model: TableModel,
    band: TableBand,
    cells: List<TableCell>,
    columns: IntArray,
    rows: IntArray,
    borderColor: Color,
    alternateColor: Color,
    headerColor: Color,
) {
    val width = columns.last().toFloat()
    val height = rows.last().toFloat()
    val border = 1.dp.toPx()
    for (row in band.startRow until band.endRow) {
        val color = when {
            model.rows[row].header -> headerColor
            row % 2 == 1 -> alternateColor
            else -> continue
        }
        val index = row - band.startRow
        drawRect(color, Offset(0f, rows[index].toFloat()), Size(width, (rows[index + 1] - rows[index]).toFloat()))
    }
    for (cell in cells) {
        val start = columns[cell.startTrack]
        val end = columns[cell.endTrack]
        val x = if (layoutDirection == LayoutDirection.Ltr) start.toFloat() else width - end
        val row = cell.row - band.startRow
        val y = rows[row].toFloat()
        val cellWidth = (end - start).toFloat()
        val cellHeight = (rows[row + cell.rowSpan] - rows[row]).toFloat()
        if (cellWidth <= 0f || cellHeight <= 0f) continue
        if (cell.header && !model.rows[cell.row].header) drawRect(headerColor, Offset(x, y), Size(cellWidth, cellHeight))
        // Half a border from each neighbor makes adjoining edges a single line.
        val stroke = minOf(border / 2, cellWidth, cellHeight)
        drawRect(borderColor, Offset(x + stroke / 2, y + stroke / 2), Size(cellWidth - stroke, cellHeight - stroke), style = Stroke(stroke))
    }
    val stroke = minOf(border / 2, width, height)
    if (stroke <= 0f) return
    if (band.startRow == 0 && band.endRow == model.rows.size) {
        drawRect(borderColor, Offset(stroke / 2, stroke / 2), Size(width - stroke, height - stroke), style = Stroke(stroke))
        return
    }
    // Draw the outside edges without adding a second horizontal border between items.
    val top = if (band.startRow == 0) stroke else 0f
    val bottom = if (band.endRow == model.rows.size) minOf(stroke, height - top) else 0f
    val sidesHeight = height - top - bottom
    if (top > 0f) drawRect(borderColor, Offset.Zero, Size(width, top))
    if (bottom > 0f) drawRect(borderColor, Offset(0f, height - bottom), Size(width, bottom))
    if (sidesHeight > 0f) {
        drawRect(borderColor, Offset(0f, top), Size(stroke, sidesHeight))
        val right = maxOf(stroke, width - stroke)
        drawRect(borderColor, Offset(right, top), Size(width - right, sidesHeight))
    }
}

private data class TableModel(
    val rows: List<TableRow>,
    val cells: List<TableCell>,
    val columns: List<TableColumn>,
    val edges: IntArray,
    val anchors: Map<Element, TableAnchor>,
    val caption: TableCaption?,
    val width: TableWidth?,
    val alignment: TextAlign?,
    val direction: LayoutDirection?,
    val hasBaselines: Boolean,
) {
    val fullBand = TableBand(0, rows.size, 0, cells.size, hasBaselines)

    val position get() = when (alignment) {
        TextAlign.Left -> AbsoluteAlignment.TopLeft
        TextAlign.Center -> Alignment.TopCenter
        TextAlign.Right -> AbsoluteAlignment.TopRight
        else -> Alignment.TopStart
    }

    fun rowBands(): List<TableBand> = buildList {
        var startRow = 0
        var startCell = 0
        while (startRow < rows.size) {
            var endRow = startRow + 1
            var endCell = startCell
            var hasBaselines = false
            // Follow transitive rowspans so every cell and all rows it sizes stay in one item.
            while (endCell < cells.size) {
                val cell = cells[endCell]
                if (cell.row >= endRow) break
                endRow = maxOf(endRow, cell.row + cell.rowSpan)
                hasBaselines = hasBaselines || cell.vertical == CellVertical.Baseline
                endCell++
            }
            add(TableBand(startRow, endRow, startCell, endCell, hasBaselines))
            startRow = endRow
            startCell = endCell
        }
        if (isEmpty() && anchors.isNotEmpty()) add(fullBand)
    }
}

private data class TableRow(val element: Element, val header: Boolean)

private data class TableBand(
    val startRow: Int,
    val endRow: Int,
    val startCell: Int,
    val endCell: Int,
    val hasBaselines: Boolean,
)

private data class TableColumnOffsets(val viewport: Int, val density: Density, val offsets: IntArray)

private data class TableCaption(
    val element: Element,
    val alignment: TextAlign,
    val bottom: Boolean,
    val direction: LayoutDirection?,
    val text: TableTextWidth,
)

private class TableCell(
    val element: Element,
    val row: Int,
    val column: Int,
    val rowSpan: Int,
    val columnSpan: Int,
    val header: Boolean,
    val headerScope: String?,
    val alignment: TextAlign,
    val vertical: CellVertical,
    val direction: LayoutDirection?,
    val width: TableWidth?,
    val text: TableTextWidth,
) {
    var startTrack = 0
    var endTrack = 0
}

private data class TableColumn(val start: Int, val end: Int, val width: TableWidth?, val alignment: TextAlign?, val vertical: CellVertical?)
private sealed interface TableAnchor {
    class Rows(val start: Int, val end: Int) : TableAnchor
    class Columns(val start: Int, val end: Int) : TableAnchor

    fun row(rowCount: Int): Int = when (this) {
        is Rows -> minOf(start, (rowCount - 1).coerceAtLeast(0))
        is Columns -> 0
    }
}

private fun TableAnchor.bounds(
    edges: IntArray,
    firstRow: Int,
    columns: IntArray,
    rows: IntArray,
    viewport: Int,
    direction: LayoutDirection,
): Rect {
    val width = columns.last()
    val start: Int
    val end: Int
    val top: Int
    val bottom: Int
    // Target the leading edge so a group larger than the viewport still scrolls into view.
    when (this) {
        is TableAnchor.Rows -> {
            start = 0
            end = width
            top = rows[this.start - firstRow]
            bottom = rows[minOf(this.end, this.start + 1) - firstRow]
        }
        is TableAnchor.Columns -> {
            start = columns[edges.binarySearch(this.start)]
            end = minOf(columns[edges.binarySearch(this.end)], start + viewport)
            top = 0
            bottom = minOf(rows.last(), 1)
        }
    }
    val left = if (direction == LayoutDirection.Rtl) width - end else start
    val right = if (direction == LayoutDirection.Rtl) width - start else end
    return Rect(left.toFloat(), top.toFloat(), right.toFloat(), bottom.toFloat())
}

private data class RowSpan(val start: Int, val end: Int, val endRow: Int)
private enum class CellVertical { Top, Middle, Bottom, Baseline }

private fun Element.parseTable(): TableModel {
    val children = children()
    val columns = mutableListOf<TableColumn>()
    val edges = sortedSetOf(0)
    val rows = mutableListOf<TableRow>()
    val cells = mutableListOf<TableCell>()
    val anchors = mutableMapOf<Element, TableAnchor>()
    var caption: TableCaption? = null
    var hasBaselines = false
    var columnEnd = 0
    fun addColumn(col: Element, group: Element? = null) {
        val start = columnEnd
        columnEnd += col.htmlSpan("span")
        columns += TableColumn(start, columnEnd, col.htmlWidth() ?: group?.htmlWidth(), col.htmlAlignment() ?: group?.htmlAlignment(), col.htmlVertical() ?: group?.htmlVertical())
        if (col.id().isNotEmpty()) anchors[col] = TableAnchor.Columns(start, columnEnd)
        edges += columnEnd
    }
    for (child in children) {
        when (child.normalName()) {
            "caption" -> if (caption == null) {
                caption = TableCaption(
                    child,
                    child.htmlAlignment() ?: TextAlign.Center,
                    child.attr("align").equals("bottom", ignoreCase = true),
                    child.htmlDirection(),
                    child.tableTextWidth(),
                )
            }
            "col" -> addColumn(child)
            "colgroup" -> {
                var hasColumns = false
                val start = columnEnd
                for (col in child.children()) {
                    if (col.normalName() != "col") continue
                    hasColumns = true
                    addColumn(col, child)
                }
                if (!hasColumns) addColumn(child)
                else if (child.id().isNotEmpty()) anchors[child] = TableAnchor.Columns(start, columnEnd)
            }
        }
    }
    fun addRows(groupRows: List<Element>, section: Element?) {
        val headerRow = section?.normalName() == "thead"
        val groupEnd = rows.size + groupRows.size
        if (section != null && section.id().isNotEmpty()) anchors[section] = TableAnchor.Rows(rows.size, groupEnd)
        val sectionAlignment = section?.htmlAlignment()
        val sectionVertical = section?.htmlVertical()
        val sectionDirection = section?.htmlDirection()
        // Only active multirow spans occupy the map; single-row cells move the cursor once.
        val active = TreeMap<Int, RowSpan>()
        val expiring = PriorityQueue<RowSpan>(compareBy { it.endRow })
        for (rowElement in groupRows) {
            val row = rows.size
            rows += TableRow(rowElement, headerRow)
            if (rowElement.id().isNotEmpty()) anchors[rowElement] = TableAnchor.Rows(row, row + 1)
            while (expiring.peek()?.endRow == row) active.remove(expiring.remove().start)
            val rowAlignment = rowElement.htmlAlignment() ?: sectionAlignment
            val rowVertical = rowElement.htmlVertical() ?: sectionVertical
            val rowDirection = rowElement.htmlDirection() ?: sectionDirection
            var column = 0
            var columnIndex = 0
            for (element in rowElement.children()) {
                val tag = element.normalName()
                if (tag != "td" && tag != "th") continue
                val colSpan = element.htmlSpan("colspan")
                val remainingRows = groupEnd - row
                val declaredRowSpan = element.attr("rowspan").trim().toIntOrNull()
                val rowSpan = if (declaredRowSpan == 0) remainingRows
                else minOf(declaredRowSpan?.coerceIn(1, MAX_HTML_SPAN) ?: 1, remainingRows)
                // Find the first contiguous interval that does not overlap an earlier rowspan.
                while (true) {
                    val previous = active.floorEntry(column)?.value
                    if (previous != null && previous.end > column) {
                        column = previous.end
                        continue
                    }
                    val next = active.ceilingEntry(column)?.value ?: break
                    if (next.start >= column + colSpan) break
                    column = next.end
                }
                while (columnIndex < columns.size && column >= columns[columnIndex].end) columnIndex++
                val columnSpec = columns.getOrNull(columnIndex)
                val end = column + colSpan
                val header = tag == "th"
                val vertical = element.htmlVertical() ?: rowVertical ?: columnSpec?.vertical ?: CellVertical.Middle
                hasBaselines = hasBaselines || vertical == CellVertical.Baseline
                cells += TableCell(
                    element, row, column, rowSpan, colSpan, header, if (header) element.htmlHeaderScope() else null,
                    element.htmlAlignment() ?: rowAlignment ?: columnSpec?.alignment ?: if (header) TextAlign.Center else TextAlign.Start,
                    vertical, element.htmlDirection() ?: rowDirection, element.htmlWidth(), element.tableTextWidth(),
                )
                edges += column
                edges += end
                if (rowSpan > 1) {
                    val span = RowSpan(column, end, row + rowSpan)
                    active[column] = span
                    expiring += span
                }
                column = end
            }
        }
    }
    val footers = mutableListOf<Element>()
    var index = 0
    while (index < children.size) {
        val child = children[index++]
        when (child.normalName()) {
            "thead", "tbody" -> addRows(child.children().filter { it.normalName() == "tr" }, child)
            "tfoot" -> footers.add(child)
            "tr" -> {
                val start = index - 1
                while (index < children.size && children[index].normalName() == "tr") index++
                addRows(children.subList(start, index), null)
            }
        }
    }
    for (footer in footers) addRows(footer.children().filter { it.normalName() == "tr" }, footer)
    // Use one display track per distinct boundary interval, not one per possible HTML slot.
    val tracks = edges.toIntArray()
    for (cell in cells) {
        cell.startTrack = tracks.binarySearch(cell.column)
        cell.endTrack = tracks.binarySearch(cell.column + cell.columnSpan)
    }
    return TableModel(rows, cells, columns, tracks, anchors, caption, htmlWidth(), htmlAlignment(), htmlDirection(), hasBaselines)
}

private fun TableModel.columnOffsets(viewport: Int, density: Density): IntArray = with(density) {
    val count = edges.size - 1
    if (count == 0) return@with intArrayOf(0)
    val requested = width?.toPx(viewport, this)
    val reference = requested ?: viewport
    val padding = cellHorizontalPadding.roundToPx() * 2
    val minTrackWidth = 44.dp.roundToPx()
    val char = 7.sp.toPx()
    fun TableTextWidth.minimumWidth(): Int = maxOf(
        if (unsizedEmbedded) 104.dp.roundToPx() else 0,
        padding + (longestWord * char).roundToInt().coerceAtMost(136.dp.roundToPx()),
    )
    fun TableTextWidth.idealWidth(): Int = maxOf(
        if (unsizedEmbedded) 256.dp.roundToPx() else 0,
        padding + declaredImageWidth.dp.roundToPx().coerceAtMost(reference),
        padding + (longestLine * char).roundToInt().coerceAtMost(328.dp.roundToPx()),
    )
    val minWidths = IntArray(count) { minTrackWidth }
    val idealWidths = minWidths.copyOf()
    for (col in columns) {
        val explicit = col.width?.toPx(reference, this) ?: continue
        val start = edges.binarySearch(col.start)
        val end = edges.binarySearch(col.end)
        for (i in start until end) {
            val minimum = (explicit.toLong() * (edges[i + 1] - edges[i])).coerceAtMost(MAX_GRID_WIDTH_PX.toLong()).toInt()
            minWidths[i] = maxOf(minWidths[i], minimum)
            idealWidths[i] = minWidths[i]
        }
    }
    // Set independent widths before distributing deficits requested by spanning cells.
    for (singleTrack in booleanArrayOf(true, false)) {
        for (cell in cells) {
            val start = cell.startTrack
            val end = cell.endTrack
            if ((end == start + 1) != singleTrack) continue
            val explicit = cell.width?.toPx(reference, this) ?: 0
            val minimum = maxOf(explicit, cell.text.minimumWidth())
            val ideal = maxOf(minimum, cell.text.idealWidth())
            minWidths.growRange(start, end, minimum)
            idealWidths.growRange(start, end, ideal)
        }
    }
    // Captions share the visible width of the grid and can widen otherwise narrow tracks.
    caption?.let {
        minWidths.growRange(0, count, minOf(it.text.minimumWidth(), viewport))
        idealWidths.growRange(0, count, minOf(it.text.idealWidth(), viewport))
    }
    var minTotal = 0L
    var idealTotal = 0L
    for (i in 0 until count) {
        idealWidths[i] = maxOf(idealWidths[i], minWidths[i])
        minTotal += minWidths[i]
        idealTotal += idealWidths[i]
    }
    val target = (requested?.toLong() ?: minOf(idealTotal, viewport.toLong())).coerceAtLeast(minTotal).coerceAtMost(MAX_GRID_WIDTH_PX.toLong())
    var remaining = target
    for (i in 0 until count) {
        val chosen = when {
            target < minTotal -> target * minWidths[i] / minTotal
            target < idealTotal -> minWidths[i] + (target - minTotal) * (idealWidths[i] - minWidths[i]) / (idealTotal - minTotal)
            else -> idealWidths[i] + (target - idealTotal) / count
        }
        minWidths[i] = chosen.toInt()
        remaining -= chosen
    }
    for (i in 0 until remaining.toInt()) minWidths[i]++
    minWidths.toOffsets(MAX_GRID_WIDTH_PX)
}

private fun IntArray.growRange(start: Int, end: Int, minimum: Int) {
    if (end == start + 1) {
        this[start] = maxOf(this[start], minimum)
        return
    }
    var deficit = minimum
    for (i in start until end) {
        deficit -= this[i]
        if (deficit <= 0) return
    }
    for (i in start until end) {
        val share = deficit / (end - i)
        this[i] += share
        deficit -= share
    }
}

private fun IntArray.toOffsets(limit: Int): IntArray = IntArray(size + 1).also { offsets ->
    for (i in indices) offsets[i + 1] = (offsets[i] + this[i]).coerceAtMost(limit)
}

private data class TableWidth(val value: Float, val percent: Boolean) {
    fun toPx(reference: Int, density: Density): Int = with(density) {
        (if (percent) reference * (value / 100f) else value.dp.toPx()).roundToInt().coerceAtMost(MAX_GRID_WIDTH_PX)
    }
}

private fun Element.htmlWidth(): TableWidth? {
    val match = tableWidthPattern.matchEntire(attr("width").trim()) ?: return null
    val value = match.groupValues[1].toFloatOrNull() ?: return null
    return TableWidth(value, match.groupValues[2] == "%")
}

private fun Element.htmlSpan(name: String): Int = attr(name).trim().toIntOrNull()?.coerceIn(1, MAX_HTML_SPAN) ?: 1

private fun Element.htmlHeaderScope(): String? = when (val scope = attr("scope").trim().lowercase()) {
    "row", "rowgroup", "col", "colgroup" -> scope
    else -> null
}

private fun Element.htmlAlignment(): TextAlign? = when (attr("align").trim().lowercase()) {
    "left" -> TextAlign.Left
    "center" -> TextAlign.Center
    "right" -> TextAlign.Right
    "justify" -> TextAlign.Justify
    else -> null
}

private fun Element.htmlVertical(): CellVertical? = when (attr("valign").trim().lowercase()) {
    "top" -> CellVertical.Top
    "middle" -> CellVertical.Middle
    "bottom" -> CellVertical.Bottom
    "baseline" -> CellVertical.Baseline
    else -> null
}

private fun Element.htmlDirection(): LayoutDirection? = when (attr("dir").trim().lowercase()) {
    "ltr" -> LayoutDirection.Ltr
    "rtl" -> LayoutDirection.Rtl
    else -> null
}

private fun TextAlign.horizontalAlignment(): Alignment.Horizontal = when (this) {
    TextAlign.Left -> AbsoluteAlignment.Left
    TextAlign.Right -> AbsoluteAlignment.Right
    TextAlign.Center -> Alignment.CenterHorizontally
    else -> Alignment.Start
}

private data class TableTextWidth(
    val longestWord: Int,
    val longestLine: Int,
    val unsizedEmbedded: Boolean,
    val declaredImageWidth: Float,
)

/** Cheap sizing hint only: slots are measured once, without intrinsic calls into nested layouts. */
private fun Element.tableTextWidth(): TableTextWidth {
    var word = 0
    var line = 0
    var longestWord = 0
    var longestLine = 0
    var unsizedEmbedded = false
    var declaredImageWidth = 0f
    var nodeBudget = 256
    var textBudget = 256
    fun newLine() {
        word = 0
        line = 0
    }
    fun recordImage(element: Element) {
        fun Element.absoluteWidth(): Float = htmlWidth()?.takeUnless { it.percent }?.value ?: 0f
        val width = if (element.normalName() == "picture") {
            element.children().maxOfOrNull { child ->
                if (child.normalName() == "source" || child.normalName() == "img") child.absoluteWidth() else 0f
            } ?: 0f
        } else {
            element.absoluteWidth()
        }
        if (width > 0f) declaredImageWidth = maxOf(declaredImageWidth, width)
        else unsizedEmbedded = true
    }
    fun scan(element: Element, depth: Int) {
        if (depth == 24) return
        for (index in 0 until element.childNodeSize()) {
            if (nodeBudget-- <= 0) return
            when (val node = element.childNode(index)) {
                is TextNode -> for (char in node.wholeText) {
                    if (textBudget-- <= 0) break
                    if (char.isWhitespace()) {
                        word = 0
                        if (char == '\n' && element.normalName() == "pre") newLine() else line++
                    } else {
                        // Wide scripts need more room than an average Latin character.
                        val weight = if (char >= '\u2e80') 2 else 1
                        word += weight
                        line += weight
                        longestWord = maxOf(word, longestWord)
                        longestLine = maxOf(line, longestLine)
                    }
                }
                is Element -> when (node.normalName()) {
                    "br" -> newLine()
                    "img", "picture", "svg" -> {
                        recordImage(node)
                        newLine()
                    }
                    "table" -> {
                        unsizedEmbedded = true
                        newLine()
                    }
                    "p", "pre", "div", "ul", "ol", "li", "blockquote" -> {
                        newLine()
                        scan(node, depth + 1)
                        newLine()
                    }
                    else -> scan(node, depth + 1)
                }
            }
        }
    }
    scan(this, 0)
    return TableTextWidth(longestWord, longestLine, unsizedEmbedded, declaredImageWidth)
}
