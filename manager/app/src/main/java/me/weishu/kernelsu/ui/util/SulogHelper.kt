package me.weishu.kernelsu.ui.util

import android.os.SystemClock
import com.topjohnwu.superuser.io.SuFile
import com.topjohnwu.superuser.io.SuFileInputStream
import java.io.InputStreamReader
import java.time.Instant
import java.time.LocalDate
import java.time.ZoneId
import java.time.format.DateTimeFormatter
import java.util.ArrayDeque
import java.util.Locale

private const val SULOG_DIR = "/data/adb/ksu/log"
private const val SULOG_LINE_LIMIT = 1000
private const val SULOG_FILE_PREFIX = "sulog-"
private const val SULOG_FILE_SUFFIX = ".log"
private val SULOG_FILE_NAME_REGEX = Regex("""$SULOG_FILE_PREFIX(\d{4}-\d{2}-\d{2})(?:-(\d+))?$SULOG_FILE_SUFFIX""")
private const val NS_PER_MILLISECOND = 1_000_000L
private const val FUTURE_TIMESTAMP_SLACK_MILLIS = 5 * 60 * 1000L
private val SULOG_TIMESTAMP_FORMATTER: DateTimeFormatter = DateTimeFormatter.ofPattern("yyyy-MM-dd HH:mm:ss", Locale.US)
private val SULOG_DATE_FORMATTER: DateTimeFormatter = DateTimeFormatter.ofPattern("yyyy-MM-dd", Locale.US)

data class SulogFile(
    val name: String,
    val path: String,
    val lastModifiedMillis: Long = -1L,
)

enum class SulogFileCleanAction {
    Clear,
    Delete,
}

enum class SulogEventType {
    RootExecve,
    SuCompat,
    IoctlGrantRoot,
    DaemonEvent,
    Dropped,
    Unknown,
}

enum class SulogEventFilter(val eventType: SulogEventType?) {
    RootExecve(SulogEventType.RootExecve),
    SuCompat(SulogEventType.SuCompat),
    IoctlGrantRoot(SulogEventType.IoctlGrantRoot),
    DaemonEvent(SulogEventType.DaemonEvent),
}

fun defaultSulogEventFilters(): Set<SulogEventFilter> = SulogEventFilter.entries.toSet()

data class SulogEntry(
    val key: String,
    val eventType: SulogEventType,
    val rawLine: String,
    val timestampText: String?,
    val fields: Map<String, String>,
) {
    val searchableText: String by lazy {
        buildString {
            append(rawLine)
            append('\n')
            timestampText?.let {
                append(it)
                append('\n')
            }
            fields.values.forEach {
                append(it)
                append(' ')
            }
        }.lowercase()
    }
}

internal fun parseSulogFileDate(fileName: String?): LocalDate? {
    val name = fileName ?: return null
    val match = SULOG_FILE_NAME_REGEX.matchEntire(name) ?: return null
    return runCatching { LocalDate.parse(match.groupValues[1]) }.getOrNull()
}

internal fun parseSulogFileNames(fileNames: List<String>): List<String> {
    return fileNames
        .mapNotNull { name ->
            val match = SULOG_FILE_NAME_REGEX.matchEntire(name) ?: return@mapNotNull null
            val date = LocalDate.parse(match.groupValues[1])
            val rotation = match.groupValues[2].takeIf { it.isNotEmpty() }?.toInt() ?: 0
            Triple(name, date, rotation)
        }
        .sortedWith(compareByDescending<Triple<String, LocalDate, Int>> { it.second }.thenByDescending { it.third })
        .map { it.first }
}

internal fun resolveSulogFileCleanAction(
    files: List<SulogFile>,
    selectedFilePath: String,
): SulogFileCleanAction {
    val latestFilePath = files.firstOrNull()?.path
    return if (selectedFilePath == latestFilePath) {
        SulogFileCleanAction.Clear
    } else {
        SulogFileCleanAction.Delete
    }
}

