package me.weishu.kernelsu.ui.component.markdown

import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.pager.HorizontalPager
import androidx.compose.foundation.pager.rememberPagerState
import androidx.compose.foundation.text.BasicText
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.mutableStateOf
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.toArgb
import androidx.compose.ui.graphics.toPixelMap
import androidx.compose.ui.platform.LocalUriHandler
import androidx.compose.ui.platform.UriHandler
import androidx.compose.ui.semantics.SemanticsActions
import androidx.compose.ui.semantics.SemanticsProperties
import androidx.compose.ui.test.ExperimentalTestApi
import androidx.compose.ui.test.assertIsDisplayed
import androidx.compose.ui.test.assertIsNotDisplayed
import androidx.compose.ui.test.captureToImage
import androidx.compose.ui.test.junit4.v2.createComposeRule
import androidx.compose.ui.test.onAllNodesWithContentDescription
import androidx.compose.ui.test.onAllNodesWithText
import androidx.compose.ui.test.onNodeWithContentDescription
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performFirstLinkClick
import androidx.compose.ui.test.performSemanticsAction
import androidx.compose.ui.test.performTouchInput
import androidx.compose.ui.test.swipe
import androidx.compose.ui.test.swipeLeft
import androidx.compose.ui.text.AnnotatedString
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import me.weishu.kernelsu.ui.LocalUiMode
import me.weishu.kernelsu.ui.UiMode
import me.weishu.kernelsu.ui.theme.KernelSUTheme
import me.weishu.kernelsu.ui.theme.LocalColorMode
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import top.yukonga.miuix.kmp.theme.MiuixTheme
import java.io.OutputStream
import java.net.InetAddress
import java.net.ServerSocket
import java.net.SocketException
import java.util.concurrent.atomic.AtomicInteger
import kotlin.concurrent.thread

private const val BLUE_PNG = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAIAAACQd1PeAAAADElEQVR4nGNgYPgPAAEDAQAIicLsAAAAAElFTkSuQmCC"

@OptIn(ExperimentalTestApi::class)
class NativeDocumentTest {
    @get:Rule
    val compose = createComposeRule()

    @Test
    fun loadingPlaceholderPreservesRestoredReadmePosition() {
        val content = mutableStateOf<String?>(null)
        compose.setContent {
            KernelSUTheme {
                Readme(content.value, initialIndex = 50) { BasicText("Loading README") }
            }
        }
        compose.onNodeWithText("Loading README").assertIsDisplayed()
        compose.runOnIdle {
            content.value = (0..99).joinToString("") { "<p>Paragraph $it</p>" }
        }
        awaitText("Paragraph 50")
        compose.onNodeWithText("Paragraph 50").assertIsDisplayed()
    }

    @Test
    fun registryReadmeJumpsToAHiddenFootnoteAndBackAcrossLazyItems() {
        val readme = buildString {
            append("<p>Read the <a href='#Footnote'>installation note</a>.</p>")
            append("<p id='user-content-reference'>Installation steps</p>")
            repeat(45) { append("<p>Step $it</p>") }
            append("""
                <details><summary>Extra information</summary>
                  <details><summary>Compatibility</summary>
                    <p><span id='user-content-footnote'>Footnote content</span></p>
                    <p><a href='#reference'>Back to installation</a></p>
                  </details>
                </details>
            """.trimIndent())
        }
        compose.setContent {
            CompositionLocalProvider(LocalUiMode provides UiMode.Miuix) {
                KernelSUTheme {
                    Readme(readme, baseUrl = "https://modules.kernelsu.org/")
                }
            }
        }
        awaitText("Read the installation note.")
        compose.onNodeWithText("Read the installation note.").performFirstLinkClick()
        compose.onNodeWithText("Footnote content").assertIsDisplayed()
        compose.onNodeWithText("Back to installation").performFirstLinkClick()
        compose.onNodeWithText("Installation steps").assertIsDisplayed()
    }

