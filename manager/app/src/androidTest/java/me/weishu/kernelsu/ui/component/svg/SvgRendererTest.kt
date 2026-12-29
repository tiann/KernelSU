package me.weishu.kernelsu.ui.component.svg

import android.graphics.Bitmap
import android.graphics.Color
import android.graphics.Paint
import android.graphics.Typeface
import android.util.Base64
import androidx.compose.ui.graphics.asAndroidBitmap
import java.io.ByteArrayOutputStream
import me.weishu.kernelsu.ui.screen.modulerepo.decodeRegistryIcon
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertThrows
import org.junit.Assert.assertTrue
import org.junit.Test

class SvgRendererTest {
    @Test
    fun viewBoxAlignsSharedGeometryInEachSymbolViewport() = render(
        """
        <defs><symbol id="box" viewBox="0 0 10 10"><rect width="10" height="10" fill="currentColor"/></symbol></defs>
        <use href="#box" x="4" y="3" width="30" height="20" color="blue"/>
        <use href="#box" x="40" y="3" width="20" height="20" color="red"/>
        """,
    ) { bitmap ->
        assertEquals(Color.TRANSPARENT, bitmap.at(7, 12))
        assertEquals(Color.BLUE, bitmap.at(12, 12))
        assertEquals(Color.TRANSPARENT, bitmap.at(31, 12))
        assertEquals(Color.RED, bitmap.at(45, 12))
    }

    @Test
    fun cssSpecificityAndImportanceApplyBeforeInheritedPaint() = render(
        """
        <style>
          .row > rect { fill: green; }
          .row > rect.paint[data-tone='ink'] { fill: currentColor !important; }
          #first { fill: yellow; }
          #first + rect { fill: blue; }
        </style>
        <g class="row" color="rebeccapurple">
          <rect id="first" class="paint" data-tone="ink" width="16" height="16" style="fill: red"/>
          <rect x="20" width="16" height="16" fill="red"/>
        </g>
        """,
    ) { bitmap ->
        assertEquals(0xff663399.toInt(), bitmap.at(8, 8))
        assertEquals(Color.BLUE, bitmap.at(26, 8))
    }

    @Test
    fun aGradientReferenceInheritsTheSourceStops() = render(
        // SVG 1.1 test suite pservers-grad-01-b, reduced to the two paint servers and rectangles.
        """
        <defs xmlns:xlink="http://www.w3.org/1999/xlink">
          <linearGradient id="source"><stop offset="0" stop-color="blue"/><stop offset="1" stop-color="lime"/></linearGradient>
          <linearGradient id="copy" xlink:href="#source"/>
        </defs>
        <rect width="64" height="16" fill="url(#source)"/>
        <rect y="20" width="64" height="16" fill="url(#copy)"/>
        """,
    ) { bitmap ->
        val left = bitmap.at(4, 8)
        val right = bitmap.at(60, 8)
        assertTrue(Color.blue(left) > 200 && Color.green(left) < 55)
        assertTrue(Color.blue(right) < 55 && Color.green(right) > 200)
        assertEquals(left, bitmap.at(4, 28))
        assertEquals(right, bitmap.at(60, 28))
    }

    @Test
    fun textPathPositionsGlyphsAtTheReferencedOffset() = render(
        """
        <defs><path id="baseline" d="M 8 28 H 56"/></defs>
        <text font-size="16" fill="blue" font-family="monospace">
          <textPath href="#baseline" startOffset="50%">III</textPath>
        </text>
        """,
    ) { bitmap ->
        fun painted(left: Int, right: Int): Boolean = (left until right).any { x ->
            (12 until 28).any { y -> Color.alpha(bitmap.at(x, y)) > 127 }
        }
        assertTrue(!painted(8, 31))
        assertTrue(painted(32, 55))
    }

