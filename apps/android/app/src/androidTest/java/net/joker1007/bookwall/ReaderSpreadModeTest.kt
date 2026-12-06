package net.joker1007.bookwall

import android.content.pm.ActivityInfo
import android.content.res.Configuration
import android.os.SystemClock
import androidx.test.ext.junit.runners.AndroidJUnit4
import net.joker1007.bookwall.data.reader.SpreadMode
import net.joker1007.bookwall.robot.onReaderScreen
import okhttp3.mockwebserver.MockResponse
import okhttp3.mockwebserver.RecordedRequest
import org.junit.After
import org.junit.Before
import org.junit.Test
import org.junit.runner.RunWith

/**
 * The spread setting has three states. AUTO pairs pages only while the window
 * is wider than it is tall, so rotating the device flips it on and off.
 */
@RunWith(AndroidJUnit4::class)
class ReaderSpreadModeTest : OpdsE2eTest() {

    override fun respond(request: RecordedRequest): MockResponse = when {
        request.path == "/opds" -> feed(FEED)
        request.path!!.startsWith("/opds/books/1/pages/") -> png()
        else -> notFound()
    }

    @Before
    fun startInPortrait() {
        setOrientation(ActivityInfo.SCREEN_ORIENTATION_PORTRAIT)
    }

    @After
    fun restoreOrientation() {
        setOrientation(ActivityInfo.SCREEN_ORIENTATION_PORTRAIT)
        setOrientation(ActivityInfo.SCREEN_ORIENTATION_UNSPECIFIED)
    }

    @Test
    fun autoSpreadFollowsOrientation() {
        openCatalog(SERVER_NAME, awaitEntry = BOOK_TITLE)
        openReader(BOOK_TITLE)

        composeRule.onReaderScreen {
            tapCenterZone()
            openSettings()

            selectSpreadMode(SpreadMode.ON)
            assertSpreadActive(true)

            selectSpreadMode(SpreadMode.OFF)
            assertSpreadActive(false)

            selectSpreadMode(SpreadMode.AUTO)
            assertSpreadActive(false)
        }

        setOrientation(ActivityInfo.SCREEN_ORIENTATION_LANDSCAPE)
        composeRule.onReaderScreen { assertSpreadActive(true) }

        setOrientation(ActivityInfo.SCREEN_ORIENTATION_PORTRAIT)
        composeRule.onReaderScreen { assertSpreadActive(false) }
    }

    /**
     * Rotating relaunches MainActivity asynchronously. waitForIdle() must not run
     * until the new instance is up: it waits for a frame on the current root view,
     * and if that is the outgoing activity the frame never comes and it hangs.
     */
    private fun setOrientation(orientation: Int) {
        val before = currentActivity()
        composeRule.activityRule.scenario.onActivity { it.requestedOrientation = orientation }
        val expected = when (orientation) {
            ActivityInfo.SCREEN_ORIENTATION_LANDSCAPE -> Configuration.ORIENTATION_LANDSCAPE
            ActivityInfo.SCREEN_ORIENTATION_PORTRAIT -> Configuration.ORIENTATION_PORTRAIT
            else -> null
        }
        if (expected != null && before.resources.configuration.orientation != expected) {
            val deadline = SystemClock.uptimeMillis() + TIMEOUT
            while (true) {
                val current = currentActivity()
                if (current !== before && current.resources.configuration.orientation == expected) break
                check(SystemClock.uptimeMillis() < deadline) { "Activity was not relaunched in orientation $expected" }
                SystemClock.sleep(50)
            }
        }
        composeRule.waitForIdle()
    }

    private fun currentActivity(): MainActivity {
        lateinit var activity: MainActivity
        composeRule.activityRule.scenario.onActivity { activity = it }
        return activity
    }

    private companion object {
        const val SERVER_NAME = "SpreadMode E2E"
        const val BOOK_TITLE = "Spread Book"

        val FEED = """
            <?xml version="1.0" encoding="UTF-8"?>
            <feed xmlns="http://www.w3.org/2005/Atom"
                  xmlns:pse="http://vaemendis.net/opds-pse/ns">
              <title>Recent</title>
              <id>urn:bookwall:recent</id>
              <link rel="self" href="/opds" type="application/atom+xml"/>
              <entry>
                <title>Spread Book</title>
                <id>urn:bookwall:book:1</id>
                <pse:link rel="http://vaemendis.net/opds-pse/stream"
                          href="/opds/books/1/pages/{pageNumber}" type="image/jpeg"
                          pse:count="6"/>
              </entry>
            </feed>
        """.trimIndent()
    }
}
