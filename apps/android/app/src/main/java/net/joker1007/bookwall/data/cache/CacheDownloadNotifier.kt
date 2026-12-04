package net.joker1007.bookwall.data.cache

import android.Manifest
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import androidx.core.app.NotificationCompat
import androidx.core.content.ContextCompat
import dagger.hilt.android.qualifiers.ApplicationContext
import net.joker1007.bookwall.MainActivity
import javax.inject.Inject

fun interface CacheDownloadNotifier {
    fun notifyCancelledOnMeteredNetwork(titles: List<String>)
}

class AndroidCacheDownloadNotifier @Inject constructor(
    @ApplicationContext private val context: Context,
) : CacheDownloadNotifier {

    override fun notifyCancelledOnMeteredNetwork(titles: List<String>) {
        if (titles.isEmpty()) return
        if (ContextCompat.checkSelfPermission(context, Manifest.permission.POST_NOTIFICATIONS) !=
            PackageManager.PERMISSION_GRANTED
        ) {
            return
        }
        val manager = context.getSystemService(NotificationManager::class.java)
        manager.createNotificationChannel(
            NotificationChannel(CHANNEL_ID, "ダウンロードのお知らせ", NotificationManager.IMPORTANCE_DEFAULT),
        )
        val text = cancelledMessage(titles)
        val openApp = PendingIntent.getActivity(
            context,
            0,
            Intent(context, MainActivity::class.java).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK),
            PendingIntent.FLAG_IMMUTABLE,
        )
        val notification = NotificationCompat.Builder(context, CHANNEL_ID)
            .setSmallIcon(android.R.drawable.stat_sys_warning)
            .setContentTitle(CANCELLED_TITLE)
            .setContentText(text)
            .setStyle(NotificationCompat.BigTextStyle().bigText(text))
            .setContentIntent(openApp)
            .setAutoCancel(true)
            .build()
        manager.notify(NOTIFICATION_ID, notification)
    }

    companion object {
        const val CHANNEL_ID = "download_alerts"
        const val NOTIFICATION_ID = 1002
        const val CANCELLED_TITLE = "ダウンロードをキャンセルしました"

        fun cancelledMessage(titles: List<String>): String {
            val target = if (titles.size == 1) "「${titles.single()}」" else "${titles.size} 件の書籍"
            return "Wi-Fi 未接続のため${target}のダウンロードをキャンセルしました。" +
                "モバイル通信で取得するには設定の「Wi-Fi 接続時のみダウンロード」をオフにしてください。"
        }
    }
}