fun listSulogFiles(): List<SulogFile> {
    val directory = SuFile(SULOG_DIR)
    val fileNames = directory.list().orEmpty().toList()
    return parseSulogFileNames(fileNames).map { name ->
        val path = "$SULOG_DIR/$name"
        val lastModifiedMillis = runCatching { SuFile(path).lastModified() }.getOrDefault(-1L)
        SulogFile(
            name = name,
            path = path,
            lastModifiedMillis = lastModifiedMillis,
        )
    }
}

fun readSulogFile(path: String): List<String> {
    val suFile = SuFile(path)
    if (!suFile.isFile) {
        return emptyList()
    }

    val lines = ArrayDeque<String>(SULOG_LINE_LIMIT)
    SuFileInputStream.open(suFile).use { input ->
        InputStreamReader(input).buffered().useLines { sequence ->
            sequence.forEach { line ->
                if (lines.size == SULOG_LINE_LIMIT) {
                    lines.removeFirst()
                }
                lines.addLast(line)
            }
        }
    }
    return lines.toList()
}

fun parseSulogLines(
    lines: List<String>,
    fileName: String? = null,
    fileLastModifiedMillis: Long = -1L,
    currentTimeMillis: Long = System.currentTimeMillis(),
    uptimeMillis: Long = SystemClock.uptimeMillis(),
    zoneId: ZoneId = ZoneId.systemDefault(),
): List<SulogEntry> {
    val parsedLines = lines.mapNotNull { line ->
        line.takeIf { it.isNotBlank() }?.let(::parseRawSulogLine)
    }
    if (parsedLines.isEmpty()) return emptyList()

    val fileDate = parseSulogFileDate(fileName)
    val fileDateText = fileDate?.format(SULOG_DATE_FORMATTER)
    val lastParsed = parsedLines.last()
    val anchorTimestampNanos = lastParsed.timestampNanos?.takeIf {
        lastParsed.eventType != SulogEventType.DaemonEvent &&
            fileLastModifiedMillis > 0L &&
            !isFutureTimestamp(fileLastModifiedMillis, currentTimeMillis) &&
            (fileDate == null || epochMillisToLocalDate(fileLastModifiedMillis, zoneId) == fileDate)
    }

    val segments = segmentSulogLines(parsedLines)
    val entries = ArrayList<SulogEntry>(parsedLines.size)

    segments.forEachIndexed { segmentIndex, segment ->
        val isLastSegment = segmentIndex == segments.lastIndex
        val isSupersededBoot = segment.bootId != null &&
            (segmentIndex + 1 until segments.size).any { laterIndex ->
                val laterBootId = segments[laterIndex].bootId
                laterBootId != null && laterBootId != segment.bootId
            }

        val maxTimestampNanos = segment.entries.mapNotNull { it.timestampNanos }.maxOrNull()
        val trustCurrentBoot = !isSupersededBoot &&
            maxTimestampNanos != null &&
            isCurrentBootTimestampPlausible(
                latestTimestampNanos = maxTimestampNanos,
                fileDate = fileDate,
                currentTimeMillis = currentTimeMillis,
                uptimeMillis = uptimeMillis,
                zoneId = zoneId,
            )

        when {
            trustCurrentBoot -> {
                segment.entries.forEach { parsed ->
                    val timestampText = parsed.timestampNanos?.let { tsNs ->
                        convertCurrentBootEpochMillis(
                            timestampNanos = tsNs,
                            currentTimeMillis = currentTimeMillis,
                            uptimeMillis = uptimeMillis,
                        )?.let { formatSulogEpochMillis(it, zoneId) }
                    }
                    entries.add(parsed.toEntry(timestampText))
                }
            }

            isLastSegment && anchorTimestampNanos != null -> {
                segment.entries.forEach { parsed ->
                    val timestampText = parsed.timestampNanos?.let { tsNs ->
                        convertAnchoredEpochMillis(
                            timestampNanos = tsNs,
                            anchorTimestampNanos = anchorTimestampNanos,
                            anchorEpochMillis = fileLastModifiedMillis,
                            fileDate = fileDate,
                            currentTimeMillis = currentTimeMillis,
                            zoneId = zoneId,
                        )?.let { formatSulogEpochMillis(it, zoneId) } ?: fileDateText
                    }
                    entries.add(parsed.toEntry(timestampText))
                }
            }

            else -> {
                segment.entries.forEach { parsed ->
                    val timestampText = if (parsed.timestampNanos != null) fileDateText else null
                    entries.add(parsed.toEntry(timestampText))
                }
            }
        }
    }

    return entries
}