    @Test
    fun patternGeometryIsRelativeToItsTileOrigin() = render(
        """
        <defs>
          <pattern id="template">
            <rect x="4" y="1" width="7" height="6"/>
          </pattern>
          <pattern id="tiles" href="#template" fill="blue" patternUnits="userSpaceOnUse" x="10" y="3" width="16" height="8"/>
          <pattern id="large" patternUnits="userSpaceOnUse" width="64" height="64">
            <rect width="64" height="64" fill="red"/>
          </pattern>
        </defs>
        <rect width="64" height="40" fill="url(#tiles)"/>
        ${(0..12).joinToString("") { """<rect x="$it" y="30" width="1" height="2" fill="url(#large)"/>""" }}
        """,
    ) { bitmap ->
        assertEquals(Color.TRANSPARENT, bitmap.at(12, 6))
        assertEquals(Color.BLUE, bitmap.at(16, 6))
        assertEquals(Color.BLUE, bitmap.at(32, 14))
        assertEquals(Color.RED, bitmap.at(12, 31))
    }

    @Test
    fun markerEndFollowsTheTangentOfACompactArc() = render(
        """
        <defs>
          <marker id="arrow" markerUnits="userSpaceOnUse" markerWidth="8" markerHeight="8"
                  refX="0" refY="4" orient="auto" viewBox="0 0 8 8">
            <rect width="8" height="8" fill="red"/>
          </marker>
        </defs>
        <path d="M10 20 A10 10 0 0140 20" fill="none" stroke="blue" marker-end="url(#arrow)"/>
        """,
    ) { bitmap ->
        assertEquals(Color.RED, bitmap.at(40, 24))
        assertEquals(Color.TRANSPARENT, bitmap.at(45, 20))
        assertEquals(Color.BLUE, bitmap.at(25, 5))
    }

    @Test
    fun filtersFeedNamedResultsBeforeMaskAndGroupOpacity() = render(
        """
        <defs>
          <filter id="shift" filterUnits="userSpaceOnUse" x="0" y="0" width="64" height="40">
            <feOffset in="SourceAlpha" dx="12" dy="3" x="16" y="7" width="16" height="16" result="shifted"/>
            <feFlood flood-color="blue" result="ink"/>
            <feComposite in="ink" in2="shifted" operator="in"/>
          </filter>
          <filter id="degenerate"><feFlood flood-color="blue"/></filter>
          <mask id="axes" maskContentUnits="objectBoundingBox"><rect width="1" height="1" fill="white"/></mask>
          <mask id="half" maskUnits="userSpaceOnUse" x="0" y="0" width="64" height="40">
            <rect width="23" height="40" fill="white"/>
          </mask>
        </defs>
        <g opacity=".5" mask="url(#half)">
          <rect x="4" y="4" width="16" height="16" filter="url(#shift)" fill="red"/>
        </g>
        <path d="M34 16h24" stroke="red" stroke-width="2" filter="url(#degenerate)"/>
        <g mask="url(#axes)">
          <path d="M36 29h20" stroke="blue" stroke-width="2"/>
          <path d="M44 24v12" stroke="blue" stroke-width="2"/>
        </g>
        """,
    ) { bitmap ->
        assertEquals(Color.TRANSPARENT, bitmap.at(8, 9))
        val pixel = bitmap.at(19, 10)
        assertTrue(Color.alpha(pixel) in 126..129)
        assertEquals(255, Color.blue(pixel))
        assertEquals(Color.TRANSPARENT, bitmap.at(29, 10))
        assertEquals(Color.RED, bitmap.at(40, 16))
        assertEquals(Color.BLUE, bitmap.at(54, 29))
        assertEquals(Color.BLUE, bitmap.at(44, 33))
    }

    @Test
    fun filterWorkLimitAccumulatesAcrossGraphs() {
        val document = parseSvg(
            """<svg><filter id="f"><feFlood flood-color="red"/></filter></svg>""".encodeToByteArray(), SvgInput.Readme,
        )
        val node = checkNotNull(document.ids["f"])
        val styles = SvgStyles(document.root)
        val source = Bitmap.createBitmap(8, 8, Bitmap.Config.ARGB_8888)
        val budget = SvgFilterBudget(127)
        fun filter() = svgFilter(node, source, 1f, 1f, { styles.resolve(it) }, budget)
        try {
            val first = filter()
            try {
                assertEquals(Color.RED, first.getPixel(4, 4))
            } finally {
                first.recycle()
            }
            assertThrows(IllegalArgumentException::class.java) { filter().recycle() }
        } finally {
            source.recycle()
        }
    }

