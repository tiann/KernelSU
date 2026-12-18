package me.weishu.kernelsu.ui.util

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test
import java.time.LocalDate
import java.time.LocalDateTime
import java.time.ZoneId
import java.util.concurrent.TimeUnit

class SulogHelperTest {

    private val zoneId: ZoneId = ZoneId.of("Asia/Shanghai")

    private fun epochMillis(
        year: Int,
        month: Int,
        day: Int,
        hour: Int,
        minute: Int,
        second: Int = 0,
    ): Long = LocalDateTime.of(year, month, day, hour, minute, second)
        .atZone(zoneId)
        .toInstant()
        .toEpochMilli()

    private fun eventLine(seq: Int, tsNs: Long, comm: String = "sh"): String =
        "ts_ns=$tsNs seq=$seq type=root_execve comm=\"$comm\" uid=0"

    @Test
    fun oldFileFromPreviousBootAnchorsToMtimeInsteadOfFutureDate() {
        val nowMillis = epochMillis(2026, 12, 13, 10, 0, 0)
        val uptimeMillis = TimeUnit.HOURS.toMillis(1)
        val fileMtimeMillis = epochMillis(2026, 12, 3, 21, 30, 0)

        val baseTsNs = TimeUnit.DAYS.toNanos(6) + TimeUnit.HOURS.toNanos(12)
        val lines = listOf(
            "type=daemon_start boot_id=\"boot-old\"",
            eventLine(seq = 1, tsNs = baseTsNs),
            eventLine(seq = 2, tsNs = baseTsNs + TimeUnit.MINUTES.toNanos(2) + TimeUnit.SECONDS.toNanos(15)),
            eventLine(seq = 3, tsNs = baseTsNs + TimeUnit.MINUTES.toNanos(5)),
        )

        val entries = parseSulogLines(
            lines = lines,
            fileName = "sulog-2026-12-03.log",
            fileLastModifiedMillis = fileMtimeMillis,
            currentTimeMillis = nowMillis,
            uptimeMillis = uptimeMillis,
            zoneId = zoneId,
        )

        assertEquals(4, entries.size)
        assertNull(entries[0].timestampText)
        assertEquals("2026-12-03 21:25:00", entries[1].timestampText)
        assertEquals("2026-12-03 21:27:15", entries[2].timestampText)
        assertEquals("2026-12-03 21:30:00", entries[3].timestampText)
    }

    @Test
    fun currentBootFileTodayKeepsExactConversion() {
        val nowMillis = epochMillis(2026, 12, 13, 10, 0, 0)
        val uptimeMillis = TimeUnit.HOURS.toMillis(2)
        val lines = listOf(
            "type=daemon_start boot_id=\"boot-now\"",
            eventLine(seq = 1, tsNs = TimeUnit.MINUTES.toNanos(30)),
            eventLine(seq = 2, tsNs = TimeUnit.HOURS.toNanos(1) + TimeUnit.MINUTES.toNanos(45)),
        )

        val entries = parseSulogLines(
            lines = lines,
            fileName = "sulog-2026-12-13.log",
            fileLastModifiedMillis = epochMillis(2026, 12, 13, 9, 59, 0),
            currentTimeMillis = nowMillis,
            uptimeMillis = uptimeMillis,
            zoneId = zoneId,
        )

        assertEquals(3, entries.size)
        assertNull(entries[0].timestampText)
        assertEquals("2026-12-13 08:30:00", entries[1].timestampText)
        assertEquals("2026-12-13 09:45:00", entries[2].timestampText)
    }

