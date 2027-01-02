package dev.jadpo.app

import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.IntrinsicSize
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.aspectRatio
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.lazy.LazyListScope
import androidx.compose.foundation.lazy.LazyRow
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.pager.HorizontalPager
import androidx.compose.foundation.pager.rememberPagerState
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.rotate
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.Path
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.platform.LocalFocusManager
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.selected
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextDecoration
import androidx.compose.ui.text.withStyle
import androidx.compose.ui.text.SpanStyle
import androidx.compose.ui.text.buildAnnotatedString
import androidx.compose.ui.unit.dp
import kotlinx.coroutines.launch
import org.json.JSONObject
import java.time.Instant
import java.time.ZoneId
import java.time.format.DateTimeFormatter
import java.time.format.FormatStyle

/** What is under a page's title, each part under the one before it. */
fun LazyListScope.parts(all: List<JSONObject>, doing: Doing) {
    for (part in all) {
        when {
            // Long ones are drawn as they are scrolled to.
            part.text("kind") == "rows" && part.text("laid_out") in setOf(null, "messages") -> {
                part.text("none")?.let { none -> item { Spaced { Text(none, color = shades.muted) } } }
                val rows = part.all("rows")
                if (part.text("laid_out") == "messages") items(rows) { Spaced(12) { Message(it, doing) } }
                else items(rows) { Spaced(0) { RowOf(it, doing) } }
            }
            part.text("kind") == "rows" && part.text("laid_out") == "grid" -> {
                part.text("none")?.let { none -> item { Spaced { Text(none, color = shades.muted) } } }
                items(part.all("rows").chunked(2)) { two -> Spaced { Two(two, doing) } }
            }
            part.text("kind") == "board" -> items(part.all("cards")) { Spaced(16) { Card(it, doing) } }
            part.text("kind") == "table" -> items(part.all("rows")) { row ->
                Spaced(16) { Card(row, doing, cells(part, row)) }
            }
            else -> item { Spaced(if (part.text("kind") in CLOSE) 8 else 24) { Part(part, doing) } }
        }
    }
}

/** What goes with the part above it. */
private val CLOSE = setOf("say", "price", "step", "found", "sorts")

@Composable
private fun Spaced(above: Int = 24, content: @Composable () -> Unit) {
    Box(Modifier.padding(horizontal = 20.dp).padding(top = above.dp).widthIn(max = 640.dp).fillMaxWidth()) { content() }
}

/** The values of `row`, each with what its column is called. */
private fun cells(table: JSONObject, row: JSONObject): List<JSONObject> {
    val cells = row.optJSONArray("cells") ?: return emptyList()
    return table.all("columns").mapIndexedNotNull { at, column ->
        val value = cells.optJSONObject(at) ?: return@mapIndexedNotNull null
        JSONObject().put("label", column.text("title")).put("value", value)
    }
}

@Composable
private fun Several(all: List<JSONObject>, doing: Doing) {
    Column(verticalArrangement = Arrangement.spacedBy(16.dp)) { for (part in all) Part(part, doing) }
}