    @Test
    fun embeddedChangelogRendersSpannedTableAndDispatchesOnlyUserLinks() {
        var externalUrl: String? = null
        val handler = object : UriHandler {
            override fun openUri(uri: String) { externalUrl = uri }
        }
        val changelog = """
            <details open><summary>Changed files</summary>
              <div dir="rtl"><table>
                <caption>Release changes</caption>
                <thead><tr><th colspan="2" scope="col">Platforms</th></tr></thead>
                <tfoot><tr><td colspan="2">End of changes</td></tr></tfoot>
                <tbody><tr><th rowspan="0" scope="row">Android</th><td>Arm64</td></tr><tr><td>x86_64</td></tr></tbody>
              </table></div>
              <p><a href="https://example.org/release">Open release</a></p>
              <p><a href="file:///storage/test">Blocked link</a></p>
            </details>
        """.trimIndent()
        compose.setContent {
            CompositionLocalProvider(LocalUiMode provides UiMode.Material, LocalUriHandler provides handler) {
                KernelSUTheme {
                    NativeDocumentContent(changelog, baseUrl = "https://modules.kernelsu.org/") {}
                }
            }
        }
        awaitText("Platforms")
        for (cell in listOf("Release changes", "Platforms", "Android", "Arm64", "x86_64")) {
            compose.onNodeWithText(cell).assertIsDisplayed()
        }
        val android = compose.onNodeWithText("Android").fetchSemanticsNode().boundsInRoot
        val arm64 = compose.onNodeWithText("Arm64").fetchSemanticsNode().boundsInRoot
        val last = compose.onNodeWithText("x86_64").fetchSemanticsNode().boundsInRoot
        val footer = compose.onNodeWithText("End of changes").fetchSemanticsNode().boundsInRoot
        assertTrue(android.left >= arm64.right)
        assertEquals(arm64.left, last.left, 1f)
        assertTrue(footer.top >= last.bottom)
        compose.onNodeWithText("Blocked link").performFirstLinkClick()
        compose.runOnIdle { assertEquals(null, externalUrl) }
        compose.onNodeWithText("Open release").performFirstLinkClick()
        compose.runOnIdle { assertEquals("https://example.org/release", externalUrl) }
        compose.onNodeWithText("Changed files").performClick()
        compose.onNodeWithText("Platforms").assertDoesNotExist()
    }

    @Test
    fun swipingAWideTableRevealsColumnsWithoutChangingPagerPage() {
        setPagerDocument(
            "<table><tr><td width='210'>Near column</td><td width='210'>Far column</td></tr></table>",
            width = 200.dp,
        )
        awaitText("Near column")
        compose.onNodeWithText("Far column").assertIsNotDisplayed()
        compose.onNodeWithText("Near column").performTouchInput { swipeLeft(durationMillis = 450) }
        compose.onNodeWithText("Far column").assertIsDisplayed()
    }

    @Test
    fun shortFlingOverFittingTableChangesPagerPage() = assertFittingContentAllowsPageFling("<table width='220'><tr><td>Fits</td></tr></table>")

    @Test
    fun shortFlingOverFittingCodeChangesPagerPage() = assertFittingContentAllowsPageFling("<pre><code>Fits</code></pre>")

    private fun assertFittingContentAllowsPageFling(html: String) {
        setPagerDocument(html, width = 260.dp)
        awaitText("Fits")
        compose.onNodeWithText("Fits").performTouchInput {
            swipe(Offset(width * 0.70f, center.y), Offset(width * 0.32f, center.y), durationMillis = 64)
        }
        compose.onNodeWithText("Next page").assertIsDisplayed()
    }

    @Test
    fun fragmentLinkRevealsATableRowGroupBelowTheFold() {
        val content = buildString {
            append("<p><a href='#last-group'>Go to final row</a></p><table><tbody>")
            repeat(45) { append("<tr><td>Row $it</td></tr>") }
            append("</tbody><tbody id='last-group'><tr><td>Final row</td></tr></tbody></table>")
        }
        compose.setContent {
            KernelSUTheme {
                Readme(content)
            }
        }
        awaitText("Go to final row")
        compose.onNodeWithText("Final row").assertDoesNotExist()
        compose.onNodeWithText("Go to final row").performFirstLinkClick()
        compose.onNodeWithText("Final row").assertIsDisplayed()
    }

