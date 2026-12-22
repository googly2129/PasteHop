package app.pastehop

import android.os.Handler
import android.os.Looper

/** What the screen shows. Kept in memory only: received text is never saved. */
object Live {
    enum class Link { OFF, LOOKING, CONNECTED }

    @Volatile var link = Link.OFF
        private set

    @Volatile var lastText: String? = null
        private set

    private val main = Handler(Looper.getMainLooper())

    /** Set by the screen while it is visible. */
    var watcher: (() -> Unit)? = null

    fun setLink(value: Link) {
        link = value
        changed()
    }

    fun setText(value: String?) {
        lastText = value
        changed()
    }

    private fun changed() {
        main.post { watcher?.invoke() }
    }
}
