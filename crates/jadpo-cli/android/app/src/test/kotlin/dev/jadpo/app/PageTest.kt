package dev.jadpo.app

import org.json.JSONObject
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

private const val TYPE = "application/vnd.jadpo.page+json"

class PageTest {
    private fun question(text: String) = JSONObject(text)

    @Test
    fun aQuestionNobodyAnsweredIsSentAsItCame() {
        val cases = mapOf(
            """{"kind":"text","name":"note","value":"hi"}""" to listOf("note" to "hi"),
            """{"kind":"text","name":"note"}""" to listOf("note" to ""),
            """{"kind":"none","name":"size","none":"None left"}""" to emptyList(),
            """{"kind":"one","name":"size","choices":[
                {"sends":[{"name":"size","value":"s"}]},
                {"sends":[{"name":"size","value":"m"}],"picked":true}]}""" to listOf("size" to "m"),
            """{"kind":"one","name":"size","choices":[{"sends":[{"name":"size","value":"s"}]}]}""" to emptyList(),
            """{"kind":"switch","name":"gift","choices":[
                {"sends":[{"name":"gift","value":"yes"}],"picked":false},
                {"sends":[{"name":"gift","value":"no"}],"picked":true}]}""" to listOf("gift" to "no"),
            """{"kind":"dates","name":"stay","days":[
                {"name":"stay.from","value":"2027-01-02"},{"name":"stay.to"}]}""" to
                listOf("stay.from" to "2027-01-02", "stay.to" to ""),
            """{"kind":"basket","name":"lines","lines":[
                {"title":"Tea","count":{"name":"lines.a","value":"2"}}],"to_add":[{"title":"Mug"}]}""" to
                listOf("lines.a" to "2"),
            """{"kind":"file","name":"photo"}""" to emptyList(),
            """{"kind":"file","name":"photo","waiting":{"sends":[{"name":"photo","value":"sealed"}]}}""" to
                listOf("photo" to "sealed"),
        )
        for ((asked, sent) in cases) assertEquals(asked, sent, question(asked).asCame())
    }

    @Test
    fun anAnswerTakesThePlaceOfWhatItCameWith() {
        val asks = listOf(
            question("""{"kind":"text","name":"note","value":"before"}"""),
            question("""{"kind":"text","name":"name","value":"Jo"}"""),
        )
        val sends = listOf("_press" to "placed.pay", "note" to "older", "_key" to "k")
        val answers = mapOf(answerAt("a", "note") to listOf("note" to "now"), answerAt("b", "name") to listOf("name" to "no"))
        assertEquals(
            listOf("_press" to "placed.pay", "_key" to "k", "note" to "now", "name" to "Jo", "_go" to "next"),
            everything(sends, asks, "a", answers, listOf("_go" to "next")),
        )
    }

    @Test
    fun aFormIsSentAsABrowserSendsIt() {
        assertEquals("a=1&b=x+y%26z&c=%C3%A9%0D%0An", encoded(listOf("a" to "1", "b" to "x y&z", "c" to "é\nn")))
    }

    @Test
    fun aSearchIsInTheAddress() {
        assertEquals("/shop?q=red+shoes", searched("/shop?q=old&page=2#top", listOf("q" to "red shoes", "size" to "")))
        assertEquals("/shop", searched("/shop?q=old", listOf("q" to "")))
        assertEquals("/shirt?colour=blue&size=m", choosing("/shirt?size=s&colour=blue", "size", "m"))
    }

    @Test
    fun onlyAnAddressOfTheSiteIsHere() {
        for (to in listOf("/", "/orders?a=b")) assertTrue(to, isHere(to))
        for (to in listOf("", "orders", "//other.example", "/\\other.example", "https://other.example", "/a\nb")) {
            assertFalse(to, isHere(to))
        }
    }