    @Test
    fun translucentChartBarsStayWithinBudgetAndOverlappingPaintsCompositeOnce() = render(
        buildString {
            repeat(36) { bar ->
                append("""<rect x="${bar % 6 * 8}" y="${bar / 6 * 4}" width="5" height="3" fill="blue" opacity=".5"/>""")
            }
            append("""<rect x="10" y="27" width="14" height="10" fill="red" stroke="blue" stroke-width="4" opacity=".5"/>""")
        },
        SvgInput.Readme,
    ) { bitmap ->
        assertEquals(128, Color.alpha(bitmap.at(42, 21)))
        val overlap = bitmap.at(11, 31)
        assertEquals(128, Color.alpha(overlap))
        assertEquals(255, Color.blue(overlap))
    }

    @Test
    fun duplicateIdsResolveToTheFirstElementInDocumentOrder() = render(
        """
        <defs><g xml:id="badge">
          <rect id="badge" fill="blue" width="8" height="8"/>
          <rect x="10" fill="red" width="8" height="8"/>
        </g><rect id="badge" fill="green" width="20" height="8"/></defs>
        <use href="#badge" x="5"/>
        """,
        SvgInput.Readme,
    ) { bitmap ->
        assertEquals(Color.BLUE, bitmap.at(8, 4))
        assertEquals(Color.RED, bitmap.at(18, 4))
    }

    @Test
    fun repositoryIconDecodesSvgAtTheIconSize() {
        val bytes = """<svg width="1460" height="730"><rect width="1460" height="730" fill="blue"/></svg>""".encodeToByteArray()
        val bitmap = checkNotNull(decodeRegistryIcon(bytes, svg = true)).asAndroidBitmap()
        try {
            assertEquals(192, bitmap.width)
            assertEquals(96, bitmap.height)
            assertEquals(Color.BLUE, bitmap.getPixel(96, 48))
        } finally {
            bitmap.recycle()
        }
        val raster = Bitmap.createBitmap(3, 2, Bitmap.Config.ARGB_8888)
        val png = try {
            raster.eraseColor(Color.RED)
            ByteArrayOutputStream().also { raster.compress(Bitmap.CompressFormat.PNG, 100, it) }.toByteArray()
        } finally {
            raster.recycle()
        }
        val mislabeled = checkNotNull(decodeRegistryIcon(png, svg = true)).asAndroidBitmap()
        try {
            assertEquals(3, mislabeled.width)
            assertEquals(Color.RED, mislabeled.getPixel(1, 1))
        } finally {
            mislabeled.recycle()
        }
    }

    @Test
    fun anEmbeddedSvgUsesTheImageViewportAndAnIsolatedStyleTree() {
        val icon = """<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 5 10"><rect width="5" height="10"/></svg>"""
        val encoded = Base64.encodeToString(icon.encodeToByteArray(), Base64.NO_WRAP)
        render(
            """<g fill="red"><image href="data:image/svg+xml;base64,$encoded" x="10" width="20" height="20"/></g>""",
        ) { bitmap ->
            assertEquals(Color.TRANSPARENT, bitmap.at(12, 10))
            assertEquals(Color.BLACK, bitmap.at(20, 10))
            assertEquals(Color.TRANSPARENT, bitmap.at(28, 10))
        }
    }

