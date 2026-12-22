package app.pastehop

import android.content.Context
import android.os.Build
import android.provider.Settings
import org.json.JSONObject
import java.io.IOException

fun phoneName(context: Context): String =
    Settings.Global.getString(context.contentResolver, Settings.Global.DEVICE_NAME)
        ?.takeIf { it.isNotBlank() }
        ?: Build.MODEL

/** Trades the one-time code from the QR for a token of this phone's own. Blocks, so not for the main thread. */
fun pair(context: Context, code: PairingCode): Pc {
    val (wire, host) = Wire.open(code.hosts, code.port, code.pin, via = null)
    return wire.use {
        it.send(JSONObject().put("t", "pair").put("code", code.code).put("name", phoneName(context)))
        val reply = it.receive()
        when (reply.getString("t")) {
            "paired" -> Pc(
                name = reply.getString("pc"),
                hosts = (listOf(host) + code.hosts).distinct(),
                port = code.port,
                pin = code.pin,
                device = reply.getString("device"),
                token = reply.getString("token"),
            )
            "denied" -> throw Denied()
            else -> throw IOException("Unexpected reply")
        }
    }
}
