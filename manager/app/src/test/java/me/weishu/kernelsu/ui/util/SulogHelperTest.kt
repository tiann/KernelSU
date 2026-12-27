package me.weishu.kernelsu.ui.util

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test
import java.time.ZoneOffset

class SulogHelperTest {
    @Test
    fun formatsUnixNanosecondsInLocalTime() {
        assertEquals(
            "2026-12-27 17:23:45",
            parseSulogTimestampText("1798363425123456789", ZoneOffset.ofHours(8)),
        )
    }

    @Test
    fun ignoresMissingOrInvalidTimestamps() {
        assertNull(parseSulogTimestampText(null))
        assertNull(parseSulogTimestampText("-1"))
        assertNull(parseSulogTimestampText("invalid"))
        assertNull(parseSulogTimestampText("18446744073709551615"))
    }
}
