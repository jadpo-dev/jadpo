package dev.jadpo.app

import android.content.Context
import android.net.Uri
import android.provider.OpenableColumns
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.selection.selectable
import androidx.compose.foundation.selection.toggleable
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.material3.Checkbox
import androidx.compose.material3.DatePicker
import androidx.compose.material3.DatePickerDialog
import androidx.compose.ui.window.Dialog
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.RadioButton
import androidx.compose.material3.Slider
import androidx.compose.material3.Surface
import androidx.compose.material3.Switch
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.TimePicker
import androidx.compose.material3.rememberDatePickerState
import androidx.compose.material3.rememberTimePickerState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.error
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.selected
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.stateDescription
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.input.KeyboardCapitalization
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import org.json.JSONObject
import java.time.Instant
import java.time.LocalDate
import java.time.LocalDateTime
import java.time.LocalTime
import java.time.ZoneOffset
import java.time.format.DateTimeFormatter
import java.time.format.FormatStyle
import java.util.Locale
import kotlin.math.roundToInt

/** What asks: the page, where on it, and what pressing one of the questions' own buttons does. */
class Asking(
    val entry: Entry,
    val place: String,
    val changed: (name: String, sent: List<Sent>) -> Unit = { _, _ -> },
    val press: (JSONObject) -> Unit,
) {
    fun now(question: JSONObject): List<Sent> =
        entry.answers[answerAt(place, question.text("name") ?: "")] ?: question.asCame()

    fun answer(question: JSONObject, sent: List<Sent>) {
        val name = question.text("name") ?: return
        entry.answers[answerAt(place, name)] = sent
        changed(name, sent)
    }

    fun answer(question: JSONObject, text: String) = answer(question, listOf((question.text("name") ?: "") to text))

    fun said(question: JSONObject): String = now(question).firstOrNull()?.second ?: ""
}

@Composable
fun Questions(asks: List<JSONObject>, asking: Asking, go: (() -> Unit)? = null) {
    Column(verticalArrangement = Arrangement.spacedBy(24.dp)) {
        asks.forEachIndexed { at, question ->
            val last = asks.drop(at + 1).none { it.text("kind") in TYPED }
            Question(question, asking, go.takeIf { last }, last)
        }
    }
}

/** The kinds that are typed. */
private val TYPED = setOf("text", "email", "url", "whole_number", "decimal", "lines", "code")

@Composable
private fun Question(question: JSONObject, asking: Asking, go: (() -> Unit)?, last: Boolean) {
    val kind = question.text("kind")
    Column(Modifier.fillMaxWidth()) {
        if (kind != "switch") Asked(question)
        when (kind) {
            "text", "email", "url", "whole_number", "decimal", "lines", "code" -> Line(question, asking, kind, go, last)
            "date", "time", "moment" -> Picked(question, kind, asking.said(question)) { asking.answer(question, it) }
            "dates" -> Days(question, asking)
            "slider" -> Slide(question, asking)
            "stepper" -> Steps(question, asking)
            "stars" -> Stars(question, asking)
            "switch" -> Turned(question, asking)
            "one" -> One(question, asking)
            "list" -> Listed(question, asking)
            "several" -> Several(question, asking)
            "basket" -> Basket(question, asking)
            "file" -> OneFile(question, asking)
            "none" -> question.text("none")?.let { Text(it, Modifier.padding(top = 8.dp), color = shades.muted) }
        }
    }
}

/** What is asked, and why the last answer wouldn't do. */
@Composable
private fun Asked(question: JSONObject) {
    question.text("label")?.let { Text(it, Modifier.semantics { heading() }, fontWeight = FontWeight.SemiBold) }
    question.text("hint")?.let { Hint(it) }
    question.text("wrong")?.let { Wrong(it) }
}

@Composable
fun Hint(says: String) = Text(says, color = shades.muted, style = MaterialTheme.typography.bodySmall)

@Composable
fun Wrong(says: String) =
    Text(says, Modifier.padding(top = 4.dp), color = shades.error, style = MaterialTheme.typography.bodySmall)

