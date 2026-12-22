package app.pastehop

import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent

/** Reconnects after the phone restarts or the app is updated. */
class RestartReceiver : BroadcastReceiver() {
    override fun onReceive(context: Context, intent: Intent) {
        val expected = intent.action == Intent.ACTION_BOOT_COMPLETED ||
            intent.action == Intent.ACTION_MY_PACKAGE_REPLACED
        if (expected && PcStore(context).load() != null) LinkService.start(context)
    }
}
