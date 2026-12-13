package net.joker1007.bookwall.di

import android.content.Context
import dagger.hilt.android.qualifiers.ApplicationContext
import net.joker1007.bookwall.BuildConfig
import net.joker1007.bookwall.network.FeedCache
import okhttp3.Cache
import okhttp3.OkHttpClient
import okhttp3.logging.HttpLoggingInterceptor
import dagger.Module
import dagger.Provides
import dagger.hilt.InstallIn
import dagger.hilt.components.SingletonComponent
import java.io.File
import java.util.concurrent.TimeUnit
import javax.inject.Singleton

@Module
@InstallIn(SingletonComponent::class)
object NetworkModule {

    @Provides
    @Singleton
    fun provideBaseOkHttpClient(): OkHttpClient {
        val builder = OkHttpClient.Builder()
            .connectTimeout(15, TimeUnit.SECONDS)
            .readTimeout(30, TimeUnit.SECONDS)
        if (BuildConfig.DEBUG) {
            builder.addInterceptor(
                HttpLoggingInterceptor().apply { level = HttpLoggingInterceptor.Level.BASIC },
            )
        }
        return builder.build()
    }

    @Provides
    @Singleton
    fun provideFeedCache(@ApplicationContext context: Context): FeedCache =
        FeedCache(Cache(File(context.cacheDir, "opds_feeds"), FEED_CACHE_BYTES))

    private const val FEED_CACHE_BYTES = 20L * 1024L * 1024L
}