    @Test
    fun readmeBadgeRendersAnEmbeddedSvgLogoWithRestrictedContents() {
        fun logo(body: String): String {
            val icon = """<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24">$body</svg>"""
            val encoded = Base64.encodeToString(icon.encodeToByteArray(), Base64.NO_WRAP)
            return """<image x="5" y="3" width="14" height="14" href="data:image/svg+xml;base64,$encoded"/>"""
        }

        val image = logo("""<path fill="white" d="M4 4H20V20H4Z"/>""")
        render("""<rect width="64" height="20" fill="#555"/>$image""", SvgInput.Readme) { bitmap ->
            assertEquals(Color.WHITE, bitmap.at(12, 10))
            assertEquals(0xff555555.toInt(), bitmap.at(6, 10))
        }
        assertNull(decode(logo(image), SvgInput.Readme))
        assertNull(decode(logo("""<use href="https://example.org/icon.svg#shape"/>"""), SvgInput.Readme))
        assertNull(decode("""<image href="https://example.org/icon.svg" width="14" height="14"/>""", SvgInput.Readme))
    }

    @Test
    fun readmeRejectsReferenceCyclesAndGeneralOnlyElements() {
        assertNull(decode("""<g id="cycle"><use href="#cycle"/></g>""", SvgInput.Readme))
        assertNull(decode("""<g id="cycle"><g id="cycle"/><use href="#cycle"/></g>""", SvgInput.Readme))
        assertNull(decode("""<g xml:id="cycle"><use href="#cycle"/></g>""", SvgInput.Readme))
        assertNull(decode("""<style>rect { fill: red; }</style><rect width="4" height="4"/>""", SvgInput.Readme))
        assertNull(decode("""<use href="https://example.org/icon.svg#shape"/>""", SvgInput.Readme))
    }

    @Test
    fun singleIntrinsicDimensionUsesTheViewBoxRatio() {
        val viewBox = "viewBox=\"0 0 40 20\""
        fun checkSize(attributes: String, width: Int, height: Int) {
            val svg = """<svg $attributes><rect width="100%" height="100%" fill="blue"/></svg>"""
            val result = checkNotNull(renderSvg(svg.encodeToByteArray(), 4096, 512, 256, SvgInput.Readme))
            try {
                assertEquals(width, result.width)
                assertEquals(height, result.height)
                assertEquals(Color.BLUE, result.bitmap.getPixel(0, 0))
            } finally {
                result.bitmap.recycle()
            }
        }
        checkSize("width=\"80\" $viewBox", 80, 40)
        checkSize("height=\"40\" $viewBox", 80, 40)
        checkSize("width=\"80\"", 80, 80)
        for (malformed in listOf("0 0 40", "0 0 -40 20")) {
            val svg = """<svg width="80" height="40" viewBox="$malformed"><rect width="80" height="40"/></svg>"""
            assertNull(renderSvg(svg.encodeToByteArray(), 4096, 512, 256, SvgInput.Readme))
        }
    }

    @Test
    fun smallTranslucentGroupsDoNotUseFullCanvasLayers() {
        val svg = buildString {
            append("""<svg width="768" height="768">""")
            repeat(24) { index ->
                append("""<g opacity=".5" transform="translate(${index * 16} 20)">
                    <rect x="2" y="2" width="10" height="10" fill="red" stroke="blue" stroke-width="4"/>
                    <circle cx="7" cy="7" r="2" fill="red"/>
                    </g>""")
            }
            append("</svg>")
        }
        val bitmap = checkNotNull(renderSvg(svg.encodeToByteArray(), 65_536, 8192, 1536, SvgInput.Readme)).bitmap
        try {
            assertEquals(Color.argb(128, 0, 0, 255), bitmap.at(23 * 16 + 1, 26))
            assertEquals(Color.argb(128, 255, 0, 0), bitmap.at(23 * 16 + 7, 27))
        } finally {
            bitmap.recycle()
        }
    }

    @Test
    fun textSpanOpacityCompositesOverlappingChildrenAndKeepsDecorations() = render(
        """
        <text y="23" font-size="20" font-family="monospace">
          <tspan x="2" opacity="0">M</tspan>
          <tspan opacity=".5"><tspan x="17" fill="red">M</tspan><tspan x="17" fill="blue">M</tspan></tspan>
          <tspan x="34" text-decoration="underline">I I</tspan>
        </text>
        """,
        SvgInput.Readme,
    ) { bitmap ->
        fun alphas(xs: IntRange, ys: IntRange) = ys.flatMap { y -> xs.map { x -> Color.alpha(bitmap.at(x, y)) } }
        assertEquals(0, alphas(2..14, 4..25).max())
        assertEquals(128, alphas(17..30, 4..25).max())
        assertTrue(alphas(46..53, 23..26).any { it > 96 })
    }

