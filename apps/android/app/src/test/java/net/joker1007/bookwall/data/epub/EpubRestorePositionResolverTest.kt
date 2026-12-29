package net.joker1007.bookwall.data.epub

import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.test.currentTime
import kotlinx.coroutines.test.runTest
import net.joker1007.bookwall.data.FakeEpubProgressDao
import net.joker1007.bookwall.data.FakeProgressSyncRepository
import net.joker1007.bookwall.data.reader.RemoteEpubProgress
import net.joker1007.bookwall.data.server.OpdsServer
import org.junit.Assert.assertEquals
import org.junit.Test

@OptIn(ExperimentalCoroutinesApi::class)
class EpubRestorePositionResolverTest {

    private val progress = EpubProgressRepository(FakeEpubProgressDao(), clock = { 1L })
    private val sync = FakeProgressSyncRepository().apply {
        remoteEpubProgress = RemoteEpubProgress("remote", 0.8f)
    }
    private val resolver = EpubRestorePositionResolver(progress, sync)
    private val server = OpdsServer(
        id = 1,
        name = "t",
        baseUrl = "http://example.com/opds",
        syncProgressTemplate = "/opds/books/{bookId}/progress",
    )

    @Test
    fun `restores the server position when it is further`() = runTest {
        progress.save(1, 42, "local", 0.2f)

        assertEquals("remote", resolver.resolve(server, 1, 42))
    }

    @Test
    fun `falls back to the local position when the server does not answer`() = runTest {
        progress.save(1, 42, "local", 0.2f)
        sync.pullDelayMillis = 60_000

        assertEquals("local", resolver.resolve(server, 1, 42))
        assertEquals(EpubRestorePositionResolver.REMOTE_TIMEOUT_MS, currentTime)
    }

    @Test
    fun `uses the local position without a server`() = runTest {
        progress.save(1, 42, "local", 0.2f)

        assertEquals("local", resolver.resolve(null, 1, 42))
    }
}
