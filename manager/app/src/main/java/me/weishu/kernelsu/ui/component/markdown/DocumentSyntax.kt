package me.weishu.kernelsu.ui.component.markdown

import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.text.SpanStyle
import androidx.compose.ui.text.font.FontStyle
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextDecoration
import com.gallatinapps.syntaxmp.spans.SyntaxTokenSpan
import com.gallatinapps.syntaxmp.tokenizer.SyntaxTokenizer
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.ensureActive
import kotlinx.coroutines.withContext
import org.jsoup.nodes.Element
import org.jsoup.nodes.TextNode

private val codeTokenizer by lazy { SyntaxTokenizer() }

internal class DocumentCodeSyntax {
    private val cache = mutableMapOf<Element, Map<TextNode, List<SyntaxTokenSpan>>>()

    @Composable
    fun rememberHighlights(pre: Element): Map<TextNode, List<SyntaxTokenSpan>> {
        val sources = remember(pre) {
            pre.children().mapNotNull { code ->
                if (code.normalName() != "code" || !code.hasAttr("class")) return@mapNotNull null
                // Existing markup may already carry colors, links, or anchors.
                val source = code.childNodes().singleOrNull() as? TextNode ?: return@mapNotNull null
                val language = code.classNames().firstOrNull { it.startsWith("language-") }
                    ?.removePrefix("language-") ?: return@mapNotNull null
                source to language
            }
        }
        if (sources.isEmpty()) return emptyMap()

        var highlights by remember(this, pre) { mutableStateOf(cache[pre]) }
        if (highlights == null) {
            LaunchedEffect(this, pre) {
                val result = withContext(Dispatchers.Default) {
                    buildMap {
                        for ((source, language) in sources) {
                            ensureActive()
                            val tokens = codeTokenizer.tokenize(source.wholeText, language)
                            if (tokens.isNotEmpty()) put(source, tokens)
                        }
                    }
                }
                cache[pre] = result
                highlights = result
            }
        }
        return highlights.orEmpty()
    }
}

internal fun String.githubSyntaxClass(): String? = when (this) {
    "markup.diff.addition" -> "pl-mi1"
    "markup.diff.deletion" -> "pl-md"
    "markup.diff.header" -> "pl-c1"
    "markup.diff.hunk" -> "pl-mdr"
    "markup.diff.no-newline" -> "pl-c"
    "string.url" -> "pl-corl"
    else -> when (substringBefore('.')) {
        "keyword" -> "pl-k"
        "string" -> "pl-s"
        "number", "constant", "escape", "property" -> "pl-c1"
        "comment" -> "pl-c"
        "function", "type", "annotation", "attribute" -> "pl-en"
        "variable" -> "pl-v"
        "tag" -> "pl-ent"
        else -> null
    }
}

internal fun SpanStyle.withDocumentSyntax(cssClass: String, dark: Boolean, element: Element? = null): SpanStyle {
    fun tone(light: Int, night: Int) = Color((if (dark) night else light) or 0xff000000.toInt())
    return when (cssClass) {
        "pl-c" -> copy(color = tone(0x6a737d, 0x959da5))
        "pl-c1" -> copy(color = tone(0x005cc5, 0xc8e1ff))
        "pl-e" -> copy(color = tone(0x6f42c1, 0xb392f0))
        "pl-en" -> if (element?.insideSyntaxClass("pl-mh") == true) {
            copy(color = tone(0x005cc5, 0x539bf5), fontWeight = FontWeight.Bold)
        } else copy(color = tone(0x6f42c1, 0xb392f0))
        "pl-smi" -> copy(color = tone(0x24292e, 0xf6f8fa))
        "pl-s1" -> when {
            element?.insideSyntaxClass("pl-pse") == true -> copy(color = tone(0x032f62, 0x79b8ff))
            element?.insideSyntaxClass("pl-s") == true -> copy(color = tone(0x24292e, 0xf6f8fa))
            else -> this
        }
        "pl-ent" -> copy(color = tone(0x22863a, 0x7bcc72))
        "pl-k" -> copy(color = tone(0xd73a49, 0xea4a5a))
        "pl-s", "pl-pds", "pl-sr", "pl-sre", "pl-sra" -> copy(color = tone(0x032f62, 0x79b8ff))
        "pl-cce" -> if (element?.insideSyntaxClass("pl-sr") == true) {
            copy(color = tone(0x22863a, 0x7bcc72), fontWeight = FontWeight.Bold)
        } else this
        "pl-v" -> copy(color = if (element?.insideSyntaxClass("pl-s") == true) tone(0x005cc5, 0xc8e1ff) else tone(0xe36209, 0xfb8532))
        "pl-smw" -> copy(color = tone(0xe36209, 0xfb8532))
        "pl-bu" -> copy(color = tone(0xb31d28, 0xd73a49))
        "pl-ii" -> copy(color = Color(0xfffafbfc), background = tone(0xb31d28, 0xd73a49))
        "pl-c2" -> copy(color = Color(0xfffafbfc), background = Color(0xffd73a49))
        "pl-ml" -> copy(color = tone(0x735c0f, 0xfb8532))
        "pl-mh", "pl-ms" -> copy(color = tone(0x005cc5, 0x539bf5), fontWeight = FontWeight.Bold)
        "pl-mi" -> copy(color = tone(0x24292e, 0xf6f8fa), fontStyle = FontStyle.Italic)
        "pl-mb" -> copy(color = tone(0x24292e, 0xf6f8fa), fontWeight = FontWeight.Bold)
        "pl-md" -> copy(color = tone(0xb31d28, 0xffdcd7), background = tone(0xffeef0, 0x67060c))
        "pl-mi1" -> copy(color = tone(0x22863a, 0xaff5b4), background = tone(0xf0fff4, 0x033a16))
        "pl-mc" -> copy(color = tone(0xe36209, 0xb08800), background = tone(0xffebda, 0xfffdef))
        "pl-mi2" -> copy(color = tone(0xf6f8fa, 0x2f363d), background = tone(0x005cc5, 0x959da5))
        "pl-mdr" -> copy(color = tone(0x6f42c1, 0xb392f0), fontWeight = FontWeight.Bold)
        "pl-mo" -> copy(color = tone(0x005cc5, 0x0366d6))
        "pl-ba" -> copy(color = tone(0x586069, 0xffeef0))
        "pl-sg" -> copy(color = tone(0x959da5, 0x6a737d))
        "pl-corl" -> copy(color = tone(0x032f62, 0x79b8ff), textDecoration = TextDecoration.Underline)
        else -> this
    }
}

private fun Element.insideSyntaxClass(cssClass: String): Boolean {
    var ancestor = parent()
    while (ancestor != null && ancestor.normalName() != "pre") {
        if (ancestor.hasClass(cssClass)) return true
        ancestor = ancestor.parent()
    }
    return false
}