    @Test
    fun textLengthKeepsArabicJoiningAndColorEmojiDraws() {
        val arabic = "السلام"
        val font = Paint(Paint.ANTI_ALIAS_FLAG or Paint.SUBPIXEL_TEXT_FLAG).apply {
            typeface = Typeface.create(Typeface.SANS_SERIF, 400, false)
            textSize = 30f
        }
        val natural = font.measureText(arabic)
        fun badge(length: String) = checkNotNull(renderSvg(
            """<svg width="180" height="48"><text x="8" y="35" direction="rtl" text-anchor="end" font-size="30" $length>$arabic</text>
                <text x="125" y="35" font-size="28">&#x1F600;</text></svg>""".encodeToByteArray(),
            4096, 512, 512, SvgInput.Readme,
        )).bitmap
        val naturalBadge = badge("")
        val spacedBadge = badge("textLength=\"$natural\"")
        try {
            var intersection = 0
            var union = 0
            var colorfulPixels = 0
            for (y in 0 until spacedBadge.height) {
                for (x in 0 until 115 * 2) {
                    val a = Color.alpha(naturalBadge.getPixel(x, y)) >= 128
                    val b = Color.alpha(spacedBadge.getPixel(x, y)) >= 128
                    if (a || b) union++
                    if (a && b) intersection++
                }
                for (x in 125 * 2 until spacedBadge.width) {
                    val color = spacedBadge.getPixel(x, y)
                    if (Color.alpha(color) >= 128 && Color.red(color) > Color.blue(color) + 40) colorfulPixels++
                }
            }
            assertTrue("Arabic glyph coverage $intersection/$union", union > 100 && intersection > union * 0.72f)
            assertTrue("Expected visible color emoji pixels", colorfulPixels > 100)
        } finally {
            naturalBadge.recycle()
            spacedBadge.recycle()
        }
    }

    @Test
    fun contextualGlyphClipUsesTheSameCoverageAsPaintedText() {
        fun raster(body: String) = checkNotNull(renderSvg(
            """<svg width="128" height="64">$body</svg>""".encodeToByteArray(),
            8192, 512, 256, SvgInput.Readme,
        )).bitmap
        val letters = """x="6" y="43" direction="rtl" text-anchor="end" font-size="30" textLength="80" """
        val reference = raster("""<text $letters>السلام</text>""")
        val clipped = raster(
            """
            <defs>
              <text id="glyphs" $letters fill="none" opacity=".1" text-decoration="underline">السلام</text>
              <clipPath id="left"><rect width="50" height="64"/></clipPath>
              <clipPath id="letters"><use href="#glyphs" clip-path="url(#left)"/></clipPath>
              <clipPath id="shape" clipPathUnits="objectBoundingBox">
                <g transform="scale(.0078125 .015625)">
                  <rect width="128" height="64" clip-path="url(#letters)"/>
                  <rect x="94" y="8" width="10" height="10"/>
                </g>
              </clipPath>
            </defs>
            <rect x="114" y="6" width="8" height="8" fill="red"/>
            <g clip-path="url(#shape)">
              <rect width="128" height="64" fill="blue"/>
              <rect width="128" height="64" fill="#008000"/>
            </g>
            """,
        )
        try {
            var intersection = 0
            var union = 0
            for (y in 0 until clipped.height) {
                for (x in 0 until 92 * 2) {
                    val expected = x < 50 * 2 && Color.alpha(reference.getPixel(x, y)) >= 128
                    val actual = Color.alpha(clipped.getPixel(x, y)) >= 128
                    if (expected && actual) intersection++
                    if (expected || actual) union++
                }
            }
            assertTrue("Clipped glyph coverage $intersection/$union", union > 100 && intersection > union * .95f)
            assertEquals(0xff008000.toInt(), clipped.at(99, 13))
            assertEquals(Color.TRANSPARENT, clipped.at(107, 13))
            assertEquals(Color.RED, clipped.at(118, 10))
        } finally {
            clipped.recycle()
            reference.recycle()
        }
    }

