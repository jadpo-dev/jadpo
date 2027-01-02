package dev.jadpo.app

import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Button
import androidx.compose.material3.ButtonDefaults
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.LocalContentColor
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.material3.Text
import androidx.compose.material3.rememberModalBottomSheetState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalFocusManager
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import org.json.JSONObject

/** A button or a link that looks like one. */
@Composable
fun Pressed(
    says: String,
    look: String?,
    enabled: Boolean = true,
    busy: Boolean = false,
    fill: Boolean = true,
    press: () -> Unit,
) {
    val colors = when (look) {
        "primary" -> ButtonDefaults.buttonColors(shades.brand, shades.onBrand, shades.panel, shades.muted)
        "destructive" -> ButtonDefaults.buttonColors(shades.page, shades.error, shades.panel, shades.muted)
        else -> ButtonDefaults.buttonColors(shades.second, shades.text, shades.panel, shades.muted)
    }
    Button(
        onClick = { if (!busy) press() },
        modifier = Modifier.heightIn(min = 48.dp).then(if (fill) Modifier.fillMaxWidth() else Modifier),
        enabled = enabled,
        shape = Corner,
        colors = colors,
        border = if (look == "destructive" && enabled) BorderStroke(1.dp, shades.error) else null,
        contentPadding = PaddingValues(20.dp, 10.dp),
    ) {
        if (busy) {
            CircularProgressIndicator(Modifier.padding(end = 8.dp).size(18.dp), LocalContentColor.current, strokeWidth = 2.dp)
        }
        Text(says, textAlign = TextAlign.Center)
    }
}

/** Something that comes up from the bottom of the screen. */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun Sheet(title: String, shut: () -> Unit, content: @Composable ColumnScope.() -> Unit) {
    ModalBottomSheet(shut, sheetState = rememberModalBottomSheetState(skipPartiallyExpanded = true), containerColor = shades.page) {
        Column(Modifier.padding(horizontal = 20.dp).padding(bottom = 20.dp).imePadding()) {
            Text(title, Modifier.padding(bottom = 8.dp).semantics { heading() }, style = MaterialTheme.typography.titleLarge)
            content()
        }
    }
}

/** What a page's buttons need to do what they do. */
class Doing(val pages: Pages, val entry: Entry) {
    /** Whether `button` has been pressed, and that waits for a connection. */
    fun waits(button: JSONObject) = button.yes("keeps_offline") && pages.waiting.holds(entry.at, placeOf(button.sends()))

    fun press(button: JSONObject) {
        val place = placeOf(button.sends())
        val asks = button.all("asks")
        pages.send(
            entry,
            place,
            everything(button.sends(), asks, place, entry.answers),
            if (button.yes("files")) filesFor(asks, place) else emptyMap(),
            button = button,
        )
    }

    fun send(form: JSONObject, pressed: JSONObject) {
        val place = placeOf(form.sends())
        val asks = form.all("asks")
        pages.send(
            entry,
            place,
            everything(form.sends(), asks, place, entry.answers, pressed.sends()),
            if (form.yes("files")) filesFor(asks, place) else emptyMap(),
        )
    }

    private fun filesFor(asks: List<JSONObject>, place: String): Map<String, Chosen> =
        asks.filter { it.text("kind") == "file" }.mapNotNull { asked ->
            val name = asked.text("name") ?: return@mapNotNull null
            entry.files[answerAt(place, name)]?.let { name to it }
        }.toMap()

    /** What answers the questions of `button`. An answer the page depends on has it read again. */
    fun asking(button: JSONObject) = Asking(
        entry,
        placeOf(button.sends()),
        changed = { name, sent ->
            val value = sent.firstOrNull { it.first == name }?.second
            if (name == button.text("opens") && !value.isNullOrEmpty()) pages.turn(entry, choosing(entry.at, name, value))
        },
    ) { press(it) }

    /** What answers the questions of a page's form, whose own buttons send all of it. */
    fun answering(form: JSONObject) = Asking(entry, placeOf(form.sends())) { send(form, it) }
}

