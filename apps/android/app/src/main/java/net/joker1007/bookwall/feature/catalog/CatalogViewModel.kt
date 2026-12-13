package net.joker1007.bookwall.feature.catalog

import androidx.lifecycle.SavedStateHandle
import androidx.lifecycle.ViewModel
import androidx.lifecycle.viewModelScope
import coil3.ImageLoader
import dagger.hilt.android.lifecycle.HiltViewModel
import kotlinx.coroutines.channels.Channel
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.SharingStarted
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.receiveAsFlow
import kotlinx.coroutines.flow.stateIn
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.launch
import net.joker1007.bookwall.data.cache.BookCacheRepository
import net.joker1007.bookwall.data.db.CachedBookEntity
import net.joker1007.bookwall.data.epub.EpubProgressRepository
import net.joker1007.bookwall.data.opds.BookActionsRepository
import net.joker1007.bookwall.data.opds.FeedResult
import net.joker1007.bookwall.data.opds.OpdsEntry
import net.joker1007.bookwall.data.opds.OpdsFacet
import net.joker1007.bookwall.data.opds.OpdsFeed
import net.joker1007.bookwall.data.opds.OpdsRepository
import net.joker1007.bookwall.data.opds.isEpub
import net.joker1007.bookwall.data.opds.numericId
import net.joker1007.bookwall.data.opds.resolveOpdsHref
import net.joker1007.bookwall.data.reader.ReaderStateRepository
import net.joker1007.bookwall.data.server.OpdsServer
import net.joker1007.bookwall.data.server.ServerRepository
import net.joker1007.bookwall.network.ServerImageLoaderProvider
import okhttp3.HttpUrl.Companion.toHttpUrlOrNull
import java.time.OffsetDateTime
import javax.inject.Inject

enum class ViewMode { GRID, LIST }

enum class BookSort { TITLE, AUTHOR, ADDED }

enum class SortDirection { ASC, DESC }

/** A downloaded EPUB ready to hand to the foliate-js reader activity. */
data class FoliateLaunch(
    val serverId: Long,
    val bookId: Long,
    val title: String,
    val filePath: String,
    /** Series sub-catalog href, so the EPUB reader can roll over to the next volume. */
    val seriesHref: String? = null,
)

data class CatalogUiState(
    val title: String = "",
    val loading: Boolean = true,
    val error: String? = null,
    val navEntries: List<OpdsEntry.Navigation> = emptyList(),
    val books: List<OpdsEntry.Book> = emptyList(),
    val viewMode: ViewMode = ViewMode.GRID,
    val sort: BookSort = BookSort.TITLE,
    val sortDirection: SortDirection = SortDirection.ASC,
    val filterQuery: String = "",
    val facets: List<OpdsFacet> = emptyList(),
    /** Bookwall-only bulk actions; false for other OPDS servers. */
    val canFavorite: Boolean = false,
    val canCollect: Boolean = false,
) {
    val hasActiveFacet: Boolean get() = facets.any { it.active }
}

data class BookCollection(val title: String, val url: String)

sealed interface CollectionPickerState {
    data object Loading : CollectionPickerState
    data class Loaded(val collections: List<BookCollection>) : CollectionPickerState
    data object Failed : CollectionPickerState
}

