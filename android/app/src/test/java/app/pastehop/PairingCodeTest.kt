package app.pastehop

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

class PairingCodeTest {
    private val pin = "a".repeat(43)

    @Test fun readsACodeFromThePc() {
        val code = PairingCode.parse("pastehop://pair?v=1&h=192.168.1.5,10.0.0.2&p=47821&f=$pin&c=abc-_1")
        assertEquals(PairingCode(listOf("192.168.1.5", "10.0.0.2"), 47821, pin, "abc-_1"), code)
    }

    @Test fun refusesAnythingElse() {
        val bad = listOf(
            "https://example.com",
            "pastehop://pair?",
            "pastehop://pair?v=2&h=192.168.1.5&p=47821&f=$pin&c=x",
            "pastehop://pair?v=1&h=evil.example.com&p=47821&f=$pin&c=x",
            "pastehop://pair?v=1&h=192.168.1.5&p=99999&f=$pin&c=x",
            "pastehop://pair?v=1&h=192.168.1.5&p=47821&f=short&c=x",
            "pastehop://pair?v=1&h=192.168.1.5&p=47821&f=$pin",
        )
        bad.forEach { assertNull(it, PairingCode.parse(it)) }
    }
}