@Composable
private fun Line(question: JSONObject, asking: Asking, kind: String, go: (() -> Unit)?, last: Boolean) {
    val code = kind == "code"
    val lines = kind == "lines"
    val most = question.optInt("most", 0)
    val said = asking.said(question)
    val label = question.text("label") ?: ""
    val wrong = question.text("wrong")
    val keyboard = when {
        kind == "email" -> KeyboardType.Email
        kind == "url" -> KeyboardType.Uri
        kind == "whole_number" || code && question.yes("digits") -> KeyboardType.Number
        kind == "decimal" -> KeyboardType.Decimal
        code -> KeyboardType.Ascii
        else -> KeyboardType.Text
    }
    val capitals = if (kind == "text" || lines) KeyboardCapitalization.Sentences else KeyboardCapitalization.None
    OutlinedTextField(
        value = said,
        onValueChange = { typed ->
            asking.answer(question, if (code && most > 0) typed.filterNot(Char::isWhitespace).take(most) else typed)
        },
        modifier = Modifier.padding(top = 8.dp).fillMaxWidth().semantics {
            contentDescription = label
            if (wrong != null) error(wrong)
        },
        isError = wrong != null,
        singleLine = !lines,
        minLines = if (lines) 3 else 1,
        shape = Corner,
        textStyle = if (code) {
            MaterialTheme.typography.titleLarge.copy(fontFamily = FontFamily.Monospace, letterSpacing = 6.sp)
        } else MaterialTheme.typography.bodyLarge,
        keyboardOptions = KeyboardOptions(
            capitalization = capitals,
            autoCorrectEnabled = if (kind == "text" || lines) null else false,
            keyboardType = keyboard,
            imeAction = if (lines) ImeAction.Default else if (last && go != null) ImeAction.Go else ImeAction.Next,
        ),
        keyboardActions = KeyboardActions(onGo = { go?.invoke() }),
    )
    if (lines && most > 0) {
        // As the site counts them: each character once, however it is kept.
        val left = most - said.codePointCount(0, said.length)
        val says = question.text("left")?.replace("{count}", left.toString()) ?: return
        Text(says, color = if (left < 0) shades.error else shades.muted, style = MaterialTheme.typography.bodySmall)
    }
}

private val locale: Locale
    @Composable get() = LocalWords.current.resources.configuration.locales[0]

/** A box that looks like the others and opens something to choose in. */
@Composable
private fun Opens(says: String, label: String, wrong: Boolean, muted: Boolean = false, press: () -> Unit) {
    Surface(
        press,
        Modifier.padding(top = 8.dp).fillMaxWidth().heightIn(min = 56.dp).semantics { contentDescription = "$label, $says" },
        shape = Corner,
        border = BorderStroke(1.dp, if (wrong) shades.error else shades.edge),
    ) {
        Row(Modifier.padding(16.dp, 12.dp), verticalAlignment = Alignment.CenterVertically) {
            Text(says, Modifier.weight(1f), color = if (muted) shades.muted else shades.text)
            Icon(painterResource(R.drawable.open), null, tint = shades.muted)
        }
    }
}