    @Test
    fun wrappedLongListComposesRowsOnDemandAndKeepsNumbering() {
        val html = buildString {
            append("<div align='center'><p><a href='#last'>Go to item</a></p><ol start='7'>")
            repeat(59) { append("<li>Entry $it</li>") }
            append("<li id='last' value='-10000'>Final entry</li></ol></div>")
        }
        compose.setContent {
            KernelSUTheme {
                Readme(html)
            }
        }
        awaitText("Go to item")
        val firstMarker = compose.onNodeWithText("7.").fetchSemanticsNode().boundsInRoot
        compose.onNodeWithText("Final entry").assertDoesNotExist()
        compose.onNodeWithText("Go to item").performFirstLinkClick()
        compose.onNodeWithText("Final entry").assertIsDisplayed()
        val lastMarker = compose.onNodeWithText("-10000.").assertIsDisplayed().fetchSemanticsNode().boundsInRoot
        assertEquals(firstMarker.width, lastMarker.width, 1f)
    }

    @Test
    fun floatedImagesKeepIntrinsicProportionsAndCodeKeepsWhitespace() {
        val readme = """
            <img align="right" width="80" height="20" alt="Logo" src="data:image/png;base64,AA=="
                 srcset="data:image/png;base64,AAA= 1x, data:image/png;base64,$BLUE_PNG 0.5x">
            <p>Introduction</p><p>The logo belongs beside the prose. The opening lines can sit beside the logo,
            while the rest of this paragraph continues across the full document width below the bottom edge of the logo.
            The wide continuation can use the space that was occupied by the image. End of prose.</p>
            <p>After the float</p>
            <pre><code>first&#10;&#10;  second&#10;</code></pre>
            <p><picture>
              <source srcset="data:image/png;base64,AAA= 1x, data:image/png;base64,$BLUE_PNG 0.5x">
              <img height="40" alt="Intrinsic size">
            </picture></p>
        """.trimIndent()
        compose.setContent {
            CompositionLocalProvider(LocalUiMode provides UiMode.Miuix) {
                KernelSUTheme {
                    Box(Modifier.width(260.dp)) {
                        NativeDocumentContent(readme, baseUrl = null) {}
                    }
                }
            }
        }
        awaitText("Introduction")
        val logoNode = compose.onNodeWithContentDescription("Logo")
        compose.waitUntil(5_000) {
            val bounds = logoNode.fetchSemanticsNode().boundsInRoot
            bounds.height >= bounds.width - 1f
        }
        val intro = compose.onNodeWithText("Introduction").fetchSemanticsNode().boundsInRoot
        val logo = logoNode.fetchSemanticsNode().boundsInRoot
        assertTrue(logo.left >= intro.right && logo.top < intro.bottom)
        assertEquals(with(compose.density) { 80.dp.toPx() }, logo.width, 1f)
        assertEquals(logo.width, logo.height, 1f)
        val narrow = compose.onNodeWithText("The logo belongs", substring = true).fetchSemanticsNode().boundsInRoot
        val wide = compose.onNodeWithText("End of prose.", substring = true).fetchSemanticsNode().boundsInRoot
        val after = compose.onNodeWithText("After the float").fetchSemanticsNode().boundsInRoot
        assertTrue(narrow.top < logo.bottom && narrow.right <= logo.left)
        assertTrue(wide.top >= logo.bottom && wide.bottom <= after.top)
        assertEquals(after.width, wide.width, 1f)
        val intrinsic = compose.onNodeWithContentDescription("Intrinsic size")
        val expectedHeight = with(compose.density) { 2.dp.toPx() }
        compose.waitUntil(5_000) {
            kotlin.math.abs(intrinsic.fetchSemanticsNode().boundsInRoot.height - expectedHeight) <= 1f
        }
        compose.onNodeWithText("first\n\n  second").assertIsDisplayed()
    }

