package net.joker1007.bookwall.network

import okhttp3.Cache

/**
 * HTTP cache for OPDS feeds and their progress. Bookwall serves both with
 * ETags, so a kept response is revalidated and comes back as 304 while the
 * catalog holds.
 */
class FeedCache(val cache: Cache?)
