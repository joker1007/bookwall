package net.joker1007.bookwall.data.cache

import androidx.work.Constraints
import androidx.work.ExistingWorkPolicy
import androidx.work.NetworkType
import androidx.work.OneTimeWorkRequestBuilder
import androidx.work.WorkManager
import javax.inject.Inject

/** Registers the background download drainer; behind an interface for JVM tests. */
fun interface CacheDownloadScheduler {
    fun schedule()
}

/**
 * The Wi-Fi-only setting is not a WorkManager constraint: the drainer cancels
 * the queue on a metered network so the user learns why nothing downloads.
 */
class WorkManagerCacheDownloadScheduler @Inject constructor(
    private val workManager: WorkManager,
) : CacheDownloadScheduler {

    override fun schedule() {
        // Work enqueued by older versions waits for an unmetered network.
        workManager.cancelUniqueWork(LEGACY_WORK_NAME)
        val constraints = Constraints.Builder()
            .setRequiredNetworkType(NetworkType.CONNECTED)
            .build()
        val request = OneTimeWorkRequestBuilder<BookCacheDownloadWorker>()
            .setConstraints(constraints)
            .build()
        workManager.enqueueUniqueWork(WORK_NAME, ExistingWorkPolicy.KEEP, request)
    }

    companion object {
        const val WORK_NAME = "book_cache_download_v2"
        private const val LEGACY_WORK_NAME = "book_cache_download"
    }
}