    @Test
    fun alignedLinkedPictureAtTheStartOfAParagraphLetsTextWrapBelowIt() {
        val target = "https://example.com/logo"
        var opened: String? = null
        val uriHandler = object : UriHandler {
            override fun openUri(uri: String) { opened = uri }
        }
        val readme = """
            <p dir="rtl"><a href="$target"><picture><img align="LEFT" width="96" height="96"
              alt="Linked logo" src="data:image/png;base64,$BLUE_PNG"></picture></a>
              First words of the introduction. This is a longer introduction with enough words to reach the bottom of
              the logo. <a href="$target">Continue reading</a></p>
        """.trimIndent()
        compose.setContent {
            CompositionLocalProvider(LocalUiMode provides UiMode.Miuix, LocalUriHandler provides uriHandler) {
                KernelSUTheme {
                    Box(Modifier.width(220.dp)) {
                        Readme(readme)
                    }
                }
            }
        }
        compose.waitUntil(5_000) {
            val bounds = compose.onAllNodesWithContentDescription("Linked logo").fetchSemanticsNodes().singleOrNull()?.boundsInRoot
            bounds != null && kotlin.math.abs(bounds.height - with(compose.density) { 96.dp.toPx() }) <= 1f
        }
        val logoNode = compose.onNodeWithContentDescription("Linked logo")
        val logo = logoNode.fetchSemanticsNode().boundsInRoot
        val narrow = compose.onNodeWithText("First words", substring = true).fetchSemanticsNode().boundsInRoot
        val continuation = compose.onNodeWithText("Continue reading", substring = true)
        val wide = continuation.fetchSemanticsNode().boundsInRoot
        assertTrue(narrow.left >= logo.right && narrow.top < logo.bottom)
        assertTrue(wide.top >= logo.bottom && wide.right == narrow.right && wide.left == logo.left)
        logoNode.performClick()
        assertEquals(target, opened)
        opened = null
        continuation.performFirstLinkClick()
        assertEquals(target, opened)
    }

    @Test
    fun slowPictureFallsBackAndReusesTheCandidateAfterReopening() {
        ServerSocket(0, 1, InetAddress.getByName("127.0.0.1")).use { server ->
            val requests = AtomicInteger()
            thread(isDaemon = true) {
                try {
                    while (!server.isClosed) server.accept().use { socket ->
                        requests.incrementAndGet()
                        // Keep the response pending until the image loader cancels the request.
                        try {
                            socket.getInputStream().copyTo(OutputStream.nullOutputStream())
                        } catch (_: SocketException) {
                            // A canceled request may reset the connection.
                        }
                    }
                } catch (error: SocketException) {
                    if (!server.isClosed) throw error
                }
            }
            val html = """
                <details open><summary>Picture</summary>
                  <img alt="Loaded image" height="40"
                       srcset="http://127.0.0.1:${server.localPort}/slow.png 1x, data:image/png;base64,$BLUE_PNG 0.5x">
                </details>
            """.trimIndent()
            compose.setContent {
                KernelSUTheme { NativeDocumentContent(html, baseUrl = null) {} }
            }
            val expectedHeight = with(compose.density) { 2.dp.toPx() }
            val image = compose.onNodeWithContentDescription("Loaded image")
            fun awaitDecodedImage() = compose.waitUntil(8_000) {
                val bounds = compose.onAllNodesWithContentDescription("Loaded image").fetchSemanticsNodes()
                    .singleOrNull()?.boundsInRoot
                bounds != null && kotlin.math.abs(bounds.height - expectedHeight) <= 1f
            }
            awaitText("Picture")
            awaitDecodedImage()
            assertEquals(1, requests.get())
            val summary = compose.onNodeWithText("Picture")
            summary.performSemanticsAction(SemanticsActions.Collapse)
            image.assertDoesNotExist()
            summary.performSemanticsAction(SemanticsActions.Expand)
            awaitDecodedImage()
            assertEquals(1, requests.get())
        }
    }

    @Test
    fun wrappedCommitHighlightEndsWithTheLastLineOfText() {
        val hash = "be576ed6b785ba35266b6c3e2fcdff2b641560e2"
        var surface = androidx.compose.ui.graphics.Color.Unspecified
        compose.setContent {
            CompositionLocalProvider(LocalUiMode provides UiMode.Miuix) {
                KernelSUTheme {
                    surface = MiuixTheme.colorScheme.surface
                    Box(Modifier.width(240.dp).background(surface)) {
                        NativeDocumentContent("<p><code>$hash</code></p>", baseUrl = null) {}
                    }
                }
            }
        }
        awaitText(hash)
        val frame = compose.onNodeWithText(hash).captureToImage().toPixelMap()
        val lastLineCenter = frame.height * 3 / 4
        assertTrue(frame[2, lastLineCenter] != surface)
        assertEquals(surface.toArgb(), frame[frame.width * 9 / 10, lastLineCenter].toArgb())
    }

