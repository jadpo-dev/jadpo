package dev.jadpo.app

import com.sun.net.httpserver.HttpExchange
import com.sun.net.httpserver.HttpServer
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import org.json.JSONObject
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Test
import java.net.InetSocketAddress

private class InMemory : Keeps {
    override var token: String? = null
    override var cookies: Map<String, Pair<String, Long>> = emptyMap()
    override var waiting: String? = null
    override var signingIn: String? = null
}

/** What the site was sent. */
private class Got(val method: String, val at: String, val body: String, exchange: HttpExchange) {
    val headers: Map<String, String> = exchange.requestHeaders.entries.associate { it.key.lowercase() to it.value.joinToString() }
}

/** The pages against a small site on this machine, everything on one thread. */
class PagesTest {
    private lateinit var server: HttpServer
    private val keeps = InMemory()
    private val got = mutableListOf<Got>()
    private var answer: (Got) -> Pair<Int, String> = { 200 to """{"title":"${it.at}","parts":[]}""" }
    private var cookie: String? = null
    private var marked = false
    private lateinit var pages: Pages
    private lateinit var site: Site

    @Before
    fun start() {
        server = HttpServer.create(InetSocketAddress("localhost", 0), 0)
        serve()
        site = Site("http://localhost:${server.address.port}", keeps) { "en-GB" }
        pages = Pages(site, keeps, "/", CoroutineScope(SupervisorJob() + Dispatchers.Unconfined), Dispatchers.Unconfined)
    }

    private fun serve() {
        server.createContext("/") { exchange ->
            val one = Got(
                exchange.requestMethod,
                exchange.requestURI.toString(),
                String(exchange.requestBody.readBytes()),
                exchange,
            )
            got.add(one)
            val (status, body) = answer(one)
            val bytes = body.toByteArray()
            exchange.responseHeaders.add("Content-Type", "application/vnd.jadpo.page+json")
            if (marked) exchange.responseHeaders.add("jadpo-page", "a1")
            cookie?.let { exchange.responseHeaders.add("Set-Cookie", it) }
            exchange.sendResponseHeaders(status, bytes.size.toLong())
            exchange.responseBody.use { it.write(bytes) }
        }
        server.start()
    }

    @After
    fun stop() = server.stop(0)

    private fun open() = pages.open.map { it.at }

    @Test
    fun aPageIsAskedForAsAnApp() {
        keeps.token = "t"
        pages.begin()
        val asked = got.single()
        assertEquals(ACCEPT, asked.headers["accept"])
        assertEquals("en-GB", asked.headers["accept-language"])
        assertEquals("Bearer t", asked.headers["authorization"])
        assertNull(asked.headers["origin"])
        assertEquals("/", pages.top!!.page!!.text("title"))
    }

    @Test
    fun theTokenGoesToNoOtherSite() {
        keeps.token = "t"
        val other = HttpServer.create(InetSocketAddress("localhost", 0), 0)
        var asked = 0
        other.createContext("/") { exchange ->
            asked++
            exchange.sendResponseHeaders(200, -1)
            exchange.close()
        }
        other.start()
        // Not even a picture is fetched over plain HTTP from somewhere else.
        assertNull(site.picture("http://localhost:${other.address.port}/a.png"))
        other.stop(0)
        assertEquals(0, asked)
    }

    @Test
    fun aLinkOpensThePageOverWhatIsOpen() {
        pages.begin()
        pages.open("/shirt")
        pages.top!!.answers[answerAt("buy", "size")] = listOf("size" to "m")
        pages.arrive("/orders/7?paid=1#top")
        assertEquals(listOf("/", "/shirt", "/orders/7?paid=1"), open())
        pages.back()
        assertEquals(listOf("size" to "m"), pages.top!!.answers[answerAt("buy", "size")])
    }

    @Test
    fun comingBackFromPayingReadsTheOrderThatIsOpen() {
        pages.begin()
        pages.open("/orders/7")
        pages.arrive("/orders/7?paid=1")
        assertEquals(listOf("/", "/orders/7?paid=1"), open())
        assertEquals("/orders/7?paid=1", got.last().at)
    }