@OptIn(ExperimentalLayoutApi::class)
@Composable
private fun Part(part: JSONObject, doing: Doing) {
    val pages = doing.pages
    val entry = doing.entry
    when (val kind = part.text("kind")) {
        "alert" -> Alert(part.text("says") ?: "")
        "step" -> Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
            Hint(part.text("says") ?: "")
            val at = part.optInt("at", 1).toFloat() / part.optInt("of", 1).coerceAtLeast(1)
            LinearProgressIndicator({ at }, Modifier.fillMaxWidth(), shades.mark, shades.line, gapSize = 0.dp, drawStopIndicator = {})
        }
        "say", "nothing", "found" -> Text(part.text("says") ?: "", color = shades.muted)
        "text" -> Column(verticalArrangement = Arrangement.spacedBy(12.dp)) {
            for (line in (part.text("says") ?: "").lines().filter { it.isNotBlank() }) Text(line)
        }
        "price" -> Price(part, large = true)
        "photos" -> Photos(part, entry)
        "picture" -> Picture(part)
        "map" -> Places(part, pages)
        "find" -> Find(part, doing)
        "chart" -> Chart(part)
        "sorts" -> FlowRow(horizontalArrangement = Arrangement.spacedBy(16.dp), itemVerticalAlignment = Alignment.CenterVertically) {
            part.text("label")?.let { Hint(it) }
            for (link in part.all("links")) Turn(link, pages, entry) {
                val here = link.yes("here")
                Text(
                    link.text("words") ?: "",
                    Modifier.padding(vertical = 14.dp),
                    color = if (here) shades.text else shades.mark,
                    fontWeight = if (here) FontWeight.SemiBold else null,
                    style = MaterialTheme.typography.bodySmall,
                )
            }
        }
        "counts" -> FlowRow(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
            for (link in part.all("links")) Turn(link, pages, entry) {
                val here = link.yes("here")
                Row(
                    Modifier.border(if (here) 2.dp else 1.dp, if (here) shades.text else shades.line, Corner).padding(14.dp, 12.dp),
                    Arrangement.spacedBy(6.dp),
                ) {
                    Text(link.text("words") ?: "", fontWeight = if (here) FontWeight.SemiBold else null)
                    link.text("count")?.let { Text(it, color = shades.muted) }
                }
            }
        }
        "rows" -> Rows(part, doing)
        "table" -> Column(verticalArrangement = Arrangement.spacedBy(16.dp)) {
            for (row in part.all("rows")) Card(row, doing, cells(part, row))
        }
        "board" -> Column(verticalArrangement = Arrangement.spacedBy(16.dp)) {
            for (card in part.all("cards")) Card(card, doing)
        }
        "more" -> Plain(part.text("words") ?: "") { part.text("to")?.let(pages::open) }
        "facts" -> Facts(part.all("facts"), pages, lines = true)
        "accordion", "tabs" -> Column {
            HorizontalDivider(color = shades.line)
            for (one in part.all("parts")) Folded(one, doing)
        }
        "columns" -> Column(verticalArrangement = Arrangement.spacedBy(24.dp)) {
            for (one in part.all("parts")) {
                one.text("title")?.let { Heading(it) }
                Several(one.all("parts"), doing)
            }
        }
        "section" -> Column(verticalArrangement = Arrangement.spacedBy(12.dp)) {
            part.text("title")?.let { Heading(it) }
            part.text("say")?.let { Text(it) }
            part.held("picture")?.let { Picture(it) }
            part.held("map")?.let { Places(it, pages) }
            part.held("rows")?.let { Rows(it, doing) }
            LinkButtons(part.all("buttons"), pages)
            Links(part.all("links"), pages)
        }
        "buttons" -> Column(verticalArrangement = Arrangement.spacedBy(12.dp)) { Buttons(part.all("buttons"), doing, fill = true) }
        "timeline" -> Timeline(part)
        "link_buttons" -> LinkButtons(part.all("links"), pages)
        "links" -> Links(part.all("links"), pages)
        "form" -> FormOf(part, doing)
        "component" -> {
            val document = part.text("document")
            if (document != null) OwnPart(document, doing)
            else Pressed(words(R.string.app_open_browser), "secondary") { pages.outside(entry.at) }
        }
        // Something that a newer server has: the web has it.
        else -> if (kind != null) {
            Pressed(words(R.string.app_open_browser), "secondary") { pages.outside(entry.at) }
        }
    }
}

@Composable
private fun Heading(says: String) =
    Text(says, Modifier.semantics { heading() }, style = MaterialTheme.typography.titleLarge)

/** A link to the same page seen another way, which takes its place. */
@Composable
private fun Turn(link: JSONObject, pages: Pages, entry: Entry, content: @Composable () -> Unit) {
    val here = link.yes("here")
    Box(
        Modifier.clickable(!here, role = Role.Tab) { link.text("to")?.let { pages.turn(entry, it) } }
            .semantics { selected = here },
    ) { content() }
}