    @Test
    fun viewportClipInsetsAndNonScalingStrokeRemainEffectiveUnderTransforms() = render(
        """
        <svg x="4" y="4" width="28" height="16" overflow="hidden" clip="rect(1px, 10px, 2px, 3px)">
          <rect width="28" height="16" fill="red"/>
        </svg>
        <g transform="translate(34 24) scale(4)">
          <path d="M0 0h6" stroke="blue" stroke-width="3" vector-effect="non-scaling-stroke"/>
        </g>
        """,
        SvgInput.Readme,
    ) { bitmap ->
        assertEquals(Color.RED, bitmap.at(8, 6))
        assertEquals(Color.TRANSPARENT, bitmap.at(5, 6))
        assertEquals(Color.TRANSPARENT, bitmap.at(23, 6))
        assertEquals(Color.TRANSPARENT, bitmap.at(8, 18))
        assertEquals(Color.BLUE, bitmap.at(44, 24))
        assertEquals(Color.TRANSPARENT, bitmap.at(44, 27))
    }

    @Test
    fun malformedPathKeepsCompletedSegmentsAndOtherShapes() = render(
        """<path fill="blue" d="M2 2 h12 v12 h-12 Z L30 M40 2 h12 v12 Z"/>
            <rect x="22" y="2" width="12" height="12" fill="red"/>""",
        SvgInput.Readme,
    ) { bitmap ->
        assertEquals(Color.BLUE, bitmap.at(6, 6))
        assertEquals(Color.RED, bitmap.at(25, 6))
        assertEquals(Color.TRANSPARENT, bitmap.at(46, 6))
    }

    @Test
    fun inheritedDashLengthsUseTheDeclaringFontAndViewportPercentages() = render(
        """
        <g font-size="10" stroke="blue" stroke-width="2" stroke-dasharray="1em, 10%">
          <path font-size="20" d="M2 10 H62"/>
        </g>
        """,
        SvgInput.Readme,
    ) { bitmap ->
        assertEquals(Color.BLUE, bitmap.at(8, 10))
        assertEquals(Color.TRANSPARENT, bitmap.at(15, 10))
        assertEquals(Color.BLUE, bitmap.at(20, 10))
    }

    @Test
    fun functionalCssSelectorsMatchSiblingsAndUseArgumentSpecificity() = render(
        """
        <style>
          rect:nth-child(-n + 3):not(:nth-child(even), #untouched) { fill: blue }
          .second, rect:nth-child(2) { fill: green }
          .first { fill: red }
        </style>
        <g><rect class="first" width="8" height="8"/><rect class="second" x="10" width="8" height="8"/>
          <rect x="20" width="8" height="8"/><rect x="30" width="8" height="8"/></g>
        """,
    ) { bitmap ->
        assertEquals(Color.BLUE, bitmap.at(4, 4))
        assertEquals(0xff008000.toInt(), bitmap.at(14, 4))
        assertEquals(Color.BLUE, bitmap.at(24, 4))
        assertEquals(Color.BLACK, bitmap.at(34, 4))
    }

    private fun decode(body: String, input: SvgInput = SvgInput.Static): SvgRaster? = renderSvg(
        """<svg xmlns="http://www.w3.org/2000/svg" width="64" height="40">$body</svg>""".encodeToByteArray(),
        maxBytes = 65_536,
        maxSide = 512,
        rasterSide = 128,
        input = input,
    )

    private fun render(body: String, input: SvgInput = SvgInput.Static, assertions: (Bitmap) -> Unit) {
        val bitmap = checkNotNull(decode(body, input)).bitmap
        try {
            assertions(bitmap)
        } finally {
            bitmap.recycle()
        }
    }

    private fun Bitmap.at(x: Int, y: Int): Int = getPixel(2 * x, 2 * y)
}