    @Test
    fun whatTheSiteAnsweredIsReadForWhatItIs() {
        fun answered(status: Int, body: String, type: String? = TYPE) = answerOf(status, type, body)
        assertTrue((answered(200, """{"title":"Shop"}""") as Answer.Shown).well)
        assertFalse((answered(404, """{"title":"Not found"}""") as Answer.Shown).well)
        assertEquals(Answer.SignIn("/sign-in"), answered(401, """{"version":1,"title":"Sign in","sign_in":"/sign-in"}"""))
        assertEquals(
            Answer.Onward("/orders/1", null, "Placed", false, null),
            answered(200, """{"goes_to":"/orders/1","done":"Placed"}"""),
        )
        assertEquals(
            Answer.Onward(null, "https://pay.example/1", null, false, null),
            answered(200, """{"leaves_for":"https://pay.example/1"}"""),
        )
        assertEquals(Answer.Onward("/", null, null, true, null), answered(200, """{"goes_to":"/","signed_out":true}"""))
        assertEquals(Answer.Failed(Trouble.TOO_OLD), answered(406, "{}"))
        assertEquals(Answer.Failed(Trouble.NO_ANSWER), answered(200, "<html>", "text/html"))
        assertEquals(Answer.Failed(Trouble.NO_ANSWER), answered(502, "not json"))
        // Another site is never taken for a page of this one, nor a script for a site.
        assertEquals(Answer.Onward(null, null, null, false, null), answered(200, """{"goes_to":"//other.example"}"""))
        assertEquals(Answer.Onward(null, null, null, false, null), answered(200, """{"leaves_for":"intent://x"}"""))
        assertEquals(Answer.Failed(Trouble.NO_ANSWER), answered(401, """{"sign_in":"https://other.example"}"""))
    }

    @Test
    fun aButtonShowsItsResultAtOnce() {
        val button = """{"press":"on.stop","at_once":true,"sends":[{"name":"id","value":"1"}]}"""
        val page = JSONObject(
            """{"title":"Lights","parts":[{"kind":"rows","rows":[
                {"title":"Hall","buttons":[$button],"after":[{"press":"on.stop","row":{"title":"Hall, off"}}]},
                {"title":"Kitchen","buttons":[$button],"after":[{"press":"on.stop"}]}]}]}""",
        )
        fun titles(page: JSONObject?) = page!!.all("parts")[0].all("rows").map { it.text("title") }
        val rows = page.all("parts")[0].all("rows")
        assertEquals(listOf("Hall, off", "Kitchen"), titles(atOnce(page, rows[0].all("buttons")[0])))
        // One that says nothing of its row takes it away.
        assertEquals(listOf("Hall"), titles(atOnce(page, rows[1].all("buttons")[0])))
        assertEquals(listOf("Hall", "Kitchen"), titles(page))
        assertNull(atOnce(page, JSONObject("""{"press":"on.stop"}""")))
    }

    @Test
    fun aButtonForTheWholePageShowsThePageAfterIt() {
        val page = JSONObject(
            """{"title":"On","parts":[],"site":{"name":"Leaf"},"after":[{"press":"on.stop","title":"Off","parts":[{"kind":"say","says":"Off"}]}]}""",
        )
        val after = atOnce(page, JSONObject("""{"press":"on.stop","at_once":true}"""))!!
        assertEquals("Off", after.text("title"))
        assertEquals("Leaf", after.held("site")!!.text("name"))
    }

    @Test
    fun theFirstAddressThatFitsSaysWhetherTheAppHasThePage() {
        val links = "-/sign-in +/ -/orders/all +/orders/{} +/{}/sizes"
        for (has in listOf("/", "/orders/7", "/orders/7?paid=1", "/orders/7#top", "/shirt/sizes")) {
            assertTrue(has, hasPage(links, has))
        }
        for (not in listOf("/sign-in", "/orders/all", "/orders", "/orders/", "/orders/7/more", "", "//")) {
            assertFalse(not, hasPage(links, not))
        }
        assertFalse(hasPage("", "/"))
    }

    @Test
    fun onlyTheSitesOwnAddressesAreOnIt() {
        val site = "https://shop.example.com"
        assertEquals("/orders/7?a=b%20c", onSite(site, "https://shop.example.com/orders/7?a=b%20c#top"))
        assertEquals("/", onSite(site, "https://SHOP.example.com"))
        for (other in listOf(
            "http://shop.example.com/", "https://shop.example.com:8443/", "https://shop.example.com.evil.example/",
            "https://a@shop.example.com/", "https://shop.example.com//evil.example", "javascript:alert(1)", "not one",
        )) {
            assertNull(other, onSite(site, other))
        }
    }
}