@Composable
private fun LinkButtons(links: List<JSONObject>, pages: Pages) {
    if (links.isEmpty()) return
    Column(verticalArrangement = Arrangement.spacedBy(12.dp)) {
        for (link in links) {
            val look = if (link.yes("primary")) "primary" else "secondary"
            Pressed(link.text("words") ?: "", look) { link.text("to")?.let(pages::open) }
        }
    }
}

@Composable
private fun Links(links: List<JSONObject>, pages: Pages) {
    if (links.isEmpty()) return
    Column { for (link in links) Plain(link.text("words") ?: "") { link.text("to")?.let(pages::open) } }
}

/** What is said, or the moment it is as it is where the phone is. */
@Composable
fun said(value: JSONObject): String {
    val says = value.text("says") ?: value.text("tag") ?: value.text("words") ?: ""
    val at = value.text("at") ?: return says
    val locale = LocalWords.current.resources.configuration.locales[0]
    return remember(at, locale) {
        runCatching {
            DateTimeFormatter.ofLocalizedDateTime(FormatStyle.LONG, FormatStyle.SHORT)
                .withLocale(locale)
                .format(Instant.parse(at).atZone(ZoneId.systemDefault()))
        }.getOrDefault(says)
    }
}

@Composable
private fun Price(price: JSONObject, large: Boolean = false) {
    Row(horizontalArrangement = Arrangement.spacedBy(6.dp), verticalAlignment = Alignment.CenterVertically) {
        val style = if (large) MaterialTheme.typography.titleLarge else MaterialTheme.typography.titleSmall
        price.text("now")?.let { Text(it, style = style) }
        price.text("was")?.let { Text(it, color = shades.muted, textDecoration = TextDecoration.LineThrough) }
    }
}

@Composable
private fun Picture(part: JSONObject) {
    val image = part.held("narrow") ?: part.held("wide") ?: return
    val url = image.text("url") ?: return
    val shape = image.optDouble("width", 4.0).toFloat() / image.optDouble("height", 3.0).toFloat().coerceAtLeast(1f)
    Surface(shape = Corner) {
        Fetched(url, url, part.text("shows"), Modifier.fillMaxWidth().aspectRatio(shape.coerceIn(0.5f, 4f)), ContentScale.Crop)
    }
}

/** A page's own photo, or that of what has been chosen on it, and any more there are. */
@Composable
private fun Photos(part: JSONObject, entry: Entry) {
    val follows = part.held("follows")
    val chosen = follows?.text("question")?.let { question ->
        val place = entry.answers.entries.firstOrNull { it.key.endsWith(" $question") }
        val sent = place?.value
        val page = entry.page
        if (sent == null || page == null) follows.held("photo")
        else choicesOf(page, question).firstOrNull { it.sends() == sent }?.held("photo")
    }
    val all = (listOfNotNull(chosen ?: part.held("photo")) + part.all("more")).distinctBy { it.text("file") }
    if (all.isEmpty()) return
    val first = all.first()
    if (first.yes("person")) return Photo(first, Modifier.size(96.dp))
    val at = rememberPagerState { all.size }
    val scope = rememberCoroutineScope()
    Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
        HorizontalPager(at, Modifier.fillMaxWidth(), pageSpacing = 8.dp) { page ->
            all.getOrNull(page)?.let { Photo(it, Modifier.fillMaxWidth().aspectRatio(1f), ContentScale.Fit) }
        }
        if (all.size > 1) {
            Row(Modifier.horizontalScroll(rememberScrollState()), Arrangement.spacedBy(8.dp)) {
                all.forEachIndexed { page, photo ->
                    val here = page == at.currentPage
                    Box(
                        Modifier.border(2.dp, if (here) shades.text else shades.page, Corner)
                            .clickable(role = Role.Tab) { scope.launch { at.animateScrollToPage(page) } }
                            .semantics { selected = here }
                            .padding(3.dp),
                    ) { Photo(photo, Modifier.size(58.dp)) }
                }
            }
        }
    }
}