fun buildVisibleSulogEntries(
    entries: List<SulogEntry>,
    searchText: String,
    selectedFilters: Set<SulogEventFilter>,
): List<SulogEntry> {
    val normalizedQuery = searchText.trim().lowercase()
    val activeEventTypes = selectedFilters.mapNotNull { it.eventType }.toSet()
    return entries.asReversed().filter { entry ->
        val alwaysVisible = entry.eventType == SulogEventType.Dropped || entry.eventType == SulogEventType.Unknown
        val filterMatches = alwaysVisible || entry.eventType in activeEventTypes
        val queryMatches = normalizedQuery.isEmpty() || entry.searchableText.contains(normalizedQuery)
        filterMatches && queryMatches
    }
}

private data class ParsedSulogLine(
    val key: String,
    val eventType: SulogEventType,
    val rawLine: String,
    val fields: Map<String, String>,
    val timestampNanos: Long?,
) {
    fun toEntry(timestampText: String?): SulogEntry = SulogEntry(
        key = key,
        eventType = eventType,
        rawLine = rawLine,
        timestampText = timestampText,
        fields = fields,
    )
}

private data class SulogBootSegment(
    val bootId: String?,
    val entries: List<ParsedSulogLine>,
)

private fun parseRawSulogLine(line: String): ParsedSulogLine {
    val fields = parseKeyValueLine(line)
    val eventType = when (fields["type"]) {
        "root_execve" -> SulogEventType.RootExecve
        "sucompat" -> SulogEventType.SuCompat
        "ioctl_grant_root" -> SulogEventType.IoctlGrantRoot
        "daemon_restart", "daemon_start" -> SulogEventType.DaemonEvent
        "dropped" -> SulogEventType.Dropped
        else -> SulogEventType.Unknown
    }
    val key = when (eventType) {
        SulogEventType.DaemonEvent -> "daemon_restart_${fields["restart"]}_${fields["boot_id"]}"
        else -> fields["seq"] ?: line
    }
    val timestampNanos = fields["ts_ns"]?.toLongOrNull()?.takeIf { it >= 0L }
    return ParsedSulogLine(
        key = key,
        eventType = eventType,
        rawLine = line,
        fields = fields,
        timestampNanos = timestampNanos,
    )
}

private fun segmentSulogLines(parsedLines: List<ParsedSulogLine>): List<SulogBootSegment> {
    if (parsedLines.isEmpty()) return emptyList()

    val segments = mutableListOf<SulogBootSegment>()
    var currentEntries = mutableListOf<ParsedSulogLine>()
    var currentBootId: String? = null
    var seenMarker = false
    var lastMarkerBootId: String? = null

    for (parsed in parsedLines) {
        if (parsed.eventType == SulogEventType.DaemonEvent) {
            val bootId = parsed.fields["boot_id"]?.takeIf { it.isNotEmpty() }
            val startsNewSegment = if (!seenMarker) {
                currentEntries.isNotEmpty()
            } else {
                bootId == null || bootId != lastMarkerBootId
            }
            if (startsNewSegment) {
                segments.add(SulogBootSegment(bootId = currentBootId, entries = currentEntries))
                currentEntries = mutableListOf()
            }
            if (!seenMarker || startsNewSegment) {
                currentBootId = bootId
            }
            seenMarker = true
            lastMarkerBootId = bootId
        }
        currentEntries.add(parsed)
    }

    if (currentEntries.isNotEmpty()) {
        segments.add(SulogBootSegment(bootId = currentBootId, entries = currentEntries))
    }
    return segments
}

