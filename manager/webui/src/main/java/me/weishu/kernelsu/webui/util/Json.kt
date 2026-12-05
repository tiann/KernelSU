package me.weishu.kernelsu.webui.util

/**
 * A tiny, dependency-free JSON model and parser.
 *
 * The WebUI bridge has to produce JSON that is byte-compatible with what `js/index.js` expects,
 * but the library module must stay free of Android framework calls so it can be exercised by plain
 * JVM unit tests. `org.json` is provided by the Android runtime and is stubbed out under JVM tests,
 * so this small helper is used instead: it produces spec-compliant JSON and can be parsed back.
 */
internal sealed interface JsonElement {
    fun toJsonString(): String

    data class Str(val value: String) : JsonElement {
        override fun toJsonString(): String = Json.quote(value)
    }

    data class Num(val literal: String) : JsonElement {
        override fun toJsonString(): String = literal
    }

    data class Bool(val value: Boolean) : JsonElement {
        override fun toJsonString(): String = value.toString()
    }

    data object Null : JsonElement {
        override fun toJsonString(): String = "null"
    }

    data class Arr(val items: List<JsonElement>) : JsonElement {
        override fun toJsonString(): String =
            items.joinToString(prefix = "[", postfix = "]", separator = ",") { it.toJsonString() }
    }

    data class Obj(val fields: List<Pair<String, JsonElement>>) : JsonElement {
        override fun toJsonString(): String =
            fields.joinToString(prefix = "{", postfix = "}", separator = ",") { (key, value) ->
                Json.quote(key) + ":" + value.toJsonString()
            }
    }
}

internal object Json {
    fun quote(value: String): String {
        val builder = StringBuilder(value.length + 2)
        builder.append('"')
        for (c in value) {
            when (c) {
                '"' -> builder.append("\\\"")
                '\\' -> builder.append("\\\\")
                '\b' -> builder.append("\\b")
                '\u000C' -> builder.append("\\f")
                '\n' -> builder.append("\\n")
                '\r' -> builder.append("\\r")
                '\t' -> builder.append("\\t")
                else -> {
                    if (c < ' ') {
                        builder.append("\\u")
                        builder.append(c.code.toString(16).padStart(4, '0'))
                    } else {
                        builder.append(c)
                    }
                }
            }
        }
        builder.append('"')
        return builder.toString()
    }

    fun string(value: String): JsonElement = JsonElement.Str(value)
    fun number(value: Long): JsonElement = JsonElement.Num(value.toString())
    fun number(value: Int): JsonElement = JsonElement.Num(value.toString())
    fun bool(value: Boolean): JsonElement = JsonElement.Bool(value)
    val nullValue: JsonElement = JsonElement.Null
    fun obj(vararg fields: Pair<String, JsonElement>): JsonElement = JsonElement.Obj(fields.toList())
    fun obj(fields: List<Pair<String, JsonElement>>): JsonElement = JsonElement.Obj(fields)

    fun parse(text: String?): JsonElement? {
        if (text.isNullOrBlank()) return null
        return try {
            val parser = Parser(text)
            val value = parser.parseValue()
            parser.expectEnd()
            value
        } catch (_: Throwable) {
            null
        }
    }

    private class Parser(private val text: String) {
        private var pos = 0

        fun parseValue(): JsonElement {
            skipWhitespace()
            return when (val c = peek()) {
                '{' -> parseObject()
                '[' -> parseArray()
                '"' -> JsonElement.Str(parseString())
                't', 'f' -> parseBoolean()
                'n' -> parseNull()
                else -> {
                    if (c == '-' || c in '0'..'9') parseNumber() else error("Unexpected '$c' at $pos")
                }
            }
        }

        fun expectEnd() {
            skipWhitespace()
            require(pos >= text.length) { "Trailing characters at $pos" }
        }

        private fun parseObject(): JsonElement {
            expect('{')
            val fields = ArrayList<Pair<String, JsonElement>>()
            skipWhitespace()
            if (peek() == '}') {
                pos++
                return JsonElement.Obj(fields)
            }
            while (true) {
                skipWhitespace()
                val key = parseString()
                skipWhitespace()
                expect(':')
                val value = parseValue()
                fields.add(key to value)
                skipWhitespace()
                when (peek()) {
                    ',' -> pos++
                    '}' -> {
                        pos++; return JsonElement.Obj(fields)
                    }

                    else -> error("Expected ',' or '}' at $pos")
                }
            }
        }

        private fun parseArray(): JsonElement {
            expect('[')
            val items = ArrayList<JsonElement>()
            skipWhitespace()
            if (peek() == ']') {
                pos++
                return JsonElement.Arr(items)
            }
            while (true) {
                items.add(parseValue())
                skipWhitespace()
                when (peek()) {
                    ',' -> pos++
                    ']' -> {
                        pos++; return JsonElement.Arr(items)
                    }

                    else -> error("Expected ',' or ']' at $pos")
                }
            }
        }

        private fun parseString(): String {
            expect('"')
            val builder = StringBuilder()
            while (true) {
                require(pos < text.length) { "Unterminated string" }
                when (val c = text[pos++]) {
                    '"' -> return builder.toString()
                    '\\' -> {
                        when (val esc = text[pos++]) {
                            '"' -> builder.append('"')
                            '\\' -> builder.append('\\')
                            '/' -> builder.append('/')
                            'b' -> builder.append('\b')
                            'f' -> builder.append('\u000C')
                            'n' -> builder.append('\n')
                            'r' -> builder.append('\r')
                            't' -> builder.append('\t')
                            'u' -> {
                                val hex = text.substring(pos, pos + 4)
                                builder.append(hex.toInt(16).toChar())
                                pos += 4
                            }

                            else -> error("Invalid escape '\\$esc'")
                        }
                    }

                    else -> builder.append(c)
                }
            }
        }

        private fun parseBoolean(): JsonElement {
            return when {
                text.startsWith("true", pos) -> {
                    pos += 4; JsonElement.Bool(true)
                }

                text.startsWith("false", pos) -> {
                    pos += 5; JsonElement.Bool(false)
                }

                else -> error("Invalid literal at $pos")
            }
        }

        private fun parseNull(): JsonElement {
            require(text.startsWith("null", pos)) { "Invalid literal at $pos" }
            pos += 4
            return JsonElement.Null
        }

        private fun parseNumber(): JsonElement {
            val start = pos
            if (peek() == '-') pos++
            while (pos < text.length && (text[pos].isDigit() || text[pos] in ".eE+-")) pos++
            return JsonElement.Num(text.substring(start, pos))
        }

        private fun skipWhitespace() {
            while (pos < text.length && text[pos].isWhitespace()) pos++
        }

        private fun peek(): Char = if (pos < text.length) text[pos] else '\u0000'

        private fun expect(c: Char) {
            require(peek() == c) { "Expected '$c' at $pos" }
            pos++
        }
    }
}

internal fun JsonElement?.field(name: String): JsonElement? =
    (this as? JsonElement.Obj)?.fields?.firstOrNull { it.first == name }?.second

internal fun JsonElement?.stringField(name: String): String? =
    (field(name) as? JsonElement.Str)?.value

internal fun JsonElement?.arrayItems(): List<JsonElement> =
    (this as? JsonElement.Arr)?.items ?: emptyList()