/** What there is to choose from for `question`, wherever on `page` it is asked. */
private fun choicesOf(page: JSONObject, question: String): List<JSONObject> =
    page.all("parts").asSequence()
        .flatMap { part -> (part.all("buttons") + part).asSequence() }
        .flatMap { it.all("asks").asSequence() }
        .firstOrNull { it.text("name") == question }?.all("choices").orEmpty()

@Composable
fun Value(value: JSONObject, pages: Pages) {
    val files = value.all("files")
    val elsewhere = value.text("elsewhere")
    when {
        files.isNotEmpty() -> Column {
            for (file in files) {
                Plain("${file.text("name") ?: ""} (${file.text("size") ?: ""})") { file.text("url")?.let(pages::outside) }
            }
        }
        elsewhere != null -> Plain(value.text("words") ?: "") { pages.outside(elsewhere) }
        value.has("tag") -> {
            val (ink, paper) = when (value.text("tone")) {
                "goal" -> shades.goal to shades.goalSoft
                "waits" -> shades.waits to shades.waitsSoft
                "stopped" -> shades.error to shades.errorSoft
                else -> shades.text to shades.second
            }
            Text(
                said(value),
                Modifier.background(paper, CircleShape).padding(12.dp, 3.dp),
                color = ink,
                fontWeight = FontWeight.Medium,
                style = MaterialTheme.typography.bodySmall,
            )
        }
        else -> Text(said(value))
    }
}

@Composable
private fun Facts(facts: List<JSONObject>, pages: Pages, lines: Boolean = false) {
    Column {
        for (fact in facts) {
            val value = fact.held("value") ?: continue
            Row(
                Modifier.fillMaxWidth().padding(vertical = if (lines) 12.dp else 3.dp),
                Arrangement.spacedBy(16.dp),
            ) {
                Column(Modifier.weight(2f)) {
                    Text(fact.text("label") ?: "", color = shades.muted)
                    if (lines) fact.text("hint")?.let { Hint(it) }
                }
                Box(Modifier.weight(3f)) { Value(value, pages) }
            }
            if (lines) HorizontalDivider(color = shades.line)
        }
    }
}

@Composable
private fun Rows(part: JSONObject, doing: Doing) {
    val rows = part.all("rows")
    when {
        rows.isEmpty() -> part.text("none")?.let { Text(it, color = shades.muted) }
        part.text("laid_out") == "grid" -> Column(verticalArrangement = Arrangement.spacedBy(24.dp)) {
            for (two in rows.chunked(2)) Two(two, doing)
        }
        part.text("laid_out") == "row" -> LazyRow(horizontalArrangement = Arrangement.spacedBy(12.dp)) {
            items(rows) { Box(Modifier.width(168.dp)) { Tile(it, doing) } }
        }
        part.text("laid_out") == "messages" -> Column(verticalArrangement = Arrangement.spacedBy(12.dp)) {
            for (row in rows) Message(row, doing)
        }
        else -> Column { for (row in rows) RowOf(row, doing) }
    }
}

/** Two rows of a grid side by side. */
@Composable
private fun Two(rows: List<JSONObject>, doing: Doing) {
    Row(Modifier.fillMaxWidth(), Arrangement.spacedBy(16.dp)) {
        for (row in rows) Box(Modifier.weight(1f)) { Tile(row, doing) }
        if (rows.size == 1) Box(Modifier.weight(1f))
    }
}

private fun Modifier.opens(row: JSONObject, pages: Pages): Modifier {
    val to = row.text("to") ?: return this
    return clickable(role = Role.Button) { pages.open(to) }
}

@Composable
private fun Title(row: JSONObject) {
    row.text("title")?.let { Text(it, fontWeight = FontWeight.SemiBold) }
}

/** One of a grid, its photo over its name. */
@Composable
private fun Tile(row: JSONObject, doing: Doing) {
    Column(verticalArrangement = Arrangement.spacedBy(12.dp)) {
        Column(Modifier.fillMaxWidth().opens(row, doing.pages), Arrangement.spacedBy(4.dp)) {
            row.held("photo")?.let { Photo(it, Modifier.padding(bottom = 8.dp).fillMaxWidth().aspectRatio(1f), says = false) }
            Title(row)
            row.text("say")?.let { Text(it, color = shades.muted) }
            row.held("price")?.let { Price(it) }
            Facts(row.all("facts"), doing.pages)
        }
        Buttons(row.all("buttons"), doing, fill = false)
    }
}

