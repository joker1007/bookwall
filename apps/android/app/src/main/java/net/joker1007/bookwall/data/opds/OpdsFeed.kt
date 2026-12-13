package net.joker1007.bookwall.data.opds

/** A parsed OPDS feed (either a navigation or an acquisition feed). */
data class OpdsFeed(
    val title: String,
    val id: String,
    val selfHref: String? = null,
    val entries: List<OpdsEntry> = emptyList(),
    val facets: List<OpdsFacet> = emptyList(),
    /**
     * Bookwall progress-sync endpoint template (with a "{bookId}" token),
     * advertised on the root feed. Null for non-Bookwall feeds.
     */
    val progressSyncTemplate: String? = null,
    /** Bookwall bulk-favorite endpoint, advertised on acquisition feeds. */
    val favoritesHref: String? = null,
    /** Bookwall collections navigation feed, advertised on acquisition feeds. */
    val collectionsHref: String? = null,
    /**
     * Bookwall progress of this feed's books as JSON, advertised on feeds
     * asked for without it.
     */
    val progressHref: String? = null,
) {
    val isAcquisition: Boolean get() = entries.any { it is OpdsEntry.Book }
}

sealed interface OpdsEntry {
    val title: String
    val id: String

    /** A link to another feed (sub-catalog). */
    data class Navigation(
        override val title: String,
        override val id: String,
        val href: String,
        val rel: String? = null,
        val summary: String? = null,
        /** Representative cover (e.g. a series' first volume), if the feed supplied one. */
        val imageHref: String? = null,
        val thumbnailHref: String? = null,
    ) : OpdsEntry

    /** A publication entry with acquisition / cover / page-streaming links. */
    data class Book(
        override val title: String,
        override val id: String,
        val authors: List<String> = emptyList(),
        val tags: List<String> = emptyList(),
        val summary: String? = null,
        val language: String? = null,
        val format: String? = null,
        val acquisitionHref: String? = null,
        val acquisitionType: String? = null,
        /** Acquisition link length attribute; an estimate for on-the-fly CBZ (image_dir). */
        val fileSize: Long? = null,
        val imageHref: String? = null,
        val thumbnailHref: String? = null,
        val pse: PseInfo? = null,
        /** Atom published (library added_at), ISO-8601; used to sort by added date. */
        val added: String? = null,
        /** Href of the book's series sub-catalog (atom rel="related"), if it belongs to one. */
        val seriesHref: String? = null,
        /** Series display name carried in the series link's title, if present. */
        val seriesName: String? = null,
    ) : OpdsEntry
}

/** OPDS Page Streaming Extension info for image-based books (CBZ/PDF/image_dir). */
data class PseInfo(
    /** href containing the literal "{pageNumber}" token. */
    val streamHrefTemplate: String,
    val pageCount: Int,
    /** 1-based last read page per the PSE spec, if the server reported progress. */
    val lastRead: Int? = null,
    val lastReadDate: String? = null,
)

data class OpdsFacet(
    val href: String,
    val title: String? = null,
    val group: String? = null,
    val count: Int? = null,
    val active: Boolean = false,
)

/** Numeric Bookwall id parsed from an "urn:bookwall:book:<id>" entry id, or null. */
val OpdsEntry.Book.numericId: Long?
    get() = id.substringAfterLast(':').toLongOrNull()

const val EPUB_MIME = "application/epub+zip"

/** True for reflowable EPUB books (rendered by Readium, not PSE streaming). */
val OpdsEntry.Book.isEpub: Boolean
    get() = format == EPUB_MIME || acquisitionType == EPUB_MIME

/** True when the book can be opened in a reader (image streaming or EPUB). */
val OpdsEntry.Book.isReadable: Boolean
    get() = pse != null || isEpub