    @Test
    fun wrappedBadgesReserveSeparateRows() {
        val html = """
            <p align="center">
              <a href="https://example.org/release"><img alt="Release" width="145" height="28"></a>
              <a href="https://example.org/android"><img alt="Android" width="155" height="28"></a>
              <a href="https://example.org/root"><img alt="Root" width="245" height="28"></a>
              <a href="https://example.org/license"><img alt="License" width="124" height="28"></a>
            </p>
        """.trimIndent()
        compose.setContent {
            KernelSUTheme {
                Box(Modifier.width(380.dp)) { NativeDocumentContent(html, baseUrl = null) {} }
            }
        }
        compose.waitUntil(5_000) {
            compose.onAllNodesWithContentDescription("License").fetchSemanticsNodes().isNotEmpty()
        }
        val release = compose.onNodeWithContentDescription("Release").fetchSemanticsNode().boundsInRoot
        val android = compose.onNodeWithContentDescription("Android").fetchSemanticsNode().boundsInRoot
        val root = compose.onNodeWithContentDescription("Root").fetchSemanticsNode().boundsInRoot
        val license = compose.onNodeWithContentDescription("License").fetchSemanticsNode().boundsInRoot
        assertEquals(release.top, android.top, 1f)
        assertEquals(root.top, license.top, 1f)
        assertTrue(root.top >= maxOf(release.bottom, android.bottom))
    }

    @Test
    fun svgTspanPaintsBothEndsOfItsGradient() {
        val svg = """
            <svg xmlns="http://www.w3.org/2000/svg" width="160" height="50">
              <defs><linearGradient id="ink">
                <stop offset="0" stop-color="red"/>
                <stop offset="1" stop-color="blue"/>
              </linearGradient></defs>
              <text x="80" y="38" text-anchor="middle" font-size="36">
                <tspan fill="url(#ink)">IIIIIIII</tspan>
              </text>
            </svg>
        """.trimIndent()
        val pixels = checkNotNull(decodeDocumentSvg(svg.encodeToByteArray())).bitmap.toPixelMap()
        val colors = pixels.buffer.map { Color(it) }
        assertTrue(colors.any { it.alpha > 0.8f && it.red > 0.8f && it.blue < 0.2f })
        assertTrue(colors.any { it.alpha > 0.8f && it.red < 0.2f && it.blue > 0.8f })
    }

    @Test
    fun svgCanRenderLocalUsePatternAndInheritedGradient() {
        val svg = """
            <svg xmlns="http://www.w3.org/2000/svg" width="20" height="20" style="vertical-align: middle" aria-label="Inline SVG">
              <defs>
                <linearGradient id="white"><stop stop-color="white"/></linearGradient>
                <linearGradient id="fade" href="#white"/>
                <mask id="mask"><rect width="20" height="20" style="fill: url(#fade) black !important"/></mask>
                <pattern id="pattern" patternUnits="userSpaceOnUse" width="5" height="5">
                  <rect width="5" height="5" style="fill: url(#missing) red ! important; fill: blue; vertical-align: middle"/>
                </pattern>
                <rect id="shape" width="20" height="20" fill="url(#pattern)"/>
              </defs>
              <use href="#shape" mask="url(#mask)"/>
            </svg>
        """.trimIndent()
        compose.setContent {
            KernelSUTheme { NativeDocumentContent("<p>$svg</p>", baseUrl = null) {} }
        }
        compose.waitUntil(5_000) {
            val node = compose.onAllNodesWithContentDescription("Inline SVG")
            if (node.fetchSemanticsNodes().isEmpty()) return@waitUntil false
            val pixels = node[0].captureToImage().toPixelMap()
            val center = pixels[pixels.width / 2, pixels.height / 2]
            center.red > 0.9f && center.green < 0.1f && center.blue < 0.1f
        }
    }

    @Test
    fun pictureMediaAndSizesUseTheDocumentViewport() {
        val dialog = ImageViewport(width = 450f, height = 800f, density = 2f, dark = false)
        val window = dialog.copy(width = 600f)
        val media = "(max-width: 500px)"
        val sizes = "$media 25vw, 400px"
        assertTrue(matchesImageMedia(media, dialog))
        assertTrue(!matchesImageMedia(media, window))
        assertEquals(112.5f, resolveImageSourceSize(sizes, dialog) ?: 0f, 0.001f)
        assertEquals(400f, resolveImageSourceSize(sizes, window) ?: 0f, 0.001f)
    }

