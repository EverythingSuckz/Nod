package rocks.wrench.nod

import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import rocks.wrench.nod.protocol.unb64

// Stands in for a push in debug builds:
// adb shell am broadcast -n rocks.wrench.nod.debug/rocks.wrench.nod.DebugPushReceiver --es link <id> --es sealed <base64url>
class DebugPushReceiver : BroadcastReceiver() {
    override fun onReceive(context: Context, intent: Intent) {
        val app = context.applicationContext as NodApplication
        val link = intent.getStringExtra("link") ?: app.links.links.value.firstOrNull()?.id ?: return
        app.heard(link, unb64(intent.getStringExtra("sealed") ?: return))
    }
}