/** One of a list. */
@Composable
private fun RowOf(row: JSONObject, doing: Doing) {
    Column(Modifier.fillMaxWidth()) {
        Row(
            Modifier.fillMaxWidth().opens(row, doing.pages).heightIn(min = 56.dp).padding(vertical = 14.dp),
            Arrangement.spacedBy(16.dp),
            Alignment.CenterVertically,
        ) {
            row.held("photo")?.let { Photo(it, Modifier.size(64.dp), says = false) }
            Column(Modifier.weight(1f), Arrangement.spacedBy(2.dp)) {
                Title(row)
                row.text("say")?.let { Text(it, color = shades.muted) }
                row.held("price")?.let { Price(it) }
                Facts(row.all("facts"), doing.pages)
            }
            if (row.has("to")) Icon(painterResource(R.drawable.onward), null, tint = shades.muted)
        }
        row.held("rows")?.let { Rows(it, doing) }
        if (row.has("buttons")) Box(Modifier.padding(bottom = 14.dp)) { Column { Buttons(row.all("buttons"), doing, fill = false) } }
        HorizontalDivider(color = shades.line)
    }
}

/** One of a board or a table. */
@Composable
private fun Card(row: JSONObject, doing: Doing, facts: List<JSONObject> = row.all("facts")) {
    Surface(Modifier.fillMaxWidth(), Corner, border = BorderStroke(1.dp, shades.line)) {
        Column(Modifier.padding(16.dp), Arrangement.spacedBy(12.dp)) {
            Row(
                Modifier.fillMaxWidth().opens(row, doing.pages),
                Arrangement.spacedBy(16.dp),
                Alignment.CenterVertically,
            ) {
                row.held("photo")?.let { Photo(it, Modifier.size(80.dp), says = false) }
                Column(Modifier.weight(1f), Arrangement.spacedBy(4.dp)) {
                    row.text("title")?.let { Text(it, style = MaterialTheme.typography.titleMedium) }
                    row.text("say")?.let { Text(it, color = shades.muted) }
                    row.held("price")?.let { Price(it) }
                }
            }
            Facts(facts, doing.pages)
            row.held("rows")?.let { Rows(it, doing) }
            row.held("more")?.let { more -> Plain(more.text("words") ?: "") { more.text("to")?.let(doing.pages::open) } }
            Buttons(row.all("buttons"), doing, fill = false)
        }
    }
}

/** One of a conversation, its reader's own on the other side. */
@Composable
private fun Message(row: JSONObject, doing: Doing) {
    val own = row.yes("own")
    Box(Modifier.fillMaxWidth(), if (own) Alignment.CenterEnd else Alignment.CenterStart) {
        Column(
            Modifier.fillMaxWidth(0.85f).background(if (own) shades.second else shades.panel, Corner).padding(16.dp, 12.dp),
            Arrangement.spacedBy(4.dp),
        ) {
            row.held("photo")?.let { Photo(it, Modifier.size(32.dp)) }
            Title(row)
            row.text("say")?.let { Text(it) }
            Facts(row.all("facts"), doing.pages)
            Buttons(row.all("buttons"), doing, fill = false)
        }
    }
}

/** A part of the page that opens. */
@Composable
private fun Folded(one: JSONObject, doing: Doing) {
    var open by rememberSaveable(one.text("title")) { mutableStateOf(false) }
    Column(Modifier.fillMaxWidth()) {
        Row(
            Modifier.fillMaxWidth().clickable(role = Role.Button) { open = !open }.semantics { selected = open }.padding(vertical = 14.dp),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            Text(one.text("title") ?: "", Modifier.weight(1f), fontWeight = FontWeight.SemiBold)
            Icon(painterResource(R.drawable.open), null, Modifier.rotate(if (open) 180f else 0f), shades.muted)
        }
        if (open) Box(Modifier.padding(bottom = 20.dp)) { Several(one.all("parts"), doing) }
        HorizontalDivider(color = shades.line)
    }
}

