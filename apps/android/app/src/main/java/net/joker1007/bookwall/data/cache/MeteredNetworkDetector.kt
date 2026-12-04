package net.joker1007.bookwall.data.cache

import android.content.Context
import android.net.ConnectivityManager
import android.net.NetworkCapabilities
import dagger.hilt.android.qualifiers.ApplicationContext
import javax.inject.Inject

fun interface MeteredNetworkDetector {
    /** False when offline: losing the network is not a reason to give up a download. */
    fun isMetered(): Boolean
}

class ConnectivityMeteredNetworkDetector @Inject constructor(
    @ApplicationContext context: Context,
) : MeteredNetworkDetector {
    private val connectivityManager = context.getSystemService(ConnectivityManager::class.java)

    override fun isMetered(): Boolean {
        val capabilities = connectivityManager.getNetworkCapabilities(connectivityManager.activeNetwork)
            ?: return false
        return !capabilities.hasCapability(NetworkCapabilities.NET_CAPABILITY_NOT_METERED) &&
            !capabilities.hasCapability(NetworkCapabilities.NET_CAPABILITY_TEMPORARILY_NOT_METERED)
    }
}