    @Test
    fun sameBootOldFileKeepsExactConversionWhenDateMatchesFile() {
        val nowMillis = epochMillis(2026, 12, 13, 10, 0, 0)
        val uptimeMillis = TimeUnit.DAYS.toMillis(10) + TimeUnit.HOURS.toMillis(2)
        val lines = listOf(
            "type=daemon_start boot_id=\"boot-long\"",
            eventLine(seq = 1, tsNs = TimeUnit.HOURS.toNanos(1)),
            eventLine(seq = 2, tsNs = TimeUnit.HOURS.toNanos(3) + TimeUnit.MINUTES.toNanos(20)),
        )

        val entries = parseSulogLines(
            lines = lines,
            fileName = "sulog-2026-12-03.log",
            fileLastModifiedMillis = epochMillis(2026, 12, 3, 23, 0, 0),
            currentTimeMillis = nowMillis,
            uptimeMillis = uptimeMillis,
            zoneId = zoneId,
        )

        assertEquals(3, entries.size)
        assertNull(entries[0].timestampText)
        assertEquals("2026-12-03 09:00:00", entries[1].timestampText)
        assertEquals("2026-12-03 11:20:00", entries[2].timestampText)
    }

    @Test
    fun sameBootQueuedAcrossMidnightKeepsExactConversion() {
        val nowMillis = epochMillis(2026, 12, 4, 0, 5, 0)
        val uptimeMillis = TimeUnit.HOURS.toMillis(1)
        val lines = listOf(
            eventLine(seq = 1, tsNs = TimeUnit.MINUTES.toNanos(54) + TimeUnit.SECONDS.toNanos(59)),
        )

        val entries = parseSulogLines(
            lines = lines,
            fileName = "sulog-2026-12-04.log",
            fileLastModifiedMillis = epochMillis(2026, 12, 4, 0, 0, 1),
            currentTimeMillis = nowMillis,
            uptimeMillis = uptimeMillis,
            zoneId = zoneId,
        )

        assertEquals(1, entries.size)
        assertEquals("2026-12-03 23:59:59", entries[0].timestampText)
    }

    @Test
    fun sameDayRebootTodayIsolatesSegments() {
        val nowMillis = epochMillis(2026, 12, 13, 18, 0, 0)
        val uptimeMillis = TimeUnit.HOURS.toMillis(2)
        val lines = listOf(
            "type=daemon_start boot_id=\"boot-prev\"",
            eventLine(seq = 1, tsNs = TimeUnit.DAYS.toNanos(5)),
            "type=daemon_start boot_id=\"boot-curr\"",
            eventLine(seq = 2, tsNs = TimeUnit.MINUTES.toNanos(30)),
            eventLine(seq = 3, tsNs = TimeUnit.HOURS.toNanos(1)),
        )

        val entries = parseSulogLines(
            lines = lines,
            fileName = "sulog-2026-12-13.log",
            fileLastModifiedMillis = epochMillis(2026, 12, 13, 17, 0, 0),
            currentTimeMillis = nowMillis,
            uptimeMillis = uptimeMillis,
            zoneId = zoneId,
        )

        assertEquals(5, entries.size)
        assertNull(entries[0].timestampText)
        assertEquals("2026-12-13", entries[1].timestampText)
        assertNull(entries[2].timestampText)
        assertEquals("2026-12-13 16:30:00", entries[3].timestampText)
        assertEquals("2026-12-13 17:00:00", entries[4].timestampText)
    }

    @Test
    fun sameDayRebootInOldFileAnchorsOnlyLastSegment() {
        val nowMillis = epochMillis(2026, 12, 13, 10, 0, 0)
        val uptimeMillis = TimeUnit.HOURS.toMillis(1)
        val fileMtimeMillis = epochMillis(2026, 12, 3, 21, 0, 0)
        val lines = listOf(
            "type=daemon_start boot_id=\"boot-1\"",
            eventLine(seq = 1, tsNs = TimeUnit.DAYS.toNanos(6)),
            "type=daemon_start boot_id=\"boot-2\"",
            eventLine(seq = 2, tsNs = TimeUnit.MINUTES.toNanos(10)),
            "type=daemon_restart boot_id=\"boot-2\" restart=1",
            eventLine(seq = 3, tsNs = TimeUnit.MINUTES.toNanos(15)),
        )

        val entries = parseSulogLines(
            lines = lines,
            fileName = "sulog-2026-12-03.log",
            fileLastModifiedMillis = fileMtimeMillis,
            currentTimeMillis = nowMillis,
            uptimeMillis = uptimeMillis,
            zoneId = zoneId,
        )

        assertEquals(6, entries.size)
        assertNull(entries[0].timestampText)
        assertEquals("2026-12-03", entries[1].timestampText)
        assertNull(entries[2].timestampText)
        assertEquals("2026-12-03 20:55:00", entries[3].timestampText)
        assertNull(entries[4].timestampText)
        assertEquals("2026-12-03 21:00:00", entries[5].timestampText)
    }