fun parseSulogLine(
    line: String,
    currentTimeMillis: Long = System.currentTimeMillis(),
    uptimeMillis: Long = -1L,
    zoneId: ZoneId = ZoneId.systemDefault(),
): SulogEntry {
    val parsed = parseRawSulogLine(line)
    val timestampText = parseSulogTimestampText(
        timestampNs = parsed.fields["ts_ns"],
        currentTimeMillis = currentTimeMillis,
        uptimeMillis = uptimeMillis,
        zoneId = zoneId,
    )
    return parsed.toEntry(timestampText)
}

private fun parseKeyValueLine(line: String): Map<String, String> {
    return buildMap {
        var index = 0
        while (index < line.length) {
            while (index < line.length && line[index].isWhitespace()) {
                index++
            }
            if (index >= line.length) break

            val keyStart = index
            while (index < line.length && line[index] != '=' && !line[index].isWhitespace()) {
                index++
            }
            if (index >= line.length || line[index] != '=') {
                while (index < line.length && !line[index].isWhitespace()) {
                    index++
                }
                continue
            }

            val key = line.substring(keyStart, index)
            index++
            val (value, nextIndex) = if (index < line.length && line[index] == '"') {
                parseQuotedSulogValue(line, index + 1)
            } else {
                parseUnquotedSulogValue(line, index)
            }
            if (key.isNotEmpty()) {
                put(key, value)
            }
            index = nextIndex
        }
    }
}

private fun parseQuotedSulogValue(line: String, startIndex: Int): Pair<String, Int> {
    val value = StringBuilder()
    var index = startIndex
    while (index < line.length) {
        when (val ch = line[index]) {
            '"' -> return value.toString() to (index + 1)
            '\\' -> index = appendEscapedSulogChar(line, index, value)
            else -> {
                value.append(ch)
                index++
            }
        }
    }
    return value.toString() to index
}

private fun parseUnquotedSulogValue(line: String, startIndex: Int): Pair<String, Int> {
    var index = startIndex
    while (index < line.length && !line[index].isWhitespace()) {
        index++
    }
    return line.substring(startIndex, index) to index
}

private fun appendEscapedSulogChar(line: String, slashIndex: Int, value: StringBuilder): Int {
    val nextIndex = slashIndex + 1
    if (nextIndex >= line.length) {
        value.append('\\')
        return nextIndex
    }

    return when (val escaped = line[nextIndex]) {
        '\\' -> {
            value.append('\\')
            nextIndex + 1
        }
        '"' -> {
            value.append('"')
            nextIndex + 1
        }
        'n' -> {
            value.append('\n')
            nextIndex + 1
        }
        'r' -> {
            value.append('\r')
            nextIndex + 1
        }
        't' -> {
            value.append('\t')
            nextIndex + 1
        }
        'x' -> appendHexEscapedSulogChar(line, nextIndex, value)
        else -> {
            value.append(escaped)
            nextIndex + 1
        }
    }
}

private fun appendHexEscapedSulogChar(line: String, xIndex: Int, value: StringBuilder): Int {
    val hexStart = xIndex + 1
    val hexEnd = hexStart + 2
    if (hexEnd <= line.length) {
        val code = line.substring(hexStart, hexEnd).toIntOrNull(16)
        if (code != null) {
            value.append(code.toChar())
            return hexEnd
        }
    }

    value.append('x')
    return xIndex + 1
}

private fun convertCurrentBootEpochMillis(
    timestampNanos: Long,
    currentTimeMillis: Long,
    uptimeMillis: Long,
): Long? {
    if (timestampNanos < 0L || uptimeMillis < 0L || currentTimeMillis < 0L || uptimeMillis > currentTimeMillis) {
        return null
    }

    val bootTimeMillis = currentTimeMillis - uptimeMillis
    val offsetMillis = timestampNanos / NS_PER_MILLISECOND
    if (bootTimeMillis > Long.MAX_VALUE - offsetMillis) return null

    return bootTimeMillis + offsetMillis
}