/** Places, each of which the phone's own map shows. */
@Composable
private fun Places(map: JSONObject, pages: Pages) {
    Column {
        for (place in map.all("places")) {
            Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
                val to = place.text("to")
                val title = place.text("title") ?: map.text("title") ?: ""
                Box(Modifier.weight(1f)) {
                    Plain(title) { if (to != null) pages.open(to) else pages.outside(onMap(place, title)) }
                }
                if (to != null) {
                    val says = words(R.string.app_on_map)
                    Plain(says) { pages.outside(onMap(place, title)) }
                }
            }
            HorizontalDivider(color = shades.line)
        }
    }
}

/** What opens a map app at `place`. */
private fun onMap(place: JSONObject, title: String): String {
    val at = "${place.text("latitude")},${place.text("longitude")}"
    return "geo:$at?q=" + android.net.Uri.encode("$at($title)")
}

/** What a page is searched by. */
@Composable
private fun Find(part: JSONObject, doing: Doing) {
    val entry = doing.entry
    val asks = part.all("asks")
    val filters = part.held("filters")
    var open by rememberSaveable { mutableStateOf(part.yes("wrong")) }
    val focus = LocalFocusManager.current
    val asking = Asking(entry, FIND) {}
    val find = {
        focus.clearFocus()
        val all = everything(part.sends(), asks, FIND, entry.answers)
        entry.forget(FIND)
        doing.pages.turn(entry, searched(entry.at, all))
    }
    val inside = @Composable {
        Column(verticalArrangement = Arrangement.spacedBy(16.dp)) {
            Questions(asks, asking, find)
            Pressed(part.text("words") ?: "", "secondary", press = find)
        }
    }
    if (filters == null) return inside()
    Column(verticalArrangement = Arrangement.spacedBy(16.dp)) {
        val used = filters.optInt("used", 0)
        val says = (filters.text("words") ?: "") + if (used > 0) " ($used)" else ""
        Pressed(says, "secondary", fill = false) { open = !open }
        if (open) inside()
    }
}

private const val FIND = "find"

/** Numbers, as bars with what each is of, or as a line over time. */
@Composable
private fun Chart(part: JSONObject) {
    val points = part.all("points")
    val most = points.maxOfOrNull { it.optDouble("up", 0.0) }?.coerceAtLeast(1e-9) ?: return
    val mark = shades.mark
    val line = shades.line
    Column(verticalArrangement = Arrangement.spacedBy(12.dp)) {
        part.text("title")?.let { Heading(it) }
        if (points.size > 1 && points.all { it.has("across") }) {
            val from = points.minOf { it.optDouble("across") }
            val to = points.maxOf { it.optDouble("across") }
            val least = points.minOf { it.optDouble("up", 0.0) }.coerceAtMost(0.0)
            val highest = points.maxBy { it.optDouble("up", 0.0) }
            val says = points.map { "${said(it.held("label") ?: JSONObject())}: ${it.text("says") ?: ""}" }.joinToString()
            Hint("${part.text("up") ?: ""}: ${highest.text("says") ?: ""}")
            Canvas(Modifier.fillMaxWidth().height(180.dp).semantics { contentDescription = says }) {
                val at = { point: JSONObject ->
                    val across = (point.optDouble("across") - from) / (to - from).coerceAtLeast(1e-9)
                    val up = (point.optDouble("up", 0.0) - least) / (most - least)
                    Offset((across * size.width).toFloat(), ((1 - up) * size.height).toFloat())
                }
                drawLine(line, Offset(0f, size.height), Offset(size.width, size.height), 1.dp.toPx())
                val path = Path()
                points.map(at).forEachIndexed { one, it -> if (one == 0) path.moveTo(it.x, it.y) else path.lineTo(it.x, it.y) }
                drawPath(path, mark, style = Stroke(2.5.dp.toPx()))
            }
            Row(Modifier.fillMaxWidth(), Arrangement.SpaceBetween) {
                Hint(said(points.minBy { it.optDouble("across") }.held("label") ?: JSONObject()))
                Hint(said(points.maxBy { it.optDouble("across") }.held("label") ?: JSONObject()))
            }
        } else {
            for (point in points) {
                Column(verticalArrangement = Arrangement.spacedBy(4.dp)) {
                    Row(Modifier.fillMaxWidth(), Arrangement.SpaceBetween) {
                        Text(said(point.held("label") ?: JSONObject()))
                        Text(point.text("says") ?: "")
                    }
                    val share = (point.optDouble("up", 0.0) / most).toFloat().coerceIn(0f, 1f)
                    Box(Modifier.fillMaxWidth().height(8.dp).background(line, CircleShape)) {
                        Box(Modifier.fillMaxWidth(share).height(8.dp).background(mark, CircleShape))
                    }
                }
            }
        }
    }
}