    @Test
    fun entriesBeforeFirstMarkerFormOwnSegment() {
        val nowMillis = epochMillis(2026, 12, 13, 10, 0, 0)
        val uptimeMillis = TimeUnit.HOURS.toMillis(1)
        val fileMtimeMillis = epochMillis(2026, 12, 3, 20, 0, 0)
        val lines = listOf(
            eventLine(seq = 1, tsNs = TimeUnit.DAYS.toNanos(6)),
            "type=daemon_start boot_id=\"boot-2\"",
            eventLine(seq = 2, tsNs = TimeUnit.MINUTES.toNanos(5)),
            eventLine(seq = 3, tsNs = TimeUnit.MINUTES.toNanos(8)),
        )

        val entries = parseSulogLines(
            lines = lines,
            fileName = "sulog-2026-12-03.log",
            fileLastModifiedMillis = fileMtimeMillis,
            currentTimeMillis = nowMillis,
            uptimeMillis = uptimeMillis,
            zoneId = zoneId,
        )

        assertEquals(4, entries.size)
        assertEquals("2026-12-03", entries[0].timestampText)
        assertNull(entries[1].timestampText)
        assertEquals("2026-12-03 19:57:00", entries[2].timestampText)
        assertEquals("2026-12-03 20:00:00", entries[3].timestampText)
    }

    @Test
    fun trailingDaemonMarkerDisablesMtimeAnchor() {
        val nowMillis = epochMillis(2026, 12, 13, 10, 0, 0)
        val uptimeMillis = TimeUnit.HOURS.toMillis(1)
        val fileMtimeMillis = epochMillis(2026, 12, 3, 23, 50, 0)

        val sameBootTrailing = listOf(
            "type=daemon_start boot_id=\"boot-1\"",
            eventLine(seq = 1, tsNs = TimeUnit.DAYS.toNanos(6)),
            "type=daemon_restart boot_id=\"boot-1\" restart=1",
        )
        val sameBootEntries = parseSulogLines(
            lines = sameBootTrailing,
            fileName = "sulog-2026-12-03.log",
            fileLastModifiedMillis = fileMtimeMillis,
            currentTimeMillis = nowMillis,
            uptimeMillis = uptimeMillis,
            zoneId = zoneId,
        )
        assertEquals(3, sameBootEntries.size)
        assertNull(sameBootEntries[0].timestampText)
        assertEquals("2026-12-03", sameBootEntries[1].timestampText)
        assertNull(sameBootEntries[2].timestampText)

        val newBootTrailing = listOf(
            "type=daemon_start boot_id=\"boot-1\"",
            eventLine(seq = 1, tsNs = TimeUnit.DAYS.toNanos(6)),
            "type=daemon_start boot_id=\"boot-2\"",
        )
        val newBootEntries = parseSulogLines(
            lines = newBootTrailing,
            fileName = "sulog-2026-12-03.log",
            fileLastModifiedMillis = fileMtimeMillis,
            currentTimeMillis = nowMillis,
            uptimeMillis = uptimeMillis,
            zoneId = zoneId,
        )
        assertEquals(3, newBootEntries.size)
        assertNull(newBootEntries[0].timestampText)
        assertEquals("2026-12-03", newBootEntries[1].timestampText)
        assertNull(newBootEntries[2].timestampText)
    }

