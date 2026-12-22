package app.pastehop

import android.Manifest
import android.annotation.SuppressLint
import android.content.ClipData
import android.content.ClipboardManager
import android.content.Intent
import android.os.Build
import android.os.Bundle
import android.os.PowerManager
import android.provider.Settings
import android.view.View
import android.widget.Toast
import androidx.activity.ComponentActivity
import androidx.activity.SystemBarStyle
import androidx.activity.enableEdgeToEdge
import androidx.activity.result.contract.ActivityResultContracts.RequestPermission
import androidx.core.net.toUri
import androidx.core.view.ViewCompat
import androidx.core.view.WindowInsetsCompat
import androidx.core.view.updatePadding
import app.pastehop.databinding.MainBinding
import com.journeyapps.barcodescanner.ScanContract
import com.journeyapps.barcodescanner.ScanOptions
import kotlin.concurrent.thread

class MainActivity : ComponentActivity() {
    private lateinit var ui: MainBinding
    private lateinit var store: PcStore
    private var pairing = false

    private val scan = registerForActivityResult(ScanContract()) { result ->
        result.contents?.let(::usePairingCode)
    }
    private val askNotifications = registerForActivityResult(RequestPermission()) {}

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        val bars = SystemBarStyle.dark(getColor(R.color.blue))
        enableEdgeToEdge(bars, bars)
        store = PcStore(this)
        ui = MainBinding.inflate(layoutInflater)
        setContentView(ui.root)
        ViewCompat.setOnApplyWindowInsetsListener(ui.root) { view, insets ->
            val safe = insets.getInsets(
                WindowInsetsCompat.Type.systemBars() or WindowInsetsCompat.Type.displayCutout(),
            )
            view.updatePadding(safe.left, safe.top, safe.right, safe.bottom)
            insets
        }
        ui.slip.background =
            SlipDrawable(getColor(R.color.slip), getColor(R.color.slip_fold), resources.displayMetrics.density)

        ui.scan.setOnClickListener {
            scan.launch(
                ScanOptions()
                    .setDesiredBarcodeFormats(ScanOptions.QR_CODE)
                    .setCaptureActivity(ScanActivity::class.java)
                    .setBeepEnabled(false)
                    // Slower per frame, but reads soft or tilted codes far more often.
                    .addExtra("TRY_HARDER", true),
            )
        }
        ui.slip.setOnClickListener { copyAgain() }
        ui.battery.setOnClickListener { askToKeepRunning() }
        ui.unpair.setOnClickListener {
            store.clear()
            LinkService.stop(this)
            Live.setText(null)
            render()
        }
        useDebugCode(intent)
    }

    override fun onNewIntent(intent: Intent) {
        super.onNewIntent(intent)
        useDebugCode(intent)
    }

    override fun onStart() {
        super.onStart()
        Live.watcher = ::render
        if (store.load() != null) LinkService.start(this)
        render()
    }

    override fun onStop() {
        Live.watcher = null
        super.onStop()
    }

    /** Lets a test pair the app without a camera. Release builds ignore it. */
    private fun useDebugCode(intent: Intent) {
        if (BuildConfig.DEBUG) intent.getStringExtra("pair")?.let(::usePairingCode)
    }

    private fun usePairingCode(text: String) {
        val code = PairingCode.parse(text)
        if (code == null) {
            showProblem(R.string.not_our_code)
            return
        }
        pairing = true
        ui.problem.visibility = View.GONE
        render()
        val app = applicationContext
        thread {
            val result = runCatching { pair(app, code) }
            runOnUiThread {
                pairing = false
                result.onSuccess { pc ->
                    LinkService.stop(this)
                    store.save(pc)
                    LinkService.start(this)
                    if (Build.VERSION.SDK_INT >= 33) {
                        askNotifications.launch(Manifest.permission.POST_NOTIFICATIONS)
                    }
                }.onFailure { problem ->
                    showProblem(if (problem is Denied) R.string.code_expired else R.string.cannot_reach)
                }
                render()
            }
        }
    }

    private fun showProblem(text: Int) {
        ui.problem.setText(text)
        ui.problem.visibility = View.VISIBLE
    }

    private fun render() {
        val pc = store.load()
        val paired = pc != null
        ui.title.text = when {
            pairing -> getString(R.string.pairing)
            pc == null -> getString(R.string.welcome)
            Live.link == Live.Link.CONNECTED -> getString(R.string.connected, pc.name)
            else -> getString(R.string.looking, pc.name)
        }
        ui.detail.setText(
            when {
                !paired -> R.string.welcome_detail
                Live.link == Live.Link.CONNECTED -> R.string.connected_detail
                else -> R.string.looking_detail
            },
        )
        ui.scan.visibility = if (paired) View.GONE else View.VISIBLE
        ui.scan.isEnabled = !pairing
        if (paired) ui.problem.visibility = View.GONE

        val text = Live.lastText
        ui.slip.visibility = if (paired) View.VISIBLE else View.GONE
        ui.slip.isClickable = text != null
        ui.slipText.text = text ?: getString(R.string.slip_empty)
        ui.slipHint.visibility = if (text != null) View.VISIBLE else View.GONE

        ui.unpair.visibility = if (paired) View.VISIBLE else View.GONE
        val unrestricted =
            getSystemService(PowerManager::class.java).isIgnoringBatteryOptimizations(packageName)
        ui.battery.visibility = if (paired && !unrestricted) View.VISIBLE else View.GONE
    }

    private fun copyAgain() {
        val text = Live.lastText ?: return
        getSystemService(ClipboardManager::class.java)
            .setPrimaryClip(ClipData.newPlainText(getString(R.string.app_name), text))
        // Newer Android shows its own confirmation.
        if (Build.VERSION.SDK_INT < 33) {
            Toast.makeText(this, R.string.copied, Toast.LENGTH_SHORT).show()
        }
    }

    // The app exists to hold one connection open, which is a listed reason to ask.
    @SuppressLint("BatteryLife")
    private fun askToKeepRunning() {
        startActivity(
            Intent(Settings.ACTION_REQUEST_IGNORE_BATTERY_OPTIMIZATIONS, "package:$packageName".toUri()),
        )
    }
}
