package app.pastehop

import android.net.Network
import org.json.JSONObject
import java.io.Closeable
import java.io.DataInputStream
import java.io.DataOutputStream
import java.io.IOException
import java.net.DatagramPacket
import java.net.DatagramSocket
import java.net.InetSocketAddress
import java.net.NetworkInterface
import java.net.Socket
import java.net.SocketTimeoutException
import java.security.MessageDigest
import java.security.cert.CertificateException
import java.security.cert.X509Certificate
import java.util.Base64
import javax.net.ssl.SSLContext
import javax.net.ssl.SSLSocket
import javax.net.ssl.X509TrustManager

/** One encrypted connection to the PC. See docs/PROTOCOL.md. */
class Wire private constructor(private val socket: SSLSocket) : Closeable {
    private val input = DataInputStream(socket.inputStream.buffered())
    private val output = DataOutputStream(socket.outputStream.buffered())

    fun send(message: JSONObject) {
        val body = message.toString().toByteArray()
        output.writeInt(body.size)
        output.write(body)
        output.flush()
    }

    fun receive(): JSONObject {
        val size = input.readInt()
        if (size !in 1..MAX_FRAME) throw IOException("Bad message size")
        val body = ByteArray(size)
        input.readFully(body)
        return JSONObject(String(body, Charsets.UTF_8))
    }

    /** The PC pings every 30 seconds, so a longer silence means it is gone. */
    fun expectPings() {
        socket.soTimeout = 80_000
    }

    override fun close() {
        runCatching { socket.close() }
    }

    companion object {
        /** 200 KB of text, every byte escaped at worst, still fits. */
        private const val MAX_FRAME = 2 * 1024 * 1024
        const val DISCOVERY_PORT = 47821

        /** Tries each address in turn. Goes through [via] when given, so a VPN is not in the way. */
        fun open(hosts: List<String>, port: Int, pin: String, via: Network?): Pair<Wire, String> {
            var problem: IOException? = null
            for (host in hosts) {
                for (network in listOf(via, null).distinct()) {
                    try {
                        return Wire(connect(host, port, pin, network)) to host
                    } catch (e: IOException) {
                        problem = e
                    }
                }
            }
            throw problem ?: IOException("No address to try")
        }

        private fun connect(host: String, port: Int, pin: String, network: Network?): SSLSocket {
            val plain = Socket()
            try {
                network?.bindSocket(plain)
                plain.tcpNoDelay = true
                plain.connect(InetSocketAddress(host, port), 1_500)
                plain.soTimeout = 8_000
                val tls = SSLContext.getInstance("TLS")
                tls.init(null, arrayOf(OnlyThisPc(pin)), null)
                val socket = tls.socketFactory.createSocket(plain, host, port, true) as SSLSocket
                socket.startHandshake()
                return socket
            } catch (e: IOException) {
                plain.close()
                throw e
            }
        }

        /** Asks the local network where the PC went. The answer is checked by the pin, not trusted. */
        fun find(pin: String): Pair<String, Int>? {
            val me = pin.take(16)
            val question = """{"find":"$me"}""".toByteArray()
            val targets = NetworkInterface.getNetworkInterfaces()?.toList().orEmpty()
                .filter { it.isUp && !it.isLoopback }
                .flatMap { it.interfaceAddresses }
                .mapNotNull { it.broadcast }
            if (targets.isEmpty()) return null
            return DatagramSocket().use { socket ->
                socket.broadcast = true
                socket.soTimeout = 1_200
                for (target in targets) {
                    runCatching {
                        socket.send(DatagramPacket(question, question.size, target, DISCOVERY_PORT))
                    }
                }
                val packet = DatagramPacket(ByteArray(256), 256)
                try {
                    socket.receive(packet)
                    val answer = JSONObject(String(packet.data, 0, packet.length))
                    if (answer.optString("found") != me) return null
                    packet.address.hostAddress!! to answer.getInt("port")
                } catch (_: SocketTimeoutException) {
                    null
                }
            }
        }
    }
}

/** Accepts the certificate from the QR code and nothing else, not even a public authority's. */
private class OnlyThisPc(private val pin: String) : X509TrustManager {
    override fun checkServerTrusted(chain: Array<out X509Certificate>, authType: String) {
        val digest = MessageDigest.getInstance("SHA-256").digest(chain[0].encoded)
        val expected = Base64.getUrlDecoder().decode(pin)
        if (!MessageDigest.isEqual(digest, expected)) {
            throw CertificateException("This is not the PC that was paired")
        }
    }

    override fun checkClientTrusted(chain: Array<out X509Certificate>, authType: String) =
        throw CertificateException("Not used")

    override fun getAcceptedIssuers(): Array<X509Certificate> = emptyArray()
}