    private val begin = JSONObject("""{"words":"Begin","keeps_offline":true,"sends":[{"name":"_press","value":"begin"},{"name":"_key","value":"k1"}]}""")

    /** Presses `begin` on the job's page with the site out of reach. */
    private fun pressedOffline(): Int {
        keeps.token = "t"
        pages.begin()
        pages.open("/jobs/7")
        val port = server.address.port
        server.stop(0)
        pages.send(pages.top!!, placeOf(begin.sends()), begin.sends(), button = begin)
        return port
    }

    private fun back(port: Int) {
        server = HttpServer.create(InetSocketAddress("localhost", port), 0)
        serve()
        got.clear()
    }

    @Test
    fun aPressTheConnectionLostIsSentOnceItIsBack() {
        val port = pressedOffline()
        assertNull(pages.top!!.trouble)
        assertTrue(pages.waiting.holds("/jobs/7?a=b", placeOf(begin.sends())))
        // Pressed again, and tried again, it waits once.
        pages.send(pages.top!!, placeOf(begin.sends()), begin.sends(), button = begin)
        pages.flush()
        assertEquals(1, pages.waiting.all.size)
        back(port)
        answer = { if (it.method == "POST") 200 to """{"goes_to":"/jobs/7","done":"Begun"}""" else 200 to """{"title":"${it.at}","parts":[]}""" }
        // The app was closed meanwhile.
        val again = Waiting(site, keeps, Dispatchers.Unconfined)
        pages = Pages(site, keeps, "/", CoroutineScope(SupervisorJob() + Dispatchers.Unconfined), Dispatchers.Unconfined, again)
        pages.begin()
        val sent = got.single { it.method == "POST" }
        assertEquals("/jobs/7" to "_press=begin&_key=k1", sent.at to sent.body)
        assertEquals("Begun", pages.done)
        assertEquals(0, again.all.size)
        assertNull(keeps.waiting)
    }

    @Test
    fun aRefusalOfWhatWaitedIsSaid() {
        val port = pressedOffline()
        back(port)
        answer = { if (it.method == "POST") 409 to """{"title":"Job","refused":"Too late","parts":[]}""" else 200 to """{"title":"${it.at}","parts":[]}""" }
        pages.flush()
        assertEquals("Too late", pages.top!!.page!!.text("refused"))
        pages.waiting.keep("/jobs/7", "begin", listOf("_press" to "begin", "_key" to "k2"))
        // Sent with the app closed, it is said when that is next open.
        pages.waiting.heard = null
        pages.flush()
        assertEquals(0, pages.waiting.all.size)
        pages = Pages(site, keeps, "/", CoroutineScope(SupervisorJob() + Dispatchers.Unconfined), Dispatchers.Unconfined)
        pages.begin()
        assertEquals("Too late", pages.done)
        assertNull(keeps.waiting)
    }

    @Test
    fun whatWaitsIsNobodyElses() {
        val port = pressedOffline()
        back(port)
        answer = {
            if (it.headers["authorization"] != null) 401 to """{"sign_in":"/sign-in"}"""
            else 200 to """{"title":"${it.at}","parts":[]}"""
        }
        pages.home()
        assertEquals(0, pages.waiting.all.size)
        assertTrue(pages.waiting.missed)
        assertEquals(0, got.count { it.method == "POST" && it.headers["authorization"] == null })
    }

    @Test
    fun whatHasWaitedTooLongIsLetGo() {
        var now = 0L
        val waiting = Waiting(site, keeps, Dispatchers.Unconfined, { now })
        waiting.keep("/jobs/7", "begin", begin.sends())
        now = 21L * 60 * 60 * 1000
        pages = Pages(site, keeps, "/", CoroutineScope(SupervisorJob() + Dispatchers.Unconfined), Dispatchers.Unconfined, waiting)
        pages.begin()
        assertEquals(0, got.count { it.method == "POST" })
        assertTrue(waiting.missed)
    }