    @Test
    fun missingOrInvalidMtimeFallsBackToFileDateOrNull() {
        val nowMillis = epochMillis(2026, 12, 13, 10, 0, 0)
        val uptimeMillis = TimeUnit.HOURS.toMillis(1)
        val lines = listOf(
            eventLine(seq = 1, tsNs = TimeUnit.DAYS.toNanos(6)),
        )

        val missingMtime = parseSulogLines(
            lines = lines,
            fileName = "sulog-2026-12-03.log",
            fileLastModifiedMillis = -1L,
            currentTimeMillis = nowMillis,
            uptimeMillis = uptimeMillis,
            zoneId = zoneId,
        )
        assertEquals("2026-12-03", missingMtime[0].timestampText)

        val zeroMtime = parseSulogLines(
            lines = lines,
            fileName = "sulog-2026-12-03.log",
            fileLastModifiedMillis = 0L,
            currentTimeMillis = nowMillis,
            uptimeMillis = uptimeMillis,
            zoneId = zoneId,
        )
        assertEquals("2026-12-03", zeroMtime[0].timestampText)

        val mismatchedDateMtime = parseSulogLines(
            lines = lines,
            fileName = "sulog-2026-12-03.log",
            fileLastModifiedMillis = epochMillis(2026, 12, 10, 12, 0, 0),
            currentTimeMillis = nowMillis,
            uptimeMillis = uptimeMillis,
            zoneId = zoneId,
        )
        assertEquals("2026-12-03", mismatchedDateMtime[0].timestampText)

        val futureMtime = parseSulogLines(
            lines = lines,
            fileName = "sulog-2026-12-13.log",
            fileLastModifiedMillis = nowMillis + TimeUnit.MINUTES.toMillis(10),
            currentTimeMillis = nowMillis,
            uptimeMillis = uptimeMillis,
            zoneId = zoneId,
        )
        assertEquals("2026-12-13", futureMtime[0].timestampText)

        val unknownFile = parseSulogLines(
            lines = lines,
            fileName = null,
            fileLastModifiedMillis = -1L,
            currentTimeMillis = nowMillis,
            uptimeMillis = uptimeMillis,
            zoneId = zoneId,
        )
        assertNull(unknownFile[0].timestampText)
    }

    @Test
    fun rotatedFileNameParsesDate() {
        assertEquals(LocalDate.of(2026, 12, 3), parseSulogFileDate("sulog-2026-12-03-1.log"))
        assertEquals(LocalDate.of(2026, 12, 3), parseSulogFileDate("sulog-2026-12-03.log"))
        assertNull(parseSulogFileDate("sulog-2026-02-30.log"))
        assertNull(parseSulogFileDate("other.log"))
        assertNull(parseSulogFileDate(null))

        val nowMillis = epochMillis(2026, 12, 13, 10, 0, 0)
        val uptimeMillis = TimeUnit.HOURS.toMillis(1)
        val fileMtimeMillis = epochMillis(2026, 12, 3, 14, 10, 0)
        val lines = listOf(
            eventLine(seq = 1, tsNs = TimeUnit.DAYS.toNanos(6)),
            eventLine(seq = 2, tsNs = TimeUnit.DAYS.toNanos(6) + TimeUnit.SECONDS.toNanos(45)),
        )

        val entries = parseSulogLines(
            lines = lines,
            fileName = "sulog-2026-12-03-1.log",
            fileLastModifiedMillis = fileMtimeMillis,
            currentTimeMillis = nowMillis,
            uptimeMillis = uptimeMillis,
            zoneId = zoneId,
        )

        assertEquals(2, entries.size)
        assertEquals("2026-12-03 14:09:15", entries[0].timestampText)
        assertEquals("2026-12-03 14:10:00", entries[1].timestampText)
    }
}
