package app.pastehop

import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.app.Service
import android.content.BroadcastReceiver
import android.content.ClipData
import android.content.ClipboardManager
import android.content.Context
import android.content.Intent
import android.content.IntentFilter
import android.content.pm.ServiceInfo
import android.net.ConnectivityManager
import android.net.Network
import android.net.NetworkCapabilities
import android.net.NetworkRequest
import android.os.Build
import android.os.IBinder
import android.os.VibrationEffect
import android.os.Vibrator
import android.text.format.DateFormat
import org.json.JSONException
import org.json.JSONObject
import java.io.IOException
import java.util.Date
import java.util.concurrent.Semaphore
import java.util.concurrent.TimeUnit
import kotlin.concurrent.thread

/** Stays connected to the PC and puts the text it sends on the clipboard. */
class LinkService : Service() {
    private lateinit var store: PcStore
    private val nudge = Semaphore(0)

    @Volatile private var running = true
    @Volatile private var wire: Wire? = null
    @Volatile private var wifi: Network? = null

    private val wifiWatcher = object : ConnectivityManager.NetworkCallback() {
        override fun onAvailable(network: Network) {
            wifi = network
            retryNow()
        }

        override fun onLost(network: Network) {
            if (wifi == network) {
                wifi = null
                wire?.close()
            }
        }
    }

    private val screenWatcher = object : BroadcastReceiver() {
        override fun onReceive(context: Context, intent: Intent) = retryNow()
    }

    override fun onBind(intent: Intent?): IBinder? = null

    override fun onCreate() {
        super.onCreate()
        store = PcStore(this)
        getSystemService(NotificationManager::class.java).createNotificationChannel(
            NotificationChannel(CHANNEL, getString(R.string.channel), NotificationManager.IMPORTANCE_LOW)
                .apply { setShowBadge(false) },
        )
        goForeground(getString(R.string.looking, store.load()?.name ?: "PC"))

        val request = NetworkRequest.Builder()
            .addTransportType(NetworkCapabilities.TRANSPORT_WIFI)
            .build()
        getSystemService(ConnectivityManager::class.java).registerNetworkCallback(request, wifiWatcher)
        registerReceiver(screenWatcher, IntentFilter(Intent.ACTION_SCREEN_ON))
        thread(name = "pastehop-link") { stayConnected() }
    }

    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        retryNow()
        return START_STICKY
    }

    override fun onDestroy() {
        running = false
        wire?.close()
        nudge.release()
        getSystemService(ConnectivityManager::class.java).unregisterNetworkCallback(wifiWatcher)
        unregisterReceiver(screenWatcher)
        Live.setLink(Live.Link.OFF)
        super.onDestroy()
    }

    private fun retryNow() {
        if (nudge.availablePermits() == 0) nudge.release()
    }

    private fun stayConnected() {
        var pause = FIRST_PAUSE
        while (running) {
            val pc = store.load() ?: break
            Live.setLink(Live.Link.LOOKING)
            notify(getString(R.string.looking, pc.name))
            try {
                connect(pc).use { live ->
                    wire = live
                    pause = FIRST_PAUSE
                    // Closing down may have raced with connecting.
                    if (running) converse(live)
                }
            } catch (_: Denied) {
                // Removed on the PC. Only pairing again can help.
                store.clear()
                break
            } catch (_: IOException) {
                // Asleep, out of range or restarting. Try again below.
            } catch (_: JSONException) {
                // Not something we understand. Start over with a fresh connection.
            } finally {
                wire = null
            }
            if (!running) return
            Live.setLink(Live.Link.LOOKING)
            // Waking the screen or joining Wi-Fi cuts the wait short.
            if (nudge.tryAcquire(pause, TimeUnit.SECONDS)) {
                pause = FIRST_PAUSE
                nudge.drainPermits()
            } else {
                pause = (pause * 2).coerceAtMost(LONGEST_PAUSE)
            }
        }
        stopSelf()
    }

    private fun connect(pc: Pc): Wire {
        val (live, host) = try {
            Wire.open(pc.hosts, pc.port, pc.pin, wifi)
        } catch (e: IOException) {
            val (host, port) = Wire.find(pc.pin) ?: throw e
            store.save(pc.copy(hosts = (listOf(host) + pc.hosts).distinct().take(6), port = port))
            Wire.open(listOf(host), port, pc.pin, wifi)
        }
        try {
            live.send(
                JSONObject().put("t", "hello").put("device", pc.device).put("token", pc.token)
                    .put("name", phoneName(this)),
            )
            val reply = live.receive()
            when (reply.getString("t")) {
                "welcome" -> Unit
                "denied" -> throw Denied()
                else -> throw IOException("Unexpected reply")
            }
            // Next time, start with the address that worked.
            store.load()?.takeIf { it.device == pc.device }?.let { saved ->
                val hosts = (listOf(host) + saved.hosts).distinct()
                store.save(saved.copy(name = reply.getString("pc"), hosts = hosts))
            }
            return live
        } catch (e: Exception) {
            live.close()
            throw e
        }
    }

    private fun converse(live: Wire) {
        live.expectPings()
        Live.setLink(Live.Link.CONNECTED)
        notify(getString(R.string.connected, store.load()?.name ?: "PC"))
        while (running) {
            val message = live.receive()
            when (message.getString("t")) {
                "ping" -> live.send(JSONObject().put("t", "pong"))
                "clip" -> {
                    val ok = copy(message.getString("text"))
                    live.send(JSONObject().put("t", "ack").put("id", message.getLong("id")).put("ok", ok))
                }
            }
        }
    }

    private fun copy(text: String): Boolean {
        try {
            getSystemService(ClipboardManager::class.java)
                .setPrimaryClip(ClipData.newPlainText(getString(R.string.app_name), text))
        } catch (_: RuntimeException) {
            return false
        }
        Live.setText(text)
        val time = DateFormat.getTimeFormat(this).format(Date())
        notify(getString(R.string.ready, time))
        getSystemService(Vibrator::class.java)
            ?.vibrate(VibrationEffect.createOneShot(30, VibrationEffect.DEFAULT_AMPLITUDE))
        return true
    }

    private fun notification(text: String): Notification {
        val open = PendingIntent.getActivity(
            this, 0, Intent(this, MainActivity::class.java), PendingIntent.FLAG_IMMUTABLE,
        )
        return Notification.Builder(this, CHANNEL)
            .setSmallIcon(R.drawable.ic_slip)
            .setColor(getColor(R.color.blue))
            .setContentTitle(text)
            .setContentIntent(open)
            .setOngoing(true)
            .setShowWhen(false)
            .build()
    }

    private fun notify(text: String) {
        if (running) getSystemService(NotificationManager::class.java).notify(NOTE, notification(text))
    }

    private fun goForeground(text: String) {
        if (Build.VERSION.SDK_INT >= 29) {
            startForeground(NOTE, notification(text), ServiceInfo.FOREGROUND_SERVICE_TYPE_CONNECTED_DEVICE)
        } else {
            startForeground(NOTE, notification(text))
        }
    }

    companion object {
        private const val CHANNEL = "link"
        private const val NOTE = 1
        private const val FIRST_PAUSE = 2L
        private const val LONGEST_PAUSE = 60L

        fun start(context: Context) {
            context.startForegroundService(Intent(context, LinkService::class.java))
        }

        fun stop(context: Context) {
            context.stopService(Intent(context, LinkService::class.java))
        }
    }
}

/** The PC does not know this phone, or the pairing code was wrong or already used. */
class Denied : Exception()
