package net.joker1007.bookwall.data.epub

import kotlinx.coroutines.withTimeoutOrNull
import net.joker1007.bookwall.data.reader.ProgressSyncRepository
import net.joker1007.bookwall.data.reader.reconcileEpubCfi
import net.joker1007.bookwall.data.server.OpdsServer
import javax.inject.Inject

/**
 * Picks the CFI to open an EPUB at: the furthest of the local save and the
 * server's progress. The book cannot be shown until this returns, so an
 * unreachable server is given up on after [REMOTE_TIMEOUT_MS].
 */
class EpubRestorePositionResolver @Inject constructor(
    private val epubProgressRepository: EpubProgressRepository,
    private val progressSyncRepository: ProgressSyncRepository,
) {
    suspend fun resolve(server: OpdsServer?, serverId: Long, bookId: Long): String? {
        val local = epubProgressRepository.load(serverId, bookId)
        val remote = server?.let {
            withTimeoutOrNull(REMOTE_TIMEOUT_MS) { progressSyncRepository.pullEpubProgress(it, bookId) }
        }
        return reconcileEpubCfi(local?.cfi, local?.fraction, remote?.cfi, remote?.fraction)
    }

    companion object {
        const val REMOTE_TIMEOUT_MS = 3_000L
    }
}