    @Test
    fun aComponentsCallIsSentAsWhoeverIsSignedIn() {
        keeps.token = "t"
        pages.begin()
        pages.open("/board?q=a")
        answer = { 409 to """{"error":{"code":"pile_closed","message":"Closed."}}""" }
        val said = mutableListOf<JSONObject?>()
        marked = true
        pages.call(pages.top!!, "move", """{"pile_id":"p"}""", "k1", said::add)
        assertEquals("/board?q=a" to "_call=move&_sent=%7B%22pile_id%22%3A%22p%22%7D&_key=k1", got.last().at to got.last().body)
        assertEquals("Bearer t", got.last().headers["authorization"])
        assertEquals(409, said.single()!!.getInt("status"))
        assertEquals("Closed.", said.single()!!.held("json")!!.held("error")!!.text("message"))
        // Something between here and the site answered in its place.
        marked = false
        pages.call(pages.top!!, "move", "{}", "k2", said::add)
        assertNull(said.last())
    }

    @Test
    fun aRedirectIsNotFollowed() {
        answer = { 303 to "" }
        pages.begin()
        assertEquals(1, got.size)
        assertEquals(Trouble.NO_ANSWER, pages.top!!.trouble)
    }

    @Test
    fun someoneSignsInAndIsTakenBack() {
        answer = {
            when {
                it.method == "POST" -> 200 to """{"token":"new","goes_to":"/orders"}"""
                it.at.startsWith("/sign-in") -> 200 to """{"title":"Sign in","parts":[{"kind":"form","asks":[]}]}"""
                it.at == "/orders" && it.headers["authorization"] == null -> 401 to """{"sign_in":"/sign-in?return_to=%2Forders"}"""
                else -> 200 to """{"title":"${it.at}","parts":[]}"""
            }
        }
        pages.begin()
        pages.open("/orders")
        assertEquals(listOf("/", "/sign-in?return_to=%2Forders"), open())
        pages.send(pages.top!!, "form", listOf("code" to "123456"))
        assertEquals("new", keeps.token)
        assertEquals(listOf("/", "/orders"), open())
        assertEquals("/orders", pages.top!!.page!!.text("title"))
    }

    @Test
    fun anEndedTokenIsForgottenAndThePageReadWithoutIt() {
        keeps.token = "old"
        answer = {
            if (it.headers["authorization"] != null) 401 to """{"sign_in":"/sign-in"}"""
            else 200 to """{"title":"Shop","parts":[]}"""
        }
        pages.begin()
        assertNull(keeps.token)
        assertEquals("Shop", pages.top!!.page!!.text("title"))
        assertEquals(listOf("/"), open())
    }

    @Test
    fun whatWasTypedIsThereAfterSigningIn() {
        pages.begin()
        pages.open("/shirt")
        val shirt = pages.top!!
        shirt.answers[answerAt("buy", "size")] = listOf("size" to "m")
        val before = answer
        answer = { if (it.method == "POST") 401 to """{"sign_in":"/sign-in"}""" else before(it) }
        pages.send(shirt, "buy", listOf("size" to "m"))
        assertEquals(listOf("/", "/shirt", "/sign-in"), open())
        answer = { if (it.method == "POST") 200 to """{"token":"t","goes_to":"/shirt"}""" else before(it) }
        pages.send(pages.top!!, "form", emptyList())
        assertEquals(listOf("/", "/shirt"), open())
        assertEquals(listOf("size" to "m"), shirt.answers[answerAt("buy", "size")])
    }

    @Test
    fun signingOutLeavesNothingOpen() {
        keeps.token = "t"
        pages.begin()
        pages.open("/orders")
        val before = answer
        answer = { if (it.method == "POST") 200 to """{"goes_to":"/","signed_out":true,"done":"Signed out"}""" else before(it) }
        pages.send(pages.top!!, "site", emptyList(), to = "/_jadpo/press")
        assertEquals("/_jadpo/press", got.first { it.method == "POST" }.at)
        assertNull(keeps.token)
        assertEquals(listOf("/"), open())
        assertEquals("Signed out", pages.done)
    }

    @Test
    fun aFormIsGoneOnceItIsSentAndAPageStays() {
        val before = answer
        answer = {
            when {
                it.method == "POST" -> 200 to """{"goes_to":"/orders/1"}"""
                it.at == "/checkout" -> 200 to """{"title":"Checkout","parts":[{"kind":"form"}]}"""
                else -> before(it)
            }
        }
        pages.begin()
        pages.open("/checkout")
        pages.send(pages.top!!, "form", emptyList())
        assertEquals(listOf("/", "/orders/1"), open())
        answer = { if (it.method == "POST") 200 to """{"goes_to":"/basket"}""" else before(it) }
        pages.send(pages.top!!, "add", emptyList())
        assertEquals(listOf("/", "/orders/1", "/basket"), open())
        pages.back()
        assertEquals(listOf("/", "/orders/1"), open())
    }