/** The buttons of a page or of one row, the first of them the one most people want. */
@OptIn(ExperimentalLayoutApi::class)
@Composable
fun Buttons(given: List<JSONObject>, doing: Doing, fill: Boolean) {
    val all = given.filter { it.text("needs")?.let(::phoneHas) ?: true }
    if (all.isEmpty()) return
    val inMenu = all.filter { it.has("menu") }
    val beside = all - inMenu.toSet()
    FlowRow(
        horizontalArrangement = Arrangement.spacedBy(12.dp),
        verticalArrangement = Arrangement.spacedBy(12.dp),
    ) {
        for (button in beside) One(button, doing, fill || button.held("dialog") == null && button.has("asks"))
        if (inMenu.isNotEmpty()) Menu(inMenu, doing)
    }
    for (button in all) Dialog(button, doing)
}

@Composable
private fun One(button: JSONObject, doing: Doing, fill: Boolean) {
    val entry = doing.entry
    val place = placeOf(button.sends())
    val waits = button.text("waits")
    val asks = button.all("asks")
    val dialog = button.held("dialog")
    val focus = LocalFocusManager.current
    val press = {
        focus.clearFocus()
        if (dialog != null) entry.asking = place else doing.press(button)
    }
    Column(if (fill) Modifier.fillMaxWidth() else Modifier, Arrangement.spacedBy(8.dp)) {
        if (dialog == null && asks.isNotEmpty()) {
            Questions(asks, doing.asking(button), press)
            Spacer(Modifier.height(4.dp))
        }
        val says = if (dialog == null) button.text("goes_on") ?: button.text("words") else button.text("words")
        Pressed(says ?: "", button.text("look"), waits == null && !doing.waits(button), entry.busy == place, fill, press)
        waits?.let { Hint(it) }
    }
}

/** What opens the rest of a row's buttons. */
@Composable
private fun Menu(all: List<JSONObject>, doing: Doing) {
    var open by remember { mutableStateOf(false) }
    Box {
        Pressed(all.first().text("menu") ?: "", "secondary", fill = false) { open = true }
        DropdownMenu(open, { open = false }, containerColor = shades.page) {
            for (button in all) {
                val waits = button.text("waits")
                DropdownMenuItem(
                    text = {
                        Column {
                            val color = when {
                                waits != null -> shades.muted
                                button.text("look") == "destructive" -> shades.error
                                else -> shades.text
                            }
                            Text(button.text("words") ?: "", color = color)
                            waits?.let { Hint(it) }
                        }
                    },
                    onClick = {
                        open = false
                        if (button.has("dialog")) doing.entry.asking = placeOf(button.sends()) else doing.press(button)
                    },
                    enabled = waits == null && !doing.waits(button),
                )
            }
        }
    }
}

/** What a button asks before it does anything. */
@Composable
private fun Dialog(button: JSONObject, doing: Doing) {
    val dialog = button.held("dialog") ?: return
    val entry = doing.entry
    val place = placeOf(button.sends())
    if (entry.asking != place) return
    val shut = { entry.asking = null }
    val focus = LocalFocusManager.current
    Sheet(dialog.text("title") ?: "", shut) {
        Column(Modifier.verticalScroll(rememberScrollState()), Arrangement.spacedBy(16.dp)) {
            dialog.text("say")?.let { Text(it, color = shades.muted) }
            if (dialog.yes("refused")) {
                val page = entry.page
                val why = page?.text("refused") ?: page?.all("parts")?.firstOrNull { it.text("kind") == "alert" }?.text("says")
                why?.let { Alert(it) }
            }
            entry.trouble?.let { Alert(saying(it)) }
            val press = {
                focus.clearFocus()
                doing.press(button)
            }
            Questions(button.all("asks"), doing.asking(button), press)
            val says = button.text("goes_on") ?: button.text("words") ?: ""
            Pressed(says, button.text("look"), button.text("waits") == null && !doing.waits(button), entry.busy == place, press = press)
            Pressed(dialog.text("back") ?: words(R.string.app_close), "secondary", press = shut)
        }
    }
}

/** Why something was refused. */
@Composable
fun Alert(says: String) {
    Text(
        says,
        Modifier.fillMaxWidth().background(shades.errorSoft, Corner).padding(16.dp, 12.dp),
        color = shades.error,
    )
}

@Composable
fun saying(trouble: Trouble): String = words(
    when (trouble) {
        Trouble.NO_CONNECTION -> R.string.app_offline
        Trouble.NO_ANSWER -> R.string.app_unavailable
        Trouble.TOO_OLD -> R.string.app_too_old
    },
)
