package app.pastehop

import android.content.Context
import androidx.core.content.edit

/** What the PC's QR code says. */
data class PairingCode(val hosts: List<String>, val port: Int, val pin: String, val code: String) {
    companion object {
        private const val PREFIX = "pastehop://pair?"
        private val HOST = Regex("""\d{1,3}(\.\d{1,3}){3}""")

        /** Returns null for anything that is not a PasteHop code. */
        fun parse(text: String): PairingCode? {
            if (!text.startsWith(PREFIX)) return null
            val parts = text.removePrefix(PREFIX).split('&')
                .mapNotNull { part -> part.split('=', limit = 2).takeIf { it.size == 2 } }
                .associate { it[0] to it[1] }
            if (parts["v"] != "1") return null
            val hosts = parts["h"].orEmpty().split(',').filter(HOST::matches)
            val port = parts["p"]?.toIntOrNull()?.takeIf { it in 1..65535 } ?: return null
            val pin = parts["f"]?.takeIf { it.length == 43 } ?: return null
            val code = parts["c"]?.takeIf { it.isNotEmpty() } ?: return null
            return if (hosts.isEmpty()) null else PairingCode(hosts, port, pin, code)
        }
    }
}

/** The PC this phone is paired with. */
data class Pc(
    val name: String,
    val hosts: List<String>,
    val port: Int,
    /** SHA-256 of the PC's certificate. Nothing else is ever trusted. */
    val pin: String,
    val device: String,
    val token: String,
)

class PcStore(context: Context) {
    private val prefs = context.getSharedPreferences("pc", Context.MODE_PRIVATE)

    fun load(): Pc? {
        return Pc(
            name = prefs.getString("name", null) ?: return null,
            hosts = prefs.getString("hosts", null)?.split(',') ?: return null,
            port = prefs.getInt("port", 0),
            pin = prefs.getString("pin", null) ?: return null,
            device = prefs.getString("device", null) ?: return null,
            token = prefs.getString("token", null) ?: return null,
        )
    }

    fun save(pc: Pc) = prefs.edit {
        putString("name", pc.name)
        putString("hosts", pc.hosts.joinToString(","))
        putInt("port", pc.port)
        putString("pin", pc.pin)
        putString("device", pc.device)
        putString("token", pc.token)
    }

    fun clear() = prefs.edit { clear() }
}
