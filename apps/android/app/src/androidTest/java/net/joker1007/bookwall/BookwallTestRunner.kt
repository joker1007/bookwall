package net.joker1007.bookwall

import android.Manifest
import androidx.test.runner.AndroidJUnitRunner

/** Grants the notification permission up front so MainActivity's prompt never covers the UI under test. */
class BookwallTestRunner : AndroidJUnitRunner() {
    override fun onStart() {
        uiAutomation.grantRuntimePermission(targetContext.packageName, Manifest.permission.POST_NOTIFICATIONS)
        super.onStart()
    }
}