    @Test
    fun aRefusalIsDrawnAndALostPressKeepsWhatWasTyped() {
        pages.begin()
        val entry = pages.top!!
        entry.answers[answerAt("a", "note")] = listOf("note" to "x")
        server.stop(0)
        pages.send(entry, "a", listOf("note" to "x"))
        assertEquals(Trouble.NO_CONNECTION, entry.trouble)
        assertNull(entry.busy)
        assertTrue(entry.answers.isNotEmpty())
        assertEquals("/", entry.page!!.text("title"))
    }

    @Test
    fun whyItWasRefusedOutlastsAReadNobodyAskedFor() {
        pages.begin()
        val entry = pages.top!!
        answer = { if (it.method == "POST") 409 to """{"title":"Job","refused":"Too late","parts":[]}""" else 200 to """{"title":"Job","parts":[]}""" }
        pages.send(entry, "begin", listOf("_press" to "begin"))
        pages.read(entry, quiet = true)
        assertEquals("Too late", entry.page!!.text("refused"))
        pages.read(entry)
        assertNull(entry.page!!.text("refused"))
    }

    private fun goesToGoogle() {
        answer = {
            when {
                it.at == "/orders" && it.headers["authorization"] == null -> 401 to """{"sign_in":"/sign-in?return_to=%2Forders"}"""
                it.method == "GET" -> 200 to """{"title":"${it.at}","parts":[]}"""
                "code=" in it.body -> 200 to """{"token":"new","goes_to":"/orders"}"""
                "error=" in it.body -> 403 to """{"title":"Sign in","refused":"Try again","parts":[]}"""
                else -> 200 to
                    """{"leaves_for":"https://google.test/","comes_back":{"to":"/sign-in","sends":[{"name":"binding","value":"b"}]}}"""
            }
        }
        pages.begin()
        pages.open("/orders")
        pages.send(pages.top!!, "with", listOf("with" to "0"))
        assertEquals("https://google.test/", pages.leaves)
    }

    @Test
    fun aProviderLeadsBackSignedIn() {
        goesToGoogle()
        pages.signedIn("state=app-1&code=a%2Fb&binding=x&with=9")
        assertEquals("binding=b&state=app-1&code=a%2Fb", got.last { it.method == "POST" }.body)
        assertEquals("new", keeps.token)
        assertNull(keeps.signingIn)
        assertEquals(listOf("/", "/orders"), open())
        // Led back to again, such as from the browser's history, it does nothing.
        val before = got.size
        pages.signedIn("state=app-1&code=a%2Fb")
        assertEquals(before, got.size)
    }

    @Test
    fun aProviderLeadsBackToAnAppThePhoneHadPutAway() {
        goesToGoogle()
        pages = Pages(site, keeps, "/", CoroutineScope(SupervisorJob() + Dispatchers.Unconfined), Dispatchers.Unconfined)
        pages.signedIn("state=app-1&code=a")
        pages.begin()
        assertEquals("new", keeps.token)
        assertEquals("/orders", pages.top!!.at)
    }

    @Test
    fun aProviderThatRefusedSaysSo() {
        goesToGoogle()
        pages.signedIn("state=app-1&error=access_denied")
        assertNull(keeps.token)
        assertEquals("Try again", pages.top!!.page!!.text("refused"))
        assertEquals(listOf("/", "/sign-in?return_to=%2Forders"), open())
    }

