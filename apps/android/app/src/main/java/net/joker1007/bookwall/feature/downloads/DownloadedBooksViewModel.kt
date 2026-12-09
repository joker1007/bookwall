package net.joker1007.bookwall.feature.downloads

import androidx.lifecycle.ViewModel
import androidx.lifecycle.viewModelScope
import dagger.hilt.android.lifecycle.HiltViewModel
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.SharingStarted
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.combine
import kotlinx.coroutines.flow.stateIn
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.launch
import net.joker1007.bookwall.data.cache.BookCacheFileStore
import net.joker1007.bookwall.data.cache.BookCacheRepository
import net.joker1007.bookwall.data.db.CachedBookEntity
import net.joker1007.bookwall.data.server.ServerRepository
import java.io.File
import javax.inject.Inject

data class DownloadedBookUi(
    val entity: CachedBookEntity,
    /** Locally saved thumbnail, or null when none was downloaded. */
    val thumbnail: File?,
    val serverName: String,
)

data class DownloadedBookKey(val serverId: Long, val bookId: Long)

val CachedBookEntity.key: DownloadedBookKey get() = DownloadedBookKey(serverId, bookId)

/** Lists cached books from every server by title. Works fully offline from local rows. */
@HiltViewModel
class DownloadedBooksViewModel @Inject constructor(
    private val bookCacheRepository: BookCacheRepository,
    private val fileStore: BookCacheFileStore,
    serverRepository: ServerRepository,
) : ViewModel() {

    val books: StateFlow<List<DownloadedBookUi>> =
        combine(bookCacheRepository.observeAll(), serverRepository.observeServers()) { rows, servers ->
            val namesById = servers.associate { it.id to it.name }
            rows.map { row ->
                DownloadedBookUi(
                    entity = row,
                    thumbnail = row.thumbnailFileName
                        ?.let { fileStore.fileFor(it) }
                        ?.takeIf { it.exists() },
                    serverName = namesById[row.serverId] ?: "サーバー ${row.serverId}",
                )
            }.sortedWith(compareBy({ it.entity.title.lowercase() }, { it.serverName.lowercase() }))
        }.stateIn(viewModelScope, SharingStarted.WhileSubscribed(5_000), emptyList())

    private val selectedKeys = MutableStateFlow<Set<DownloadedBookKey>?>(null)

    /** Null outside selection mode. Books that disappeared meanwhile are dropped. */
    val selection: StateFlow<Set<DownloadedBookKey>?> =
        combine(selectedKeys, books) { selected, current ->
            selected?.intersect(current.map { it.entity.key }.toSet())
        }.stateIn(viewModelScope, SharingStarted.WhileSubscribed(5_000), null)

    fun startSelection(initial: DownloadedBookKey? = null) {
        selectedKeys.update { it ?: setOfNotNull(initial) }
    }

    fun toggleSelection(key: DownloadedBookKey) {
        selectedKeys.update { selected -> selected?.let { if (key in it) it - key else it + key } }
    }

    fun selectAll() {
        selectedKeys.value = books.value.map { it.entity.key }.toSet()
    }

    fun clearSelection() {
        selectedKeys.value = null
    }

    fun delete(entity: CachedBookEntity) {
        viewModelScope.launch { bookCacheRepository.delete(entity.serverId, entity.bookId) }
    }

    fun deleteSelected() {
        val keys = selection.value.orEmpty()
        selectedKeys.value = null
        viewModelScope.launch { keys.forEach { bookCacheRepository.delete(it.serverId, it.bookId) } }
    }
}