@Composable
private fun Timeline(part: JSONObject) {
    Column(verticalArrangement = Arrangement.spacedBy(12.dp)) {
        part.text("title")?.let { Heading(it) }
        for (stage in part.all("stages")) {
            Row(Modifier.height(IntrinsicSize.Min), Arrangement.spacedBy(12.dp)) {
                val tone = when (stage.text("tone")) {
                    "stopped" -> shades.error
                    "waits" -> shades.waits
                    else -> shades.mark
                }
                Box(Modifier.padding(top = 8.dp).fillMaxHeight()) { Box(Modifier.size(8.dp).background(tone, CircleShape)) }
                Column {
                    Text(stage.text("says") ?: "", fontWeight = FontWeight.SemiBold)
                    stage.held("when")?.let { Hint(said(it)) }
                }
            }
        }
    }
}

/** One step of a form, or where its answers are checked. */
@Composable
private fun FormOf(form: JSONObject, doing: Doing) {
    val focus = LocalFocusManager.current
    val asking = doing.answering(form)
    val busy = doing.entry.busy == asking.place
    val press = { pressed: JSONObject ->
        focus.clearFocus()
        doing.send(form, pressed)
    }
    Column(verticalArrangement = Arrangement.spacedBy(24.dp)) {
        form.held("above")?.let { Rows(it, doing) }
        val asks = form.all("asks")
        if (asks.isNotEmpty()) Questions(asks, asking) { form.held("on")?.let(press) }
        val answers = form.all("answers")
        if (answers.isNotEmpty()) {
            Column {
                for (answer in answers) {
                    Row(Modifier.padding(vertical = 8.dp), verticalAlignment = Alignment.CenterVertically) {
                        Column(Modifier.weight(1f)) {
                            Hint(answer.text("label") ?: "")
                            Text(answer.text("says") ?: "")
                        }
                        answer.held("change")?.let { change ->
                            val about = "${change.text("words") ?: ""}, ${answer.text("label") ?: ""}"
                            Box(Modifier.semantics { contentDescription = about }) {
                                Plain(change.text("words") ?: "") { press(change) }
                            }
                        }
                    }
                    HorizontalDivider(color = shades.line)
                }
            }
        }
        for (one in form.all("agreed")) {
            Row(Modifier.fillMaxWidth(), Arrangement.SpaceBetween) {
                Text(one.text("label") ?: "", style = MaterialTheme.typography.titleSmall)
                Text(one.text("says") ?: "", style = MaterialTheme.typography.titleSmall)
            }
        }
        Column(verticalArrangement = Arrangement.spacedBy(12.dp)) {
            // One that asks nothing, after another that does, is the way out of it.
            val first = doing.entry.page?.all("parts")?.firstOrNull { it.text("kind") == "form" }
            val look = if (asks.isEmpty() && answers.isEmpty() && first !== form) "secondary" else "primary"
            form.held("on")?.let { on -> Pressed(on.text("words") ?: "", look, busy = busy) { press(on) } }
            form.held("back")?.let { back -> Pressed(back.text("words") ?: "", "secondary") { press(back) } }
        }
    }
}