    private fun asksForPasskey() {
        answer = {
            when {
                it.at == "/orders" && it.headers["authorization"] == null -> 401 to """{"sign_in":"/sign-in?return_to=%2Forders"}"""
                it.method == "GET" -> 200 to """{"title":"${it.at}","parts":[]}"""
                "credential=" in it.body -> 200 to """{"token":"new","goes_to":"/orders"}"""
                "error=" in it.body -> 401 to """{"title":"Sign in","refused":"Try another","parts":[]}"""
                else -> 200 to
                    """{"asks_passkey":{"rpId":"shop.test"},"comes_back":{"to":"/sign-in","sends":[{"name":"binding","value":"b"}]}}"""
            }
        }
        pages.begin()
        pages.open("/orders")
        pages.send(pages.top!!, "with", listOf("with" to "passkey"))
        assertEquals("""{"rpId":"shop.test"}""", pages.asksPasskey)
    }

    @Test
    fun aPasskeySignsSomeoneIn() {
        asksForPasskey()
        pages.withPasskey("""{"id":"a"}""")
        assertEquals("binding=b&credential=%7B%22id%22%3A%22a%22%7D", got.last { it.method == "POST" }.body)
        assertEquals("new", keeps.token)
        assertEquals(listOf("/", "/orders"), open())
    }

    @Test
    fun aPhoneWithNoPasskeySaysSo() {
        asksForPasskey()
        pages.withPasskey(null)
        assertNull(keeps.token)
        assertEquals("Try another", pages.top!!.page!!.text("refused"))
    }

    @Test
    fun aRefusedDialogIsOpenAgain() {
        pages.begin()
        answer = {
            422 to """{"title":"Order","parts":[{"kind":"buttons","buttons":[
                {"press":"placed.cancel","sends":[{"name":"_press","value":"placed.cancel"},{"name":"_key","value":"2"}],
                 "dialog":{"title":"Cancel?","open":true,"refused":true}}]}]}"""
        }
        val entry = pages.top!!
        pages.send(entry, placeOf(listOf("_press" to "placed.cancel", "_key" to "1")), emptyList())
        assertEquals(placeOf(listOf("_press" to "placed.cancel", "_key" to "1")), entry.asking)
    }

    @Test
    fun aBasketsCookieIsKeptAndSentBack() {
        cookie = "basket=abc; Path=/; Max-Age=3600; HttpOnly; Secure"
        pages.begin()
        cookie = null
        pages.open("/basket")
        assertEquals("basket=abc", got.last().headers["cookie"])
        cookie = "basket=; Path=/; Max-Age=0"
        pages.open("/other")
        cookie = null
        pages.open("/last")
        assertNull(got.last().headers["cookie"])
    }

    @Test
    fun aFileGoesAsABrowserSendsOne() {
        pages.begin()
        val file = Chosen("my \"cat\".png", "image/png", 3) { "abc".byteInputStream() }
        pages.send(pages.top!!, "a", listOf("note" to "hi"), mapOf("photo" to file))
        val sent = got.last { it.method == "POST" }
        val edge = sent.headers["content-type"]!!.substringAfter("boundary=")
        assertEquals(
            "--$edge\r\nContent-Disposition: form-data; name=\"note\"\r\n\r\nhi\r\n" +
                "--$edge\r\nContent-Disposition: form-data; name=\"photo\"; filename=\"my %22cat%22.png\"\r\n" +
                "Content-Type: image/png\r\n\r\nabc\r\n--$edge--\r\n",
            sent.body,
        )
    }

    @Test
    fun thePlaceSomeoneWasAtIsKept() {
        pages.begin()
        pages.open("/shirt?colour=blue")
        pages.top!!.answers["a size"] = listOf("size" to "m")
        val kept = pages.kept()
        val again = Pages(site, keeps, "/", CoroutineScope(Dispatchers.Unconfined), Dispatchers.Unconfined)
        again.again(kept)
        again.begin()
        assertEquals(listOf("/", "/shirt?colour=blue"), again.open.map { it.at })
        assertEquals(listOf("size" to "m"), again.top!!.answers["a size"])
        assertEquals("/shirt?colour=blue", again.top!!.page!!.text("title"))
        again.back()
        assertEquals("/", again.top!!.page!!.text("title"))
    }

    @Test
    fun anotherSiteOpensOutside() {
        pages.begin()
        pages.open("https://pay.example/1")
        assertEquals("https://pay.example/1", pages.leaves)
        pages.leaves = null
        pages.open("javascript:alert(1)")
        assertNull(pages.leaves)
        assertFalse(open().any { it.startsWith("j") })
    }
}