    @Test
    fun markdownFencesHighlightLanguageAliasesAndDiff() {
        val markdown = """
            ```kt
            val text = "<tag> & value"
            ```

            ```diff
            @@ -1 +1 @@
            -old
            +new
            ```

            ```unknown-language
            val unchanged = "plain"
            ```
        """.trimIndent()
        compose.setContent {
            KernelSUTheme {
                CompositionLocalProvider(LocalColorMode provides 1) {
                    NativeDocumentContent(markdown, baseUrl = null, isMarkdown = true) {}
                }
            }
        }
        val kotlin = styledCode("val text = \"<tag> & value\"") { code ->
            code.spanStyles.any { it.item.color == Color(0xffd73a49) }
        }
        assertTrue(kotlin.spanStyles.any { it.item.color == Color(0xffd73a49) && kotlin.text.substring(it.start, it.end) == "val" })
        val diff = styledCode("@@ -1 +1 @@\n-old\n+new") { code ->
            code.spanStyles.any { it.item.background == Color(0xfff0fff4) }
        }
        assertTrue(diff.spanStyles.any { it.item.background == Color(0xffffeef0) && diff.text.substring(it.start, it.end).startsWith("-old") })
        assertTrue(diff.spanStyles.any { it.item.background == Color(0xfff0fff4) && diff.text.substring(it.start, it.end).startsWith("+new") })
        assertTrue(styledCode("val unchanged = \"plain\"").spanStyles.none { it.item.color != Color.Unspecified })
    }

    @Test
    fun githubCodeKeepsServerTokensInDarkMode() {
        val html = buildString {
            append("""<div class="highlight highlight-source-kotlin"><pre><span class="pl-k">val</span> x = <span class="pl-s"><span class="pl-pds">&quot;</span>ok&quot;</span><span class="pl-c2"></span></pre></div>""")
            append("<p><a href='#example'>Go to example</a></p>")
            repeat(45) { append("<p>Paragraph $it</p>") }
            append("""<pre id="example"><code class="language-kotlin">val below = 1</code></pre>""")
        }
        compose.setContent {
            KernelSUTheme {
                CompositionLocalProvider(LocalColorMode provides 2) {
                    Readme(html)
                }
            }
        }
        val code = styledCode("val x = \"ok\"^M")
        assertTrue(code.spanStyles.any { it.item.color == Color(0xffea4a5a) && code.text.substring(it.start, it.end) == "val" })
        assertTrue(code.spanStyles.any { it.item.color == Color(0xff79b8ff) && code.text.substring(it.start, it.end).contains("ok") })
        assertTrue(code.spanStyles.any { it.item.background == Color(0xffd73a49) && code.text.substring(it.start, it.end) == "^M" })

        compose.onNodeWithText("val below = 1").assertDoesNotExist()
        compose.onNodeWithText("Go to example").performFirstLinkClick()
        styledCode("val below = 1") { it.spanStyles.any { span -> span.item.color == Color(0xffea4a5a) } }
        compose.onNodeWithText("val below = 1").assertIsDisplayed()
    }

    private fun setPagerDocument(html: String, width: Dp) {
        compose.setContent {
            KernelSUTheme(uiMode = UiMode.Miuix) {
                HorizontalPager(rememberPagerState(pageCount = { 2 }), Modifier.width(width)) { page ->
                    if (page == 0) NativeDocumentContent(html, baseUrl = null) {}
                    else BasicText("Next page")
                }
            }
        }
    }

    @Composable
    private fun Readme(
        content: String?,
        baseUrl: String? = null,
        initialIndex: Int = 0,
        pending: @Composable () -> Unit = {},
    ) {
        LazyDocumentColumn(
            content, baseUrl, rememberLazyListState(initialFirstVisibleItemIndex = initialIndex),
            PaddingValues(0.dp), Modifier.fillMaxSize(),
        ) { pending() }
    }

    private fun styledCode(text: String, ready: (AnnotatedString) -> Boolean = { true }): AnnotatedString {
        val node = compose.onNodeWithText(text)
        compose.waitUntil(5_000) {
            val code = compose.onAllNodesWithText(text).fetchSemanticsNodes().singleOrNull()
                ?.config?.get(SemanticsProperties.Text)?.single()
            code != null && ready(code)
        }
        return node.fetchSemanticsNode().config[SemanticsProperties.Text].single()
    }

    private fun awaitText(text: String) {
        compose.waitUntil(5_000) { compose.onAllNodesWithText(text).fetchSemanticsNodes().isNotEmpty() }
    }
}