@HiltViewModel
class CatalogViewModel @Inject constructor(
    private val serverRepository: ServerRepository,
    private val opdsRepository: OpdsRepository,
    private val imageLoaderFactory: ServerImageLoaderProvider,
    private val readerStateRepository: ReaderStateRepository,
    private val epubProgressRepository: EpubProgressRepository,
    private val bookCacheRepository: BookCacheRepository,
    private val bookActionsRepository: BookActionsRepository,
    savedStateHandle: SavedStateHandle,
) : ViewModel() {

    private val serverId: Long = savedStateHandle.get<Long>(ARG_SERVER_ID) ?: 0L
    private val feedUrlArg: String? = savedStateHandle.get<String>(ARG_FEED_URL)?.ifEmpty { null }

    private val _state = MutableStateFlow(CatalogUiState())
    val state: StateFlow<CatalogUiState> = _state.asStateFlow()

    private val _selectedBook = MutableStateFlow<OpdsEntry.Book?>(null)
    val selectedBook: StateFlow<OpdsEntry.Book?> = _selectedBook.asStateFlow()

    /** Local reading position (0-based) for the selected image book, or null. */
    private val _selectedLocalPage = MutableStateFlow<Int?>(null)
    val selectedLocalPage: StateFlow<Int?> = _selectedLocalPage.asStateFlow()

    /** Local reading progression (0..1) for the selected EPUB, or null. */
    private val _selectedEpubProgress = MutableStateFlow<Float?>(null)
    val selectedEpubProgress: StateFlow<Float?> = _selectedEpubProgress.asStateFlow()

    private val _imageLoader = MutableStateFlow<ImageLoader?>(null)
    val imageLoader: StateFlow<ImageLoader?> = _imageLoader.asStateFlow()

    /** Cache rows for this server keyed by bookId; drives badges and detail actions. */
    val cacheStates: StateFlow<Map<Long, CachedBookEntity>> =
        bookCacheRepository.observe(serverId)
            .stateIn(viewModelScope, SharingStarted.WhileSubscribed(5_000), emptyMap())

    /** Entry ids of the books picked in selection mode; null outside it. */
    private val _selection = MutableStateFlow<Set<String>?>(null)
    val selection: StateFlow<Set<String>?> = _selection.asStateFlow()

    private val _collectionPicker = MutableStateFlow<CollectionPickerState?>(null)
    val collectionPicker: StateFlow<CollectionPickerState?> = _collectionPicker.asStateFlow()

    private val _messages = Channel<String>(Channel.BUFFERED)
    val messages: Flow<String> = _messages.receiveAsFlow()

    private var server: OpdsServer? = null
    private var favoritesUrl: String? = null
    private var collectionsUrl: String? = null

    // Full, unfiltered entries from the current feed; the displayed lists in
    // CatalogUiState are derived from these by applying sort + filter.
    private var sourceNav: List<OpdsEntry.Navigation> = emptyList()
    private var sourceBooks: List<OpdsEntry.Book> = emptyList()

    // The source entries in the order last asked for, so that typing a filter only filters.
    private var sortedFor: Pair<BookSort, SortDirection>? = null
    private var sortedNav: List<OpdsEntry.Navigation> = emptyList()
    private var sortedBooks: List<OpdsEntry.Book> = emptyList()

    // The feed URL currently shown; facet selection reloads a variant of it in place.
    private var currentFeedUrl: String? = null

    init {
        load()
    }

    fun retry() = load()

    fun setViewMode(mode: ViewMode) = _state.update { it.copy(viewMode = mode) }

    fun setSort(sort: BookSort, direction: SortDirection) =
        _state.update { it.copy(sort = sort, sortDirection = direction).recompute() }

    fun setFilter(query: String) =
        _state.update { it.copy(filterQuery = query).recompute() }

    fun selectBook(book: OpdsEntry.Book) {
        _selectedBook.value = book
        _selectedLocalPage.value = null
        _selectedEpubProgress.value = null
        val bookId = book.numericId ?: return
        viewModelScope.launch {
            if (book.isEpub) {
                _selectedEpubProgress.value = epubProgressRepository.load(serverId, bookId)?.fraction
            } else {
                _selectedLocalPage.value = readerStateRepository.load(serverId, bookId)?.currentPage
            }
        }
    }

    fun dismissBook() {
        _selectedBook.value = null
        _selectedLocalPage.value = null
        _selectedEpubProgress.value = null
    }

    /** Queues a background download of the book file for offline reading. */
    fun downloadBook(book: OpdsEntry.Book) {
        val srv = server ?: return
        viewModelScope.launch { bookCacheRepository.enqueue(srv, book) }
    }

    /** Cancels an in-flight download or removes the cached file. */
    fun removeCache(book: OpdsEntry.Book) {
        val bookId = book.numericId ?: return
        viewModelScope.launch { bookCacheRepository.delete(serverId, bookId) }
    }

    fun startSelection(book: OpdsEntry.Book) = _selection.update { it ?: setOf(book.id) }

    fun toggleSelection(book: OpdsEntry.Book) =
        _selection.update { selected -> selected?.let { if (book.id in it) it - book.id else it + book.id } }

    fun selectAll() {
        _selection.value = _state.value.books.map { it.id }.toSet()
    }

    fun clearSelection() {
        _selection.value = null
        _collectionPicker.value = null
    }

    fun downloadSelected() {
        val srv = server ?: return
        val cached = cacheStates.value
        val targets = selectedBooks().filter { book ->
            book.acquisitionHref != null && book.numericId?.let { it !in cached } == true
        }
        clearSelection()
        viewModelScope.launch {
            targets.forEach { bookCacheRepository.enqueue(srv, it) }
            _messages.send(
                if (targets.isEmpty()) "ダウンロードできる書籍がありません" else "${targets.size} 件をダウンロードキューに追加しました",
            )
        }
    }

    fun removeSelectedCache() {
        val cached = cacheStates.value
        val bookIds = selectedBooks().mapNotNull { it.numericId }.filter { it in cached }
        clearSelection()
        viewModelScope.launch {
            bookIds.forEach { bookCacheRepository.delete(serverId, it) }
            _messages.send("${bookIds.size} 件のキャッシュを削除しました")
        }
    }

    fun favoriteSelected() {
        val srv = server ?: return
        val url = favoritesUrl ?: return
        val bookIds = selectedBooks().mapNotNull { it.numericId }
        viewModelScope.launch {
            if (bookActionsRepository.addFavorites(srv, url, bookIds)) {
                clearSelection()
                _messages.send("${bookIds.size} 件をお気に入りに追加しました")
            } else {
                _messages.send("お気に入りに追加できませんでした")
            }
        }
    }

    fun openCollectionPicker() {
        val srv = server ?: return
        val url = collectionsUrl ?: return
        _collectionPicker.value = CollectionPickerState.Loading
        viewModelScope.launch {
            val result = opdsRepository.fetchFeed(srv, url)
            // Ignore the answer if the picker was closed meanwhile.
            if (_collectionPicker.value == null) return@launch
            _collectionPicker.value = if (result is FeedResult.Success) {
                CollectionPickerState.Loaded(
                    result.feed.entries.filterIsInstance<OpdsEntry.Navigation>().mapNotNull { entry ->
                        resolveOpdsHref(srv.baseUrl, entry.href)?.let { BookCollection(entry.title, it) }
                    },
                )
            } else {
                CollectionPickerState.Failed
            }
        }
    }

    fun dismissCollectionPicker() {
        _collectionPicker.value = null
    }

    fun addSelectedToCollection(collection: BookCollection) {
        val srv = server ?: return
        val bookIds = selectedBooks().mapNotNull { it.numericId }
        _collectionPicker.value = null
        viewModelScope.launch {
            if (bookActionsRepository.addToCollection(srv, collection.url, bookIds)) {
                clearSelection()
                _messages.send("${bookIds.size} 件を「${collection.title}」に追加しました")
            } else {
                _messages.send("コレクションに追加できませんでした")
            }
        }
    }

    private fun selectedBooks(): List<OpdsEntry.Book> {
        val selected = _selection.value.orEmpty()
        return sourceBooks.filter { it.id in selected }
    }

    /** Resolves an OPDS href (relative or absolute) against the active server. */
    fun resolve(href: String?): String? {
        val base = server?.baseUrl ?: return null
        return href?.let { resolveOpdsHref(base, it) }
    }

    /** Navigate to a tag facet (server-side filter), reloading the current feed in place. */
    fun selectFacet(facet: OpdsFacet) {
        val srv = server ?: return
        // Re-tapping the active facet clears its group; otherwise follow the facet link.
        val target = if (facet.active) {
            removeQueryParam(currentFeedUrl ?: srv.baseUrl, FACET_GROUP_PARAMS[facet.group])
        } else {
            resolveOpdsHref(srv.baseUrl, facet.href) ?: return
        }
        reload(target)
    }

    fun clearFacets() {
        val srv = server ?: return
        val cleared = FACET_GROUP_PARAMS.values.fold(currentFeedUrl ?: srv.baseUrl) { url, key ->
            removeQueryParam(url, key)
        }
        reload(cleared)
    }

    private fun load() {
        _state.update { it.copy(loading = true, error = null) }
        viewModelScope.launch {
            val srv = serverRepository.getServer(serverId)
            if (srv == null) {
                _state.update { it.copy(loading = false, error = "サーバーが見つかりません") }
                return@launch
            }
            server = srv
            _imageLoader.value = imageLoaderFactory.forServer(srv)
            fetchAndApply(srv, feedUrlArg ?: srv.baseUrl, isRoot = feedUrlArg == null)
        }
    }

    private fun reload(url: String) {
        val srv = server ?: return
        _state.update { it.copy(loading = true, error = null) }
        viewModelScope.launch { fetchAndApply(srv, url, isRoot = false) }
    }

    private suspend fun fetchAndApply(srv: OpdsServer, url: String, isRoot: Boolean) {
        currentFeedUrl = url
        when (val result = opdsRepository.fetchFeed(srv, url)) {
            is FeedResult.Success -> {
                // The progress-sync capability is advertised only on the root feed,
                // so re-evaluate it whenever we load a server's entry point.
                if (isRoot) {
                    serverRepository.setSyncProgressTemplate(serverId, result.feed.progressSyncTemplate)
                    server = srv.copy(syncProgressTemplate = result.feed.progressSyncTemplate)
                }
                _state.update { it.applyFeed(result.feed) }
            }
            FeedResult.AuthFailed -> fail("認証に失敗しました (401)")
            is FeedResult.HttpError -> fail("サーバーエラー (${result.code})")
            FeedResult.InvalidUrl -> fail("URL が不正です")
            FeedResult.ParseError -> fail("フィードを解析できませんでした")
            is FeedResult.NetworkError -> fail("接続できません: ${result.message ?: "ネットワークエラー"}")
        }
    }

    private fun removeQueryParam(url: String, key: String?): String {
        if (key == null) return url
        return url.toHttpUrlOrNull()?.newBuilder()?.removeAllQueryParameters(key)?.build()?.toString() ?: url
    }

    private fun fail(message: String) = _state.update { it.copy(loading = false, error = message) }

    private fun CatalogUiState.applyFeed(feed: OpdsFeed): CatalogUiState {
        sourceNav = feed.entries.filterIsInstance<OpdsEntry.Navigation>()
        sourceBooks = feed.entries.filterIsInstance<OpdsEntry.Book>()
        sortedFor = null
        val base = server?.baseUrl
        favoritesUrl = feed.favoritesHref?.let { href -> base?.let { resolveOpdsHref(it, href) } }
        collectionsUrl = feed.collectionsHref?.let { href -> base?.let { resolveOpdsHref(it, href) } }
        clearSelection()
        // A facet reload replaces the entry set, so drop any in-progress local filter.
        return copy(
            canFavorite = favoritesUrl != null,
            canCollect = collectionsUrl != null,
            loading = false,
            error = null,
            title = feed.title,
            facets = feed.facets,
            filterQuery = "",
        ).recompute()
    }

    // Derive the displayed lists from the full source entries using the current
    // sort and filter. Sort first, then filter, so order is stable as the query changes.
    private fun CatalogUiState.recompute(): CatalogUiState {
        val order = sort to sortDirection
        if (sortedFor != order) {
            sortedNav = sortNav(sourceNav, sortDirection)
            sortedBooks = sortBooks(sourceBooks, sort, sortDirection)
            sortedFor = order
        }
        val q = filterQuery.trim()
        if (q.isEmpty()) return copy(navEntries = sortedNav, books = sortedBooks)
        return copy(
            navEntries = sortedNav.filter { it.matchesFilter(q) },
            books = sortedBooks.filter { it.matchesFilter(q) },
        )
    }

    private fun OpdsEntry.Navigation.matchesFilter(q: String): Boolean =
        title.contains(q, ignoreCase = true) || summary?.contains(q, ignoreCase = true) == true

    private fun OpdsEntry.Book.matchesFilter(q: String): Boolean {
        return title.contains(q, ignoreCase = true) ||
            authors.any { it.contains(q, ignoreCase = true) } ||
            tags.any { it.contains(q, ignoreCase = true) }
    }

    // Navigation entries only have a title axis; honour the chosen direction.
    private fun sortNav(
        entries: List<OpdsEntry.Navigation>,
        direction: SortDirection,
    ): List<OpdsEntry.Navigation> {
        val sorted = entries.sortedByKey { it.title.lowercase() }
        return if (direction == SortDirection.DESC) sorted.asReversed() else sorted
    }

    private fun sortBooks(
        books: List<OpdsEntry.Book>,
        sort: BookSort,
        direction: SortDirection,
    ): List<OpdsEntry.Book> {
        val sorted = when (sort) {
            // Sentinel "￿" pushes entries with no title/author to the end (ascending).
            BookSort.TITLE -> books.sortedByKey { it.title.lowercase() }
            BookSort.AUTHOR -> books.sortedByKey { it.authors.firstOrNull()?.lowercase() ?: "￿" }
            BookSort.ADDED -> books.sortedByKey { addedEpoch(it) }
        }
        return if (direction == SortDirection.DESC) sorted.asReversed() else sorted
    }

    // sortedBy works its key out at every comparison; this does it once per entry.
    private inline fun <T, K : Comparable<K>> List<T>.sortedByKey(crossinline key: (T) -> K): List<T> =
        map { it to key(it) }.sortedBy { it.second }.map { it.first }

    // Unknown/unparseable dates sort oldest (ascending) so they sit out of the way.
    private fun addedEpoch(book: OpdsEntry.Book): Long =
        book.added?.let {
            runCatching { OffsetDateTime.parse(it).toInstant().toEpochMilli() }.getOrNull()
        } ?: Long.MIN_VALUE

    companion object {
        const val ARG_SERVER_ID = "serverId"
        const val ARG_FEED_URL = "feedUrl"

        // OPDS facet group name -> the query parameter the Bookwall server filters on.
        // The server currently emits only the "Tags" group (see Opds::Facets).
        private val FACET_GROUP_PARAMS = mapOf("Tags" to "tag_id")
    }
}