private fun isCurrentBootTimestampPlausible(
    latestTimestampNanos: Long,
    fileDate: LocalDate?,
    currentTimeMillis: Long,
    uptimeMillis: Long,
    zoneId: ZoneId,
): Boolean {
    val latestEpochMillis = convertCurrentBootEpochMillis(
        timestampNanos = latestTimestampNanos,
        currentTimeMillis = currentTimeMillis,
        uptimeMillis = uptimeMillis,
    ) ?: return false

    if (isFutureTimestamp(latestEpochMillis, currentTimeMillis)) {
        return false
    }

    if (fileDate != null) {
        val latestDate = epochMillisToLocalDate(latestEpochMillis, zoneId)
        if (latestDate != fileDate && latestDate != fileDate.minusDays(1)) {
            return false
        }
    }

    return true
}

private fun convertAnchoredEpochMillis(
    timestampNanos: Long,
    anchorTimestampNanos: Long,
    anchorEpochMillis: Long,
    fileDate: LocalDate?,
    currentTimeMillis: Long,
    zoneId: ZoneId,
): Long? {
    val deltaMillis = (anchorTimestampNanos - timestampNanos) / NS_PER_MILLISECOND
    val eventEpochMillis = if (deltaMillis >= 0L) {
        anchorEpochMillis - deltaMillis
    } else {
        val addMillis = -deltaMillis
        if (anchorEpochMillis > Long.MAX_VALUE - addMillis) {
            return null
        }
        anchorEpochMillis + addMillis
    }
    if (eventEpochMillis < 0L || isFutureTimestamp(eventEpochMillis, currentTimeMillis)) {
        return null
    }
    if (fileDate != null && epochMillisToLocalDate(eventEpochMillis, zoneId).isAfter(fileDate)) {
        return null
    }
    return eventEpochMillis
}

private fun isFutureTimestamp(
    epochMillis: Long,
    currentTimeMillis: Long,
): Boolean {
    return epochMillis > currentTimeMillis && epochMillis - currentTimeMillis > FUTURE_TIMESTAMP_SLACK_MILLIS
}

private fun epochMillisToLocalDate(
    epochMillis: Long,
    zoneId: ZoneId,
): LocalDate {
    return Instant.ofEpochMilli(epochMillis).atZone(zoneId).toLocalDate()
}

private fun formatSulogEpochMillis(
    epochMillis: Long,
    zoneId: ZoneId,
): String? {
    if (epochMillis < 0L) return null
    return Instant.ofEpochMilli(epochMillis)
        .atZone(zoneId)
        .format(SULOG_TIMESTAMP_FORMATTER)
}

internal fun parseSulogTimestampText(
    timestampNs: String?,
    currentTimeMillis: Long = System.currentTimeMillis(),
    uptimeMillis: Long = -1L,
    zoneId: ZoneId = ZoneId.systemDefault(),
): String? {
    val timestampNanos = timestampNs?.toLongOrNull() ?: return null
    val eventTimeMillis = convertCurrentBootEpochMillis(
        timestampNanos = timestampNanos,
        currentTimeMillis = currentTimeMillis,
        uptimeMillis = uptimeMillis,
    ) ?: return null
    return formatSulogEpochMillis(eventTimeMillis, zoneId)
}

internal fun String.toSulogDisplayName(): String {
    return if (startsWith(SULOG_FILE_PREFIX) && endsWith(SULOG_FILE_SUFFIX)) {
        removePrefix(SULOG_FILE_PREFIX).removeSuffix(SULOG_FILE_SUFFIX)
    } else {
        this
    }
}

fun cleanSulogFile(path: String): Boolean {
    val suFile = SuFile(path)
    return suFile.clear()
}

fun deleteSulogFile(path: String): Boolean {
    val suFile = SuFile(path)
    return suFile.delete()
}