/** A day, a time or both, as the phone asks for them. */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
private fun Picked(question: JSONObject, kind: String, value: String, answer: (String) -> Unit) {
    var day by remember { mutableStateOf(false) }
    var time by remember { mutableStateOf<LocalDate?>(null) }
    var hour by remember { mutableStateOf(false) }
    val date = runCatching { LocalDate.parse(value.take(10)) }.getOrNull()
    val at = runCatching {
        if (kind == "time") LocalTime.parse(value) else LocalDateTime.parse(value).toLocalTime()
    }.getOrNull()
    val says = when {
        kind == "date" && date != null -> date.format(DateTimeFormatter.ofLocalizedDate(FormatStyle.LONG).withLocale(locale))
        kind == "time" && at != null -> at.format(DateTimeFormatter.ofLocalizedTime(FormatStyle.SHORT).withLocale(locale))
        kind == "moment" && date != null && at != null ->
            date.atTime(at).format(DateTimeFormatter.ofLocalizedDateTime(FormatStyle.LONG, FormatStyle.SHORT).withLocale(locale))
        else -> "–"
    }
    Opens(says, question.text("label") ?: "", question.has("wrong"), muted = says == "–") {
        if (kind == "time") hour = true else day = true
    }
    if (day) {
        val picking = rememberDatePickerState(date?.atStartOfDay()?.toInstant(ZoneOffset.UTC)?.toEpochMilli())
        DatePickerDialog(
            onDismissRequest = { day = false },
            confirmButton = {
                TextButton(onClick = {
                    day = false
                    val chosen = picking.selectedDateMillis ?: return@TextButton
                    val on = Instant.ofEpochMilli(chosen).atZone(ZoneOffset.UTC).toLocalDate()
                    if (kind == "date") answer(on.toString()) else time = on
                }) { Text(stringResource(android.R.string.ok)) }
            },
            dismissButton = { TextButton(onClick = { day = false }) { Text(stringResource(android.R.string.cancel)) } },
        ) { DatePicker(picking) }
    }
    if (hour || time != null) {
        val picking = rememberTimePickerState(at?.hour ?: 12, at?.minute ?: 0)
        val shut = {
            hour = false
            time = null
        }
        Dialog(onDismissRequest = shut) {
            Surface(shape = Corner) {
                Column(Modifier.padding(24.dp)) {
                    TimePicker(picking)
                    Row(Modifier.align(Alignment.End)) {
                        TextButton(onClick = shut) { Text(stringResource(android.R.string.cancel)) }
                        TextButton(onClick = {
                            val chosen = "%02d:%02d".format(Locale.ROOT, picking.hour, picking.minute)
                            answer(time?.let { "${it}T$chosen" } ?: chosen)
                            shut()
                        }) { Text(stringResource(android.R.string.ok)) }
                    }
                }
            }
        }
    }
}

@Composable
private fun Days(question: JSONObject, asking: Asking) {
    val now = asking.now(question)
    Row(Modifier.padding(top = 12.dp), horizontalArrangement = Arrangement.spacedBy(16.dp)) {
        for (day in question.all("days")) {
            val name = day.text("name") ?: continue
            Column(Modifier.weight(1f)) {
                Text(day.text("label") ?: "")
                Picked(day, "date", now.firstOrNull { it.first == name }?.second ?: "") { chosen ->
                    asking.answer(question, now.map { if (it.first == name) name to chosen else it })
                }
            }
        }
    }
}

/** The lowest and the highest there can be. */
private fun ends(question: JSONObject): Pair<Long, Long> =
    question.optJSONArray("ends")?.let { it.optLong(0) to it.optLong(1) } ?: (0L to 0L)

@Composable
private fun Slide(question: JSONObject, asking: Asking) {
    val (low, high) = ends(question)
    val unsaid = if (question.text("range") == "high") high else low
    val now = asking.said(question).toLongOrNull() ?: unsaid
    val says = question.optJSONArray("says")
    val label = question.text("label") ?: ""
    Text(now.toString(), fontWeight = FontWeight.SemiBold)
    Slider(
        value = now.toFloat(),
        onValueChange = { asking.answer(question, it.roundToInt().toString()) },
        valueRange = low.toFloat()..high.toFloat().coerceAtLeast(low + 1f),
        modifier = Modifier.semantics {
            contentDescription = label
            stateDescription = now.toString()
        },
    )
    Row(Modifier.fillMaxWidth(), Arrangement.SpaceBetween) {
        Hint(says?.optString(0) ?: low.toString())
        Hint(says?.optString(1) ?: high.toString())
    }
}

/** One less, how many, and one more. */
@Composable
private fun HowMany(label: String, now: String, low: Long, high: Long, change: (String) -> Unit) {
    val many = now.toLongOrNull()
    Row(
        Modifier.padding(top = 8.dp),
        horizontalArrangement = Arrangement.spacedBy(8.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Square(R.drawable.fewer, "${words(R.string.app_fewer)}, $label", many == null || many > low) {
            change(((many ?: (low + 1)) - 1).coerceIn(low, high).toString())
        }
        OutlinedTextField(
            now,
            { change(it.filter { one -> one.isDigit() || one == '-' }.take(12)) },
            Modifier.width(80.dp).semantics { contentDescription = label },
            singleLine = true,
            shape = Corner,
            keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Number, imeAction = ImeAction.Done),
        )
        Square(R.drawable.further, "${words(R.string.app_more)}, $label", many == null || many < high) {
            change(((many ?: (low - 1)) + 1).coerceIn(low, high).toString())
        }
    }
}

@Composable
private fun Square(icon: Int, says: String, enabled: Boolean, press: () -> Unit) {
    Surface(press, Modifier.size(56.dp), enabled, Corner, shades.second) {
        Box(contentAlignment = Alignment.Center) {
            Icon(painterResource(icon), says, Modifier.alpha(if (enabled) 1f else 0.4f))
        }
    }
}

@Composable
private fun Steps(question: JSONObject, asking: Asking) {
    val (low, high) = ends(question)
    HowMany(question.text("label") ?: "", asking.said(question), low, high) { asking.answer(question, it) }
}

@Composable
private fun Stars(question: JSONObject, asking: Asking) {
    val choices = question.all("choices")
    val at = choices.indexOfFirst { it.sends() == asking.now(question) }
    Row(Modifier.padding(top = 4.dp)) {
        choices.forEachIndexed { star, choice ->
            val says = choice.text("words")
            IconButton(
                onClick = { asking.answer(question, choice.sends()) },
                Modifier.semantics { selected = star == at },
            ) {
                Icon(
                    painterResource(R.drawable.star),
                    says,
                    Modifier.size(32.dp),
                    tint = if (star <= at) shades.mark else shades.edge.copy(alpha = 0.5f),
                )
            }
        }
    }
}

@Composable
private fun Turned(question: JSONObject, asking: Asking) {
    val (yes, no) = question.all("choices").takeIf { it.size == 2 } ?: return
    val on = asking.now(question) == yes.sends()
    Row(
        Modifier.fillMaxWidth().toggleable(on, role = Role.Switch) {
            asking.answer(question, (if (it) yes else no).sends())
        },
        horizontalArrangement = Arrangement.spacedBy(12.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Switch(on, null)
        Column(Modifier.weight(1f)) { Asked(question) }
    }
}

@OptIn(ExperimentalLayoutApi::class)
@Composable
private fun One(question: JSONObject, asking: Asking) {
    val now = asking.now(question)
    val choices = question.all("choices")
    if (question.yes("brief")) {
        FlowRow(
            Modifier.padding(top = 8.dp),
            horizontalArrangement = Arrangement.spacedBy(8.dp),
            verticalArrangement = Arrangement.spacedBy(8.dp),
        ) {
            for (choice in choices) {
                val gone = choice.yes("gone")
                val picked = choice.sends() == now
                val photo = choice.held("photo")
                Column(
                    Modifier
                        .widthIn(min = 48.dp)
                        .border(
                            if (picked) 2.dp else 1.dp,
                            if (picked) shades.text else if (question.has("wrong")) shades.error else shades.edge,
                            Corner,
                        )
                        .background(if (gone) shades.panel else shades.page, Corner)
                        .selectable(picked, !gone, Role.RadioButton) { asking.answer(question, choice.sends()) }
                        .padding(if (photo != null) 6.dp else 12.dp),
                    horizontalAlignment = Alignment.CenterHorizontally,
                ) {
                    photo?.let { Photo(it, Modifier.size(84.dp), says = false) }
                    Said(choice, gone, MaterialTheme.typography.titleSmall.fontWeight)
                }
            }
        }
        return
    }
    Choices(question, choices) { choice ->
        val gone = choice.yes("gone")
        val picked = choice.sends() == now
        Row(
            Modifier.fillMaxWidth()
                .selectable(picked, !gone, Role.RadioButton) { asking.answer(question, choice.sends()) }
                .padding(16.dp),
            horizontalArrangement = Arrangement.spacedBy(12.dp),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            RadioButton(picked, null, enabled = !gone)
            choice.held("photo")?.let { Photo(it, Modifier.size(64.dp), says = false) }
            Column(Modifier.weight(1f)) { Said(choice, gone, FontWeight.SemiBold, priced = false) }
            choice.text("price")?.let { Text(it, color = if (gone) shades.muted else shades.text) }
        }
    }
}

/** Each choice in a box, with a line between. */
@Composable
private fun Choices(question: JSONObject, choices: List<JSONObject>, one: @Composable (JSONObject) -> Unit) {
    val edge = if (question.has("wrong")) shades.error else shades.line
    Column(Modifier.padding(top = 8.dp).fillMaxWidth().border(1.dp, edge, Corner)) {
        choices.forEachIndexed { at, choice ->
            if (at > 0) HorizontalDivider(color = shades.line)
            one(choice)
        }
    }
}

/** What a choice is called, and how many there are of it. */
@Composable
private fun Said(choice: JSONObject, gone: Boolean, weight: FontWeight?, priced: Boolean = true) {
    Text(
        choice.text("words") ?: "",
        color = if (gone) shades.muted else shades.text,
        fontWeight = if (gone) null else weight,
    )
    if (priced) choice.text("price")?.let { Text(it, color = if (gone) shades.muted else shades.text) }
    choice.text("left")?.let { Hint(it) }
}

@Composable
private fun Listed(question: JSONObject, asking: Asking) {
    val choices = question.all("choices")
    val now = asking.now(question)
    val picked = choices.firstOrNull { it.sends() == now }
    val choose = question.text("choose") ?: "–"
    val label = question.text("label") ?: ""
    var open by remember { mutableStateOf(false) }
    Opens(picked?.text("words") ?: choose, label, question.has("wrong"), muted = picked == null) { open = true }
    if (!open) return
    Sheet(label, { open = false }) {
        val none = question.text("no_match")
        var typed by remember { mutableStateOf("") }
        if (none != null) {
            OutlinedTextField(
                typed,
                { typed = it },
                Modifier.padding(bottom = 8.dp).fillMaxWidth().semantics { contentDescription = label },
                singleLine = true,
                shape = Corner,
            )
        }
        val shown = choices.filter { typed.isBlank() || (it.text("words") ?: "").contains(typed.trim(), ignoreCase = true) }
        if (shown.isEmpty() && none != null) Text(none, Modifier.padding(vertical = 12.dp), color = shades.muted)
        LazyColumn {
            // The first says that nothing is chosen, and can be chosen again.
            if (typed.isBlank()) {
                item {
                    Choice(choose, null, picked == null, true) {
                        asking.answer(question, "")
                        open = false
                    }
                }
            }
            items(shown) { choice ->
                Choice(choice.text("words") ?: "", choice, choice === picked, !choice.yes("gone")) {
                    asking.answer(question, choice.sends())
                    open = false
                }
            }
        }
    }
}

@Composable
private fun Choice(says: String, choice: JSONObject?, picked: Boolean, enabled: Boolean, press: () -> Unit) {
    Row(
        Modifier.fillMaxWidth().heightIn(min = 48.dp).selectable(picked, enabled, Role.RadioButton, onClick = press).padding(vertical = 12.dp),
        horizontalArrangement = Arrangement.spacedBy(12.dp),
    ) {
        Column(Modifier.weight(1f)) {
            Text(
                says,
                color = if (enabled && choice != null) shades.text else shades.muted,
                fontWeight = if (picked) FontWeight.SemiBold else null,
            )
            choice?.text("left")?.let { Hint(it) }
        }
        choice?.text("price")?.let { Text(it) }
    }
}

@Composable
private fun Several(question: JSONObject, asking: Asking) {
    val now = asking.now(question)
    Choices(question, question.all("choices")) { choice ->
        val own = choice.sends()
        val gone = choice.yes("gone")
        val picked = own.all { it in now }
        Row(
            Modifier.fillMaxWidth()
                .toggleable(picked, enabled = !gone || picked, role = Role.Checkbox) { on ->
                    asking.answer(question, if (on) now + own else now - own.toSet())
                }
                .padding(16.dp),
            horizontalArrangement = Arrangement.spacedBy(12.dp),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            Checkbox(picked, null, enabled = !gone || picked)
            choice.held("photo")?.let { Photo(it, Modifier.size(64.dp), says = false) }
            Column(Modifier.weight(1f)) { Said(choice, gone, FontWeight.SemiBold, priced = false) }
            choice.text("price")?.let { Text(it) }
        }
    }
}

/** What is in a basket, each with how many, and what can be added to it. */
@Composable
private fun Basket(question: JSONObject, asking: Asking) {
    question.text("none")?.let { Text(it, Modifier.padding(top = 8.dp), color = shades.muted) }
    val now = asking.now(question)
    Column(Modifier.padding(top = 8.dp)) {
        for (line in question.all("lines") + question.all("to_add")) {
            HorizontalDivider(color = shades.line)
            Row(
                Modifier.padding(vertical = 12.dp).fillMaxWidth(),
                horizontalArrangement = Arrangement.spacedBy(16.dp),
            ) {
                line.held("photo")?.let { Photo(it, Modifier.size(64.dp), says = false) }
                Column(Modifier.weight(1f)) {
                    Row(horizontalArrangement = Arrangement.spacedBy(16.dp)) {
                        Text(line.text("title") ?: "", Modifier.weight(1f), fontWeight = FontWeight.SemiBold)
                        line.text("price")?.let { Text(it) }
                    }
                    line.text("left")?.let { if (line.yes("short")) Wrong(it) else Hint(it) }
                    line.held("count")?.let { count ->
                        val name = count.text("name") ?: return@let
                        Text(count.text("label") ?: "", Modifier.padding(top = 8.dp), style = MaterialTheme.typography.bodySmall)
                        val many = now.firstOrNull { it.first == name }?.second ?: ""
                        val about = "${count.text("label") ?: ""}, ${line.text("title") ?: ""}"
                        HowMany(about, many, 0, Int.MAX_VALUE.toLong()) { typed ->
                            asking.answer(question, now.map { if (it.first == name) name to typed else it })
                        }
                    }
                    (line.held("remove") ?: line.held("add"))?.let { Plain(it.text("words") ?: "") { asking.press(it) } }
                }
            }
        }
        HorizontalDivider(color = shades.line)
    }
    question.held("total")?.let { total ->
        Row(Modifier.padding(top = 16.dp).fillMaxWidth(), Arrangement.SpaceBetween) {
            Text(total.text("label") ?: "", style = MaterialTheme.typography.titleLarge)
            Text(total.text("says") ?: "", style = MaterialTheme.typography.titleLarge)
        }
    }
}

@Composable
private fun OneFile(question: JSONObject, asking: Asking) {
    val context = LocalContext.current
    val key = answerAt(asking.place, question.text("name") ?: "")
    val files = asking.entry.files
    val most = question.optLong("most", Long.MAX_VALUE)
    var over by remember { mutableStateOf(false) }
    val accept = question.text("accept")?.split(',')?.map { it.trim() }?.filter { '/' in it }.orEmpty()
    val picking = rememberLauncherForActivityResult(ActivityResultContracts.OpenDocument()) { uri ->
        val file = uri?.let { chosen(context, it) } ?: return@rememberLauncherForActivityResult
        over = file.size > most
        if (over) files.remove(key) else files[key] = file
    }
    question.text("takes")?.let { Hint(it) }
    if (over) question.text("over")?.let { Wrong(it) }
    val waiting = question.held("waiting")
    val file = files[key]
    if (file != null || waiting != null) {
        Text(file?.name ?: waiting?.text("name") ?: "", Modifier.padding(top = 8.dp), fontWeight = FontWeight.SemiBold)
    }
    Row(Modifier.padding(top = 8.dp), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
        Pressed(words(R.string.app_choose_file), "secondary", fill = false) {
            picking.launch(accept.ifEmpty { listOf("*/*") }.toTypedArray())
        }
        if (file == null) waiting?.held("remove")?.let { Plain(it.text("words") ?: "") { asking.press(it) } }
    }
}

/** What the phone says of the file at `uri`. */
private fun chosen(context: Context, uri: Uri): Chosen? {
    val files = context.contentResolver
    return files.query(uri, arrayOf(OpenableColumns.DISPLAY_NAME, OpenableColumns.SIZE), null, null, null)?.use {
        if (!it.moveToFirst()) return null
        val size = if (it.isNull(1)) 0 else it.getLong(1)
        Chosen(it.getString(0) ?: "file", files.getType(uri) ?: "application/octet-stream", size) {
            files.openInputStream(uri) ?: throw java.io.IOException("the file is gone")
        }
    }
}

/** What someone does a little with: words that are pressed. */
@Composable
fun Plain(says: String, enabled: Boolean = true, press: () -> Unit) {
    Text(
        says,
        Modifier.heightIn(min = 48.dp).clickable(enabled, role = Role.Button, onClick = press).padding(vertical = 12.dp),
        color = if (enabled) shades.mark else shades.muted,
        fontWeight = FontWeight.Medium,
    )
}
